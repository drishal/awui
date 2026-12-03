// The panes beside the chat, each as wide as the person last dragged it. Every pane on the right (the chat beside,
// the terminal, the GitHub panel, a document, the Active work detail) is a flex column with its own width, and the
// chat takes what is left: the same model as the sidebar on the left, one handle on the pane's inner edge.
// A width the person never set is not stored, so the stylesheet's default (a share of the room) still applies and
// a wider window still gets wider panes. Geometry and keys are pure here; PaneResizer.tsx draws the handle.
import { useMemo, useState } from "react";
import type * as React from "react";
import { load, save } from "./storage.js";

export type PaneKind = "side" | "terminal" | "github" | "document" | "context";

/** The narrowest each pane may be dragged: below this its own header no longer fits its controls. */
export const PANE_MIN: Record<PaneKind, number> = { side: 320, terminal: 320, github: 340, document: 300, context: 220 };
/** The Active work detail is a reading column of short rows: wider than this only adds empty space. */
const PANE_CAP: Partial<Record<PaneKind, number>> = { context: 560 };
/** What a drag always leaves the main chat: a composer's controls and a readable line. */
export const MAIN_MIN = 360;

export type PaneWidths = Partial<Record<PaneKind, number>>;

/** How far one pane may go, given its width now and the main chat's: the chat gives up room down to MAIN_MIN. */
export function paneBounds(kind: PaneKind, width: number, mainWidth: number): { min: number; max: number } {
  const min = PANE_MIN[kind];
  const room = Math.round(width + mainWidth - MAIN_MIN);
  return { min, max: Math.max(min, Math.min(PANE_CAP[kind] ?? Infinity, room)) };
}

export function clampPane(width: number, bounds: { min: number; max: number }): number {
  return Math.round(Math.min(bounds.max, Math.max(bounds.min, width)));
}

/**
 * A key on the handle. The handle sits on the pane's left edge, so ArrowLeft moves the line left and widens the
 * pane. Enter goes back to the default (null); Shift takes the large step. Any other key is not the handle's.
 */
export function paneKey(key: string, width: number, bounds: { min: number; max: number }, shift = false): number | null | "reset" {
  if (key === "Enter") return "reset";
  if (key === "Home") return bounds.min;
  if (key === "End") return bounds.max;
  if (key !== "ArrowLeft" && key !== "ArrowRight") return null;
  return clampPane(width + (shift ? 64 : 16) * (key === "ArrowLeft" ? 1 : -1), bounds);
}

/** The CSS variables a set of widths becomes, one per pane the person has sized (`--pane-side: 640px`). */
export function paneStyle(widths: PaneWidths): React.CSSProperties {
  const style: Record<string, string> = {};
  for (const [kind, width] of Object.entries(widths)) if (typeof width === "number" && Number.isFinite(width)) style[`--pane-${kind}`] = `${width}px`;
  return style as React.CSSProperties;
}

/** Stored widths, read defensively: a hand-edited or older value is dropped rather than drawn. */
export function readPaneWidths(raw: unknown): PaneWidths {
  if (!raw || typeof raw !== "object") return {};
  const out: PaneWidths = {};
  for (const kind of Object.keys(PANE_MIN) as PaneKind[]) {
    const value = (raw as Record<string, unknown>)[kind];
    if (typeof value === "number" && Number.isFinite(value) && value >= PANE_MIN[kind] && value < 10_000) out[kind] = Math.round(value);
  }
  return out;
}

export function usePaneWidths() {
  const [widths, setWidths] = useState<PaneWidths>(() => readPaneWidths(load<unknown>("paneWidths", {})));
  const style = useMemo(() => paneStyle(widths), [widths]);
  /** A settled width (a drag's end, a key) or null for the default; saved for the next visit. */
  const commit = (kind: PaneKind, width: number | null) => setWidths((current) => {
    const next = { ...current };
    if (width === null) delete next[kind];
    else next[kind] = Math.round(width);
    save("paneWidths", Object.keys(next).length > 0 ? next : null);
    return next;
  });
  return { widths, style, commit };
}
