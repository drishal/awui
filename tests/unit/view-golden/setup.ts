import type { HarnessStatus, SetupInfo, SidebarLayout, ThemeChoice } from "../../../src/shared/protocol.js";
import { setupPatch, setupRows, setupToggle, setupWaiting, type SetupRow } from "../../../src/web/setup.js";
import type { GoldenModule } from "./types.js";

// A row carries its whole harness; the fixture keeps what a person reads and can press.
const told = (rows: SetupRow[]) => rows.map(({ harness, line, caution, action, ready, page }) => ({ id: harness.id, line, caution, ready, page, action }));
const rows = (harnesses: HarnessStatus[], info: SetupInfo | null) => {
  const { found, others } = setupRows(harnesses, info);
  return { found: told(found), others: told(others) };
};
const toggle = (harnesses: HarnessStatus[], info: SetupInfo | null, off: string[], id: string, on: boolean) => setupToggle(setupRows(harnesses, info).found, off, id, on);
const patch = (harnesses: HarnessStatus[], off: string[], sidebarLayout: SidebarLayout, theme: ThemeChoice) => setupPatch({ off, sidebarLayout, theme }, harnesses);

const agent = (id: string, more: object = {}) => ({ id, displayName: id, available: true, version: "1.2.0", accent: "orange", capabilities: {}, ...more });
const agents = [
  agent("pi"),
  agent("awui", { capabilities: { webOnly: true } }),
  agent("claude", { version: "2.4.1" }),
  agent("codex", { version: null }),
  agent("omp", { available: false, version: null, reason: "omp exited with code 1" }),
  agent("grok", { available: false, version: null, reason: "not found" }),
  agent("dsh", { available: false, version: null }),
];
const info = (codex: object, more: object = {}) => ({
  pending: true,
  agents: {
    pi: { installed: true },
    claude: { installed: true, signIn: "in" },
    codex: { installed: true, ...codex },
    omp: { installed: true, installPage: "https://omp.sh" },
    grok: { installed: false, installPage: "https://docs.x.ai/build/overview" },
    dsh: { installed: false },
    ...more,
  },
});
const waiting = info({ signIn: "waiting", signInPage: "https://auth.example/login" });

const cases: Array<[string, unknown[]]> = [
  ["rows", [agents, null]],
  ["rows", [agents, info({ signIn: "out" })]],
  ["rows", [agents, info({ signIn: "out", signInFailed: true })]],
  ["rows", [agents, waiting]],
  ["rows", [agents, info({ signIn: "waiting" }, { omp: { installed: true }, dsh: { installed: true } })]],
  ["rows", [agents, { pending: false, agents: {} }]],
  ["rows", [[], null]],
  ["toggle", [agents, waiting, [], "pi", false]],
  ["toggle", [agents, waiting, ["pi", "claude"], "codex", false]],
  ["toggle", [agents, waiting, ["pi", "grok"], "pi", true]],
  ["patch", [agents, ["pi", "gone"], "inbox", "system"]],
  ["patch", [agents, [], "agents", "base16"]],
  ["waiting", [null]],
  ["waiting", [waiting]],
  ["waiting", [info({ signIn: "out" })]],
];
export const golden: GoldenModule = { name: "setup", fns: { rows, toggle, patch, waiting: setupWaiting }, cases };
