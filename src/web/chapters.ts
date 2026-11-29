// Conversation chapters are derived from the transcript's genuine prompt turns.
// There is no second summary store and no inferred heading for a request that asked none.
import type { Turn } from "./turns.js";
import { toolFacts } from "../shared/output-facts.js";

export interface Chapter { id: string; ordinal: number; label: string; status: "live" | "failed" | "done"; detail: string; }

/** A chat's outline holds the most recent 80 prompts; the turn rail and Find reach the whole transcript. */
const MAX_CHAPTERS = 80;
const LABEL_MAX = 80;

/** The first line worth a chapter title: not blank, not part of a quoted reply, its markdown marks stripped —
 *  the label renders as plain text, so "**Fix** the `loop`" would otherwise read with its markers on. */
function chapterLabel(text: string): string {
  const lines = text.split("\n");
  const line = lines.find(l => l.trim() && !l.trim().startsWith(">")) ?? lines.find(l => l.trim()) ?? "";
  const flat = line.replace(/(\*\*|__|`)/g, "").replace(/\s+/g, " ").trim();
  if (!flat) return "Untitled request";
  return flat.length > LABEL_MAX ? `${flat.slice(0, LABEL_MAX - 1)}…` : flat;
}

/** Real runs are still live; a failed answer or failed tool is not silently turned into done. A run the user
 *  stopped ("Stopped") was ended on purpose, so it is not a failure needing attention. */
export function chapters(turns: readonly Turn[]): Chapter[] {
  const prompted = turns.filter(t => t.prompt !== null);
  return prompted.map((turn, i): Chapter => {
    const failed =
      [...turn.process, ...turn.workAfter].some(item =>
        (item.kind === "tool" && (item.status === "error" || (item.exitCode !== undefined && item.exitCode !== 0) || toolFacts(item).failed === true)) ||
        (item.kind === "assistant" && item.error !== undefined && item.error !== "Stopped")) ||
      turn.errors.length > 0;
    return {
      id: turn.id,
      ordinal: i + 1,
      label: chapterLabel(turn.prompt?.text ?? ""),
      status: turn.live ? "live" : failed ? "failed" : "done",
      detail: turn.live ? "Working now" : failed ? "Needs attention" : turn.answer?.text ? "Answered" : "No answer recorded",
    };
  }).slice(-MAX_CHAPTERS);
}
