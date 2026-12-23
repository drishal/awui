// How the model picker's list moves: one highlight that glides between rows, and rows that slide to their new places
// when a search or a filter changes what is listed. Everything is measured once per change, never per frame.
import { useCallback, useLayoutEffect, useRef, type RefObject } from "react";
import { motionOff } from "./morph.js";

/** Further than this many rows, the highlight arrives where it goes instead of sweeping over everything between. */
const SWEEP_ROWS = 3;
/** The most rows worth moving (a screenful), and how far one may come from. */
const MOST = 14;
const REACH = 130;

/** Bring `row` into the list's own view and move nothing else: `scrollIntoView` would scroll a pane behind the menu too. */
export function reveal(list: HTMLElement, row: HTMLElement, middle = false): void {
  const head = Number.parseFloat(getComputedStyle(list).scrollPaddingTop) || 0;
  const top = row.offsetTop;
  const bottom = top + row.offsetHeight;
  if (middle) list.scrollTop = top - (list.clientHeight - row.offsetHeight) / 2;
  else if (top - head < list.scrollTop) list.scrollTop = top - head;
  else if (bottom + 6 > list.scrollTop + list.clientHeight) list.scrollTop = bottom + 6 - list.clientHeight;
}

/** Keep `face` on the row with id `rowId`. Runs after every commit that could move it (`layout` names them). */
export function useRowHighlight(face: RefObject<HTMLElement | null>, rowId: string | null, layout: unknown): void {
  const last = useRef<{ top: number; height: number } | null>(null);
  useLayoutEffect(() => {
    const el = face.current;
    if (!el) {
      last.current = null;
      return;
    }
    const row = rowId ? document.getElementById(rowId) : null;
    if (!row) {
      el.hidden = true;
      last.current = null;
      return;
    }
    const to = { top: row.offsetTop, height: row.offsetHeight };
    const from = last.current;
    last.current = to;
    if (from && from.top === to.top && from.height === to.height && !el.hidden) return;
    const far = from === null || Boolean(el.hidden) || Math.abs(from.top - to.top) > to.height * (SWEEP_ROWS + 0.5);
    el.hidden = false;
    el.classList.toggle("is-placing", far);
    el.style.transform = `translateY(${to.top}px)`;
    el.style.height = `${to.height}px`;
    if (!far) return;
    // Commit the place before the transition comes back, so the next move glides from here.
    void el.offsetWidth;
    el.classList.remove("is-placing");
    if (from && !motionOff()) el.animate([{ opacity: 0.2 }, { opacity: 1 }], { id: "model-face", duration: 120, easing: "ease-out" });
  }, [face, rowId, layout]);
}

/**
 * Rows that slide when what is listed changes. Call the returned `mark` just before the change; once `epoch` has moved,
 * each row still in view slides from where it was, and a new one fades in. Rows that go are gone at once.
 */
export function useRowFlow(list: RefObject<HTMLElement | null>, epoch: unknown): () => void {
  const held = useRef<Map<string, number> | null>(null);
  const inView = useCallback((): Array<[HTMLElement, number]> => {
    const el = list.current;
    if (!el) return [];
    const out: Array<[HTMLElement, number]> = [];
    const [from, to] = [el.scrollTop, el.scrollTop + el.clientHeight];
    for (const row of el.querySelectorAll<HTMLElement>("[data-model]")) {
      const top = row.offsetTop;
      if (top + row.offsetHeight < from) continue;
      if (top > to || out.length === MOST) break;
      out.push([row, top - from]);
    }
    return out;
  }, [list]);
  const mark = useCallback(() => {
    held.current = motionOff() ? null : new Map(inView().reverse().map(([row, top]) => [row.dataset.model!, top]));
  }, [inView]);
  useLayoutEffect(() => {
    const before = held.current;
    held.current = null;
    if (!before || !list.current) return;
    list.current.scrollTop = 0;
    for (const [row, top] of inView()) {
      for (const running of row.getAnimations()) if (running.id === "model-flow") running.cancel();
      const was = before.get(row.dataset.model!);
      if (was === undefined || Math.abs(was - top) > REACH) row.animate([{ opacity: 0 }, { opacity: 1 }], { id: "model-flow", duration: 120, easing: "ease-out" });
      else if (Math.abs(was - top) >= 1) row.animate([{ transform: `translateY(${was - top}px)` }, { transform: "none" }], { id: "model-flow", duration: 180, easing: "cubic-bezier(0.16, 1, 0.3, 1)" });
    }
  }, [list, epoch, inView]);
  return mark;
}
