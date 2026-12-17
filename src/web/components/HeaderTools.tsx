// The chat header's icon row, in the person's order (header-order.ts). An icon drags sideways to a new place, as a
// tab does in the strip: a few px of movement before it lifts, so a click is still a click; the lifted icon follows
// the pointer and the ones it passes step aside on the spring; Escape lets go without moving it. Alt+Shift+←/→ moves
// the focused icon by one. A pointer drop glides each surviving icon from where it was drawn to its new place
// for 180 ms (FLIP); keyboard and assistive reorders are immediate, as are reduced-motion drops.
// Each icon sits in a `.head-tool` slot that carries the drag's transform; the button inside keeps its own press
// scale. An icon the stylesheet hides (a narrow window folds the project tools into the chat menu) has no box, so it
// takes no part in a drag and keeps its place in the stored order.
import { useLayoutEffect, useRef, useState, type KeyboardEvent, type PointerEvent, type ReactNode } from "react";
import { clampToolDrag, toolShift, toolSlot, type HeaderTool, type ToolRect } from "../header-order.js";
import { motionOff } from "../morph.js";

interface Props {
  order: readonly HeaderTool[];
  /** What each icon draws; an id with nothing here is not shown in this chat. */
  items: Partial<Record<HeaderTool, ReactNode>>;
  /** Move the shown icon at `from` to `to` (both indexes among `shown`). */
  onMove: (shown: readonly HeaderTool[], from: number, to: number) => void;
}

interface Press {
  id: number;
  x: number;
  from: number;
  shown: HeaderTool[];
  rects: ToolRect[];
  started: boolean;
}

/** The slots on screen now, in DOM order, with the icons the stylesheet hides left out. */
function slotsOf(row: HTMLElement | null): HTMLElement[] {
  return Array.from(row?.querySelectorAll<HTMLElement>(":scope > .head-tool") ?? []).filter((slot) => slot.offsetWidth > 0);
}

/** Pointers and keys inside an open menu (the chat menu hangs from its slot) are the menu's, never a drag. */
function inMenu(target: EventTarget | null): boolean {
  return target instanceof Element && target.closest(".menu-list, .menu-backdrop") !== null;
}

export function HeaderTools({ order, items, onMove }: Props) {
  const row = useRef<HTMLDivElement>(null);
  const press = useRef<Press | null>(null);
  const swallowClick = useRef(false);
  const [drag, setDrag] = useState<{ from: number; dx: number; to: number; rects: ToolRect[]; shown: HeaderTool[] } | null>(null);
  const shownIds = order.filter((id) => items[id] !== undefined);
  const key = shownIds.join(" ");

  // Where each icon was drawn before this order, read while the old layout (and a drag's transforms) are still on
  // screen: the render that brings a new order is the last moment the old boxes exist. Only a reorder of the same
  // icons glides; an icon appearing or leaving (the chat beside opening) is not a move.
  const lastKey = useRef(key);
  const before = useRef<Map<string, number> | null>(null);
  /** Only pointer-driven reorders glide. Keyboard and assistive input changes the order in place. */
  const glideOrder = useRef(true);
  if (lastKey.current !== key) {
    const was = new Set(lastKey.current.split(" "));
    const sameSet = was.size === shownIds.length && shownIds.every((id) => was.has(id));
    before.current = sameSet ? new Map(slotsOf(row.current).map((slot) => [slot.dataset.tool ?? "", slot.getBoundingClientRect().left])) : null;
    lastKey.current = key;
  }
  /** The icon to focus once the row is redrawn: React moves its element, which drops focus. */
  const refocus = useRef<HeaderTool | null>(null);

  useLayoutEffect(() => {
    const was = before.current;
    before.current = null;
    const focus = refocus.current;
    refocus.current = null;
    if (focus) row.current?.querySelector<HTMLElement>(`.head-tool[data-tool="${focus}"] button`)?.focus();
    if (!was || motionOff() || !glideOrder.current) return;
    const lead = getComputedStyle(row.current ?? document.documentElement).getPropertyValue("--dur-lead").trim() || "180ms";
    const duration = Number.parseFloat(lead) * (lead.endsWith("ms") ? 1 : 1000);
    for (const slot of slotsOf(row.current)) {
      const from = was.get(slot.dataset.tool ?? "");
      if (from === undefined) continue;
      const dx = Math.round(from - slot.getBoundingClientRect().left);
      if (dx === 0) continue;
      const easing = getComputedStyle(slot).getPropertyValue("--spring").trim() || "ease-out";
      slot.animate([{ transform: `translateX(${dx}px)` }, { transform: "none" }], { duration, easing, id: "header-tool-glide" });
    }
  }, [key]);

  const cancel = () => {
    press.current = null;
    glideOrder.current = false;
    setDrag(null);
  };

  const onPointerDown = (e: PointerEvent<HTMLDivElement>) => {
    swallowClick.current = false;
    if (e.button !== 0 || inMenu(e.target)) return;
    const slot = (e.target as Element).closest<HTMLElement>(".head-tool");
    const slots = slotsOf(row.current);
    const from = slot ? slots.indexOf(slot) : -1;
    if (from < 0 || slots.length < 2) return;
    // Boxes without a running glide's transform would be truer, but a press during a glide is rare and the drop
    // glides from wherever the icon is drawn anyway.
    const rects = slots.map((s) => {
      const r = s.getBoundingClientRect();
      return { left: r.left, width: r.width };
    });
    press.current = { id: e.pointerId, x: e.clientX, from, shown: slots.map((s) => s.dataset.tool as HeaderTool), rects, started: false };
  };

  const onPointerMove = (e: PointerEvent<HTMLDivElement>) => {
    const p = press.current;
    if (!p || p.id !== e.pointerId) return;
    if (!p.started) {
      if (Math.abs(e.clientX - p.x) < 5) return;
      p.started = true;
      e.currentTarget.setPointerCapture(e.pointerId);
    }
    const dx = clampToolDrag(p.rects, p.from, e.clientX - p.x);
    setDrag({ from: p.from, dx, to: toolSlot(p.rects, p.from, dx), rects: p.rects, shown: p.shown });
  };

  const onPointerUp = (e: PointerEvent<HTMLDivElement>) => {
    const p = press.current;
    if (!p || p.id !== e.pointerId) return;
    press.current = null;
    if (!p.started) return;
    // The click that follows a drag's release is not a click on the icon.
    swallowClick.current = true;
    const to = drag?.to ?? p.from;
    setDrag(null);
    if (to !== p.from) onMove(p.shown, p.from, to);
  };

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (inMenu(e.target)) return;
    if (e.key === "Escape" && press.current?.started) {
      e.preventDefault();
      e.stopPropagation();
      cancel();
      return;
    }
    if (!e.altKey || !e.shiftKey || e.ctrlKey || e.metaKey || (e.key !== "ArrowLeft" && e.key !== "ArrowRight")) return;
    const slot = (e.target as Element).closest<HTMLElement>(".head-tool");
    const slots = slotsOf(row.current);
    const from = slot ? slots.indexOf(slot) : -1;
    if (from < 0) return;
    e.preventDefault();
    e.stopPropagation();
    const shown = slots.map((s) => s.dataset.tool as HeaderTool);
    glideOrder.current = false;
    const to = from + (e.key === "ArrowRight" ? 1 : -1);
    if (to < 0 || to >= shown.length) return;
    refocus.current = shown[from] ?? null;
    onMove(shown, from, to);
  };

  return (
    <div
      ref={row}
      className={`head-group head-tools${drag ? " is-dragging" : ""}`}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={(e) => {
        if (press.current?.id === e.pointerId) cancel();
      }}
      onClickCapture={(e) => {
        if (!swallowClick.current) return;
        swallowClick.current = false;
        e.stopPropagation();
        e.preventDefault();
      }}
      onKeyDown={onKeyDown}
    >
      {shownIds.map((id) => {
        // Counted among the icons on screen when the drag began, which is what its boxes are.
        const i = drag ? drag.shown.indexOf(id) : -1;
        const lifted = drag !== null && drag.from === i;
        const shift = !drag || i < 0 ? 0 : lifted ? drag.dx : toolShift(drag.rects, i, drag.from, drag.to);
        return (
          <span key={id} className={`head-tool${lifted ? " is-lifted" : ""}`} data-tool={id} style={shift !== 0 ? { transform: `translateX(${shift}px)` } : undefined}>
            {items[id]}
          </span>
        );
      })}
    </div>
  );
}
