import { recentForChip, startAction, startExamples, startHeading, startSendBlocked, startSetup, type StartSetup } from "../../../src/web/start-screen.js";
import type { Fn, GoldenModule } from "./types.js";

const fake = { id: "fake", displayName: "Fake", available: true, reason: null };
const fakeB = { id: "fake-b", displayName: "Fake B", available: false, reason: "fake-b is not installed." };
const awui = { id: "awui", displayName: "Awui", available: true, reason: null, capabilities: { supportsProjectFolders: false, webOnly: true } };
const noReason = { id: "gone", displayName: "Gone", available: false, reason: null };
const noFolders = { id: "other", displayName: "Other", available: true, reason: null, capabilities: { supportsProjectFolders: false, webOnly: false } };
const setup = (over: Record<string, unknown> = {}) => ({ harnesses: [fake, fakeB], harnessId: "fake", workspaceName: "alpha", draft: "hello", images: 0, busy: false, ...over });
const cases: Array<[string, unknown[]]> = [
  ["startHeading", [setup()]], ["startHeading", [setup({ workspaceName: null })]], ["startHeading", [setup({ harnesses: [awui], harnessId: "awui", workspaceName: "home" })]],
  ["startHeading", [setup({ harnesses: [], harnessId: null, workspaceName: null })]], ["startHeading", [setup({ harnessId: "unknown", workspaceName: "Proj ✨" })]],
  ["startSendBlocked", [setup()]], ["startSendBlocked", [setup({ draft: "  ", images: 2 })]], ["startSendBlocked", [setup({ draft: "" })]],
  ["startSendBlocked", [setup({ draft: "\ufeff \n" })]], ["startSendBlocked", [setup({ harnesses: [fakeB], harnessId: "fake-b" })]],
  ["startSendBlocked", [setup({ harnesses: [noReason], harnessId: "gone" })]], ["startSendBlocked", [setup({ harnesses: [], harnessId: null })]],
  ["startSendBlocked", [setup({ harnesses: [fake], harnessId: "unknown" })]], ["startSendBlocked", [setup({ busy: true, draft: "" })]],
  ...["pi", "fable", "awui", null].map((id): [string, unknown[]] => ["startExamples", [id]]),
];
const actions = [
  {}, { workspaceName: null }, { harnesses: [awui], harnessId: "awui", workspaceName: null },
  { harnesses: [noFolders], harnessId: "other", workspaceName: null }, { harnessId: "unknown", workspaceName: null },
  { draft: "", images: 1 }, { draft: "with pictures", images: 1 }, { draft: "" },
  { busy: true }, { harnesses: [], harnessId: null }, { harnesses: [noReason], harnessId: "gone" },
];
const recent = ["/a/one", "/a/two", "/a/three", "/a/four", "/a/five", "/a/six", "/a/seven", "/a/eight"];

export const golden: GoldenModule = {
  name: "start-screen",
  fns: { startHeading, startExamples, startSendBlocked, startAction, recentForChip, startSetup } as Record<string, Fn>,
  cases: [
    ...cases,
    ...actions.map(over => ["startAction", [setup(over)]] as [string, unknown[]]),
    ["recentForChip", [recent, "/a/three", 6]], ["recentForChip", [recent, null, 6]], ["recentForChip", [[], "/a/one", 6]],
    ["recentForChip", [recent, "/a/three", 0]], ["recentForChip", [recent, "/a/three", 2]], ["recentForChip", [recent, "/a/three", 99]],
    ["startSetup", [[fake, awui], "awui", "プロジェクト", "go", 2, false]],
    ["startSetup", [[], null, null, "", 0, true]],
    ["startSetup", [[fake], "missing", null, "\ufeff", 0, false]],
  ],
};
