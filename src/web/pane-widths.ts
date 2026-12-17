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
/** The notice stack's existing gap, shared by the inset dock row: one scale constant, not a new token. */
export const DOCK_GAP = 12;
/** A chat beside the main chat is a split view, not a glance; it keeps the existing 1180px breakpoint. */
export const SPLIT_MIN = 1180;

export type PaneWidths = Partial<Record<PaneKind, number>>;

export interface DockRequest {
  kind: PaneKind;
  /** The requested border-box width. A stale stored number is clamped for this layout only, never written back. */
  width: number;
  minimum: number;
  /** The newest activation wins if all requested panes cannot keep a useful main column beside them. */
  activeAt?: number;
}

export interface PaneLayout {
  main: number;
  /** The row's existing defaults leave MAIN_MIN here; a resized main pane may consume more. */
  gapsBefore: number[];
  docks: Array<{ kind: PaneKind; x: number; width: number }>;
  hidden: PaneKind[];
  trailingGap: number;
}

/**
 * Inset dock geometry in CSS pixels. Each requested width is a border-box width, excluding the 12px of air
 * around it. Fit the minima before shrinking the requested widths. A context peek is not one of these requests:
 * it overlays the work area and leaves this row unchanged. `viewportWidth` decides only whether a phone permits
 * a split at all; `availableWidth` is the real free row, after the sidebar has taken its space.
 */
export function layoutPanes({ viewportWidth, availableWidth, mainMinimum, panes }: { viewportWidth: number; availableWidth: number; mainMinimum: number; panes: readonly DockRequest[] }): PaneLayout {
  const hidden = panes.map((pane) => pane.kind);
  if (viewportWidth < 820 || panes.length === 0 || availableWidth <= 0) return { main: Math.max(0, availableWidth), gapsBefore: [], docks: [], hidden, trailingGap: 0 };
  const floor = Math.max(MAIN_MIN, mainMinimum);
  let shown = panes.filter((pane) => viewportWidth >= SPLIT_MIN || pane.kind !== "side");
  // Newer activation wins at equal absence, not the newest kind alphabetically. Explicit DOM order is a
  // different concern (work before document before side before the context dock) retained in the caller's list.
  const activeAt = (pane: DockRequest) => pane.activeAt ?? -panes.indexOf(pane);
  // A single narrow work pane reserves its own minimum plus outer edges, not the transcript on top of it.
  // Close returns the transcript; below the normal split minimum one workspace takes the work area alone.
  const fitMinima = (list: readonly DockRequest[]) => availableWidth >= MAIN_MIN + list.reduce((sum, pane) => sum + pane.minimum, 0) + DOCK_GAP * (list.length + 1) || (list.length === 1 && list[0]!.minimum + DOCK_GAP * 2 <= availableWidth);
  // The Context dock suspends rather than evicting a workspace; its explicit float remains an overlay elsewhere.
  if (shown.length > 1 && shown.some((pane) => pane.kind === "context") && !fitMinima(shown)) shown = shown.filter((pane) => pane.kind !== "context");
  while (shown.length > 1 && !fitMinima(shown)) {
    let oldest = 0;
    for (let at = 1; at < shown.length; at += 1) {
      if (activeAt(shown[at]!) < activeAt(shown[oldest]!)) oldest = at;
    }
    shown.splice(oldest, 1);
  }
  const widths = shown.map((pane) => ({ pane, width: Math.max(pane.minimum, Math.min(pane.kind === "context" ? 560 : Infinity, pane.width)) }));
  let overage = Math.max(0, floor - (availableWidth - widths.reduce((sum, item) => sum + item.width, 0) - DOCK_GAP * (shown.length + 1)));
  let growable = widths.reduce((sum, item) => sum + item.width - item.pane.minimum, 0);
  for (const item of widths) {
    if (growable <= 0 || overage <= 0) break;
    const reduction = Math.min(item.width - item.pane.minimum, overage * (item.width - item.pane.minimum) / growable);
    item.width -= reduction;
    overage -= reduction;
    growable -= item.width - item.pane.minimum;
  }
  const main = Math.max(0, availableWidth - widths.reduce((sum, item) => sum + item.width, 0) - DOCK_GAP * (shown.length + 1));
  let x = main + DOCK_GAP;
  const docks = widths.map(({ pane, width }) => {
    const dock = { kind: pane.kind, x, width };
    x += width + DOCK_GAP;
    return dock;
  });
  return { main, gapsBefore: docks.map(() => DOCK_GAP), docks, hidden: panes.filter((pane) => !shown.includes(pane)).map((pane) => pane.kind), trailingGap: shown.length > 0 ? DOCK_GAP : 0 };
}

/** The context dock's actual width, whether suspended by a work pane, or 40px for the still-allocated shortcut rail. */
export function contextDockWidth({ viewportWidth, availableWidth, context, workOpen }: { viewportWidth: number; availableWidth: number; context: "closed" | "floating" | "pinned"; workOpen: boolean }): number {
  if (viewportWidth < SPLIT_MIN || workOpen) return 0;
  if (context === "floating") return 40;
  if (context !== "pinned") return 0;
  const width = Math.min(560, Math.max(220, Math.min(280, Math.max(240, viewportWidth * 0.20))));
  // The context pin requires a second 360px main, 12px inside each edge and a single gutter at each boundary.
  return availableWidth >= MAIN_MIN + width + DOCK_GAP * 3 ? width : 0;
}

/** Clamp the saved context dock width for a real split. Empty output means float instead; persist nothing. */
export function clampDockWidths({ availableWidth, mainWidth, contextWidth, panes }: { availableWidth: number; mainWidth: number; contextWidth: number; panes: readonly DockRequest[] }): { context: number; terminal: number } {
  const terminal = panes.find((pane) => pane.kind === "terminal")?.width ?? 0;
  const remaining = availableWidth - Math.max(MAIN_MIN, mainWidth) - terminal - DOCK_GAP * 3;
  return { context: remaining >= 220 ? Math.min(560, Math.max(220, Math.min(contextWidth, remaining))) : 0, terminal };
}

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
