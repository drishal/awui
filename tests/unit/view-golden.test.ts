// The differential harness between the web's pure modules and their Rust ports (crates/awui-view): each module named
// here runs over its cases, and the answers are kept as tests/fixtures/view/<module>.json. This test fails when the TS
// answer drifts from the file (rewrite it with AWUI_GOLDEN=write after a deliberate change); awui-view's
// tests/golden.rs runs the Rust port over the same cases and must give the same JSON. Neither side calls the other, so
// `cargo test` needs no node and vitest needs no cargo, yet a change on either side shows up as a diff.
//
// A case is a function name and its arguments, as JSON. Keep cases deterministic: no clock (pass `now`), no locale.
import { describe, expect, it } from "vitest";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import * as timeWords from "../../src/shared/time-words.js";
import * as relativePath from "../../src/shared/relative-path.js";

type Fn = (...args: never[]) => unknown;
interface Module {
  fns: Record<string, Fn>;
  cases: Array<[string, unknown[]]>;
}

const NOW = 1_765_000_000_000;

/** Every ported module, by its file name. A new port adds its cases here and its match arm in golden.rs. */
const MODULES: Record<string, Module> = {
  "time-words": {
    fns: timeWords as unknown as Record<string, Fn>,
    cases: [
      ...[0, 400, 499, 500, 999, 1000, 1499, 1500, 59_499, 59_500, 60_000, 61_000, 125_000, 3_599_000, 3_600_000, 3_660_000, 7_384_000, -5].map((ms): [string, unknown[]] => ["formatDuration", [ms]]),
      ...[0, 50, 949, 950, 1234, 1250, 1350, 9_949, 9_950, 9_999, 10_000, 65_000, -20].map((ms): [string, unknown[]] => ["formatSpan", [ms]]),
      ...[0, 29_000, 30_000, 89_999, 90_000, 59 * 60_000, 59.5 * 60_000, 3 * 3_600_000, 23.4 * 3_600_000, 23.5 * 3_600_000, 2 * 86_400_000, 29 * 86_400_000, -60_000].map((back): [string, unknown[]] => ["ago", [NOW - back, NOW]]),
    ],
  },
  "relative-path": {
    fns: relativePath as unknown as Record<string, Fn>,
    cases: [
      ["relativePath", ["/home/me/repo/src/a.ts", "/home/me/repo"]],
      ["relativePath", ["/home/me/repo/src/a.ts", "/home/me/repo/"]],
      ["relativePath", ["/home/me/repo2/a.ts", "/home/me/repo"]],
      ["relativePath", ["/home/me/repo", "/home/me/repo"]],
      ["relativePath", ["src/a.ts", "/home/me/repo"]],
      ["relativePath", ["/home/me/repo/", "/home/me/repo"]],
    ],
  },
};

const here = dirname(fileURLToPath(import.meta.url));
const folder = join(here, "..", "fixtures", "view");
const writing = process.env.AWUI_GOLDEN === "write";

describe("the view modules' golden answers", () => {
  for (const [name, module] of Object.entries(MODULES)) {
    it(`${name} answers as its golden file says`, () => {
      const cases = module.cases.map(([fn, args]) => {
        const call = module.fns[fn];
        if (!call) throw new Error(`${name} has no export ${fn}`);
        return { fn, args, out: call(...(args as never[])) };
      });
      // One case per line, so a changed answer is a one-line diff.
      const text = `{"module":${JSON.stringify(name)},"cases":[\n${cases.map((c) => JSON.stringify(c)).join(",\n")}\n]}\n`;
      const file = join(folder, `${name}.json`);
      if (writing) {
        mkdirSync(folder, { recursive: true });
        writeFileSync(file, text);
        return;
      }
      if (!existsSync(file)) throw new Error(`${file} is missing: run AWUI_GOLDEN=write npx vitest run tests/unit/view-golden.test.ts`);
      expect(text).toBe(readFileSync(file, "utf8"));
    });
  }
});
