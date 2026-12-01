// The effort slider's inline assessment and its ordered keyboard description: real levels only, a
// model-default stop said as the model default (never a phantom rank among the levels it precedes),
// and factual Home/End/arrow words. Pure strings, decided once beside the levels.
import { levelTitle } from "./config-summary.js";

export const titleOf = (level: string): string => (level === "" ? "Model default" : levelTitle(level));

export function assessOf(levels: string[], value: number): string | null {
  const hasDefault = levels[0] === "";
  const realCount = levels.length - (hasDefault ? 1 : 0);
  const level = levels[value];
  if (level === undefined) return null;
  return level === "" ? titleOf(level) : `${value - (hasDefault ? 1 : 0) + 1} of ${realCount}`;
}

export function orderDescOf(levels: string[]): string | undefined {
  if (levels.length <= 1) return undefined;
  return `Stops, weakest to strongest: ${levels.map((l) => titleOf(l)).join(", ")}. Arrow keys move one stop; Home to the first stop, End to the last; Page Up and Page Down move two.`;
}