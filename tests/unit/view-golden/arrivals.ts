import { Arrivals } from "../../../src/web/arrivals.js";
import type { GoldenModule } from "./types.js";

interface Step { chat: string; ids: string[]; now: number; same?: boolean }
const run = (steps: Step[], query: string, now: number) => {
  let a = new Arrivals();
  let previous: Array<{ id: string }> | null = null;
  for (const step of steps) {
    const items: Array<{ id: string }> = step.same && previous ? previous : step.ids.map((id) => ({ id }));
    previous = items;
    a.update(step.chat, items, step.now);
  }
  return a.isFresh(query, now);
};
const cases: Array<[string, unknown[]]> = [
  [[{ chat: "c1", ids: ["u1", "a1"], now: 0 }], "u1", 0],
  [[{ chat: "c1", ids: ["u1"], now: 0 }, { chat: "c1", ids: ["u1", "a1"], now: 10 }], "a1", 10],
  [[{ chat: "c1", ids: ["u1"], now: 0 }, { chat: "c1", ids: ["u1", "a1"], now: 10 }, { chat: "c1", ids: ["u1", "a1"], now: 1000, same: true }], "a1", 1000],
  [[{ chat: "c1", ids: ["u1"], now: 0 }, { chat: "c1", ids: ["u1", "a1"], now: 10 }], "a1", 1509],
  [[{ chat: "c1", ids: ["u1"], now: 0 }, { chat: "c1", ids: ["u1", "a1"], now: 10 }], "a1", 1510],
  [[{ chat: "c1", ids: ["u1"], now: 100 }, { chat: "c1", ids: ["u1", "a1"], now: 1000 }, { chat: "c1", ids: ["u1", "a1", "b1"], now: 2600 }], "b1", 2600],
  [[{ chat: "c1", ids: ["u1", "a1"], now: 0 }, { chat: "c1", ids: ["u1", "a1", "t1", "t2", "t3", "t4"], now: 10 }], "t4", 10],
  [[{ chat: "c1", ids: ["u1", "a1"], now: 0 }, { chat: "c1", ids: ["u1", "a1", "t1", "t2", "t3", "t4", "t5"], now: 10 }], "t4", 10],
  [[{ chat: "c1", ids: ["u1"], now: 0 }, { chat: "c1", ids: ["u1", "a1"], now: 10 }, { chat: "c1", ids: ["u1", "a1", "b1", "b2", "b3", "b4", "b5"], now: 20 }], "a1", 20],
  [[{ chat: "c1", ids: ["u1"], now: 0 }, { chat: "c2", ids: ["v1", "v2"], now: 100, same: true }], "v2", 100],
  [[{ chat: "c1", ids: ["u1"], now: 0 }, { chat: "c1", ids: ["u1", "a1"], now: 10 }, { chat: "c2", ids: ["v1"], now: 20 }, { chat: "c1", ids: ["u1", "a1"], now: 30 }], "a1", 30],
  [[{ chat: "c1", ids: ["u1"], now: 0 }, { chat: "c1", ids: ["u1", "a1", "a1"], now: 10 }], "a1", 10],
  [[{ chat: "c1", ids: [], now: 0 }, { chat: "c1", ids: ["a1"], now: 10 }], "a1", 10],
  [[{ chat: "c1", ids: ["😀"], now: 0 }, { chat: "c1", ids: ["😀", "已読"], now: 10 }], "已読", 10],
  [[{ chat: "c1", ids: ["u1"], now: 0 }, { chat: "c1", ids: ["u1"], now: 10 }], "gone", 10],
].map((args): [string, unknown[]] => ["arrivals", args]);
export const golden: GoldenModule = { name: "arrivals", fns: { arrivals: run }, cases };
