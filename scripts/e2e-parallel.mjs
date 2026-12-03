// The e2e suite in parts at once, for the loops that wait on it: one Playwright run per
// shard, each with its own port (globalSetup starts a server per run), its own temp state
// root, and its own output dir, since a run clears its output dir at start and two sharing
// one would erase each other's traces. Every stream is prefixed, and the exit is non-zero
// if any shard fails. Build first (`npm run test:e2e:fast` does): every shard serves the
// same dist.
//
// How many shards, on which ports, and what each runs come from scripts/e2e-plan.mjs:
// one per three cores by default (`AWUI_E2E_SHARDS` overrides), packed from the suite on
// disk (`playwright test --list`) and the per-test seconds in `tests/e2e/shards.json`
// (`npm run e2e:shards` writes it). Playwright's own `--shard=N/M` splits by test count,
// and app.spec.ts alone holds a fifth of the suite's time, so that split always leaves one
// shard far behind. A test the table has no cost for (new, or renamed) is assumed to take
// the median. Each shard writes test-results/shard-N/report.json, the durations the next
// table is built from.
import { spawn } from "node:child_process";
import { mkdirSync, readFileSync, rmSync } from "node:fs";
import path from "node:path";
import { listTests, planShards, shardCount, shardPorts } from "./e2e-plan.mjs";

const root = path.resolve(import.meta.dirname, "..");

let costs = {};
try {
  costs = JSON.parse(readFileSync(path.join(root, "tests/e2e/shards.json"), "utf8")).costs ?? {};
} catch {
  costs = {};
}
const tests = listTests(root);
const planned = planShards({ tests, costs, count: shardCount() });
const ports = shardPorts(planned.shards.length);

// A previous run with more shards left its own report folders: the table writer reads
// every test-results/shard-N, so clear them before they could be taken for this run's.
for (let n = planned.shards.length + 1; n <= 32; n++) rmSync(path.join(root, `test-results/shard-${n}`), { recursive: true, force: true });

const children = planned.shards.map(({ args }, i) => {
  const n = i + 1;
  const port = ports[i];
  const output = `test-results/shard-${n}`;
  mkdirSync(path.join(root, output), { recursive: true });
  const child = spawn(
    process.execPath,
    ["node_modules/@playwright/test/cli.js", "test", ...args, "--reporter=list,json", `--output=${output}`],
    {
      env: {
        ...process.env,
        AWUI_E2E_PORT: port,
        // Read by the json reporter, which resolves it against the repo root.
        PLAYWRIGHT_JSON_OUTPUT_NAME: `${output}/report.json`,
      },
      stdio: ["ignore", "pipe", "pipe"],
    },
  );
  // A line at a time, tagged, so the shards read as one stream.
  const tag = `[${n}] `;
  for (const stream of [child.stdout, child.stderr]) {
    let rest = "";
    stream.setEncoding("utf8");
    stream.on("data", (chunk) => {
      const lines = (rest + chunk).split("\n");
      rest = lines.pop() ?? "";
      for (const line of lines) process.stdout.write(`${tag}${line}\n`);
    });
    stream.on("end", () => {
      if (rest) process.stdout.write(`${tag}${rest}\n`);
    });
  }
  return { n, port, child, code: null };
});

const unrecordedNote = planned.unrecorded
  ? `; ${planned.unrecorded} of ${tests.length} tests have no recorded time yet (npm run e2e:shards records them)`
  : "";
console.log(`e2e: ${tests.length} tests in ${children.length} shards, ${planned.shards.map((s) => s.seconds).join("/")} s of spec time each${unrecordedNote}`);

for (const shard of children) shard.child.on("exit", (code) => (shard.code = code ?? 1));

await Promise.all(children.map(({ child }) => new Promise((done) => child.on("close", done))));

const failed = children.filter((s) => s.code !== 0);
console.log(
  failed.length === 0
    ? `\ne2e: all ${children.length} shards passed (ports ${children.map((s) => s.port).join(", ")})`
    : `\ne2e: shard${failed.length > 1 ? "s" : ""} ${failed.map((s) => `${s.n} (port ${s.port})`).join(", ")} failed`,
);
process.exit(failed.length === 0 ? 0 : 1);
