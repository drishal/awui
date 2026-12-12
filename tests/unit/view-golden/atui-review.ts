import { firstStop, gapSpan, moveCursor, moveFile, nearestGap, openGaps, reviewRows, windowStart } from "../../../vendor/tern/src/atui/review.js";
import type { ReviewRow } from "../../../vendor/tern/src/atui/review.js";
import type { DiffLine } from "../../../src/shared/protocol.js";
import type { FileChanges } from "../../../src/shared/review.js";

function fileOf(
  path: string,
  toolId: string,
  lines: DiffLine[],
): FileChanges {
  const edit = {
    turn: 1,
    tool: {
      id: toolId,
      name: "edit",
      kind: "tool" as const,
      category: "edit" as const,
      status: "done" as const,
      args: "{}",
      output: "",
      truncated: false,
      summary: path,
      paths: ["/p/" + path],
      diff: { added: lines.length > 2 ? 2 : 0, removed: 1, lines },
    },
  };
  return { path, added: 2, removed: 1, edits: [edit] };
}

const files = [
  fileOf("src/a.ts", "edit-1", [
    { kind: "ctx", line: 1, text: "before" },
    { kind: "gap", line: undefined, text: "2 unchanged lines" },
    { kind: "add", line: 4, text: "const total = quantity;" },
  ]),
  fileOf("src/b.ts", "edit-2", [{ kind: "del", line: 8, text: "gone" }]),
];
const rows = reviewRows(files);

export const golden = {
  name: "atui-review",
  fns: { firstStop, moveCursor, moveFile, gapSpan, nearestGap, openGaps: (rows: ReviewRow[], opened: Record<string, string[]>) => openGaps(rows, new Map(Object.entries(opened))), windowStart: (total: number, at: number, height: number) => windowStart(total, at, height) },
  cases: [
    ["firstStop", [rows]],
    ["moveCursor", [rows, 2, 1]],
    ["moveCursor", [rows, 4, -1]],
    ["moveCursor", [rows, 2, -1]],
    ["moveFile", [rows, 2, 1]],
    ["moveFile", [rows, 4, -1]],
    ["gapSpan", [rows, 3]],
    ["nearestGap", [rows, 2]],
    ["openGaps", [rows, { "edit-1:1": ["middle 1", "middle 2"] }]],
    ["windowStart", [rows.length, 2, 3]],
  ],
};
