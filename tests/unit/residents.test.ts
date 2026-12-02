// Actual makeTestApp paths for named native agents and durable group completion.
// No assumed session format, model calls, speculative global provider routing or store mutation.
import { readFileSync } from "node:fs";
import path from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { makeTestApp, signedIn, type TestApp } from "../helpers/app.js";
import { makeBot } from "../helpers/board.js";
import type { ChatSnapshot, ChatItem } from "../../src/shared/protocol.js";

let t: TestApp | undefined;
afterEach(async () => { await t?.close(); t = undefined; });

async function setup() {
  const app = await makeTestApp();
  t = app;
  const agent = await signedIn(app);
  const ws = (await agent.post("/api/workspaces/open").send({ path: app.project })).body;
  const parent = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
  const token = app.manager.list().find((chat) => chat.chatId === parent.chatId)?.orchestration?.token;
  if (!token) throw new Error("token missing");
  return { agent, parent, ws, token, app };
}

async function call(agent: Awaited<ReturnType<typeof signedIn>>, token: string, tool: string, args: unknown) {
  return agent.post("/api/orchestration/call").set("x-awui-orch-token", token).send({ tool, args });
}
async function waitUntil(probe: () => boolean, what: string, ms = 15_000) {
  const started = Date.now();
  while (!probe()) {
    if (Date.now() - started > ms) throw new Error(`wait for ${what}`);
    await new Promise((resolve) => setTimeout(resolve, 40));
  }
}
function records(): Array<{ outcome: string | null; wake: { pendingSince: number | null }; completionGroup: string | null }> {
  return JSON.parse(readFileSync(path.join(t!.stateDir, "orchestration", "tasks.json"), "utf8")).tasks;
}
function wakes(snapshot: ChatSnapshot): Array<Extract<ChatItem, { kind: "user" }>> {
  return snapshot.items.filter((item): item is Extract<ChatItem, { kind: "user" }> => item.kind === "user" && item.text.includes("[awui delegate "));
}

describe("A11 persistent named harness chats", () => {
  it("reopens one session, applies a redacted scoped memory, and keeps same-name callers apart", async () => {
    const { agent, token, parent, app } = await setup();
    const started = await call(agent, token, "resident_agent", { name: "reviewer", prompt: "Inspect parser", note: { key: "focus", text: "Core only. apiKey=abc123XYZ456 Bearer unsafeTokenSHOULDNOTLEAK" } });
    expect(started.status).toBe(200);
    const nativeId = started.body.data.nativeId as string;
    const current = t!.manager.list().find((chat) => chat.nativeId === nativeId);
    expect(current).toBeDefined();
    const raw = readFileSync(path.join(t!.stateDir, "orchestration", "residents.json"), "utf8");
    expect(raw).not.toContain("abc123XYZ456");
    expect(raw).not.toContain("unsafeTokenSHOULDNOTLEAK");
    expect(raw).toContain("Core only");
    expect(raw).toContain("[redacted credential]");
    await agent.post(`/api/chats/${current?.chatId}/dispose`).send({});

    const again = await call(agent, token, "resident_agent", { name: "reviewer", prompt: "Continue" });
    expect(again.status).toBe(200);
    expect(again.body.data.nativeId).toBe(nativeId);
    expect(t!.manager.list().filter((chat) => chat.nativeId === nativeId)).toHaveLength(1);
    await waitUntil(() => t!.manager.list().find((chat) => chat.nativeId === nativeId)?.status === "idle", "resident second run");
    expect(t!.manager.list().find((chat) => chat.nativeId === nativeId)?.snapshot().items.filter((i): i is Extract<ChatItem, { kind: "user" }> => i.kind === "user").at(-1)?.text).toContain("Core only");

    const other = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: parent.workspace.id })).body as ChatSnapshot;
    const otherToken = t!.manager.list().find((chat) => chat.chatId === other.chatId)?.orchestration?.token;
    const otherResident = await call(agent, otherToken as string, "resident_agent", { name: "reviewer", prompt: "A different own purpose" });
    expect(otherResident.status).toBe(200);
    expect(otherResident.body.data.nativeId).not.toBe(nativeId);
    expect(t!.manager.list().filter((chat) => chat.nativeId === nativeId)).toHaveLength(1);
  });
});

describe("A11 group-synchronized wake", () => {
  it("retains first results until last member completes, then produces one consolidated wake", async () => {
    const { agent, token, parent } = await setup();
    const quick = await call(agent, token, "delegate_task", { brief: "inspect work", completionGroup: "pr-review" });
    const slow = await call(agent, token, "delegate_task", { brief: "ask before doing tests", completionGroup: "pr-review" });
    expect(slow.status).toBe(200);
    const blockedId = slow.body.data.childChatId as string;
    await waitUntil(() => blocked().size > 0, "slow request before checking wake");
    await waitUntil(() => records().some((r) => r.completionGroup === "pr-review" && r.outcome === "done"), "quick first member");
    await new Promise((resolve) => setTimeout(resolve, 2700));
    expect(wakes((await agent.get(`/api/chats/${parent.chatId}`)).body as ChatSnapshot)).toHaveLength(0);

    for (const requestId of blocked()) {
      const answered = await agent.post(`/api/chats/${blockedId}/requests/${encodeURIComponent(requestId)}`).send({ answer: { kind: "confirm", confirmed: true } });
      expect(answered.status).toBe(200);
    }
    await waitUntil(() => wakes(t!.manager.get(parent.chatId).snapshot()).length === 1, "single wake after approvals");
    const snapshot = (await agent.get(`/api/chats/${parent.chatId}`)).body as ChatSnapshot;
    const added = wakes(snapshot);
    expect(added[0]?.text).toContain(quick.body.data.taskId);
    expect(added[0]?.text).toContain(slow.body.data.taskId);
    await waitUntil(() => records().filter((r) => r.completionGroup === "pr-review").every((r) => r.outcome === "done" && r.wake.pendingSince === null), "the consolidated delivery itself persisted");
    expect(records().filter((r) => r.completionGroup === "pr-review").every((r) => r.outcome === "done" && r.wake.pendingSince === null)).toBe(true);

    function blocked(): Set<string> {
      return new Set(t!.manager.get(blockedId).snapshot().pending.filter((r) => r.kind === "confirm").map((r) => r.id));
    }
  });
});

describe("binding a resident to a bot", () => {
  it("binds at creation, tags the session so Team shows it under the bot, and lists the binding", async () => {
    const { agent, token } = await setup();
    const keeper = await makeBot(agent, { name: "Keeper" });
    const started = await call(agent, token, "resident_agent", { name: "watcher", prompt: "Watch the tree", bot: keeper.id });
    expect(started.status).toBe(200);
    expect(started.body.data.botId).toBe(keeper.id);
    await waitUntil(() => t!.marks.get(`fake:${started.body.data.nativeId as string}`)?.bot === keeper.id, "resident session tagged");

    const listed = await call(agent, token, "resident_agent", {});
    expect(listed.status).toBe(200);
    expect(listed.body.data.residents).toMatchObject([{ name: "watcher", botId: keeper.id, botName: "Keeper" }]);
    expect(listed.body.text).toContain("bound to Keeper");
  });

  it("exposes the binding to the model and defaults it to the saved bot a profile names", async () => {
    const { agent, token } = await setup();
    const keeper = await makeBot(agent, { name: "Keeper", instructions: "KEEPER-RULE: keep the tree clean." });

    // The catalogue the model is served names `bot`, so a binding is reachable by a tool call and not only by the API.
    const served = await agent.get("/api/orchestration/tools").set("x-awui-orch-token", token).expect(200);
    const resident = (served.body.tools as Array<{ name: string; parameters: { properties?: Record<string, unknown> } }>).find((tool) => tool.name === "resident_agent");
    expect(Object.keys(resident?.parameters.properties ?? {})).toContain("bot");

    // A profile that is a saved bot binds the resident without a second argument, and the resident's
    // sends carry that bot's own instructions.
    const started = await call(agent, token, "resident_agent", { name: "watcher", profile: keeper.id, prompt: "Watch the tree" });
    expect(started.status).toBe(200);
    expect(started.body.data.botId).toBe(keeper.id);
    await waitUntil(() => t!.marks.get(`fake:${started.body.data.nativeId as string}`)?.bot === keeper.id, "resident session tagged");
    await waitUntil(() => t!.manager.list().find((chat) => chat.nativeId === started.body.data.nativeId)?.status === "idle", "resident run");
    const prompts = (t!.manager.list().find((chat) => chat.nativeId === started.body.data.nativeId)?.snapshot().items ?? []).filter((item): item is Extract<ChatItem, { kind: "user" }> => item.kind === "user");
    expect(prompts.at(-1)?.text).toBe("Watch the tree");
    const adapter = t!.registry.get("fake") as unknown as { sessions: Map<string, { messages: Array<{ role?: string; content?: unknown }> }> };
    const raw = adapter.sessions.get(started.body.data.nativeId as string)?.messages.filter((m) => m.role === "user").at(-1);
    expect(String(raw?.content ?? "")).toContain("KEEPER-RULE: keep the tree clean.");
  });

  it("binds by name, rebinds, unbinds, and refuses an unknown bot", async () => {
    const { agent, token } = await setup();
    const first = await makeBot(agent, { name: "First" });
    const second = await makeBot(agent, { name: "Second" });
    const created = await call(agent, token, "resident_agent", { name: "helper", prompt: "Help out", bot: "first" });
    expect(created.status).toBe(200);
    expect(created.body.data.botId).toBe(first.id);

    // The binding owns the tag (a resident has no other source for it), so a rebind moves it.
    const rebound = await call(agent, token, "resident_agent", { name: "helper", bot: second.id });
    expect(rebound.status).toBe(200);
    expect(rebound.body.data.botId).toBe(second.id);
    await waitUntil(() => t!.marks.get(`fake:${created.body.data.nativeId as string}`)?.bot === second.id, "tag moved on rebind");

    const unbound = await call(agent, token, "resident_agent", { name: "helper", bot: null });
    expect(unbound.status).toBe(200);
    expect(unbound.body.data.botId).toBeNull();
    // Unbinding has its inverse: the tag it owned is gone, and Team no longer lists it under a bot.
    await waitUntil(() => t!.marks.get(`fake:${created.body.data.nativeId as string}`)?.bot === undefined, "tag cleared on unbind");
    const listed = await call(agent, token, "resident_agent", {});
    expect(listed.body.text).not.toContain("bound to");

    const unknown = await call(agent, token, "resident_agent", { name: "helper", bot: "no-such-bot" });
    expect(unknown.status).toBe(422);
  });
});
