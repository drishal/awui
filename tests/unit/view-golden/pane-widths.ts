import { clampPane, paneBounds, paneKey, paneStyle, readPaneWidths, type PaneKind } from "../../../src/web/pane-widths.js";
import type { GoldenModule } from "./types.js";

const key = (key: string, width: number, bounds: { min: number; max: number }, shift = false) => {
  const value = paneKey(key, width, bounds, shift);
  return value === null ? { ignored: true } : value === "reset" ? null : value;
};
const kinds: PaneKind[] = ["side", "terminal", "github", "document", "context"];
const cases: Array<[string, unknown[]]> = [
  ...kinds.flatMap((kind): Array<[string, unknown[]]> => [[600, 1000], [500, 360], [200, 100], [280, 3000], [0, 0], [300.6, 200.6]].map((args) => ["paneBounds", [kind, ...args]])),
  ...[120, 1200, 456.4, 456.5, 456.6, 300, 900].map((width): [string, unknown[]] => ["clampPane", [width, { min: 300, max: 900 }]]),
  ...["ArrowLeft", "ArrowRight", "Home", "End", "Enter", "a", "Escape", ""].flatMap((key): Array<[string, unknown[]]> => [false, true].map((shift) => ["paneKey", [key, 500, { min: 300, max: 900 }, shift]])),
  ["paneKey", ["ArrowLeft", 300, { min: 300, max: 900 }, false]], ["paneKey", ["ArrowRight", 900, { min: 300, max: 900 }, false]],
  ...[{}, { side: 640, context: 300 }, { terminal: 400.5 }, { side: null, document: 300 }, { context: 560, github: 340, side: 320 }, { other: 600 }].map((widths): [string, unknown[]] => ["paneStyle", [widths]]),
  ...[null, [], [1, 2], 640, "640", {}, { side: 640, terminal: "wide", github: 12, document: null, context: 301.4, other: 500 }, { side: 319, terminal: 9999, github: 10000, document: 300, context: 220 }, { context: 300.5 }, { side: true }].map((raw): [string, unknown[]] => ["readPaneWidths", [raw]]),
];
export const golden: GoldenModule = { name: "pane-widths", fns: { paneBounds, clampPane, paneKey: key, paneStyle, readPaneWidths }, cases };
