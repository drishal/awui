import { makeHold } from "../../../src/web/hold.js";
import type { Fn, GoldenModule } from "./types.js";

const scripts: Array<[number, Array<[string, number?]>]> = [
  [600, [["tick", 0], ["down", 1000], ["tick", 1000], ["tick", 1300], ["tick", 1400], ["tick", 1600], ["tick", 1700], ["up"], ["tick", 1700]]],
  [600, [["down", 0], ["tick", 300], ["up"], ["tick", 400], ["down", 500], ["tick", 1050], ["up"], ["tick", 1200]]],
  [600, [["down", 0], ["tick", 300], ["cancel"], ["tick", 700], ["down", 900], ["tick", 1500], ["cancel"], ["tick", 1600]]],
  [600, [["down", 100], ["down", 200], ["tick", 650], ["tick", 700], ["tick", 900], ["up"], ["down", 2000], ["tick", 2500], ["up"], ["down", 3000], ["tick", 3600], ["up"]]],
  [1000, [["down", 0], ["tick", -100], ["tick", 999.5], ["tick", 1000], ["tick", 2500]]],
  [0, [["down", 0], ["tick", -1], ["tick", 0], ["tick", 1]]],
];
const cases: Array<[string, unknown[]]> = scripts.map(([ms, actions]) => {
  const h = makeHold(ms, () => undefined);
  const script = { ms, actions: actions.map(([action, at]) => [action, at, action === "down" ? (h.down(at ?? 0), h.holding) : action === "tick" ? (h.tick(at ?? 0), h.holding) : (h[action as "up" | "cancel"](), h.holding)]) };
  return ["run", [script]];
});
export const golden: GoldenModule = { name: "hold", fns: { run: ({ ms, actions }: { ms: number; actions: Array<[string, (number | undefined)?, unknown?]> }) => { const h = makeHold(ms, () => undefined); return actions.map(([action, at]) => { if (action === "down") h.down(at ?? 0); else if (action === "tick") return h.tick(at ?? 0); else h[action as "up" | "cancel"](); return h.holding; }); } } as unknown as Record<string, Fn>, cases };
