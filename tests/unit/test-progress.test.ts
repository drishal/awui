// A running test command's progress, read from what it has printed so far.
import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { testProgress } from "../../src/shared/output-facts.js";

describe("test progress", () => {
  it("reads Playwright's line reporter: the test starting and the failures so far", () => {
    const out = ["Running 27 tests using 1 worker", "[18/27] [chromium] › tests/e2e/a.spec.ts:3:1 › one", "  1) [chromium] › tests/e2e/a.spec.ts:9:1 › broke", "[20/27] [chromium] › tests/e2e/tabs.spec.ts:378:1 › a session opens"].join("\n");
    expect(testProgress(out)).toEqual({ done: 19, total: 27, failed: 1, current: "[chromium] › tests/e2e/tabs.spec.ts:378:1 › a session opens" });
  });

  it("reads the list reporter, and adds up e2e-parallel's shards", () => {
    const out = [
      "[1] Running 110 tests using 1 worker",
      "[2] Running 102 tests using 1 worker",
      "[1]   ✓   40 [chromium] › tests/e2e/a.spec.ts:1:1 › a (2.1s)",
      "[2]   ✘   12 [chromium] › tests/e2e/b.spec.ts:1:1 › b (3.0s)",
      "[2]   ✓   13 [chromium] › tests/e2e/b.spec.ts:9:1 › c (1.2s)",
    ].join("\n");
    expect(testProgress(out)).toEqual({ done: 53, total: 212, failed: 1, current: "[chromium] › tests/e2e/b.spec.ts:9:1 › c" });
  });

  it("reads pytest and cargo", () => {
    expect(testProgress("collected 10 items\n\ntests/test_a.py ..F.   [ 40%]")).toEqual({ done: 4, total: 10, failed: 1, current: "tests/test_a.py" });
    expect(testProgress("running 3 tests\ntest a::one ... ok\ntest a::two ... FAILED")).toEqual({ done: 2, total: 3, failed: 1, current: "a::two" });
  });

  const recorded = (name: string) => readFileSync(new URL(`../fixtures/progress/${name}.txt`, import.meta.url), "utf8");

  it("reads the JavaScript runners as they really print, piped and on a terminal", () => {
    expect(testProgress(recorded("vitest-terminal"))).toEqual({ done: 7, total: 7, failed: 0, current: "tests/unit/security.test.ts", unit: "files" });
    // Neither says how many there are: a count, never a bar.
    expect(testProgress(recorded("vitest-pipe").split(" Test Files")[0] as string)).toMatchObject({ done: 7, total: 0, unit: "files" });
    expect(testProgress(recorded("bun-pipe"))).toEqual({ done: 4, total: 0, failed: 1, current: "case 3" });
    expect(testProgress(recorded("bun-terminal"))).toEqual({ done: 4, total: 0, failed: 1, current: "case 3" });
    // node:test closes a suite with a line like a test's; only the tests count.
    expect(testProgress(recorded("node-tap"))).toMatchObject({ done: 4, total: 4, failed: 1 });
    expect(testProgress(recorded("node-tap").split("# tests")[0] as string)).toMatchObject({ done: 4, total: 0, failed: 1 });
  });

  it("reads builds: cargo, nextest, Nix, nom and ninja", () => {
    expect(testProgress(recorded("cargo-build-terminal"))).toEqual({ done: 3, total: 3, failed: 0, current: "top(bin)", unit: "crates" });
    expect(testProgress(recorded("cargo-build-pipe"))).toEqual({ done: 3, total: 0, failed: 0, current: "top", unit: "crates" });
    // A failed test's own captured "running 1 test" is not a second run.
    expect(testProgress(recorded("nextest-pipe"))).toMatchObject({ done: 3, total: 3, failed: 1 });
    expect(testProgress(recorded("nextest-terminal"))).toMatchObject({ done: 3, total: 3, failed: 1 });
    // Nix says when a build starts, not when it ends.
    expect(testProgress(recorded("nix-pipe"))).toEqual({ done: 2, total: 3, failed: 0, current: "rec-c", unit: "builds" });
    expect(testProgress(recorded("nix-terminal"))).toMatchObject({ done: 1, total: 4, unit: "builds" });
    expect(testProgress(recorded("nom-terminal"))).toMatchObject({ done: 3, total: 3, unit: "builds" });
    expect(testProgress("[12/40] Building CXX object src/a.o\n[13/40] Linking b")).toEqual({ done: 13, total: 40, failed: 0, current: "Linking b", unit: "steps" });
  });

  it("claims nothing it is not sure of", () => {
    expect(testProgress("building… [3/5] steps")).toBeNull();
    // Counted by the line, and lines are missing.
    expect(testProgress("   Compiling a v0.1.0\n…[900 chars omitted]…\n   Compiling z v0.1.0")).toBeNull();
    // A test's own "[3/5]" does not take over its run.
    expect(testProgress("running 2 tests\ntest a ... ok\n[3/5] printed by a test")).toMatchObject({ done: 1, total: 2 });
  });
});
