import { projectScoped, type PolicyHarness } from "../../../src/web/harness-policy.js";
import type { GoldenModule } from "./types.js";

const h = (id: string, supportsProjectFolders: boolean, webOnly = false): PolicyHarness => ({ id, capabilities: { supportsProjectFolders, webOnly } });
const harnesses: PolicyHarness[] = [h("pi", true), h("awui", false, true), h("claude", true)];
const bare: PolicyHarness[] = [{ id: "pi" }, { id: "awui", capabilities: undefined }];

const ids = ["pi", "awui", "claude", "omp", "", "AWUI", "harness-with-dash", "ünïcode"];
const cases: Array<[string, unknown[]]> = [
  ...[harnesses, bare, []].flatMap((list) => ids.map((id): [string, unknown[]] => ["projectScoped", [list, id]])),
  ["projectScoped", [[h("a", false), h("a", true)], "a"]],
  ["projectScoped", [[h("a", true), h("a", false)], "a"]],
  ["projectScoped", [[h("a", true)], "a "]],
];
export const golden: GoldenModule = { name: "harness-policy", fns: { projectScoped }, cases };
