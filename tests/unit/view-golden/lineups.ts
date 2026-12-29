import * as lineups from "../../../src/shared/lineups.js";
import { type Fn, type GoldenModule } from "./types.js";

const bot = (id: string, model: string | null, thinkingLevel: string | null) => ({ id, name: id, model, thinkingLevel });
const bots = [bot("a", "acme/good", "high"), bot("b", null, null)];
const lineup = (...agents: Array<[string, string | null, string | null]>) => ({ id: "x", name: "X", agents: agents.map(([botId, model, thinkingLevel]) => ({ botId, model, thinkingLevel })) });
const recipe = (...prompts: string[]) => ({ id: "r", title: "R", maxParallel: 1, tasks: prompts.map((prompt, i) => ({ id: `s${i}`, prompt, dependsOn: [] })) });

export const golden: GoldenModule = {
  name: "lineups",
  fns: lineups as unknown as Record<string, Fn>,
  cases: [
    ["lineupOf", ["  Deep Review! ", bots]],
    ["lineupOf", ["…", []]],
    ["lineupLine", [lineup(["a", "acme/good", "high"], ["b", null, null]), bots]],
    ["lineupLine", [lineup(["a", "acme/good", "low"], ["b", "acme/good", null], ["gone", "x", null]), bots]],
    ["lineupLine", [lineup(["b", null, "high"]), bots]],
    ["lineupLine", [lineup(["gone", "x", null]), bots]],
    ["seatWords", [{ model: "acme/good", thinkingLevel: "high" }]],
    ["seatWords", [{ model: null, thinkingLevel: null }]],
    ["seatWords", [{ model: null, thinkingLevel: "low" }]],
    ["recipeLine", [recipe("Trace {{ bug }}", "Fix {{bug}} in {{the file}}")]],
    ["recipeLine", [recipe("No blanks, {{}} {{ }} { {x} } {{a\nb}}")]],
    ["recipeLine", [recipe(`{{{a}} {{b {{c}} ${"{{"}${"x".repeat(61)}}} {{${"y".repeat(60)}}} {{open`)]],
  ],
};
