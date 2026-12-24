import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import type { ChatItem } from "../../../src/shared/protocol.js";
import * as turns from "../../../src/web/turns.js";
import { NOW, type Fn, type GoldenModule } from "./types.js";

// Every recorded transcript is fed through the same fold as the web saw it; no implementation types are rebuilt here.
const fixtures = join(import.meta.dirname, "..", "..", "fixtures", "chats");
const recorded = readdirSync(fixtures).filter(file => file.endsWith(".json")).map(file => {
  const chat = JSON.parse(readFileSync(join(fixtures, file), "utf8")) as { items: ChatItem[]; status?: "idle" | "running"; runStartedAt?: number };
  return { file, items: chat.items, status: chat.status ?? "idle" as const, runStartedAt: chat.runStartedAt ?? null };
});
const user = (id: string, text: string, extra: Record<string, unknown> = {}): ChatItem => ({ kind: "user", id, text, ...extra });
const assistant = (id: string, text: string, extra: Record<string, unknown> = {}): ChatItem => ({ kind: "assistant", id, text, thinking: "", streaming: false, ...extra });
const tool = (id: string, category: "read" | "search" | "edit" | "write" | "command" | "web" | "agent" | "other", extra: Record<string, unknown> = {}): ChatItem => ({
  kind: "tool", id, name: category, args: "", status: "done", output: "", truncated: false, category, summary: "", paths: [], ...extra,
});
const request = (id: string, outcome?: string, kind = "confirm", options?: string[]): ChatItem => ({ kind: "request", id, request: { id, kind: kind as "confirm" | "select", title: `Allow ${id}?`, ...(options ? { options } : {}), createdAt: 1 }, ...(outcome === undefined ? {} : { outcome }) });
const notice = (id: string, level: "info" | "warning" | "error", text: string, ambient?: boolean): ChatItem => ({ kind: "notice", id, level, text, ...(ambient === undefined ? {} : { ambient }) });
const diff = (added: number, removed: number) => ({ lines: [{ kind: "add", text: "one" }, { kind: "gap", text: "cut lines" }], added, removed });
const cases: Array<[string, unknown[]]> = [];
const fold = (name: string, items: ChatItem[], status: "idle" | "running" | "stopping" | "compacting" | "error" = "idle", runStartedAt: number | null = null) => {
  cases.push(["buildTurns", [items, status, ...(runStartedAt === null ? [] : [runStartedAt])]]);
  return turns.buildTurns(items, status, runStartedAt);
};
for (const chat of recorded) {
  fold(chat.file, chat.items, chat.status);
  for (const turn of turns.buildTurns(chat.items, chat.status, chat.runStartedAt)) {
    cases.push(["workSegments", [turn]], ["workAfterSegment", [turn]], ["latestThought", [turn]]);
  }
}

fold("preamble and prompt ordinals", [notice("n", "info", "started"), user("u1", "first"), assistant("a1", "ok"), user("u2", "/context", { command: true }), assistant("a2", "ok"), user("u3", "second")]);
fold("process, errors, clocks", [user("u1", "fix it", { at: 1000 }), assistant("a1", "", { thinking: "plan", at: 1100 }), tool("t1", "read", { at: 1200, endedAt: 1300 }), tool("t2", "edit", { paths: ["/w/src/a.ts"], at: 1400, endedAt: 1500 }), assistant("a2", "done", { at: 1600, endedAt: 13600 }), notice("n", "error", "boom")]);
fold("a compaction inside a turn", [notice("n1", "info", "Earlier conversation was compacted"), assistant("a1", "Let me check"), tool("t1", "read"), tool("t2", "command"), assistant("a2", "Done.\n\nIt works."), user("u1", "next"), assistant("a3", "ok")]);
fold("a compaction before a prompt", [notice("n1", "info", "Earlier conversation was compacted"), user("u1", "next"), assistant("a1", "ok")]);
fold("plan updates", [user("u", "plan"), tool("t1", "other", { name: "todo_write" }), tool("t2", "other", { name: "TodoWrite" }), tool("t3", "read"), tool("t4", "other", { name: "ExitPlanMode", plan: "1. Read" })]);
fold("narration before work", [user("u", "go"), assistant("a", "Let me look"), tool("t", "command")], "running");
for (const start of [null, 500, 5000, 6000]) fold("run ownership", [user("u", "go", { at: start === null ? 1000 : 6000 }), assistant("a", "Done.\n\nAll set.", { at: 7000 })], "running", start);
fold("work after a reply", [user("u", "go"), assistant("a1", "Let me look"), tool("t1", "command"), assistant("a2", "Here is what I found.\n\nThe config loads twice because both extensions register it."), tool("t2", "command")]);
fold("changed file totals", [user("u", "go"),
  tool("t1", "edit", { paths: ["/w/a.ts"], diffStat: { added: 3, removed: 1 } }),
  tool("t2", "edit", { paths: ["/w/a.ts"], diffStat: { added: 2, removed: 4 } }),
  tool("t3", "edit", { paths: ["/w/b.ts", "/w/c.ts"], diffStat: { added: 9, removed: 9 } }),
  tool("t4", "read"),
  tool("t5", "edit", { paths: ["/w/d.ts"], diff: diff(900, 20) }),
  tool("t6", "edit", { paths: ["/w/e.ts"] }),
  tool("t7", "edit", { paths: ["/w/f.ts"], diffStat: { added: 5, removed: 5 }, status: "error" }),
]);
fold("zero changed lines are not a badge", [user("u", "go"), tool("t", "edit", { paths: ["/w/a.ts"] })]);
fold("interleaved replies", [user("u", "reply, run something, then say done"), assistant("a1", "this is reply block 1", { thinking: "They want a reply first." }), tool("t1", "command"), assistant("a2", "done with tool call", { thinking: "The command ran." })]);
for (const [text, streaming, status] of [["", true, "running"], ["C stays open", true, "running"], ["C stays open", false, "idle"]] as const) {
  fold("message streaming after a reply", [user("u", "todos"), tool("t1", "command"), assistant("a1", "Done — 2/3 complete.\n\n- [x] a\n- [x] b\n- [ ] c"), assistant("a2", text, { streaming })], status);
}
fold("ambient notices", [user("u", "old", { at: 1000 }), assistant("a1", "", { thinking: "hm", at: 2000 }), tool("t1", "command", { at: 3000, endedAt: 9000 }), assistant("a2", "answer", { at: 10000 }), notice("n1", "info", "capped", true), notice("n2", "warning", "trust skipped", true)]);
fold("model switches", [user("u1", "one"), assistant("a1", "one", { model: "opus" }), user("u2", "two"), assistant("a2", "two", { model: "opus" }), user("u3", "three"), assistant("a3", "three"), user("u4", "four"), assistant("a4", "four", { model: "haiku" }), user("u5", "five"), assistant("a5", "five", { model: "opus" })]);
fold("latest thought", [user("u", "fix"), assistant("a1", "", { thinking: "Old idea. Not this.", streaming: true }), tool("t", "read"), assistant("a2", "", { thinking: "Found the cause:\nthe retry   path never resets. Then I will patch it.", streaming: true }), assistant("a3", "", { thinking: " ", streaming: true })], "running");
fold("a thought after the answer", [user("u", "go"), assistant("a1", "Done.\n\nAll set.", { thinking: "Wrote the reply." }), tool("t", "command"), assistant("a2", "", { thinking: "Now tidying up.", streaming: true })], "running");
fold("long thought", [user("u", "go"), assistant("a", "", { thinking: "x".repeat(300), streaming: true })], "running");
fold("blank answer", [user("u", "q"), assistant("a1", "The fix is in."), assistant("a2", "\n\n\n")]);
fold("render and plan proposals", [user("u", "go"), tool("t1", "other", { name: "render_html", htmlRender: { id: "r1", title: "Report", height: 300 } }), tool("t2", "other", { name: "plan_mode_complete", plan: "1. Fix it" }), tool("t3", "other", { name: "plan_mode_complete", plan: "Not this", status: "error" })]);
fold("tool errors are normal work", [user("u", "go"), tool("t", "command", { status: "error", exitCode: 1 })]);
for (const [label, item] of [
  ["provider", assistant("a", "", { error: "Provider refused\nthe request" })],
  ["stopped", assistant("a", "Stopped", { error: "Stopped" })],
  ["notice", notice("n", "error", "stream dropped\nmid-run")],
  ["long error", assistant("a", "", { error: "x".repeat(400) })],
  ["empty error", assistant("a", "", { error: "" })],
  ["approval cancel", request("perm", "Cancelled")],
  ["approval timeout", request("perm", "Timed out")],
  ["approval dismissed", request("perm", "Dismissed")],
  ["select approval", request("perm", "Cancelled", "select", ["Deny", "Approve"])],
  ["question cancel", request("q", "Cancelled", "select", ["One", "Two"])],
  ["answered approval", request("perm", "Approved")],
  ["unanswered approval", request("perm")],
  ["info after answer", notice("n", "info", "capped")],
] as Array<[string, ChatItem]>) fold(label, [user("u", "go"), item]);
fold("status error without an item reason", [user("u", "go")], "error");
const phases = fold("busy variants", [user("u", "go"), tool("t", "command", { status: "running" })], "stopping");
fold("compacting", [user("u", "go")], "compacting");
for (const status of ["running", "error"] as const) fold("live turn ending", [user("u", "go"), assistant("a", "", { error: "Provider refused" })], status);

const all = [...recorded.flatMap(chat => turns.buildTurns(chat.items, chat.status)), ...phases];
for (const [id, idToFind] of [["u", "t1"], ["u", "missing"]]) cases.push(["turnOfTool", [all, idToFind]]);
const counts = [{ read: 3, edit: 1, command: 2 }, { read: 1, search: 1, edit: 2, write: 1, command: 1, web: 1, other: 2 }, { agent: 1 }, {}];
for (const count of counts) cases.push(["countParts", [count]], ["countSummary", [count]], ["workCounts", [[user("u", "go"), tool("t1", "read"), tool("t2", "read"), tool("t3", "command"), assistant("a", "done")]]]);
for (const stats of [
  { added: 1, removed: 1, files: 1, partial: false },
  { added: 2, removed: 1, files: 2, partial: true },
  { added: 0, removed: 0, files: 0, partial: false },
]) {
  cases.push(["sameChangeStat", [stats, { ...stats }]], ["sameChangeStat", [stats, null]], ["sameChangeStat", [null, null]], ["changeStatLabel", [stats]], ["changeStatLabel", [stats, false]]);
}
for (const open of [true, false]) for (const segment of turns.workSegments(phases[0]!)) cases.push(["segmentStartsOpen", [open, segment]]);
for (const [at, back] of [[NOW, 0], [NOW - 90_000, 90_000], [NOW - 2 * 3_600_000, 2 * 3_600_000], [NOW - 3 * 86_400_000, 3 * 86_400_000], [NOW - 40 * 86_400_000, 40 * 86_400_000]] as const) {
  // Supply the locale-formatted date so the golden answer does not depend on the runner's locale.
  cases.push(["shortAgo", [at, NOW, new Intl.DateTimeFormat("en-US", { timeZone: "UTC" }).format(at)]]);
}
for (const name of ["mcp__awui__render_html", "mcp__github__create_issue", "mcp__server__one__two", "mcp____tool", "mcp__server__", "Bash"]) cases.push(["toolLabel", [name]]);
for (const text of ["👍", "  🎉🎉  ", "👍🏽", "❤️", "🇮🇳", "ok 👍", "2", "👍".repeat(7), "", "#", "#️⃣", "™", "™️", "+", "-", "→", "→️", ""] ) cases.push(["isEmojiOnly", [text]]);
for (const text of [".", "\n\n\n", "", " - ", "…", "ok", "4", "Готово", "¼", "١", "Ⅳ"]) cases.push(["saysSomething", [text]]);
for (const text of ["Let me check the config.", "Now I'll run the tests to confirm.", "Done.\n\nThe fix is in app.ts.", "Findings:\n- one\n- two", "## Summary\nAll good", "# Heading", "####### not a heading", "1. first", "1) first", "A table:\n| a | b |", "```\nlet x = 1;", "* one", "+ one", "x".repeat(300), "Spacing:\n \nNext"]) cases.push(["readsAsReply", [text]]);
for (const [model, models] of [["opus", [{ key: "anthropic/opus", id: "opus", name: "Opus 5.5" }]], ["anthropic/opus", [{ key: "anthropic/opus", id: "opus", name: "Opus 5.5" }]], ["gpt-x", [{ key: "anthropic/opus", id: "opus", name: "Opus 5.5" }]]]) cases.push(["modelName", [model, models]]);
for (const modelTurns of [all]) cases.push(["modelSwitches", [modelTurns]]);

export const golden: GoldenModule = {
  name: "turns",
  fns: { ...turns, shortAgo: turns.shortAgo as Fn },
  cases,
};
