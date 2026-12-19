// The Context presentation decision, kept apart from the snapshot selectors in context-panel.ts.
// One saved open intent becomes an in-flow column wherever the measured free row can hold it.
// A narrow row gets a separate modal sheet; work owns the same right slot without changing intent.
// This file has no React or DOM dependencies so the exact 603/604 and 819/820 boundaries are testable.
import { DOCK_GAP, MAIN_MIN } from "./pane-widths.js";

export type ContextPresentation = "closed" | "column" | "sheet";
export interface ContextWindow {
  /** Logical window width, including portrait and rotated screens. */
  viewportWidth: number;
  /** Actual row free after the left navigation, before Context takes any space. */
  availableWidth: number;
  /** The saved desktop request. */
  contextOpen: boolean;
  /** Whether the transient right-slot selection is Context rather than a mounted work pane. */
  contextSelected?: boolean;
}

export interface ContextSurface {
  presentation: ContextPresentation;
  /** Work temporarily conceals the saved column; closing it restores Context. */
  suspended: boolean;
  reason: "column" | "narrow" | "occupied" | null;
}

/** 360 main + 220 Context + the 12px gutter + the 12px end inset. */
export const CONTEXT_ROW_MIN = MAIN_MIN + 220 + DOCK_GAP * 2;

export function contextSurfaceAt(window: ContextWindow): ContextSurface {
  if (window.viewportWidth < 820 || window.availableWidth < CONTEXT_ROW_MIN) return { presentation: "sheet", suspended: false, reason: "narrow" };
  if (!window.contextOpen) return { presentation: "closed", suspended: false, reason: null };
  if (window.contextSelected === false) return { presentation: "closed", suspended: true, reason: "occupied" };
  return { presentation: "column", suspended: false, reason: "column" };
}

/** The saved boolean is unaffected by viewport suspension or by work temporarily owning the slot. */
export function nextContextOpen(current: boolean, command: "open" | "close" | "toggle"): boolean {
  return command === "open" ? true : command === "close" ? false : !current;
}

/** The Context column's border-box width. A stale saved width clamps only for this layout. */
export function contextColumnWidth({ viewportWidth, availableWidth, requested }: { viewportWidth: number; availableWidth: number; requested?: number | null }): number {
  const wanted = requested ?? Math.min(280, Math.max(240, Math.round(viewportWidth * 0.2)));
  return Math.round(Math.max(220, Math.min(560, availableWidth - 384, wanted)));
}
