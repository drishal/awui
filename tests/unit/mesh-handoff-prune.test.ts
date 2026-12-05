// Mesh handoff pruning (P3 §2): the sweep over what finished handoffs leave on
// this machine, against real git in temp repos. A handoff's worktree is made the
// way `handoff.finish` makes it — a ref at the repo's HEAD plus a detached
// worktree under .awui — so what is under test is the real check, not a stub:
// a clean expired tree goes with its ref, a tree holding any work (dirty,
// untracked, or committed past the ref) stays with the reason, a tree deleted
// by hand is pruned idempotently, the per-peer cap refuses with what to do,
// `keep_days: 0` prunes at the next sweep, the timer can be off, and a dry run
// changes nothing at all. The records file is deliberately tolerant, so a torn
// or forged one is tested too.
import { randomBytes } from "node:crypto";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { afterAll, describe, expect, it } from "vitest";
import { git } from "../../src/server/git.js";
import { EXIT_OK, EXIT_USAGE, runPeerCli, type PeerCliIo } from "../../src/server/mesh/cli.js";
import { HandoffWorker } from "../../src/server/mesh/handoff-worker.js";
import { HandoffRecords, handoffPruneDue, pruneHandoffs, type HandoffRecord } from "../../src/server/mesh/handoff-prune.js";
import { resolvePolicies } from "../../src/server/mesh/policy.js";
import { MeshErrorCode, MeshRpcError } from "../../src/server/mesh/rpc.js";
import type { MeshConfig } from "../../src/server/user-config.js";

const HOME = tmpdir();
const fixtures: string[] = [];
afterAll(async () => {
  await Promise.all(fixtures.map((dir) => rm(dir, { recursive: true, force: true })));
});

const remember = async (dir: string): Promise<string> => {
  fixtures.push(dir);
  return dir;
};

const scratch = async (prefix: string): Promise<string> => remember(await mkdtemp(path.join(HOME, prefix)));

/** One git repo with a base commit, at its own scratch folder. */
async function makeRepo(prefix: string): Promise<string> {
  return makeRepoIn(await scratch(prefix));
}

/** The same repo inside a folder the caller already made (a policy root). */
async function makeRepoIn(dir: string): Promise<string> {
  await mkdir(dir, { recursive: true });
  await git(["init", "-q", dir]);
  await git(["config", "user.email", "t@awui"], { cwd: dir });
  await git(["config", "user.name", "awui test"], { cwd: dir });
  await writeFile(path.join(dir, "base.txt"), "base\n");
  await git(["add", "-A"], { cwd: dir });
  await git(["commit", "-qm", "base"], { cwd: dir });
  return dir;
}

const exists = (at: string): Promise<boolean> =>
  readFile(at).then(
    () => true,
    () => false,
  );

interface Landed {
  record: HandoffRecord;
  ref: string;
  commit: string;
  worktree: string;
}

/** One handoff as `finish` leaves it: the ref on HEAD, the detached worktree under .awui, a record. */
async function landed(repo: string, opts: { peer?: string; ageMs?: number } = {}): Promise<Landed> {
  const id = `ho_${randomBytes(8).toString("hex")}`;
  const commit = (await git(["rev-parse", "HEAD"], { cwd: repo })).trim();
  const ref = `refs/awui/handoff/${id}`;
  await git(["update-ref", ref, commit], { cwd: repo });
  const worktree = path.join(repo, ".awui", `handoff-${id}`);
  await mkdir(path.dirname(worktree), { recursive: true, mode: 0o700 });
  await git(["worktree", "add", worktree, ref, "--detach"], { cwd: repo });
  const record: HandoffRecord = { id, peer: opts.peer ?? "node-1", repo, worktree, ref, createdAt: Date.now() - (opts.ageMs ?? 0) };
  return { record, ref, commit, worktree };
}

const DAY = 86_400_000;
const KEEP = 7 * DAY;

describe("the handoff sweep", () => {
  it("removes a clean expired handoff with its ref, its admin entry, and its record", async () => {
    const repo = await makeRepo("prune-repo-");
    const stateDir = await scratch("prune-state-");
    const made = await landed(repo, { ageMs: 8 * DAY });
    const records = HandoffRecords(path.join(stateDir, "handoffs.json"));
    await records.add(made.record);

    const result = await pruneHandoffs({ records, keepMs: KEEP });

    expect(result.removed.map((r) => r.id)).toEqual([made.record.id]);
    expect(result.kept).toEqual([]);
    expect(await exists(path.join(made.worktree, "base.txt"))).toBe(false);
    await expect(git(["rev-parse", "--verify", made.ref], { cwd: repo })).rejects.toThrow();
    expect(await git(["worktree", "list", "--porcelain"], { cwd: repo })).not.toContain(made.worktree);
    expect(await records.list()).toEqual([]);
    // A second sweep finds nothing to do: the removal is idempotent.
    expect((await pruneHandoffs({ records, keepMs: KEEP })).removed).toEqual([]);
  });

  it("keeps a dirty tree, an untracked file, a new commit, and a young tree, each with its reason", async () => {
    const repo = await makeRepo("prune-keep-");
    const stateDir = await scratch("prune-state-");
    const records = HandoffRecords(path.join(stateDir, "handoffs.json"));

    const dirty = await landed(repo, { ageMs: 8 * DAY });
    await writeFile(path.join(dirty.worktree, "base.txt"), "changed on the peer\n");
    const untracked = await landed(repo, { ageMs: 8 * DAY });
    await writeFile(path.join(untracked.worktree, "new.txt"), "work in progress\n");
    const ahead = await landed(repo, { ageMs: 8 * DAY });
    await git(["config", "user.email", "peer@awui"], { cwd: ahead.worktree });
    await git(["config", "user.name", "peer"], { cwd: ahead.worktree });
    await writeFile(path.join(ahead.worktree, "done.txt"), "finished\n");
    await git(["add", "-A"], { cwd: ahead.worktree });
    await git(["commit", "-qm", "peer work"], { cwd: ahead.worktree });
    const young = await landed(repo, { ageMs: DAY });
    for (const made of [dirty, untracked, ahead, young]) await records.add(made.record);

    const result = await pruneHandoffs({ records, keepMs: KEEP });

    expect(result.removed).toEqual([]);
    const reasonOf = (record: HandoffRecord): string | undefined => result.kept.find((entry) => entry.record.id === record.id)?.reason;
    expect(reasonOf(dirty.record)).toBe("dirty");
    expect(reasonOf(untracked.record)).toBe("dirty");
    expect(reasonOf(ahead.record)).toBe("ahead");
    expect(reasonOf(young.record)).toBe("young");
    // Nothing holding work was touched, and every record is still there for the next sweep.
    for (const made of [dirty, untracked, ahead, young]) expect(await exists(path.join(made.worktree, "base.txt"))).toBe(true);
    expect((await records.list()).length).toBe(4);
  });

  it("prunes a worktree deleted by hand idempotently: its ref and record go, and a second sweep is quiet", async () => {
    const repo = await makeRepo("prune-gone-");
    const stateDir = await scratch("prune-state-");
    const made = await landed(repo, { ageMs: 8 * DAY });
    const records = HandoffRecords(path.join(stateDir, "handoffs.json"));
    await records.add(made.record);
    await rm(made.worktree, { recursive: true, force: true });

    const first = await pruneHandoffs({ records, keepMs: KEEP });
    expect(first.forgotten.map((r) => r.id)).toEqual([made.record.id]);
    expect(first.removed).toEqual([]);
    await expect(git(["rev-parse", "--verify", made.ref], { cwd: repo })).rejects.toThrow();
    expect(await records.list()).toEqual([]);
    expect(await git(["worktree", "list", "--porcelain"], { cwd: repo })).not.toContain(made.worktree);

    const second = await pruneHandoffs({ records, keepMs: KEEP });
    expect(second.removed).toEqual([]);
    expect(second.kept).toEqual([]);
    expect(second.forgotten).toEqual([]);
  });

  it("keeps a tree at the cap when the sweep cannot free it, and frees it when the tree is clean and expired", async () => {
    const root = await scratch("prune-cap-");
    // The repo is inside the policy's one root: a handoff may only land in a
    // repo whose toplevel sits in the roots it may write.
    const repo = await makeRepoIn(root);
    const stateDir = await scratch("prune-state-");
    const peer = "node-cap";
    const config: MeshConfig = { handoff: { max_per_peer: 1, keep_days: 7 } };
    const worker = new HandoffWorker({ stateDir, home: HOME, config: () => config });
    const policy = resolvePolicies({ hander: { caps: ["discover", "task.run", "fs.read", "fs.write"], roots: [root] } }).get("hander")!;
    const records = HandoffRecords(path.join(stateDir, "mesh", "handoffs.json"));
    const begin = (): Promise<unknown> => worker.begin(policy, peer, { repoCwd: repo, size: 1, sha256: "a".repeat(64) });
    try {
      // At the cap with a dirty tree: the sweep runs, keeps it, and the handoff is refused.
      const held = await landed(repo, { peer, ageMs: 8 * DAY });
      await writeFile(path.join(held.worktree, "base.txt"), "peer work in progress\n");
      await records.add(held.record);
      const refused = await begin().then(
        () => {
          throw new Error("expected the handoff at the cap to be refused");
        },
        (error: unknown) => {
          expect(error).toBeInstanceOf(MeshRpcError);
          return error as MeshRpcError;
        },
      );
      expect(refused.code).toBe(MeshErrorCode.denied);
      expect(refused.message).toMatch(/max_per_peer is 1/);
      expect(refused.message).toMatch(/awui peer prune/);
      expect(await exists(path.join(held.worktree, "base.txt"))).toBe(true);

      // At the cap with a clean expired tree: the sweep frees it and the handoff is accepted.
      await rm(path.join(held.worktree, "base.txt"), { force: true });
      await rm(held.worktree, { recursive: true, force: true });
      await records.remove(held.record.id);
      const clean = await landed(repo, { peer, ageMs: 8 * DAY });
      await records.add(clean.record);
      await expect(begin()).resolves.toMatchObject({ uploadId: expect.stringMatching(/^ho_/) });
      expect(await exists(path.join(clean.worktree, "base.txt"))).toBe(false);
      expect(await records.list()).toEqual([]);
    } finally {
      worker.dispose();
    }
  });

  it("prunes at the next sweep with keep_days 0 and keeps a fresh tree when the window is a week", async () => {
    const repo = await makeRepo("prune-ttl-");
    const stateDir = await scratch("prune-state-");
    const records = HandoffRecords(path.join(stateDir, "handoffs.json"));
    const fresh = await landed(repo);
    await records.add(fresh.record);
    expect((await pruneHandoffs({ records, keepMs: KEEP })).kept[0]).toMatchObject({ reason: "young" });
    expect((await pruneHandoffs({ records, keepMs: 0 })).removed.map((r) => r.id)).toEqual([fresh.record.id]);
  });

  it("changes nothing on a dry run, and lists what would go", async () => {
    const repo = await makeRepo("prune-dry-");
    const stateDir = await scratch("prune-state-");
    const made = await landed(repo, { ageMs: 8 * DAY });
    const records = HandoffRecords(path.join(stateDir, "handoffs.json"));
    await records.add(made.record);

    const result = await pruneHandoffs({ records, keepMs: KEEP, dryRun: true });

    expect(result.dryRun).toBe(true);
    expect(result.removed.map((r) => r.id)).toEqual([made.record.id]);
    expect(await exists(path.join(made.worktree, "base.txt"))).toBe(true);
    expect((await git(["rev-parse", "--verify", made.ref], { cwd: repo })).trim()).toBe(made.commit);
    expect((await records.list()).length).toBe(1);
  });

  it("runs the periodic sweep only inside its own window, and never when sweep_minutes is 0", () => {
    expect(handoffPruneDue(0, 59_999, 1)).toBe(false);
    expect(handoffPruneDue(0, 60_000, 1)).toBe(true);
    expect(handoffPruneDue(1_000, 1_000 + 60 * 60_000 - 1, 60)).toBe(false);
    expect(handoffPruneDue(1_000, 1_000 + 60 * 60_000, 60)).toBe(true);
    // 0 turns the timer off, however long the process has been up.
    expect(handoffPruneDue(0, 10 ** 12, 0)).toBe(false);
  });
});

describe("the handoff records", () => {
  it("tolerates a torn file and drops a record that names a worktree the sweep must not touch", async () => {
    const dir = await scratch("prune-records-");
    const file = path.join(dir, "handoffs.json");
    const records = HandoffRecords(file);
    expect(await records.list()).toEqual([]);
    await writeFile(file, "not json at all\n");
    expect(await records.list()).toEqual([]);

    const repo = await makeRepo("prune-records-repo-");
    const good = await landed(repo, { ageMs: 8 * DAY });
    await records.add(good.record);
    // A hand-edited file naming a directory outside the repo: dropped on read,
    // so the sweep can never be pointed at somebody else's folder.
    await writeFile(
      file,
      `${JSON.stringify({
        v: 1,
        handoffs: [
          { ...good.record },
          { ...good.record, id: "ho_ffffffffffffffff", worktree: path.join(HOME, "elsewhere"), ref: "refs/awui/handoff/ho_ffffffffffffffff" },
          { ...good.record, id: "hoeeeeeeeeeeeeeeee", ref: "refs/heads/main" },
        ],
      })}\n`,
    );
    expect((await records.list()).map((r) => r.id)).toEqual([good.record.id]);
  });
});

describe("awui peer prune", () => {
  /** The CLI with its own config and state folders, so the developer's awui is never touched. */
  async function cli(env: NodeJS.ProcessEnv = {}) {
    const configDir = await scratch("prune-cli-cfg-");
    const stateDir = await scratch("prune-cli-state-");
    const out: string[] = [];
    const err: string[] = [];
    const io: PeerCliIo = { env: { AWUI_CONFIG_DIR: configDir, AWUI_STATE_DIR: stateDir, AWUI_MESH: "", ...env }, out: (line) => out.push(line), err: (line) => err.push(line) };
    return { io, out, err, stateDir, configDir };
  }

  it("lists what would go on --dry-run, removes it on the real run, and names a stale pin without deleting it", async () => {
    const c = await cli();
    const repo = await makeRepo("prune-cli-repo-");
    const records = HandoffRecords(path.join(c.stateDir, "mesh", "handoffs.json"));
    const made = await landed(repo, { ageMs: 8 * DAY });
    await records.add(made.record);
    // A pin for a peer neither config.yml nor peers.json names, older than keep_days:
    // listed for a person, because a pin is a trust record the sweep never drops.
    await mkdir(path.join(c.stateDir, "mesh"), { recursive: true });
    await writeFile(
      path.join(c.stateDir, "mesh", "pins.json"),
      `${JSON.stringify({ v: 1, outbound: { "ghost-box": { publicKey: randomBytes(32).toString("base64url"), nodeId: "n", pinnedAt: 0 } }, inbound: {}, pending: {} })}\n`,
    );

    expect(await runPeerCli(["prune", "--dry-run"], c.io)).toBe(EXIT_OK);
    const dry = c.out.join("\n");
    expect(dry).toContain(`would remove ${made.worktree}`);
    expect(dry).toContain('stale pin "ghost-box"');
    expect(dry).toContain("awui peer remove ghost-box");
    expect(await exists(path.join(made.worktree, "base.txt"))).toBe(true);
    expect((await git(["rev-parse", "--verify", made.ref], { cwd: repo })).trim()).toBe(made.commit);

    const real = await cli({ AWUI_CONFIG_DIR: c.configDir, AWUI_STATE_DIR: c.stateDir });
    expect(await runPeerCli(["prune"], real.io)).toBe(EXIT_OK);
    expect(real.out.join("\n")).toContain(`removed ${made.worktree}`);
    expect(await exists(path.join(made.worktree, "base.txt"))).toBe(false);
    await expect(git(["rev-parse", "--verify", made.ref], { cwd: repo })).rejects.toThrow();
    // The pin survives both runs: only a person's `awui peer remove` drops it.
    const pins = JSON.parse(await readFile(path.join(c.stateDir, "mesh", "pins.json"), "utf8")) as { outbound: Record<string, unknown> };
    expect(Object.keys(pins.outbound)).toEqual(["ghost-box"]);
  });

  it("refuses an unknown option and a stray word with the usage, exit 2", async () => {
    for (const args of [["prune", "--nope"], ["prune", "lab"], ["prune", "--dry-run", "lab"]]) {
      const c = await cli();
      expect(await runPeerCli(args, c.io), JSON.stringify(args)).toBe(EXIT_USAGE);
      expect(c.err.join("\n")).toContain("Usage");
    }
  });
});
