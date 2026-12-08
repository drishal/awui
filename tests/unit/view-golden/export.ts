import type { ChatSnapshot } from "../../../src/shared/protocol.js";
import { chatMarkdown, exportFileName } from "../../../src/web/export.js";
import type { GoldenModule } from "./types.js";

const tool = (id: string, more: Record<string, unknown> = {}) => ({ kind: "tool", id, name: "edit", args: "", status: "done", output: "", truncated: false, category: "edit", summary: "/home/u/proj/src/app.ts", paths: ["/home/u/proj/src/app.ts"], ...more });
const assistant = (id: string, text: string) => ({ kind: "assistant", id, text, thinking: "secret plan", streaming: false });
const chat = (items: Array<Record<string, unknown>>, more: Record<string, unknown> = {}): ChatSnapshot => ({
  chatId: "c1", harnessId: "pi", sessionId: "pi:abc", workspace: { id: "w", path: "/home/u/proj", name: "proj" }, title: "Fix the build", status: "idle", items: [{ kind: "user", id: "u1", text: "Fix the `build`", imageCount: 1 }, assistant("a0", ""), tool("t1", { diff: { added: 1, removed: 1, lines: [{ kind: "del", text: "const a = 1;", line: 3 }, { kind: "add", text: "const a = 2;", line: 3 }] } }), assistant("a1", "Done: ```ts\nok\n```"), ...items], config: { model: "anthropic/opus", thinkingLevel: null, models: [], thinkingLevels: [] }, ...more,
} as unknown as ChatSnapshot);
const timestamp = (at: number) => new Date(at).toLocaleString("en-CA", { timeZone: "UTC", year: "numeric", month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit", second: "2-digit", hour12: false });
const cases: Array<[string, unknown[]]> = [
  ["chatMarkdown", [chat([]), "Pi", timestamp(1791345600000)]],
  ["chatMarkdown", [chat([]), "Pi", "10/07/2026, 12:00:00"]],
  ["chatMarkdown", [chat([{ kind: "notice", id: "n1", level: "error", text: "A test failed" }], { title: "", sessionId: null, config: { model: null } }), "Agent", "2026-10-07, 12:00:00"]],
  ["chatMarkdown", [chat([tool("t2", { name: "read", category: "read", status: "error" }), tool("t3", { name: "todo", category: "other", summary: "" }), assistant("tail", "")], { sessionId: null }), "Pi", "2026-10-07, 12:00:00"]],
  ["chatMarkdown", [{ ...chat([tool("t2", { name: "bash", category: "command", summary: "npm test" })]), items: [{ kind: "user", id: "u0", text: "First part" }, assistant("first", "Working on it now with enough words to make this an answer."), { kind: "user", id: "u1", text: "Second part", images: [{ id: "i1", mimeType: "image/png" }, { id: "i2", mimeType: "image/png" }] }, tool("t1", { category: "write", diff: { added: 0, removed: 0, lines: [{ kind: "hunk", text: "@@ -1 +1 @@" }, { kind: "gap", text: "   " }, { kind: "gap", text: "" }, { kind: "ctx", text: "x" }, { kind: "add", text: "```" }] } }), assistant("a1", "Final"), tool("after", { name: "todo", category: "other" })] }, "Pi", "2026-10-07, 12:00:00"]],
  ["chatMarkdown", [chat([], { status: "running", items: [] }), "Pi", "2026-10-07, 12:00:00"]],
  ["chatMarkdown", [chat([], { title: "EOF" }), "Pi", "EOF"]],
  ...["Fix: the build (again)!", "…", "", "   ", "a b", "a--b", "読む 123 🎉", "Ⅻ", "A/B\\C", "x".repeat(61), "😀".repeat(60), "Straße İ Test", "–—", "12345", "a".repeat(59) + "😀"].map((title): [string, unknown[]] => ["exportFileName", [title]]),
];
export const golden: GoldenModule = { name: "export", fns: { chatMarkdown, exportFileName }, cases };
