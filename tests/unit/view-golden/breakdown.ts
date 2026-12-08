import * as shared from "../../../src/shared/breakdown.js";
import type { Fn, GoldenModule } from "./types.js";

const file = (path: string, added: number, removed = 0) => ({ path, added, removed });
const customRules = { tests: ["**/*_spec.rb"], generated: ["**/assets/**"] };
const files = [
  file("src/a.ts", 40, 2),
  file("src/b.ts", 10),
  file("tests/a.test.ts", 30),
  file("package-lock.json", 1200),
  file("logo.png", 0),
  file("src/negative.ts", -4, 3),
];
const comparison = [file("src/a.ts", 320), file("tests/a.test.ts", 80), file("yarn.lock", 1204)];
const counts = shared.breakdown(comparison);
const globPairs = [
  "a/b/c.ts|**/*.ts", "c.ts|**/*.ts", "a/b/c.ts|src/**", "src/app.ts|src/*.ts", "src/deep/app.ts|src/*.ts",
  "build/anything/x.js|build/", "buildx/x.js|build/", "a?.ts|a??.ts", "a?.ts|a\\?.ts", "a.txt|a?.txt",
  "a/b.txt|a/**/??.txt", "a/b.txt|./a/**/??.txt", "a/b.txt|  ./a/**/??.txt  ", "x/y|x/", "x/y|x/**",
];
export const golden: GoldenModule = {
  name: "breakdown",
  fns: {

    breakdown: ((files: shared.BreakdownFile[], rules?: shared.BreakdownRules) => shared.breakdown(files, rules)) as Fn,
    breakdownTitle: ((counts: shared.BucketCount[], rules?: shared.BreakdownRules) => shared.breakdownTitle(counts, rules)) as Fn,
    matchesGlob: shared.matchesGlob,
    bucketOf: shared.bucketOf,
    breakdownText: shared.breakdownText,
    bucketName: shared.bucketName,
    defaultRules: () => shared.DEFAULT_BREAKDOWN_RULES,
    bucketNames: () => shared.CODE_BUCKETS.map(shared.bucketName),
  },
  cases: [
    ["defaultRules", []],
    ["bucketNames", []],
    ...["src/app.test.ts", "src/app.spec.tsx", "src/__tests__/app.ts", "tests/unit/app.ts", "app_test.go", "src/app.ts", "package-lock.json",
      "dist/web/index.js", "src/app.min.js", "Cargo.lock", "dist\\web\\index.js", "dist/out.test.js", "/src/leading.ts", "out.file", "file.generated.ts"].map((path): [string, unknown[]] => ["bucketOf", [path]]),
    ...["spec/models/user.rb", "app/models/user_spec.rb", "src/assets/logo.svg", "src/models/user.rb"].map((path): [string, unknown[]] => ["bucketOf", [path, customRules]]),
    ...globPairs.map((pair): [string, unknown[]] => ["matchesGlob", pair.split("|")]),
    ["breakdown", [files]],
    ["breakdown", [[file("src/a.ts", 5)]]],
    ["breakdown", [[file("logo.png", 0, 0)]]],
    ["breakdown", [[file("src/a.ts", -4, 3)]]],
    ["breakdown", [files, customRules]],
    ["breakdownText", [shared.breakdown([file("src/a.ts", 5)])]],
    ["breakdownText", [counts]],
    ["breakdownTitle", [counts]],
    ["breakdownTitle", [counts, customRules]],
    ["breakdownTitle", [shared.breakdown([])]],
    ...["source", "tests", "generated"].map((bucket): [string, unknown[]] => ["bucketName", [bucket]]),
  ],
};
