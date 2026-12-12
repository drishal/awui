import type { GitStatus } from "../../../src/shared/protocol.js";
import { firstStop, gitRows, moveCursor, moveGroup, rowPaths, rowWords, settleCursor } from "../../../vendor/tern/src/atui/git.js";

const status: GitStatus = {
  root: "/p", branch: "main", head: "abc12", upstream: "origin/main", ahead: 1, behind: 0,
  operation: null, lastCommit: null, stashes: 0, more: 0, added: 2, removed: 1,
  files: [
    { path: "a.ts", staged: "modified", unstaged: "modified", added: 2, removed: 1 },
    { path: "b.ts", staged: null, unstaged: "untracked", added: null, removed: null },
    { path: "c.ts", staged: "conflict", unstaged: null, added: null, removed: null },
  ],
  counts: { staged: 1, changed: 1, untracked: 1, conflicts: 1 },
};
const rows = gitRows(status);

export const golden = {
  name: "atui-git",
  fns: { firstStop, settleCursor, moveCursor, moveGroup, rowWords, rowPaths },
  cases: [
    ["firstStop", [rows]],
    ["settleCursor", [rows, 0]],
    ["settleCursor", [rows, 3]],
    ["moveCursor", [rows, 1, 1]],
    ["moveCursor", [rows, 2, -1]],
    ["moveGroup", [rows, 1, 1]],
    ["moveGroup", [rows, 3, -1]],
    ["moveGroup", [rows, 3, 1]],
    ["rowWords", [rows[3]]],
    ["rowPaths", [rows[1]]],
  ],
};
