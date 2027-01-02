// Conversation chapters are derived from the transcript's genuine prompt turns.
// There is no second summary store and no inferred heading for a request that asked none.
// A chapter is navigation: a number and its prompt, plus one small mark when the turn itself
// still wants the person or ended badly. A failed tool call is a normal step, not a chapter state.
import { promptPreview } from "./delegate-report.js";
import type { Turn } from "./turns.js";
import { waitingOnYou } from "./working-phase.js";

/** The one thing a row marks, when anything: a wait on the person, a run that ended in error, or one they stopped. */
export interface ChapterMark { kind: "waiting" | "error" | "stopped"; text: string; }

export interface Chapter { id: string; ordinal: number; label: string; mark: ChapterMark | null; }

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

/** The mark a settled turn wears: only the last prompted one, because a later prompt means the user acted. */
function endedMark(turn: Turn): ChapterMark | null {
  if (!turn.ending) return null;
  if (turn.ending.kind === "error") return { kind: "error", text: `Stopped: ${turn.ending.reason}` };
  return { kind: "stopped", text: turn.ending.reason === "Stopped" ? "Stopped" : `Stopped: ${turn.ending.reason}` };
}

/**
 * A chat's prompt turns as chapters. Only two things mark a row: a turn held by an approval or a
 * question (live or settled), and the last prompted turn when it ended in an error or a stop. A
 * failed call, an answered turn and a turn with no answer text all leave the row unmarked.
 */
export function chapters(turns: readonly Turn[]): Chapter[] {
  const prompted = turns.filter(t => t.prompt !== null);
  const lastPrompted = prompted[prompted.length - 1]?.id ?? null;
  return prompted.map((turn, i): Chapter => {
    const mark: ChapterMark | null = waitingOnYou(turn)
      ? { kind: "waiting", text: "Waiting for you" }
      : turn.id === lastPrompted ? endedMark(turn) : null;
    return {
      id: turn.id,
      ordinal: i + 1,
      label: chapterLabel(promptPreview(turn.prompt)),
      mark,
    };
  }).slice(-MAX_CHAPTERS);
}
