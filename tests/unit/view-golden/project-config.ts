import { canRunSetup, defaultBase, projectConfigWants, trustLabel } from "../../../src/web/project-config.js";
import type { Fn, GoldenModule } from "./types.js";

const base = { file: "awui.yml", hash: "0123456789abcdef", trusted: false, config: { base: "main", shared: ["node_modules"], setup: "npm ci" } };
const empty = { ...base, config: {} };
const cases: Array<[string, unknown[]]> = [
  ["projectConfigWants", [base]],
  ["projectConfigWants", [{ ...base, config: { base: "main" } }]],
  ["projectConfigWants", [{ ...base, config: { shared: ["node_modules", ".env"] } }]],
  ["projectConfigWants", [{ ...base, config: { shared: [] } }]],
  ["projectConfigWants", [{ ...base, config: { setup: "npm ci" } }]],
  ["projectConfigWants", [{ ...base, config: { base: "release/✨", shared: ["dist", "環境"], setup: "make setup" } }]],
  ["projectConfigWants", [empty]],
  ...[base, { ...base, trusted: true }, { ...base, trusted: true, problem: "awui.yml is not valid YAML" }, { ...base, trusted: false, problem: "unknown key" }, { ...empty, trusted: true }, null, undefined].map((status): [string, unknown[]] => ["canRunSetup", [status]]),
  ["trustLabel", [base]],
  ["trustLabel", [{ ...base, trusted: true }]],
  ["trustLabel", [{ ...base, file: "awui.yml", hash: "x" }]],
  ["defaultBase", [base]], ["defaultBase", [empty]], ["defaultBase", [null]], ["defaultBase", [undefined]],
  ["defaultBase", [{ ...base, config: { base: "release" } }]],
  ["defaultBase", [{ ...base, config: { base: "" } }]],
];

export const golden: GoldenModule = { name: "project-config", fns: { canRunSetup, defaultBase, projectConfigWants, trustLabel } as Record<string, Fn>, cases };
