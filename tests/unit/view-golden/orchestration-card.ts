import { ORCH_CARD_MARKER, orchestrationCard, orchestrationCardOf, orchestrationCardText, orchestrationCardTool, prReadSummary } from "../../../src/shared/orchestration-card.js";
import type { ToolItem } from "../../../src/shared/protocol.js";
import type { GoldenModule } from "./types.js";
const item = (name: string, output: string, args = "{}"): ToolItem => ({ kind: "tool", id: "c", name, args, output, truncated: false, status: "done", category: "other", summary: "", paths: [] });
const pr = { number: 42, title: "A tighter orchestration tool catalogue", state: "OPEN", isDraft: true, url: "https://example.test/pull/42", checks: [{ name: "unit", state: "success" }, { name: "typecheck", state: "failure" }, { name: "UI", state: "pending" }] };
// The source's host locale once-date is not portable; its literal label is the explicit boundary.
const onceLabel = "1/1/1970, 5:30:00 AM";
const toolInputs = [
  ["pr_read", pr], ["pr_read", { ...pr, number: undefined, checks: [] }], ["pr_read", { ...pr, state: "MERGED", isDraft: false, checks: null }],
  ["pr_read", { ...pr, title: "x".repeat(1000), checks: [{ name: "a", state: "error" }, { name: "b", state: "cancel" }, { name: "c", state: "timeout" }, { name: "d", state: "failure" }, { name: "e", state: "queued" }] }],
  ["pr_read", { unexpected: true }], ["ci_logs", { pr: 42, check: "unit", log: "runner failed\n[awui: 80 characters of log omitted]\nlast error" }],
  ["ci_logs", { check: "unit", log: "bad" }], ["ci_logs", { pr: "99", log: "bad" }], ["ci_logs", { pr: true, check: "", log: "bad" }],
  ["pr_watch", { url: "https://example.test/pull/42", title: "Short PR", state: "OPEN", deliveredCount: 2 }],
  ["pr_unwatch", { removed: { url: "https://example.test/pull/42", title: "Short PR", state: "MERGED", deliveredCount: 2 } }],
  ["pr_watch", { url: "https://example.test/pull/q" }], ["pr_watch", { url: "" }],
  ["pr_create", { title: "Fix it", url: "https://example.test/pull/99", draft: true }], ["pr_create", { title: "Fix it", draft: false }], ["pr_create", { state: "declined", other: true }],
  ["ci_rerun", { pr: 42, reruns: ["one", "two"] }], ["ci_rerun", { pr: 42, reruns: ["1", 2, "", "3", "4", "5"] }], ["ci_rerun", { pr: 42, notReruns: true }], ["ci_rerun", { state: "declined" }],
  ["routine_propose", { name: "Nightly", cadence: { kind: "cron", expr: "0 2 * * *" }, state: "created", enabled: true }],
  ["routine_propose", { name: "Lint", cadence: { kind: "daily", hour: 9, minute: 30 }, state: "declined" }],
  ["routine_propose", { name: "Check", cadence: { kind: "weekdays", hour: 10, minute: 0 }, state: "pending" }],
  ["routine_propose", { name: "Once", cadence: { kind: "once", at: 0 }, state: "created" }],
  ["routine_propose", { proposalId: "x", state: "unexpected" }],
  ["role_propose", { state: "saved", id: "oracle", harness: "codex", model: "gpt-6-astra" }], ["role_propose", { state: "pending", id: "oracle", harness: "pi" }],
  ["role_propose", { state: "declined", action: "remove", id: "fixer" }], ["role_propose", { state: "saved", action: "starters" }], ["role_propose", { state: "failed", id: "x" }], ["role_propose", { proposalId: "x" }], ["other_tool", { any: true }], ["pr_read", null],
] as const;
const texts = [
  "#42 A tighter orchestration tool catalogue (draft)\nOPEN main -> feature\nhttps://example.test/pull/42\nunit: success\nUI: failure",
  "#1 One\nMERGED main -> feature\nhttps://example.test/pull/1",
  "#2 None\nOPEN main -> feature\nNo checks reported.",
  "provocateur PR title\nnot a PR answer", "#0 No\nOPEN main -> feature\nhttps://x",
];
const cases: Array<[string, unknown[]]> = [
  ...["pr_read", "mcp__awui-orchestrate__pr_read", "awui-o-0123456789abcdef_pr_read", "mcp__awui-other__pr_read", "awui-o-notallowed-_pr_read", "awui-o-id-pr_read", "awui-o-id_", "pr_write"].map((name): [string, unknown[]] => ["orchestrationCardTool", [name]]),
  ...toolInputs.map(([tool, data]): [string, unknown[]] => ["orchestrationCardOf", [tool, data, onceLabel]]),
  ...toolInputs.map(([tool, data]): [string, unknown[]] => ["orchestrationCardText", [tool, data]]),
  ...toolInputs.map(([tool, data]): [string, unknown[]] => ["orchestrationCard", [{ ...item(tool, orchestrationCardText(tool, data)) } , onceLabel]]),
  ...texts.map((text): [string, unknown[]] => ["prReadSummary", [text]]),
];
for (const [name, output, args] of [
  ["pr_create", "Created https://example.test/pull/99 (draft). Continue.", JSON.stringify({ title: "Fix" })],
  ["pr_create", "Created https://example.test/pull/99. Continue.", "{}"],
  ["ci_rerun", "Re-run requested on #42:\nunit: re-run started", "{}"],
  ["ci_rerun", "The person declined; nothing was pushed, re-run, or created.", "{}"],
  ["pr_watch", "Watching https://example.test/pull/42 (short)", "{}"],
  ["pr_unwatch", "Stopped watching https://example.test/pull/42.", "{}"],
  ["ci_logs", "unit: error log", JSON.stringify({ pr: 42 })],
  ["ci_logs", "unit: [awui: 80 characters of log omitted] tail", "{}"],
  ["routine_propose", "The person accepted and switched it on.", JSON.stringify({ name: "Lint", schedule: { kind: "daily", hour: 9, minute: 0 } })],
  ["routine_propose", "Still waiting for a review.", JSON.stringify({ name: "Check", schedule: { kind: "weekdays", hour: 9, minute: 0 } })],
  ["role_propose", "Saved the oracle role. It is in Settings → Agents and list_profiles now.", JSON.stringify({ id: "oracle", harness: "codex", model: "gpt-6-astra" })],
  ["role_propose", "Added the starter roles. It is in Settings → Agents and list_profiles now.", JSON.stringify({ action: "starters" })],
  ["role_propose", "The person declined; no role changed.", JSON.stringify({ action: "remove", id: "fixer" })],
  ["role_propose", "The person said yes, but it could not be saved: no settings folder. No role changed.", JSON.stringify({ id: "x" })],
  ["role_propose", "Still waiting for the person to answer the card.", JSON.stringify({ id: "oracle" })],
  ["role_propose", "Made the scout role for this chat only.\nscout: pi · its default model, read-only", JSON.stringify({ id: "scout", harness: "pi", scope: "chat" })],
  ["role_propose", "Took the scout role out of this chat.", JSON.stringify({ action: "remove", id: "scout" })],
  ["role_propose", "Something else entirely.", "{}"],
] as const) cases.push(["orchestrationCard", [{ ...item(name, output, args) }, onceLabel]]);
cases.push(["orchestrationCard", [{ ...item("pr_read", texts[0] + "\n" + ORCH_CARD_MARKER + JSON.stringify({ unexpected: true })) }, onceLabel]]);
const withOnceLabel = (card: ReturnType<typeof orchestrationCardOf>, once: string) => card && card.facts[0]?.startsWith("once at ") ? { ...card, facts: [`once at ${once}`, ...card.facts.slice(1)] } : card;
export const golden: GoldenModule = { name: "orchestration-card", fns: { orchestrationCardTool, orchestrationCardOf: (tool: string, data: unknown, once: string) => withOnceLabel(orchestrationCardOf(tool, data), once), orchestrationCardText, orchestrationCard: (result: ToolItem, once: string) => withOnceLabel(orchestrationCard(result), once), prReadSummary }, cases };
