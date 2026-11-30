// The command palette's items and their ranking. Matching is the model
// picker's (punctuation- and space-insensitive); a section name matches too,
// so "theme dark" or "model opus" find their entries.
import type { ReactNode } from "react";
import { normalize } from "./model-search.js";
import { isModKey, onMac } from "./shortcuts.js";

export interface PaletteItem {
  id: string;
  section: string;
  label: string;
  /** Right-aligned detail: a project, a provider, a shortcut. */
  hint?: string;
  /** The hint is a key combination ("Ctrl+Shift+H", "#"): drawn as keycaps, not as words. */
  keys?: boolean;
  /** Matched but never shown: a session's harness, a model's id. */
  keywords?: string;
  /** Listed only once something is typed (every model, older sessions). */
  searchOnly?: boolean;
  /** Why it cannot run now; shown greyed. */
  disabled?: string;
  /** The current choice (a model, the theme): checked. */
  current?: boolean;
  /** Drawn before the label (a theme's swatch). */
  icon?: ReactNode;
  /** Shown while the row is highlighted, undone when it no longer is (a theme on the whole page). */
  preview?: () => void;
  run: () => void;
}

const compact = (value: string): string => normalize(value).replaceAll(" ", "");

function rank(item: PaletteItem, q: string, qc: string): number | null {
  const label = normalize(item.label);
  if (label.startsWith(q) || compact(item.label).startsWith(qc)) return 0;
  if (label.split(" ").some((word) => word.startsWith(q))) return 1;
  if (label.includes(q) || compact(item.label).includes(qc)) return 2;
  const rest = normalize(`${item.hint ?? ""} ${item.keywords ?? ""}`);
  if (rest.includes(q)) return 3;
  const hay = `${normalize(item.section)} ${label} ${rest}`;
  if (q.split(" ").every((word) => hay.includes(word))) return 4;
  return null;
}

/** What the palette lists for `query`, best first; with no query, every item not marked searchOnly, in order. */
export function rankItems(items: PaletteItem[], query: string, limit = 60): PaletteItem[] {
  const q = normalize(query);
  if (!q) return items.filter((i) => !i.searchOnly).slice(0, limit);
  const qc = compact(query);
  const ranked: Array<{ item: PaletteItem; r: number; i: number }> = [];
  items.forEach((item, i) => {
    const r = rank(item, q, qc);
    if (r !== null) ranked.push({ item, r, i });
  });
  return ranked
    .sort((a, b) => a.r - b.r || a.i - b.i)
    .slice(0, limit)
    .map((x) => x.item);
}

/** Mod+K: Ctrl+K, or ⌘K on a Mac (Super+K is the compositor's). */
export function isPaletteKey(e: Pick<KeyboardEvent, "key" | "ctrlKey" | "metaKey" | "altKey" | "shiftKey">, mac = onMac()): boolean {
  return isModKey(e, mac) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "k";
}
