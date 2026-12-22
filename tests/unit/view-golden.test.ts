/// <reference types="vite/client" />
// The differential harness between the web's pure modules and their Rust ports (crates/awui-view): each module's cases
// live in tests/unit/view-golden/<module>.ts, and their answers are kept as tests/fixtures/view/<module>.json. This test
// fails when the TS answer drifts from the file (rewrite it with AWUI_GOLDEN=write after a deliberate change); awui-view's
// tests/golden_<module>.rs runs the Rust port over the same cases and must give the same JSON. Neither side calls the
// other, so `cargo test` needs no node and vitest needs no cargo, yet a change on either side shows up as a diff. One file
// per module on both sides, so ports written in parallel never edit the same registry.
import { describe, expect, it } from "vitest";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import type { GoldenModule } from "./view-golden/types.js";

const specs = import.meta.glob<{ golden: GoldenModule }>("./view-golden/*.ts", { eager: true });
const modules = Object.entries(specs).filter(([path]) => !path.endsWith("/types.ts")).map(([, spec]) => spec.golden);

const here = dirname(fileURLToPath(import.meta.url));
const folder = join(here, "..", "fixtures", "view");
const writing = process.env.AWUI_GOLDEN === "write";

/** `Math.pow` may differ in its last digit from one Node release to the next, so long decimals are compared to 14 places. */
const steady = (text: string) => text.replace(/\b\d+\.\d{15,}\b/g, (digits) => Number(digits).toFixed(14));

describe("the view modules' golden answers", () => {
  it("finds the modules", () => expect(modules.length).toBeGreaterThan(0));
  for (const module of modules) {
    it(`${module.name} answers as its golden file says`, async () => {
      const cases = await Promise.all(module.cases.map(async ([fn, args]) => {
        const call = module.fns[fn];
        if (!call) throw new Error(`${module.name} has no export ${fn}`);
        return { fn, args, out: await call(...(args as never[])) };
      }));
      // One case per line, so a changed answer is a one-line diff.
      const text = `{"module":${JSON.stringify(module.name)},"cases":[\n${cases.map((c) => JSON.stringify(c)).join(",\n")}\n]}\n`;
      const file = join(folder, `${module.name}.json`);
      if (writing) {
        mkdirSync(folder, { recursive: true });
        writeFileSync(file, text);
        return;
      }
      if (!existsSync(file)) throw new Error(`${file} is missing: run AWUI_GOLDEN=write npx vitest run tests/unit/view-golden.test.ts`);
      expect(steady(text)).toBe(steady(readFileSync(file, "utf8")));
    });
  }
});
