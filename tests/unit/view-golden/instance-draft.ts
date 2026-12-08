import { instanceIdFor, instanceLaunchDraft, instancesIssue } from "../../../src/web/instance-draft.js";
import type { HarnessInstanceSettings } from "../../../src/shared/protocol.js";
import { wellFormed, type Fn, type GoldenModule } from "./types.js";

const row = (over: Partial<HarnessInstanceSettings>): HarnessInstanceSettings => ({ id: "claude-a", of: "claude", name: "Work", ...over });
const names = ["Claude (work)", "Work", "claude work", "Claude", "pi", "Émile", "  A  B  ", "a_b!c", "", "a".repeat(30), "42 answers", "日本語 Work", "Zed", "CODEX"];
const takens: string[][] = [[], ["claude-work"], ["claude-work", "claude-work-2"], ["pi-2"], ["a".repeat(24)], ["claude-work", "claude-work-2", "claude-work-3"]];

export const golden: GoldenModule = {
  name: "instance-draft",
  fns: {
    instanceIdFor: instanceIdFor,
    instanceLaunchDraft: instanceLaunchDraft,
    instancesIssue: instancesIssue,
  } as unknown as Record<string, Fn>,
  cases: [
    ...["pi", "omp", "claude", "codex", "grok", "dsh"].flatMap((of) =>
      names.map((name): [string, unknown[]] => ["instanceIdFor", [of, wellFormed(name), [] as string[]]]),
    ),
    ...["claude", "pi"].flatMap((of) =>
      takens.map((taken): [string, unknown[]] => ["instanceIdFor", [of, "Work", taken]]),
    ),
    ...["a", "b"].map((long): [string, unknown[]] => ["instanceIdFor", ["pi", long.repeat(30), []]]),
    ...["claude", "codex", "grok", "dsh", "pi", "omp"].map((of): [string, unknown[]] => ["instanceLaunchDraft", [of, "  ~/.work  "]]),
    ...["claude", "codex"].map((of): [string, unknown[]] => ["instanceLaunchDraft", [of, ""]]),
    ["instancesIssue", [[]]],
    ["instancesIssue", [[row({ name: "  " })]]],
    ["instancesIssue", [[row({ name: "Work" }), row({ id: "claude-b", name: "work" })]]],
    ["instancesIssue", [[row({ name: "Work" }), row({ id: "claude-b", name: "Home" })]]],
    ["instancesIssue", [[row({ name: "Work" }), row({ id: "claude-b", name: "  Work  " })]]],
    ["instancesIssue", [[row({ name: "Work" }), row({ id: "claude-b", of: "codex", name: "Home" }), row({ id: "pi-a", of: "pi", name: "Pi" })]]],
  ],
};
