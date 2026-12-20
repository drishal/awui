import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { afterEach, describe, expect, it } from "vitest";

const helper = path.resolve("tests/fixtures/helper-codex-lock.mjs");
const scratch: string[] = [];
afterEach(() => { for (const dir of scratch.splice(0)) rmSync(dir, { recursive: true, force: true }); });

// A parent's death can re-parent its child to the arenas service manager, not pid 1. Both styles must
// release the actual OS advisory lock rather than wait on a parent named by a particular id.
const printer = `const { spawn, spawnSync } = require("node:child_process");
const child = spawn(process.execPath,[process.argv[1],"hold",process.argv[2]],{stdio:["pipe","ignore","ignore"]});
for (let attempt=0;attempt<100;attempt++) {
  spawnSync(process.execPath,[process.argv[1],"held",process.argv[2]],{stdio:"ignore"});
  console.log(child.pid); process.exit(0);
}`;

describe.skipIf(process.platform !== "linux")("the fake writer-lock holder", () => {
  for (const detached of [false, true]) it(`releases its lock after the owner exits (detached=${detached})`, async () => {
    const dir = mkdtempSync(path.join(tmpdir(), "awui-owner-lock-"));
    scratch.push(dir);
    const lock = path.join(dir,"owner.lock");
    
    const owner = spawn(process.execPath, ["-e", printer, helper, lock], { detached, stdio: ["ignore", "pipe", "inherit"] });
    let output = "";
    owner.stdout.setEncoding("utf8").on("data", (chunk) => { output += chunk; });
    await new Promise<void>((resolve, reject) => {
      owner.once("error", reject);
      owner.once("exit", (code) => { if (code === 0) resolve(); else reject(new Error(`owner exited `)); });
    });
    const childPid = Number(output.trim());
    expect(childPid).toBeGreaterThan(1);
    spawnSync("pidwait", ["-p", String(childPid)], { timeout: 5000, stdio: "inherit" });
    expect(spawnSync("flock", ["-n","-x",lock,"true"], { timeout: 5000, stdio: "inherit" }).status).toBe(0);
  });
});
