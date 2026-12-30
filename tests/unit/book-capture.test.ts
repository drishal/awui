// Memory capture (server/book/capture*.ts and model.ts): a settled run's new
// turns go to the configured OpenAI-compatible model and its notes and journal
// digest are saved through BookStore, undoable; nothing is sent for an
// acknowledgement, a credential-shaped transcript, an off switch, or a writer,
// side or Board chat; the hourly cap, 429 retry, timeout, second-run slice,
// status without the key, and journal expiry (only while capture has a model).
import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import request from "supertest";
import { afterEach, describe, expect, it, vi } from "vitest";
import { makeTestApp, signedIn, type TestApp } from "../helpers/app.js";
import { openProject, waitUntil } from "../helpers/board.js";
import { copyBookFixture } from "../fixtures/book-fixture.js";
import { expiredDigests, transcriptOf, worthCapturing, readCapture, capturePrompt, ACK, CODING_SYSTEM, JOURNAL_RULES } from "../../src/server/book/capture.js";
import { captureConfigOf, captureUnavailableReason, completeCapture, baseUrlProblem, isPrivateHost } from "../../src/server/book/model.js";

const dirs: string[] = [];
let t: TestApp | null = null;
afterEach(async () => {
  vi.unstubAllEnvs();
  await t?.close();
  t = null;
  while (dirs.length) rmSync(dirs.pop() as string, { recursive: true, force: true });
});

interface FakeModel {
  url: string;
  requests: Array<{ body: string; headers: IncomingMessage["headers"] }>;
  replies: Array<{ status?: number; body?: string; delayMs?: number; contentType?: string }>;
  /** Set to answer every request with this JSON reply, or a function choosing by request number (overrides replies when set). */
  answer?: string | ((n: number, body: string) => { status?: number; body?: string });
  /** Called before a reply is sent, so a test can change config mid-request. */
  beforeReply?: () => void;
  close(): Promise<void>;
}

async function fakeModel(): Promise<FakeModel> {
  const requests: Array<{ body: string; headers: IncomingMessage["headers"] }> = [];
  const replies: FakeModel["replies"] = [];
  const state: FakeModel = {
    url: "",
    requests,
    replies,
    close: async () => {
      await new Promise<void>((resolve) => server.close(() => resolve()));
    },
  };
  const server = createServer((req: IncomingMessage, res: ServerResponse) => {
    let body = "";
    req.on("data", (chunk: Buffer) => {
      body += chunk.toString("utf8");
    });
    req.on("end", () => {
      requests.push({ body, headers: req.headers });
      const n = requests.length;
      state.beforeReply?.();
      const next = replies.shift();
      let chosen: { status?: number; body?: string; contentType?: string } | undefined = next;
      if (typeof state.answer === "function") chosen = state.answer(n, body);
      else if (state.answer !== undefined) chosen = { status: 200, body: state.answer };
      else if (next?.body === undefined && next?.status === undefined) chosen = { status: 200, body: JSON.stringify({ choices: [{ message: { content: "{\"ops\":[],\"journal\":null}" } }] }) };
      const send = () => {
        res.writeHead(chosen?.status ?? 200, { "content-type": chosen?.contentType ?? "application/json" });
        res.end(chosen?.body ?? "");
      };
      if (next?.delayMs) setTimeout(send, next.delayMs);
      else send();
    });
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  state.url = `http://127.0.0.1:${(server.address() as AddressInfo).port}/v1`;
  return state;
}

function modelReply(content: unknown): string {
  return JSON.stringify({ choices: [{ message: { content: typeof content === "string" ? content : JSON.stringify(content) } }] });
}

function captureConfig(baseUrl: string, extra = ""): string {
  return `memory:\n  enabled: true\n  dir: __BOOK__\n  capture:\n    enabled: true\n    model: fake-model\n    base_url: ${JSON.stringify(baseUrl)}\n    api_key: super-secret-capture-key\n${extra}`;
}

interface Open {
  app: TestApp;
  a: Awaited<ReturnType<typeof signedIn>>;
  ws: { id: string; path: string };
  book: string;
  configDir: string;
  chatId: string;
}

async function open(options: { yaml?: (book: string) => string; capture?: Parameters<typeof makeTestApp>[0]; bookFixture?: string } = {}): Promise<Open> {
  const book = options.bookFixture ?? copyBookFixture("awui-capture-book-");
  const configDir = mkdtempSync(path.join(tmpdir(), "awui-capture-config-"));
  dirs.push(book, configDir);
  vi.stubEnv("PI_MEMORY_DIR", "");
  const body = options.yaml ? options.yaml(book) : `memory:\n  enabled: true\n  dir: ${JSON.stringify(book)}\n`;
  writeFileSync(path.join(configDir, "config.yml"), body);
  t = await makeTestApp({ withSettings: true, configDir, ...(options.capture ?? {}) });
  const app = t;
  const a = await signedIn(app);
  const ws = await openProject(app, a);
  const chatId = (await a.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id }).expect(201)).body.chatId as string;
  const chat = app.manager.get(chatId);
  await waitUntil(() => chat.status === "idle");
  return { app, a, ws, book, configDir, chatId };
}

async function say(o: Open, text: string): Promise<void> {
  const chat = o.app.manager.get(o.chatId);
  await chat.send(text, "normal");
  await waitUntil(() => chat.status === "idle");
}

async function waitStatus(o: Open, predicate: (capture: { available: boolean; reason?: string; usedThisHour: number; last?: { outcome: string; notes: number; bullets: number; detail?: string } }) => boolean): Promise<{ available: boolean; reason?: string; usedThisHour: number; last?: { outcome: string; notes: number; bullets: number; detail?: string } }> {
  let last: Awaited<ReturnType<Open["a"]["get"]>> | null = null;
  for (let i = 0; i < 200; i++) {
    last = await o.a.get("/api/memory/status").expect(200);
    const cap = last.body.capture;
    if (predicate(cap)) return cap;
    await new Promise((resolve) => setTimeout(resolve, 25));
  }
  throw new Error(`capture status never matched: ${JSON.stringify(last?.body.capture)}`);
}

describe("pure capture rules", () => {
  it("transcriptOf clips messages, keeps user lines at the 12,000 cap and never sends tool output", () => {
    const items = [
      { kind: "user" as const, id: "u1", text: `${"A".repeat(2500)}` },
      { kind: "assistant" as const, id: "a1", text: "ok", thinking: "", streaming: false },
      { kind: "tool" as const, id: "t1", name: "read", args: "", status: "done" as const, output: "SECRET TOOL OUTPUT", truncated: false, category: "read" as const, summary: "", paths: [] },
      { kind: "tool" as const, id: "t2", name: "read", args: "", status: "done" as const, output: "x", truncated: false, category: "read" as const, summary: "", paths: [] },
      { kind: "user" as const, id: "u2", text: "go ahead" },
    ];
    const t = transcriptOf(items);
    expect(t.text).toContain("User: AAAAA");
    expect(t.text).toContain("…");
    expect(t.text).not.toContain("SECRET TOOL OUTPUT");
    expect(t.text).toContain("[used tools: read]");
    expect(t.userChars).toBe(2500);
    expect(t.toolCalls).toBe(2);
    // Over the cap: every user line survives, the newest others are kept.
    const many = Array.from({ length: 30 }, (_, i) => ({ kind: "assistant" as const, id: `a${i}`, text: `${i} ${"B".repeat(600)}`, thinking: "", streaming: false }));
    const long = transcriptOf([{ kind: "user" as const, id: "u", text: "keep me" }, ...many]);
    expect(long.text.length).toBeLessThanOrEqual(12_001);
    expect(long.text).toContain("User: keep me");
    expect(long.text).toContain("…");
  });

  it("worthCapturing skips ACK only, allows journal-only with tools, and notes from 12 characters", () => {
    expect(ACK.test("go ahead")).toBe(true);
    expect(worthCapturing({ userChars: 0, toolCalls: 0 })).toEqual({ capture: false, notes: false });
    expect(worthCapturing({ userChars: 0, toolCalls: 2 })).toEqual({ capture: true, notes: false });
    expect(worthCapturing({ userChars: 11, toolCalls: 1 })).toEqual({ capture: true, notes: false });
    expect(worthCapturing({ userChars: 12, toolCalls: 0 })).toEqual({ capture: true, notes: true });
  });

  it("readCapture refuses inferred preferences, routes long facts to the digest and clips bullets", () => {
    const reply = JSON.stringify({
      ops: [
        { op: "add", scope: "user", chapter: "preferences", section: "Workflow", text: "The user wants tabs", quote: "not in the transcript" },
        { op: "add", scope: "user", chapter: "preferences", section: "Workflow", text: "The user wants tabs", quote: "tabs over spaces" },
        { op: "add", scope: "project", chapter: "notes", section: "Notes", text: "L".repeat(400) },
      ],
      journal: ["Done: shipped ", "Bearer " + "x".repeat(24), "Next: " + "y".repeat(300)],
    });
    const read = readCapture(reply, { notesOn: true, journalOn: true, transcript: "User: I like tabs over spaces", digest: [] });
    expect(read.refused).toHaveLength(1);
    expect(read.ops).toHaveLength(1);
    expect(read.ops[0]).toMatchObject({ op: "add", section: "Workflow" });
    // The 400-char add was routed to the digest too; the credential-shaped bullet was dropped.
    expect(read.journal).toHaveLength(3);
    expect(read.journal?.[0]).toBe("Done: shipped");
    expect(read.journal?.some((b) => b.includes("Bearer"))).toBe(false);
    expect(read.journal?.[1]?.length).toBe(240);
    expect(read.journal?.[2]).toBe(`${"L".repeat(240 - 1)}…`);
    // An empty journal list never wipes the digest; null keeps it too.
    expect(readCapture('{"ops":[],"journal":[]}', { notesOn: true, journalOn: true, transcript: "" }).journal).toBeUndefined();
  });

  it("capturePrompt keeps pi-book's layout and system prompts", () => {
    const built = capturePrompt({ transcript: "User: hello there friends", project: "proj", notesOn: false, journalOn: true, chapters: [], related: [], digest: ["- 2026-01-01 · Next: x"], date: "2026-02-03" });
    expect(built.system).toContain(CODING_SYSTEM);
    expect(built.system).toContain(JOURNAL_RULES.replace("{max}", "8"));
    expect(built.prompt).toContain("Do not write notes. Reply with JSON only: {\"journal\": [...] or null}");
    expect(built.prompt).toContain("This session's journal digest so far:\n- Next: x");
    expect(built.prompt).not.toContain("Existing chapters");
    expect(built.prompt).toContain("Today: 2026-02-03");
  });

  it("expiredDigests follows the ttl cutoff and 0 keeps everything", () => {
    const entries = [{ date: "2020-01-01" }, { date: "2026-01-15" }];
    expect(expiredDigests(entries, 30, new Date("2026-02-01T00:00:00Z")).map((e) => e.date)).toEqual(["2020-01-01"]);
    expect(expiredDigests(entries, 0, new Date("2026-02-01T00:00:00Z"))).toEqual([]);
  });

  it("captureConfigOf defaults and endpoint rules", () => {
    expect(captureConfigOf(undefined, {})).toMatchObject({ enabled: false, model: "", baseUrl: "", apiKey: null, maxPerHour: 30, ttlDays: 30 });
    expect(captureConfigOf({ enabled: true, model: "m", base_url: "http://127.0.0.1:8080/v1", api_key_env: "MY_KEY" }, { MY_KEY: "abc" }).apiKey).toBe("abc");
    expect(isPrivateHost("127.0.0.1")).toBe(true);
    expect(isPrivateHost("192.168.1.4")).toBe(true);
    expect(isPrivateHost("example.com")).toBe(false);
    expect(baseUrlProblem("http://example.com/v1")).toContain("https");
    expect(baseUrlProblem("http://127.0.0.1:8080/v1")).toBeNull();
    expect(baseUrlProblem("https://api.example.com/v1")).toBeNull();
    expect(captureUnavailableReason(captureConfigOf({}, {}), true)).toContain("off");
    expect(captureUnavailableReason(captureConfigOf({ enabled: true }, {}), true)).toContain("model");
    expect(captureUnavailableReason(captureConfigOf({ enabled: true, model: "m" }, {}), true)).toContain("base_url");
  });

  it("completeCapture retries 429 once and reports errors without the key or body", async () => {
    const seen: string[] = [];
    let n = 0;
    const fetchImpl = async (_url: string, init: { headers: Record<string, string>; body: string }) => {
      seen.push(String(init.headers.authorization));
      n++;
      if (n === 1) return new Response("rate limited body", { status: 429 });
      return new Response(modelReply("{\"ops\":[]}"), { status: 200 });
    };
    const config = captureConfigOf({ enabled: true, model: "m", base_url: "https://api.example.com/v1", api_key: "sk-secret-key" }, {});
    const r = await completeCapture({ config, system: "s", prompt: "p", fetchImpl: fetchImpl as never, retryDelayMs: 1 });
    expect(r.text).toBe("{\"ops\":[]}");
    expect(seen).toEqual(["Bearer sk-secret-key", "Bearer sk-secret-key"]);
    const failing = async () => new Response(`bad body ${"x".repeat(500)}`, { status: 500 });
    await expect(completeCapture({ config, system: "s", prompt: "p", fetchImpl: failing as never, retryDelayMs: 1 })).rejects.toThrow(/HTTP 500/);
    await expect(completeCapture({ config, system: "s", prompt: "p", fetchImpl: failing as never, retryDelayMs: 1 })).rejects.not.toThrow(/sk-secret-key|bad body/);
  });
});

describe("memory capture after a settled run", () => {
  it("saves a note from a settled run, and the change is undoable", async () => {
    const model = await fakeModel();
    model.answer = modelReply({
      ops: [{ op: "add", scope: "user", chapter: "preferences", section: "Storage", text: "The user wants the flock kept on .write.lock.", quote: "flock on .write.lock" }],
      journal: ["Done: added the flock helper", "Next: port the store"],
    });
    const o = await open({ yaml: (book) => captureConfig(model.url).replace("__BOOK__", JSON.stringify(book)) });
    await say(o, "Please keep the flock on .write.lock for the whole store write, that is what I prefer.");
    const cap = await waitStatus(o, (c) => c.last?.outcome === "saved");
    expect(cap.usedThisHour).toBe(1);
    expect(cap.last?.notes).toBe(1);
    expect(model.requests).toHaveLength(1);
    expect(model.requests[0]?.headers.authorization).toBe("Bearer super-secret-capture-key");
    const chapter = readFileSync(path.join(o.book, "user/preferences.md"), "utf8");
    expect(chapter).toContain("The user wants the flock kept on .write.lock.");
    const changes = (await o.a.get("/api/memory/changes").expect(200)).body.changes as Array<{ id: string; rel: string; undone: boolean }>;
    const noteChange = changes.find((c) => c.rel === "user/preferences.md" && !c.undone);
    expect(noteChange).toBeTruthy();
    await o.a.post(`/api/memory/changes/${noteChange?.id}/undo`).expect(200);
    expect(readFileSync(path.join(o.book, "user/preferences.md"), "utf8")).not.toContain("The user wants the flock kept");
    await model.close();
  });

  it("writes the session journal digest for a project chat and records both undo entries", async () => {
    const model = await fakeModel();
    model.answer = modelReply({
      ops: [{ op: "add", scope: "project", chapter: "gotchas", section: "Storage", text: "The store keeps the flock on .write.lock." }],
      journal: ["Done: added the flock helper", "Next: port the store"],
    });
    const o = await open({ yaml: (book) => captureConfig(model.url).replace("__BOOK__", JSON.stringify(book)) });
    const chat = o.app.manager.get(o.chatId);
    if (!chat) throw new Error("chat");
    // A non-temp project path resolves to the "machine" project bucket; use it so the journal is written.
    const fakeChat = {
      chatId: "machine-chat",
      sessionId: "fake:abcd-1234-5678-90ef",
      title: "Store lock chat",
      workspace: { path: "/nonexistent-awui-capture-project" },
      secretValues: () => [],
      snapshot: () => ({
        items: [
          { kind: "user", id: "u1", text: "Please record how the memory book store lock is held." },
          { kind: "assistant", id: "a1", text: "Done.", thinking: "", streaming: false },
        ],
      }),
    } as unknown as typeof chat;
    o.app.app.locals.captureQueue.noteSettled(fakeChat);
    const cap = await waitStatus(o, (c) => c.last?.outcome === "saved");
    expect(cap.last?.notes).toBe(1);
    expect(cap.last?.bullets).toBe(2);
    const project = "machine";
    expect(readFileSync(path.join(o.book, `projects/${project}/gotchas.md`), "utf8")).toContain("The store keeps the flock on .write.lock.");
    const journalPath = path.join(o.book, `projects/${project}/journal.md`);
    const journal = readFileSync(journalPath, "utf8");
    expect(journal).toContain("Done: added the flock helper");
    expect(journal).toContain("Next: port the store");
    expect(journal).toContain("[s:567890ef]");
    const changes = (await o.a.get("/api/memory/changes").expect(200)).body.changes as Array<{ id: string; rel: string; undone: boolean }>;
    const journalChange = changes.find((c) => c.rel === `projects/${project}/journal.md` && !c.undone);
    expect(journalChange).toBeTruthy();
    await o.a.post(`/api/memory/changes/${journalChange?.id}/undo`).expect(200);
    expect(!existsSync(journalPath) || !readFileSync(journalPath, "utf8").includes("Done: added the flock helper")).toBe(true);
    await model.close();
  });

  it("a pasted key in the chat means no request at all", async () => {
    const model = await fakeModel();
    const o = await open({ yaml: (book) => captureConfig(model.url).replace("__BOOK__", JSON.stringify(book)) });
    await say(o, `Here is my token sk-abcdefghijklmnop1234 for the API.`);
    const cap = await waitStatus(o, (c) => c.last?.outcome === "skipped");
    expect(cap.last?.detail).toContain("credential");
    expect(model.requests).toHaveLength(0);
    await model.close();
  });

  it("an acknowledgement with no tools is skipped without a call", async () => {
    const model = await fakeModel();
    const o = await open({ yaml: (book) => captureConfig(model.url).replace("__BOOK__", JSON.stringify(book)) });
    await say(o, "go ahead");
    const cap = await waitStatus(o, (c) => c.last?.outcome === "skipped");
    expect(cap.last?.detail).toContain("acknowledgement");
    expect(model.requests).toHaveLength(0);
    await model.close();
  });

  it("off by default makes no request and says capture is off", async () => {
    const model = await fakeModel();
    const o = await open({ yaml: (book) => `memory:\n  enabled: true\n  dir: ${JSON.stringify(book)}\n` });
    const status = await o.a.get("/api/memory/status").expect(200);
    expect(status.body.capture.available).toBe(false);
    expect(String(status.body.capture.reason)).toContain("capture");
    await say(o, "Remember that the user always prefers tabs over spaces in this project.");
    await new Promise((resolve) => setTimeout(resolve, 100));
    expect(model.requests).toHaveLength(0);
    await model.close();
  });

  it("a second run sends only the new items", async () => {
    const model = await fakeModel();
    model.answer = modelReply({ ops: [], journal: null });
    const o = await open({ yaml: (book) => captureConfig(model.url).replace("__BOOK__", JSON.stringify(book)) });
    await say(o, "First run: the user prefers the cobalt runner for deployment on this project.");
    await waitStatus(o, (c) => c.last?.outcome === "nothing");
    await say(o, "Second run: the user likes the marmoset palette for all of this project's UI.");
    await waitStatus(o, (c) => c.usedThisHour === 2 && c.last?.outcome === "nothing");
    expect(model.requests).toHaveLength(2);
    const second = JSON.parse(model.requests[1]?.body ?? "{}") as { messages: Array<{ role: string; content: string }> };
    const prompt = second.messages[1]?.content ?? "";
    const conversation = prompt.slice(prompt.indexOf("<conversation>"), prompt.indexOf("</conversation>"));
    expect(conversation).toContain("Second run");
    expect(conversation).not.toContain("First run");
    await model.close();
  });

  it("a chat whose marked item is gone (an edited prompt), or resumed with old history, sends its newest turn only", async () => {
    const model = await fakeModel();
    model.answer = modelReply({ ops: [], journal: null });
    const o = await open({ yaml: (book) => captureConfig(model.url).replace("__BOOK__", JSON.stringify(book)) });
    const items = (n: number) => [
      { kind: "user", id: `old-${n}`, text: "An old prompt from before, long enough to capture." },
      { kind: "assistant", id: `olda-${n}`, text: "old answer", thinking: "", streaming: false },
      { kind: "user", id: `u-${n}`, text: `Newest prompt number ${n}, long enough to capture.` },
      { kind: "assistant", id: `a-${n}`, text: "new answer", thinking: "", streaming: false },
    ];
    for (const n of [1, 2]) {
      o.app.app.locals.captureQueue.noteSettled({ chatId: "edited", sessionId: "fake:abcd-1234", title: "t", workspace: { path: "/nonexistent-awui-capture-project" }, secretValues: () => [], snapshot: () => ({ items: items(n) }) });
      await waitUntil(() => model.requests.length === n);
      expect(model.requests[n - 1]?.body).toContain(`Newest prompt number ${n}`);
      expect(model.requests[n - 1]?.body).not.toContain("An old prompt from before");
    }
    await model.close();
  });

  it("a refused key is a failure in the status, not an empty answer", async () => {
    const model = await fakeModel();
    model.replies.push({ status: 401, body: "{}" });
    const o = await open({ yaml: (book) => captureConfig(model.url).replace("__BOOK__", JSON.stringify(book)) });
    await say(o, "This is a long enough user message to be captured with a bad key.");
    expect((await waitStatus(o, (c) => c.last !== undefined)).last).toMatchObject({ outcome: "failed", detail: "The capture model answered HTTP 401." });
    await model.close();
  });

  it("the hourly cap skips past the limit", async () => {
    const model = await fakeModel();
    model.answer = modelReply({ ops: [], journal: null });
    const o = await open({ yaml: (book) => captureConfig(model.url, "    max_per_hour: 1\n").replace("__BOOK__", JSON.stringify(book)) });
    await say(o, "First run with enough user words to be worth capturing.");
    await waitStatus(o, (c) => c.last?.outcome === "nothing");
    await say(o, "Second run with enough user words to be worth capturing again.");
    const cap = await waitStatus(o, (c) => c.last?.outcome === "skipped");
    expect(cap.last?.detail).toContain("hourly capture limit");
    expect(model.requests).toHaveLength(1);
    await model.close();
  });

  it("429 then success still saves the capture", async () => {
    const model = await fakeModel();
    model.replies.push({ status: 429, body: "slow down" });
    model.replies.push({ status: 200, body: modelReply({ ops: [{ op: "add", scope: "user", chapter: "preferences", section: "Style", text: "The user prefers the marmoset palette.", quote: "marmoset palette" }], journal: null }) });
    const o = await open({ yaml: (book) => captureConfig(model.url).replace("__BOOK__", JSON.stringify(book)), capture: { captureRetryDelayMs: 5 } });
    await say(o, "I really prefer the marmoset palette for everything in this project.");
    const cap = await waitStatus(o, (c) => c.last?.outcome === "saved");
    expect(cap.last?.notes).toBe(1);
    expect(model.requests).toHaveLength(2);
    await model.close();
  });

  it("a slow model fails on the timeout without writing anything", async () => {
    const model = await fakeModel();
    // The reply waits longer than the test's shortened timeout.
    const reply = modelReply({ ops: [{ op: "add", scope: "user", chapter: "preferences", section: "Style", text: "The user prefers tabs." }], journal: [] });
    model.replies.push({ delayMs: 300, body: reply });
    const o = await open({ yaml: (book) => captureConfig(model.url).replace("__BOOK__", JSON.stringify(book)), capture: { captureTimeoutMs: 40 } });
    await say(o, "I prefer tabs over spaces in this project's code, please remember that.");
    const cap = await waitStatus(o, (c) => c.last?.outcome === "failed");
    expect(cap.last?.detail).toMatch(/time/i);
    const before = readFileSync(path.join(o.book, "user", "hand-edited.md"), "utf8");
    expect(before).toContain("First fact");
    // The preferences chapter's only bullet stays its original one.
    const prefs = readFileSync(path.join(o.book, "user/preferences.md"), "utf8");
    expect(prefs).not.toContain("The user prefers tabs.");
    await new Promise((resolve) => setTimeout(resolve, 350));
    await model.close();
  });

  it("turned off while the model is answering writes nothing", async () => {
    const model = await fakeModel();
    model.replies.push({ status: 200, body: modelReply({ ops: [{ op: "add", scope: "user", chapter: "preferences", section: "Style", text: "The user prefers the marmoset palette." }], journal: null }) });
    const o = await open({ yaml: (book) => captureConfig(model.url).replace("__BOOK__", JSON.stringify(book)) });
    model.beforeReply = () => {
      writeFileSync(path.join(o.configDir, "config.yml"), `memory:\n  enabled: false\n  dir: ${JSON.stringify(o.book)}\n`);
    };
    await say(o, "I quite like the marmoset palette for this project's user interface.");
    const cap = await waitStatus(o, (c) => c.last?.outcome === "skipped");
    expect(cap.last?.detail).toContain("turned off");
    expect(readFileSync(path.join(o.book, "user/preferences.md"), "utf8")).not.toContain("marmoset palette");
    await model.close();
  });

  it("writer, side and Board chats skip capture", async () => {
    const model = await fakeModel();
    model.answer = modelReply({ ops: [], journal: null });
    const o = await open({ yaml: (book) => captureConfig(model.url).replace("__BOOK__", JSON.stringify(book)) });
    const ws = await o.app.workspaces.get(o.ws.id);
    const writer = await o.app.manager.create(o.app.fake, ws, undefined, { bare: true, purpose: "pr-writer" });
    await writer.send("writer chat has plenty of words for a capture", "normal");
    await waitUntil(() => writer.status === "idle");
    const side = await o.app.manager.create(o.app.fake, ws, undefined, {
      bare: true,
      side: { id: "side-1", parentSessionId: "fake:parent", parentChatId: null, readOnly: false, contextMode: "brief", anchorTurn: null, throughTurn: 0, inheritedTurns: 0, createdAt: Date.now(), toolActivity: false },
    });
    await side.send("side chat has plenty of words for a capture", "normal");
    await waitUntil(() => side.status === "idle");
    const owner = { kind: "room" as const, roomId: "room-1", membershipId: "member-1" };
    const boardChat = await o.app.manager.create(o.app.fake, ws, owner);
    await boardChat.send("board chat has plenty of words for a capture", "normal");
    await waitUntil(() => boardChat.status === "idle");
    await new Promise((resolve) => setTimeout(resolve, 100));
    expect(model.requests).toHaveLength(0);
    await model.close();
  });

  it("status never holds the key, and settings read it back as a flag", async () => {
    const model = await fakeModel();
    const o = await open({ yaml: (book) => captureConfig(model.url).replace("__BOOK__", JSON.stringify(book)) });
    const status = await o.a.get("/api/memory/status").expect(200);
    expect(JSON.stringify(status.body)).not.toContain("super-secret-capture-key");
    const settings = await o.a.get("/api/settings").expect(200);
    expect(settings.body.values.memoryCaptureHasKey).toBe(true);
    expect(JSON.stringify(settings.body.values)).not.toContain("super-secret-capture-key");
    await model.close();
  });

  it("an acknowledgement run with tools rewrites the digest and writes no notes", async () => {
    const model = await fakeModel();
    model.answer = modelReply({
      ops: [{ op: "add", scope: "user", chapter: "preferences", section: "Workflow", text: "The user wants tabs.", quote: "tabs" }],
      journal: ["Done: shipped the ack-run fix"],
    });
    const o = await open({ yaml: (book) => captureConfig(model.url).replace("__BOOK__", JSON.stringify(book)) });
    const chat = o.app.manager.get(o.chatId);
    if (!chat) throw new Error("chat");
    const ackChat = {
      chatId: "ack-chat",
      sessionId: "fake:abcd-1234-5678-90ef",
      title: "go ahead",
      workspace: { path: "/nonexistent-awui-capture-project" },
      secretValues: () => [],
      snapshot: () => ({
        items: [
          { kind: "user", id: "u1", text: "go ahead" },
          { kind: "tool", id: "t1", name: "bash", args: "", status: "done", output: "ok", truncated: false, category: "command", summary: "", paths: [] },
          { kind: "assistant", id: "a1", text: "done", thinking: "", streaming: false },
        ],
      }),
    } as unknown as typeof chat;
    o.app.app.locals.captureQueue.noteSettled(ackChat);
    const cap = await waitStatus(o, (c) => c.last?.outcome === "saved");
    expect(cap.last?.notes).toBe(0);
    expect(cap.last?.bullets).toBe(1);
    expect(model.requests).toHaveLength(1);
    const sent = JSON.parse(model.requests[0]?.body ?? "{}") as { messages: Array<{ role: string; content: string }> };
    expect(sent.messages[1]?.content).toContain("Do not write notes. Reply with JSON only: {\"journal\": [...] or null}");
    expect(readFileSync(path.join(o.book, "user/preferences.md"), "utf8")).not.toContain("The user wants tabs.");
    expect(readFileSync(path.join(o.book, "projects/machine/journal.md"), "utf8")).toContain("Done: shipped the ack-run fix");
    await model.close();
  });

  it("a 5xx answer is retried once, and a redirect is refused without following it", async () => {
    const model = await fakeModel();
    model.replies.push({ status: 503, body: "busy" });
    model.replies.push({ status: 200, body: modelReply({ ops: [], journal: null }) });
    const o = await open({ yaml: (book) => captureConfig(model.url).replace("__BOOK__", JSON.stringify(book)), capture: { captureRetryDelayMs: 5 } });
    await say(o, "This is a long enough user message to be captured after a retry.");
    await waitStatus(o, (c) => c.last?.outcome === "nothing");
    expect(model.requests).toHaveLength(2);
    const redirect = await completeCapture({
      config: captureConfigOf({ enabled: true, model: "m", base_url: "https://api.example.com/v1" }, {}),
      system: "s",
      prompt: "p",
      timeoutMs: 500,
      retryDelayMs: 1,
      fetchImpl: (async () => new Response(null, { status: 302, headers: { location: "https://elsewhere.example/v1" } })) as never,
    }).catch((error: unknown) => error as Error);
    expect(String((redirect as Error).message)).toContain("redirect");
    await model.close();
  });

  it("only a client on this machine may change the capture settings", async () => {
    const model = await fakeModel();
    const o = await open({ yaml: (book) => captureConfig(model.url).replace("__BOOK__", JSON.stringify(book)), capture: { withPassword: true } });
    const saved = await o.a.put("/api/settings").send({ memoryCaptureModel: "second-model", memoryCaptureMaxPerHour: 5, memoryCaptureTtlDays: 0 }).expect(200);
    expect(saved.body.values.memoryCaptureModel).toBe("second-model");
    expect(saved.body.values.memoryCaptureMaxPerHour).toBe(5);
    expect(saved.body.values.memoryCaptureTtlDays).toBe(0);
    expect(saved.body.values.memoryCaptureHasKey).toBe(true);
    // A blank key save keeps the stored key; "-" clears it.
    const blank = await o.a.put("/api/settings").send({ memoryCaptureApiKey: "" }).expect(200);
    expect(blank.body.values.memoryCaptureHasKey).toBe(true);
    const cleared = await o.a.put("/api/settings").send({ memoryCaptureApiKey: "-" }).expect(200);
    expect(cleared.body.values.memoryCaptureHasKey).toBe(false);
    // A proxied request is not on this machine: even signed in, the capture fields are refused.
    const login = await request(o.app.server).post("/api/login").set("X-Forwarded-For", "10.0.0.9").send({ username: "alice", password: "correct horse battery" });
    expect(login.status).toBe(200);
    const cookie = String((login.headers["set-cookie"] as string[] | undefined)?.[0]?.split(";")[0] ?? "");
    const proxied = await request(o.app.server).put("/api/settings").set("X-Forwarded-For", "10.0.0.9").set("Cookie", cookie).send({ memoryCaptureModel: "other" });
    expect(proxied.status).toBe(403);
    expect(proxied.body.code).toBe("local_only");
    await model.close();
  });
});

describe("journal expiry", () => {
  const NON_SCRATCH = "/nonexistent-awui-expiry-project";

  it("without a model, old digests stay: memory alone never deletes what Pi wrote", async () => {
    const book = copyBookFixture("awui-expiry-book-");
    const journalPath = path.join(book, "projects/machine/journal.md");
    mkdirSync(path.join(book, "projects/machine"), { recursive: true });
    writeFileSync(journalPath, "---\nsummary: Recent sessions — what was done, tried and left open (expires)\n---\n# Journal\n\n## 2020-01-01 · Old session [s:old00001]\n- 2020-01-01 · Done: old work.\n");
    const o = await open({ yaml: () => `memory:\n  enabled: true\n  dir: ${JSON.stringify(book)}\n`, bookFixture: book });
    const memory = o.app.manager.memory;
    expect(memory).toBeTruthy();
    memory?.recallFor("which palette do I like", { cwd: NON_SCRATCH, nativeId: null });
    // The pass starts and drops within the call when it runs at all, so nothing is left to wait for.
    expect(readFileSync(journalPath, "utf8")).toContain("Old session");
  });

  it("with a model, promotion runs first and a failed promotion keeps the digests", async () => {
    const book = copyBookFixture("awui-expiry-promote-");
    const journalPath = path.join(book, "projects/machine/journal.md");
    mkdirSync(path.join(book, "projects/machine"), { recursive: true });
    const oldJournal = "---\nsummary: Recent sessions — what was done, tried and left open (expires)\n---\n# Journal\n\n## 2020-01-01 · Old session [s:old00001]\n- 2020-01-01 · Next: verify.\n";
    writeFileSync(journalPath, oldJournal);
    const first = await fakeModel();
    // "offline" is not valid JSON -> readPromotion throws -> digests stay.
    first.answer = modelReply("offline");
    const o = await open({ yaml: (b) => captureConfig(first.url).replace("__BOOK__", JSON.stringify(b)), bookFixture: book });
    o.app.manager.memory?.recallFor("which palette do I like", { cwd: NON_SCRATCH, nativeId: null });
    await waitUntil(() => first.requests.length >= 1);
    await new Promise((resolve) => setTimeout(resolve, 150));
    expect(readFileSync(journalPath, "utf8")).toContain("Old session");
    await first.close();
    // A new server start with a valid reply promotes and drops it.
    const second = await fakeModel();
    second.answer = modelReply({ ops: [{ op: "add", scope: "project", chapter: "decisions", section: "Storage", text: "Keep the verify step." }] });
    await t?.close();
    t = null;
    const o2 = await open({ yaml: (b) => captureConfig(second.url).replace("__BOOK__", JSON.stringify(b)), bookFixture: book });
    // A non-scratch folder gives the project id "machine"; recall triggers the expiry pass once.
    o2.app.manager.memory?.recallFor("which palette do I like", { cwd: NON_SCRATCH, nativeId: null });
    await waitUntil(() => !readFileSync(journalPath, "utf8").includes("Old session"));
    const decisions = readFileSync(path.join(book, "projects/machine/decisions.md"), "utf8");
    expect(decisions).toContain("Keep the verify step.");
    // A change entry makes the expiry undoable too.
    const changes = (await o2.a.get("/api/memory/changes").expect(200)).body.changes as Array<{ rel: string; note: string; undone: boolean }>;
    expect(changes.some((c) => c.rel === "projects/machine/journal.md" && c.note.includes("expired 1"))).toBe(true);
    await second.close();
  });
});
