// The no-mode-harness rule: delegating to a coding bot on a harness without
// permission modes defaults the child to a managed worktree checkout with a write
// scope, while the review gate still applies. A caller-supplied isolation or scope
// is never weakened, and harness or shared targets keep today's behavior.
import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import path from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import type { ChatSnapshot, DelegatedTaskView, WorkspaceInfo } from "../../src/shared/protocol.js";

import { FakeAwuiAdapter } from "../../src/server/harness/fake-awui.js";
import { makeTestApp, signedIn, type TestApp } from "../helpers/app.js";
import { makeBot, type Agent } from "../helpers/board.js";

let t: TestApp | null = null;
afterEach(async () => {
  await t?.close();
  t = null;
});

/** fake-b is the built-in coding harness without permission modes: the no-mode case. */

function seedGitRepo(dir: string) {
  execFileSync("git", ["init", "-b", "main"], { cwd: dir });
  writeFileSync(path.join(dir, "readme.md"), "# project\n");
  execFileSync("git", ["add", "-A"], { cwd: dir });
  execFileSync("git", ["-c", "user.email=t@t", "-c", "user.name=t", "commit", "-m", "init"], { cwd: dir });
}

async function setup() {
  const app = await makeTestApp();
  t = app;
  const agent = await signedIn(app);
  seedGitRepo(app.project);
  // The caller runs on fake-b too: like the Awui dispatcher it has no permission modes, so the
  // escalation rule has nothing to hold the child to and the no-mode default is what is tested.
  const ws = (await agent.post("/api/workspaces/open").send({ path: app.project })).body as WorkspaceInfo;
  const chat = (await agent.post("/api/chats").send({ harnessId: "fake-b", workspaceId: ws.id })).body as ChatSnapshot;
  const token = app.manager.list().find((c) => c.chatId === chat.chatId)?.orchestration?.token;
  if (!token) throw new Error("the chat was spawned without an orchestration token");
  return { app, agent, ws, chat, token };
}

async function status(agent: Agent, token: string, taskId: string): Promise<DelegatedTaskView> {
  const res = await agent.post("/api/orchestration/call").set("x-awui-orch-token", token).send({ tool: "task_status", args: { taskId } });
  expect(res.status).toBe(200);
  return (res.body.data as { tasks: DelegatedTaskView[] }).tasks[0] as DelegatedTaskView;
}

describe("delegating to a bot on a harness without permission modes", () => {
  it("defaults the child to worktree isolation with a write scope, reviewable as today", async () => {
    const { agent, token } = await setup();
    const worker = await makeBot(agent, { name: "Worker", harnessId: "fake-b", role: "implementer" });

    const res = await agent
      .post("/api/orchestration/call")
      .set("x-awui-orch-token", token)
      .send({ tool: "delegate_task", args: { brief: "fix the typo", profile: worker.id, title: "Typo" } });
    expect(res.status).toBe(200);

    const view = await status(agent, token, (res.body.data as { taskId: string }).taskId);
    expect(view.reviewable).toBe(true);
    expect(view.scope?.globs).toEqual(["**"]);
    expect(view.harnessId).toBe("fake-b");
  });

  it("keeps a caller-supplied scope beside the defaulted isolation", async () => {
    const { agent, token } = await setup();
    const worker = await makeBot(agent, { name: "Worker", harnessId: "fake-b" });

    const res = await agent
      .post("/api/orchestration/call")
      .set("x-awui-orch-token", token)
      .send({ tool: "delegate_task", args: { brief: "fix the typo", profile: worker.id, writeScope: ["src/**"] } });
    expect(res.status).toBe(200);

    const view = await status(agent, token, (res.body.data as { taskId: string }).taskId);
    expect(view.reviewable).toBe(true);
    expect(view.scope?.globs).toEqual(["src/**"]);
  });

  it("leaves mode-harness bots and plain harness targets unisolated", async () => {
    const { agent, token } = await setup();
    const worker = await makeBot(agent, { name: "Worker", harnessId: "fake" });

    const profiled = await agent
      .post("/api/orchestration/call")
      .set("x-awui-orch-token", token)
      .send({ tool: "delegate_task", args: { brief: "plain work", profile: worker.id } });
    expect(profiled.status).toBe(200);
    const plain = await status(agent, token, (profiled.body.data as { taskId: string }).taskId);
    expect(plain.reviewable).toBe(false);
    expect(plain.scope ?? null).toBeNull();

    const targeted = await agent
      .post("/api/orchestration/call")
      .set("x-awui-orch-token", token)
      .send({ tool: "delegate_task", args: { brief: "plain work", harness: "fake-b" } });
    expect(targeted.status).toBe(200);
    const bare = await status(agent, token, (targeted.body.data as { taskId: string }).taskId);
    expect(bare.reviewable).toBe(false);
  });
});

describe("a dispatcher's children", () => {
  /** A read-only chief's thread in a seeded project: the isolation default has a real commit to fork. */
  async function chief() {
    const app = await makeTestApp({ extraHarnesses: [new FakeAwuiAdapter()] });
    t = app;
    const agent = await signedIn(app);
    seedGitRepo(app.project);
    const ws = (await agent.post("/api/workspaces/open").send({ path: app.project })).body as WorkspaceInfo;
    const bot = await makeBot(agent, { name: "Chief", harnessId: "awui", role: "lead", dispatcher: true });
    const chat = (await agent.post("/api/chats").send({ harnessId: "awui", workspaceId: ws.id, botId: bot.id })).body as ChatSnapshot;
    const token = app.manager.list().find((c) => c.chatId === chat.chatId)?.orchestration?.token;
    if (!token) throw new Error("the dispatcher thread was spawned without an orchestration token");
    return { agent, token };
  }

  it("isolates a child named by harness alone, so its edits land for review", async () => {
    const { agent, token } = await chief();
    const res = await agent
      .post("/api/orchestration/call")
      .set("x-awui-orch-token", token)
      .send({ tool: "delegate_task", args: { brief: "fix the typo", harness: "fake", title: "Typo" } });
    expect(res.status).toBe(200);
    const view = await status(agent, token, (res.body.data as { taskId: string }).taskId);
    expect(view.reviewable).toBe(true);
    expect(view.scope?.globs).toEqual(["**"]);
  });

  it("keeps a caller-supplied isolation choice", async () => {
    const { agent, token } = await chief();
    const res = await agent
      .post("/api/orchestration/call")
      .set("x-awui-orch-token", token)
      .send({ tool: "delegate_task", args: { brief: "fix the typo", harness: "fake", writeScope: ["readme.md"] } });
    expect(res.status).toBe(200);
    const view = await status(agent, token, (res.body.data as { taskId: string }).taskId);
    expect(view.scope?.globs).toEqual(["readme.md"]);
  });
});
