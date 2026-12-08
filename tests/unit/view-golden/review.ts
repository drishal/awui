import type { ChatItem, DiffLine, ReviewThread, ToolItem } from "../../../src/shared/protocol.js";
import { agentHashes, anchorOf, attributeLines, batchPrompt, collectChanges, commentKey, hashLine, placeThreads, type FileChanges } from "../../../src/web/review.js";
import { buildLineIndex, groupMarks, pinMoves, reanchor } from "../../../src/shared/review.js";
import { wellFormed, type Fn, type GoldenModule } from "./types.js";

// Attribute/group-pin helpers are present on the shared module; collect/place belong to the web port.
const tool = (id: string, path: string, lines: DiffLine[], status: ToolItem["status"] = "done", category: ToolItem["category"] = "edit"): ToolItem => ({ kind: "tool", id, name: "edit", args: "", status, output: "", truncated: false, category, summary: path, paths: [path], diff: { added: lines.filter(l => l.kind === "add").length, removed: lines.filter(l => l.kind === "del").length, lines } });
const line = (kind: DiffLine["kind"], text: string, n?: number): DiffLine => ({ kind, text, ...(n === undefined ? {} : { line: n }) });
const filesOf = (path: string, edits: Array<[string, DiffLine[]]>): FileChanges[] => [{ path, edits: edits.map(([id, lines]) => ({ tool: tool(id, path, lines), turn: 1 })), added: edits.reduce((n, [, lines]) => n + lines.filter(l => l.kind === "add").length, 0), removed: edits.reduce((n, [, lines]) => n + lines.filter(l => l.kind === "del").length, 0) }];
const thread = (id: string, anchor: ReviewThread["anchor"], notes: string[], status: ReviewThread["status"] = "open"): ReviewThread => ({ id, chatId: "c1", anchor, notes: notes.map((text, i) => ({ id: `${id}-n${i}`, text, at: 1 })), status, createdAt: 1 });
const simpleItems: ChatItem[] = [
  { kind: "user", id: "u1", text: "first" },
  tool("e1", "/p/src/a.ts", [line("del", "old", 4), line("add", "  new();", 4)]),
  tool("e2", "/p/src/b.ts", [line("add", "one", 1)]),
  { kind: "user", id: "u2", text: "second" },
  tool("e3", "/p/src/a.ts", [line("del", "old", 4), line("add", "  new();", 4)]),
  tool("e4", "/p/src/c.ts", [line("add", "excluded", 1)], "error"),
  tool("e5", "/p/src/d.ts", [line("add", "write", 1)], "done", "write"),
  tool("e6", "/p/src/e.ts", [line("add", "running", 1)], "running"),
];
const files = collectChanges(simpleItems, "/p");
const first = filesOf("src/a.ts", [["e1", [line("hunk", "@@"), line("ctx", "const a = 1;", 1), line("add", "new();", 2)]]]);
const moved = filesOf("src/a.ts", [["e2", [line("add", "// one", 1), line("add", "// two", 2), line("add", "new();", 4)]]]);
const gone = filesOf("src/a.ts", [["e3", [line("add", "newer();", 3)]]]);
const pin = anchorOf("src/a.ts", line("add", "new();", 2));
const live = thread("t1", pin, [" Fix this  "]);
const delPin = anchorOf("src/a.ts", line("del", "old", 4));
const threads = [thread("t1", { ...pin, line: 41 }, ["Call it with the config.", "Also pass the timeout here."]), thread("t2", delPin, ["Keep this one"], "resolved"), thread("t3", anchorOf("src/b.ts", line("ctx", "gone", 9)), ["Rename this"])];
const attributionFiles = filesOf("src/app.ts", [["t1", [line("hunk", "@@"), line("ctx", "const a = 1;", 1), line("add", "const b = 2;", 2)]], ["t2", [line("ctx", "const a = 1;", 1), line("ctx", "const b = 2;", 2), line("add", "const c = 3;", 3)]]]);
const presentFiles = filesOf("src/app.ts", [["t1", [line("add", "keep me", 1), line("add", "gone now", 2)] ]]);
const marks = new Map([[commentKey("t1", 0), "agent" as const], [commentKey("t1", 1), "changed" as const], [commentKey("t2", 0), "agent" as const]]);
const hashCases = ["  new();  ", "new();", "new(1);", "", "  ", "const π = '😀';", " \tconst a = 1; \n", "x".repeat(500)];
const object = (map: ReadonlyMap<unknown, unknown>) => Object.fromEntries(map);
const nestedObject = (map: ReadonlyMap<unknown, ReadonlyMap<unknown, unknown>>) => Object.fromEntries([...map].map(([key, value]) => [key, object(value)]));

export const golden: GoldenModule = {
  name: "review",
  fns: {
    collectChanges: (items: ChatItem[], workspace: string) => collectChanges(items, workspace),
    commentKey, hashLine, anchorOf,
    buildLineIndex: (files: FileChanges[]) => object(buildLineIndex(files)),
    reanchor: (anchor: ReviewThread["anchor"], files: FileChanges[]) => reanchor(anchor, buildLineIndex(files)),
    placeThreads: (files: FileChanges[], threads: ReviewThread[]) => { const result = placeThreads(files, threads); return { placed: object(result.placed), detached: result.detached }; },
    batchPrompt: (threads: ReviewThread[], stale?: string[]) => batchPrompt(threads, stale && new Set(stale)),
    attributeLines: (files: FileChanges[], present: Record<string, string[]> | null) => object(attributeLines(files, present && new Map(Object.entries(present).map(([path, hashes]) => [path, new Set(hashes)])))),
    agentHashes: (files: FileChanges[]) => Object.fromEntries([...agentHashes(files)].map(([path, hashes]) => [path, [...hashes]])),
    groupMarks: (files: FileChanges[], marks: Record<string, "agent" | "changed">) => { const result = groupMarks(files, new Map(Object.entries(marks))); return { byTool: nestedObject(result.byTool), byPath: object(result.byPath) }; },
    pinMoves,
  } as Record<string, Fn>,
  cases: [
    ["collectChanges", [simpleItems, "/p"]], ["collectChanges", [simpleItems, "/p/"]], ["collectChanges", [[], "/p"]], ["collectChanges", [[tool("only", "src/a.ts", [line("add", "one", 1)])], ""]],
    ["commentKey", ["call:one", 10]], ["commentKey", ["x", 0]],
    ...hashCases.map((text): [string, unknown[]] => ["hashLine", [wellFormed(text)]]),
    ["anchorOf", ["src/a.ts", line("add", "  new();  ", 2)]], ["anchorOf", ["src/a.ts", line("del", "old", 4)]], ["anchorOf", ["src/a.ts", line("ctx", "context", 7)]], ["anchorOf", ["src/a.ts", line("hunk", "@@")]], ["anchorOf", ["src/😀.ts", line("add", "😀".repeat(201), 3)]],
    ["buildLineIndex", [first]], ["buildLineIndex", [[...first, ...moved]]], ["buildLineIndex", [[]]],
    ["reanchor", [pin, first]], ["reanchor", [pin, [...first, ...moved]]], ["reanchor", [pin, gone]], ["reanchor", [pin, []]], ["reanchor", [{ ...pin, side: "ctx" }, [...first, ...moved]]], ["reanchor", [{ ...pin, hash: "00000000" }, first]],
    ["placeThreads", [files, [live]]], ["placeThreads", [files, [thread("gone", delPin, ["Drop this"]), thread("elsewhere", anchorOf("src/z.ts", line("add", "x", 2)), ["Also this"])]]], ["placeThreads", [[], [live]]], ["placeThreads", [files, []]],
    ["batchPrompt", [threads, ["t3"]]], ["batchPrompt", [threads]], ["batchPrompt", [[thread("only", anchorOf("src/a.ts", line("add", "x", 1)), ["One"])] ]], ["batchPrompt", [[thread("del", delPin, [" Keep old  "]), thread("null", anchorOf("src/null.ts", line("ctx", "missing")), ["No line"])] ]], ["batchPrompt", [[]]], ["batchPrompt", [[thread("none", pin, ["x"], "resolved")]]],
    ["attributeLines", [attributionFiles, null]], ["attributeLines", [presentFiles, { "src/app.ts": [hashLine("keep me")] }]], ["attributeLines", [presentFiles, {}]], ["attributeLines", [presentFiles, { "other.ts": [] }]], ["attributeLines", [filesOf("src/app.ts", [["t3", [line("del", "old", 9)]]]), null]], ["attributeLines", [first, null]],
    ["agentHashes", [attributionFiles]], ["agentHashes", [presentFiles]], ["agentHashes", [[]]],
    ["groupMarks", [attributionFiles, Object.fromEntries(marks)]], ["groupMarks", [attributionFiles, {}]], ["groupMarks", [attributionFiles, { "t1:0": "agent", "t1:1": "changed", "t2:0": "agent", "bad": "agent", "t9:0": "agent", "t1:no": "agent" }]],
    ["pinMoves", [[...first, ...moved], [live]]], ["pinMoves", [[...first, ...moved], [thread("resolved", pin, ["x"], "resolved"), thread("removed", delPin, ["x"])]]], ["pinMoves", [gone, [live]]], ["pinMoves", [first, [live]]], ["pinMoves", [[], [live]]],
  ],
};
