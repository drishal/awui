// A sheet that pours out of what opened it. The status island's pill, its bubble and the rows inside it lead to sheets
// (the branch's files, a file): such a sheet grows from the box that was pressed and is drawn back into it, on the
// island's own springs (model-pour.ts does the moving). A sheet opened from anywhere else slides in from its edge as
// before (`review-in`).
import { useLayoutEffect, useRef, useState, type RefObject } from "react";
import { usePour } from "./model-pour.js";
import { motionOff } from "./morph.js";

/** How long what was pressed can still be the start of a sheet: a file viewer is loaded on its first use. */
const KEEP_MS = 2500;
/** How long a poured sheet takes to be back in what it came from. */
export const POUR_BACK_MS = 320;

let pressed: { el: HTMLElement; at: number } | null = null;

/** What was just pressed, for the sheet it may open. The next press or key anywhere takes it back. */
export function pourFrom(el: HTMLElement | null): void {
  pressed = el && { el, at: Date.now() };
  if (!el) return;
  const forget = () => {
    if (pressed?.el === el) pressed = null;
    for (const kind of ["pointerdown", "keydown"] as const) document.removeEventListener(kind, forget, true);
  };
  for (const kind of ["pointerdown", "keydown"] as const) document.addEventListener(kind, forget, true);
}

/** The pressed control inside `root`, as the surface it is drawn on: the pill is a button on the island's own face. */
export function pressedIn(target: EventTarget | null): HTMLElement | null {
  const button = target instanceof Element ? target.closest<HTMLElement>("button") : null;
  return button?.classList.contains("island-pill") ? button.closest<HTMLElement>(".island") : button;
}

/** Whether this sheet has something to pour out of; asked once, when it mounts. */
export function usePourStart(): HTMLElement | null {
  const [start] = useState(() => (pressed && Date.now() - pressed.at < KEEP_MS && !motionOff() ? pressed.el : null));
  return start;
}

/**
 * Pour `sheet` out of `start`, and back into it while it leaves. A row that has gone meanwhile (its island was shut)
 * gives way to the island itself.
 */
export function useSheetPour(start: HTMLElement | null, sheet: RefObject<HTMLElement | null>, shell: RefObject<HTMLElement | null>, body: RefObject<HTMLElement | null>, leaving: boolean): void {
  const from = useRef(start);
  // Before the pour's own effect, which reads the box.
  useLayoutEffect(() => {
    const there = (el: HTMLElement | null) => Boolean(el?.isConnected && el.getClientRects().length > 0 && !el.closest("[inert]"));
    if (!there(from.current)) from.current = start && document.querySelector<HTMLElement>(".island");
  }, [leaving, start]);
  usePour(from, sheet, shell, body, start !== null, leaving, true);
}
