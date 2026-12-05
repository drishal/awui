// Mesh handoff records and their sweep (P3 §2): a finished handoff lands as a
// detached worktree at <repo>/.awui/handoff-<id> plus the ref it came from, and
// until this module nothing removed them — every handoff a peer sent left a
// checkout behind for good. This file is the one bookkeeping record of what
// landed (a small JSON file in the state folder) and the sweep that prunes it.
// A worktree goes only when it is older than `keep_days`, its
// `git status --porcelain` is empty (untracked files included), and its HEAD is
// still the handoff ref's commit. Anything else is kept and reported with the
// reason: a tree that holds work is never deleted. Removal is
// `git worktree remove` without --force, then the ref, then
// `git worktree prune`; a worktree someone deleted by hand is pruned
// idempotently. Every git call is handoff.ts's meshGit: argv only, no hooks, no
// prompts, no network protocol.
import { promises as fs } from "node:fs";
import { randomBytes } from "node:crypto";
import path from "node:path";
import { meshGit } from "./handoff.js";

/** How many records the file holds: one per handoff, well past the per-peer cap, so a written record is never the oldest to go. */
export const MAX_HANDOFF_RECORDS = 4096;
/** The handoff ref's shape, the only ref a record may name. */
const HANDOFF_REF_RE = /^refs\/awui\/handoff\/[0-9a-z_-]{1,64}$/;

/**
 * One handoff this machine received: enough to find the worktree later and to
 * count what a peer is holding here. `peer` is the node id the link
 * authenticated, which is the identity a pin and a policy also use.
 */
export interface HandoffRecord {
  /** The handoff id, the same id the ref and the worktree carry. */
  id: string;
  /** The node id of the peer whose work landed here. */
  peer: string;
  /** The repo's toplevel: where the ref and the worktree's admin entry live. */
  repo: string;
  worktree: string;
  /** The ref the worktree's HEAD started at: refs/awui/handoff/<id>. */
  ref: string;
  /** When the handoff landed (epoch milliseconds). */
  createdAt: number;
}

export interface HandoffRecords {
  list(): Promise<HandoffRecord[]>;
  add(record: HandoffRecord): Promise<void>;
  remove(id: string): Promise<void>;
}

type Log = (message: string) => void;

/** Whether a path exists, without caring what it is. */
async function exists(at: string): Promise<boolean> {
  return fs.stat(at).then(
    () => true,
    () => false,
  );
}

/**
 * A record is only usable when its ref, worktree, and repo agree on how a
 * handoff is placed. A hand-edited or foreign file must not be able to point
 * the sweep at a ref it did not create or a directory outside a repo.
 */
function valid(record: HandoffRecord): boolean {
  if (typeof record.id !== "string" || !/^[0-9a-z_-]{1,64}$/.test(record.id)) return false;
  if (typeof record.peer !== "string" || record.peer === "") return false;
  if (typeof record.repo !== "string" || !path.isAbsolute(record.repo)) return false;
  if (record.ref !== `refs/awui/handoff/${record.id}` || !HANDOFF_REF_RE.test(record.ref)) return false;
  if (typeof record.worktree !== "string" || record.worktree !== path.join(record.repo, ".awui", `handoff-${record.id}`)) return false;
  return typeof record.createdAt === "number" && Number.isFinite(record.createdAt) && record.createdAt >= 0;
}

/**
 * The records of one state folder's `mesh/handoffs.json`. Writes are whole and
 * atomic (temp file created `wx`, mode 0600, then renamed), one at a time, and
 * reads are tolerant: a torn or foreign line is dropped with a log line and the
 * sweep carries on. Bookkeeping never blocks a handoff and never deletes work
 * on a bad guess — only a record that names exactly what `finish` created is
 * used.
 */
export function HandoffRecords(file: string, log: Log = () => undefined): HandoffRecords {
  /** One pending write; the next mutation queues behind it. */
  let chain: Promise<unknown> = Promise.resolve();

  const read = async (): Promise<HandoffRecord[]> => {
    let text: string;
    try {
      text = await fs.readFile(file, "utf8");
    } catch (error) {
      // Missing is empty. Anything else is reported and treated as empty too:
      // an unreadable bookkeeping file must not stop a handoff landing.
      if ((error as NodeJS.ErrnoException).code !== "ENOENT") log(`mesh handoff: ${file} could not be read: ${(error as Error).message}`);
      return [];
    }
    let parsed: unknown;
    try {
      parsed = JSON.parse(text);
    } catch {
      log(`mesh handoff: ${file} is not valid JSON; treating it as empty`);
      return [];
    }
    if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) return [];
    const record = parsed as Record<string, unknown>;
    if (record.v !== 1 || !Array.isArray(record.handoffs)) return [];
    const out: HandoffRecord[] = [];
    let dropped = 0;
    for (const entry of record.handoffs) {
      const candidate = entry as HandoffRecord;
      if (typeof entry !== "object" || entry === null || !valid(candidate)) {
        dropped++;
        continue;
      }
      out.push({ id: candidate.id, peer: candidate.peer, repo: candidate.repo, worktree: candidate.worktree, ref: candidate.ref, createdAt: candidate.createdAt });
    }
    if (dropped > 0) log(`mesh handoff: dropped ${dropped} unreadable handoff record(s) from ${file}`);
    return out;
  };

  const write = async (records: HandoffRecord[]): Promise<void> => {
    const dir = path.dirname(file);
    await fs.mkdir(dir, { recursive: true, mode: 0o700 });
    if (process.platform !== "win32") await fs.chmod(dir, 0o700);
    const tmp = `${file}.${process.pid}.${randomBytes(4).toString("hex")}.tmp`;
    await fs.writeFile(tmp, `${JSON.stringify({ v: 1, handoffs: records })}\n`, { flag: "wx", mode: 0o600 });
    await fs.rename(tmp, file);
  };

  const mutate = (change: (records: HandoffRecord[]) => HandoffRecord[]): Promise<void> => {
    const run = async (): Promise<void> => {
      const next = change(await read());
      // Bounded on write: the newest handoffs are the ones a person may still be working on.
      const bounded = next.length > MAX_HANDOFF_RECORDS ? next.slice(next.length - MAX_HANDOFF_RECORDS) : next;
      await write(bounded);
    };
    const queued = chain.then(run, run);
    chain = queued.catch(() => undefined);
    return queued;
  };

  return {
    list: read,
    add(record: HandoffRecord): Promise<void> {
      if (!valid(record)) return Promise.reject(new Error("a handoff record must name a refs/awui/handoff/<id> ref and the worktree under <repo>/.awui"));
      return mutate((records) => [...records.filter((entry) => entry.id !== record.id), record]);
    },
    remove(id: string): Promise<void> {
      return mutate((records) => records.filter((entry) => entry.id !== id));
    },
  };
}

/** Why a worktree was kept: the sweep's own vocabulary, so every surface says the same thing. */
export type KeptReason = "young" | "dirty" | "ahead" | "ref-missing" | "refused";

export interface PruneKept {
  record: HandoffRecord;
  reason: KeptReason;
  /** One plain sentence for a person: what the sweep saw. */
  detail: string;
}

export interface PruneResult {
  /** Worktrees this sweep removed (or, in a dry run, would remove). */
  removed: HandoffRecord[];
  /** Worktrees it kept, each with the reason. */
  kept: PruneKept[];
  /** Records dropped because their repo or worktree was already gone: nothing was deleted. */
  forgotten: HandoffRecord[];
  dryRun: boolean;
}

export interface PruneOpts {
  records: HandoffRecords;
  /** Epoch milliseconds, injected so a test's expiry is exact. */
  clock?: () => number;
  /** How long a handoff is kept (0 prunes at the next sweep): the caller resolves `keep_days`, so a missing value cannot prune everything. */
  keepMs: number;
  /** Only this repo: the begin cap sweeps the one repo its refusal is about. */
  repo?: string;
  /** Report what would go and what is kept, and change nothing at all. */
  dryRun?: boolean;
  log?: Log;
}

/**
 * Whether the periodic sweep is due. Pure, so the worker's timer and its test
 * read one rule: `sweep_minutes: 0` turns the periodic sweep off, and the
 * first window is counted from the last sweep (or the worker's start).
 */
export function handoffPruneDue(lastAt: number, now: number, sweepMinutes: number): boolean {
  if (!(sweepMinutes > 0)) return false;
  return now - lastAt >= sweepMinutes * 60_000;
}

/** How many live handoff worktrees one peer holds in one repo, for the begin cap. */
export async function countHandoffWorktrees(records: HandoffRecords, filter: { peer: string; repo: string }): Promise<number> {
  let count = 0;
  for (const record of await records.list()) {
    if (record.peer !== filter.peer || record.repo !== filter.repo) continue;
    if (await exists(record.worktree)) count++;
  }
  return count;
}

/**
 * The sweep over every recorded handoff (or only `repo`'s). One record at a
 * time: check that it still is what `finish` created, then age, then whether
 * the tree holds anything (`git status --porcelain`, untracked files included),
 * then whether HEAD moved past the handoff ref. Only a tree that is old, clean,
 * and still at the ref is removed; every other one is kept and said why. A
 * worktree that is gone from disk costs one `git worktree prune` and its ref,
 * and its record is dropped, so a second sweep finds nothing to do.
 */
export async function pruneHandoffs(opts: PruneOpts): Promise<PruneResult> {
  const clock = opts.clock ?? (() => Date.now());
  const dryRun = opts.dryRun === true;
  const log = opts.log ?? (() => undefined);
  const result: PruneResult = { removed: [], kept: [], forgotten: [], dryRun };
  const repos = new Set<string>();

  for (const record of await opts.records.list()) {
    if (opts.repo !== undefined && record.repo !== opts.repo) continue;
    // The store only hands back a record that names exactly what `finish`
    // created (see valid above), so nothing here deletes work on a bad guess.
    if (!(await exists(record.repo))) {
      // Its repo is gone, so the ref and the admin entry went with it; the
      // record is stale bookkeeping, and dropping it deletes no work.
      if (!dryRun) await forget(opts.records, record, log);
      result.forgotten.push(record);
      continue;
    }
    repos.add(record.repo);
    if (!(await exists(record.worktree))) {
      // Someone removed the worktree by hand (or a past sweep did): the ref is
      // this handoff's own, so it goes, and the record with it — idempotent.
      if (!dryRun) {
        await dropRef(record, log);
        await forget(opts.records, record, log);
      }
      result.forgotten.push(record);
      continue;
    }
    if (clock() - record.createdAt < opts.keepMs) {
      result.kept.push({ record, reason: "young", detail: `younger than its ${Math.round(opts.keepMs / 86_400_000)} day keep window` });
      continue;
    }
    let status: string;
    try {
      status = await meshGit(["status", "--porcelain"], { cwd: record.worktree, timeoutMs: 60_000 });
    } catch (error) {
      result.kept.push({ record, reason: "refused", detail: `its worktree could not be read: ${messageOf(error)}` });
      continue;
    }
    const changes = status.split("\n").filter((line) => line.trim() !== "").length;
    if (changes > 0) {
      result.kept.push({ record, reason: "dirty", detail: `holds ${changes} uncommitted change(s), untracked files included` });
      continue;
    }
    const refCommit = (await meshGit(["rev-parse", "--verify", record.ref], { cwd: record.repo, timeoutMs: 60_000 }).catch(() => "")).trim();
    if (refCommit === "") {
      // The ref is gone but the tree is not: keep the tree, because its files
      // are still somebody's work; a person decides what happens to them.
      result.kept.push({ record, reason: "ref-missing", detail: "its handoff ref is gone, so nothing says where the work started" });
      continue;
    }
    const head = (await meshGit(["rev-parse", "--verify", "HEAD"], { cwd: record.worktree, timeoutMs: 60_000 }).catch(() => "")).trim();
    if (head === "" || head !== refCommit) {
      result.kept.push({
        record,
        reason: "ahead",
        detail: head === "" ? "its worktree has no commit to compare" : `its HEAD is ${head.slice(0, 12)}, past the handoff ref ${refCommit.slice(0, 12)}`,
      });
      continue;
    }
    if (dryRun) {
      result.removed.push(record);
      continue;
    }
    try {
      // No --force on purpose: if git still sees something in the tree (a
      // submodule, a permission), the removal fails and the tree stays.
      await meshGit(["worktree", "remove", record.worktree], { cwd: record.repo, timeoutMs: 120_000 });
    } catch (error) {
      result.kept.push({ record, reason: "refused", detail: `git refused to remove it: ${messageOf(error)}` });
      continue;
    }
    await dropRef(record, log);
    await forget(opts.records, record, log);
    result.removed.push(record);
  }

  if (!dryRun) {
    // The safety net for admin entries whose directory is gone (this sweep's
    // own hand-deleted ones included), one call per repo it looked at.
    for (const repo of repos) {
      if (!(await exists(repo))) continue;
      await meshGit(["worktree", "prune", "--expire", "now"], { cwd: repo, timeoutMs: 60_000 }).catch((error: unknown) => {
        log(`mesh handoff: "git worktree prune" failed in ${repo}: ${messageOf(error)}`);
      });
    }
  }
  return result;
}

/** Deletes one handoff ref; a failure is logged and never fails the sweep. */
async function dropRef(record: HandoffRecord, log: Log): Promise<void> {
  await meshGit(["update-ref", "-d", record.ref], { cwd: record.repo, timeoutMs: 60_000 }).catch((error: unknown) => {
    log(`mesh handoff: could not delete ${record.ref} in ${record.repo}: ${messageOf(error)}`);
  });
}

/** Drops one record; a failure is logged, because the next sweep retries it. */
async function forget(records: HandoffRecords, record: HandoffRecord, log: Log): Promise<void> {
  await records.remove(record.id).catch((error: unknown) => {
    log(`mesh handoff: could not drop the record for ${record.worktree}: ${messageOf(error)}`);
  });
}

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}
