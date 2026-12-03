// The chat header's icons in the order the person put them. The row (document, terminal, GitHub, the Active work
// rail, the chat beside, Commands, the chat menu) drags into any order, as the tab strip does, and keeps it per
// browser. Not every icon shows in every chat (no project, no menu, a narrow window), so a move is made among the
// icons on screen and written back into the whole order with the hidden ones left where they were. A stored order
// is read defensively: an unknown id is dropped and an icon added later joins at its default place. Pure; App.tsx
// draws the row and HeaderTools does the drag.
import { useState } from "react";
import { load, save } from "./storage.js";

export type HeaderTool = "document" | "terminal" | "github" | "context" | "split" | "commands" | "menu";

/** The order a fresh browser draws: the project's tools, the two panes, then what takes a typed word or a menu. */
export const HEADER_DEFAULT: readonly HeaderTool[] = ["document", "terminal", "github", "context", "split", "commands", "menu"];

/** A stored order made whole: known ids once each in their stored order, any missing one put back at its default place. */
export function readHeaderOrder(raw: unknown): HeaderTool[] {
  const known = new Set<string>(HEADER_DEFAULT);
  const out: HeaderTool[] = [];
  if (Array.isArray(raw)) for (const id of raw) if (typeof id === "string" && known.has(id) && !out.includes(id as HeaderTool)) out.push(id as HeaderTool);
  for (const [i, id] of HEADER_DEFAULT.entries()) {
    if (out.includes(id)) continue;
    // After the default neighbour it follows, so a new icon lands beside the one it was designed to sit by.
    const before = HEADER_DEFAULT.slice(0, i).reverse().find((prev) => out.includes(prev));
    out.splice(before ? out.indexOf(before) + 1 : 0, 0, id);
  }
  return out;
}

export function sameOrder(a: readonly HeaderTool[], b: readonly HeaderTool[]): boolean {
  return a.length === b.length && a.every((id, i) => id === b[i]);
}

/**
 * The whole order after the shown icon at `from` moves to `to` among the `shown` ones (both indexes into `shown`).
 * The shown icons keep the slots they held in the whole order and are dealt back into them in their new order, so a
 * hidden icon never jumps. The same array back when nothing would change.
 */
export function moveShown(order: readonly HeaderTool[], shown: readonly HeaderTool[], from: number, to: number): readonly HeaderTool[] {
  const target = Math.max(0, Math.min(shown.length - 1, to));
  if (from < 0 || from >= shown.length || target === from) return order;
  const moved = shown.slice();
  const [id] = moved.splice(from, 1);
  if (!id) return order;
  moved.splice(target, 0, id);
  const visible = new Set(shown);
  let next = 0;
  return order.map((tool) => (visible.has(tool) ? (moved[next++] ?? tool) : tool));
}

/** Where an icon sat when a drag began (px, viewport). */
export interface ToolRect {
  left: number;
  width: number;
}

/**
 * The slot a dragged icon would drop into: how many of the others end up left of it, `dx` px from where it began. An
 * icon on its right is passed once the dragged middle reaches its middle (the drag's clamp stops exactly there, so
 * the far end is reachable); one on its left only once the middle is past it.
 */
export function toolSlot(rects: readonly ToolRect[], from: number, dx: number): number {
  const mine = rects[from];
  if (!mine) return from;
  const middle = mine.left + mine.width / 2 + dx;
  let slot = 0;
  rects.forEach((r, i) => {
    const theirs = r.left + r.width / 2;
    if ((i < from && theirs < middle) || (i > from && theirs <= middle)) slot++;
  });
  return slot;
}

/** The drag kept inside the row: its middle may reach the outer icons' middles, never past them. */
export function clampToolDrag(rects: readonly ToolRect[], from: number, dx: number): number {
  const mine = rects[from];
  const first = rects[0];
  const last = rects[rects.length - 1];
  if (!mine || !first || !last) return 0;
  const middle = mine.left + mine.width / 2;
  return Math.max(first.left + first.width / 2 - middle, Math.min(last.left + last.width / 2 - middle, dx));
}

/**
 * How far icon `i` slides while the icon at `from` is held over slot `to`: the ones it passes step aside by the
 * dragged icon's width plus the row's gap, toward where it came from; the rest stay.
 */
export function toolShift(rects: readonly ToolRect[], i: number, from: number, to: number): number {
  const mine = rects[from];
  if (!mine || i === from) return 0;
  const a = rects[0];
  const b = rects[1];
  const gap = a && b ? Math.max(0, b.left - (a.left + a.width)) : 0;
  const step = mine.width + gap;
  if (from < to && i > from && i <= to) return -step;
  if (to < from && i >= to && i < from) return step;
  return 0;
}

export function useHeaderOrder() {
  const [order, setOrder] = useState<readonly HeaderTool[]>(() => readHeaderOrder(load<unknown>("headerOrder", null)));
  const store = (next: readonly HeaderTool[]) => {
    setOrder(next);
    // The default is not stored, so a later change to the default reaches a browser that never moved anything.
    save("headerOrder", sameOrder(next, HEADER_DEFAULT) ? null : next);
  };
  return {
    order,
    /** Whether the person has moved anything (the reset is offered only then). */
    custom: !sameOrder(order, HEADER_DEFAULT),
    move: (shown: readonly HeaderTool[], from: number, to: number) => {
      const next = moveShown(order, shown, from, to);
      if (next !== order) store(next);
    },
    reset: () => store(HEADER_DEFAULT),
  };
}
