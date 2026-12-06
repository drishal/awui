// Vitest global setup: generate the route table, clear the case-coverage log,
// and build the TypeScript server once under the same lock e2e uses. A run
// against an existing base URL does not need a build.
import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import path from "node:path";

const root = path.resolve(import.meta.dirname, "../..");

export async function setup() {
  execFileSync(process.execPath, [path.join(root, "scripts/contract/routes.mjs")], { cwd: root, stdio: "inherit" });
  const coverage = process.env.AWUI_CONTRACT_COVERAGE;
  if (coverage) writeFileSync(coverage, "");
  if (process.env.AWUI_CONTRACT_TARGET === "rust" || process.env.AWUI_CONTRACT_BASE_URL) return;
  if (!process.env.AWUI_CONTRACT_SKIP_BUILD) {
    execFileSync("flock", ["/tmp/awui-e2e.lock", "npm", "run", "build"], { cwd: root, stdio: "inherit" });
  }
}
