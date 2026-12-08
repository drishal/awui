import type { Bootstrap, HarnessStatus } from "../../../src/shared/protocol.js";
import { mergeHarnesses } from "../../../src/web/harness-status.js";
import type { GoldenModule } from "./types.js";

const status = (id: string, available: boolean, more: Record<string, unknown> = {}) => ({ id, displayName: id, available, warnings: [], capabilities: {}, overrides: {}, accent: "link", ...more }) as unknown as HarnessStatus;
const defaultCapabilities = { supportsSteer: false, supportsFollowUp: false, supportsThinkingLevel: false, supportsThinkingDefault: false, supportsCompact: false, supportsExtensions: false, supportsInteractiveRequests: false, supportsRename: false, supportsModelSelection: false, supportsAgentSelection: false, supportsFork: false, supportsBranches: false, supportsHandoff: false, supportsRewind: false, supportsHtmlRender: false, supportsQueueEdit: false, supportsPermissionMode: false, supportsResumeCommand: false, jobsSurviveRestart: false, supportsAccountSelection: false, supportsProjectFolders: false, webOnly: false, readOnlyHarness: false, supportsReadOnlyOpen: false };
const boot = (harnesses: HarnessStatus[]): Bootstrap => ({ version: "1", build: "b", auth: { mode: "local", remoteEnabled: false }, harnesses, roots: [], home: "/home", limits: { maxMessageChars: 10 } } as unknown as Bootstrap);
const merge = (before: Bootstrap, fresh: HarnessStatus[]) => {
  const normalize = (value: HarnessStatus, id: string) => ({ ...value, displayName: value.displayName ?? id, warnings: value.warnings ?? [], overrides: value.overrides ?? {}, accent: value.accent ?? "link", capabilities: { ...defaultCapabilities, ...value.capabilities } });
  const comparable = { ...before, harnesses: before.harnesses.map((value) => normalize(value, value.id)) };
  const after = mergeHarnesses(comparable, fresh.map((value) => normalize(value, value.id)));
  return { same: after === comparable, harnesses: after.harnesses.map((h) => ({ id: h.id, displayName: h.displayName, available: h.available, enabled: h.enabled, version: h.version, versionDetail: h.versionDetail, reason: h.reason, accent: h.accent, setupCommand: h.setupCommand, warnings: h.warnings, capabilities: h.capabilities, overrides: h.overrides })), home: after.home };
};

const before = boot([status("pi", true, { version: "1.0.0" }), status("hermes", false)]);
const rows: HarnessStatus[][] = [
  [], [status("hermes", false)], [status("hermes", true, { version: "0.23.0" })],
  [status("gone", true)], [status("pi", true, { version: "1.0.0" }), status("hermes", true)],
  [status("hermes", false, { reason: "not installed" })], [status("hermes", false, { enabled: false })],
  [status("hermes", false, { warnings: ["gateway unavailable"] })], [status("hermes", false, { capabilities: { supportsFork: true } })],
  [status("hermes", false, { overrides: { HERMES_HOME: "/srv/hermes" } })], [status("hermes", false, { accent: "red" })],
  [status("hermes", false, { displayName: "Hermes gateway" })], [status("hermes", false, { setupCommand: "hermes gateway" })],
];
const cases: Array<[string, unknown[]]> = rows.map((fresh) => ["mergeHarnesses", [before, fresh]]);

export const golden: GoldenModule = { name: "harness-status", fns: { mergeHarnesses: merge as (...args: never[]) => unknown }, cases };
