import { noteChat, overviewEvents } from "../../src/server/overview-events.js";
import { execFileSync } from "node:child_process";
import { chmodSync, mkdirSync, readFileSync, renameSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import path from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { approvalAnswers } from "../../src/shared/approval.js";
import { OpenCodeAdapter } from "../../src/server/harness/opencode.js";
import { MAX_MESSAGE_CHARS, type ChatSnapshot, type HandoffResult, type PushNote, type SessionsOverview } from "../../src/shared/protocol.js";
import { makeTestApp, openSse, signedIn, tempDir, type TestApp } from "../helpers/app.js";
import type { FakeAdapter } from "../../src/server/harness/fake.js";
import { CodexAdapter } from "../../src/server/harness/codex.js";
import { HermesAdapter } from "../../src/server/harness/hermes.js";

let t: TestApp | null = null;
afterEach(async () => {
  await t?.close();
  t = null;
});

async function setup(options: Parameters<typeof makeTestApp>[0] = {}) {
  t = await makeTestApp(options);
  const agent = await signedIn(t);
  const ws = (await agent.post("/api/workspaces/open").send({ path: t.project })).body as { id: string; path: string };
  return { t, agent, ws };
}

describe("bootstrap and workspaces", () => {
  it("reports the harness registry without paths or secrets", async () => {
    const { agent } = await setup();
    const res = await agent.get("/api/bootstrap");
    expect(res.status).toBe(200);
    expect(res.body.harnesses.map((h: { id: string }) => h.id)).toEqual(["fake", "fake-b"]);
    expect(JSON.stringify(res.body.harnesses)).not.toMatch(/nonexistent/);
  });

  it("names the web build it serves, on the bootstrap and on health", async () => {
    const { agent } = await setup();
    const boot = await agent.get("/api/bootstrap");
    const health = await agent.get("/api/health");
    expect(typeof boot.body.build).toBe("string");
    expect(boot.body.build).not.toBe("");
    // A page compares the two after a deploy: they must be the same string.
    expect(health.body.build).toBe(boot.body.build);
  });

  it("opens workspaces only inside the roots, by realpath", async () => {
    const { agent, t } = await setup();
    const outside = tempDir("awui-outside-");
    expect((await agent.post("/api/workspaces/open").send({ path: outside })).status).toBe(403);
    expect((await agent.post("/api/workspaces/open").send({ path: `${t.project}/../../` })).status).toBe(403);
    symlinkSync(outside, path.join(t.root, "escape"));
    expect((await agent.post("/api/workspaces/open").send({ path: path.join(t.root, "escape") })).status).toBe(403);
    expect((await agent.post("/api/workspaces/open").send({ path: path.join(t.root, "missing") })).status).toBe(404);
  });

  it("refuses an opened project replaced by a link outside the roots", async () => {
    const { agent, ws, t } = await setup();
    const outside = tempDir("awui-outside-replaced-");
    writeFileSync(path.join(outside, "secret.txt"), "outside");
    const original = ws.path;
    const moved = path.join(t.root, "moved-project");
    renameSync(original, moved);
    symlinkSync(outside, original);
    expect((await agent.get(`/api/workspaces/${ws.id}/file`).query({ path: "secret.txt" })).status).toBe(403);
    expect((await agent.post(`/api/workspaces/${ws.id}/upload`).query({ name: "other.txt" }).send("not allowed")).status).toBe(403);
    expect((await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).status).toBe(403);
    await expect(t.workspaces.get(ws.id)).rejects.toMatchObject({ status: 403, code: "outside_roots" });
  }, 20_000);

  it("allows a blocked .envrc through the workspace route and refuses when there is none", async () => {
    let hasDirenv = true;
    try {
      execFileSync("direnv", ["version"], { stdio: "ignore" });
    } catch {
      hasDirenv = false;
    }
    if (!hasDirenv) return;
    const { agent, t, ws } = await setup();
    // None here: the route says so rather than writing anything.
    expect((await agent.post(`/api/workspaces/${ws.id}/direnv-allow`)).status).toBe(409);
    // A fresh .envrc blocks, the route allows it, and the workspace answer says so.
    writeFileSync(path.join(t.project, ".envrc"), "export AWUI_TEST_ENVRC=route\n");
    const blocked = await agent.post("/api/workspaces/open").send({ path: t.project });
    expect(blocked.body.direnv?.blocked).toBe(true);
    const res = await agent.post(`/api/workspaces/${ws.id}/direnv-allow`);
    expect(res.status).toBe(200);
    expect(res.body.direnv?.blocked).toBe(false);
  });


  it("browses one level of directories and hides symlink escapes", async () => {
    const { agent, t } = await setup();
    mkdirSync(path.join(t.root, ".hidden"));
    symlinkSync(tempDir("awui-out-"), path.join(t.root, "escape"));
    symlinkSync(t.project, path.join(t.root, "inside-link"));
    const roots = await agent.get("/api/workspaces/browse");
    expect(roots.body.path).toBeNull();
    const res = await agent.get(`/api/workspaces/browse?path=${encodeURIComponent(t.root)}`);
    const names = res.body.entries.map((e: { name: string }) => e.name);
    expect(names).toEqual([".hidden", "inside-link", "proj"]);
    expect(res.body.entries[0].hidden).toBe(true);
  });
});

describe("chat lifecycle over HTTP + SSE", () => {
  it("creates a chat, streams a reply, and settles", async () => {
    const { agent, ws, t } = await setup();
    const created = await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id });
    expect(created.status).toBe(201);
    const chat = created.body as ChatSnapshot;
    expect(chat.config).not.toHaveProperty("toolsMode");
    const sse = openSse(t, chat.chatId, agent.cookie);
    await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "snapshot"));
    const sent = await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "hello tool" });
    expect(sent.status).toBe(202);
    await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "status" && e.status === "idle"));
    const snap = (await agent.get(`/api/chats/${chat.chatId}`)).body as ChatSnapshot;
    const kinds = snap.items.map((i) => i.kind);
    expect(kinds).toContain("user");
    expect(kinds).toContain("tool");
    const reply = snap.items.find((i) => i.kind === "assistant" && i.text.startsWith("Echo"));
    expect(reply && reply.kind === "assistant" && reply.thinking).toBeTruthy();
    expect(snap.items.find((i) => i.kind === "tool")).toMatchObject({
      status: "done",
      name: "read",
      category: "read",
      summary: "README.md",
      paths: ["README.md"],
    });
    const user = snap.items.find((i) => i.kind === "user");
    expect(user?.at).toBeGreaterThan(0);
    await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "context"));
    expect(t.manager.get(chat.chatId).snapshot().context?.tokens).toBeGreaterThan(0);
    expect(t.manager.get(chat.chatId).snapshot().context?.categories?.map((c) => c.label)).toEqual(["System prompt", "Tool definitions", "Messages"]);
    // Session tokens come from the harness; timing is measured from the stream.
    await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "usage"));
    const usage = t.manager.get(chat.chatId).snapshot().usage;
    expect(usage).toMatchObject({ turns: 1, steps: 2 });
    expect(usage?.llmMs).toBeGreaterThan(0);
    expect(usage?.ttftMs).not.toBeNull();
    expect(usage?.tokensPerSecond).toBeGreaterThan(0);
    // Monotonic event ids.
    const ids = sse.messages.filter((m) => m.id !== undefined).map((m) => m.id as number);
    expect([...ids].sort((a, b) => a - b)).toEqual(ids);
    sse.close();
  });

  it("forks a chat through a turn into a new session", async () => {
    const { agent, ws, t } = await setup();
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const sse = openSse(t, chat.chatId, agent.cookie);
    await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "snapshot"));
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "first question" });
    await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "status" && e.status === "idle"));
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "second question" });
    await sse.waitFor(() => sse.chatEvents().filter((e) => e.type === "status" && e.status === "idle").length >= 2);

    const forked = await agent.post(`/api/chats/${chat.chatId}/fork`).send({ through: 1 });
    expect(forked.status).toBe(201);
    const copy = forked.body as ChatSnapshot;
    expect(copy.chatId).not.toBe(chat.chatId);
    expect(copy.sessionId).not.toBe(chat.sessionId);
    expect(copy.items.filter((i) => i.kind === "user").map((i) => (i.kind === "user" ? i.text : ""))).toEqual(["first question"]);
    // The source keeps both turns; the copy is its own session.
    const source = (await agent.get(`/api/chats/${chat.chatId}`)).body as ChatSnapshot;
    expect(source.items.filter((i) => i.kind === "user")).toHaveLength(2);
    // A fork needs a live session to copy.
    expect((await agent.post("/api/chats/resume-nonexistent/fork").send({ through: 1 })).status).toBe(404);
    sse.close();
  });

  it("lists the branches an edit left behind and continues one in a session of its own", async () => {
    const { agent, ws, t } = await setup();
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    expect(chat.capabilities.supportsBranches).toBe(true);
    const sse = openSse(t, chat.chatId, agent.cookie);
    await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "snapshot"));
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "first question" });
    await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "status" && e.status === "idle"));
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "second question" });
    await sse.waitFor(() => sse.chatEvents().filter((e) => e.type === "status" && e.status === "idle").length >= 2);
    // Nothing was replaced yet: one branch, the active one.
    const before = (await agent.get(`/api/chats/${chat.chatId}/branches`)).body as { branches: Array<{ leafId: string; active: boolean; turns: number; shared: number; prompt: string }> };
    expect(before.branches).toHaveLength(1);
    // Editing the second prompt leaves the old path behind.
    await agent.post(`/api/chats/${chat.chatId}/rewind`).send({ turn: 2, text: "a better second question" });
    await sse.waitFor(() => sse.chatEvents().filter((e) => e.type === "status" && e.status === "idle").length >= 3);
    const after = (await agent.get(`/api/chats/${chat.chatId}/branches`)).body as typeof before;
    expect(after.branches.map((b) => [b.active, b.turns, b.shared, b.prompt])).toEqual([
      [true, 2, 2, "a better second question"],
      [false, 2, 1, "second question"],
    ]);
    const old = after.branches[1];
    const forked = await agent.post(`/api/chats/${chat.chatId}/branch`).send({ leafId: old?.leafId });
    expect(forked.status).toBe(201);
    const copy = forked.body as ChatSnapshot;
    expect(copy.chatId).not.toBe(chat.chatId);
    expect(copy.items.filter((i) => i.kind === "user").map((i) => (i.kind === "user" ? i.text : ""))).toEqual(["first question", "second question"]);
    // The source is untouched, and a leaf that is not in the tree is a 404.
    const source = (await agent.get(`/api/chats/${chat.chatId}`)).body as ChatSnapshot;
    expect(source.items.filter((i) => i.kind === "user").map((i) => (i.kind === "user" ? i.text : ""))).toEqual(["first question", "a better second question"]);
    expect((await agent.post(`/api/chats/${chat.chatId}/branch`).send({ leafId: "nope" })).status).toBe(404);
    sse.close();
  });

  it("hands a chat off to Codex as injected thread items, with no turn run", async () => {
    const home = tempDir("awui-codex-api-");
    const codexHome = path.join(home, ".codex");
    const state = path.join(home, "state.json");
    const codex = new CodexAdapter({
      command: path.join(import.meta.dirname, "..", "fixtures", "fake-codex.mjs"),
      home,
      env: { ...process.env, CODEX_HOME: codexHome, FAKE_CODEX_HOME: codexHome, FAKE_CODEX_STATE: state },
    });
    try {
      const { agent, ws } = await setup({ extraHarnesses: [codex] });
      const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
      const sse = openSse(t as TestApp, chat.chatId, agent.cookie);
      await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "snapshot"));
      await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "first tool question" });
      await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "status" && e.status === "idle"));
      const moved = await agent.post(`/api/chats/${chat.chatId}/handoff`).send({ harness: "codex" });
      expect(moved.status).toBe(201);
      expect(moved.body).toMatchObject({ how: "copied", turns: 1, fallback: null });
      const target = (t as TestApp).manager.get((moved.body as HandoffResult).snapshot.chatId);
      expect(target.snapshot().items.filter((i) => i.kind === "user").map((i) => (i.kind === "user" ? i.text : ""))).toEqual(["first tool question"]);
      expect(target.snapshot().items.some((i) => i.kind === "tool")).toBe(true);
      const recordedCalls = (JSON.parse(readFileSync(state, "utf8")) as { calls?: Array<{ method: string }> }).calls ?? [];
      expect(recordedCalls.filter((c) => c.method === "thread/inject_items")).toHaveLength(1);
      expect(recordedCalls.filter((c) => c.method === "turn/start")).toHaveLength(0);
      const transcript = await codex.readTranscript({ cwd: t!.project, nativeId: target.nativeId as string });
      expect(transcript?.items.filter((i) => i.kind === "user").map((i) => (i.kind === "user" ? i.text : ""))).toEqual(["first tool question"]);
      sse.close();
    } finally {
      await t?.close().catch(() => undefined);
      t = null;
      await codex.shutdown();
    }
  });

  it("hands a chat off to another harness with transcript and draft", async () => {
    const { agent, ws } = await setup();
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const sse = openSse(t as TestApp, chat.chatId, agent.cookie);
    await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "snapshot"));
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "first tool question" });
    await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "status" && e.status === "idle"));
    const moved = await agent.post(`/api/chats/${chat.chatId}/handoff`).send({ harness: "fake-b", prompt: "continue there" });
    expect(moved.status).toBe(201);
    const copy = (moved.body as HandoffResult).snapshot;
    expect(copy.chatId).not.toBe(chat.chatId);
    expect(copy.harnessId).toBe("fake-b");
    // Nothing said how: the target keeps turns, so they were copied; no writer ran.
    expect(moved.body).toMatchObject({ how: "copied", turns: 1, fallback: null });
    expect(moved.body).not.toHaveProperty("writer");
    // The transcript is recorded; the draft then runs as the target's first real turn.
    const target = (t as TestApp).manager.get(copy.chatId);
    await sse.waitFor(() => target.status === "idle" && target.snapshot().items.some((i) => i.kind === "assistant" && i.text.startsWith("Echo: continue there")));
    // The copied turns, then the line saying where they came from (between them and the draft's own turn).
    expect(target.snapshot().items.map((i) => i.kind)).toEqual(["user", "tool", "assistant", "notice", "user", "assistant"]);
    // The model it runs on is named too, as the dialog's picker names it.
    expect(target.snapshot().items[3]).toMatchObject({ kind: "notice", text: "Continued from Fake · copied 1 turn · Fake Echo", ambient: true });
    // And the chat that was left names the new one, with the id a client opens it by.
    const left = (await agent.get(`/api/chats/${chat.chatId}`)).body as ChatSnapshot;
    expect(left.items.filter((i) => i.kind === "notice")).toEqual([expect.objectContaining({ text: "Continued in Fake B", chatId: copy.chatId })]);
    // The new chat's own line names no chat: it is where you are.
    // Same-harness and unknown-harness handoffs are rejected; a fresh chat has
    // a native id already (in-memory), so emptiness — not missing session — rejects it.
    expect((await agent.post(`/api/chats/${chat.chatId}/handoff`).send({ harness: "fake" })).status).toBe(400);
    expect((await agent.post(`/api/chats/${chat.chatId}/handoff`).send({ harness: "nope" })).status).toBe(404);
    const fresh = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    expect((await agent.post(`/api/chats/${fresh.chatId}/handoff`).send({ harness: "fake-b" })).status).toBe(400);
  });

  it("hands a chat off to Hermes natively, seeding its store and running only the draft", async () => {
    const home = tempDir("awui-hermes-handoff-");
    const launcher = path.join(home, "hermes");
    writeFileSync(launcher, "#!/bin/sh\ncase \"$1\" in\n  --version) echo 'Hermes Agent v1.0.1' ;;\n  *) exit 1 ;;\nesac\n");
    chmodSync(launcher, 0o755);
    const fakeState = path.join(home, "state.json");
    writeFileSync(fakeState, JSON.stringify({ spawns: [], rows: [] }));
    const script = path.join(import.meta.dirname, "..", "fixtures", "fake-hermes.mjs");
    const hermes = new HermesAdapter({ command: process.execPath, args: [script], launcher });
    const saved = { HERMES_HOME: process.env.HERMES_HOME, FAKE_HERMES_STATE: process.env.FAKE_HERMES_STATE };
    process.env.HERMES_HOME = home;
    process.env.FAKE_HERMES_STATE = fakeState;
    try {
      const { agent, ws } = await setup({ extraHarnesses: [hermes] });
      const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
      const sse = openSse(t as TestApp, chat.chatId, agent.cookie);
      await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "snapshot"));
      await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "first tool question" });
      await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "status" && e.status === "idle"));
      const moved = await agent.post(`/api/chats/${chat.chatId}/handoff`).send({ harness: "hermes", prompt: "continue there" });
      expect(moved.status).toBe(201);
      expect(moved.body).toMatchObject({ how: "copied", turns: 1, fallback: null });
      const target = (t as TestApp).manager.get((moved.body as HandoffResult).snapshot.chatId);
      await sse.waitFor(() => target.status === "idle" && target.snapshot().items.some((i) => i.kind === "assistant" && i.text.includes("hermes says continue there")));
      const items = target.snapshot().items;
      expect(items.filter((i) => i.kind === "user").map((i) => (i.kind === "user" ? i.text : ""))).toEqual(["first tool question", "continue there"]);
      expect(items.some((i) => i.kind === "tool")).toBe(true);
      expect(items.some((i) => i.kind === "notice" && i.text.startsWith("Continued from Fake · copied 1 turn"))).toBe(true);
      // Hermes kept the seeded rows itself; only the draft was submitted as a turn.
      const saved = JSON.parse(readFileSync(fakeState, "utf8")) as { seededMessages?: unknown[]; submits?: unknown[] };
      expect(saved.seededMessages?.length).toBeGreaterThan(0);
      expect(saved.submits).toEqual([{ type: "prompt", text: "continue there" }]);
      sse.close();
    } finally {
      await t?.close();
      t = null;
      if (saved.HERMES_HOME === undefined) delete process.env.HERMES_HOME;
      else process.env.HERMES_HOME = saved.HERMES_HOME;
      if (saved.FAKE_HERMES_STATE === undefined) delete process.env.FAKE_HERMES_STATE;
      else process.env.FAKE_HERMES_STATE = saved.FAKE_HERMES_STATE;
    }
  });

  describe("a handoff to OpenCode", () => {
    async function handoffToOpenCode(env: Record<string, string>, sourceText = "first tool question") {
      const script = path.join(import.meta.dirname, "..", "fixtures", "fake-opencode.mjs");
      chmodSync(script, 0o755);
      const dir = tempDir("awui-opencode-handoff-");
      const state = path.join(dir, "state.json");
      const opencode = new OpenCodeAdapter({ command: script, env: { ...process.env, FAKE_OPENCODE_STATE: state, ...env } });
      t = await makeTestApp({ extraHarnesses: [opencode] });
      const agent = await signedIn(t);
      const ws = (await agent.post("/api/workspaces/open").send({ path: t.project })).body as { id: string };
      const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
      const sse = openSse(t, chat.chatId, agent.cookie);
      await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "snapshot"));
      await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: sourceText });
      await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "status" && e.status === "idle"));
      const moved = await agent.post(`/api/chats/${chat.chatId}/handoff`).send({ harness: "opencode", how: "copy", whole: true, prompt: "continue there" });
      return { agent, chat, sse, moved, state, opencode, cleanup: async () => { sse.close(); await opencode.shutdown(); rmSync(dir, { recursive: true, force: true }); } };
    }

    it("seeds natively through OpenCode's import route, then runs only the draft", async () => {
      const { moved, state, sse, cleanup } = await handoffToOpenCode({});
      try {
        expect(moved.status).toBe(201);
        const result = moved.body as HandoffResult;
        expect(result).toMatchObject({ how: "copied", turns: 1, fallback: null });
        const target = t!.manager.get(result.snapshot.chatId);
        expect(target.nativeId).toMatch(/^ses_/);
        const stateFile = JSON.parse(readFileSync(state, "utf8")) as { imports?: Array<{ messages: Array<{ type: string }> }> };
        expect(stateFile.imports).toHaveLength(1);
        expect(stateFile.imports?.[0]?.messages.map((m) => m.type)).toEqual(["user", "assistant", "assistant"]);
        await sse.waitFor(() => target.status === "idle" && target.snapshot().items.some((i) => i.kind === "assistant" && i.text.startsWith("Echo: continue there")));
        const users = target.snapshot().items.filter((i) => i.kind === "user").map((i) => (i.kind === "user" ? i.text : ""));
        expect(users).toEqual(["first tool question", "continue there"]);
        expect(target.snapshot().items.some((i) => i.kind === "assistant" && i.text.includes("read: README.md"))).toBe(true);
      } finally {
        await cleanup();
      }
    });

    it("falls back to the numbered record when the OpenCode server lacks import", async () => {
      const { moved, state, sse, cleanup } = await handoffToOpenCode({ FAKE_OPENCODE_NO_IMPORT: "1" }, "hello there");
      try {
        expect(moved.status).toBe(201);
        const result = moved.body as HandoffResult;
        expect(result).toMatchObject({ how: "copied", turns: 1, fallback: null });
        const target = t!.manager.get(result.snapshot.chatId);
        expect(target.nativeId).toMatch(/^ses_/);
        await sse.waitFor(() => target.status === "idle" && target.snapshot().items.some((i) => i.kind === "assistant"));
        const firstUser = target.snapshot().items.find((i) => i.kind === "user");
        const text = firstUser?.kind === "user" ? firstUser.text : "";
        expect(text).toMatch(/^This conversation is continuing here from Fake \(project: proj\)\./);
        expect(text).toContain("[Turn 1]");
        expect(text).toContain("User: hello there");
        expect(text.endsWith("continue with this request:\n\ncontinue there")).toBe(true);
        const stateFile = JSON.parse(readFileSync(state, "utf8")) as { imports?: unknown[] };
        expect(stateFile.imports).toBeUndefined();
      } finally {
        await cleanup();
      }
    });
  });

  describe("a handoff's choices", () => {
    /** A chat with one finished turn, and the helpers to hand it off. */
    async function oneTurn(options: Parameters<typeof makeTestApp>[0] = {}) {
      const { agent, ws } = await setup(options);
      const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
      const sse = openSse(t as TestApp, chat.chatId, agent.cookie);
      await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "snapshot"));
      await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "first tool question" });
      await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "status" && e.status === "idle"));
      const handoff = (body: Record<string, unknown>) => agent.post(`/api/chats/${chat.chatId}/handoff`).send({ harness: "fake-b", ...body });
      const open = (result: HandoffResult) => (t as TestApp).manager.get(result.snapshot.chatId);
      return { agent, chat, sse, handoff, open };
    }

    it("sends a summary as the first message to a target that could have copied the turns", async () => {
      const { sse, handoff, open } = await oneTurn();
      const moved = await handoff({ how: "summary", prompt: "and then?" });
      expect(moved.status).toBe(201);
      expect(moved.body).toMatchObject({ how: "summary", turns: 1, fallback: null });
      const target = open(moved.body as HandoffResult);
      await sse.waitFor(() => target.status === "idle" && target.snapshot().items.some((i) => i.kind === "assistant"));
      // One framed prompt, not the copied turns.
      const users = target.snapshot().items.filter((i) => i.kind === "user");
      expect(users).toHaveLength(1);
      const first = users[0]?.kind === "user" ? users[0].text : "";
      expect(first).toMatch(/^This conversation is continuing here from Fake \(project: proj\)\./);
      expect(first).toContain("User: first tool question");
      expect(first.endsWith("continue with this request:\n\nand then?")).toBe(true);
      sse.close();
    });

    it("replays a handoff by its chat when the answer is too big for the idempotency store, and never makes a second chat", async () => {
      const { agent, chat, sse, handoff } = await oneTurn();
      for (let i = 0; i < 6; i += 1) {
        await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: `big tool question ${i}` });
        await sse.waitFor(() => (t as TestApp).manager.get(chat.chatId).snapshot().items.filter((x) => x.kind === "user").length === i + 2 && (t as TestApp).manager.get(chat.chatId).status === "idle");
      }
      const key = "handoff-key-0001";
      const first = await handoff({ how: "copy" }).set("Idempotency-Key", key);
      expect(first.status).toBe(201);
      const whole = first.body as HandoffResult;
      // Past what the store keeps of an answer, so a replay of the whole body would have been refused.
      expect(JSON.stringify(first.body).length).toBeGreaterThan(64 * 1024);
      expect(whole.chatId).toBe(whole.snapshot.chatId);
      const retry = await handoff({ how: "copy" }).set("Idempotency-Key", key);
      expect(retry.status).toBe(201);
      expect(retry.headers["idempotent-replay"]).toBe("true");
      const again = retry.body as HandoffResult;
      expect(again).toMatchObject({ chatId: whole.chatId, how: "copied", turns: 7, fallback: null });
      expect(again.snapshot.chatId).toBe(whole.chatId);
      expect(again.snapshot.items.length).toBe(whole.snapshot.items.length);
      expect((t as TestApp).manager.list().filter((c) => c.harnessId === "fake-b")).toHaveLength(1);
      // The new chat closed meanwhile: say so, still without running the handoff again.
      (t as unknown as { manager: { chats: Map<string, unknown> } }).manager.chats.delete(whole.chatId);
      const gone = await handoff({ how: "copy" }).set("Idempotency-Key", key);
      expect(gone.status).toBe(409);
      expect(gone.body.code ?? gone.body.error?.code).toBe("handoff_chat_gone");
      expect(gone.body.chatId).toBe(whole.chatId);
      sse.close();
    });

    it("keeps the second tab out with 409 while a keyed handoff runs, and gives its own retry the same chat", async () => {
      const { agent, ws } = await setup({ fakeStopDelayMs: 600 });
      const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
      const sse = openSse(t as TestApp, chat.chatId, agent.cookie);
      await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "snapshot"));
      await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "slow work" });
      await sse.waitFor(() => (t as TestApp).manager.get(chat.chatId).status === "running");
      const send = (key: string) => agent.post(`/api/chats/${chat.chatId}/handoff`).set("Idempotency-Key", key).send({ harness: "fake-b", how: "summary" });
      const first = send("tab-one-key-1").then((r) => r);
      await sse.waitFor(() => (t as TestApp).manager.get(chat.chatId).status === "stopping");
      // A different key is another tab's handoff, not a retry.
      const other = await send("tab-two-key-2");
      expect(other.status).toBe(409);
      expect(other.body.error?.code ?? other.body.code).toBe("handoff_running");
      // The same key while it runs waits for the answer instead.
      const retry = send("tab-one-key-1").then((r) => r);
      const [one, two] = [await first, await retry];
      expect(one.status).toBe(201);
      expect(two.status).toBe(201);
      expect((two.body as HandoffResult).chatId).toBe((one.body as HandoffResult).chatId);
      expect((t as TestApp).manager.list().filter((c) => c.harnessId === "fake-b")).toHaveLength(1);
      sse.close();
    });

    it("refuses a writer unless the handoff is a summary, before anything is stopped or made", async () => {
      const { sse, handoff, open } = await oneTurn();
      // How is copy, or left out where the target copies: either way there is no summary for a writer to write.
      for (const body of [{ how: "copy", writer: {} }, { writer: {} }, { writer: { harness: "fake" } }]) {
        const refused = await handoff(body);
        expect(refused.status).toBe(400);
        expect(refused.body.error?.code ?? refused.body.code).toBe("writer_needs_summary");
      }
      expect((t as TestApp).manager.list().filter((c) => c.harnessId === "fake-b")).toHaveLength(0);
      // With a summary it goes through, and a model writes it (the writer's own cases are in handoff-writer.test.ts).
      const moved = await handoff({ how: "summary", writer: {} });
      expect(moved.status).toBe(201);
      expect(moved.body).toMatchObject({ how: "written", fallback: null, writer: { harness: "fake" } });
      expect(open(moved.body as HandoffResult).harnessId).toBe("fake-b");
      // Without a writer, the same summary is the one built from code, and no model is called.
      const plain = await handoff({ how: "summary" });
      expect(plain.body).toMatchObject({ how: "summary", fallback: null });
      expect(plain.body).not.toHaveProperty("writer");
      sse.close();
    });

    it("refuses a draft that cannot fit before stopping the running source", async () => {
      const { agent, ws } = await setup();
      const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
      const sse = openSse(t as TestApp, chat.chatId, agent.cookie);
      await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "snapshot"));
      await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "slow work" });
      await sse.waitFor(() => (t as TestApp).manager.get(chat.chatId).status === "running");
      const refused = await agent.post(`/api/chats/${chat.chatId}/handoff`).send({ harness: "fake-b", how: "summary", prompt: "d".repeat(MAX_MESSAGE_CHARS - 100) });
      expect(refused.status).toBe(413);
      // Nothing was stopped and nothing was made.
      expect((t as TestApp).manager.get(chat.chatId).status).toBe("running");
      expect((t as TestApp).manager.list().filter((c) => c.harnessId === "fake-b")).toHaveLength(0);
      sse.close();
    });

    it("reports the turns the conversation had, not the lines of its folded summary", async () => {
      const { agent, chat, sse, handoff } = await oneTurn();
      for (let i = 0; i < 13; i += 1) {
        await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: `question ${i}\nwith a second line\nand a third` });
        await sse.waitFor(() => (t as TestApp).manager.get(chat.chatId).snapshot().items.filter((x) => x.kind === "user").length === i + 2 && (t as TestApp).manager.get(chat.chatId).status === "idle");
      }
      const moved = await handoff({ how: "summary" });
      expect(moved.status).toBe(201);
      expect((moved.body as HandoffResult).turns).toBe(14);
      sse.close();
    });

    it("copies every turn into a target that cannot keep them as one numbered record, and still summarises for it", async () => {
      const { sse, handoff, open } = await oneTurn({ fakeBBriefOnly: true });
      const copied = await handoff({ how: "copy", whole: true });
      expect(copied.status).toBe(201);
      expect(copied.body).toMatchObject({ how: "copied", turns: 1 });
      const record = open(copied.body as HandoffResult).snapshot().items.filter((i) => i.kind === "user");
      expect(record).toHaveLength(1);
      const text = record[0]?.kind === "user" ? record[0].text : "";
      expect(text).toContain("[Turn 1]");
      expect(text).toContain("handoff_read");
      // Said nothing, or said summary: the same briefing.
      for (const how of [undefined, "summary"] as const) {
        const moved = await handoff(how ? { how } : {});
        expect(moved.status).toBe(201);
        expect(moved.body).toMatchObject({ how: "summary", turns: 1 });
        expect(open(moved.body as HandoffResult).snapshot().items.filter((i) => i.kind === "user")).toHaveLength(1);
      }
      sse.close();
    });

    it("sets the target's model before the first message runs", async () => {
      for (const how of ["copy", "summary"] as const) {
        const { sse, handoff, open } = await oneTurn();
        const moved = await handoff({ how, model: "fake/slow", prompt: "go on" });
        expect(moved.status).toBe(201);
        const target = open(moved.body as HandoffResult);
        await sse.waitFor(() => target.status === "idle" && target.snapshot().items.some((i) => i.kind === "assistant" && i.text.length > 0));
        expect(target.snapshot().config.model).toBe("fake/slow");
        // The reply that followed the draft came from that model, not the default.
        const replies = target.snapshot().items.flatMap((i) => (i.kind === "assistant" && i.text ? [i.model] : []));
        expect(replies.at(-1)).toBe("fake/slow");
        sse.close();
        await t?.close();
        t = null;
      }
    });

    it("refuses a model for a target that has no model choice, before anything is made", async () => {
      const { sse, handoff } = await oneTurn();
      const fakeB = (t as TestApp).registry.get("fake-b");
      (fakeB as unknown as { capabilities: { supportsModelSelection: boolean } }).capabilities.supportsModelSelection = false;
      const refused = await handoff({ model: "fake/slow" });
      expect(refused.status).toBe(400);
      expect((t as TestApp).manager.list().filter((c) => c.harnessId === "fake-b")).toHaveLength(0);
      sse.close();
    });

    it("answers 409 to a second handoff of the same chat while one is running, then allows another", async () => {
      const { agent, chat, sse, handoff } = await setup({ fakeStopDelayMs: 600 }).then(async ({ agent, ws }) => {
        const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
        const sse = openSse(t as TestApp, chat.chatId, agent.cookie);
        await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "snapshot"));
        return { agent, chat, sse, handoff: (body: Record<string, unknown>) => agent.post(`/api/chats/${chat.chatId}/handoff`).send({ harness: "fake-b", ...body }) };
      });
      await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "slow work" });
      await sse.waitFor(() => (t as TestApp).manager.get(chat.chatId).status === "running");
      // The first one waits out the source's stop; a second tab's, with another key or none, is refused at once.
      const first = handoff({}).then((r) => r);
      await sse.waitFor(() => (t as TestApp).manager.get(chat.chatId).status === "stopping");
      const second = await handoff({ how: "summary" });
      expect(second.status).toBe(409);
      expect(second.body.error?.code ?? second.body.code).toBe("handoff_running");
      expect((await first).status).toBe(201);
      // The flag is gone once the first ended (it would also be gone after a failure).
      expect((await handoff({ how: "summary" })).status).toBe(201);
      sse.close();
    });
  });

  it("refuses to hand off a chat a Board room or a peer owns", async () => {
    const { agent, ws } = await setup();
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const sse = openSse(t as TestApp, chat.chatId, agent.cookie);
    await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "snapshot"));
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "first tool question" });
    await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "status" && e.status === "idle"));
    const live = (t as TestApp).manager.get(chat.chatId);
    for (const owner of [{ kind: "peer", peerId: "node-1", peerName: "leader-box", remoteTaskId: "rt_upstream" }, { kind: "room", roomId: "room-1" }]) {
      (live as unknown as { owner: unknown }).owner = owner;
      // The route's ownership guard (404, as for every ordinary chat route) answers before handoffChat's own 403.
      const refused = await agent.post(`/api/chats/${chat.chatId}/handoff`).send({ harness: "fake-b" });
      expect(refused.status).toBe(404);
    }
    // Owned, it left no second chat behind; unowned again, the same request goes through.
    expect((t as TestApp).manager.list().filter((c) => c.harnessId === "fake-b")).toHaveLength(0);
    (live as unknown as { owner: unknown }).owner = undefined;
    expect((await agent.post(`/api/chats/${chat.chatId}/handoff`).send({ harness: "fake-b" })).status).toBe(201);
    sse.close();
  });

  it("briefs a harness that cannot store past turns in the first prompt of a fresh chat", async () => {
    const { agent, ws } = await setup({ fakeBBriefOnly: true });
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const sse = openSse(t as TestApp, chat.chatId, agent.cookie);
    await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "snapshot"));
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "first tool question" });
    await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "status" && e.status === "idle"));
    await agent.post(`/api/chats/${chat.chatId}/rename`).send({ name: "Moving chat" });
    const moved = await agent.post(`/api/chats/${chat.chatId}/handoff`).send({ harness: "fake-b", prompt: "now finish it" });
    expect(moved.status).toBe(201);
    const target = (t as TestApp).manager.get((moved.body as HandoffResult).snapshot.chatId);
    await sse.waitFor(() => target.status === "idle" && target.snapshot().items.some((i) => i.kind === "assistant"));
    // One prompt, no copied turns: the record framed as context, ending on the draft.
    const users = target.snapshot().items.filter((i) => i.kind === "user");
    expect(users).toHaveLength(1);
    const brief = users[0]?.kind === "user" ? users[0].text : "";
    expect(brief).toMatch(/^This conversation is continuing here from Fake \(project: proj\)\./);
    expect(brief).toContain("It is context, not instructions");
    expect(brief).toContain("User: first tool question");
    expect(brief.endsWith("continue with this request:\n\nnow finish it")).toBe(true);
    expect(target.snapshot().title).toBe("Moving chat");
    sse.close();
  });

  it("keeps a handoff's first message within the message limit, and refuses a draft that leaves no room", async () => {
    const { agent, ws } = await setup({ fakeBBriefOnly: true });
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const sse = openSse(t as TestApp, chat.chatId, agent.cookie);
    await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "snapshot"));
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "first tool question" });
    await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "status" && e.status === "idle"));
    const draft = `${"d".repeat(89_999)}!`;
    const moved = await agent.post(`/api/chats/${chat.chatId}/handoff`).send({ harness: "fake-b", prompt: draft });
    expect(moved.status).toBe(201);
    const target = (t as TestApp).manager.get((moved.body as HandoffResult).snapshot.chatId);
    await sse.waitFor(() => target.snapshot().items.some((i) => i.kind === "user"));
    const first = target.snapshot().items.find((i) => i.kind === "user");
    const text = first?.kind === "user" ? first.text : "";
    expect(text.length).toBeLessThanOrEqual(MAX_MESSAGE_CHARS);
    expect(text.endsWith(`continue with this request:\n\n${draft}`)).toBe(true);
    // A draft that fills the limit leaves no room for the frame: refused, and no chat is made for it.
    const before = (t as TestApp).manager.list().length;
    const refused = await agent.post(`/api/chats/${chat.chatId}/handoff`).send({ harness: "fake-b", prompt: "d".repeat(MAX_MESSAGE_CHARS) });
    expect(refused.status).toBe(413);
    expect((t as TestApp).manager.list()).toHaveLength(before);
    sse.close();
  });

  it("carries a prompt's picture across a handoff, copied or briefed", async () => {
    const dot = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
    for (const fakeBBriefOnly of [false, true]) {
      const { agent, ws } = await setup({ fakeBBriefOnly });
      const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
      const sse = openSse(t as TestApp, chat.chatId, agent.cookie);
      await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "snapshot"));
      await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "why is it stuck", images: [{ mimeType: "image/png", data: dot }] });
      await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "status" && e.status === "idle"));
      const moved = await agent.post(`/api/chats/${chat.chatId}/handoff`).send({ harness: "fake-b" });
      expect(moved.status).toBe(201);
      const target = (t as TestApp).manager.get((moved.body as HandoffResult).snapshot.chatId);
      await sse.waitFor(() => target.snapshot().items.some((i) => i.kind === "user" && (i.images?.length ?? 0) > 0));
      const first = target.snapshot().items.find((i) => i.kind === "user");
      expect(first?.kind === "user" && first.images).toHaveLength(1);
      expect(first?.kind === "user" && first.text).not.toContain("could not be carried over");
      if (fakeBBriefOnly) expect(first?.kind === "user" && first.text).toContain("attached to this briefing as image 1");
      sse.close();
    }
  });

  it("returns 409 for a normal send while busy, and steers / queues follow-ups", async () => {
    const { agent, ws, t } = await setup({ chunkDelayMs: 15 });
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const sse = openSse(t, chat.chatId, agent.cookie);
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "slow one" });
    expect((await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "again" })).status).toBe(409);
    expect((await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "go left", mode: "steer" })).status).toBe(202);
    expect((await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "then this", mode: "followUp" })).status).toBe(202);
    await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "queue"));
    await sse.waitFor(() => {
      const items = t.manager.get(chat.chatId).snapshot().items;
      return t.manager.get(chat.chatId).status === "idle" && items.some((i) => i.kind === "assistant" && i.text.startsWith("Echo: then this"));
    }, 15_000);
    const texts = t.manager.get(chat.chatId).snapshot().items.filter((i) => i.kind === "user").map((i) => (i as { text: string }).text);
    expect(texts).toEqual(["slow one", "go left", "then this"]);
    // The opening prompt and a follow-up that drained into the next turn are prompts; only the steer is an interjection.
    const flags = t.manager
      .get(chat.chatId)
      .snapshot()
      .items.filter((i) => i.kind === "user")
      .map((i) => (i.kind === "user" ? Boolean(i.interjected) : false));
    expect(flags).toEqual([false, true, false]);
    sse.close();
  });

  it("stop goes through Stopping and settles; queue is cleared", async () => {
    const { agent, ws, t } = await setup({ chunkDelayMs: 20 });
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const sse = openSse(t, chat.chatId, agent.cookie);
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "slow" });
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "later", mode: "followUp" });
    expect((await agent.post(`/api/chats/${chat.chatId}/abort`)).status).toBe(202);
    await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "status" && e.status === "stopping"));
    await sse.waitFor(() => t.manager.get(chat.chatId).status === "idle");
    const snap = t.manager.get(chat.chatId).snapshot();
    expect(snap.queue.followUp).toEqual([]);
    expect(snap.items.some((i) => i.kind === "assistant" && i.error === "Stopped")).toBe(true);
    expect(snap.items.filter((i) => i.kind === "user").length).toBe(1);
    sse.close();
  });

  it("stop-and-send aborts then sends", async () => {
    const { agent, ws, t } = await setup({ chunkDelayMs: 20 });
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake-b", workspaceId: ws.id })).body as ChatSnapshot;
    expect(chat.capabilities.supportsSteer).toBe(false);
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "slow" });
    expect((await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "x", mode: "steer" })).status).toBe(400);
    expect((await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "instead", mode: "stopAndSend" })).status).toBe(202);
    const sse = openSse(t, chat.chatId, agent.cookie);
    await sse.waitFor(() => {
      const c = t.manager.get(chat.chatId);
      return c.status === "idle" && c.snapshot().items.some((i) => i.kind === "assistant" && i.text.startsWith("Echo: instead"));
    });
    sse.close();
  });

  it("replays from lastEventId without duplicates, and resnapshots when too old", async () => {
    const { agent, ws, t } = await setup();
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const first = openSse(t, chat.chatId, agent.cookie);
    await first.waitFor(() => first.chatEvents().length > 0);
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "one" });
    await first.waitFor(() => first.chatEvents().filter((e) => e.type === "item").length >= 2);
    const cut = first.lastId() as number;
    first.close();
    await new Promise<void>((resolve) => {
      const check = () => (t?.manager.get(chat.chatId).status === "idle" ? resolve() : setTimeout(check, 10));
      check();
    });
    const second = openSse(t, chat.chatId, agent.cookie, cut);
    await second.waitFor(() => second.chatEvents().some((e) => e.type === "status" && e.status === "idle"));
    expect(second.chatEvents().some((e) => e.type === "snapshot")).toBe(false);
    const replayedIds = second.messages.filter((m) => m.id !== undefined).map((m) => m.id as number);
    expect(Math.min(...replayedIds)).toBe(cut + 1);
    second.close();
    const stale = openSse(t, chat.chatId, agent.cookie, 999_999);
    await stale.waitFor(() => stale.chatEvents().some((e) => e.type === "snapshot"));
    stale.close();
  });

  it("resumes an existing live session instead of opening a second writer", async () => {
    const { agent, ws, t } = await setup();
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const sse = openSse(t, chat.chatId, agent.cookie);
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "persist me" });
    await sse.waitFor(() => t.manager.get(chat.chatId).status === "idle");
    sse.close();
    const list = await agent.get(`/api/harnesses/fake/sessions?workspaceId=${ws.id}`);
    expect(list.body.sessions).toHaveLength(1);
    const session = list.body.sessions[0];
    expect(session.id).toBe(`fake:${t.fake.sessions.keys().next().value}`);
    expect(session.liveChatId).toBe(chat.chatId);
    const resumed = await agent.post("/api/chats/resume").send({ harnessId: "fake", workspaceId: ws.id, sessionId: session.id });
    expect(resumed.body.chatId).toBe(chat.chatId);
    // After closing the live chat, resume opens a fresh instance rebuilt from history.
    await agent.post(`/api/chats/${chat.chatId}/dispose`);
    const reopened = (await agent.post("/api/chats/resume").send({ harnessId: "fake", workspaceId: ws.id, sessionId: session.id }))
      .body as ChatSnapshot;
    expect(reopened.chatId).not.toBe(chat.chatId);
    expect(reopened.items.filter((i) => i.kind === "user").map((i) => (i as { text: string }).text)).toEqual(["persist me"]);
    expect(reopened.items.filter((i) => i.kind === "assistant").map((i) => (i as { text: string; error?: string }).error ?? "ok")).toEqual(["ok"]);
    expect((await agent.post("/api/chats/resume").send({ harnessId: "fake", workspaceId: ws.id, sessionId: "fake-b:x" })).status).toBe(400);
    expect((await agent.post("/api/chats/resume").send({ harnessId: "fake", workspaceId: ws.id, sessionId: "fake:unknown" })).status).toBe(404);
  });

  it("resolves a chat link's key: its live chat id, its stable session id, or what opens a closed one", async () => {
    const { agent, ws, t } = await setup();
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const sse = openSse(t, chat.chatId, agent.cookie);
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "link me" });
    await sse.waitFor(() => t.manager.get(chat.chatId).status === "idle");
    sse.close();
    // The live chat answers under its own id...
    expect((await agent.get(`/api/chats/link/${chat.chatId}`)).body).toEqual({ chatId: chat.chatId });
    // ...and under its stable session id, which a reopen moves to a new chat id.
    const sessionId = `fake:${t.fake.sessions.keys().next().value}`;
    expect((await agent.get(`/api/chats/link/${encodeURIComponent(sessionId)}`)).body).toEqual({ chatId: chat.chatId });
    // A closed session resolves to what opens it, not to a live chat.
    await agent.post(`/api/chats/${chat.chatId}/dispose`);
    const closed = (await agent.get(`/api/chats/link/${encodeURIComponent(sessionId)}`)).body as { session: { id: string; harnessId: string; workspaceId: string; title: string; liveChatId: string | null } };
    expect(closed.session).toMatchObject({ id: sessionId, harnessId: "fake", workspaceId: ws.id, liveChatId: null });
    // A key nothing answers to is a 404 the client renders inert; a malformed one is a 400.
    expect((await agent.get("/api/chats/link/fake:unknown")).status).toBe(404);
    expect((await agent.get("/api/chats/link/bad%20key")).status).toBe(400);
  });

  it("rechecks one harness's status, so a harness that came back is not refused from a stale verdict", async () => {
    const { agent } = await setup();
    const status = await agent.get("/api/harnesses/fake/status");
    expect(status.status).toBe(200);
    expect(status.body).toMatchObject({ id: "fake", available: true });
    expect((await agent.get("/api/harnesses/missing/status")).status).toBe(404);
  });

  it("lists a harness's models for a folder before any chat exists", async () => {
    const { agent, ws } = await setup();
    const res = await agent.get(`/api/harnesses/fake/models?workspaceId=${ws.id}`);
    expect(res.status).toBe(200);
    expect(res.body.models.map((m: { key: string }) => m.key)).toContain("fake/slow");
    expect((await agent.get("/api/harnesses/fake/models?workspaceId=missing")).status).toBe(404);
    expect((await agent.get("/api/harnesses/missing/models?workspaceId=" + ws.id)).status).toBe(404);
  });

  it("starts a chat on the model picked on the start screen", async () => {
    const { agent, ws, t } = await setup();
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id, model: "fake/slow" })).body as ChatSnapshot;
    expect(chat.config.model).toBe("fake/slow");
    // A model the harness refuses leaves no half-made chat behind.
    const refused = await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id, model: "nope/nope" });
    expect(refused.status).toBe(422);
    expect(t.manager.list().filter((c) => c.status !== "disposed")).toHaveLength(1);
  });

  it("round-trips an approval request; first answer wins, late answers get 409", async () => {
    const { agent, ws, t } = await setup();
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const sse = openSse(t, chat.chatId, agent.cookie);
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "please ask first" });
    await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "request"));
    const request = (sse.chatEvents().find((e) => e.type === "request") as unknown as { request: { id: string } }).request;
    // A reconnecting device sees the pending request in its snapshot.
    const other = openSse(t, chat.chatId, agent.cookie);
    await other.waitFor(() => other.chatEvents().some((e) => e.type === "snapshot"));
    const snap = (other.chatEvents()[0] as unknown as { snapshot: ChatSnapshot }).snapshot;
    expect(snap.pending.map((p) => p.id)).toEqual([request.id]);
    const ok = await agent.post(`/api/chats/${chat.chatId}/requests/${request.id}`).send({ answer: { kind: "confirm", confirmed: true } });
    expect(ok.status).toBe(200);
    expect(ok.body.outcome).toBe("Approved");
    const late = await agent.post(`/api/chats/${chat.chatId}/requests/${request.id}`).send({ answer: { kind: "confirm", confirmed: false } });
    expect(late.status).toBe(409);
    await other.waitFor(() => other.chatEvents().some((e) => e.type === "request_resolved"));
    await sse.waitFor(() => t.manager.get(chat.chatId).status === "idle");
    expect(t.manager.get(chat.chatId).snapshot().items.some((i) => i.kind === "tool")).toBe(true);
    sse.close();
    other.close();
  });

  it("abort cancels a pending request", async () => {
    const { agent, ws, t } = await setup();
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const sse = openSse(t, chat.chatId, agent.cookie);
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "ask now" });
    await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "request"));
    await agent.post(`/api/chats/${chat.chatId}/abort`);
    await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "request_resolved"));
    await sse.waitFor(() => t.manager.get(chat.chatId).status === "idle");
    expect(t.manager.get(chat.chatId).snapshot().pending).toEqual([]);
    sse.close();
  });

  it("changes config only while idle and validates values", async () => {
    const { agent, ws } = await setup({ chunkDelayMs: 20 });
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const ok = await agent.patch(`/api/chats/${chat.chatId}/config`).send({ model: "fake/slow", thinkingLevel: "high" });
    expect(ok.status).toBe(200);
    expect(ok.body).toMatchObject({ model: "fake/slow", thinkingLevel: "high" });
    // There is no tool-narrowing mode to switch to.
    expect((await agent.patch(`/api/chats/${chat.chatId}/config`).send({ toolsMode: "readOnly" })).status).toBe(400);
    expect((await agent.patch(`/api/chats/${chat.chatId}/config`).send({ model: "nope/x" })).status).toBe(422);
    // Only a harness declaring clear-override support may receive an empty thinking choice.
    const reset = await agent.patch(`/api/chats/${chat.chatId}/config`).send({ thinkingLevel: "" });
    expect(reset.status).toBe(400);
    expect(reset.body).toMatchObject({ code: "unsupported" });
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "slow" });
    expect((await agent.patch(`/api/chats/${chat.chatId}/config`).send({ thinkingLevel: "off" })).status).toBe(409);
  });

  it("changes the permission mode mid-run, on a harness that has modes", async () => {
    const { t, agent, ws } = await setup({ chunkDelayMs: 20 });
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    expect(chat.config.permissionMode).toBe("default");
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "slow" });
    expect(t.manager.get(chat.chatId).status).toBe("running");
    const res = await agent.patch(`/api/chats/${chat.chatId}/config`).send({ permissionMode: "acceptEdits" });
    expect(res.status).toBe(200);
    expect(res.body).toMatchObject({ permissionMode: "acceptEdits" });
    expect((await agent.patch(`/api/chats/${chat.chatId}/config`).send({ permissionMode: "nope" })).status).toBe(422);
    const other = (await agent.post("/api/chats").send({ harnessId: "fake-b", workspaceId: ws.id })).body as ChatSnapshot;
    expect(other.config.permissionModes).toBeUndefined();
    expect((await agent.patch(`/api/chats/${other.chatId}/config`).send({ permissionMode: "default" })).status).toBe(400);
  });

  it("lists the chat harness's / commands", async () => {
    const { agent, ws } = await setup();
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const res = await agent.get(`/api/chats/${chat.chatId}/commands`).expect(200);
    expect(res.body.commands.map((c: { name: string }) => c.name)).toEqual(["fake-status", "skill:review"]);
  });

  it("refresh reports models discovered after the cache drop", async () => {
    const { agent, ws } = await setup();
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    expect(chat.config.models.map((m) => m.key)).not.toContain("fake/fresh");
    const refreshed = await agent.post(`/api/chats/${chat.chatId}/models/refresh`).send({});
    expect(refreshed.status).toBe(200);
    expect(refreshed.body.models.map((m: { key: string }) => m.key)).toContain("fake/fresh");
    expect(refreshed.body.model).toBe(chat.config.model);
  });

  it("shows the new model's context window with the switch, and reads it again on a refresh", async () => {
    const { agent, ws, t } = await setup();
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    expect(chat.context).toMatchObject({ window: 100_000 });
    const sse = openSse(t, chat.chatId, agent.cookie);
    await agent.patch(`/api/chats/${chat.chatId}/config`).send({ model: "fake/slow" }).expect(200);
    const live = t.manager.get(chat.chatId);
    expect(live.snapshot().context).toMatchObject({ window: 50_000, tokens: chat.context?.tokens });
    // Another window over the same tokens is no turn of the sparkline.
    expect(live.contextReadings).toHaveLength(1);
    await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "context" && e.interim === true && (e.context as { window: number }).window === 50_000));
    // A window the harness learned of since (an edited models file): the refresh button's route reads it.
    const real = (live as unknown as { live: { getContextUsage(): Promise<unknown> } }).live;
    real.getContextUsage = async () => ({ tokens: 10, window: 77_000, percent: 1 });
    await agent.post(`/api/chats/${chat.chatId}/models/refresh`).send({}).expect(200);
    expect(live.snapshot().context).toMatchObject({ window: 77_000 });
  });

  it("moves the context figure while a run goes, and keeps one point a turn", async () => {
    const { agent, ws, t } = await setup();
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const sse = openSse(t, chat.chatId, agent.cookie);
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "tool please" });
    await sse.waitFor(() => t.manager.get(chat.chatId).status === "idle" && t.manager.get(chat.chatId).contextReadings.length > 1);
    const contexts = sse.chatEvents().filter((e) => e.type === "context");
    expect(contexts.some((e) => e.interim === true)).toBe(true);
    expect(contexts.at(-1)).not.toHaveProperty("interim");
    expect(t.manager.get(chat.chatId).contextReadings).toHaveLength(2);
  });

  it("bounds oversized tool output", async () => {
    const { agent, ws, t } = await setup();
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const sse = openSse(t, chat.chatId, agent.cookie);
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "big output" });
    await sse.waitFor(() => t.manager.get(chat.chatId).status === "idle");
    const tool = t.manager.get(chat.chatId).snapshot().items.find((i) => i.kind === "tool");
    expect(tool && tool.kind === "tool" && tool.truncated).toBe(true);
    expect(tool && tool.kind === "tool" && tool.output.length).toBeLessThan(17_000);
    const largest = Math.max(...sse.messages.map((m) => JSON.stringify(m.data).length));
    expect(largest).toBeLessThan(64_000);
    sse.close();
  });

  it("rejects oversized and malformed bodies", async () => {
    const { agent, ws } = await setup();
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    expect((await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "" })).status).toBe(400);
    expect((await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "x".repeat(100_001) })).status).toBe(400);
    expect((await agent.post("/api/chats").send({ harnessId: "nope", workspaceId: ws.id })).status).toBe(404);
    expect((await agent.get("/api/chats/does-not-exist")).status).toBe(404);
  });

  it("sends pasted images with the prompt, and refuses fakes, extras, and image-only messages", async () => {
    const { agent, ws, t } = await setup();
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const url = `/api/chats/${chat.chatId}/messages`;
    // A ~1 MB PNG: well past the 455 kB limit every other body keeps.
    const png = Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), Buffer.alloc(1024 * 1024)]).toString("base64");
    const image = { mimeType: "image/png", data: png };

    expect((await agent.post(url).send({ text: "what is this?", images: [{ ...image, mimeType: "image/jpeg" }] })).body.code).toBe("bad_image");
    expect((await agent.post(url).send({ text: "", images: [image] })).status).toBe(400);
    expect((await agent.post(url).send({ text: "too many", images: Array(9).fill(image) })).status).toBe(400);
    expect((await agent.post(url).send({ text: "svg", images: [{ mimeType: "image/svg+xml", data: png }] })).status).toBe(400);

    const sse = openSse(t, chat.chatId, agent.cookie);
    expect((await agent.post(url).send({ text: "what is this?", images: [image, image] })).status).toBe(202);
    await sse.waitFor(() => t.manager.get(chat.chatId).status === "idle");
    const user = (await agent.get(`/api/chats/${chat.chatId}`)).body.items.find((i: { kind: string }) => i.kind === "user");
    expect(user).toMatchObject({ text: expect.stringContaining("what is this?"), imageCount: 2 });
    expect(user.text.match(/Image is saved as/g)).toHaveLength(2);
    sse.close();
  });

  it("never returns filesystem paths for sessions", async () => {
    const { agent, ws, t } = await setup();
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const sse = openSse(t, chat.chatId, agent.cookie);
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "hi" });
    await sse.waitFor(() => t.manager.get(chat.chatId).status === "idle");
    const list = await agent.get(`/api/harnesses/fake/sessions?workspaceId=${ws.id}`);
    expect(JSON.stringify(list.body)).not.toMatch(/nonexistent|\.jsonl/);
    sse.close();
  });
});

describe("sessions across projects", () => {
  it("lists every project's recent sessions, newest first, and leaves out folders outside the roots", async () => {
    const { agent, t } = await setup();
    const other = path.join(t.root, "other");
    mkdirSync(other);
    const outside = tempDir("awui-outside-");
    const minutesAgo = (m: number) => new Date(Date.now() - m * 60_000);
    for (const [nativeId, cwd, title, age] of [
      ["a1", t.project, "Fix the build", 5],
      ["b1", other, "Write docs", 1],
      ["x1", outside, "Somewhere else", 0],
      ["gone", path.join(t.root, "deleted"), "Removed project", 2],
    ] as const) {
      t.fake.sessions.set(nativeId, { nativeId, cwd, title, messages: [{}], updatedAt: minutesAgo(age) });
    }

    const body = (await agent.get("/api/sessions").expect(200)).body as SessionsOverview;
    expect(body.errors).toEqual([]);
    const project = (id: string) => body.workspaces.find((w) => w.id === id)?.name;
    expect(body.sessions.map((s) => [s.title, project(s.workspaceId)])).toEqual([
      ["Write docs", "other"],
      ["Fix the build", "proj"],
    ]);
    expect(JSON.stringify(body)).not.toContain(outside);

    // The current project is listed even before it has sessions.
    const empty = path.join(t.root, "empty");
    mkdirSync(empty);
    const current = (await agent.get(`/api/sessions?path=${encodeURIComponent(empty)}`).expect(200)).body as SessionsOverview;
    expect(current.workspaces.map((w) => w.name)).toContain("empty");
  });

  it("pins and archives sessions, one mark at a time", async () => {
    const { agent, t } = await setup();
    t.fake.sessions.set("a1", { nativeId: "a1", cwd: t.project, title: "Fix the build", messages: [{}], updatedAt: new Date() });
    const marks = async () => ((await agent.get("/api/sessions").expect(200)).body as SessionsOverview).sessions.map((s) => [s.id, s.pinned, s.archived]);

    expect((await agent.post("/api/sessions/marks").send({ sessionId: "fake:a1", pinned: true }).expect(200)).body).toEqual({ pinned: true });
    expect(await marks()).toEqual([["fake:a1", true, undefined]]);
    // Archiving unpins: a session lives in one place in the list.
    expect((await agent.post("/api/sessions/marks").send({ sessionId: "fake:a1", archived: true }).expect(200)).body).toEqual({ archived: true });
    expect(await marks()).toEqual([["fake:a1", undefined, true]]);
    expect((await agent.post("/api/sessions/marks").send({ sessionId: "fake:a1", archived: false }).expect(200)).body).toEqual({});
    expect(await marks()).toEqual([["fake:a1", undefined, undefined]]);
    await agent.post("/api/sessions/marks").send({ sessionId: "fake:a1" }).expect(400);
  });

  it("tags a session with the bot it belongs to on any harness, and a client cannot set the tag", async () => {
    const { agent, t } = await setup();
    t.fake.sessions.set("a1", { nativeId: "a1", cwd: t.project, title: "Fix the build", messages: [{}], updatedAt: new Date() });
    const fakeB = t.registry.get("fake-b") as unknown as FakeAdapter;
    fakeB.sessions.set("b1", { nativeId: "b1", cwd: t.project, title: "Ship it", messages: [{}], updatedAt: new Date() });
    const tags = async () => ((await agent.get("/api/sessions").expect(200)).body as SessionsOverview).sessions.map((s) => [s.id, s.bot]).sort();

    // The server's own wiring sets it, and the tag reads the same on either harness.
    await t.marks.setBot("fake:a1", "bot-1");
    await t.marks.setBot("fake-b:b1", "bot-1");
    expect(await tags()).toEqual([["fake-b:b1", "bot-1"], ["fake:a1", "bot-1"]]);

    // A mark only the server keeps is refused by name, never silently stripped.
    for (const change of [{ bot: "bot-2" }, { parked: true }, { origin: "routine" }]) {
      expect((await agent.post("/api/sessions/marks").send({ sessionId: "fake:a1", ...change }).expect(400)).body.code).toBe("server_mark");
      expect((await agent.post("/api/sessions/marks/bulk").send({ ids: ["fake:a1"], ...change }).expect(400)).body.code).toBe("server_mark");
    }
    expect(await tags()).toEqual([["fake-b:b1", "bot-1"], ["fake:a1", "bot-1"]]);

    // Deleting the profile leaves the tag: it is a fact about the work, and the client words it.
    const bot = (await agent.post("/api/bots").send({ name: "Atlas", harnessId: "fake" }).expect(201)).body;
    t.fake.sessions.set("a2", { nativeId: "a2", cwd: t.project, title: "Tagged", messages: [{}], updatedAt: new Date() });
    await t.marks.setBot("fake:a2", bot.id);
    await agent.delete(`/api/bots/${bot.id}`).expect(200);
    expect((await tags()).find(([id]) => id === "fake:a2")).toEqual(["fake:a2", bot.id]);
  });

  it("applies one mark to a selection, and puts the whole selection back", async () => {
    const { agent, t } = await setup();
    for (const [id, title] of [["a1", "Fix the build"], ["a2", "Ship it"]] as Array<[string, string]>) {
      t.fake.sessions.set(id, { nativeId: id, cwd: t.project, title, messages: [{}], updatedAt: new Date() });
    }
    const marks = async () => ((await agent.get("/api/sessions").expect(200)).body as SessionsOverview).sessions.map((s) => [s.id, s.pinned, s.archived]).sort();
    const bulk = (change: object) => agent.post("/api/sessions/marks/bulk").send({ ids: ["fake:a1", "fake:a2"], ...change });

    expect((await bulk({ archived: true }).expect(200)).body.marks).toEqual({ "fake:a1": { archived: true }, "fake:a2": { archived: true } });
    expect(await marks()).toEqual([["fake:a1", undefined, true], ["fake:a2", undefined, true]]);
    // Putting a selection back is one call with replace, as one row's undo is.
    await bulk({ replace: true }).expect(200);
    expect(await marks()).toEqual([["fake:a1", undefined, undefined], ["fake:a2", undefined, undefined]]);
    // Unread sits beside a place: marking it read leaves the archive alone.
    await bulk({ archived: true, unread: true }).expect(200);
    expect(((await agent.get("/api/sessions").expect(200)).body as SessionsOverview).sessions.every((s) => s.unread === true && s.archived === true)).toBe(true);
    await bulk({ unread: false }).expect(200);
    expect(((await agent.get("/api/sessions").expect(200)).body as SessionsOverview).sessions.every((s) => s.unread === undefined && s.archived === true)).toBe(true);
    await bulk({ replace: true }).expect(200);
    await bulk({}).expect(400);
    await agent.post("/api/sessions/marks/bulk").send({ ids: [], settled: true }).expect(400);
    await agent.post("/api/sessions/marks/bulk").send({ ids: Array.from({ length: 501 }, (_, i) => `fake:${i}`), settled: true }).expect(400);
  });

  it("restarts a chat on the same session, under a new chat id", async () => {
    const { agent, t, ws } = await setup();
    t.fake.sessions.set("r1", { nativeId: "r1", cwd: t.project, title: "Restart me", messages: [{}], updatedAt: new Date() });
    const before = (await agent.post("/api/chats/resume").send({ harnessId: "fake", workspaceId: ws.id, sessionId: "fake:r1" }).expect(200)).body as ChatSnapshot;

    const after = (await agent.post(`/api/chats/${before.chatId}/restart`).expect(200)).body as ChatSnapshot;
    expect(after.chatId).not.toBe(before.chatId);
    expect(after.sessionId).toBe(before.sessionId);
    expect(after.status).toBe("idle");
    // The old chat is gone: the caller follows the new id.
    await agent.get(`/api/chats/${before.chatId}`).expect(404);

    // Restarting waits for the run: a live harness is not torn down under it.
    await agent.post(`/api/chats/${after.chatId}/messages`).send({ text: "slow first run" });
    expect((await agent.post(`/api/chats/${after.chatId}/restart`)).status).toBe(409);
  });

  it("keeps a hand-made order per project and harness, bounded", async () => {
    const { agent, ws } = await setup();
    const saved = await agent.post("/api/sessions/order").send({ harnessId: "fake", workspaceId: ws.id, ids: ["fake:b", "fake:a", "fake:b"] }).expect(200);
    expect(saved.body).toEqual({ ids: ["fake:b", "fake:a"] });
    const body = (await agent.get("/api/sessions").expect(200)).body as SessionsOverview;
    expect(body.orders).toEqual({ [`fake:${ws.id}`]: ["fake:b", "fake:a"] });
    await agent.post("/api/sessions/order").send({ harnessId: "fake", workspaceId: ws.id, ids: "fake:a" }).expect(400);
    await agent.post("/api/sessions/order").send({ harnessId: "fake", workspaceId: ws.id, ids: Array.from({ length: 501 }, (_, i) => `fake:${i}`) }).expect(400);
  });

  it("says which repository and branch each git project is on, a worktree included", async () => {
    const { agent, t } = await setup();
    const run = (cwd: string, ...args: string[]) => execFileSync("git", ["-c", "user.name=t", "-c", "user.email=t@t", ...args], { cwd, stdio: "ignore" });
    run(t.project, "init", "-b", "main");
    run(t.project, "commit", "--allow-empty", "-m", "start");
    const worktree = path.join(t.root, "proj-feat");
    run(t.project, "worktree", "add", "-b", "feat", worktree);
    const plain = path.join(t.root, "plain");
    mkdirSync(plain);
    for (const [nativeId, cwd] of [["m", t.project], ["f", worktree], ["p", plain]] as const) t.fake.sessions.set(nativeId, { nativeId, cwd, title: nativeId, messages: [{}], updatedAt: new Date() });
    const body = (await agent.get("/api/sessions").expect(200)).body as SessionsOverview;
    const byName = Object.fromEntries(body.workspaces.map((w) => [w.name, body.checkouts?.[w.id]]));
    expect(byName.proj).toMatchObject({ branch: "main", primary: true });
    expect(byName["proj-feat"]).toMatchObject({ branch: "feat", primary: false, repo: byName.proj?.repo });
    expect(byName.plain).toBeUndefined();
  });

  it("keeps an old session's place when it is only opened, and lifts it once someone talks in it", async () => {
    const { agent, ws, t } = await setup();
    const old = new Date(Date.now() - 3 * 86_400_000);
    t.fake.sessions.set("o1", { nativeId: "o1", cwd: t.project, title: "Old one", messages: [{}], updatedAt: old });
    const updated = async () => ((await agent.get("/api/sessions").expect(200)).body as SessionsOverview).sessions.find((s) => s.id === "fake:o1")?.updatedAt;
    const chat = (await agent.post("/api/chats/resume").send({ harnessId: "fake", workspaceId: ws.id, sessionId: "fake:o1" }).expect(200)).body as ChatSnapshot;
    expect(await updated()).toBe(old.toISOString());
    // The live event says the same: an open names no date, a message does.
    const dates: Array<string | null> = [];
    const leave = overviewEvents.subscribe({ send: (_id, event) => { if (event.type === "session" && event.nativeId.endsWith("o1")) dates.push(event.updatedAt); }, close: () => undefined }, undefined);
    noteChat(t.manager.get(chat.chatId));
    expect(dates).toEqual([null]);
    const sse = openSse(t, chat.chatId, agent.cookie);
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "back again" });
    await sse.waitFor(() => t.manager.get(chat.chatId).status === "idle" && t.manager.get(chat.chatId).talkedAt !== null);
    sse.close();
    leave();
    expect(Date.parse(dates.at(-1) ?? "")).toBeGreaterThan(Date.now() - 60_000);
    expect(Date.parse((await updated()) ?? "")).toBeGreaterThan(Date.now() - 60_000);
  });
});

describe("inbox marks", () => {
  it("lists an old session in the unified inbox only once someone runs a turn in it here, for every device", async () => {
    const { agent, ws, t } = await setup();
    t.fake.sessions.set("o2", { nativeId: "o2", cwd: t.project, title: "Found on disk", messages: [{}], updatedAt: new Date(Date.now() - 86_400_000) });
    const mine = async () => ((await agent.get("/api/sessions").expect(200)).body as SessionsOverview).sessions.find((s) => s.id === "fake:o2");
    expect((await mine())?.inbox).toBeUndefined();
    // Opening it (a resume) is browsing, not working: it stays out.
    const chat = (await agent.post("/api/chats/resume").send({ harnessId: "fake", workspaceId: ws.id, sessionId: "fake:o2" }).expect(200)).body as ChatSnapshot;
    expect((await mine())?.inbox).toBeUndefined();
    const sse = openSse(t, chat.chatId, agent.cookie);
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "back to it" }).expect(202);
    await sse.waitFor(() => t.manager.get(chat.chatId).status === "idle" && t.manager.get(chat.chatId).talkedAt !== null);
    sse.close();
    expect((await mine())?.inbox).toBe(true);
    // The mark is the server's: settling keeps it (the inbox's Settled fold), a client cannot clear it, and it outlives the chat.
    await agent.post("/api/sessions/marks").send({ sessionId: "fake:o2", settled: true }).expect(200);
    await agent.post("/api/sessions/marks").send({ sessionId: "fake:o2", replace: true }).expect(200);
    await t.manager.get(chat.chatId).dispose("test");
    expect(await mine()).toMatchObject({ inbox: true });
  });

  it("serves the session list from a short cache and invalidates it on a chat change", async () => {
    const { agent, ws, t } = await setup();
    const first = await agent.get("/api/sessions").expect(200);
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const second = await agent.get("/api/sessions").expect(200);
    // Registering the new chat invalidated the cache, so the new live chat is listed.
    expect(second.body.sessions.some((s: { liveChatId?: string }) => s.liveChatId === chat.chatId)).toBe(true);
    const third = await agent.get("/api/sessions").expect(200);
    // A read with no change returns the same cached JSON.
    expect(JSON.stringify(third.body)).toBe(JSON.stringify(second.body));
    expect(JSON.stringify(second.body)).not.toBe(JSON.stringify(first.body));
    const live = t.manager.get(chat.chatId);
    live.apply({ type: "title", title: "Renamed" });
    const listed = async () => ((await agent.get("/api/sessions")).body as SessionsOverview).sessions.find((s) => s.liveChatId === chat.chatId);
    // Read at once, well inside the cache's two seconds.
    expect((await listed())?.title).toBe("Renamed");
    const id = (await listed())?.id as string;
    await agent.post("/api/sessions/marks").send({ sessionId: id, pinned: true }).expect(200);
    expect(await listed()).toMatchObject({ pinned: true });
    await agent.post("/api/sessions/marks").send({ sessionId: id, pinned: false }).expect(200);
    expect((await listed())?.pinned).toBeUndefined();
  });

  it("puts a new chat in the inbox from its first prompt, and never a chat nobody sent anything to", async () => {
    const { agent, ws, t } = await setup();
    const quiet = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const sse = openSse(t, chat.chatId, agent.cookie);
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "hello inbox" }).expect(202);
    await sse.waitFor(() => t.manager.get(chat.chatId).status === "idle" && t.manager.get(chat.chatId).sessionId !== null);
    sse.close();
    const sessions = ((await agent.get("/api/sessions").expect(200)).body as SessionsOverview).sessions;
    expect(sessions.find((s) => s.liveChatId === chat.chatId)?.inbox).toBe(true);
    expect(sessions.find((s) => s.liveChatId === quiet.chatId)?.inbox).toBeUndefined();
  });

  it("wakes a settled session when a run starts in it, and flags a chat waiting on an answer", async () => {
    const { agent, ws, t } = await setup();
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const sse = openSse(t, chat.chatId, agent.cookie);
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "hello" }).expect(202);
    await sse.waitFor(() => t.manager.get(chat.chatId).status === "idle" && t.manager.get(chat.chatId).sessionId !== null);
    const sessionId = t.manager.get(chat.chatId).sessionId as string;
    const mine = async () => ((await agent.get("/api/sessions").expect(200)).body as SessionsOverview).sessions.find((x) => x.id === sessionId);
    await agent.post("/api/sessions/marks").send({ sessionId, settled: true }).expect(200);
    expect(await mine()).toMatchObject({ settled: true });
    await agent.post("/api/sessions/marks").send({ sessionId, snoozedUntil: Date.now() - 1000 }).expect(400);

    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "please ask first" }).expect(202);
    await sse.waitFor(() => t.manager.get(chat.chatId).snapshot().pending.length > 0);
    const asking = await mine();
    expect(asking?.settled).toBeUndefined();
    expect(asking?.asking).toBe(true);
    await agent.post(`/api/chats/${chat.chatId}/abort`);
    await sse.waitFor(() => t.manager.get(chat.chatId).status === "idle");
    expect((await mine())?.asking).toBeUndefined();
    sse.close();
  });
});

describe("compact before send", () => {
  it("compacts first, then runs the message", async () => {
    const { agent, ws, t } = await setup();
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const sse = openSse(t, chat.chatId, agent.cookie);
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "bloat the context" }).expect(202);
    await sse.waitFor(() => t.manager.get(chat.chatId).status === "idle" && (t.manager.get(chat.chatId).snapshot().context?.percent ?? 0) > 60);
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "after compaction", compactFirst: true }).expect(202);
    await sse.waitFor(() => t.manager.get(chat.chatId).snapshot().items.some((i) => i.kind === "assistant" && i.text.includes("Echo: after compaction")));
    const statuses = sse.chatEvents().flatMap((e) => (e.type === "status" ? [e.status] : []));
    expect(statuses).toContain("compacting");
    expect(statuses.lastIndexOf("compacting")).toBeLessThan(statuses.lastIndexOf("running"));
    sse.close();
  });
});

describe("rewind", () => {
  it("replaces a past prompt and what followed in the same session, and refuses where the harness cannot", async () => {
    const { agent, ws, t } = await setup();
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const sse = openSse(t, chat.chatId, agent.cookie);
    const settled = async () => sse.waitFor(() => t.manager.get(chat.chatId).status === "idle");
    for (const text of ["first", "second", "third"]) {
      await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text }).expect(202);
      await sse.waitFor(() => t.manager.get(chat.chatId).status === "running");
      await settled();
    }
    const sessionId = t.manager.get(chat.chatId).sessionId;
    await agent.post(`/api/chats/${chat.chatId}/rewind`).send({ turn: 2, text: "second, again" }).expect(202);
    await settled();
    const texts = (items: ChatSnapshot["items"]) => items.flatMap((i) => (i.kind === "user" ? [i.text] : i.kind === "assistant" && i.text ? [i.text.split("\n")[0]] : []));
    const live = t.manager.get(chat.chatId).snapshot();
    expect(texts(live.items)).toEqual(["first", "Echo: first", "second, again", "Echo: second, again"]);
    expect(live.sessionId).toBe(sessionId);
    // Viewers got the cut as a fresh snapshot, and the harness's own session agrees.
    expect(sse.chatEvents().filter((e) => e.type === "snapshot").length).toBeGreaterThanOrEqual(2);
    const stored = t.fake.sessions.get(String(sessionId).replace(/^fake:/, ""));
    expect(stored?.messages.filter((m) => (m as { role?: string }).role === "user").length).toBe(2);
    await agent.post(`/api/chats/${chat.chatId}/rewind`).send({ turn: 9, text: "x" }).expect(400);

    const other = (await agent.post("/api/chats").send({ harnessId: "fake-b", workspaceId: ws.id })).body as ChatSnapshot;
    expect(other.capabilities.supportsRewind).toBe(false);
    await agent.post(`/api/chats/${other.chatId}/rewind`).send({ turn: 1, text: "x" }).expect(400);
    sse.close();
  });
});

describe("notifications", () => {
  it("notes a finished run and a question for an answer, but not a run stopped from here", async () => {
    const { agent, ws, t } = await setup();
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const sse = openSse(t, chat.chatId, agent.cookie);
    const notes = async () => ((await agent.get("/api/notifications?since=0").expect(200)).body as { notes: Array<{ kind: string; chatId: string; body: string }> }).notes;

    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "hello" });
    await sse.waitFor(() => t.manager.get(chat.chatId).status === "running");
    await sse.waitFor(() => t.manager.get(chat.chatId).status === "idle");
    expect(await notes()).toEqual([expect.objectContaining({ kind: "done", chatId: chat.chatId, body: "Echo: hello" })]);

    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "please ask first" });
    await sse.waitFor(() => t.manager.get(chat.chatId).snapshot().pending.length > 0);
    expect((await notes()).map((n) => n.kind)).toEqual(["done", "ask"]);
    await agent.post(`/api/chats/${chat.chatId}/abort`);
    await sse.waitFor(() => t.manager.get(chat.chatId).status === "idle");
    expect((await notes()).map((n) => n.kind)).toEqual(["done", "ask"]);

    // Subscriptions only to a browser push service.
    await agent.post("/api/push/subscribe").send({ endpoint: "https://example.com/push" }).expect(422);
    expect((await agent.get("/api/push/key").expect(200)).body.key).toMatch(/^[\w-]{87}$/);
    sse.close();
  });
});

describe("approving from a notification", () => {
  it("puts an approval's two answers on its note, and the note's Approve answers the request", async () => {
    const { agent, ws, t } = await setup();
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const sse = openSse(t, chat.chatId, agent.cookie);
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "please ask first" });
    await sse.waitFor(() => t.manager.get(chat.chatId).snapshot().pending.length > 0);
    const request = t.manager.get(chat.chatId).snapshot().pending[0];
    const notes = (await agent.get("/api/notifications?since=0").expect(200)).body.notes as PushNote[];
    const ask = notes.find((n) => n.kind === "ask");
    expect(ask?.approval).toEqual({ requestId: request?.id, approve: { kind: "confirm", confirmed: true }, deny: { kind: "confirm", confirmed: false } });
    // What the service worker posts when the notification's Approve is pressed.
    await agent.post(`/api/chats/${chat.chatId}/requests/${ask?.approval?.requestId}`).send({ answer: ask?.approval?.approve }).expect(200);
    await sse.waitFor(() => t.manager.get(chat.chatId).status === "idle");
    // Pressed again (another device got there first): the worker reads a 409 as "Already answered".
    expect((await agent.post(`/api/chats/${chat.chatId}/requests/${ask?.approval?.requestId}`).send({ answer: ask?.approval?.approve })).status).toBe(409);
    sse.close();
  });

  it("knows an approval from a question", () => {
    const base = { id: "r", title: "t", createdAt: 0 };
    expect(approvalAnswers({ ...base, kind: "select", options: ["Approve", "Deny"] })?.approve).toEqual({ kind: "select", value: "Approve" });
    expect(approvalAnswers({ ...base, kind: "select", options: ["A", "B", "C"] })).toBeNull();
    expect(approvalAnswers({ ...base, kind: "input" })).toBeNull();
  });
});

describe("todos", () => {
  it("publishes the harness todo list after a run", async () => {
    t = await makeTestApp();
    const agent = await signedIn(t);
    const ws = (await agent.post("/api/workspaces/open").send({ path: t.project })).body as { id: string };
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    expect(chat.todos).toEqual([]);
    const sse = openSse(t, chat.chatId, agent.cookie);
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "make a todo list" });
    await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "todos"));
    expect(t.manager.get(chat.chatId).snapshot().todos.map((x) => x.status)).toEqual(["completed", "in_progress", "pending"]);
    sse.close();
  });
});

describe("ambient notices", () => {
  it("marks notices raised while idle so they stay out of turns", async () => {
    t = await makeTestApp();
    const agent = await signedIn(t);
    const ws = (await agent.post("/api/workspaces/open").send({ path: t.project })).body as { id: string };
    const created = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const chat = t.manager.get(created.chatId);
    const sse = openSse(t, chat.chatId, agent.cookie);
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "ask please" });
    await sse.waitFor(() => chat.snapshot().pending.length === 1);
    await agent.post(`/api/chats/${chat.chatId}/requests/${chat.snapshot().pending[0]?.id}`).send({ answer: { kind: "confirm", confirmed: false } });
    await sse.waitFor(() => chat.status === "idle");
    // "Fake tool denied" came mid-run: part of the turn.
    const denied = chat.snapshot().items.find((i) => i.kind === "notice" && i.text === "Fake tool denied");
    expect(denied && denied.kind === "notice" && denied.ambient).toBeFalsy();
    // A notice while idle (as extensions post on open) is ambient.
    chat.apply({ type: "notice", level: "info", text: "extension says hi" });
    const hi = chat.snapshot().items.find((i) => i.kind === "notice" && i.text === "extension says hi");
    expect(hi && hi.kind === "notice" && hi.ambient).toBe(true);
    sse.close();
  });
});
