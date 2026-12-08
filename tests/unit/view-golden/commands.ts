import { appCommand, appCommands, isSkill, matchCommands, mergeCommands, sideCommand, skillMenu, skillName, slashMenu } from "../../../src/web/commands.js";
import type { SlashCommand } from "../../../src/shared/protocol.js";
import type { Fn, GoldenModule } from "./types.js";
const harness: SlashCommand[] = [
  { name: "review", description: "Review the work so far", source: "skill" }, { name: "compact", description: "omp's own compact", source: "builtin" },
  { name: "usage", description: "Show token usage and cost", source: "builtin" }, { name: "retry", description: "Retry the last message", source: "builtin" },
  { name: "skill:tidy", description: "Tidy the imports", source: "skill" }, { name: "skill:release-notes", description: "Write release notes", source: "extension" },
  { name: "btw", description: "the harness's own", source: "builtin" }, { name: "usage", description: "later duplicate", source: "extension" },
  { name: "custom", hint: "<arg>", source: "plugin" },
];
const all = mergeCommands(harness);
const queries = ["", "re", "sag", "token", "zzz", "skill:t", "SKILL", "usage", "release", "imports", "review", " π"];
const features = [undefined, {}, { sideChats: true }, { sideChats: false }] as const;
const commandInputs = ["/new", "  /compact keep the API notes ", "/rename A better title", "/review the tests", "new chat please", "/btw why is it slow?", "/side", "/side one line\nand a second", "/btwx no", "/compact", "btw no slash", "/", "//new", "/new  two  spaces ", "/compact\nnext", "/new ", "/\tcompact\targ"];
const cases: Array<[string, unknown[]]> = [
  ...features.map((feature): [string, unknown[]] => ["appCommands", [feature]]),
  ...features.map((feature): [string, unknown[]] => ["mergeCommands", [harness, feature]]),
  ...queries.map((query): [string, unknown[]] => ["matchCommands", [all, query]]),
  ...queries.map((query): [string, unknown[]] => ["slashMenu", [all, query]]),
  ...queries.map((query): [string, unknown[]] => ["skillMenu", [all, query]]),
  ...all.map((command): [string, unknown[]] => ["isSkill", [command]]),
  ...all.filter(isSkill).map((command): [string, unknown[]] => ["skillName", [command]]),
  ...commandInputs.map((text): [string, unknown[]] => ["appCommand", [text]]),
  ...commandInputs.map((text): [string, unknown[]] => ["sideCommand", [text]]),
  ["slashMenu", [harness.filter(c => !isSkill(c)), "skill:"]], ["skillMenu", [harness.filter(c => !isSkill(c)), ""]],
];
export const golden: GoldenModule = { name: "commands", fns: { appCommands, mergeCommands, matchCommands, slashMenu, skillMenu, isSkill, skillName, appCommand, sideCommand } as unknown as Record<string, Fn>, cases };
