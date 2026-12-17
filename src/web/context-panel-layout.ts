// The Context presentation decision, kept apart from the snapshot selectors in context-panel.ts:
// closed → floating → pinned, with the phone sheet a separate mode. The float is always explicit.
// This file has no React or DOM dependencies so the exact 819/820 and 1179/1180 boundaries and
// suspend/demote rules are testable without standing up a server.
import { DOCK_GAP, MAIN_MIN, SPLIT_MIN } from "./pane-widths.js";

export type ContextMode = "closed" | "floating" | "pinned";
export type ContextPresentation = ContextMode | "sheet";
export interface ContextWindow {
  /** Logical window width, including portrait and rotated screens. */
  viewportWidth: number;
  /** Actual row free after the sidebar and other occupied columns. */
  availableWidth: number;
  /** The open layout's intent; the sheet lives in its own state. */
  context: ContextMode;
  /** Terminal, GitHub, the document reader or a chat beside owns the workspace. */
  workOpen: boolean;
  viewerOpen: boolean;
}

export interface ContextSurface {
  presentation: ContextPresentation;
  rail: boolean;
  pinEnabled: boolean;
  suspended: boolean;
  reason: "wide" | "narrow" | "crowded" | "occupied" | "suspended" | null;
  /** Reference geometry of the floating card inside the work area, never a screen-space guess. */
  width: number;
  right: number;
}

/** Below 1180 or where a dock would leave the main transcript too narrow, a pin reads as a float. */
export function contextSurfaceAt(window: ContextWindow): ContextSurface {
  if (window.viewportWidth < 820) return { presentation: "sheet", rail: false, pinEnabled: false, suspended: false, reason: "narrow", width: window.viewportWidth, right: 0 };
  const occupied = window.workOpen || window.viewerOpen;
  const suspended = window.context === "pinned" && occupied;
  // Minima are independent of the requested width: both the transcript and the dock must fit before pinning.
  const tooNarrow = window.viewportWidth < SPLIT_MIN || window.availableWidth < MAIN_MIN + DOCK_GAP * 3 + 220;
  const presentation: ContextPresentation = suspended ? "closed" : window.context === "pinned" && tooNarrow ? "floating" : window.context;
  return {
    presentation,
    rail: window.viewportWidth >= SPLIT_MIN && !occupied && window.context !== "pinned",
    pinEnabled: !occupied && !tooNarrow,
    suspended,
    reason: suspended ? "suspended" : tooNarrow ? (window.viewportWidth < SPLIT_MIN ? "narrow" : "crowded") : occupied ? "occupied" : "wide",
    width: Math.min(320, Math.max(0, window.availableWidth - DOCK_GAP * 2)),
    right: DOCK_GAP,
  };
}

/** Public words on the disabled dock control, shared by the accessible description and title. */
export function pinReason(surface: ContextSurface): string | null {
  if (surface.pinEnabled) return null;
  if (surface.reason === "suspended") return "Suspended while another pane is open";
  if (surface.reason === "occupied") return "Close the other pane to dock";
  if (surface.reason === "narrow") return "Docking needs a wider window";
  if (surface.reason === "crowded") return "Docking needs more room for chat";
  return null;
}

/** Follow media/work changes. An explicit float replaces suspended pin intent, and demotion never re-pins later. */
export function nextContextMode({ viewportWidth, availableWidth, context, workOpen, viewerOpen, pinnedIntent, command }: ContextWindow & { pinnedIntent: boolean; command?: "close" | "demote" | "peek" }): ContextMode {
  if (command === "close") return "closed";
  const surface = contextSurfaceAt({ viewportWidth, availableWidth, context, workOpen, viewerOpen });
  // A deliberate peek replaces the suspended intent. Opening work by itself does not restore anything.
  if (command === "peek") return "floating";
  if (command === "demote" && context === "pinned") return "floating";
  if (surface.suspended) {
    if (!pinnedIntent && context === "pinned") return "floating";
    return "closed";
  }
  // Work just closed: restore only a suspended pin, never a pin already demoted for a narrower window.
  if (pinnedIntent && surface.presentation !== "sheet" && surface.pinEnabled) return "pinned";
  if (surface.presentation === "pinned") return "pinned";
  if (context === "pinned") return "floating";
  return context;
}

/** A rail, a float or a pinned card is mounted from an explicit open state only. */
export function hasContextPane(surface: ContextSurface, { explicitOpen, sideOpen, hasStatus = false }: { explicitOpen: boolean; sideOpen: boolean; hasStatus?: boolean }): boolean {
  if (sideOpen) return false;
  // Status contents extend the badge and become a card after an explicit open; activity never opens one itself.
  if (hasStatus && !explicitOpen) return false;
  return explicitOpen || surface.presentation === "pinned" || surface.presentation === "floating";
}

/** A new workspace closes a transient float but retains a suspended pin to restore after its last work pane closes. */
export function closeContextForWork({ context, pinnedIntent }: { context: ContextMode; pinnedIntent: boolean }): ContextMode {
  return context === "pinned" && pinnedIntent ? "floating" : "closed";
}

/** Pin and unpin keep the same ContextPanel tree. Closing clears the intent. The transition belongs to slice 4. */
export function toggleContextPin({ context, pinned }: { context: ContextMode; pinned: boolean }, pin: boolean): { context: ContextMode; pinned: boolean } {
  if (pin) return { context: pinned ? context : "pinned", pinned: true };
  if (context === "pinned") return { context: "floating", pinned: false };
  return { context: "closed", pinned: false };
}
