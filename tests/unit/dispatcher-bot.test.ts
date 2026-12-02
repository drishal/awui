// A dispatcher bot's threads on the Awui harness get the orchestration tools (an orch
// token and the extension args) while ordinary Awui chats keep today's tool set (render_html
// + eval_python, no orchestration). Write tools stay denied either way.
import { execFileSync } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import type { ChatSnapshot } from "../../src/shared/protocol.js";
import { AwuiAdapter } from "../../src/server/harness/awui.js";
import { FakeAdapter } from "../../src/server/harness/fake.js";
import { FakeAwuiAdapter } from "../../src/server/harness/fake-awui.js";
import { makeTestApp, signedIn, type TestApp } from "../helpers/app.js";
import { makeBot, waitUntil, type Agent } from "../helpers/board.js";

let t: TestApp | null = null;
afterEach(async () => {
  await t?.close();
  t = null;
});

async function homeWorkspace(app: TestApp, a: Agent) {
  // The Awui stand-in is not project-scoped, so its chats live in a workspace the client opened. It is a
  // git project with one commit, because every child a dispatcher starts is isolated in a worktree forked
  // from one (there is no committed state to fork in an empty folder).
  execFileSync("git", ["init", "-b", "main"], { cwd: app.root });
  writeFileSync(path.join(app.root, "readme.md"), "# home\n");
  execFileSync("git", ["add", "-A"], { cwd: app.root });
  execFileSync("git", ["-c", "user.email=t@t", "-c", "user.name=t", "commit", "-m", "init"], { cwd: app.root });
  return (await a.post("/api/workspaces/open").send({ path: app.root }).expect(200)).body as { id: string };
}

async function startAwuiChat(a: Agent, home: { id: string }, botId?: string): Promise<ChatSnapshot> {
  const res = await a.post("/api/chats").send({ harnessId: "awui", workspaceId: home.id, ...(botId ? { botId } : {}) });
  expect(res.status).toBe(201);
  return res.body as ChatSnapshot;
}

const orchTokenOf = (app: TestApp, chatId: string): string | undefined =>
  app.manager.list().find((c) => c.chatId === chatId)?.orchestration?.token;

/** What the harness itself received for a session: the prompts as sent, contract and all. */
function promptsOf(app: TestApp, sessionId: string): string[] {
  const nativeId = sessionId.slice(sessionId.indexOf(":") + 1);
  const adapter = app.registry.get(sessionId.slice(0, sessionId.indexOf(":"))) as FakeAdapter;
  return (adapter.sessions.get(nativeId)?.messages ?? []).filter((m) => (m as { role?: unknown }).role === "user").map((m) => String((m as { content?: unknown }).content ?? ""));
}

describe("dispatcher bot threads on the Awui harness", () => {
  it("mints an orchestration token for a dispatcher bot's chat", async () => {
    t = await makeTestApp({ extraHarnesses: [new FakeAwuiAdapter()] });
    const a = await signedIn(t);
    const home = await homeWorkspace(t, a);
    const bot = await makeBot(a, { name: "Chief", harnessId: "awui", role: "lead", dispatcher: true });

    const chat = await startAwuiChat(a, home, bot.id);
    expect(orchTokenOf(t, chat.chatId)).toMatch(/^[0-9a-f]{32}$/);
    // The thread is tagged like any bot thread.
    const sessionId = t.manager.get(chat.chatId).sessionId as string;
    await waitUntil(() => t?.marks.get(sessionId)?.bot === bot.id);
  });

  it("withholds the orchestration token from plain and non-dispatcher Awui chats", async () => {
    t = await makeTestApp({ extraHarnesses: [new FakeAwuiAdapter()] });
    const a = await signedIn(t);
    const home = await homeWorkspace(t, a);
    const reader = await makeBot(a, { name: "Reader", harnessId: "awui" });

    const plain = await startAwuiChat(a, home);
    expect(orchTokenOf(t, plain.chatId)).toBeUndefined();
    const tools = await a.get("/api/orchestration/tools").expect(401);
    expect(tools.body.code).toBe("bad_orch_token");

    const thread = await startAwuiChat(a, home, reader.id);
    expect(orchTokenOf(t, thread.chatId)).toBeUndefined();
  });

  it("lets a dispatcher delegate to a bot on another harness", async () => {
    t = await makeTestApp({ extraHarnesses: [new FakeAwuiAdapter()] });
    const a = await signedIn(t);
    const home = await homeWorkspace(t, a);
    // The chief dispatches; the implementer does the coding work on a harness that can edit.
    const chief = await makeBot(a, { name: "Chief", harnessId: "awui", role: "lead", dispatcher: true });
    const worker = await makeBot(a, { name: "Implementer", harnessId: "fake", role: "implementer" });

    const chat = await startAwuiChat(a, home, chief.id);
    const token = orchTokenOf(t, chat.chatId);
    if (!token) throw new Error("the dispatcher thread was spawned without an orchestration token");

    const res = await a
      .post("/api/orchestration/call")
      .set("x-awui-orch-token", token)
      .send({ tool: "delegate_task", args: { brief: "summarise the readme", profile: worker.id, title: "Summariser" } });
    expect(res.status).toBe(200);
    const task = res.body.data as { taskId: string; childChatId: string | null };
    expect(task.taskId).toMatch(/^[0-9a-f]+$/);
    const child = t.manager.list().find((c) => c.chatId === task.childChatId);
    expect(child?.harnessId).toBe("fake");
    // The child inherits the dispatcher's bot tag, as delegated children do.
    await waitUntil(() => Boolean(child?.sessionId));
    await waitUntil(() => t?.marks.get(child?.sessionId as string)?.bot === chief.id);
  });

  it("gives a delegated child its target bot's contract, never the dispatcher's", async () => {
    t = await makeTestApp({ extraHarnesses: [new FakeAwuiAdapter()] });
    const a = await signedIn(t);
    const home = await homeWorkspace(t, a);
    const chief = await makeBot(a, { name: "Chief", harnessId: "awui", role: "lead", dispatcher: true, instructions: "CHIEF-RULE: answer the person yourself." });
    const implementer = await makeBot(a, { name: "Implementer", harnessId: "fake", role: "implementer", instructions: "IMPLEMENTER-RULE: make the smallest change." });

    const chat = await startAwuiChat(a, home, chief.id);
    const token = orchTokenOf(t, chat.chatId);
    if (!token) throw new Error("the dispatcher thread was spawned without an orchestration token");
    const res = await a
      .post("/api/orchestration/call")
      .set("x-awui-orch-token", token)
      .send({ tool: "delegate_task", args: { brief: "summarise the readme", profile: implementer.id, title: "Summariser" } });
    expect(res.status).toBe(200);
    const task = res.body.data as { childChatId: string | null };
    const child = t.manager.list().find((c) => c.chatId === task.childChatId);
    await waitUntil(() => Boolean(child?.sessionId));

    const prompts = promptsOf(t, child?.sessionId as string);
    expect(prompts[0]).toContain("IMPLEMENTER-RULE: make the smallest change.");
    expect(prompts[0]).not.toContain("CHIEF-RULE");
    expect(prompts[0]).toContain("summarise the readme");
    // The tag still says whose work it is: Team groups it under the chief.
    await waitUntil(() => t?.marks.get(child?.sessionId as string)?.bot === chief.id);
  });

  it("delegates at a target's saved permission mode, and refuses a broader one asked for in the call", async () => {
    t = await makeTestApp({ extraHarnesses: [new FakeAwuiAdapter()] });
    const a = await signedIn(t);
    const home = await homeWorkspace(t, a);
    const chief = await makeBot(a, { name: "Chief", harnessId: "awui", role: "lead", dispatcher: true });
    const implementer = await makeBot(a, { name: "Implementer", harnessId: "fake", permissionMode: "acceptEdits" });

    const chat = await startAwuiChat(a, home, chief.id);
    const token = orchTokenOf(t, chat.chatId);
    if (!token) throw new Error("the dispatcher thread was spawned without an orchestration token");
    const delegate = (args: Record<string, unknown>) => a.post("/api/orchestration/call").set("x-awui-orch-token", token).send({ tool: "delegate_task", args });

    // The person chose "Accept edits" for this bot: the read-only chief may still delegate to it.
    const sent = await delegate({ brief: "summarise the readme", profile: implementer.id });
    expect(sent.status).toBe(200);
    const task = sent.body.data as { childChatId: string | null };
    const child = t.manager.list().find((c) => c.chatId === task.childChatId);
    await waitUntil(() => child?.snapshot().config.permissionMode === "acceptEdits");

    const broader = await delegate({ brief: "more work", profile: implementer.id, permissionMode: "bypass" });
    expect(broader.status).toBe(403);
    expect(broader.body.code).toBe("mode_escalation_denied");
  });

  it("counts a dispatcher's live children on its session, for the thread's spend line", async () => {
    t = await makeTestApp({ extraHarnesses: [new FakeAwuiAdapter()] });
    const a = await signedIn(t);
    const home = await homeWorkspace(t, a);
    const chief = await makeBot(a, { name: "Chief", harnessId: "awui", dispatcher: true });
    const worker = await makeBot(a, { name: "Worker", harnessId: "fake" });

    const chat = await startAwuiChat(a, home, chief.id);
    const sessionId = t.manager.get(chat.chatId).sessionId as string;
    const token = orchTokenOf(t, chat.chatId);
    if (!token) throw new Error("the dispatcher thread was spawned without an orchestration token");
    await a
      .post("/api/orchestration/call")
      .set("x-awui-orch-token", token)
      .send({ tool: "delegate_task", args: { brief: "slow work on the parser", profile: worker.id } })
      .expect(200);

    await waitUntil(() => (t?.manager.get(chat.chatId).delegated?.().length ?? 0) > 0);
    const sessions = (await a.get("/api/sessions").expect(200)).body.sessions as Array<{ id: string; delegatedCount?: number }>;
    expect(sessions.find((s) => s.id === sessionId)?.delegatedCount).toBe(1);
  });

  it("offers a dispatcher only the delegation tools, and refuses every other call", async () => {
    t = await makeTestApp({ extraHarnesses: [new FakeAwuiAdapter()] });
    const a = await signedIn(t);
    const home = await homeWorkspace(t, a);
    const chief = await makeBot(a, { name: "Chief", harnessId: "awui", role: "lead", dispatcher: true });

    const chat = await startAwuiChat(a, home, chief.id);
    const token = orchTokenOf(t, chat.chatId);
    if (!token) throw new Error("the dispatcher thread was spawned without an orchestration token");

    const served = await a.get("/api/orchestration/tools").set("x-awui-orch-token", token).expect(200);
    const names = (served.body.tools as Array<{ name: string }>).map((tool) => tool.name);
    expect(names).toContain("delegate_task");
    expect(names).toContain("list_profiles");
    for (const refused of ["mesh_peer_add", "mesh_peer_sync_config", "peer_handoff", "peer_files", "schedule_heartbeat", "resident_agent"]) {
      expect(names).not.toContain(refused);
    }

    // The gate refuses them by name even when a call is made directly, whatever the mesh setting.
    for (const tool of ["mesh_peer_add", "peer_files", "schedule_heartbeat", "resident_agent"]) {
      const call = await a.post("/api/orchestration/call").set("x-awui-orch-token", token).send({ tool, args: {} });
      expect(call.status).toBe(403);
      expect(call.body.code).toBe("caller_read_only");
    }
  });

  it("names the open projects so a dispatcher can leave its own folder", async () => {
    t = await makeTestApp({ extraHarnesses: [new FakeAwuiAdapter()] });
    const a = await signedIn(t);
    // The chief's chat lives in the home folder; the project it should delegate into is another one.
    const home = await homeWorkspace(t, a);
    const project = (await a.post("/api/workspaces/open").send({ path: t.project }).expect(200)).body as { id: string; name: string };
    const chief = await makeBot(a, { name: "Chief", harnessId: "awui", role: "lead", dispatcher: true });

    const chat = await startAwuiChat(a, home, chief.id);
    const token = orchTokenOf(t, chat.chatId);
    if (!token) throw new Error("the dispatcher thread was spawned without an orchestration token");
    const listed = await a.post("/api/orchestration/call").set("x-awui-orch-token", token).send({ tool: "list_profiles", args: {} });
    expect(listed.status).toBe(200);
    expect(listed.body.text).toContain("pass as workspaceId");
    expect(listed.body.text).toContain(`${project.id} · ${project.name}`);
    expect((listed.body.data as { projects: Array<{ id: string }> }).projects.map((p) => p.id)).toContain(project.id);
  });

  it("stops a live dispatcher thread when its flag is turned off", async () => {
    t = await makeTestApp({ extraHarnesses: [new FakeAwuiAdapter()] });
    const a = await signedIn(t);
    const home = await homeWorkspace(t, a);
    const chief = await makeBot(a, { name: "Chief", harnessId: "awui", role: "lead", dispatcher: true });

    const chat = await startAwuiChat(a, home, chief.id);
    const token = orchTokenOf(t, chat.chatId);
    if (!token) throw new Error("the dispatcher thread was spawned without an orchestration token");
    await a.patch(`/api/bots/${chief.id}`).send({ dispatcher: false }).expect(200);

    const refused = await a.post("/api/orchestration/call").set("x-awui-orch-token", token).send({ tool: "delegate_task", args: { brief: "summarise the readme", profile: chief.id } });
    expect(refused.status).toBe(403);
    expect(refused.body.code).toBe("caller_read_only");
  });

  it("re-arms a dispatcher thread with the tools when its session resumes", async () => {
    t = await makeTestApp({ extraHarnesses: [new FakeAwuiAdapter()] });
    const a = await signedIn(t);
    const home = await homeWorkspace(t, a);
    const bot = await makeBot(a, { name: "Chief", harnessId: "awui", dispatcher: true });

    const chat = await startAwuiChat(a, home, bot.id);
    expect(orchTokenOf(t, chat.chatId)).toBeDefined();
    const sessionId = t.manager.get(chat.chatId).sessionId as string;
    await t.manager.get(chat.chatId).dispose("test");

    const resumed = (await a.post("/api/chats/resume").send({ harnessId: "awui", workspaceId: home.id, sessionId }).expect(200)).body as ChatSnapshot;
    expect(orchTokenOf(t, resumed.chatId)).toMatch(/^[0-9a-f]{32}$/);
  });

  it("loses the token again when the dispatcher flag is removed", async () => {
    t = await makeTestApp({ extraHarnesses: [new FakeAwuiAdapter()] });
    const a = await signedIn(t);
    const home = await homeWorkspace(t, a);
    const bot = await makeBot(a, { name: "Chief", harnessId: "awui", dispatcher: true });
    await a.patch(`/api/bots/${bot.id}`).send({ dispatcher: false }).expect(200);

    const chat = await startAwuiChat(a, home, bot.id);
    expect(orchTokenOf(t, chat.chatId)).toBeUndefined();
  });
});

describe("the Awui harness's containment", () => {
  /** The protected surface, reached past its visibility for this assertion only. */
  class Probe extends AwuiAdapter {
    tooling(toolEnv?: NodeJS.ProcessEnv) {
      return { extensionArgs: this.extensionArgs(toolEnv), toolArgs: this.toolArgs(false) };
    }
  }

  it("keeps the write/exec denylist, and loads the orchestration extension only with a token", () => {
    const probe = new Probe(mkdtempSync(path.join(tmpdir(), "awui-agent-")));
    const bare = probe.tooling();
    expect(bare.toolArgs).toEqual(["--exclude-tools", "bash,edit,write,powershell"]);
    expect(bare.extensionArgs.some((arg) => arg.endsWith("orchestrate.ts"))).toBe(false);

    const armed = probe.tooling({ AWUI_ORCH_TOKEN: "0".repeat(32), AWUI_ORCH_URL: "http://127.0.0.1:1/api/orchestration" });
    expect(armed.toolArgs).toEqual(["--exclude-tools", "bash,edit,write,powershell"]);
    expect(armed.extensionArgs.some((arg) => arg.endsWith("orchestrate.ts"))).toBe(true);
  });
});
