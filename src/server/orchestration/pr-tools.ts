// The PR/CI tools' one module: every branch it touches, log it reads, and rerun it
// asks for resolves against the calling chat's own validated workspace — the repo is
// never an argument — and every piece of GitHub work runs through github.ts's bounded
// gh/git paths (its own env rules, no credential reads). Pure in the orchestrator's
// sense: the card and the watch store arrive wired, so tests can stub `gh` on PATH.
import type { WorkspaceInfo } from "../../shared/protocol.js";
import { ChatError } from "../chats/chat.js";
import { pullRequestChecksFor, pullRequestDetail, runGh, type GitHubCheck } from "../github.js";
import { checkRunId } from "../pr-watches.js";
import { redactForEgress } from "../normalizer/redact.js";

/** One ci_logs answer: head and tail with the middle named, the server's own tool-output bound. */
export const MAX_CI_LOG_CHARS = 16_000;
/** The head's share of a clipped log; the rest is the tail, which carries a runner's summary. */
const LOG_HEAD_CHARS = 4_000;

/** Head and tail of a log, joined by an explicit omission marker, then secret-scrubbed: never over the budget. */
export function clipLog(log: string, budget = MAX_CI_LOG_CHARS): string {
  if (log.length <= budget) return redactForEgress(log);
  const markerTail = ` characters of log omitted]\n`;
  const tailChars = budget - LOG_HEAD_CHARS - markerTail.length - 7;
  const head = log.slice(0, LOG_HEAD_CHARS);
  const tail = log.slice(Math.max(LOG_HEAD_CHARS, log.length - tailChars));
  const omitted = log.length - head.length - tail.length;
  const marker = `\n[awui: ${omitted}${markerTail}`;
  return redactForEgress(`${head}${marker}${tail}`);
}

/** GitHub's own re-run of one failed run, through gh's bounded path (no re-build, no merge). */
export async function rerunFailed(ws: WorkspaceInfo, runId: string): Promise<void> {
  await runGh(["run", "rerun", runId, "--failed"], ws.path);
}

/** The checks a runner reports as failed (gh's own buckets, lowercased by state). */
export function failingChecks(checks: GitHubCheck[]): GitHubCheck[] {
  return checks.filter((check) => /fail|error|cancel|timeout/i.test(check.state));
}
/**
 * Resolve the PR the arguments name: an explicit number, else the current branch's own PR.
 * The branch lookup is the one gh already performs for `pr view`; a branch with no PR
 * answers null and the caller words the refusal.
 */
export async function resolvePullRequest(ws: WorkspaceInfo, pr?: number): Promise<{ url: string; number: number; title: string; state: string; isDraft: boolean; baseRefName: string; headRefName: string; headRefOid: string } | null> {
  if (pr !== undefined) {
    const detail = await pullRequestDetail(ws, pr);
    return detail ? { ...detail, number: pr } : null;
  }
  try {
    const result = await runGh(["pr", "view", "--json", "url,title,state,isDraft,baseRefName,headRefName,headRefOid"], ws.path);
    const doc = JSON.parse(result) as Record<string, unknown>;
    const url = doc.url;
    if (typeof url !== "string" || !/^https:\/\//.test(url)) return null;
    const number = Number(/\/pull\/([0-9]+)/.exec(url)?.[1]);
    if (!Number.isInteger(number)) return null;
    return {
      url,
      number,
      title: typeof doc.title === "string" ? doc.title : "",
      state: typeof doc.state === "string" ? doc.state : "UNKNOWN",
      isDraft: doc.isDraft === true,
      baseRefName: typeof doc.baseRefName === "string" ? doc.baseRefName : "",
      headRefName: typeof doc.headRefName === "string" ? doc.headRefName : "",
      headRefOid: typeof doc.headRefOid === "string" ? doc.headRefOid : "",
    };
  } catch {
    return null;
  }
}

/** pr_read: the PR's detail plus its normalized checks, through the one bounded gh path. */
export async function readPullRequest(ws: WorkspaceInfo, pr?: number): Promise<ToolPrRead> {
  const resolved = await resolvePullRequest(ws, pr);
  if (!resolved) throw new ChatError(404, "no_pr", pr === undefined ? "The current branch has no pull request" : `No pull request #${pr}`);
  const all = await pullRequestChecksFor(ws, resolved.number);
  // A matrix repo can report thousands of checks; the failing ones come first, so a cut never hides what to fix.
  const failing = failingChecks(all);
  const failed = new Set(failing);
  const rest = all.filter((check) => !failed.has(check));
  const checks = [...failing, ...rest].slice(0, MAX_CHECKS);
  return { ...resolved, checks, ...(all.length > checks.length ? { omittedChecks: all.length - checks.length } : {}) };
}

/** The most checks one pr_read carries into a result, the event log and the browser's snapshot. */
export const MAX_CHECKS = 200;

export interface ToolPrRead {
  url: string;
  number: number;
  title: string;
  state: string;
  isDraft: boolean;
  baseRefName: string;
  headRefName: string;
  headRefOid: string;
  checks: GitHubCheck[];
  /** How many more checks the PR reports than `checks` carries (absent when none were cut). */
  omittedChecks?: number;
}

/** The lines a model reads for pr_read: one fact per line, checks flagged. */
export function prReadText(read: ToolPrRead): string {
  const lines = [
    `#${read.number} ${read.title}${read.isDraft ? " (draft)" : ""}`,
    `${read.state} · ${read.headRefName} → ${read.baseRefName}`,
    read.url,
  ];
  if (read.checks.length === 0) lines.push("No checks reported.");
  else for (const check of read.checks) lines.push(`${check.name}: ${check.state}`);
  if (read.omittedChecks) lines.push(`(${read.omittedChecks} more checks not shown)`);
  return lines.join("\n");
}

/** The failing run's log: the check's own link names the run; null check or no run says so. */
export async function failingLog(ws: WorkspaceInfo, check: GitHubCheck | null): Promise<string> {
  if (!check) return "This PR has no reported failing checks right now.";
  const runId = checkRunId(check.link);
  if (runId === null) return `The failing check "${check.name}" has no downloadable run log; inspect its checks locally.`;
  // The tail carries a runner's own summary; the clip keeps its head too, up to the bound.
  return clipLog(await runGh(["run", "view", runId, "--log-failed"], ws.path));
}

/** The chat-side type of a watch row, bounded to what the tool answers. */
export interface PrWatchSummary {
  url: string;
  title: string;
  state: string;
  isDraft: boolean;
  deliveredCount: number;
}

export function watchSummary(watch: { url: string; title: string; lastSnapshot: { state: string; isDraft: boolean }; deliveredCount: number }): PrWatchSummary {
  return { url: watch.url, title: watch.title, state: watch.lastSnapshot.state, isDraft: watch.lastSnapshot.isDraft, deliveredCount: watch.deliveredCount };
}

