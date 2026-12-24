import { DatabaseSync } from "node:sqlite";
import { spawn, type ChildProcess } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import path from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { Chat } from "../../src/server/chats/chat.js";
import { HermesAdapter, liveHermesLinks } from "../../src/server/harness/hermes.js";
import { isHandoffUnsupported, toSeed } from "../../src/server/harness/handoff.js";
import { gatewayVerdict } from "../../src/server/harness/hermes-gateway.js";
import type { WorkspaceInfo } from "../../src/shared/protocol.js";
import { tempDir } from "../helpers/app.js";

// Attaching, rather than starting a gateway of our own: the scripted gateway fixture
// serves a home's control socket and /api/ws — translating the canonical session wire
// onto the same scripts the stdio fake runs — so a test drives the real client path
// without a real Hermes: identify → ticket → upgrade → canonical verbs. The launcher
// points nowhere, so anything that fell back to starting a child would fail loudly
// instead of quietly passing.
const gatewayScript = path.join(import.meta.dirname, "..", "fixtures", "fake-hermes-gateway.mjs");
chmodSync(gatewayScript, 0o755);
const attachScript = path.join(import.meta.dirname, "..", "fixtures", "fake-hermes-attach.mjs");
chmodSync(attachScript, 0o755);

let home: string;
let project: string;
let state: string;
let gateway: ChildProcess | null = null;
let adapter: HermesAdapter;
const savedHome = process.env.HERMES_HOME;
const savedState = process.env.FAKE_HERMES_STATE;

beforeEach(async () => {
  home = tempDir("awui-hermes-gateway-");
  project = path.join(home, "proj");
  mkdirSync(project);
  state = path.join(home, "state.json");
  writeFileSync(
    state,
    JSON.stringify({
      spawns: [],
      rows: [{ id: "20261002_120000_fake1", title: "Fake Hermes session", cwd: project, last_active: 1790921090, message_count: 3 }],
    }),
  );
  process.env.HERMES_HOME = home;
  process.env.FAKE_HERMES_STATE = state;
  adapter = new HermesAdapter({ launcher: path.join(home, "no-such-hermes") });
  gateway = spawn(process.execPath, [gatewayScript, home], { stdio: ["ignore", "pipe", "inherit"] });
  await new Promise<void>((resolve, reject) => {
    gateway?.stdout?.once("data", () => resolve());
    setTimeout(() => reject(new Error("the scripted gateway did not start")), 8_000);
  });
});

afterEach(async () => {
  await adapter.shutdown();
  gateway?.kill("SIGKILL");
  gateway = null;
  expect(liveHermesLinks()).toBe(0);
  if (savedHome === undefined) delete process.env.HERMES_HOME;
  else process.env.HERMES_HOME = savedHome;
  if (savedState === undefined) delete process.env.FAKE_HERMES_STATE;
  else process.env.FAKE_HERMES_STATE = savedState;
});

const canonical = (): { name: string; params: Record<string, unknown> }[] => {
  try {
    const calls = JSON.parse(readFileSync(`${state}.canonical.json`, "utf8"));
    return Array.isArray(calls) ? calls : [];
  } catch {
    return [];
  }
};

async function until(predicate: () => boolean, ms = 8000) {
  const start = Date.now();
  while (!predicate()) {
    if (Date.now() - start > ms) throw new Error("timeout");
    await new Promise((r) => setTimeout(r, 10));
  }
}

// A held turn's first words: by then its events have moved the link to the execution's generation, the fence a steer carries.
// (A steer sent before that carries the older one, which the owner refuses: the chat says so and queues the text as a follow-up.)
const turnStarted = (chat: Chat) => until(() => chat.snapshot().items.some((i) => i.kind === "assistant" && i.text.startsWith("holding")));

async function openChat() {
  const live = await adapter.openChat({ cwd: project });
  const ws: WorkspaceInfo = { id: "w", path: project, name: "proj" };
  return { live, chat: await Chat.open("c1", adapter, ws, live) };
}

describe("a Hermes home whose gateway is running", () => {
  it("takes the version from the CLI when the gateway does not name one", async () => {
    gateway?.kill("SIGKILL");
    gateway = spawn(process.execPath, [gatewayScript, home], { stdio: ["ignore", "pipe", "inherit"], env: { ...process.env, FAKE_HERMES_NO_VERSION: "1" } });
    await new Promise<void>((resolve, reject) => {
      gateway?.stdout?.once("data", () => resolve());
      setTimeout(() => reject(new Error("the scripted gateway did not start")), 8_000);
    });
    const launcher = path.join(home, "hermes-with-version");
    writeFileSync(launcher, `#!/bin/sh\ncase "$1" in\n  --version) echo "Hermes Agent v2.0.0 (2026.9.24) · upstream abc" ;;\n  *) exit 1 ;;\nesac\n`);
    chmodSync(launcher, 0o755);
    const found = await new HermesAdapter({ launcher }).discover();
    expect(found).toMatchObject({ available: true, version: "2.0.0", versionDetail: expect.stringContaining("gateway fakesha1") });
  });

  it("reads availability and the version from the gateway itself, with no CLI to fall back on", async () => {
    const found = await adapter.discover();
    expect(found).toMatchObject({ available: true, version: "1.2.3", versionDetail: "1.2.3 · gateway fakesha1" });
    // A running owner is the normal state now: chats ride it too, so nothing is warned about.
    expect(found.warnings).toEqual([]);
    expect(liveHermesLinks()).toBe(0);
  });

  it("reads session rows through the attachment", async () => {
    const rows = await adapter.listRecentSessions(5);
    expect(rows.map((row) => row.nativeId)).toEqual(["20261002_120000_fake1"]);
    expect(rows[0]).toMatchObject({ title: "Fake Hermes session", cwd: project });
    // One short-lived attachment per read, and nothing of ours left behind.
    expect(liveHermesLinks()).toBe(0);
  });

  it("reads a project's sessions and its models over the attachment", async () => {
    expect((await adapter.listSessions(project)).map((row) => row.nativeId)).toEqual(["20261002_120000_fake1"]);
    expect((await adapter.listModels(project, true)).map((model) => model.key)).toEqual(["fake/fake-model", "fake/fake-mini", "fake/fake-contributor"]);
    expect(liveHermesLinks()).toBe(0);
  });

  it("reads a session's own rows, so a chat opens before its gateway does", async () => {
    // A chat opened and left unused has no rows, but its session is this folder's: the deferred
    // resume shows an empty transcript and opens it, instead of refusing it as unknown.
    const fresh = await adapter.openChat({ cwd: project });
    const nativeId = fresh.nativeId as string;
    expect(await adapter.readTranscript({ cwd: project, nativeId })).toEqual({ items: [], title: "Fake Hermes session" });
    await fresh.dispose();
    // The gateway resolves a session by id alone, so another folder must not read it here: null
    // sends the manager to its session-list guard, which says exactly that.
    expect(await adapter.readTranscript({ cwd: "/", nativeId })).toBeNull();
    expect(liveHermesLinks()).toBe(0);
  });

  it("runs a chat on the gateway: create, submit with an input id, stream, settle", async () => {
    const { chat, live } = await openChat();
    expect(live.nativeId).toBe("20261002_120000_fake1");
    await chat.send("hello there", "normal");
    await until(() => chat.status === "idle");
    const assistant = chat.snapshot().items.find((i) => i.kind === "assistant");
    expect(assistant).toMatchObject({ text: "hermes says hello there", streaming: false });
    const names = canonical().map((call) => call.name);
    expect(names).toEqual(expect.arrayContaining(["runtime.describe", "session.create", "prompt.submit"]));
    const create = canonical().find((call) => call.name === "session.create");
    expect(create?.params).toMatchObject({ source: "gui", cwd: project });
    expect(create?.params.request_id).toEqual(expect.any(String));
    const submit = canonical().find((call) => call.name === "prompt.submit");
    expect(submit?.params).toMatchObject({ session_id: "4242", text: "hello there", queued: true });
    expect(submit?.params.input_id).toEqual(expect.any(String));
  });

  it("seeds a canonical session without a turn and keeps the rows on reopen", async () => {
    const seed = toSeed(
      [
        { kind: "user", id: "u1", text: "first question" },
        { kind: "tool", id: "t1", name: "bash", args: "{}", status: "done", output: "out", truncated: false, category: "command", summary: "ls", paths: [] },
        { kind: "assistant", id: "a1", text: "answer", thinking: "thought", streaming: false },
      ],
      { title: "Seeded chat" },
    );
    const live = await adapter.seedChat({ cwd: project, seed });
    const create = canonical().find((call) => call.name === "session.create");
    expect(create?.params).toMatchObject({ source: "gui", cwd: project });
    expect(create?.params.messages).toEqual([
      { role: "user", content: "first question" },
      { role: "assistant", content: "[Handed off from another harness] bash: ls\nout" },
      { role: "assistant", content: "thought\n\nanswer" },
    ]);
    expect(live.title).toBe("Seeded chat");
    expect((await live.history()).map((i) => i.kind)).toEqual(["user", "tool", "assistant"]);
    expect(canonical().filter((call) => call.name === "prompt.submit")).toHaveLength(0);
    const nativeId = live.nativeId as string;
    await live.dispose();
    const reopened = await adapter.openChat({ cwd: project, resumeNativeId: nativeId });
    expect(reopened.nativeId).toBe(nativeId);
    expect((await reopened.history()).map((i) => i.kind)).toEqual(["user", "tool", "assistant"]);
    await reopened.dispose();
  });

  it("refuses a seed with the handoff marker, creating nothing, when the gateway's create takes no rows", async () => {
    writeFileSync(path.join(home, "no-create-messages"), "");
    const seed = toSeed([{ kind: "user", id: "u1", text: "first question" }, { kind: "assistant", id: "a1", text: "answer", thinking: "", streaming: false }], {});
    const failure = await adapter.seedChat({ cwd: project, seed }).then(() => null, (error: unknown) => error);
    expect(isHandoffUnsupported(failure)).toBe(true);
    expect(canonical().filter((call) => call.name === "session.create")).toHaveLength(0);
  });

  it("steers with session.steer, fenced to the running execution and with no input id", async () => {
    const { chat } = await openChat();
    await chat.send("hold please", "normal");
    await turnStarted(chat);
    await chat.send("use the other file", "steer");
    const steer = canonical().filter((call) => call.name === "session.steer");
    expect(steer).toHaveLength(1);
    // The generation the turn's events carry: the one the owner would otherwise refuse as stale.
    expect(steer[0]?.params).toEqual({ session_id: "4242", text: "use the other file", execution_generation: 1 });
    expect(canonical().filter((call) => call.name === "prompt.submit")).toHaveLength(1);
    await until(() => chat.status === "idle");
  });

  it("shows an accepted steer at once as a row inside the run, never as a pending Steering entry", async () => {
    const { chat } = await openChat();
    // A turn held open on an approval: it is still going when the steer arrives, so the row can be read.
    await chat.send("ask please", "normal");
    await until(() => chat.snapshot().pending.length === 1);
    await chat.send("use the other file", "steer");
    await until(() => chat.snapshot().items.some((i) => i.kind === "user" && i.text === "use the other file"));
    // A correction inside the run, shown at once (Hermes Desktop's inline note) and marked as one: a
    // pending list could only clear at the turn's end and would outlive the model's reading of it.
    expect(chat.snapshot().items.find((i) => i.kind === "user" && i.text === "use the other file")).toMatchObject({ interjected: true });
    expect(chat.snapshot().queue).toEqual({ steering: [], followUp: [] });
    const steer = canonical().filter((call) => call.name === "session.steer");
    expect(steer).toHaveLength(1);
    expect(steer[0]?.params).toMatchObject({ session_id: "4242", text: "use the other file", execution_generation: expect.any(Number) });
    expect(canonical().filter((call) => call.name === "prompt.submit")).toHaveLength(1);
    const request = chat.snapshot().pending[0];
    expect(chat.answer(request?.id as string, { kind: "select", value: "once" })).toContain("once");
    await until(() => chat.status === "idle");
    // The row stays where it joined the turn; the turn's end changes nothing about it.
    expect(chat.snapshot().items.filter((i) => i.kind === "user" && i.text === "use the other file")).toHaveLength(1);
    expect(chat.snapshot().queue).toEqual({ steering: [], followUp: [] });
  });

  it("lists a follow-up until its own turn starts, then opens that turn with its user row", async () => {
    const { chat } = await openChat();
    await chat.send("ask please", "normal");
    await until(() => chat.snapshot().pending.length === 1);
    // With a picture: the list shows only the text, and the row that opens the turn shows the count.
    await chat.send("and then this", "followUp", [{ mimeType: "image/png", data: "iVBORw0KGgo=" }]);
    expect(chat.snapshot().queue).toEqual({ ids: expect.any(Array), steering: [], followUp: ["and then this"] });
    expect(chat.snapshot().items.some((i) => i.kind === "user" && i.text === "and then this")).toBe(false);
    const request = chat.snapshot().pending[0];
    chat.answer(request?.id as string, { kind: "select", value: "once" });
    await until(() => chat.snapshot().items.some((i) => i.kind === "user" && i.text === "and then this"));
    // The turn that prompt opens carries its row: it is a prompt, not an interjection of the one before.
    expect(chat.snapshot().items.some((i) => i.kind === "user" && i.text === "and then this" && i.interjected === true)).toBe(false);
    // The picture count survives the wait: the row shows the images the prompt carried.
    expect(chat.snapshot().items.some((i) => i.kind === "user" && i.text === "and then this" && i.imageCount === 1 && (i.images?.length ?? 0) === 1)).toBe(true);
    expect(chat.snapshot().queue.followUp).toEqual([]);
    await until(() => chat.status === "idle");
  });

  it("queues a steer the owner rejects as a visible follow-up, and says the steer was not taken", async () => {
    const { chat } = await openChat();
    await chat.send("ask please", "normal");
    await until(() => chat.snapshot().pending.length === 1);
    await chat.send("reject this", "steer");
    await chat.send("and then this", "followUp");
    const submits = canonical().filter((call) => call.name === "prompt.submit");
    expect(submits.map((call) => [call.params.text, call.params.queued])).toEqual([["ask please", true], ["reject this", true], ["and then this", true]]);
    // Never a silent demotion: the text waits as a follow-up and the chat says the steer was refused.
    expect(chat.snapshot().queue).toEqual({ ids: expect.any(Array), steering: [], followUp: ["reject this", "and then this"] });
    expect(chat.snapshot().items.some((i) => i.kind === "notice" && i.level === "warning" && i.text.includes("Could not steer"))).toBe(true);
    expect(chat.snapshot().items.some((i) => i.kind === "user" && i.text === "reject this")).toBe(false);
    const request = chat.snapshot().pending[0];
    chat.answer(request?.id as string, { kind: "select", value: "once" });
    await until(() => chat.snapshot().items.some((i) => i.kind === "assistant" && i.text === "hermes says and then this"));
    await until(() => chat.status === "idle");
    expect(chat.snapshot().queue).toEqual({ steering: [], followUp: [] });
  });

  it("asks the session to stream its reasoning on create and on resume", async () => {
    const created = await adapter.openChat({ cwd: project });
    const nativeId = created.nativeId;
    expect(nativeId).toBe("20261002_120000_fake1");
    await created.dispose();
    if (!nativeId) throw new Error("the created chat has no session id");
    const resumed = await adapter.openChat({ cwd: project, resumeNativeId: nativeId });
    await resumed.dispose();
    const shows = canonical().filter((call) => call.name === "config.set" && call.params.key === "show_reasoning");
    expect(shows.map((call) => call.params)).toEqual([
      { session_id: "4242", key: "show_reasoning", value: "1" },
      { session_id: "4242", key: "show_reasoning", value: "1" },
    ]);
    const names = canonical().map((call) => call.name);
    expect(names.indexOf("session.create")).toBeLessThan(names.indexOf("config.set"));
    expect(names.indexOf("session.resume")).toBeLessThan(names.lastIndexOf("config.set"));
  });

  it("turns a gateway approval event into a card and its answer into approval.respond", async () => {
    const { chat } = await openChat();
    await chat.send("ask please", "normal");
    await until(() => chat.snapshot().pending.length === 1);
    const request = chat.snapshot().pending[0];
    expect(request).toMatchObject({ kind: "select", options: ["once", "session", "always", "deny"] });
    expect(chat.answer(request?.id as string, { kind: "select", value: "once" })).toContain("once");
    await until(() => chat.status === "idle");
    const respond = canonical().find((call) => call.name === "approval.respond");
    expect(resend(respond)).toMatchObject({ choice: "once", prompt_id: expect.any(String), execution_generation: expect.any(Number) });
    // The run continued past the approval to its answer.
    const assistant = chat.snapshot().items.find((i) => i.kind === "assistant");
    expect(assistant).toMatchObject({ text: "hermes says ask please" });
  });

  it("answers a sudo request with the viewer's response frame, never a canonical verb", async () => {
    const { chat } = await openChat();
    await chat.send("sudo please", "normal");
    await until(() => chat.snapshot().pending.length === 1);
    const request = chat.snapshot().pending[0];
    expect(request).toMatchObject({ kind: "input", secret: true, title: "Sudo password" });
    expect(chat.answer(request?.id as string, { kind: "input", value: "hunter2" })).toBe("Answered");
    await until(() => chat.status === "idle");
    // The owner settles a raw `srq-…` response frame and sends no reply; the password itself stays off the recording.
    expect(canonical().find((call) => call.name === "response")?.params).toMatchObject({ id: "srq-sudo-1", hasValue: true });
    expect(JSON.stringify(canonical())).not.toContain("hunter2");
    expect(JSON.parse(readFileSync(state, "utf8")).sudoAnswers).toEqual(["hunter2"]);
    expect(canonical().some((call) => call.name === "sudo.respond")).toBe(false);
  });

  it("sends model and reasoning changes as fenced session mutations", async () => {
    const { chat, live } = await openChat();
    await chat.setConfig({ model: "fake/fake-mini" });
    await chat.setConfig({ thinkingLevel: "xhigh" });
    const model = canonical().find((call) => call.name === "session.mutate" && call.params.operation === "model");
    expect(model?.params).toMatchObject({ expected_generation: expect.any(Number), expected_revision: expect.any(Number), payload: { model: "fake-mini", provider: "fake" } });
    const reasoning = canonical().find((call) => call.name === "session.mutate" && call.params.operation === "reasoning");
    expect(reasoning?.params.payload).toEqual({ effort: "xhigh" });
    await chat.send("whoami", "normal");
    await until(() => chat.status === "idle");
    const assistant = chat.snapshot().items.find((i) => i.kind === "assistant");
    expect(assistant).toMatchObject({ text: "on fake as fake-mini" });
    expect(await live.getUsage()).toMatchObject({ turns: 1 });
  });

  it("asks before a guarded model pick and commits it only on Approve", async () => {
    const { chat } = await openChat();
    await chat.setConfig({ model: "fake/fake-contributor" });
    // The refusal wrote nothing: the chat still runs the model it was on.
    expect(chat.snapshot().config.model).toBe("fake/fake-model");
    await until(() => chat.snapshot().pending.length === 1);
    const request = chat.snapshot().pending[0];
    expect(request).toMatchObject({ kind: "confirm", title: "Switch to fake-contributor?", message: expect.stringContaining("TRAINS ON YOUR DATA") });
    expect(chat.answer(request?.id as string, { kind: "confirm", confirmed: true })).toBe("Approved");
    await until(() => chat.snapshot().config.model === "fake/fake-contributor");
    const models = canonical().filter((call) => call.name === "session.mutate" && call.params.operation === "model");
    expect(models.at(-1)?.params.payload).toMatchObject({ model: "fake-contributor", provider: "fake", confirm: "tok-fake-contributor" });
  });

  it("keeps the model when the guarded pick is denied", async () => {
    const { chat } = await openChat();
    await chat.setConfig({ model: "fake/fake-contributor" });
    await until(() => chat.snapshot().pending.length === 1);
    const request = chat.snapshot().pending[0];
    expect(chat.answer(request?.id as string, { kind: "confirm", confirmed: false })).toBe("Denied");
    // A denial sends nothing: the refused attempt is the only model mutation on the wire.
    expect(chat.snapshot().config.model).toBe("fake/fake-model");
    const models = canonical().filter((call) => call.name === "session.mutate" && call.params.operation === "model");
    expect(models).toHaveLength(1);
    expect(models[0]?.params.payload).toEqual({ model: "fake-contributor", provider: "fake" });
  });

  it("changes the model after a turn, when the owner has moved the execution generation", async () => {
    const { chat } = await openChat();
    await chat.send("hello there", "normal");
    await until(() => chat.status === "idle");
    // The turn's start moved the generation past the one the submit receipt named; the change presents the current one.
    await chat.setConfig({ model: "fake/fake-mini" });
    expect(chat.snapshot().config.model).toBe("fake/fake-mini");
    const models = canonical().filter((call) => call.name === "session.mutate" && call.params.operation === "model");
    expect(models).toHaveLength(1);
    await chat.send("whoami", "normal");
    await until(() => chat.status === "idle" && chat.snapshot().items.filter((i) => i.kind === "assistant").length === 2);
    expect(chat.snapshot().items.filter((i) => i.kind === "assistant").at(-1)).toMatchObject({ text: "on fake as fake-mini" });
  });

  it("retries a model change once at the fences a stale-revision refusal names", async () => {
    const { chat } = await openChat();
    await chat.send("silentrename now", "normal");
    await until(() => chat.status === "idle");
    // The revision moved with no event this client saw: the first attempt is refused, the retry presents the owner's.
    await chat.setConfig({ model: "fake/fake-mini" });
    expect(chat.snapshot().config.model).toBe("fake/fake-mini");
    const models = canonical().filter((call) => call.name === "session.mutate" && call.params.operation === "model");
    expect(models).toHaveLength(2);
    expect(Number(models[1]?.params.expected_revision)).toBe(Number(models[0]?.params.expected_revision) + 1);
  });

  it("rewinds with a mutation before the reworded prompt", async () => {
    const { chat } = await openChat();
    for (const text of ["one", "two", "three"]) {
      await chat.send(text, "normal");
      await until(() => chat.status === "idle");
    }
    await chat.rewind(2, "two, reworded");
    await until(() => chat.status === "idle");
    const users = chat.snapshot().items.flatMap((i) => (i.kind === "user" ? [i.text] : []));
    expect(users).toEqual(["one", "two, reworded"]);
    const calls = canonical();
    const rewind = calls.findIndex((call) => call.name === "session.mutate" && call.params.operation === "rewind");
    expect(rewind).toBeGreaterThanOrEqual(0);
    expect(calls[rewind]?.params.payload).toEqual({ target_message_id: expect.any(Number) });
    // The new prompt is submitted after the cut.
    expect(calls.map((call) => call.name).lastIndexOf("prompt.submit")).toBeGreaterThan(rewind);
  });

  it("detaches on close and never ends the gateway's session", async () => {
    const { chat } = await openChat();
    await chat.dispose("Closed by user");
    const names = canonical().map((call) => call.name);
    expect(names).toContain("session.detach");
    expect(names).not.toContain("session.close");
    // end_reason closes the conversation. Leaving is a detach without one.
    expect(canonical().filter((call) => call.name === "session.detach").every((call) => call.params.end_reason === undefined)).toBe(true);
  });

  it("shows a resumed transcript with the tool output the gateway leaves out", async () => {
    const db = new DatabaseSync(path.join(home, "state.db"));
    db.exec("CREATE TABLE messages (id INTEGER PRIMARY KEY, session_id TEXT, role TEXT, content TEXT, tool_call_id TEXT, timestamp REAL)");
    db.prepare("INSERT INTO messages (session_id, role, content, tool_call_id, timestamp) VALUES (?, 'tool', 'file.txt', 't1', 1)").run("20261002_120000_fake1");
    db.close();
    const { chat, live } = await openChat();
    await chat.send("tool please", "normal");
    await until(() => chat.status === "idle");
    const items = await live.history();
    expect(items.find((item) => item.kind === "user")).toMatchObject({ text: "tool please" });
    expect(items.find((item) => item.kind === "tool")).toMatchObject({ name: "read", output: "file.txt", summary: "README.md" });
    const assistant = items.find((item) => item.kind === "assistant");
    expect(assistant && assistant.kind === "assistant" ? assistant.text : "").toContain("hermes says tool please");
  });

  it("shows a session the gateway will not mount from state.db, and says so", async () => {
    const db = new DatabaseSync(path.join(home, "state.db"));
    db.exec("CREATE TABLE sessions (id TEXT PRIMARY KEY, cwd TEXT, title TEXT); CREATE TABLE messages (id INTEGER PRIMARY KEY, session_id TEXT, role TEXT, content TEXT, tool_name TEXT, tool_call_id TEXT, tool_calls TEXT, reasoning TEXT, timestamp REAL, active INTEGER)");
    db.prepare("INSERT INTO sessions (id, cwd, title) VALUES (?, ?, ?)").run("refused-webui", project, "Old awui chat");
    db.prepare("INSERT INTO messages (session_id, role, content, timestamp, active) VALUES (?, ?, ?, ?, ?)").run("refused-webui", "user", "hello from the store", 1, 1);
    db.close();
    const transcript = await adapter.readTranscript({ cwd: project, nativeId: "refused-webui" });
    expect(transcript?.title).toBe("Old awui chat");
    expect(transcript?.items.find((item) => item.kind === "user")).toMatchObject({ text: "hello from the store" });
    // Another folder is not this workspace's to open.
    expect(await adapter.readTranscript({ cwd: "/", nativeId: "refused-webui" })).toBeNull();
    await expect(adapter.openChat({ cwd: project, resumeNativeId: "refused-webui" })).rejects.toThrow(/source webui/);
  });
});

describe("a chat's transcript from the gateway", () => {
  const nativeId = "20261002_120000_fake1";
  const rows = (second: number) => [
    { row_kind: "message", role: "user", text: "before the compaction", row_id: 3, timestamp: 1 },
    { row_kind: "message", role: "tool", name: "read_file", tool_call_id: "c1", args: { path: "a.txt" }, timestamp: 2.5 },
    { row_kind: "message", role: "assistant", text: "read it", row_id: 5, timestamp: 3 },
    { row_kind: "compaction", role: "system", text: "what was said", compacted_messages: 3, row_id: 9, timestamp: 4 },
    { row_kind: "message", role: "user", text: "[IMPORTANT: Background process ended]", display_kind: "process_complete", row_id: 10, timestamp: 4.5 },
    { row_kind: "message", role: "user", text: "after it", row_id: second, timestamp: 5 },
    { row_kind: "message", role: "tool", name: "terminal", tool_call_id: "c2", args: { command: "ls" }, timestamp: 6.5 },
  ];
  let file: string;

  async function serve(env: Record<string, string>) {
    await new Promise<void>((resolve) => {
      gateway?.once("exit", () => resolve());
      gateway?.kill("SIGKILL");
    });
    gateway = spawn(process.execPath, [gatewayScript, home], { env: { ...process.env, ...env }, stdio: ["ignore", "pipe", "inherit"] });
    await new Promise<void>((resolve) => void gateway?.stdout?.once("data", () => resolve()));
  }

  beforeEach(() => {
    file = path.join(home, "rows.json");
    const db = new DatabaseSync(path.join(home, "state.db"));
    db.exec(`CREATE TABLE sessions (id TEXT PRIMARY KEY, cwd TEXT, title TEXT, source TEXT, parent_session_id TEXT);
      CREATE TABLE messages (id INTEGER PRIMARY KEY, session_id TEXT, role TEXT, content TEXT, tool_call_id TEXT, timestamp REAL)`);
    const session = db.prepare("INSERT INTO sessions VALUES (?, ?, ?, 'gui', ?)");
    session.run(nativeId, project, "Saved", null);
    session.run("later", project, "", nativeId);
    const tool = db.prepare("INSERT INTO messages (session_id, role, content, tool_call_id, timestamp) VALUES (?, 'tool', ?, ?, ?)");
    tool.run(nativeId, "old output", "c1", 2.5);
    tool.run(nativeId, "same id, another call", "c1", 9);
    tool.run("later", JSON.stringify({ output: "new output", exit_code: 0 }), "c2", 6.5);
    db.close();
  });

  it("opens on every page of it, outputs filled in, attaching to nothing", async () => {
    writeFileSync(file, JSON.stringify({ rows: rows(12), page: 2, resetAt: 3 }));
    await serve({ FAKE_HERMES_TRANSCRIPT: file });
    const read = await adapter.readTranscript({ cwd: project, nativeId });
    expect(read?.title).toBe("Saved");
    expect(read?.items.map((item) => [item.kind, item.kind === "tool" ? item.output : "text" in item ? item.text : ""])).toEqual([
      ["user", "before the compaction"],
      ["tool", "old output"],
      ["assistant", "read it"],
      ["notice", "Earlier conversation was compacted"],
      ["notice", "[IMPORTANT: Background process ended]"],
      ["user", "after it"],
      ["tool", "new output"],
    ]);
    const names = canonical().map((call) => call.name);
    expect(names.filter((name) => name === "session.transcript").length).toBeGreaterThan(3);
    expect(names).not.toContain("session.resume");
    expect(await adapter.readTranscript({ cwd: "/", nativeId })).toBeNull();
    expect(liveHermesLinks()).toBe(0);
  });

  it("reads the rows an older gateway projects on a resume", async () => {
    await serve({ FAKE_HERMES_NO_TRANSCRIPT: "1" });
    expect(await adapter.readTranscript({ cwd: project, nativeId })).toEqual({ items: [], title: "Saved" });
    expect(canonical().map((call) => call.name)).toEqual(expect.arrayContaining(["session.resume", "session.detach"]));
  });

  it("cuts at the prompt the page shows after a compaction wrote its row again", async () => {
    writeFileSync(file, JSON.stringify({ rows: rows(12) }));
    await serve({ FAKE_HERMES_TRANSCRIPT: file });
    await adapter.readTranscript({ cwd: project, nativeId });
    const live = await adapter.openChat({ cwd: project, resumeNativeId: nativeId });
    writeFileSync(file, JSON.stringify({ rows: rows(40) }));
    await live.rewind?.(2, "after it, reworded");
    const calls = canonical();
    const cut = calls.findIndex((call) => call.name === "session.mutate");
    expect(calls[cut]?.params.payload).toEqual({ target_message_id: 40 });
    expect(calls.slice(calls.map((call) => call.name).lastIndexOf("session.transcript"), cut).map((call) => call.name)).toContain("session.resume");
    // A prompt the gateway no longer has cuts nothing and sends nothing.
    writeFileSync(file, JSON.stringify({ rows: [] }));
    await expect(live.rewind?.(1, "gone")).rejects.toThrow(/no longer in the session/);
    const names = canonical().map((call) => call.name);
    expect(names.filter((name) => name === "session.mutate")).toHaveLength(1);
    expect(names.filter((name) => name === "prompt.submit")).toHaveLength(1);
    await live.dispose();
  });
});

describe("the public control-socket contract", () => {
  /** The control verbs the scripted owner was asked, in order (see fake-hermes-gateway.mjs). */
  const controlCalls = (): { verb: string; params: Record<string, unknown> | null }[] => {
    try {
      const calls = JSON.parse(readFileSync(`${state}.control.json`, "utf8"));
      return Array.isArray(calls) ? calls : [];
    } catch {
      return [];
    }
  };

  /** Replace the scripted gateway with one in another mode. */
  async function respawn(env: Record<string, string>) {
    await new Promise<void>((resolve) => {
      if (!gateway) return resolve();
      gateway.once("exit", () => resolve());
      gateway.kill("SIGKILL");
    });
    gateway = spawn(process.execPath, [gatewayScript, home], { env: { ...process.env, ...env }, stdio: ["ignore", "pipe", "inherit"] });
    await new Promise<void>((resolve, reject) => {
      gateway?.stdout?.once("data", () => resolve());
      setTimeout(() => reject(new Error("the scripted gateway did not start")), 8_000);
    });
    // The home keeps the previous owner's pid record; this one is the owner now.
    writeFileSync(path.join(home, "gateway.pid"), JSON.stringify({ pid: gateway.pid }));
  }

  it("keeps generation 1 when a live event reaches the link before the create response", async () => {
    await respawn({ FAKE_HERMES_EARLY_START: "1" });
    const { chat } = await openChat();
    await chat.send("hold please", "normal");
    await turnStarted(chat);
    await chat.send("use the other file", "steer");
    // A snapshot adopted after this event still has generation 0; the later
    // execution's fence must not be rolled back by that response.
    const steer = canonical().filter((call) => call.name === "session.steer");
    expect(steer.at(-1)?.params.execution_generation).toBeGreaterThanOrEqual(1);
    await until(() => chat.status === "idle");
  });

  it("takes its verdict from resolve-profile and dials the URL the owner names", async () => {
    const found = await adapter.discover();
    expect(found).toMatchObject({ available: true, version: "1.2.3" });
    expect(controlCalls().filter((call) => call.verb === "resolve-profile")).toHaveLength(1);
    // The verb that older gateways answer is not consulted when the owner has the newer one.
    expect(controlCalls().some((call) => call.verb === "identify")).toBe(false);
    const { chat } = await openChat();
    await chat.send("hello there", "normal");
    await until(() => chat.status === "idle");
    expect(chat.snapshot().items.find((i) => i.kind === "assistant")).toMatchObject({ text: "hermes says hello there" });
  });

  it("reads a crashed owner's leftover socket as no gateway, not as one that refuses", async () => {
    // SIGKILL leaves the socket file behind, exactly as a crashed gateway does.
    gateway?.kill("SIGKILL");
    gateway = null;
    await until(() => existsSync(path.join(home, "gateway.sock")));
    const deadline = Date.now() + 5_000;
    let verdict = await gatewayVerdict(home);
    while (verdict.state !== "absent" && Date.now() < deadline) {
      await new Promise((resolve) => setTimeout(resolve, 50));
      verdict = await gatewayVerdict(home);
    }
    expect(verdict).toMatchObject({ state: "absent", attachable: false, endpoint: null });
  });

  it("finds the owner through gateway.sock.path when it serves from a private temp directory", async () => {
    await respawn({ FAKE_HERMES_RENDEZVOUS: "pointer" });
    expect(existsSync(path.join(home, "gateway.sock"))).toBe(false);
    const found = await adapter.discover();
    expect(found).toMatchObject({ available: true, version: "1.2.3" });
    const live = await adapter.openChat({ cwd: project });
    expect(live.nativeId).toBe("20261002_120000_fake1");
    await live.dispose();
  });

  it("still attaches to a gateway older than resolve-profile, through identify", async () => {
    await respawn({ FAKE_HERMES_RESOLVE: "0" });
    const found = await adapter.discover();
    expect(found).toMatchObject({ available: true, version: "1.2.3" });
    expect(controlCalls().some((call) => call.verb === "identify")).toBe(true);
    const { chat } = await openChat();
    await chat.send("hello there", "normal");
    await until(() => chat.status === "idle");
    expect(chat.snapshot().items.find((i) => i.kind === "assistant")).toMatchObject({ text: "hermes says hello there" });
  });

  it("waits out an owner that says it is starting instead of reporting it unavailable", async () => {
    await respawn({ FAKE_HERMES_VERDICT: "starting" });
    // The scripted owner holds `starting` for 600 ms, well inside discovery's wait.
    const found = await adapter.discover();
    expect(found).toMatchObject({ available: true, version: "1.2.3" });
  });

  it("reports the owner's own verdict when it cannot be attached to", async () => {
    await respawn({ FAKE_HERMES_VERDICT: "incompatible" });
    const found = await adapter.discover();
    expect(found.available).toBe(false);
    expect((found as { reason?: string }).reason).toContain("gateway incompatible");
  });

  it("mints a ticket with restart_wait, and mints again without it when the owner refuses the key", async () => {
    await respawn({ FAKE_HERMES_RESTART_WAIT: "refuse" });
    const live = await adapter.openChat({ cwd: project });
    await live.dispose();
    const mints = controlCalls().filter((call) => call.verb === "session-ticket");
    expect(mints.length).toBeGreaterThanOrEqual(2);
    expect(mints[0]?.params).toMatchObject({ purpose: "interactive", restart_wait: "refuse" });
    expect(mints[1]?.params?.restart_wait).toBeUndefined();
  });

  it("falls back to the CLI grant when the owner refuses the ticket verb", async () => {
    await respawn({ FAKE_HERMES_TICKET: "refuse" });
    const socketPath = readFileSync(`${state}.sock.txt`, "utf8").trim();
    const launcher = path.join(home, "hermes-with-attach");
    writeFileSync(launcher, `#!/bin/sh\ncase "$1 $2" in\n  "gateway attach") exec "${process.execPath}" "${attachScript}" "${socketPath}" "${home}" ;;\n  *) exit 1 ;;\nesac\n`);
    chmodSync(launcher, 0o755);
    const granted = new HermesAdapter({ launcher });
    try {
      const live = await granted.openChat({ cwd: project });
      const ws: WorkspaceInfo = { id: "w", path: project, name: "proj" };
      const chat = await Chat.open("c-grant", granted, ws, live);
      await chat.send("hello there", "normal");
      await until(() => chat.status === "idle");
      expect(chat.snapshot().items.find((i) => i.kind === "assistant")).toMatchObject({ text: "hermes says hello there" });
      // The client did ask the socket, and was refused; the grant is what got the chat in.
      expect(controlCalls().some((call) => call.verb === "session-ticket" && call.params?.via !== "cli")).toBe(true);
      await chat.dispose("Closed by user");
    } finally {
      await granted.shutdown();
    }
  });

  it("still reports a ticket refusal when the CLI cannot grant one either", async () => {
    await respawn({ FAKE_HERMES_TICKET: "refuse" });
    await expect(adapter.openChat({ cwd: project })).rejects.toThrow(/ticket refused/);
  });

  it("attaches through `hermes gateway attach --json` when the home names no socket", async () => {
    // The owner serves from a private temp root, and the home's pointer to it is gone: this
    // process cannot find the control socket at all, which is the Windows case and the
    // missing-pointer case. The CLI still can, and its grant is the way in.
    await respawn({ FAKE_HERMES_RENDEZVOUS: "pointer" });
    const socketPath = readFileSync(`${state}.sock.txt`, "utf8").trim();
    rmSync(path.join(home, "gateway.sock.path"));
    const launcher = path.join(home, "hermes-with-attach");
    writeFileSync(
      launcher,
      `#!/bin/sh
case "$1 $2" in
  "gateway attach") exec "${process.execPath}" "${attachScript}" "${socketPath}" "${home}" ;;
  *) exit 1 ;;
esac
`,
    );
    chmodSync(launcher, 0o755);
    const granted = new HermesAdapter({ launcher });
    try {
      const found = await granted.discover();
      expect(found).toMatchObject({ available: true });
      expect((found as { versionDetail?: string }).versionDetail).toMatch(/^gateway \w{8}$/);
      const live = await granted.openChat({ cwd: project });
      const ws: WorkspaceInfo = { id: "w", path: project, name: "proj" };
      const chat = await Chat.open("c3", granted, ws, live);
      await chat.send("hello there", "normal");
      await until(() => chat.status === "idle");
      expect(chat.snapshot().items.find((i) => i.kind === "assistant")).toMatchObject({ text: "hermes says hello there" });
      // The grant's socket speaks the canonical wire, so the chat's dialect shim must sit over
      // it exactly as over the socket path: a raw connection would send stdio-shaped creates.
      const create = canonical().find((call) => call.name === "session.create");
      expect(create?.params).toMatchObject({ source: "gui", cwd: project });
      expect(create?.params.request_id).toEqual(expect.any(String));
      const submit = canonical().find((call) => call.name === "prompt.submit");
      expect(submit?.params.input_id).toEqual(expect.any(String));
      await chat.dispose("Closed by user");
    } finally {
      await granted.shutdown();
    }
  });

  it("warns through the grant when the gateway outlived the CLI's update", async () => {
    await respawn({ FAKE_HERMES_RENDEZVOUS: "pointer" });
    const socketPath = readFileSync(`${state}.sock.txt`, "utf8").trim();
    rmSync(path.join(home, "gateway.sock.path"));
    const launcher = path.join(home, "hermes-with-attach");
    writeFileSync(launcher, `#!/bin/sh\ncase "$1 $2" in\n  "gateway attach") FAKE_HERMES_CLIENT_SHA=updatedsha exec "${process.execPath}" "${attachScript}" "${socketPath}" "${home}" ;;\n  *) exit 1 ;;\nesac\n`);
    chmodSync(launcher, 0o755);
    const granted = new HermesAdapter({ launcher });
    try {
      const found = await granted.discover();
      expect(found.available).toBe(true);
      expect(found.warnings.join(" ")).toContain("hermes gateway restart");
    } finally {
      await granted.shutdown();
    }
  });

  it("retries gateway attach when a successful run printed no grant", async () => {
    await respawn({ FAKE_HERMES_RENDEZVOUS: "pointer" });
    const socketPath = readFileSync(`${state}.sock.txt`, "utf8").trim();
    rmSync(path.join(home, "gateway.sock.path"));
    const count = path.join(home, "attach-n");
    const launcher = path.join(home, "hermes-with-attach");
    writeFileSync(
      launcher,
      `#!/bin/sh
case "$1 $2" in
  "gateway attach")
    n=0
    [ -f "${count}" ] && n=$(cat "${count}")
    echo $((n + 1)) > "${count}"
    if [ "$n" = "0" ]; then echo "not a grant"; exit 0; fi
    exec "${process.execPath}" "${attachScript}" "${socketPath}" "${home}" ;;
  *) exit 1 ;;
esac
`,
    );
    chmodSync(launcher, 0o755);
    const granted = new HermesAdapter({ launcher });
    try {
      const first = await granted.discover();
      expect(first.available).toBe(false);
      const second = await granted.discover();
      expect(second.available).toBe(true);
      expect(Number(readFileSync(count, "utf8"))).toBeGreaterThanOrEqual(2);
    } finally {
      await granted.shutdown();
    }
  });

  it("warns that the gateway outlived an update when the install on disk is newer", async () => {
    await respawn({ FAKE_HERMES_INSTALL_SHA: "updatedsha" });
    const found = await adapter.discover();
    expect(found.available).toBe(true);
    expect(found.warnings.join(" ")).toContain("hermes gateway restart");
  });
});

describe("a Hermes home with no gateway of its own", () => {
  it("ensures one (`hermes gateway ensure`) and runs the chat on it", async () => {
    // Nothing answers the home now: the fixture gateway is gone and its socket is stale.
    gateway?.kill("SIGKILL");
    gateway = null;
    const launcher = path.join(home, "hermes-stub");
    writeFileSync(
      launcher,
      `#!/bin/sh
#!/bin/sh
case "$1" in
  gateway)
    [ "$2" = "ensure" ] || exit 1
    echo called > "${home}/ensured"
    rm -f "${home}/gateway.sock"
    node "${gatewayScript}" "${home}" > "${home}/gateway.log" 2>&1 &
    echo $! > "${home}/gateway-pid"
    # Ready is the fixture's last line, once its control socket answers.
    for i in $(seq 1 200); do grep -q ready "${home}/gateway.log" 2>/dev/null && exit 0; sleep 0.05; done
    exit 1 ;;
  --version) echo "Hermes Agent v2026.9.24"; exit 0 ;;
  *) exit 1 ;;
esac
`,
    );
    chmodSync(launcher, 0o755);
    const ensured = new HermesAdapter({ launcher });
    try {
      const live = await ensured.openChat({ cwd: project });
      const ws: WorkspaceInfo = { id: "w", path: project, name: "proj" };
      const chat = await Chat.open("c2", ensured, ws, live);
      await chat.send("hello there", "normal");
      await until(() => chat.status === "idle");
      const assistant = chat.snapshot().items.find((i) => i.kind === "assistant");
      expect(assistant).toMatchObject({ text: "hermes says hello there" });
      expect(existsSync(path.join(home, "ensured"))).toBe(true);
      await chat.dispose("Closed by user");
    } finally {
      await ensured.shutdown();
      const pid = Number(readFileSync(path.join(home, "gateway-pid"), "utf8").trim());
      try {
        process.kill(pid, "SIGKILL");
      } catch {
        // Already gone.
      }
    }
  });
});

/** A recorded `…respond` call's params, or a failing match object when it never happened. */
function resend(call: { params: Record<string, unknown> } | undefined): Record<string, unknown> {
  return call?.params ?? { missing: true };
}
