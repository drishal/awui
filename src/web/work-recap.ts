// A Work recap is an evidence index, not an AI summary. The server's ToolItem
// items (facts from output-facts, diffs, actual pending requests) are its only sources.
import { toolFacts, type ToolFacts } from "../shared/output-facts.js";
import { errorLine } from "../shared/tool-row.js";
import type { RequestItem, ToolItem } from "../shared/protocol.js";
import { relativePath, type Turn } from "./turns.js";

export type EvidenceKind = "edit" | "test" | "error" | "waiting";
export interface WorkEvidence {
  id: string;
  kind: EvidenceKind;
  label: string;
  /** The normalized item a link opens: a tool row's id, or a waiting request's native id (the row anchors `request-<native>`). */
  itemId?: string;
  /** A project-relative path the file viewer opens (file-bus). */
  path?: string;
  added?: number;
  removed?: number;
  failed?: boolean;
}
export interface WorkRecap {
  files: WorkEvidence[];
  tests: WorkEvidence[];
  issues: WorkEvidence[];
  pending: WorkEvidence[];
}
export interface ComposeRecap {
  /** The turn this evidence belongs to, so links still land on its own rows. */
  turnId: string;
  recap: WorkRecap;
}

/** Changed files are the quietest evidence: under three of them (with no check, failure, or waiting question) the
 *  changed-files card already tells the story, and a recap panel would repeat it. */
const FILE_THRESHOLD = 3;
const MAX_FILES = 8;
const MAX_TESTS = 6;
const MAX_ISSUES = 6;
const MAX_PENDING = 4;

const firstLine = (text: string): string => text.split("\n")[0]?.trim().slice(0, 180) || "The call could not complete";
const OFFERS: Partial<Record<ToolFacts["kind"] & string, true>> = { test: true, build: true, typecheck: true };

/** Declared failures use the real stats; output parsing never overrides them with an optimistic sentence. */
export function recapOf(turn: Turn, workspace: string): WorkRecap | null {
  const items: ToolItem[] = [...turn.process, ...turn.workAfter].filter((x): x is ToolItem => x.kind === "tool");
  const owner = new Map(items.flatMap(item => item.paths.map(p => [relativePath(p, workspace), item.id] as const)));
  const files: WorkEvidence[] = turn.changedFiles.map(path => {
    const rel = relativePath(path, workspace);
    const lines = turn.changedLines[path] ?? turn.changedLines[rel];
    return { id: `file:${rel}`, kind: "edit" as const, label: rel, path: rel, itemId: owner.get(rel) ?? owner.get(path), ...(lines ?? {}) };
  });
  const tests: WorkEvidence[] = [];
  const issues: WorkEvidence[] = [];
  for (const item of items) {
    const facts = toolFacts(item);
    // The call's own check row, when it is one of the runs the recap counts (a test, build or typecheck).
    const kind = facts.kind && OFFERS[facts.kind] ? facts.kind : undefined;
    if (kind) {
      // The totals first, then the failure's own first line: "1 passed · 1 failed" alone lost the failing test's
      // name, which is what a red check is opened for.
      const totals = facts.facts.join(" · ") || `${kind}${item.truncated ? " · output truncated" : ""}${item.exitCode !== undefined ? ` · exit ${item.exitCode}` : ""}`;
      const label = [totals, ...(facts.failed && facts.error ? [firstLine(facts.error)] : [])].join(" · ");
      tests.push({ id: `facts:${item.id}`, kind: "test", label, itemId: item.id, ...(facts.failed ? { failed: true } : {}) });
    }
    // A failed check states its own failure: its row is in the failure ink, and its words carry the totals ("1 passed
    // · 1 failed"). An Issue row for the same call only repeated it — a failing test's name sat under both rows.
    if (kind && facts.failed) continue;
    if (facts.error) issues.push({ id: `output-error:${item.id}`, kind: "error", label: firstLine(facts.error), itemId: item.id });
    // A call fails two ways: the harness reports an error, or a finished call left a nonzero exit. The row's own
    // error line (shared/tool-row) words it; without one, the outcome itself does.
    const failed = item.status === "error" || (item.exitCode !== undefined && item.exitCode !== 0);
    if (failed && !issues.some(issue => issue.itemId === item.id)) {
      issues.push({ id: `error:${item.id}`, kind: "error", label: errorLine(item.output) ?? `${item.name}${item.exitCode !== undefined ? ` · exit ${item.exitCode}` : ""}`, itemId: item.id });
    }
  }
  // The answer's and a notice's errors have no tool row to open: no itemId, so a click falls back to the turn.
  if (turn.answer?.error) issues.push({ id: `answer-error:${turn.answer.id}`, kind: "error", label: firstLine(turn.answer.error) });
  for (const notice of turn.errors) issues.push({ id: `notice:${notice.id}`, kind: "error", label: firstLine(notice.text) });
  const pending = [...turn.process, ...turn.workAfter]
    .filter((x): x is RequestItem => x.kind === "request" && x.outcome === undefined)
    .map(item => ({ id: `ask:${item.id}`, kind: "waiting" as const, label: item.request.title.split("\n")[0]?.slice(0, 140) || "Needs your answer", itemId: item.request.id }));
  if (files.length === 0 && tests.length === 0 && issues.length === 0 && pending.length === 0) return null;
  if (tests.length === 0 && issues.length === 0 && pending.length === 0 && files.length < FILE_THRESHOLD) return null;
  // A failed check outranks a long green run: the cap keeps the first six rows, so a red check late in a turn fell
  // out of the recap that exists to show it. Failures lead, each group keeps the order it ran in.
  const shownTests = [...tests.filter((t) => t.failed), ...tests.filter((t) => !t.failed)].slice(0, MAX_TESTS);
  return { files: files.slice(0, MAX_FILES), tests: shownTests, issues: issues.slice(0, MAX_ISSUES), pending: pending.slice(0, MAX_PENDING) };
}

/** The composer only has room for the newest turn's evidence; its pill lives with the other status groups there. */
export function buildComposerRecap(turns: readonly Turn[], workspace: string): ComposeRecap | null {
  const turn = turns.at(-1);
  if (!turn) return null;
  const recap = recapOf(turn, workspace);
  return recap ? { turnId: turn.id, recap } : null;
}

export function recapCounts(recap: WorkRecap): string {
  const bits: string[] = [];
  if (recap.files.length) bits.push(`${recap.files.length} ${recap.files.length === 1 ? "file" : "files"}`);
  if (recap.tests.length) bits.push(`${recap.tests.length} ${recap.tests.length === 1 ? "check" : "checks"}`);
  if (recap.issues.length) bits.push(`${recap.issues.length} ${recap.issues.length === 1 ? "issue" : "issues"}`);
  if (recap.pending.length) bits.push(`${recap.pending.length} waiting`);
  return bits.join(" · ");
}
