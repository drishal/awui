import type { ChatItem, DelegatedTaskView, GitStatus, RaceSummary, ReviewThread, SecondOpinion } from "../../../src/shared/protocol.js";
import * as panel from "../../../src/web/context-panel.js";
import type { Fn, GoldenModule } from "./types.js";

const user = (id: string, text: string): ChatItem => ({ kind: "user", id, text });
const tool = (id: string, extra: Partial<Extract<ChatItem, { kind: "tool" }>> = {}): ChatItem => ({ kind: "tool", id, name: "subagent", args: "", status: "done", category: "agent", output: "", summary: "", truncated: false, paths: [], ...extra });
const run = (id: string, status: "pending" | "running" | "done" | "failed" | "stopped" = "running", extra: Record<string, unknown> = {}) => ({ id, agent: "scout", task: "Read code", status, ...extra });
const job = (id: string, status: "running" | "done" | "failed" | "stopped" = "running", extra: Record<string, unknown> = {}) => ({ id, kind: "shell" as const, label: "npm test", title: "Running the suite", status, output: "ok 1", ...extra });
const items: ChatItem[] = [
  user("u0", "go"),
  tool("call-1", { subagents: { runs: [run("0", "running", { activity: ["bash rg listen"] }), run("1", "pending", { ref: "other", error: "old" })] }, jobs: [job("j1")] }),
  tool("wait", { subagents: { runs: [run("0", "done")] }, jobs: [job("j1", "failed")] }),
  tool("agent", { subagents: { runs: [] } }),
  user("u1", "next"),
  tool("call-2", { jobs: [job("j2", "running", { kind: "task", title: "", output: "first\nsecond" })] }),
];
const task = (state: DelegatedTaskView["state"], outcome: DelegatedTaskView["outcome"] = null, extra: Partial<DelegatedTaskView> = {}): DelegatedTaskView => ({ id: "t1", parentChatId: "p", childChatId: "c1", title: "Review the parser", harnessId: "pi" as DelegatedTaskView["harnessId"], model: null, role: "", profile: null, depth: 1, state, outcome, createdAt: 1, endedAt: 2, activity: null, result: null, asking: null, scope: null, reviewable: true, ...extra });
const tasks = [task("working"), task("waiting_for_user"), task("waiting_for_children"), task("result_available"), task("result_available", "failed"), task("result_available", "cancelled"), task("result_available", "interrupted")];
const race = (id: string, extra: Partial<RaceSummary> = {}): RaceSummary => ({ id, workspaceId: "ws-1", workspaceName: "alpha", prompt: "Which parser?", base: "main", createdAt: 1, winnerChatId: null, cleanedAt: null, members: [{ status: "running" }, { status: "running" }] as RaceSummary["members"], ...extra });
const opinion: SecondOpinion = { id: "op-1", turn: 2, from: "pi", to: "claude", chatId: "op-chat", ask: "Is this sound?", askedAt: 1, report: null };
const thread = { id: "th-1", chatId: "c1", anchor: { path: "src/app.ts", side: "add" as const, line: 12, hash: "abcd1234", text: "const x = 1;" }, notes: [{ id: "n1", text: "Name this better", at: 1 }], status: "open" as const, createdAt: 1 };
const side = (id: string, extra: Record<string, unknown> = {}) => ({ id, chatId: `child-${id}`, sessionId: null, title: "why is it slow?", status: "running" as const, anchorTurn: null, throughTurn: 2, contextMode: "fork" as const, readOnly: true, toolActivity: false, createdAt: 1, updatedAt: 2, ...extra });
const lineage = { kind: "delegate" as const, taskId: "parent-task", parentChatId: "p", parentTitle: "Lead chat", depth: 1 };
const rich: panel.ContextCardsInput = {
  chat: {
    items: [user("u1", "go"), tool("call-1", { subagents: { runs: [run("0", "running", { task: "Read the parser", activity: ["bash rg parse"] })] }, jobs: [job("j1", "failed")] })],
    pending: [{ id: "r1", kind: "confirm", title: "Allow tool: bash", createdAt: 1 }],
    delegated: [task("result_available", "done")], lineage,
    workspace: { id: "ws-1", name: "alpha", path: "/tmp/alpha" }, context: { percent: 42, tokens: 8400, window: 20_000, categories: [] },
    sideChats: [side("a"), side("b", { title: "", status: "done" }), side("c", { title: "Stopped", status: "needs_attention", readOnly: false, interrupted: true })],
  },
  races: [race("race-1"), race("chosen", { winnerChatId: "child" }), race("other", { workspaceId: "other" })],
  opinions: [opinion, { ...opinion, id: "op-2", ask: "", report: "The answer's opening words" }],
  threads: [thread, { ...thread, id: "th-2", anchor: { ...thread.anchor, line: null }, notes: [], status: "resolved" }],
};
const git = { branch: "main", head: "abc1234", files: [{ path: "a.ts" }, { path: "b.ts" }], more: 3, operation: "rebase", added: 12, removed: 4 } as unknown as GitStatus;

export const golden: GoldenModule = {
  name: "context-panel",
  fns: {
    validatedFolds: panel.validatedFolds,
    runEntries: panel.runEntries,
    jobEntries: panel.jobEntries,
    jobInLatestTurn: ((row: panel.JobSummary, items: ChatItem[]) => panel.jobInLatestTurn(row, panel.turnsOfItems(items))) as Fn,
    turnsOfItems: panel.turnsOfItems,
    taskAttention: panel.taskAttention,
    raceCount: panel.raceCount,
    runReadout: panel.runReadout,
    sideChatReadout: panel.sideChatReadout,
    sideChatWantsAttention: panel.sideChatWantsAttention,
    jobReadout: panel.jobReadout,
    taskReadout: panel.taskReadout,
    gitSummary: panel.gitSummary,
    gitSummaryLine: panel.gitSummaryLine,
    tokenCount: panel.tokenCount,
    contextCards: panel.contextCards,
    contextSummary: panel.contextSummary,
    summaryBadge: panel.summaryBadge,
    usageAction: panel.usageAction,
    constants: () => ({ labels: panel.CONTEXT_LABELS }),
  },
  cases: [
    ["validatedFolds", [{ memory: true, jobs: false, sideChats: false, sideChat: true, unknown: null, agents: "yes" }]],
    ["validatedFolds", [{}]],
    ["runEntries", [items]],
    ["jobEntries", [items]],
    ["jobInLatestTurn", [panel.jobEntries(items)[0], items]],
    ["jobInLatestTurn", [panel.jobEntries(items)[0], []]],
    ["jobInLatestTurn", [{ ...panel.jobEntries(items)[0]!, toolId: "missing" }, items]],
    ["turnsOfItems", [items]],
    ["taskAttention", [tasks]],
    ["raceCount", [[race("chosen", { winnerChatId: "done" }), race("open"), race("other", { workspaceId: "other" })], "ws-1"]],
    ["raceCount", [null, "ws-1"]],
    ...["pending", "running", "done", "failed", "stopped"].map((status): [string, unknown[]] => ["runReadout", [status]]),
    ...["running", "done", "failed", "stopped"].map((status): [string, unknown[]] => ["jobReadout", [status]]),
    ...["running", "done", "error", "needs_attention"].map((status): [string, unknown[]] => ["sideChatReadout", [status]]),
    ...["running", "done", "error", "needs_attention"].map((status): [string, unknown[]] => ["sideChatWantsAttention", [side("s", { status })]]),
    ...tasks.map((value): [string, unknown[]] => ["taskReadout", [value]]),
    ...[git, { ...git, branch: null }, { ...git, branch: null, head: null }, { ...git, files: [], more: 0, operation: null }, null].map((value): [string, unknown[]] => ["gitSummary", [value]]),
    ...[git, { ...git, branch: null }, { ...git, files: [{ path: "a.ts" }], more: 2, operation: null }, { ...git, files: [], more: 0 }, null].map((value): [string, unknown[]] => ["gitSummaryLine", [value]]),
    ...[null, 0, 840, 999, 1000, 8400, 9550, 9999, 10_000, 21_150, 100_000, 999_950, 1_000_000, 1_250_000].map((value): [string, unknown[]] => ["tokenCount", [value]]),
    ["contextCards", [rich]],
    ["contextCards", [{ chat: { items, pending: [], workspace: { id: "ws-1" }, context: null, lineage }, races: [], opinions: [], threads: [] }]],
    ["contextCards", [{ chat: { items: [], pending: [], workspace: { id: "ws-1" }, context: null }, races: null, opinions: null, threads: null }]],
    ["contextCards", [{ chat: { ...rich.chat, context: { percent: 80, tokens: 16_000, window: 20_000, categories: [] }, items: [], pending: [], delegated: [], sideChats: [] }, races: [], opinions: [], threads: [] }]],
    ["contextCards", [{ chat: { ...rich.chat, context: { percent: null, tokens: null, window: null, categories: [] }, items: [], pending: [], delegated: [], sideChats: [] }, races: [], opinions: [], threads: [] }]],
    ["contextCards", [{ chat: { ...rich.chat, context: null, items: [], pending: [{ id: "a", kind: "select", title: "Select", createdAt: 1 }, { id: "b", kind: "input", title: "Input", createdAt: 1 }, { id: "c", kind: "editor", title: "Editor", createdAt: 1 }, { id: "d", kind: "form", title: "Form", createdAt: 1 }], delegated: [], sideChats: [] }, races: [], opinions: [], threads: [] }]],
    ["contextSummary", [rich.chat, 2]],
    ["contextSummary", [{ ...rich.chat, pending: [], delegated: [], items: [], sideChats: [] }, 1]],
    ["contextSummary", [{ ...rich.chat, pending: [], delegated: [], items: [], sideChats: [] }, 0]],
    ["summaryBadge", [9]],
    ["summaryBadge", [10]],
    ["usageAction", [null]],
    ["usageAction", [{ percent: null, tokens: null, window: 200_000 }]],
    ["usageAction", [{ percent: 62.4, tokens: 124_800, window: 200_000 }]],
    ["constants", []],
  ],
};
