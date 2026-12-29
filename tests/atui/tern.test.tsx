// awui's Tern client end to end: the built server with fake harnesses, the
// client's real state and view, and a stand-in Tern (tern-fake.ts) that keeps
// the document the frames build. Driven by the bytes a pty would carry.
import { afterAll, afterEach, beforeAll, describe, expect, it } from "bun:test";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { createRoot } from "solid-js";
import { connect } from "@stencil-hq/tern";
import { Server } from "../../vendor/tern/src/atui/client.js";
import { createAtui, type Atui } from "../../vendor/tern/src/atui/state.js";
import { createTernApp } from "../../vendor/tern/src/tern/app.js";
import { shortTokens, tokensOf } from "../../src/web/usage.js";
import { BASE, startServer, wait } from "./tern-helpers.js";
import { FakeTern } from "./tern-fake.js";

let server: Awaited<ReturnType<typeof startServer>>;
/** The fake gh's record and its call log (tests write the record, the server's gh reads both). */
let ghRecord = "";
let ghCalls = "";

beforeAll(async () => {
  // The GitHub screen's tests point the server's gh at the fixture; the other tests never call it.
  const ghBin = mkdtempSync(path.join(tmpdir(), "atui-gh-"));
  const gh = path.join(ghBin, "gh");
  writeFileSync(gh, readFileSync(path.resolve(import.meta.dirname, "../fixtures/fake-gh.mjs"), "utf8"));
  execFileSync("chmod", ["755", gh]);
  ghRecord = path.join(ghBin, "pr.json");
  ghCalls = path.join(ghBin, "calls.jsonl");
  server = await startServer({ env: { PATH: `${ghBin}:${process.env.PATH ?? ""}`, AWUI_GH_FIXTURE: ghRecord, AWUI_GH_CALLS: ghCalls } });
}, 60_000); // a cold server on a busy machine takes longer than the 5 s a hook is given
afterAll(async () => {
  await server.stop();
});

/** Drop `keys` from every object in a JSON value: what a server from before those fields sends. */
function strip(value: unknown, keys: readonly string[]): unknown {
  if (Array.isArray(value)) return value.map((v) => strip(v, keys));
  if (value && typeof value === "object") return Object.fromEntries(Object.entries(value).filter(([k]) => !keys.includes(k)).map(([k, v]) => [k, strip(v, keys)]));
  return value;
}

/** The request's headers asking the server for a plain body: fetch hands a proxy the decoded bytes, so a copied `content-encoding` would not match them. */
function plainHeaders(req: Request): Headers {
  const headers = new Headers(req.headers);
  headers.set("accept-encoding", "identity");
  return headers;
}

/**
 * A server older than the client: the test server behind a proxy that takes
 * `keys` out of every JSON reply and every event of the chat stream.
 */
function olderServer(keys: readonly string[]): { base: string; stop: () => void } {
  const proxy = Bun.serve({
    port: 0,
    async fetch(req) {
      const url = new URL(req.url);
      const upstream = await fetch(`${BASE}${url.pathname}${url.search}`, { method: req.method, headers: plainHeaders(req), body: req.method === "GET" ? null : await req.text() });
      const type = upstream.headers.get("content-type") ?? "";
      if (type.includes("application/json")) return Response.json(strip(await upstream.json(), keys), { status: upstream.status });
      if (!type.includes("text/event-stream") || !upstream.body) return upstream;
      // Event by event: each `data:` line's JSON rewritten, lines split across chunks put back together first.
      let rest = "";
      const decoder = new TextDecoder();
      const encoder = new TextEncoder();
      const body = upstream.body.pipeThrough(
        new TransformStream<Uint8Array, Uint8Array>({
          transform(chunk, out) {
            rest += decoder.decode(chunk, { stream: true });
            const lines = rest.split("\n");
            rest = lines.pop() ?? "";
            out.enqueue(encoder.encode(lines.map((l) => (l.startsWith("data: ") ? `data: ${JSON.stringify(strip(JSON.parse(l.slice(6)), keys))}` : l)).join("\n") + "\n"));
          },
        }),
      );
      return new Response(body, { status: upstream.status, headers: { "content-type": "text/event-stream" } });
    },
  });
  return { base: `http://127.0.0.1:${proxy.port}`, stop: () => void proxy.stop(true) };
}

/** The test server behind a proxy that holds back each chat's event stream by `ms`: a chat that is shown but not yet connected. */
function slowStream(ms: number): { base: string; stop: () => void } {
  const proxy = Bun.serve({
    port: 0,
    async fetch(req) {
      const url = new URL(req.url);
      if (url.pathname.endsWith("/events")) await wait(ms);
      return fetch(`${BASE}${url.pathname}${url.search}`, { method: req.method, headers: plainHeaders(req), body: req.method === "GET" ? null : await req.text() });
    },
  });
  return { base: `http://127.0.0.1:${proxy.port}`, stop: () => void proxy.stop(true) };
}

/** The test server behind a proxy that holds /api/usage back by `ms`, or answers it with `status` and an error when one is given. */
function usageProxy(opts: { ms?: number; status?: number }): { base: string; stop: () => void } {
  const proxy = Bun.serve({
    port: 0,
    async fetch(req) {
      const url = new URL(req.url);
      if (url.pathname === "/api/usage") {
        if (opts.ms) await wait(opts.ms);
        if (opts.status) return Response.json({ error: "Usage cannot be read now", code: "usage_failed" }, { status: opts.status });
      }
      return fetch(`${BASE}${url.pathname}${url.search}`, { method: req.method, headers: plainHeaders(req), body: req.method === "GET" ? null : await req.text() });
    },
  });
  return { base: `http://127.0.0.1:${proxy.port}`, stop: () => void proxy.stop(true) };
}

interface Client {
  tern: FakeTern;
  app: Atui;
  written: string[];
  running: Promise<void>;
  until: (check: () => boolean, what: string, ms?: number) => Promise<void>;
  quit: () => Promise<void>;
}

let client: Client | null = null;
afterEach(async () => {
  await client?.quit();
  client = null;
});

/** `lateInit` draws the first frame before the server has answered (init is the test's to call); `chatId` opens that chat. */
async function start(project = "alpha", base = BASE, opts: { lateInit?: boolean; chatId?: string } = {}): Promise<Client> {
  const tern = new FakeTern();
  const app = createRoot(() => createAtui(new Server(base), { cwd: path.join(server.root, project), harness: "fake", ...(opts.chatId ? { chatId: opts.chatId } : {}) }));
  if (!opts.lateInit) await app.init();
  const session = await connect({ app: "awui", input: tern.input, output: tern.output, env: { TERM_PROGRAM: "tern" }, exitHooks: false, features: ["edit", "undo", "send"] });
  if (!session) throw new Error("the stand-in Tern did not answer hello");
  const written: string[] = [];
  const ui = createTernApp(session, app, { url: base, version: "test", polarity: null, write: (s) => void written.push(s) });
  const running = ui.run();
  let done = false;
  void running.then(() => (done = true));
  const until = async (check: () => boolean, what: string, ms = 10_000) => {
    const start = Date.now();
    while (!check()) {
      if (Date.now() - start > ms) throw new Error(`timed out waiting for ${what}; main:\n${tern.text("main")}\ndock:\n${tern.text("dock")}\nlayer:\n${tern.text("layer")}`);
      await wait(30);
    }
  };
  await until(() => tern.nodes.has("dock"), "the first frame");
  return {
    tern,
    app,
    written,
    running,
    until,
    quit: async () => {
      if (!done) {
        tern.type("\x18");
        await wait(40);
        tern.type("q");
        await Promise.race([running, wait(2000)]);
      }
      app.dispose();
      await session.close();
    },
  };
}

/** The layer's sheets a test opened: everything but the sessions sidebar and its folded rail, which stay drawn. */
const sheets = (tern: FakeTern) => tern.find("overlay", "layer").filter((n) => !String(n.p.role ?? "").startsWith("awui.side"));

describe("awui tern", () => {
  it("opens one inline surface with the stylesheet and theme sheet, and the web UI's start screen", async () => {
    client = await start();
    const { tern } = client;
    expect(tern.sent.find((m) => m.verb === "o")?.body).toMatchObject({ mode: "inline", role: "awui.chat" });
    expect(tern.sent.some((m) => m.verb === "s" && (m.body as { name: string }).name === "awui")).toBe(true);
    expect(tern.sent.some((m) => m.verb === "s" && (m.body as { name: string }).name === "awui-theme")).toBe(true);
    expect(tern.text("main")).toContain("What should Fake do in alpha?");
    // The three things to try are Tern's suggested prompts, so their words live in the node's items.
    expect((tern.find("suggestions", "main")[0]?.p.items as Array<{ text: string }>).map((i) => i.text)).toContain("Explain this project's structure");
    expect(tern.focus).toBe("dock.d.comp.ed");
    expect(tern.errors).toEqual([]);
  });

  it("draws the chat at config.yml's chat_width, and C-x l or the palette saves the next one", async () => {
    const file = path.join(server.configDir, "config.yml");
    writeFileSync(file, "chat_width: wide\n");
    try {
      client = await start();
      const { tern, until } = client;
      /** The last `awui` sheet sent: Tern installs a sheet by name, so a later send replaces it. */
      const sheet = () =>
        (
          tern.sent.filter((m) => m.verb === "s" && (m.body as { name?: string }).name === "awui").at(-1)?.body as { css?: string } | undefined
        )?.css ?? "";
      await until(() => sheet().includes("max-width: calc(1400px + "), "the wide sheet");
      expect(sheet()).toContain("max-width: calc(1412px + ");

      // Wide is saved for every device already; the next press saves full through the settings route.
      tern.type("\x18l");
      await until(() => sheet().includes("max-width: 100%"), "the full sheet");
      await until(() => readFileSync(file, "utf8").includes("chat_width: full"), "the saved width");

      // And round to comfortable, which is the 780px column the sheet has always drawn.
      tern.type("\x18l");
      await until(() => sheet().includes("max-width: calc(780px + "), "the comfortable sheet");

      // The palette lists all three; take full from it.
      tern.type("\x0b");
      await until(() => tern.find("picker", "layer").length === 1, "the palette");
      tern.type("chat width");
      await until(
        () =>
          ((tern.find("picker", "layer")[0]?.p.items ?? []) as Array<{ label: string }>).map((i) => i.label).join() ===
          "Chat width: Comfortable,Chat width: Wide,Chat width: Full",
        "the three width rows",
      );
      tern.type("\x1b[B");
      tern.type("\x1b[B");
      tern.type("\r");
      await until(() => sheet().includes("max-width: 100%"), "full from the palette");
      expect(readFileSync(file, "utf8")).toContain("chat_width: full");
      expect(tern.text("main")).toContain("What should Fake do in alpha?");
      expect(tern.errors).toEqual([]);
    } finally {
      // Every later test draws the column it has always drawn.
      writeFileSync(file, "chat_width: comfortable\n");
    }
  }, 30_000);

  it("puts a suggested prompt in the composer, as the web UI's start screen chips do", async () => {
    client = await start();
    const { tern, until } = client;
    const suggested = tern.find("suggestions", "main")[0];
    if (!suggested) throw new Error("the start screen has no suggested prompts");
    expect(suggested.p.variant).toBe("chips");
    expect((suggested.p.items as unknown[]).length).toBe(3);
    // Tern sends the suggestion's own id as the event's `item`, not the node's.
    tern.event({ ev: "activate", id: suggested.id, item: "0" });
    await until(() => tern.nodes.get("dock.d.comp.ed")?.p.text === "Explain this project's structure", "the suggestion in the composer");
    expect(tern.errors).toEqual([]);
  });
  it("asks Tern to hold startup typing until the start screen has its data, then never again", async () => {
    client = await start("alpha", BASE, { lateInit: true });
    const { tern, app, until } = client;
    const held = () => tern.nodes.get("dock.d.comp.ed")?.p.typeahead === true;
    // Drawn before the server has answered: nothing real to type into yet.
    expect(held()).toBe(true);
    await wait(150);
    expect(held()).toBe(true);
    await app.init();
    await until(() => !held(), "typeahead to clear");
    expect(tern.text("main")).toContain("What should Fake do in alpha?");
    // Once cleared it stays cleared: a run and its end do not set it again.
    tern.type("tool please\r");
    await until(() => app.chat()?.status === "idle" && tern.text("main").includes("Echo: tool please"), "a run");
    expect(held()).toBe(false);
    expect(tern.errors).toEqual([]);
  });

  it("holds startup typing for a chat until its stream is connected", async () => {
    const first = await start();
    first.tern.type("hello\r");
    await first.until(() => first.app.chat()?.status === "idle" && first.tern.text("main").includes("Echo: hello"), "the first chat");
    const chatId = first.app.chat()?.chatId;
    await first.quit();
    // The chat's snapshot is shown at once, but its event stream opens late.
    const slow = slowStream(500);
    try {
      client = await start("alpha", slow.base, { chatId });
      const { tern, app, until } = client;
      const held = () => tern.nodes.get("dock.d.comp.ed")?.p.typeahead === true;
      expect(app.chat()?.chatId).toBe(chatId ?? "");
      expect(app.conn()).toBe("connecting");
      expect(held()).toBe(true);
      await until(() => app.conn() === "connected" && !held(), "the stream to connect and typeahead to clear");
      expect(tern.text("main")).toContain("Echo: hello");
      expect(tern.errors).toEqual([]);
    } finally {
      slow.stop();
    }
  });

  it("reports the chat's state to Tern, and takes the report back when it quits", async () => {
    client = await start();
    const { tern, app, until, written } = client;
    const states = () => written.flatMap((w) => [...w.matchAll(/\x1b\]7501;state=(\w+)/g)].map((m) => m[1])).filter((s, i, all) => s !== all[i - 1]);
    expect(states()).toEqual(["idle"]);
    tern.type("ask please\r");
    await until(() => tern.nodes.has("dock.u.req"), "the approval card");
    tern.type("1");
    await until(() => states().at(-1) === "done" && app.chat()?.status === "idle", "the run to be done");
    // The working stretches around the question may each be shorter than one render.
    expect(states().filter((s) => s !== "working")).toEqual(["idle", "blocked", "done"]);
    await client.quit();
    expect(states().at(-1)).toBe("clear");
  });

  it("reports a run that ends behind another chat, and takes it back once it is opened", async () => {
    client = await start();
    const { tern, app, until, written } = client;
    const records = () => written.flatMap((w) => [...w.matchAll(/\x1b\]7501;state=(\w+):id=(\w+)/g)].map((m) => ({ state: m[1], id: m[2] })));
    tern.type("ticking please\r");
    await until(() => app.chat()?.status === "running" && app.overview().sessions.some((s) => s.id === app.chat()?.sessionId && s.status === "running"), "the run to show in the list");
    const behind = app.chat()?.chatId as string;
    app.newChat({ newTab: true });
    await until(() => records().at(-1)?.state === "done", "the other chat's news", 15_000);
    await app.openChat(behind);
    await until(() => records().at(-1)?.state === "clear", "the news to be taken back");
    expect(records().at(-1)?.id).toBe(records()[0]?.id);
  }, 30_000);

  it("shows the agents at work in Tern's tray, folds it once they are done, and opens a worker from its card", async () => {
    client = await start();
    const { tern, app, until } = client;
    // The dock's own children: Tern finds the tray (and folds it) only there.
    expect(tern.nodes.get("dock")?.c).toEqual(["dock.u", "dock.act", "dock.tray", "dock.d"]);
    expect(tern.nodes.get("dock.tray")?.p.hidden).toBe(true);
    tern.type("evalagents please\r");
    await until(() => tern.nodes.get("dock.tray")?.c.length === 2, "a card per agent");
    expect(tern.nodes.get("dock.tray")?.p).not.toHaveProperty("quiet", true);
    expect(tern.text("dock.tray")).toContain("Reply with exactly ONE.");
    await until(() => app.chat()?.status === "idle" && tern.nodes.get("dock.tray")?.p.quiet === true, "the tray to fold", 20_000);
    expect(tern.text("dock.act")).toBe("2 agents finished");
    // A named worker's row carries its agent as a badge; a run known only by its place in the call has none.
    const agents = () => tern.find("agent", "main").map((n) => [n.p.name, n.p.agent]);
    expect(agents()).toContainEqual(["probe-one", "task"]);
    tern.type("subagents please\r");
    await until(() => app.chat()?.status === "idle" && agents().some(([name]) => name === "scout"), "the scout's row", 20_000);
    expect(agents()).toContainEqual(["scout", undefined]);
    // ← ← in the empty composer asks for the keyboard.
    const asked = tern.nodes.get("dock.tray")?.p.focus as number;
    tern.type("\x1b[D");
    tern.type("\x1b[D");
    await until(() => tern.nodes.get("dock.tray")?.p.focus === asked + 1, "the keyboard asked into the tray");
    // The next prompt clears what is finished; a worker's card opens its sheet, and the tray steps aside for it.
    tern.type("delegate please\r");
    await until(() => app.chat()?.status === "idle" && app.chat()?.delegated?.[0]?.state === "result_available", "the worker", 30_000);
    await until(() => tern.text("dock.act") === "1 agent finished", "the worker's card alone");
    tern.event({ ev: "action", id: "dock.tray", act: "tray.open", value: tern.nodes.get(tern.nodes.get("dock.tray")?.c[0] ?? "")?.p.ref });
    await until(() => tern.text("layer").includes("Worker") && tern.nodes.get("dock.tray")?.p.hidden === true, "the worker's sheet");
    expect(tern.errors).toEqual([]);
  }, 60_000);

  it("closes the pane without asking, since the run lives on the server", async () => {
    client = await start();
    // `closable` tells Tern closing the pane loses nothing: the chat keeps running on the server.
    expect(client.tern.sent.find((m) => m.verb === "o")?.body).toMatchObject({ closable: true });
  });

  it("sends a message and draws the prompt, the folded work, and the streamed answer", async () => {
    client = await start();
    const { tern, app, until } = client;
    tern.type("manycalls please");
    await until(() => tern.nodes.get("dock.d.comp.ed")?.p.text === "manycalls please", "the draft");
    tern.type("\r");
    await until(() => tern.text("main").includes("Echo: manycalls please") && app.chat()?.status === "idle", "the answer");
    const main = tern.text("main");
    expect(main).toContain("manycalls please");
    expect(main).toMatch(/Worked for (?:<1s|\d+(?:\.\d)?s) · Used 12 tools/);
    expect(tern.find("md").some((n) => n.p.role === "awui.reply" && n.p.stream === false)).toBe(true);
    // The fold opens on a toggle from Tern, and holds the tool rows.
    const fold = tern.find("section").find((n) => n.p.role === "awui.fold");
    expect(fold).toBeDefined();
    expect(tern.find("tool").length).toBeGreaterThan(0);
    expect(tern.nodes.get("dock.d.comp.ed")?.p.text ?? "").toBe("");
    expect(tern.errors).toEqual([]);
  });

  it("draws one settled call as its own card, with no fold header over it", async () => {
    client = await start();
    const { tern, app, until } = client;
    tern.type("tool please\r");
    await until(() => tern.text("main").includes("Echo: tool please") && app.chat()?.status === "idle", "the answer");
    expect(tern.find("col", "main").some((n) => n.p.role === "awui.fold-single")).toBe(true);
    expect(tern.find("section", "main").some((n) => n.p.role === "awui.fold")).toBe(false);
    expect(tern.text("main")).not.toContain("Worked for");
    expect(tern.errors).toEqual([]);
  });

  it("honours the Queue setting on Enter and still draws a steer as an ordinary prompt bubble", async () => {
    const file = path.join(server.configDir, "config.yml");
    const saved = existsSync(file) ? readFileSync(file, "utf8") : null;
    writeFileSync(file, "followup_mode: queue\n");
    try {
      client = await start();
      let { tern, app, until } = client;
      tern.type("slow please\r");
      await until(() => app.chat()?.status === "running", "the run to start");
      tern.type("keep it queued\r");
      await until(() => app.chat()?.queue.followUp.includes("keep it queued"), "the queue setting to apply");
      await until(() => app.chat()?.status === "idle", "the queued turn to settle");
      await client.quit();
      client = null;
      writeFileSync(file, "followup_mode: steer\n");
      client = await start();
      ({ tern, app, until } = client);
    tern.type("slow again\r");
    await until(() => app.chat()?.status === "running", "the second run to start");
    tern.type("keep it short\r");
    await until(() => app.chat()?.status === "idle" && tern.text("main").includes("keep it short"), "the steer to land");
    expect(app.chat()?.items.find((item) => item.kind === "user" && item.text === "keep it short")).toMatchObject({ interjected: true });
    expect(tern.find("rule", "main").some((n) => n.p.label === "while it ran")).toBe(false);
    expect(tern.find("text", "main").some((n) => n.p.role === "awui.prompt" && n.p.text === "keep it short")).toBe(true);
      expect(tern.errors).toEqual([]);
    } finally {
      if (saved !== null) writeFileSync(file, saved);
      else writeFileSync(file, "");
    }
  });

  it("draws a background job's widget as a native job card", async () => {
    client = await start();
    const { tern, app, until } = client;
    tern.type("bgjob\r");
    await until(() => app.chat()?.status === "idle" && tern.text("main").includes("Echo: bgjob"), "the background job run");
    const job = tern.find("tool").find((n) => n.p.role === "awui.job");
    if (!job) throw new Error("the wait call has no job card");
    expect(job.p).toMatchObject({ name: "job", status: "done", title: "Running the e2e suite", target: "npm run test:e2e:fast" });
    expect(tern.find("meter", job.id)[0]?.p).toMatchObject({ value: 1, total: "12/12", tone: "warning" });
    expect(tern.find("stats", job.id)[0]?.p.items).toEqual([
      { label: "passed", value: "11", tone: "success" },
      { label: "failed", value: "1", tone: "error" },
    ]);
    expect(tern.find("kv", job.id)[0]?.p.items).toHaveLength(12);
    expect(tern.errors).toEqual([]);
  });

  it("draws an MCP-like call's JSON arguments and result as native JSON trees", async () => {
    client = await start();
    const { tern, app, until } = client;
    tern.type("showcase\r");
    await until(() => app.chat()?.status === "idle" && tern.text("main").includes("Echo: showcase"), "the showcase run");
    const call = tern.find("tool").find((n) => n.p.name === "mcp__tracker__triage_ticket");
    if (!call) throw new Error("the MCP-like call is missing");
    const trees = tern.find("json", call.id);
    expect(trees).toHaveLength(2);
    expect(trees[0]?.p.value).toMatchObject({ query: "listen", filter: { state: "open", labels: ["bug", "server"] }, limit: 2 });
    expect(trees[1]?.p.value).toMatchObject({ total: 2 });
    expect(trees.every((n) => n.p.open === 2)).toBe(true);
    expect(tern.find("ansi", call.id)).toHaveLength(0);
    expect(tern.errors).toEqual([]);
  });

  it("answers an approval with its number key", async () => {
    client = await start();
    const { tern, app, until } = client;
    tern.type("ask please\r");
    await until(() => tern.nodes.has("dock.u.req"), "the approval card");
    // Tern's own ask panel draws the buttons: the row carries their labels.
    expect(tern.find("tool", "dock")[0]?.p).toMatchObject({ status: "ask", ask: { allow: "Approve", deny: "Deny" } });
    const from = tern.sent.length;
    tern.type("1");
    await until(() => !tern.nodes.has("dock.u.req") && app.chat()?.status === "idle", "the approval to go");
    expect(tern.text("main")).toContain("Approved");
    // Tern draws the digit in the composer before we answer: one frame agrees with it, the next takes it back.
    const shown = tern.sent.slice(from).filter((m) => m.verb === "f").flatMap((m) => (m.body as { ops: unknown[][] }).ops).filter((op) => op[1] === "dock.d.comp.ed").map((op) => (op[0] === "text" ? op[3] : (op[2] as { text?: string }).text)).filter((t) => t !== undefined);
    expect(shown).toEqual(["1", ""]);
    expect(app.chat()?.items.some((item) => item.kind === "user" && item.text === "1")).toBe(false);
  });

  it("draws a password prompt's field as dots and sends the answer once", async () => {
    client = await start();
    const { tern, app, until } = client;
    tern.type("sudo please\r");
    await until(() => tern.nodes.has("dock.u.req"), "the password card");
    // The field is Tern's secret input (a dot per character, its own eye to reveal it locally).
    expect(tern.find("input", "dock")[0]?.p).toMatchObject({ secret: true });
    tern.type("hunter2\r");
    await until(() => !tern.nodes.has("dock.u.req") && app.chat()?.status === "idle", "the prompt to go");
    expect(tern.text("main")).toContain("Password accepted");
    expect(tern.errors).toEqual([]);
  });

  it("takes an optional reason before sending a denial", async () => {
    client = await start();
    const { tern, app, until } = client;
    tern.type("ask please\r");
    await until(() => tern.nodes.has("dock.u.req"), "the approval card");
    tern.type("2");
    await until(() => tern.text("dock").includes("Reason for denial (optional)"), "the reason editor");
    tern.type("Use a read-only answer.\r");
    await until(() => !tern.nodes.has("dock.u.req") && app.chat()?.status === "idle", "the denial to settle");
    expect(app.chat()?.items.find((item) => item.kind === "request" && item.outcome === "Denied")).toMatchObject({ denialReason: "Use a read-only answer." });
  });

  it("opens the palette with C-k and the / menu at the caret, and Tab completes", async () => {
    client = await start();
    const { tern, until } = client;
    tern.type("\x0b");
    await until(() => tern.find("picker", "layer").length === 1, "the palette");
    expect(tern.text("layer")).toContain("Commands");
    tern.type("\x1b");
    await until(() => tern.find("picker", "layer").length === 0, "the palette to close");
    tern.type("/");
    await until(() => sheets(tern).length === 1, "the / menu");
    expect(sheets(tern)[0]?.p.anchor).toEqual({ caret: "dock.d.comp.ed" });
    expect(tern.text("layer")).toContain("/new");
    tern.type("\t");
    await until(() => String(tern.nodes.get("dock.d.comp.ed")?.p.text).startsWith("/new "), "the completion");
  });

  it("toggles a fold from Tern's event and keeps it open", async () => {
    client = await start();
    const { tern, app, until } = client;
    // Several calls: one settled call alone is a card of its own, with no fold to toggle.
    tern.type("manycalls please\r");
    await until(() => app.chat()?.status === "idle" && tern.find("section").some((n) => n.p.role === "awui.fold"), "the fold");
    const fold = tern.find("section").find((n) => n.p.role === "awui.fold") as { id: string; p: Record<string, unknown> };
    expect(fold.p.collapsed).toBe(true);
    tern.event({ ev: "toggle", id: fold.id, collapsed: false });
    await until(() => tern.nodes.get(fold.id)?.p.collapsed === false, "the fold to stay open");
  });

  it("shows the sessions sidebar on a wide pane, hides it with C-x b, and opens a session from its row", async () => {
    client = await start();
    const { tern, app, until } = client;
    tern.type("sidebar row please\r");
    await until(() => app.chat()?.status === "idle" && tern.text("main").includes("sidebar row please"), "the first chat's answer");
    // A new chat leaves the first one for the sidebar to list.
    tern.type("\x18");
    tern.type("n");
    await until(() => tern.text("main").includes("What should Fake do in alpha?"), "the new chat's start screen");
    const sidebar = () => tern.find("overlay", "layer").find((n) => n.p.role === "awui.sidebar");
    const rail = () => tern.find("overlay", "layer").find((n) => n.p.role === "awui.side-rail");
    // The stand-in's pane starts under 150 columns, so the sidebar is folded to its rail until the pane grows past it.
    expect(sidebar()).toBeUndefined();
    // Folded, a rail keeps the way back on screen: its first button shows the sidebar again.
    expect(rail()).toBeDefined();
    const show = tern.find("button", "layer").find((n) => n.id.includes("sidebar-rail") && n.p.icon === "sidebar") as { id: string };
    tern.event({ ev: "action", id: show.id, act: "click" });
    await until(() => sidebar() !== undefined && rail() === undefined, "the rail's button to show the sidebar");
    tern.type("\x18");
    tern.type("b");
    await until(() => sidebar() === undefined && rail() !== undefined, "C-x b to fold it to the rail");
    tern.event({ ev: "resize", cols: 160, cell: { w: 8, h: 16 } });
    await until(() => sidebar() !== undefined && tern.text("layer").includes("sidebar row please"), "the sidebar on a wide pane");
    expect(sidebar()?.p).toMatchObject({ side: "left", modal: false });
    expect(tern.sent.some((m) => m.verb === "s" && String((m.body as { css?: string }).css ?? "").includes("calc(100% - 272px)"))).toBe(true);
    tern.type("\x18");
    tern.type("b");
    await until(() => sidebar() === undefined, "C-x b to hide it");
    tern.type("\x18");
    tern.type("b");
    await until(() => sidebar() !== undefined, "C-x b to show it again");
    // One click on a row is Tern's select, and opens the session as the web sidebar's click does.
    const rows = tern.find("list", "layer").find((n) => n.p.role === "awui.side-rows") as { id: string; c: string[] };
    const row = rows.c.find((id) => tern.text(id).includes("sidebar row please"));
    expect(row).toBeDefined();
    tern.event({ ev: "select", id: rows.id, item: row });
    await until(() => !tern.text("main").includes("What should Fake do in alpha?") && tern.text("main").includes("sidebar row please"), "the row's session to open");
    // A pane that narrows past the line folds it again.
    tern.event({ ev: "resize", cols: 100, cell: { w: 8, h: 16 } });
    await until(() => sidebar() === undefined, "the narrow pane to fold it");
    expect(tern.errors).toEqual([]);
  }, 30_000);

  it("draws the tab strip from the first tab on a wide pane, with buttons to close it and add another", async () => {
    client = await start();
    const { tern, app, until } = client;
    tern.event({ ev: "resize", cols: 160, cell: { w: 8, h: 16 } });
    tern.type("tab strip please\r");
    await until(() => app.chat()?.status === "idle" && tern.text("main").includes("tab strip please"), "the first chat's answer");
    // One tab is enough on a wide pane, as the web's strip; the buttons at its end close it and add another.
    await until(() => tern.find("tabs", "main")[0] !== undefined, "the strip with a single tab");
    expect(tern.find("button", "main").some((n) => n.p.icon === "plus" && String(n.p.title).includes("new tab"))).toBe(true);
    expect(tern.find("button", "main").some((n) => n.p.icon === "x" && String(n.p.title).includes("Close this tab"))).toBe(true);
    expect(tern.errors).toEqual([]);
  }, 30_000);

  it("starts a chat in a tab of its own from a project's plus in the sidebar", async () => {
    client = await start();
    const { tern, app, until } = client;
    tern.event({ ev: "resize", cols: 160, cell: { w: 8, h: 16 } });
    tern.type("project plus please\r");
    await until(() => app.chat()?.status === "idle" && tern.text("main").includes("project plus please"), "the first chat's answer");
    const plus = () => tern.find("button", "layer").find((n) => n.p.icon === "plus" && String(n.p.title).startsWith("New chat in alpha"));
    await until(() => plus() !== undefined, "the project's plus");
    tern.event({ ev: "action", id: (plus() as { id: string }).id, act: "click" });
    await until(() => tern.text("main").includes("What should Fake do in alpha?") && ((tern.find("tabs", "main")[0]?.p.items ?? []) as unknown[]).length === 2, "a second tab with a start screen");
    expect(tern.errors).toEqual([]);
  }, 30_000);

  it("names the harness's default on the start screen, and a pick there starts the first chat on it", async () => {
    client = await start();
    const { tern, app, until } = client;
    // The catalog's answer, not a bare "Model": the harness's own default and its level.
    await until(() => String(tern.nodes.get("dock.d.comp.chips.l.pick.m.n")?.p.text).startsWith("Fake Echo"), "the default model's name");
    expect(tern.text("dock")).toContain("Low");
    expect(app.chat()).toBeNull();
    tern.event({ ev: "action", id: "dock.d.comp.chips.l.pick.m", act: "click" });
    const labels = () => ((tern.find("picker", "layer")[0]?.p.items ?? []) as Array<{ label: string }>).map((i) => i.label);
    await until(() => labels().includes("Fake Echo"), "the model picker");
    // Opening the picker starts no chat; the pick waits for the one the first message makes.
    expect(app.chat()).toBeNull();
    tern.type("slow");
    await until(() => labels().join(",") === "Fake Slow", "the model query");
    tern.type("\r");
    await until(() => tern.find("picker", "layer").length === 0 && String(tern.nodes.get("dock.d.comp.chips.l.pick.m.n")?.p.text).startsWith("Fake Slow"), "the pick on the chip");
    // M-t then "high": the level is picked beside the model, both applied when the chat starts.
    tern.event({ ev: "action", id: "dock.d.comp.chips.l.pick.t", act: "click" });
    await until(() => tern.find("picker", "layer")[0]?.p.noun === "levels", "the thinking menu");
    tern.type("high\r");
    await until(() => tern.text("dock").includes("High"), "the level on the chip");
    tern.type("hello please\r");
    await until(() => app.chat()?.status === "idle" && tern.text("main").includes("Echo: hello please"), "the answer");
    expect(app.chat()?.config.model).toBe("fake/slow");
    expect(app.chat()?.config.thinkingLevel).toBe("high");
  });

  it("raises the model picker from the composer: Tab walks its providers, → turns the effort up, and Enter picks both", async () => {
    client = await start();
    const { tern, app, until } = client;
    tern.type("hello please\r");
    await settled(client);
    // Tern rises a sheet only from what it is told is the composer.
    expect(tern.nodes.get("dock.d.comp")?.p.composerPart).toBe("composer");
    tern.type("\x18");
    tern.type("m");
    const sheet = () => tern.find("picker", "layer")[0]?.p as { anchor?: string; scope?: string; scopes?: Array<{ id: string }>; selected?: string; items: Array<{ id: string }>; level?: { value: string; detail?: string } } | undefined;
    await until(() => sheet()?.scopes !== undefined, "the picker and its providers");
    expect(sheet()).toMatchObject({ anchor: "composer", scope: "all", level: { value: "low", detail: "fake/echo" } });
    expect(sheet()?.scopes?.map((s) => s.id)).toEqual(["all", "provider:fake", "provider:acme", "provider:zeta"]);
    tern.type("\t");
    tern.type("\t");
    await until(() => sheet()?.scope === "provider:acme" && sheet()?.selected === "acme/gpt-5.5", "acme's models alone");
    expect(sheet()?.items.every((i) => i.id.startsWith("acme/"))).toBe(true);
    // Two steps, low → medium → high: the fake harness takes only off, low, and high.
    tern.type("\x1b[C");
    await until(() => sheet()?.level?.value === "medium", "the effort one step up");
    tern.type("\x1b[C");
    await until(() => sheet()?.level?.value === "high", "the effort two steps up");
    tern.type("\r");
    await until(() => app.chat()?.config.model === "acme/gpt-5.5" && app.chat()?.config.thinkingLevel === "high", "the model and its effort");
    expect(tern.errors).toEqual([]);
  }, 30_000);

  it("asks how a handoff continues in a second menu with the same rows as atui, then hands off", async () => {
    client = await start();
    const { tern, app, until } = client;
    tern.type("remember this\r");
    await until(() => app.chat()?.status === "idle" && tern.text("main").includes("Echo: remember this"), "the answer");
    const labels = () => ((tern.find("picker", "layer")[0]?.p.items ?? []) as Array<{ label: string }>).map((i) => i.label);
    // C-x h: the harness menu; picking another one asks how first, and the chat stays where it was.
    tern.type("\x18");
    tern.type("h");
    await until(() => labels().includes("Fake B"), "the harness menu");
    tern.type("fake b\r");
    await until(() => String(tern.find("picker", "layer")[0]?.p.title) === "Hand off to Fake B", "the handoff menu");
    // The catalog and the writer's models answer after the menu opens: wait for both before reading the rows verbatim.
    await until(() => labels().some((l) => l === "Send a summary · model writes it · Fake / Fake Echo") && labels().some((l) => l.startsWith("Model: Fake ")), "the catalog in the rows");
    // The same rows as atui: the two ways, a model-written summary (the chat's own harness and model write it), the
    // way to choose another writer, and the target's model.
    expect(labels()).toEqual(["Send it as it is", "Send it compacted", "Send a summary · model writes it · Fake / Fake Echo", "Send a summary · model writes it · choose…", expect.stringMatching(/^Model: .* ▸$/)]);
    expect(app.chat()?.harnessId === "fake").toBe(true);
    // The compacted row is picked by typing; Enter on the first row would copy, Fake B being able to.
    tern.type("compacted\r");
    await until(() => app.chat()?.harnessId === "fake-b", "the chat in Fake B", 15_000);
    await until(() => tern.text("main").includes("Continued from Fake · summary of 1 turn"), "the line saying where it came from");
  });

  it("has a model write the summary from the handoff menu, and the banner names the writer", async () => {
    client = await start();
    const { tern, app, until } = client;
    tern.type("write me a briefing\r");
    await until(() => app.chat()?.status === "idle" && tern.text("main").includes("Echo: write me a briefing"), "the answer");
    const labels = () => ((tern.find("picker", "layer")[0]?.p.items ?? []) as Array<{ label: string }>).map((i) => i.label);
    tern.type("\x18");
    tern.type("h");
    await until(() => labels().includes("Fake B"), "the harness menu");
    tern.type("fake b\r");
    await until(() => String(tern.find("picker", "layer")[0]?.p.title) === "Hand off to Fake B" && labels().some((l) => l.startsWith("Send a summary · model writes it · Fake /")), "the handoff menu");
    // Choose another writer first: its harness, then its model, then back with it named in the row.
    tern.type("choose\r");
    await until(() => String(tern.find("picker", "layer")[0]?.p.title) === "Writer for the summary", "the writer menu");
    tern.type("fake b\r");
    await until(() => String(tern.find("picker", "layer")[0]?.p.title) === "Model for Fake B" && labels().includes("Fake Slow"), "the writer's model menu");
    tern.type("slow\r");
    await until(() => String(tern.find("picker", "layer")[0]?.p.title) === "Hand off to Fake B" && labels().includes("Send a summary · model writes it · Fake B / Fake Slow"), "the writer in the row");
    tern.type("Fake B / Fake Slow\r");
    await until(() => app.chat()?.harnessId === "fake-b", "the chat in Fake B", 15_000);
    await until(() => tern.text("main").includes("Continued from Fake · summary of 1 turn written by Fake B"), "the writer in the line");
  });

  it("shows the time a writer takes in the strip, and Esc stops it: no chat, and the banner says so", async () => {
    client = await start();
    const { tern, app, until } = client;
    tern.type("briefslow please\r");
    await until(() => app.chat()?.status === "idle" && tern.text("main").includes("Echo: briefslow please"), "the answer");
    const labels = () => ((tern.find("picker", "layer")[0]?.p.items ?? []) as Array<{ label: string }>).map((i) => i.label);
    tern.type("\x18");
    tern.type("h");
    await until(() => labels().includes("Fake B"), "the harness menu");
    tern.type("fake b\r");
    await until(() => String(tern.find("picker", "layer")[0]?.p.title) === "Hand off to Fake B" && labels().some((l) => l.startsWith("Send a summary · model writes it · Fake /")), "the handoff menu");
    tern.type("Fake / Fake Echo\r");
    await until(() => /Handing off to Fake B… writing the summary 0:0\d/.test(tern.text("dock")), "the clock in the strip");
    expect(tern.text("dock")).toContain("Stop · Esc");
    tern.type("\x1b");
    await until(() => app.banner()?.text.startsWith("The handoff was stopped and no new chat was made") === true, "the stop", 15_000);
    expect(app.chat()?.harnessId === "fake").toBe(true);
  });

  it("offers the target's models in the handoff menu and starts the new chat on the one picked", async () => {
    client = await start();
    const { tern, app, until } = client;
    tern.type("pick a model\r");
    await until(() => app.chat()?.status === "idle" && tern.text("main").includes("Echo: pick a model"), "the answer");
    const labels = () => ((tern.find("picker", "layer")[0]?.p.items ?? []) as Array<{ label: string }>).map((i) => i.label);
    tern.type("\x18");
    tern.type("h");
    await until(() => labels().includes("Fake B"), "the harness menu");
    tern.type("fake b\r");
    await until(() => String(tern.find("picker", "layer")[0]?.p.title) === "Hand off to Fake B", "the handoff menu");
    // "model:" is the row for the target's model; "model" alone would also match the rows a model writes.
    tern.type("model:\r");
    await until(() => String(tern.find("picker", "layer")[0]?.p.title) === "Model for Fake B" && labels().includes("Fake Slow"), "the model menu");
    tern.type("slow\r");
    await until(() => String(tern.find("picker", "layer")[0]?.p.title) === "Hand off to Fake B" && labels().some((l) => l === "Model: Fake Slow ▸"), "the choice on the model row");
    tern.type("as it is\r");
    await until(() => app.chat()?.harnessId === "fake-b", "the chat in Fake B", 15_000);
    await until(() => tern.text("main").includes("Continued from Fake · copied 1 turn · Fake Slow"), "the model in the line");
    expect(app.chat()?.config.model).toBe("fake/slow");
  });

  it("words the live line with the run's phase once it has held steady", async () => {
    client = await start();
    const { tern, app, until } = client;
    const line = () => tern.find("shimmer").map((n) => String(n.p.text));
    tern.type("slow please\r");
    await until(() => line().includes("Working"), "the first phase");
    // Thinking and then writing follow within the hold, so the line goes from Working to Writing without flashing between.
    await until(() => line().includes("Writing"), "the writing phase");
    expect(app.chat()?.status).toBe("running");
    await until(() => app.chat()?.status === "idle" && line().length === 0, "the run to end");
    expect(tern.errors).toEqual([]);
  });

  it("opens a failed call from the palette or C-x f, and says when none failed", async () => {
    client = await start();
    const { tern, app, until } = client;
    tern.type("tool please\r");
    await until(() => app.chat()?.status === "idle" && tern.text("main").includes("Echo: tool please"), "a run without a failure");
    tern.type("\x18f");
    await until(() => tern.text("layer").includes("No call has failed in this chat"), "the notice");
    expect(tern.reveals).toEqual([]);

    // A read before the failing command, so the two make a fold (one call alone is a card with no fold to open).
    tern.type("tool toolfail\r");
    await until(() => app.chat()?.status === "idle" && tern.text("main").includes("Echo: tool toolfail"), "the failing run");
    const fold = tern.find("section").filter((n) => n.p.role === "awui.fold").at(-1) as { id: string; p: Record<string, unknown> };
    // The head is a node of its own (the icon stack, the words, the +/−); the prop names it by id. A failed call is
    // not tallied there: the row keeps its own mark, as it does in the browser.
    expect(tern.text(String(fold.p.head))).not.toContain("failed");
    expect(fold.p.collapsed).toBe(true);
    const row = () => tern.find("tool", fold.id).find((n) => n.p.status === "error");
    expect(row()).toBeDefined();

    // From the palette: filter to the entry and take it.
    tern.type("\x0b");
    await until(() => tern.find("picker", "layer").length === 1, "the palette");
    tern.type("failed");
    await until(() => ((tern.find("picker", "layer")[0]?.p.items ?? []) as Array<{ label: string }>).map((i) => i.label).join() === "Show failed calls", "the entry");
    tern.type("\r");
    await until(() => tern.reveals.length === 1, "the reveal");
    expect(tern.reveals[0]).toEqual({ id: row()?.id ?? "", present: true });
    expect(tern.nodes.get(fold.id)?.p.collapsed).toBe(false);

    // From the key, with the fold closed again.
    tern.event({ ev: "toggle", id: fold.id, collapsed: true });
    await until(() => tern.nodes.get(fold.id)?.p.collapsed === true, "the fold to close");
    tern.type("\x18f");
    await until(() => tern.reveals.length === 2 && tern.nodes.get(fold.id)?.p.collapsed === false, "the key to open it");
    expect(tern.reveals[1]).toEqual({ id: row()?.id ?? "", present: true });
    expect(tern.errors).toEqual([]);
  });

  it("opens Usage from the palette or C-x u with the chats' real totals, changes the range and scrolls, and Esc closes it", async () => {
    client = await start();
    const { tern, app, until } = client;
    tern.type("usagevary please\r");
    await until(() => app.chat()?.status === "idle" && tern.text("main").includes("Echo: usagevary please"), "the run");
    const report = await app.usageReport(30);
    expect(report.totals.calls).toBeGreaterThan(0);
    const tiles = () => JSON.stringify(tern.find("stats", "layer")[0]?.p.items ?? []);
    const open = () => sheets(tern).some((n) => n.p.head === "Usage");

    // From the palette: filter to the entry and take it.
    tern.type("\x0b");
    await until(() => tern.find("picker", "layer").length === 1, "the palette");
    tern.type("usage");
    const labels = () => ((tern.find("picker", "layer")[0]?.p.items ?? []) as Array<{ label: string }>).map((i) => i.label);
    // "Usage" is first: "Context and usage" matches the same word, after it.
    await until(() => labels()[0] === "Usage", "the entry");
    tern.type("\r");
    await until(() => open() && tiles().includes(shortTokens(tokensOf(report.totals))), "the report");
    expect(tern.find("picker", "layer")).toEqual([]);
    expect(tiles()).toContain(`${report.totals.calls} model call`);
    // A sheet down the right edge, with the range as a switch in its head and the keys that step it beside it.
    expect(sheets(tern)[0]?.p).toMatchObject({ side: "right", variant: "inset" });
    tern.event({ ev: "action", id: "layer.usage.end.range.r90", act: "click" });
    await until(() => sheets(tern)[0]?.p.meta === "last 90 days", "the 90 day range from its button");
    tern.event({ ev: "action", id: "layer.usage.end.range.r30", act: "click" });
    await until(() => sheets(tern)[0]?.p.meta === "last 30 days", "the 30 day range again");
    // A day's bar each (30 of them), a table row for the harness and the model, the footer's keys.
    expect(tern.find("chart", "layer")[0]?.p).toMatchObject({ kind: "bars" });
    expect(((tern.find("chart", "layer")[0]?.p.series ?? []) as unknown[]).length).toBe(30);
    const rows = tern.find("table", "layer").map((t) => (t.p.rows as Array<{ id: string }>).map((r) => r.id));
    expect(rows).toEqual([report.byHarness.map((h) => h.harnessId), report.byModel.map((m) => m.model)]);
    expect(tern.text("layer")).toContain("Read from the harnesses' own session files");

    // The arrows change the range (a new read), and the scroll keys reach the body.
    tern.type("\x1b[D");
    await until(() => sheets(tern)[0]?.p.meta === "last 7 days" && ((tern.find("chart", "layer")[0]?.p.series ?? []) as unknown[]).length === 7, "the 7 day range");
    tern.type("\x1b[D");
    await wait(100);
    expect(sheets(tern)[0]?.p.meta).toBe("last 7 days");
    tern.type("\x1b[B");
    tern.type("\x1b[F");
    await until(() => tern.scrolls.length === 2, "the scrolls");
    expect(tern.scrolls).toEqual([{ id: "layer.usage.body", to: "line-down" }, { id: "layer.usage.body", to: "end" }]);
    // Keys other than these are swallowed: nothing reaches the composer behind it.
    tern.type("zz");
    await wait(100);
    expect(String(tern.nodes.get("dock.d.comp.ed")?.p.text ?? "")).toBe("");

    tern.type("\x1b");
    await until(() => !open(), "Esc to close it");

    // From the key, and a click on Close.
    tern.type("\x18i");
    await until(() => open() && sheets(tern)[0]?.p.meta === "last 30 days" && tiles().includes(shortTokens(tokensOf(report.totals))), "the report again");
    tern.event({ ev: "action", id: "layer.usage.end.close", act: "click" });
    await until(() => !open(), "the Close button");
    expect(tern.errors).toEqual([]);
  });

  it("shows Usage's wait and its error in the overlay, never a blank one", async () => {
    const slow = usageProxy({ ms: 700 });
    try {
      client = await start("alpha", slow.base);
      const { tern, until } = client;
      tern.type("\x18i");
      await until(() => tern.text("layer").includes("Reading sessions"), "the wait");
      expect(tern.find("spinner", "layer").length).toBe(1);
      expect(tern.find("stats", "layer")).toEqual([]);
      await until(() => tern.find("stats", "layer").length === 1 && tern.find("spinner", "layer").length === 0, "the report");
      await client.quit();
      client = null;
    } finally {
      slow.stop();
    }
    const broken = usageProxy({ status: 500 });
    try {
      client = await start("alpha", broken.base);
      const { tern, until } = client;
      tern.type("\x18i");
      await until(() => tern.text("layer").includes("Could not read usage: Usage cannot be read now"), "the error");
      expect(tern.find("stats", "layer")).toEqual([]);
      expect(tern.find("spinner", "layer")).toEqual([]);
      tern.type("\x1b");
      await until(() => sheets(tern).length === 0, "Esc to close it");
    } finally {
      broken.stop();
    }
  });

  it("opens thinking and permission as searchable picker sheets", async () => {
    client = await start();
    const { tern, app, until } = client;
    // A chat first: the permission picker reads the chat's own modes (the thinking picker works before it too).
    tern.type("tool please\r");
    // A fresh chat's snapshot is idle before its run starts, and the server refuses a thinking change
    // mid-run ("Settings can only change while the agent is idle"): wait for the answer itself.
    await settled(client);
    tern.type("\x18");
    tern.type("t");
    await until(() => tern.find("picker", "layer")[0]?.p.noun === "levels", "the thinking menu");
    const thinking = tern.find("picker", "layer")[0];
    if (!thinking) throw new Error("thinking is not a picker sheet");
    expect(thinking.p).toMatchObject({ anchor: "composer", placeholder: "Search levels…", current: ["low"] });
    tern.type("high");
    await until(() => ((tern.nodes.get(thinking.id)?.p.items ?? []) as Array<{ label: string }>).map((i) => i.label).join(",") === "High", "the thinking query");
    tern.type("\r");
    await until(() => app.chat()?.config.thinkingLevel === "high" && tern.find("picker", "layer").length === 0, "the thinking choice", 25_000);

    tern.event({ ev: "action", id: "dock.d.comp.chips.l.p", act: "click" });
    await until(() => tern.find("picker", "layer")[0]?.p.noun === "modes", "the permission menu");
    const permission = tern.find("picker", "layer")[0];
    if (!permission) throw new Error("permission is not a picker sheet");
    expect(permission.p).toMatchObject({ anchor: "composer", placeholder: "Search modes…", current: ["default"] });
    tern.type("bypass");
    await until(() => ((tern.nodes.get(permission.id)?.p.items ?? []) as Array<{ label: string }>).map((i) => i.label).join(",") === "Bypass", "the permission query");
    tern.type("\r");
    await until(() => app.chat()?.config.permissionMode === "bypass" && tern.find("picker", "layer").length === 0, "the permission choice", 25_000);
    expect(tern.errors).toEqual([]);
  }, 30_000);

  it("draws a chat from a server older than itself (no chain, checkpoints)", async () => {
    const older = olderServer(["chain", "chainPaused", "checkpoints"]);
    try {
      client = await start("alpha", older.base);
      const { tern, app, until } = client;
      tern.type("tool please\r");
      await until(() => app.chat()?.status === "idle" && tern.text("main").includes("Echo: tool please"), "the answer");
      expect(app.chat()?.chain).toBeUndefined();
      expect(tern.nodes.has("main.page.broken")).toBe(false);
      expect(tern.errors).toEqual([]);
    } finally {
      await client?.quit();
      client = null;
      older.stop();
    }
  });

  it("shows the phase on the working line, and the latest thought beside it only while the live fold is closed", async () => {
    client = await start();
    const { tern, until } = client;
    tern.type("slow please\r");
    const shimmer = () => tern.find("shimmer")[0]?.p.text as string | undefined;
    const thought = () => tern.find("text").find((n) => n.p.role === "awui.working-thought");
    const liveFold = () => tern.find("section").find((n) => n.p.role === "awui.fold-live");
    await until(() => liveFold() !== undefined && shimmer() !== undefined, "the live fold", 8000);
    // Open (as a live fold starts), and before the first phase has held: the line just says Working, and the
    // thought is a row in the fold, not on the line.
    expect(liveFold()?.p.collapsed).toBe(false);
    expect(shimmer()).toBe("Working");
    expect(thought()).toBeUndefined();
    // Closed, the line keeps the phase and shows the latest thought after it, as the web UI's closed card does.
    tern.event({ ev: "toggle", id: liveFold()?.id, collapsed: true });
    await until(() => shimmer() === "Writing", "the writing phase on the working line");
    await until(() => JSON.stringify(thought() ?? "").includes("Considering"), "the latest thought beside the phase");
  }, 20_000);

  it("copies a turn as Markdown from its prompt's context menu", async () => {
    client = await start();
    const { tern, app, written, until } = client;
    tern.type("tool please\r");
    await until(() => app.chat()?.status === "idle" && tern.text("main").includes("Echo: tool please"), "the answer");
    const prompt = [...tern.nodes.values()].find((n) => n.p.role === "awui.prompt");
    if (!prompt) throw new Error("the prompt row is missing");
    tern.event({ ev: "action", id: prompt.id, act: "copy-turn-as-markdown" });
    const clip = (): string | null => {
      const seq = [...written].reverse().find((w) => w.startsWith("\x1b]52;c;"));
      return seq ? Buffer.from(seq.slice(7, -2), "base64").toString("utf8") : null;
    };
    await until(() => clip() !== null, "the clipboard");
    const text = clip() as string;
    expect(text).toContain("## Prompt");
    expect(text).toContain("tool please");
    expect(text).toContain("## Answer");
    expect(tern.errors).toEqual([]);
  });

  it("finds a word in the chat and opens the fold that holds it", async () => {
    client = await start();
    const { tern, app, until } = client;
    tern.type("showcase\r");
    await until(() => app.chat()?.status === "idle", "the run");
    tern.type("\x18g");
    await until(() => tern.find("picker", "layer").length === 1, "the find picker");
    tern.type("triage");
    await until(() => ((tern.find("picker", "layer")[0]?.p.items ?? []) as Array<{ label: string }>).length > 0, "the matches");
    tern.type("\r");
    await until(() => tern.reveals.length > 0, "the reveal");
    expect(tern.reveals.at(-1)?.present).toBe(true);
    expect(tern.reveals.at(-1)?.id).toMatch(new RegExp(`^main\\.page\\..*\\.w\\d+\\.items\\.`));
    expect(tern.find("section").some((n) => String(n.p.role).startsWith("awui.fold") && n.p.collapsed === false)).toBe(true);
    expect(tern.errors).toEqual([]);
  });

  it("opens the Timing overlay from an answer's clock, and Esc closes it", async () => {
    client = await start();
    const { tern, app, until } = client;
    tern.type("tool please\r");
    await until(() => app.chat()?.status === "idle" && tern.text("main").includes("Echo: tool please"), "the answer");
    const clock = [...tern.nodes.values()].find((n) => String(n.p.title).startsWith("Timing"));
    if (!clock) throw new Error("the answer has no timing action");
    tern.event({ ev: "action", id: clock.id, act: "click" });
    await until(() => tern.nodes.has("layer.timing"), "the timing overlay");
    expect(tern.text("layer")).toContain("Timing");
    expect(tern.find("table", "layer")).toHaveLength(1);
    expect(String(tern.nodes.get("layer.timing")?.p.meta)).toContain("from prompt to settle");
    tern.type("\x1b");
    await until(() => !tern.nodes.has("layer.timing"), "the overlay to close");
    expect(tern.errors).toEqual([]);
  });

  it("edits a queued message in the composer and puts it back in the queue", async () => {
    client = await start();
    const { tern, app, until } = client;
    // A run waiting on an approval keeps the chat running, so a second prompt is steered and can be edited.
    tern.type("ask please\r");
    await until(() => tern.nodes.has("dock.u.req") && app.chat()?.status === "running", "the approval");
    tern.type("queued one\r");
    await until(() => app.chat()?.queue.steering[0] === "queued one", "the queued steer");
    const edit = tern.find("icon", "dock").find((n) => n.p.title === "Edit this queued message");
    if (!edit) throw new Error("no edit icon");
    tern.event({ ev: "action", id: edit.id, act: "click" });
    await until(() => tern.nodes.get("dock.d.comp.ed")?.p.text === "queued one", "the queued text in the box");
    tern.type(" more\r");
    await until(() => app.chat()?.queue.steering[0] === "queued one more", "the replaced queue");
    expect(tern.text("dock")).toContain("queued one more");
    tern.type("1");
    await until(() => app.chat()?.status === "idle", "the approved run");
    expect(tern.errors).toEqual([]);
  });

  it("opens the context panel from the composer's ring, and Esc closes it", async () => {
    client = await start();
    const { tern, app, until } = client;
    tern.type("tool please\r");
    await until(() => app.chat()?.status === "idle" && tern.nodes.has("dock.d.comp.chips.r.ctx"), "the filled context ring");
    tern.event({ ev: "action", id: "dock.d.comp.chips.r.ctx", act: "click" });
    await until(() => tern.nodes.has("layer.context"), "the context panel");
    expect(tern.text("layer")).toContain("of context used");
    expect(tern.nodes.get("layer.context")?.p.anchor).toEqual({ node: "dock.d.comp.chips.r.ctx", side: "above" });
    tern.type("\x1b");
    await until(() => !tern.nodes.has("layer.context"), "the panel to close");
    expect(tern.errors).toEqual([]);
  });

  it("shows the draft's size against the context once it is worth mentioning", async () => {
    client = await start();
    const { tern, until } = client;
    tern.type("word ".repeat(220));
    const size = () => [...tern.nodes.values()].find((n) => n.p.role === "awui.draft-size");
    await until(() => size() !== undefined, "the size row");
    expect(tern.text(size()?.id)).toContain("tokens");
    expect(tern.errors).toEqual([]);
  });

  it("takes no notice of a clipboard packet, and reads the keys after it", async () => {
    client = await start();
    const { tern, until } = client;
    tern.type("\x1b]5522;type=read:status=DONE\x1b\\");
    tern.type("still here");
    await until(() => tern.text("dock").includes("still here"), "the draft");
    expect(tern.find("toast", "layer")).toEqual([]);
    expect(tern.errors).toEqual([]);
  }, 30_000);

  it("quits with C-c C-c, and leaves the chat on the server", async () => {
    client = await start();
    const { tern, app, running, until } = client;
    tern.type("hello\r");
    await until(() => app.chat()?.status === "idle", "the run");
    tern.type("\x03");
    await wait(40);
    tern.type("\x03");
    await Promise.race([running, wait(3000).then(() => Promise.reject(new Error("C-c C-c did not quit")))]);
    expect(app.chat()?.chatId).toBeTruthy();
  });

  it("draws the active work rail and opens the worker a row names", async () => {
    client = await start();
    const { tern, app, until } = client;
    // A worker waiting on a question: a live row in the rail's delegated-work card.
    tern.type("delegate askchild please\r");
    await until(() => app.chat()?.delegated?.[0]?.state === "waiting_for_user", "the worker", 30_000);
    tern.type("\x18p");
    await until(() => tern.text("layer").includes("Active work"), "the rail");
    const layer = tern.text("layer");
    expect(layer).toContain("Delegated work");
    expect(layer).toContain("Fake delegated task");
    expect(layer).toContain("Context used");
    // The rail's cards are Tern's own cards of items, with the status word at each row's right edge.
    const cards = tern.find("card", "layer").map((n) => n.p.head);
    expect(JSON.stringify(cards)).toContain("Delegated work");
    const items = tern.find("item", "layer").map((n) => n.p.label);
    expect(items).toContain("Fake delegated task");
    expect(items).toContain("Context used");
    // Enter opens the worker's own screen (its review lives there); Esc closes that, Esc the rail.
    tern.type("\r");
    await until(() => tern.text("layer").includes("Esc back"), "the worker's screen");
    tern.type("\x1b");
    await wait(120);
    tern.type("\x1b");
    await until(() => sheets(tern).length === 0, "the rail to close");
    expect(tern.errors).toEqual([]);
  }, 60_000);

  it("reviews a delegated worker's patch: its diff, Apply with a confirmation, and Undo apply", async () => {
    // A git checkout of its own: a worktree worker's patch is applied into it, and reversed.
    const root = path.join(server.root, "tern-delegated");
    mkdirSync(path.join(root, "src"), { recursive: true });
    writeFileSync(path.join(root, "src", "app.ts"), "const a = 1;\nconst b = 1;\n");
    writeFileSync(path.join(root, "README.md"), "# tern-delegated\n");
    const git = (...args: string[]) => execFileSync("git", args, { cwd: root, encoding: "utf8" });
    git("init", "-q", "-b", "main");
    git("config", "user.email", "test@example.com");
    git("config", "user.name", "Test");
    git("add", ".");
    git("commit", "-q", "-m", "init");

    client = await start("tern-delegated");
    const { tern, app, until } = client;
    tern.type("delegate worktree please\r");
    await until(() => app.chat()?.status === "idle" && (app.chat()?.delegated?.length ?? 0) === 1, "the worker", 60_000);
    tern.type("\x18j");
    await until(() => tern.text("layer").includes("Delegated work"), "the panel");
    tern.type("\r");
    await until(() => tern.text("layer").includes("Apply patch into lead"), "the review");
    // The worker's changed file is a Tern diff of the same unified text the other clients draw.
    const diffs = tern.find("diff", "layer");
    expect(diffs).toHaveLength(1);
    expect(diffs[0]?.p.path).toBe("src/app.ts");
    expect(String(diffs[0]?.p.text)).toContain("-a");
    expect(tern.text("layer")).toContain("Choose whether to apply its patch");
    // Apply writes the lead checkout, so it asks first.
    tern.type("a");
    await until(() => tern.text("layer").includes("y confirms"), "the confirmation");
    tern.type("y");
    await until(() => tern.text("layer").includes("Approved and applied into the lead checkout"), "the applied record");
    expect(readFileSync(path.join(root, "src", "app.ts"), "utf8")).toContain("const changed = true;");
    // Undo apply reverses that patch while the checkout still holds exactly it.
    tern.type("u");
    await until(() => tern.text("layer").includes("Choose whether to apply its patch"), "the record cleared");
    expect(readFileSync(path.join(root, "src", "app.ts"), "utf8")).toContain("const b = 1;");
    expect(tern.errors).toEqual([]);
  }, 120_000);

  it("draws the agents board as a column a tab, filters by project, and opens the card Enter is on", async () => {
    client = await start();
    const { tern, app, until } = client;
    tern.type("board please\r");
    await until(() => app.chat()?.status === "idle" && tern.text("main").includes("Echo: board please"), "the run");
    tern.type("\x18k");
    await until(() => tern.text("layer").includes("Agents"), "the board");
    await until(() => (app.overview().sessions.length ?? 0) > 0, "the sessions");
    const tabs = () => (tern.find("tabs", "layer")[0]?.p.items ?? []) as Array<{ id: string; label: string }>;
    expect(tabs().map((t) => t.id)).toEqual(["needs", "working", "done"]);
    // Tab labels are styled spans ("Done" + a muted count): check the words, not one string.
    expect(JSON.stringify(tabs()[2]?.label)).toContain("Done");
    // The cursor starts on a column that holds something: its list has a selected card.
    await until(() => tern.find("list", "layer").some((n) => typeof n.p.selected === "string"), "a card under the cursor");
    // f narrows to one project; →/← move between the columns, and Enter opens the card under the cursor.
    tern.type("f");
    await until(() => !JSON.stringify(sheets(tern)[0]?.p.meta ?? "").includes("Every project"), "the project filter");
    tern.type("\x1b[C");
    tern.type("\x1b[C");
    await until(() => tern.find("tabs", "layer")[0]?.p.active === "done", "the last column");
    tern.type("\r");
    await until(() => sheets(tern).length === 0, "the board to close on the chat it opened");
    expect(tern.text("main")).toContain("board please");
    expect(tern.errors).toEqual([]);
  }, 60_000);

  it("lists the team's bots and their threads, folds a bot, and opens a thread's chat", async () => {
    client = await start();
    const { tern, app, until } = client;
    const workspaceId = app.workspace()?.id;
    expect(workspaceId).toBeTruthy();
    // A bot on this harness with one thread of its own: the server tags the session, and Team groups by the tag.
    const bot = await app.server.call<{ id: string }>("/api/bots", { method: "POST", body: { name: "Researcher", harnessId: "fake", role: "researcher", model: "fake/echo" } });
    const chat = await app.server.call<{ chatId: string }>("/api/chats", { method: "POST", body: { harnessId: "fake", workspaceId, botId: bot.id } });
    await app.server.call(`/api/chats/${chat.chatId}/messages`, { method: "POST", body: { text: "tern team thread" } });
    for (let i = 0; i < 100; i++) {
      const snap = await app.server.call<{ status: string }>(`/api/chats/${chat.chatId}`);
      if (snap.status === "idle") break;
      await wait(50);
    }
    // C-x T: the sheet's head carries the counts, the bot's row says what its harness allows, and its thread is under it.
    tern.type("\x18T");
    await until(() => sheets(tern).some((n) => n.p.head === "Team"), "the Team sheet");
    const sheet = () => sheets(tern).find((n) => n.p.head === "Team");
    // The head's meta is a prop, not a child: read it as the frame holds it.
    expect(JSON.stringify(sheet()?.p.meta)).toContain("1 bot · 1 thread");
    const rows = tern.find("item", "layer");
    expect(JSON.stringify(rows[0]?.p.label)).toContain("Researcher");
    expect(JSON.stringify(rows[0]?.p.label)).toContain("researcher");
    expect(JSON.stringify(rows[0]?.p.detail)).toContain("Can edit");
    expect(JSON.stringify(rows[0]?.p.detail)).toContain("echo");
    // A bot's prompt carries the hidden envelope, so a title cut inside it leaves no words: the row names the chat.
    expect(tern.text("layer")).toContain("Bot chat");
    // Enter on the bot's row folds its threads; Enter again opens them.
    tern.type("\r");
    await until(() => !tern.text("layer").includes("Bot chat"), "the fold");
    tern.type("\r");
    await until(() => tern.text("layer").includes("Bot chat"), "the unfold");
    // One row down is the thread: Enter opens its chat, and the sheet goes.
    tern.type("\x1b[B");
    tern.type("\r");
    await until(() => sheets(tern).length === 0 && tern.text("main").includes("tern team thread"), "the thread's chat");
    expect(tern.errors).toEqual([]);
  }, 60_000);
  // ---- the Git, Review, and GitHub screens -----------------------------------------------

  const leader = (key: string) => {
    const { tern } = client as Client;
    tern.type("\x18");
    tern.type(key);
  };

  const repo = (name: string, withFile = true): string => {
    const dir = path.join(server.root, name);
    mkdirSync(path.join(dir, "src"), { recursive: true });
    const git = (...args: string[]) => execFileSync("git", args, { cwd: dir, encoding: "utf8" });
    git("init", "-q", "-b", "main");
    // In the repository, not on these calls: the client's own commit needs an identity too, and a CI runner has none.
    git("config", "user.name", "t");
    git("config", "user.email", "t@t");
    if (withFile) {
      writeFileSync(path.join(dir, "src/app.ts"), "const a = 1;\n");
      git("add", ".");
      git("commit", "-qm", "init");
    }
    return dir;
  };

  const screens = () => sheets((client as Client).tern).map((n) => String(n.p.head));

/** The chat settled: idle with an answer on the record (a fresh chat's snapshot is idle before its run starts). */
const settled = (c: Client) => c.until(() => (c.app.chat()?.status === "idle" && c.app.chat()?.items.some((i) => i.kind === "assistant")) === true, "the run settled");

  it("works git from the C-x u screen: a file's diff, staging, and a commit", async () => {
    const dir = repo("gittern");
    client = await start("gittern");
    const { tern, app, until } = client;
    tern.type("edit please\r");
    await settled(client as Client);
    await until(() => (app.git()?.files.length ?? 0) === 1, "the edit on disk");
    leader("u");
    await until(() => screens().includes("Git"), "the git screen");
    await until(() => tern.text("layer").includes("src/app.ts"), "the status");
    const view = tern.text("layer");
    expect(view).toContain("Stage");
    // Click the file's path: its diff against HEAD opens, then Esc goes back to the files.
    tern.event({ ev: "action", id: "layer.git.body.r1.p", act: "click" });
    await until(() => tern.find("diff", "layer").length === 1, "the diff");
    expect(tern.find("diff", "layer")[0]?.p.text).toContain("Managed by the fake harness's edit command");
    tern.type("\x1b");
    await until(() => tern.find("diff", "layer").length === 0, "the diff to close");
    // Click the row's Stage word, then Enter opens the message box and typing commits.
    tern.event({ ev: "action", id: "layer.git.body.r1.act", act: "click" });
    await until(() => (app.git()?.counts.staged ?? 0) === 1 && tern.text("layer").includes("Unstage"), "staged");
    tern.type("\r");
    await until(() => tern.nodes.has("layer.git.body.commit.message"), "the message field");
    tern.type("commit from tern\r");
    await until(() => tern.text("layer").includes("Nothing to commit"), "the clean tree");
    expect(execFileSync("git", ["log", "--format=%s", "-1"], { cwd: dir, encoding: "utf8" }).trim()).toBe("commit from tern");
    expect(tern.errors).toEqual([]);
  }, 30_000);

  it("lists a turn's changed files on a card, each with its own lines, and opens Review from it", async () => {
    client = await start();
    const { tern, app, until } = client;
    tern.type("showcase please\r");
    await until(() => app.chat()?.status === "idle" && [...tern.nodes.keys()].some((id) => id.endsWith(".changed.head.review")), "the card");
    const head = [...tern.nodes.keys()].find((id) => id.endsWith(".changed.head")) as string;
    const card = head.slice(0, -".head".length);
    expect(tern.text(head)).toMatch(/Edited 2 files.*\+7.*−2/s);
    expect(tern.text(card)).toMatch(/src\/.*server\.ts.*\+3.*−2.*notes\/.*todo\.md.*\+4/s);
    tern.event({ ev: "action", id: `${head}.review`, act: "click" });
    await until(() => tern.text("layer").includes("Review changes"), "the review screen");
    expect(tern.errors).toEqual([]);
  });

  it("reviews from the C-x d screen: a comment on a line, its resolve, and the send", async () => {
    client = await start();
    const { tern, app, until } = client;
    tern.type("edit please\r");
    await settled(client as Client);
    leader("d");
    await until(() => screens().includes("Review changes"), "the review screen");
    expect(tern.text("layer")).toContain("src/app.ts");
    // The attribution answers after the screen opens: wait for the mark rather than reading it mid-flight.
    await until(() => tern.text("layer").includes("from this chat"), "the attribution");
    // Enter opens the comment box on the cursor's line; typing and Enter saves the thread.
    tern.type("\r");
    await until(() => tern.nodes.has("layer.review.body.writing"), "the comment box");
    tern.type("keep a\r");
    await until(() => tern.text("layer").includes("✎ keep a"), "the thread");
    expect(app.reviewComments(app.chat()?.chatId ?? "").length).toBe(1);
    // r resolves it, and again reopens it (the transition reverses).
    tern.type("r");
    await until(() => tern.text("layer").includes("✓ keep a"), "resolved");
    tern.type("r");
    await until(() => tern.text("layer").includes("✎ keep a") && !tern.text("layer").includes("✓ keep a"), "reopened");
    // The footer's Send button carries every open thread as one prompt to this chat.
    tern.event({ ev: "action", id: "layer.review.foot.send", act: "click" });
    await until(() => (app.chat()?.items.some((i) => i.kind === "user" && (i as { text: string }).text.startsWith("Review comments on your changes")) ?? false), "the send", 15_000);
    expect(tern.errors).toEqual([]);
  }, 30_000);

  it("shows the GitHub screen: the branch, the PR and its checks, a new PR, and the guided tour", async () => {
    repo("ghrepo", false);
    writeFileSync(ghRecord, JSON.stringify({
      current: { url: "https://github.com/acme/repo/pull/7", title: "Ordered auth work", state: "OPEN", isDraft: false },
      prs: { 7: { url: "https://github.com/acme/repo/pull/7", title: "Ordered auth work", state: "OPEN", isDraft: false, baseRefName: "main", headRefName: "tour", headRefOid: "a01cdef" } },
      checks: [{ name: "build", state: "pass", link: null }, { name: "e2e", state: "fail", link: null }],
      nextPr: 10,
      diff: [
        "diff --git a/package-lock.json b/package-lock.json",
        "--- a/package-lock.json",
        "+++ b/package-lock.json",
        "@@ -0,0 +1 @@",
        "+{}",
        "diff --git a/tests/core.spec.ts b/tests/core.spec.ts",
        "--- a/tests/core.spec.ts",
        "+++ b/tests/core.spec.ts",
        "@@ -0,0 +1 @@",
        "+expect(check()).toBe(true);",
        "diff --git a/src/core.ts b/src/core.ts",
        "--- a/src/core.ts",
        "+++ b/src/core.ts",
        "@@ -0,0 +1 @@",
        "+export function check() { return verify(); }",
        "",
      ].join("\n"),
    }));
    client = await start("ghrepo");
    const { tern, until } = client;
    // The palette opens it: C-k, "github", Enter.
    tern.type("\x0b");
    await until(() => tern.find("picker", "layer").length === 1, "the palette");
    tern.type("github");
    const rows = () => ((tern.find("picker", "layer")[0]?.p.items ?? []) as Array<{ label: string }>).map((i) => i.label).join(",");
    await until(() => rows() === "GitHub for this project…", "the palette row");
    tern.type("\r");
    await until(() => screens().includes("GitHub"), "the github screen");
    const view = () => tern.text("layer");
    await until(() => view().includes("Pull request: https://github.com/acme/repo/pull/7"), "the PR");
    expect(view()).toContain("main");
    expect(view()).toContain("1/2 checks passing · failing: e2e");
    expect(view()).toContain("build");
    // The guided tour reads the PR file by file, source first and the lock file last.
    tern.event({ ev: "action", id: "layer.github.body.acts.tour", act: "click" });
    await until(() => screens().includes("Review guide"), "the tour");
    await until(() => view().includes("src/core.ts"), "the first tour file");
    expect(view()).toMatch(/1 of 3 · source/);
    tern.type("]");
    await until(() => view().includes("2 of 3 · tests"), "the second file");
    tern.type("\x1b");
    await until(() => screens().includes("GitHub"), "back to the PR");
    // A new pull request: the form asks the title, then the base (main), then the description, then creates.
    tern.type("n");
    await until(() => tern.nodes.has("layer.github.body.form.field"), "the form");
    tern.type("A change\r");
    await until(() => view().includes("Target branch"), "the base field");
    tern.type("\r");
    await until(() => view().includes("Description"), "the body field");
    tern.type("Why it matters\r");
    await until(() => view().includes("Created the pull request: https://github.com/acme/repo/pull/10"), "the created PR", 15_000);
    const calls = readFileSync(ghCalls, "utf8");
    expect(calls).toContain('"--title","A change"');
    expect(calls).toContain('"--base","main"');
    expect(tern.errors).toEqual([]);
  }, 40_000);
});
