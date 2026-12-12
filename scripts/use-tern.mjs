#!/usr/bin/env node
// `awui tern` from a checkout: the vendored Tern client (vendor/tern) under Bun
// with Solid's reactive build (--conditions=browser; the default Bun build is
// Solid's server one, where effects never run). Stands alone: no awui server
// module is imported, only the client's own entry. Needs the root node_modules
// (npm ci), Bun 1.3.14 or later, and a running awui server.
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { spawnSync } from "node:child_process";

const here = dirname(fileURLToPath(import.meta.url));
const root = dirname(here);
const entry = join(root, "vendor", "tern", "main.ts");

if (!existsSync(entry)) {
  console.error("awui tern: vendor/tern/main.ts is missing; run from an awui checkout");
  process.exit(1);
}
if (!existsSync(join(root, "node_modules", "@stencil-hq", "tern"))) {
  console.error("awui tern: the checkout has no node_modules/@stencil-hq/tern; run `npm ci` there");
  process.exit(1);
}
const bun = spawnSync("bun", ["--version"], { stdio: "ignore" });
if (bun.error || bun.status !== 0) {
  console.error("awui tern from source needs Bun (1.3.14 or later): https://bun.sh (the compiled awui binary carries it)");
  process.exit(1);
}
const child = spawnSync("bun", ["--conditions=browser", entry, ...process.argv.slice(2)], { stdio: "inherit", cwd: process.cwd(), env: process.env });
process.exit(child.status ?? 1);
