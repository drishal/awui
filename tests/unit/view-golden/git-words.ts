import { branchWords, commitWords, countsLine, groupFiles, OPERATION_LABEL, stateLetter, stateTone, syncWordsOf } from "../../../src/shared/git-words.js";
import type { GitFile, GitFileState, GitStatus } from "../../../src/shared/protocol.js";
import { NOW, type GoldenModule } from "./types.js";

const states: GitFileState[] = ["modified", "added", "deleted", "renamed", "copied", "typechange", "untracked", "conflict"];
const file = (path: string, staged: GitFileState | null, unstaged: GitFileState | null, extra: Partial<GitFile> = {}): GitFile => ({ path, staged, unstaged, added: null, removed: null, ...extra });
const files = [
  file("both.ts", "modified", "modified", { stagedLines: { added: 2, removed: 1 }, unstagedLines: { added: 3, removed: null } }),
  file("conflict.ts", "conflict", "modified"),
  file("new.ts", null, "untracked"),
  file("renamed.ts", "renamed", null, { from: "old.ts", stagedLines: { added: null, removed: null } }),
  file("deleted.ts", null, "deleted"),
  file("ignored.ts", null, null),
];
const counts = (staged: number, changed: number, untracked: number, conflicts: number): Pick<GitStatus, "files" | "counts"> => ({ files: Array.from({ length: staged + changed + untracked + conflicts }, (_, i) => file(`${i}`, null, null)), counts: { staged, changed, untracked, conflicts } });
const cases: Array<[string, unknown[]]> = [
  ...states.map((state): [string, unknown[]] => ["stateLetter", [state]]),
  ...states.map((state): [string, unknown[]] => ["stateTone", [state]]),
  ["groupFiles", [files]], ["groupFiles", [[]]], ["groupFiles", [[file("conflict.ts", null, "conflict")]]],
  ...["merge", "rebase", "cherry-pick", "revert", "bisect"].map((operation): [string, unknown[]] => ["operationLabel", [operation]]),
  ["branchWords", [{ branch: "main", head: "abc123" }]], ["branchWords", [{ branch: null, head: "abc123" }]], ["branchWords", [{ branch: null, head: null }]],
  ["syncWordsOf", [{ upstream: null, ahead: 0, behind: 0 }]], ["syncWordsOf", [{ upstream: "", ahead: 2, behind: 1 }]],
  ...[[0, 0], [1, 0], [0, 1], [2, 3]].map(([ahead, behind]): [string, unknown[]] => ["syncWordsOf", [{ upstream: "origin/main", ahead, behind }]]),
  ["countsLine", [counts(0, 0, 0, 0)]], ["countsLine", [counts(1, 1, 1, 1)]], ["countsLine", [counts(2, 0, 3, 0)]], ["countsLine", [counts(0, 2, 0, 2)]],
  ["commitWords", [{ subject: "init", author: "t", at: NOW - 30_000 }, NOW, "1/1/1970"]],
  ["commitWords", [{ subject: "改善: git panel · ✓", author: "Zoë", at: NOW - 4 * 60_000 }, NOW, "10/27/2025"]],
  ["commitWords", [{ subject: "older", author: "t", at: NOW - 40 * 86_400_000 }, NOW, new Date(NOW - 40 * 86_400_000).toLocaleDateString()]],
];
// The locale's calendar words are an explicit third argument at the native boundary; the clock is always explicit.
export const golden: GoldenModule = { name: "git-words", fns: { stateLetter, stateTone, groupFiles, operationLabel: (operation: string) => OPERATION_LABEL[operation as keyof typeof OPERATION_LABEL], branchWords, syncWordsOf, countsLine, commitWords: (commit: { subject: string; author: string; at: number }, now: number, _date: string) => commitWords(commit, now) }, cases };
