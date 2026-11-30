// The context window's category colours, in one table: the composer's ring, the capacity bar's slices, and
// the legend rows all read them from here, so one part never takes a different hue in another surface. An id
// that is not named (a harness's own kind) takes the next of the fallbacks, in the order the harness reported
// it. Pure: the colours are CSS tokens, never values, and a unit test pins the mapping.
import type { ContextCategory } from "../shared/protocol.js";

/**
 * One colour per known category, one meaning each: amber stays the "nearly full" tone, so system context is
 * brown; messages take the accent and instruction files the cool info colour (they were two near-identical
 * blues).
 */
const SWATCH: Record<string, string> = {
  system: "var(--muted-text)",
  "system-prompt": "var(--muted-text)",
  tools: "var(--thinking)",
  "system-tools": "var(--thinking)",
  "system-context": "var(--brown)",
  "instruction-files": "var(--info)",
  skills: "var(--ok)",
  messages: "var(--accent)",
};

const FALLBACK = ["var(--orange)", "var(--rare)", "var(--text-2)"];

/** The colour of the category at index `i` of the harness's list; an unknown id cycles the fallbacks. */
export function contextSwatch(c: Pick<ContextCategory, "id">, i: number): string {
  return SWATCH[c.id] ?? FALLBACK[i % FALLBACK.length] ?? "var(--text-2)";
}
