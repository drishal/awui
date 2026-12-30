// Derived rail facts: each worker/job is meaningful only at its native-call scope.
import { describe, expect, it } from "vitest";
import { contextCards, contextSummary, endedJobs, gitSummary, gitSummaryLine, islandPanel, jobReadout, raceCount, runEntries, runReadout, sideChatMeta, sideChatReadout, summaryBadge, taskAttention, taskReadout, tokenCount, usageAction, validatedFolds, type JobSummary, type RunSummary } from "../../src/web/context-panel.js";
import type { ChatItem, DelegatedTaskView, GitStatus, RaceSummary, ReviewThread, SecondOpinion, SideChatSummary, ChatSnapshot } from "../../src/shared/protocol.js";

describe("context facts from real per-chat tool state", () => {
  it("deduplicates repeated async wait views, using each report's own call id", () => {
    const start: ChatItem = { kind: "tool", id: "first", name: "subagent", args: "", status: "running", category: "agent", output: "", summary: "", truncated: false, paths: [], subagents: { runs: [{ id: "0", agent: "scout", task: "Read code", status: "running", activity: ["bash rg listen"] }] } };
    const update: ChatItem = { ...start, id: "wait", subagents: { runs: [{ id: "0", agent: "scout", task: "Read code", status: "done" }] } };
    const rows = runEntries([start, update]);
    expect(rows).toHaveLength(1);
    expect(rows[0]).toMatchObject({ toolId: "wait", id: "0", status: "done" });
  });

  it("counts unfinished work and only unresolved comparisons in this workspace", () => {
    const tasks = [{ state: "working" }, { state: "waiting_for_user" }, { state: "result_available" }] as DelegatedTaskView[];
    expect(taskAttention(tasks)).toBe(2);
    const races = [{ workspaceId: "ours", winnerChatId: "done" }, { workspaceId: "ours", winnerChatId: null }, { workspaceId: "other", winnerChatId: null }] as RaceSummary[];
    expect(raceCount(races, "ours")).toBe(1);
  });

  it("keeps only known section-folder settings", () => {
    expect(validatedFolds({ memory: true, jobs: false })).toEqual({ memory: true, jobs: false });
    expect(validatedFolds({}).memory).toBeUndefined();
    // The Side chats group folds like the others, and an unknown id is still dropped.
    expect(validatedFolds({ sideChats: false })).toEqual({ sideChats: false });
    expect(validatedFolds({ sideChat: true } as never)).toEqual({});
  });
});

describe("a row's status and figures in the panel's own words", () => {
  it("reads run and job states as one status each, never the wire's snake_case", () => {
    expect((["pending", "running", "done", "failed", "stopped"] as RunSummary["status"][]).map((status) => runReadout(status).word)).toEqual(["Queued", "Working", "Done", "Failed", "Stopped"]);
    expect(runReadout("running").tone).toBe("working");
    expect(runReadout("failed").tone).toBe("failed");
    expect((["running", "done", "failed", "stopped"] as JobSummary["status"][]).map((status) => jobReadout(status).word)).toEqual(["Working", "Done", "Failed", "Stopped"]);
  });

  it("reads a delegated task by its outcome, not by the protocol's result_available", () => {
    expect(taskReadout({ state: "working", outcome: null })).toEqual({ tone: "working", word: "Working" });
    expect(taskReadout({ state: "waiting_for_user", outcome: null })).toEqual({ tone: "waiting", word: "Waiting for you" });
    expect(taskReadout({ state: "waiting_for_children", outcome: null })).toEqual({ tone: "waiting", word: "Waiting" });
    expect(taskReadout({ state: "result_available", outcome: null })).toEqual({ tone: "done", word: "Done" });
    expect(taskReadout({ state: "result_available", outcome: "failed" })).toEqual({ tone: "failed", word: "Failed" });
    expect(taskReadout({ state: "result_available", outcome: "cancelled" })).toEqual({ tone: "quiet", word: "Cancelled" });
    expect(taskReadout({ state: "result_available", outcome: "interrupted" })).toEqual({ tone: "quiet", word: "Interrupted" });
  });

  it("summarizes the project line: branch, files, diff lines, and any operation", () => {
    const git = { branch: "main", head: "abc1234", files: [{ path: "a.ts" }, { path: "b.ts" }], more: 3, operation: "rebase", added: 12, removed: 4 } as unknown as GitStatus;
    expect(gitSummary(git)).toEqual({ branch: "main", files: 5, operation: "rebase", added: 12, removed: 4 });
    expect(gitSummary({ ...git, branch: null, head: "abc1234" })).toMatchObject({ branch: "detached at abc1234" });
    expect(gitSummary(null)).toBeNull();
  });

  it("writes token figures short, and says so when the harness did not report one", () => {
    expect(tokenCount(840)).toBe("840");
    expect(tokenCount(8400)).toBe("8.4k");
    expect(tokenCount(21_150)).toBe("21k");
    expect(tokenCount(100_000)).toBe("100k");
    expect(tokenCount(1_250_000)).toBe("1.3M");
    expect(tokenCount(null)).toBe("unknown");
  });
});

describe("the rail as cards of rows, for a client that draws no sections", () => {
  const runTool: ChatItem = {
    kind: "tool",
    id: "call-1",
    name: "subagent",
    args: "",
    status: "done",
    category: "agent",
    output: "",
    summary: "",
    truncated: false,
    paths: [],
    subagents: { runs: [{ id: "0", agent: "scout", task: "Read the parser", status: "running", activity: ["bash rg parse"] }] },
    jobs: [{ id: "j1", kind: "shell", label: "npm test", title: "Running the suite", status: "running", output: "ok 1" }],
  };
  const workspace = { id: "ws-1", name: "alpha", path: "/tmp/alpha" };
  const chat = {
    items: [runTool],
    pending: [{ id: "r1", kind: "confirm" as const, title: "Allow tool: bash", createdAt: 1 }],
    delegated: [{ id: "t1", parentChatId: "p", childChatId: "c1", title: "Review the parser", harnessId: "pi", model: null, role: "", profile: null, depth: 1, state: "result_available", outcome: "done", createdAt: 1, endedAt: 2, activity: null, result: null, asking: null, scope: null, reviewable: true } as DelegatedTaskView],
    workspace,
    context: { percent: 42, tokens: 8400, window: 20_000, categories: [] },
  };
  const race = { id: "race-1", workspaceId: "ws-1", workspaceName: "alpha", prompt: "Which parser?", base: "main", createdAt: 1, winnerChatId: null, cleanedAt: null, members: [{ status: "running" }, { status: "running" }] } as unknown as RaceSummary;
  const opinion = { id: "op-1", turn: 2, from: "pi", to: "claude", chatId: "op-chat", ask: "Is this sound?", askedAt: 1, report: null } as SecondOpinion;
  const thread = { id: "th-1", chatId: "c1", anchor: { path: "src/app.ts", side: "add", line: 12, hash: "abcd1234", text: "const x = 1;" }, notes: [{ id: "n1", text: "Name this better", at: 1 }], status: "open", createdAt: 1 } as unknown as ReviewThread;

  it("groups the snapshot's own work into the browser's cards, each row naming its target", () => {
    const cards = contextCards({ chat, races: [race], opinions: [opinion], threads: [thread] });
    expect(cards.map((c) => c.id)).toEqual(["agents", "tasks", "jobs", "questions", "races", "opinions", "review", "memory"]);
    const byId = new Map(cards.map((c) => [c.id, c]));
    expect(byId.get("agents")?.rows[0]).toMatchObject({ title: "Read the parser", meta: "Agent · scout · bash rg parse", status: { word: "Working" }, target: { kind: "tool", toolId: "call-1" } });
    expect(byId.get("tasks")?.rows[0]).toMatchObject({ title: "Review the parser", status: { word: "Done" }, target: { kind: "chat", chatId: "c1" }, taskId: "t1" });
    expect(byId.get("tasks")?.rows[0]?.note).toContain("review");
    expect(byId.get("jobs")?.rows[0]).toMatchObject({ title: "Running the suite", meta: "Shell job", status: { word: "Working" } });
    expect(byId.get("questions")?.rows[0]).toMatchObject({ title: "Allow tool: bash", meta: "Approval", status: { tone: "waiting" } });
    expect(byId.get("races")?.rows[0]).toMatchObject({ title: "Which parser?", meta: "2 chats", status: { word: "Working" } });
    expect(byId.get("opinions")?.rows[0]).toMatchObject({ title: "Is this sound?", meta: "Asked claude", target: { kind: "chat", chatId: "op-chat" } });
    expect(byId.get("review")?.rows[0]).toMatchObject({ title: "src/app.ts:12", meta: "Name this better", status: { word: "Open" } });
    expect(byId.get("memory")?.rows[0]).toMatchObject({ meta: "8.4k of 20k tokens", status: { word: "42%" } });
  });

  it("leaves out a group with nothing in it, and keeps the context card as the browser does", () => {
    const cards = contextCards({ chat: { ...chat, items: [], pending: [], delegated: [], context: null }, races: null, opinions: null, threads: null });
    expect(cards.map((c) => c.id)).toEqual(["memory"]);
    expect(cards[0]?.rows[0]).toMatchObject({ status: { word: "—" }, meta: "This harness has not reported a context window" });
    // A project's comparisons are only this chat's when they share its project.
    expect(contextCards({ chat, races: [{ ...race, workspaceId: "other" }], opinions: null, threads: null }).some((c) => c.id === "races")).toBe(false);
  });

  it("warns on the context card once the window is 80% full", () => {
    const cards = contextCards({ chat: { ...chat, items: [], pending: [], delegated: [], context: { percent: 81, tokens: 16_200, window: 20_000, categories: [] } }, races: null, opinions: null, threads: null });
    expect(cards[0]).toMatchObject({ id: "memory", attention: "warn" });
  });

  it("separates simultaneous requests, other active work and hidden status news", () => {
    const result = contextSummary({ ...chat, sideChats: [{ id: "side-1", status: "running" }] as ChatSnapshot["sideChats"] }, 2);
    expect(result).toMatchObject({ requests: 1, work: 3, status: 2, priority: "requests", count: 1, name: "1 request awaiting your answer", description: "1 request awaiting your answer; 3 active work items; 2 hidden status items" });
    expect(contextSummary({ ...chat, pending: [], delegated: [], items: [], sideChats: [] }, 2)).toMatchObject({ requests: 0, work: 0, status: 2, priority: "status", count: 2, name: "2 in status" });
  });

  it("shows work next after the last request resolves, and caps only the drawn badge", () => {
    expect(contextSummary({ ...chat, pending: [], sideChats: [] }, 0)).toMatchObject({ requests: 0, work: 2, status: 0, priority: "work", count: 2, name: "2 active", description: "2 active work items" });
    expect(summaryBadge(1)).toBe("1");
    expect(summaryBadge(10)).toBe("9+");
  });

  it("does not inherit another chat's snapshot and exposes a null-percent usage action", () => {
    const next = { ...chat, pending: [], items: [], sideChats: [], context: { percent: null, tokens: null, window: 200_000, categories: [] } };
    expect(contextSummary(next, 0)).toMatchObject({ priority: null, count: 0, name: "", description: "" });
    expect(usageAction(next.context)).toEqual({ label: "Open context and model usage", percent: null });
    expect(usageAction({ percent: 62.4, window: 200_000 })).toEqual({ label: "Context used: 62% of 200k", percent: 62.4 });
    expect(usageAction(null)).toBeNull();
  });
});

describe("the project line the summary card draws", () => {
  it("writes the branch, any operation, and the files with their lines", () => {
    const git = { branch: "main", head: "abc1234", files: [{ path: "a.ts" }], more: 2, operation: null, added: 12, removed: 4 } as unknown as GitStatus;
    expect(gitSummaryLine(git)).toBe("main · 3 files +12 −4");
    expect(gitSummaryLine({ ...git, branch: null, head: "abc1234" })).toBe("detached at abc1234 · 3 files +12 −4");
    expect(gitSummaryLine({ ...git, files: [], more: 0, operation: "rebase" })).toBe("main · rebase in progress · clean");
    expect(gitSummaryLine(null)).toBeNull();
  });
});

describe("the Side chats card", () => {
  const side = (over: Record<string, unknown> = {}): SideChatSummary => ({
    id: "side-1",
    chatId: "child-1",
    sessionId: "fake:child-1",
    title: "why is it slow?",
    status: "running",
    anchorTurn: null,
    throughTurn: 2,
    contextMode: "fork",
    readOnly: true,
    toolActivity: false,
    createdAt: 1,
    updatedAt: 2,
    ...over,
  });

  it("sits after Background jobs and before Questions, one row per child, newest first as the server sends it", () => {
    const cards = contextCards({
      chat: { items: [], pending: [], workspace: { id: "ws" }, context: null, sideChats: [side({ id: "a" }), side({ id: "b", title: "why again?", status: "done" })] } as never,
      races: [],
      opinions: [],
      threads: [],
    });
    const ids = cards.map((card) => card.id);
    expect(ids.indexOf("sideChats")).toBe(ids.indexOf("jobs") + 1);
    expect(ids.indexOf("sideChats")).toBeLessThan(ids.indexOf("memory"));
    const card = cards.find((c) => c.id === "sideChats");
    expect(card).toMatchObject({ label: "Side chats", count: 2, attention: "accent" });
    expect(card?.rows.map((row) => [row.title, row.status.word, row.target])).toEqual([
      ["why is it slow?", "Running", { kind: "side", sideId: "a" }],
      ["why again?", "Done", { kind: "side", sideId: "b" }],
    ]);
    // A settled child is a row, not attention; its caveat line says what it is.
    expect(card?.rows[1]?.meta).toBe("Read-only");
  });

  it("says a prompt-only child is not enforced, and a restart-interrupted one says so", () => {
    expect(sideChatReadout("needs_attention")).toEqual({ tone: "waiting", word: "Needs attention" });
    const cards = contextCards({
      chat: { items: [], pending: [], workspace: { id: "ws" }, context: null, sideChats: [side({ readOnly: false, status: "needs_attention", interrupted: true })] } as never,
      races: [],
      opinions: [],
      threads: [],
    });
    const row = cards.find((c) => c.id === "sideChats")?.rows[0];
    expect(row?.meta).toBe("Stopped when awui restarted.");
    expect(row?.status).toEqual({ tone: "waiting", word: "Needs attention" });
  });
  it("names the harness of a side chat that runs on another one, and never the parent's own", () => {
    // The part of the namespaced session id before the first colon is the harness; a native id may carry colons of its own.
    const other = side({ sessionId: "fake-b:child:2", readOnly: false });
    expect(sideChatMeta(other, "fake", (id) => (id === "fake-b" ? "Fake B" : id))).toBe("Fake B · Prompt-only");
    expect(sideChatMeta(side({ sessionId: "fake:child:1" }), "fake", (id) => id)).toBe("Read-only");
    // No session yet, or no parent harness to compare against: the row keeps its own two words.
    expect(sideChatMeta(side({ sessionId: null }), "fake", (id) => id)).toBe("Read-only");
    expect(sideChatMeta(side({ sessionId: "fake-b:child:2" }), "", (id) => id)).toBe("Read-only");
  });

  it("is left out when there are no side chats", () => {
    const cards = contextCards({ chat: { items: [], pending: [], workspace: { id: "ws" }, context: null } as never, races: [], opinions: [], threads: [] });
    expect(cards.some((card) => card.id === "sideChats")).toBe(false);
  });
});

describe("a failure that is evidence, not attention", () => {
  const workspace = { id: "ws-1", name: "alpha", path: "/tmp/alpha" };
  const user = (id: string, text: string): ChatItem => ({ kind: "user", id, text });
  const delegated = (id: string, status: "running" | "failed"): ChatItem => ({
    kind: "tool",
    id,
    name: "subagent",
    args: "",
    status: "done",
    category: "agent",
    output: "",
    summary: "",
    truncated: false,
    paths: [],
    subagents: { runs: [{ id: "0", agent: "scout", task: "Read code", status }] },
  });
  const job = (id: string, status: "running" | "failed"): ChatItem => ({
    kind: "tool",
    id,
    name: "bash",
    args: "",
    status: "done",
    category: "command",
    output: "",
    summary: "",
    truncated: false,
    paths: [],
    jobs: [{ id: `${id}-job`, kind: "shell", label: "npm test", title: "Running the suite", status, output: "" }],
  });
  const cardsFor = (...items: ChatItem[]) => contextCards({ chat: { items, pending: [], workspace, context: null } as never, races: [], opinions: [], threads: [] });
  const card = (items: ChatItem[], id: string) => cardsFor(...items).find((c) => c.id === id);

  it("gives a failed subagent run no attention: its own call's result is where the parent reads it", () => {
    const agents = card([user("u1", "go"), delegated("call-1", "failed")], "agents");
    expect(agents?.attention).toBe(false);
    // The row still says "Failed": that is evidence, not a request for the person.
    expect(agents?.rows[0]?.status).toEqual({ tone: "failed", word: "Failed" });
  });

  it("gives a failed background job attention only while the call that started it is the latest work", () => {
    expect(card([user("u1", "go"), job("call-1", "failed")], "jobs")?.attention).toBe("accent");
    // An old failed job must not keep the dot for the life of the chat.
    expect(card([user("u1", "go"), job("call-1", "failed"), user("u2", "next"), job("call-2", "running")], "jobs")?.attention).toBe(false);
  });
});

describe("what Live Island takes over from the panel", () => {
  it("counts the rows the island has nowhere else, and only this project's comparisons", () => {
    const chat = { items: [], lineage: { parentChatId: "p", parentTitle: "Parent", depth: 1 }, sideChats: [{ id: "s", title: "Aside", status: "done" }], workspace: { id: "ours" }, context: { percent: 41 } } as unknown as ChatSnapshot;
    const races = [{ workspaceId: "ours" }, { workspaceId: "other" }] as RaceSummary[];
    expect(islandPanel(chat, { races, opinions: [{}] as SecondOpinion[], threads: null }, new Set())).toMatchObject({ more: 4, percent: 41 });
    const bare = { ...chat, lineage: undefined, sideChats: undefined, context: null } as unknown as ChatSnapshot;
    expect(islandPanel(bare, { races: null, opinions: null, threads: null }, new Set())).toEqual({ more: 0, sides: [], percent: null });
    expect(endedJobs([], new Set())).toEqual([]);
  });
});
