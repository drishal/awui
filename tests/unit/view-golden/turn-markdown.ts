import type { ChatItem, ToolItem } from "../../../src/shared/protocol.js";
import { TURN_MARKDOWN_MAX, toolLine, turnMarkdown } from "../../../src/web/turn-markdown.js";
import { buildTurns } from "../../../src/web/turns.js";
import { wellFormed, type GoldenModule } from "./types.js";

const tool = (over: Partial<ToolItem>): ToolItem => ({ kind: "tool", id: "t", name: "bash", args: "", status: "done", output: "SECRET OUTPUT", truncated: false, category: "other", summary: "", paths: [], ...over });
const say = (id: string, text: string, thinking = ""): ChatItem => ({ kind: "assistant", id, text, thinking, streaming: false });
const user: ChatItem = { kind: "user", id: "u1", text: "Fix the `build`, see @src/app.ts" };
const examples: Array<{ items: ChatItem[]; workspace: string }> = [
  { workspace: "/home/u/proj", items: [user, say("a0", "Let me look at it first.", "private plan"), tool({ id: "t1", name: "read", category: "read", summary: "/home/u/proj/src/app.ts" }), tool({ id: "t2", name: "edit", category: "edit", summary: "/home/u/proj/src/app.ts", diffStat: { added: 12, removed: 3 } }), say("a1", "Now the tests.\n\n- one\n- two"), tool({ id: "t3", category: "command", summary: "npm test" }), say("a2", "Done: **fixed**\n\n```ts\nok\n```")] },
  { workspace: "/p", items: [{ kind: "user", id: "u", text: "go", imageCount: 2 }, tool({ id: "t1", category: "command", summary: "make", status: "error" }), tool({ id: "t2", name: "write", category: "write", summary: "/p/new.ts", diff: { added: 4, removed: 0, lines: [] } }), { kind: "notice", id: "n", level: "error", text: "rate limited" }, say("a", "Could not finish.")] },
  { workspace: "/p", items: [user, say("a", "Just words that are enough to be the whole reply here.")] },
  { workspace: "/p", items: [user, say("a", "Here is the full answer.\n\nIt has two paragraphs."), tool({ name: "todo", summary: "update" })] },
  { workspace: "/p", items: [{ kind: "user", id: "u", text: "go", images: [{ id: "i", mimeType: "image/png" }] }, say("a", "Done now.")] },
  { workspace: "/p/", items: [user, tool({ category: "search", summary: "/p/a b\nquery", status: "running" }), say("a", "I found a place.") ] },
  { workspace: "/p", items: [user, tool({ category: "edit", summary: "a.ts", diff: { added: 0, removed: 0, lines: [] } }), say("a", "No net change.")] },
  { workspace: "/p", items: [user, say("a", "word ".repeat(100_000))] },
  { workspace: "/p", items: [{ kind: "user", id: "u1", text: "x".repeat(TURN_MARKDOWN_MAX - 50) + "😀".repeat(100) }] },
];
const tools = [
  tool({ category: "command", summary: "echo `date`\nls" }), tool({ category: "command", summary: "`x`" }), tool({ name: "mcp__db__query", summary: "" }),
  tool({ category: "command", summary: "x".repeat(500) }), tool({ category: "edit", summary: "/p/a.ts", diffStat: { added: 1, removed: 2 } }),
  tool({ category: "read", summary: "/p/a.ts" }), tool({ category: "command", summary: "   " }), tool({ category: "command", summary: "😀".repeat(200) }),
];

export const golden: GoldenModule = {
  name: "turn-markdown",
  fns: {
    toolLine: ((tool: ToolItem, workspace: string) => wellFormed(toolLine(tool, workspace))) as typeof toolLine,
    turnMarkdown: (items: ChatItem[], workspace: string) => buildTurns(items, "idle")[0] ? wellFormed(turnMarkdown(buildTurns(items, "idle")[0]!, workspace)) : undefined,
    constants: () => ({ max: TURN_MARKDOWN_MAX }),
  },
  cases: [
    ...tools.map((value): [string, unknown[]] => ["toolLine", [value, "/p"]]),
    ["toolLine", [tool({ category: "edit", summary: "/p/a.ts" }), "/p/"]],
    ...examples.map(({ items, workspace }): [string, unknown[]] => ["turnMarkdown", [items, workspace]]),
    ["turnMarkdown", [[], "/p"]],
    ["constants", []],
  ],
};
