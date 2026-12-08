import { worktreeSeedSummary } from "../../../src/web/worktree-seed.js";
import type { WorktreeSeedReport } from "../../../src/shared/protocol.js";
import { wellFormed, type Fn, type GoldenModule } from "./types.js";

const report = (over: Partial<WorktreeSeedReport>): WorktreeSeedReport => ({ copied: [], linked: [], skipped: [], more: 0, ...over });
const skips = (n: number, more = 0): WorktreeSeedReport => report({
  skipped: Array.from({ length: n }, (_, i) => ({ path: `p${i}`, reason: `r${i}` })),
  more,
});
const copied = (n: number): WorktreeSeedReport => report({ copied: Array.from({ length: n }, (_, i) => `f${i}.txt`) });
const linked = (n: number): WorktreeSeedReport => report({ linked: Array.from({ length: n }, (_, i) => `l${i}`) });

export const golden: GoldenModule = {
  name: "worktree-seed",
  fns: { worktreeSeedSummary: worktreeSeedSummary } as unknown as Record<string, Fn>,
  cases: [
    ["worktreeSeedSummary", [report({})]],
    ["worktreeSeedSummary", [report({ copied: [".env", ".vscode"], linked: ["node_modules"], skipped: [{ path: "../x", reason: "outside the project" }] })]],
    ["worktreeSeedSummary", [report({ copied: Array.from({ length: 8 }, (_, i) => `f${i}.txt`), skipped: [{ path: "a", reason: "missing" }, { path: "b", reason: "missing" }], more: 2 })]],
    ...[1, 6, 7, 8, 12].map((n): [string, unknown[]] => ["worktreeSeedSummary", [copied(n)]]),
    ...[1, 6, 7, 12].map((n): [string, unknown[]] => ["worktreeSeedSummary", [linked(n)]]),
    ...[1, 6, 7, 12].map((n): [string, unknown[]] => ["worktreeSeedSummary", [skips(n)]]),
    ...[1, 6, 12].map((n): [string, unknown[]] => ["worktreeSeedSummary", [skips(2, n)]]),
    ["worktreeSeedSummary", [report({ more: 2 })]],
    ["worktreeSeedSummary", [report({ copied: ["ünïcode.txt"], linked: ["日本語"], skipped: [{ path: "工程", reason: "漢字" }] })]],
  ].map((c) => c as [string, unknown[]]),
};
