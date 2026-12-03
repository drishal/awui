// How the e2e suite is cut into shards, shared by the runner (e2e-parallel.mjs) and the
// table writer (e2e-shards.mjs), so both apply one set of rules.
//
// Every run first asks Playwright for the suite as it is on disk (`--list`, about two
// seconds), so each test's file and line are exact. tests/e2e/shards.json records what
// each test cost on the last run, by file and title rather than by line: a test that
// only moved keeps its cost, and a new or renamed one is assumed to take the suite's
// median. Packing is longest first, each package onto the shard that is cheapest so far.
// A stale table therefore costs a little balance, never a test.
import { spawnSync } from "node:child_process";
import { availableParallelism } from "node:os";
import path from "node:path";

// The specs on one shard share one server and one state folder, so a chat a test leaves
// waiting on an approval is still "needs you" for the pages that follow: its sidebar
// keeps a Running row and it puts a notice on screen. A file that leaves such a chat
// travels whole, and never shares a shard with a file that asserts on the whole list.
export const LEAVES_WAITING_CHAT = ["context-panel.spec.ts", "sidebar-filter.spec.ts"];
export const ASSERTS_WHOLE_LIST = ["sidebar-filter.spec.ts", "toasts-and-swipes.spec.ts"];
const PINNED = new Set([...LEAVES_WAITING_CHAT, ...ASSERTS_WHOLE_LIST]);

/** What a test with no recorded cost is assumed to take: about the suite's median. */
export const ESTIMATED_TEST_SECONDS = 4;

/** A test's key in the cost table: its file, then its describe blocks and title. */
export const keyOf = (test) => [test.file, ...test.titlePath].join(" › ");

/**
 * Every test in a Playwright JSON report (a run's, or `--list`'s), at any depth: its file,
 * declaration line, title path (describe blocks, then the title) and, from a run, the
 * seconds its last attempt took.
 */
export function testsOfReport(report) {
  const out = [];
  const walk = (suite, titles) => {
    for (const spec of suite.specs ?? []) {
      for (const test of spec.tests ?? []) {
        const result = test.results?.at(-1);
        out.push({ file: spec.file, line: spec.line, titlePath: [...titles, spec.title], seconds: result ? result.duration / 1000 : undefined });
      }
    }
    for (const child of suite.suites ?? []) walk(child, [...titles, child.title]);
  };
  // The top suites are the files themselves; their title is the file name, not a describe block.
  for (const suite of report.suites ?? []) walk(suite, []);
  return out;
}

/** The suite as it is on disk now, from Playwright itself (no server, no browser). */
export function listTests(root) {
  const run = spawnSync(process.execPath, [path.join(root, "node_modules/@playwright/test/cli.js"), "test", "--list", "--reporter=json"], {
    cwd: root,
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
  });
  if (run.status !== 0) throw new Error(`playwright test --list failed:\n${run.stderr || run.stdout}`);
  const report = JSON.parse(run.stdout);
  if (report.errors?.length) throw new Error(`playwright test --list: ${report.errors.map((e) => e.message).join("\n")}`);
  return testsOfReport(report);
}

/**
 * How many shards run at once: `AWUI_E2E_SHARDS`, else one per four cores, from 3 to 10.
 * A shard is a server, a browser and the test runner; measured on 36 threads, 8 shards ran
 * each test about 10 % slower than alone and 12 ran them 45 % slower, which is where motion
 * and timing assertions start to miss frames. Fewer than three cannot keep the files that
 * must stay apart apart.
 */
export function shardCount(env = process.env, cores = availableParallelism()) {
  const asked = Number.parseInt(env.AWUI_E2E_SHARDS ?? "", 10);
  if (Number.isFinite(asked) && asked > 0) return Math.min(Math.max(asked, 3), 32);
  return Math.max(3, Math.min(10, Math.floor(cores / 4)));
}

/**
 * Each shard's port, twenty apart from `AWUI_E2E_PORT_BASE` (4801). A spec that starts a
 * server of its own takes its shard's port plus an offset (team.spec.ts +10, all-work.spec.ts
 * +14), so the gap must stay wider than the largest offset: at ten apart, a shard's Team
 * server took the next shard's port. `AWUI_E2E_PORT_A`…`D` still name the first four outright.
 */
export const PORT_STRIDE = 20;
export function shardPorts(count, env = process.env) {
  const base = Number.parseInt(env.AWUI_E2E_PORT_BASE ?? "", 10) || 4801;
  return Array.from({ length: count }, (_, i) => env[`AWUI_E2E_PORT_${"ABCD"[i] ?? "_"}`] || String(base + PORT_STRIDE * i));
}

/**
 * The Playwright arguments for each of `count` shards, from the tests on disk (`listTests`)
 * and the recorded seconds by key (`keyOf`).
 *
 * A file travels whole: its tests run in their own order on one server, as they were
 * written (opencode-agents.spec.ts reads a state file an earlier test of its own left).
 * Only a file too big for one shard (more than half a shard's share, app.spec.ts in
 * practice) is cut into its test lines, each onto whichever shard is cheapest; tests
 * declared on one line (a loop, a table) still travel together, since a line filter
 * selects them all. A pinned file is never cut. Returns the shards (`seconds`, `args`)
 * and how many tests had no recorded cost.
 */
export function planShards({ tests, costs = {}, count }) {
  let unrecorded = 0;
  const secondsOf = (test) => {
    const recorded = costs[keyOf(test)];
    if (typeof recorded === "number") return recorded;
    unrecorded++;
    return ESTIMATED_TEST_SECONDS;
  };
  const byFile = new Map();
  for (const test of tests) {
    const file = byFile.get(test.file) ?? { seconds: 0, lines: new Map() };
    const seconds = secondsOf(test);
    file.seconds += seconds;
    file.lines.set(test.line, (file.lines.get(test.line) ?? 0) + seconds);
    byFile.set(test.file, file);
  }
  const total = [...byFile.values()].reduce((sum, file) => sum + file.seconds, 0);
  const tooBig = total / count / 2;
  const packages = [];
  for (const [name, file] of byFile) {
    if (PINNED.has(name) || file.seconds <= tooBig) packages.push({ arg: `tests/e2e/${name}`, file: name, seconds: file.seconds });
    else for (const [line, seconds] of file.lines) packages.push({ arg: `tests/e2e/${name}:${line}`, file: name, seconds });
  }

  const bins = Array.from({ length: count }, () => ({ seconds: 0, args: [], files: new Set() }));
  // Keep-apart: a file that asserts on the whole list never lands beside one that leaves a waiting chat.
  const apart = (file, bin) =>
    !(
      (ASSERTS_WHOLE_LIST.includes(file) && LEAVES_WAITING_CHAT.some((other) => other !== file && bin.files.has(other))) ||
      (LEAVES_WAITING_CHAT.includes(file) && ASSERTS_WHOLE_LIST.some((other) => other !== file && bin.files.has(other)))
    );
  const order = packages.sort((a, b) => b.seconds - a.seconds || (a.arg < b.arg ? -1 : 1));
  for (const pack of order) {
    const open = bins.filter((bin) => apart(pack.file, bin));
    if (open.length === 0) throw new Error(`no shard left for ${pack.file}: too many files must stay apart for ${count} shards`);
    const bin = open.reduce((lowest, b) => (b.seconds < lowest.seconds ? b : lowest), open[0]);
    bin.args.push(pack.arg);
    bin.files.add(pack.file);
    bin.seconds += pack.seconds;
  }
  return {
    unrecorded,
    shards: bins.filter((bin) => bin.args.length > 0).map((bin) => ({ seconds: Math.round(bin.seconds), args: bin.args.sort() })),
  };
}
