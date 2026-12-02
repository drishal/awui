// The PR/CI tools (GRO-44 Phase 3e): pr_read and ci_logs read one PR through the
// bounded gh paths, pr_create and ci_rerun raise an approval card before they act
// (unless prTools is auto), pr_watch and pr_unwatch arm and disarm the per-session
// watch, and a read-only caller is never given the two write-shaped tools. The `gh`
// on PATH is a scripted stand-in, as the github and pr-watches tests use; nothing
// here touches a network. The push in pr_create runs real git against a bare remote.
import { execFileSync } from "node:child_process";
import { chmodSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { makeTestApp, signedIn, tempDir, type TestApp } from "../helpers/app.js";
import { makeBot, waitUntil } from "../helpers/board.js";
import { FakeAwuiAdapter } from "../../src/server/harness/fake-awui.js";

type Agent = Awaited<ReturnType<typeof signedIn>>;

let t: TestApp | null = null;
let ghStateDir: string | null = null;
const originalPath = process.env.PATH;

afterEach(async () => {
  await t?.close();
  t = null;
  ghStateDir = null;
  process.env.PATH = originalPath;
});

const URL_ONE = "https://github.com/example/repo/pull/42";

interface GhDoc {
  pr: Record<string, unknown>;
  checks: unknown;
  log?: string;
}

/** A gh stand-in that answers the reads and records every command line it is given. */
function writeGh(directory: string, doc: GhDoc): void {
  const callsPath = path.join(directory, "calls.jsonl");
  const docPath = path.join(directory, "gh.json");
  const script = [
    "#!/usr/bin/env node",
    "const fs = require('node:fs');",
    "const args = process.argv.slice(2);",
    `fs.appendFileSync(${JSON.stringify(callsPath)}, JSON.stringify(args) + '\\n');`,
    "const doc = JSON.parse(fs.readFileSync(" + JSON.stringify(docPath) + ", 'utf8'));",
    "if (args[0] === 'auth' && args[1] === 'status') process.exit(0);",
    "if (args[0] === 'pr' && args[1] === 'view') { console.log(JSON.stringify(doc.pr)); process.exit(0); }",
    "if (args[0] === 'pr' && args[1] === 'checks') { console.log(JSON.stringify(doc.checks)); process.exit(0); }",
    "if (args[0] === 'pr' && args[1] === 'create') { console.log('" + URL_ONE + "'); process.exit(0); }",
    "if (args[0] === 'run' && args[1] === 'view') { console.log(doc.log); process.exit(0); }",
    "if (args[0] === 'run' && args[1] === 'rerun') process.exit(0);",
    "process.stderr.write('unexpected ' + args.join(' '));",
    "process.exit(2);",
  ].join("\n");
  writeFileSync(path.join(directory, "gh"), script);
  chmodSync(path.join(directory, "gh"), 0o755);
  writeFileSync(docPath, JSON.stringify(doc));
  process.env.PATH = `${directory}:${originalPath}`;
  ghStateDir = directory;
}

function recordedCalls(): Array<string[]> {
  if (!ghStateDir) throw new Error("no gh stand-in was written");
  const file = path.join(ghStateDir, "calls.jsonl");
  try {
    return readFileSync(file, "utf8")
      .trim()
      .split("\n")
      .filter(Boolean)
      .map((line) => JSON.parse(line) as string[]);
  } catch {
    return [];
  }
}

function tokenOf(app: TestApp, chatId: string): string {
  const token = app.manager.list().find((c) => c.chatId === chatId)?.orchestration?.token;
  if (!token) throw new Error(`chat ${chatId} has no orchestration token`);
  return token;
}

function orchCall(agent: Agent, token: string, tool: string, args: unknown) {
  return agent.post("/api/orchestration/call").set("x-awui-orch-token", token).send({ tool, args });
}

const checksDoc = [
  { name: "unit tests", bucket: "pass", state: "pass", link: "https://github.com/example/repo/actions/runs/900" },
  { name: "e2e", bucket: "fail", state: "failure", link: "https://github.com/example/repo/actions/runs/931" },
];

const prDoc = (overrides: Record<string, unknown> = {}): Record<string, unknown> => ({ url: URL_ONE, title: "Fix the race", state: "OPEN", isDraft: false, baseRefName: "main", headRefName: "fix", headRefOid: "a".repeat(40), ...overrides });

/** A workspace that is a real git repo with a bare remote, so a push can happen offline. */
function prepareProject(app: TestApp): void {
  const run = (args: string[]) => execFileSync("git", args, { cwd: app.project });
  writeFileSync(path.join(app.project, "readme.md"), "# proj\n");
  run(["init", "-b", "main"]);
  run(["config", "user.email", "test@example.invalid"]);
  run(["config", "user.name", "test"]);
  run(["add", "-A"]);
  run(["commit", "-qm", "base"]);
  run(["checkout", "-b", "feature/pr"]);
  run(["checkout", "main"]);
  const remote = path.join(tempDir("awui-pr-remote-"), "remote.git");
  execFileSync("git", ["init", "--bare", remote]);
  run(["remote", "add", "origin", remote]);
  run(["checkout", "feature/pr"]);
}

async function setup(options: Parameters<typeof makeTestApp>[0] = {}) {
  const app = await makeTestApp(options);
  t = app;
  prepareProject(app);
  const agent = await signedIn(app);
  const ws = (await agent.post("/api/workspaces/open").send({ path: app.project })).body as { id: string };
  const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as { chatId: string };
  const live = app.manager.get(chat.chatId);
  await vi.waitFor(() => expect(live.sessionId).not.toBeNull());
  return { app, agent, ws, chatId: chat.chatId, token: tokenOf(app, chat.chatId) };
}

describe("pr_read and ci_logs", () => {
  it("reads one PR by number with its normalized checks", async () => {
    writeGh(tempDir("awui-pr-read-"), { pr: prDoc({ isDraft: true }), checks: checksDoc, log: "boom\n" });
    const { agent, token } = await setup();
    const res = await orchCall(agent, token, "pr_read", { pr: 42 });
    expect(res.status).toBe(200);
    expect(res.body.ok).toBe(true);
    expect(res.body.text).toContain("#42 Fix the race (draft)");
    expect(res.body.text).toContain("e2e: fail");
    expect(res.body.data).toMatchObject({ number: 42, url: URL_ONE, state: "OPEN", isDraft: true });
    expect((res.body.data as { checks: Array<{ name: string }> }).checks).toHaveLength(2);
    // Exactly the two reads: the detail and the checks by number.
    expect(recordedCalls().filter((argv) => argv[0] === "pr" && (argv[1] === "view" || argv[1] === "checks")).length).toBe(2);
  });

  it("falls back to the current branch's PR when no number is given", async () => {
    writeGh(tempDir("awui-pr-branch-"), { pr: prDoc({ title: "Branch PR" }), checks: checksDoc, log: "boom\n" });
    const { agent, token } = await setup();
    const res = await orchCall(agent, token, "pr_read", {});
    expect(res.status).toBe(200);
    expect(res.body.text).toContain("Branch PR");
  });

  it("answers no_pr when the PR does not exist", async () => {
    writeGh(tempDir("awui-pr-absent-"), { pr: {}, checks: [], log: "" });
    const { agent, token } = await setup();
    const res = await orchCall(agent, token, "pr_read", { pr: 99 });
    expect(res.status).toBe(404);
    expect(res.body.code).toBe("no_pr");
  });

  it("bounds and scrubs a failing check's log", async () => {
    // A long log whose beginning names a token: the answer keeps head and tail only, scrubbed.
    const noisy = `GITHUB_TOKEN=ghp_${"x".repeat(30)}\n${"info line\n".repeat(6_000)}summary at the end`;
    writeGh(tempDir("awui-pr-log-"), { pr: prDoc(), checks: checksDoc, log: noisy });
    const { agent, token } = await setup();
    const res = await orchCall(agent, token, "ci_logs", { pr: 42 });
    expect(res.status).toBe(200);
    expect(res.body.text).toContain("summary at the end");
    expect(res.body.data.log.length).toBeLessThanOrEqual(16_001);
    expect(res.body.data.log).toContain("characters of log omitted");
    expect(res.body.data.log).not.toContain("ghp_");
    expect(res.body.data.log).toContain("[redacted]");
    // The log came from the failing check's own run, through `run view --log-failed`.
    expect(recordedCalls().some((argv) => argv[0] === "run" && argv[1] === "view" && argv[2] === "931")).toBe(true);
  });

  it("answers no_failure when the named or only check did not fail", async () => {
    writeGh(tempDir("awui-pr-passed-"), { pr: prDoc(), checks: checksDoc, log: "" });
    const { agent, token } = await setup();
    // The pass-only check is a wrong selection; the failing check would have answered.
    const wrong = await orchCall(agent, token, "ci_logs", { pr: 42, check: "unit tests" });
    expect(wrong.status).toBe(409);
    expect(wrong.body.code).toBe("no_failure");
    writeGh2([{ name: "unit tests", bucket: "pass", state: "pass", link: null }]);
    const res = await orchCall(agent, token, "ci_rerun", { pr: 42, check: "unit tests" });
    expect(res.status).toBe(409);
    expect(res.body.code).toBe("no_failure");
  });
});

/** Rewrite the stand-in's document between calls in the same test. */
function writeGh2(checks: unknown): void {
  const doc: GhDoc = { pr: prDoc(), checks, log: "" };
  if (ghStateDir) writeFileSync(path.join(ghStateDir, "gh.json"), JSON.stringify(doc));
}

describe("pr_create and ci_rerun ask the person first", () => {
  it("parks on the approval card, then pushes and creates only after Approve", async () => {
    writeGh(tempDir("awui-pr-create-"), { pr: prDoc(), checks: checksDoc, log: "" });
    const { app, agent, token, chatId } = await setup();
    const pending = orchCall(agent, token, "pr_create", { base: "main", title: "The fix", body: "Smallest change." });
    void pending.then(() => undefined);
    await waitUntil(() => app.manager.get(chatId).snapshot().pending.some((r) => r.id.startsWith("dc-pr-")));
    const card = app.manager.get(chatId).snapshot().pending.find((r) => r.id.startsWith("dc-pr-"))!;
    expect(card.title).toBe("Create the pull request?");
    expect(card.message).toContain("draft");
    expect(card.message).toContain("The fix");
    await agent.post(`/api/chats/${chatId}/requests/${card.id}`).send({ answer: { kind: "confirm", confirmed: true } }).expect(200);
    const done = await pending;
    expect(done.status).toBe(200);
    expect(done.body.text).toContain(URL_ONE);
    expect(done.body.data.draft).toBe(true);
    // The create went out with the draft flag, because a draft is the default here.
    expect(recordedCalls().some((argv) => argv[0] === "pr" && argv[1] === "create" && argv.includes("--draft"))).toBe(true);
  });

  it("pushes and creates nothing when the person declines", async () => {
    writeGh(tempDir("awui-pr-decline-"), { pr: prDoc(), checks: checksDoc, log: "" });
    const { app, agent, token, chatId } = await setup();
    const pending = orchCall(agent, token, "pr_create", { base: "main", title: "The fix" });
    void pending.then(() => undefined);
    await waitUntil(() => app.manager.get(chatId).snapshot().pending.some((r) => r.id.startsWith("dc-pr-")));
    const card = app.manager.get(chatId).snapshot().pending.find((r) => r.id.startsWith("dc-pr-"))!;
    await agent.post(`/api/chats/${chatId}/requests/${card.id}`).send({ answer: { kind: "confirm", confirmed: false } }).expect(200);
    const done = await pending;
    expect(done.body.data).toMatchObject({ state: "declined" });
    expect(recordedCalls().some((argv) => argv[0] === "pr" && argv[1] === "create")).toBe(false);
  });

  it("re-runs the failed checks after approval, naming the run the check's link carries", async () => {
    writeGh(tempDir("awui-pr-rerun-"), { pr: prDoc(), checks: checksDoc, log: "" });
    const { app, agent, token, chatId } = await setup();
    const parked = orchCall(agent, token, "ci_rerun", { pr: 42 });
    void parked.then(() => undefined);
    await waitUntil(() => app.manager.get(chatId).snapshot().pending.some((r) => r.id.startsWith("dc-pr-")));
    const card = app.manager.get(chatId).snapshot().pending.find((r) => r.id.startsWith("dc-pr-"))!;
    await agent.post(`/api/chats/${chatId}/requests/${card.id}`).send({ answer: { kind: "confirm", confirmed: true } }).expect(200);
    const done = await parked;
    expect(done.status).toBe(200);
    expect(done.body.text).toContain("re-run started");
    expect(recordedCalls().some((argv) => argv[0] === "run" && argv[1] === "rerun" && argv[2] === "931")).toBe(true);
  });

  it("acts at once when orchestration.prTools is auto, and raises no card", async () => {
    writeGh(tempDir("awui-pr-auto-"), { pr: prDoc(), checks: checksDoc, log: "" });
    const { app, agent, token, chatId } = await setup({ orchestrationLimits: { prTools: "auto" } });
    const done = await orchCall(agent, token, "ci_rerun", { pr: 42 });
    expect(done.status).toBe(200);
    expect(app.manager.get(chatId).snapshot().pending.some((r) => r.id.startsWith("dc-pr-"))).toBe(false);
    expect(recordedCalls().some((argv) => argv[0] === "run" && argv[1] === "rerun")).toBe(true);
  });

  it("refuses a rerun when nothing failed", async () => {
    writeGh(tempDir("awui-pr-green-"), { pr: prDoc(), checks: [{ name: "unit tests", bucket: "pass", state: "pass", link: "https://github.com/example/repo/actions/runs/900" }], log: "" });
    const { agent, token } = await setup();
    const res = await orchCall(agent, token, "ci_rerun", { pr: 42 });
    expect(res.status).toBe(409);
    expect(res.body.code).toBe("no_failure");
  });
});

describe("pr_watch and pr_unwatch", () => {
  it("arms, refuses a duplicate, disarms, and arms again: the inverse pair", async () => {
    writeGh(tempDir("awui-pr-watch-"), { pr: prDoc({ title: "Watched" }), checks: checksDoc, log: "" });
    const { agent, token } = await setup();
    const armed = await orchCall(agent, token, "pr_watch", { pr: 42 });
    expect(armed.status).toBe(200);
    expect(armed.body.text).toContain("Watching ");

    const again = await orchCall(agent, token, "pr_watch", { pr: 42 });
    expect(again.status).toBe(409);
    expect(again.body.code).toBe("watch_exists");

    const disarmed = await orchCall(agent, token, "pr_unwatch", { url: URL_ONE });
    expect(disarmed.status).toBe(200);
    expect(disarmed.body.text).toContain("Stopped watching");

    // The exact inverse: arming again after disarming succeeds.
    const reArmed = await orchCall(agent, token, "pr_watch", { pr: 42 });
    expect(reArmed.status).toBe(200);
    await orchCall(agent, token, "pr_unwatch", { url: URL_ONE });
  });

  it("answers no_watch for a chat that holds none, and removes the newest without a url", async () => {
    writeGh(tempDir("awui-pr-nowatch-"), { pr: prDoc({ title: "Solo" }), checks: checksDoc, log: "" });
    const { agent, token } = await setup();
    const none = await orchCall(agent, token, "pr_unwatch", {});
    expect(none.status).toBe(404);
    expect(none.body.code).toBe("no_watch");

    expect((await orchCall(agent, token, "pr_watch", { pr: 42 })).status).toBe(200);
    const gone = await orchCall(agent, token, "pr_unwatch", {});
    expect(gone.status).toBe(200);
    expect(gone.body.text).toContain("Stopped watching");
  });

  it("does not let another chat disarm a watch it does not hold", async () => {
    writeGh(tempDir("awui-pr-other-"), { pr: prDoc({ title: "Mine" }), checks: checksDoc, log: "" });
    const { app, agent, token, ws } = await setup();
    expect((await orchCall(agent, token, "pr_watch", { pr: 42 })).status).toBe(200);
    const second = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as { chatId: string };
    const stranger = await orchCall(agent, tokenOf(app, second.chatId), "pr_unwatch", { url: URL_ONE });
    expect(stranger.status).toBe(404);
    expect(stranger.body.code).toBe("no_watch");
  });
});

describe("the read-only caller's PR tools", () => {
  it("gives a dispatcher the reads and the watch pair, never the two writes", async () => {
    writeGh(tempDir("awui-pr-ro-"), { pr: prDoc(), checks: checksDoc, log: "" });
    const app = await makeTestApp({ extraHarnesses: [new FakeAwuiAdapter()] });
    t = app;
    const a = await signedIn(app);
    execFileSync("git", ["init", "-b", "main"], { cwd: app.root });
    writeFileSync(path.join(app.root, "readme.md"), "# home\n");
    execFileSync("git", ["add", "-A"], { cwd: app.root });
    execFileSync("git", ["-c", "user.email=t@t", "-c", "user.name=t", "commit", "-m", "init"], { cwd: app.root });
    const home = (await a.post("/api/workspaces/open").send({ path: app.root })).body as { id: string };
    const bot = await makeBot(a, { name: "Chief", harnessId: "awui", role: "lead", dispatcher: true });
    const chat = (await a.post("/api/chats").send({ harnessId: "awui", workspaceId: home.id, botId: bot.id })).body as { chatId: string };
    await waitUntil(() => app.manager.get(chat.chatId).status === "idle");
    const roToken = tokenOf(app, chat.chatId);

    const catalogue = await a.get("/api/orchestration/tools").set("x-awui-orch-token", roToken);
    const names = (catalogue.body.tools as Array<{ name: string }>).map((tool) => tool.name);
    expect(names).toContain("pr_read");
    expect(names).toContain("ci_logs");
    expect(names).toContain("pr_watch");
    expect(names).toContain("pr_unwatch");
    expect(names).not.toContain("pr_create");
    expect(names).not.toContain("ci_rerun");

    const denied = await orchCall(a, roToken, "pr_create", { base: "main", title: "Nope" });
    expect(denied.status).toBe(403);
    expect(denied.body.code).toBe("caller_read_only");
  });
});
