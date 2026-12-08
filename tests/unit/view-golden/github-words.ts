import { checkFailed, checkTally, checkWords, layerChecks, layerWord, mergeable, mergeNotes, prNumberOf, upstreamWords } from "../../../src/shared/github-words.js";
import type { PrStackLayer } from "../../../src/shared/protocol.js";
import type { GoldenModule } from "./types.js";

const check = (name: string, state: string) => ({ name, state, link: null });
const layer = (state: string, checks: ReturnType<typeof check>[] = []): PrStackLayer => ({ pr: 1, url: "", title: "", state, baseBranch: "main", headBranch: "t", checks });
const stack = (layers: PrStackLayer[]) => ({ id: "s", workspaceId: "w", workspaceName: "w", createdAt: 0, base: "main", layers });
const states = ["pass", "fail", "failure", "error", "cancelled", "TIMEOUT", "pending", "success", "skipp", "neutral", "START_UP_ERROR", "profitable", "〃FAIL〃"];
const checkSets = [[], [check("build", "pass")], [check("build", "pass"), check("lint", "fail")], states.map((state, i) => check(`check-${i}`, state)), [check("échec", "failure"), check("范", "ERROR"), check("timeout", "timeout")]];
const cases: Array<[string, unknown[]]> = [
  ...states.map((state): [string, unknown[]] => ["checkFailed", [state]]),
  ...checkSets.map((checks): [string, unknown[]] => ["checkTally", [checks]]),
  ...checkSets.map((checks): [string, unknown[]] => ["checkWords", [checks]]),
  ...["https://github.com/acme/repo/pull/42", "https://github.com/acme/repo/pull/42/files", "", "/pull/0", "/pull/001", "/pull/", "/pull/2a", "/pull/9007199254740991", "/pull/9007199254740992", "/pull/9999999999999999999999999"].map((url): [string, unknown[]] => ["prNumberOf", [url]]),
  ...([null, "", "origin/main"] as const).flatMap((upstream) => [0, 1, 3].map((ahead): [string, unknown[]] => ["upstreamWords", [{ upstream, ahead }]])),
  ...["OPEN", "MERGED", "CLOSED", "DRAFT", "open", "UNKNOWN", "ÜNICODE", "ı"].map((state): [string, unknown[]] => ["layerWord", [state]]),
  ...checkSets.map((checks): [string, unknown[]] => ["layerChecks", [layer("OPEN", checks)]]),
  ...[[], [layer("MERGED")], [layer("OPEN")], [layer("DRAFT")], [layer("open")], [layer("MERGED"), layer("OPEN")]].map((layers): [string, unknown[]] => ["mergeable", [stack(layers)]]),
  ["mergeNotes", [{ refusal: { pr: 7, message: "not mergeable" }, archiveRefusals: [{ pr: 8, message: "dirty tree" }] }]],
  ["mergeNotes", [{ refusal: null, archiveRefusals: [] }]],
  ["mergeNotes", [{ refusal: null, archiveRefusals: [{ pr: 1, message: "one" }, { pr: 2, message: "two · three" }] }]],
];
export const golden: GoldenModule = { name: "github-words", fns: { checkFailed, checkTally, checkWords, prNumberOf, upstreamWords, layerWord, layerChecks, mergeable, mergeNotes }, cases };
