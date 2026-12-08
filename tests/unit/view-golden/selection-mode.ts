import { enterSelection, getSelectionMode, leaveSelection, setSelectionOrder, toggleSelection } from "../../../src/web/selection-mode.js";
import type { GoldenModule } from "./types.js";

type Action = { type: "enter"; id?: string } | { type: "leave" } | { type: "toggle"; id: string; shift: boolean };
const run = (order: string[], actions: Action[]) => {
  leaveSelection();
  setSelectionOrder(order);
  for (const action of actions) {
    if (action.type === "enter") enterSelection(action.id);
    else if (action.type === "leave") leaveSelection();
    else toggleSelection(action.id, action.shift);
  }
  const state = getSelectionMode();
  return { on: state.on, ids: [...state.ids], anchor: state.anchor };
};
const cases: Array<[string, unknown[]]> = [
  [[], []],
  [["a", "b", "c"], [{ type: "toggle", id: "a", shift: false }]],
  [[], [{ type: "enter" }]],
  [[], [{ type: "enter", id: "a" }, { type: "toggle", id: "b", shift: false }]],
  [["a", "b", "c", "d"], [{ type: "enter", id: "d" }, { type: "toggle", id: "a", shift: true }]],
  [["a", "b", "c", "d"], [{ type: "enter", id: "d" }, { type: "toggle", id: "a", shift: false }, { type: "toggle", id: "d", shift: true }]],
  [["a", "b", "c"], [{ type: "enter", id: "b" }, { type: "toggle", id: "b", shift: false }]],
  [["a", "b"], [{ type: "enter", id: "gone" }, { type: "toggle", id: "a", shift: true }]],
  [["a", "b"], [{ type: "enter" }, { type: "toggle", id: "missing", shift: true }]],
  [["😀", "已読"], [{ type: "enter", id: "😀" }, { type: "toggle", id: "已読", shift: true }]],
  [["a", "b"], [{ type: "enter", id: "a" }, { type: "toggle", id: "b", shift: false }, { type: "leave" }]],
  [[], [{ type: "enter", id: "a" }, { type: "leave" }, { type: "enter" }]],
  [["b", "a"], [{ type: "enter", id: "a" }, { type: "toggle", id: "b", shift: true }]],
  [["a", "b"], [{ type: "enter", id: "a" }, { type: "toggle", id: "a", shift: true }]],
].map((args): [string, unknown[]] => ["selectionMode", args]);
export const golden: GoldenModule = { name: "selection-mode", fns: { selectionMode: run }, cases };
