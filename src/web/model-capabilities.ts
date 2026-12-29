// What the picker may say about a model. Only facts the harness reported
// (ModelInfo) are worded here: a flag or level list the harness did not send is
// never inferred from a model's name, and price or context size are not said at
// all — a harness's list carries neither, so there is no "Not reported" row either
// (Compare's scores and list prices are a catalogue's: shared/model-frontier.ts).
// Favorites are the harness's model prefs, for every device (model-prefs.ts).
import type { ModelInfo } from "../shared/protocol.js";
import { levelTitle } from "./config-summary.js";

/**
 * The model's declared facts, worded for a compare row: its reasoning levels
 * when the harness lists them (that line already says the model reasons), else
 * the bare reasoning flag, then vision. Nothing else — no name-derived guesses,
 * no placeholder for a field the harness does not report.
 */
export function capabilityLines(model: ModelInfo): string[] {
  const lines: string[] = [];
  if (model.levels?.length) lines.push(`Reasoning levels: ${model.levels.map(levelTitle).join(" · ")}`);
  else if (model.reasoning) lines.push("Reasoning");
  if (model.vision) lines.push("Vision");
  return lines;
}
