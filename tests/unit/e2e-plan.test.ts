import { readFileSync, readdirSync } from "node:fs";
import { describe, expect, it } from "vitest";
// @ts-expect-error: a plain .mjs script with no type declarations.
import { ESTIMATED_TEST_SECONDS, PORT_STRIDE, keyOf, planShards, shardCount, shardPorts, testsOfReport } from "../../scripts/e2e-plan.mjs";

type Test = { file: string; line: number; titlePath: string[] };
type Plan = { unrecorded: number; shards: { seconds: number; args: string[] }[] };
const plan = planShards as (input: { tests: Test[]; costs?: Record<string, number>; count: number }) => Plan;
const key = keyOf as (test: Test) => string;

const t = (file: string, line: number, title: string, ...describe: string[]): Test => ({ file, line, titlePath: [...describe, title] });

describe("the e2e shard plan", () => {
  it("runs a file whole, in its own order, and cuts only a file too big for one shard into its tests", () => {
    const tests = [t("app.spec.ts", 10, "big"), t("app.spec.ts", 20, "medium"), t("tabs.spec.ts", 5, "small"), t("tabs.spec.ts", 9, "small too")];
    const costs = { [key(tests[0]!)]: 30, [key(tests[1]!)]: 20, [key(tests[2]!)]: 3, [key(tests[3]!)]: 2 };
    // 55 s over three shards: half a share is about 9 s, so app.spec.ts (50 s) is cut and tabs.spec.ts (5 s) is not.
    const { shards, unrecorded } = plan({ tests, costs, count: 3 });
    expect(unrecorded).toBe(0);
    expect(shards).toEqual([
      { seconds: 30, args: ["tests/e2e/app.spec.ts:10"] },
      { seconds: 20, args: ["tests/e2e/app.spec.ts:20"] },
      { seconds: 5, args: ["tests/e2e/tabs.spec.ts"] },
    ]);
  });

  it("keeps a moved test's cost by its title, and assumes the median for a new one", () => {
    const before = t("app.spec.ts", 10, "a sticky bar", "describe");
    const moved = { ...before, line: 42 };
    const fresh = t("app.spec.ts", 60, "brand new");
    const other = t("tabs.spec.ts", 3, "x");
    const { shards, unrecorded } = plan({ tests: [moved, fresh, other], costs: { [key(before)]: 25, [key(other)]: 1 }, count: 3 });
    expect(unrecorded).toBe(1);
    expect(shards).toEqual([
      { seconds: 25, args: ["tests/e2e/app.spec.ts:42"] },
      { seconds: ESTIMATED_TEST_SECONDS, args: ["tests/e2e/app.spec.ts:60"] },
      { seconds: 1, args: ["tests/e2e/tabs.spec.ts"] },
    ]);
  });

  it("sends tests declared on one line together, since a line filter selects them all", () => {
    const tests = [t("phone.spec.ts", 7, "at 360"), t("phone.spec.ts", 7, "at 390"), t("phone.spec.ts", 30, "alone"), t("tabs.spec.ts", 1, "x")];
    const { shards } = plan({ tests, costs: { [key(tests[0]!)]: 30, [key(tests[1]!)]: 40, [key(tests[2]!)]: 20, [key(tests[3]!)]: 1 }, count: 3 });
    expect(shards).toEqual([
      { seconds: 70, args: ["tests/e2e/phone.spec.ts:7"] },
      { seconds: 20, args: ["tests/e2e/phone.spec.ts:30"] },
      { seconds: 1, args: ["tests/e2e/tabs.spec.ts"] },
    ]);
  });

  it("runs a file that shares state whole, and never beside the files it would disturb", () => {
    const tests = [
      t("context-panel.spec.ts", 1, "a"),
      t("context-panel.spec.ts", 2, "b"),
      t("sidebar-filter.spec.ts", 1, "c"),
      t("toasts-and-swipes.spec.ts", 1, "d"),
      t("app.spec.ts", 1, "e"),
    ];
    const { shards } = plan({ tests, count: 3 });
    const home = (file: string) => shards.findIndex((s) => s.args.includes(`tests/e2e/${file}`));
    expect(shards.flatMap((s) => s.args)).toContain("tests/e2e/context-panel.spec.ts");
    expect(new Set([home("context-panel.spec.ts"), home("sidebar-filter.spec.ts"), home("toasts-and-swipes.spec.ts")]).size).toBe(3);
  });

  it("reads a report's describe blocks into the title, not the file's own suite", () => {
    const report = {
      suites: [
        {
          title: "phone.spec.ts",
          file: "phone.spec.ts",
          specs: [{ title: "top", file: "phone.spec.ts", line: 3, tests: [{ results: [{ duration: 1500 }] }] }],
          suites: [{ title: "the drawer", file: "phone.spec.ts", specs: [{ title: "inner", file: "phone.spec.ts", line: 9, tests: [{ results: [] }] }] }],
        },
      ],
    };
    const tests = testsOfReport(report) as (Test & { seconds?: number })[];
    expect(tests.map(key)).toEqual(["phone.spec.ts › top", "phone.spec.ts › the drawer › inner"]);
    expect(tests.map((test) => test.seconds)).toEqual([1.5, undefined]);
  });

  it("sizes the shard count to the machine, and spaces ports wider than a spec's own server offset", () => {
    expect(shardCount({}, 8)).toBe(3);
    expect(shardCount({}, 36)).toBe(9);
    expect(shardCount({}, 128)).toBe(10);
    expect(shardCount({ AWUI_E2E_SHARDS: "6" }, 8)).toBe(6);
    expect(shardPorts(3, {})).toEqual(["4801", String(4801 + PORT_STRIDE), String(4801 + 2 * PORT_STRIDE)]);
    expect(shardPorts(2, { AWUI_E2E_PORT_A: "5000" })).toEqual(["5000", String(4801 + PORT_STRIDE)]);
    // A spec that starts a server of its own takes its shard's port plus an offset: every offset stays inside the gap.
    const dir = new URL("../e2e/", import.meta.url);
    const offsets = readdirSync(dir)
      .filter((name) => name.endsWith(".ts"))
      .flatMap((name) => [...readFileSync(new URL(name, dir), "utf8").matchAll(/AWUI_E2E_PORT\)?(?:\s*\?\?\s*4791|\s*\|\|\s*4791)?\)?\s*\+\s*(\d+)/g)].map((m) => Number(m[1])));
    expect(offsets.length).toBeGreaterThan(5);
    expect(Math.max(...offsets)).toBeLessThan(PORT_STRIDE);
  });
});
