// Small shared React hooks: the ticker behind live timestamps, and the
// outside-pointerdown / Escape dismissal shared by every popover.
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { VIEW_SLIDE_MS, VIEW_SLIDE_OFFSET, viewSlideDirection } from "./view-slide.js";
import { startAlignedTimer } from "./aligned-clock.js";
import { fluidEffectsOn } from "./capillary.js";
import { flightOf } from "./morph.js";

/** A ticking clock for "2m ago" style labels; paused while `enabled` is false. */
export function useNow(enabled: boolean, intervalMs = 1000): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!enabled) return;
    return startAlignedTimer(() => setNow(Date.now()), intervalMs);
  }, [enabled, intervalMs]);
  return now;
}

/**
 * A callback with one identity for the component's lifetime that always calls the newest closure.
 * Components wrapped in React.memo can keep the same prop while an event still reads current state.
 */
export function useLatestCallback<Args extends unknown[], Result>(fn: (...args: Args) => Result): (...args: Args) => Result {
  const latest = useRef(fn);
  latest.current = fn;
  return useCallback((...args: Args) => latest.current(...args), []);
}

/** How long a popover's furl plays before it unmounts: covers the 140 ms popup leave, with a frame of margin. */
export const LEAVE_MS = 160;

/**
 * A sheet that closes by leaving: `close()` marks it `leaving` (the stylesheet's `.is-leaving` runs the way out,
 * and the sheet goes inert so nothing is clicked on its way), and `onClose` runs once the furl has played. Closing
 * twice is one close (`ms` for a way out that takes longer than a furl), and with reduced motion it is at once. Unmounting first cancels the timer.
 */
export function useSheetClose(onClose: () => void, ms = LEAVE_MS): { leaving: boolean; close: () => void } {
  const [leaving, setLeaving] = useState(false);
  const timer = useRef<number | undefined>(undefined);
  const latest = useRef(onClose);
  latest.current = onClose;
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const close = () => {
    if (timer.current !== undefined) return;
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      latest.current();
      return;
    }
    setLeaving(true);
    timer.current = window.setTimeout(() => latest.current(), ms);
  };
  return { leaving, close };
}

/**
 * Keep a popover mounted briefly after `open` goes false so its closing furl
 * (an `.is-leaving` animation) can play: `render` stays true for LEAVE_MS with
 * `leaving` set, then both go false. Reopening inside the window cancels it.
 */
export function useLeave(open: boolean, ms = LEAVE_MS): { render: boolean; leaving: boolean } {
  const [render, setRender] = useState(open);
  const timer = useRef<number | undefined>(undefined);
  // Opening mounts in the same commit (focus and layout effects see the panel at once);
  // only the unmount waits, so the furl can play. Reopening inside that window cancels the timer.
  if (open && !render) setRender(true);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  useEffect(() => {
    window.clearTimeout(timer.current);
    if (!open && render) {
      timer.current = window.setTimeout(() => setRender(false), ms);
    }
  }, [open, render, ms]);
  // Derive the leave in this commit rather than from a later effect. `open && !render`
  // is one render while a prior unmount completes, and must not animate as a leave.
  return { render, leaving: !open && render };
}

/** How long a pane's arrival is marked: the open spring (--dur-spring) with a frame of margin, then it is plain again. */
const ARRIVE_MS = 420;

/**
 * A pane beside the chat (the document reader, the terminal, the chat beside, the context panel) that a person opens
 * and closes. `render` keeps it mounted through its exit, `value` is the last open value (so a leaving pane still draws
 * what it showed), and `motion` is the class it wears: ` is-pane-in` for the open spring right after it was opened,
 * ` is-pane-out` for the quick exit (motion.css), and nothing otherwise. Only a change from shut to open arrives: a
 * pane that is open from the first render (a restored layout) or remounts while open (another document, another chat)
 * appears in place, as content loaded at once never animates.
 */
export function usePane<T>(value: T | null): { render: boolean; value: T | null; motion: "" | " is-pane-in" | " is-pane-out" } {
  const open = value !== null;
  const { render, leaving } = useLeave(open);
  const last = useRef(value);
  if (value !== null) last.current = value;
  const [shown, setShown] = useState(open);
  const [arriving, setArriving] = useState(false);
  // Read in render, as useLeave does: the commit that opens the pane is the one that marks it arriving.
  if (open !== shown) {
    setShown(open);
    setArriving(open);
  }
  useEffect(() => {
    if (!arriving) return;
    const timer = window.setTimeout(() => setArriving(false), ARRIVE_MS);
    return () => window.clearTimeout(timer);
  }, [arriving]);
  return { render, value: open ? value : render ? last.current : null, motion: leaving ? " is-pane-out" : arriving ? " is-pane-in" : "" };
}

export interface DismissOptions {
  /** Close on Escape. Off by default: not every surface is keyboard-dismissed. */
  escape?: boolean;
  /** Close on pointerdown outside `ref`. On by default. */
  outside?: boolean;
  /** Optional return target for Escape; pointer-outside keeps its own focus destination. */
  escapeFocus?: () => void;
}

/**
 * Dismiss an open popover: pointerdown outside the element and, when opted in,
 * Escape on the capture phase, so the nearest popover wins before a parent surface.
 */
export function useDismiss<T extends HTMLElement>(
  ref: RefObject<T | null>,
  open: boolean,
  onClose: () => void,
  { escape = false, outside = true, escapeFocus }: DismissOptions = {},
): void {
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  const escapeFocusRef = useRef(escapeFocus);
  escapeFocusRef.current = escapeFocus;
  useEffect(() => {
    if (!open) return;
    // A sheet opened from the popover stands over it, and has its own Escape and presses until it is shut. The sheets already
    // up when the popover opened are the ones it lives in (`ref` may be a stand-in that only knows `contains`, so it is not asked).
    const under = new Set(document.querySelectorAll("dialog:modal"));
    const covered = () => [...document.querySelectorAll("dialog:modal")].some((sheet) => !under.has(sheet));
    const onDown = outside
      ? (e: PointerEvent) => {
          if (covered()) return;
          if (ref.current && !ref.current.contains(e.target as Node)) onCloseRef.current();
        }
      : null;
    const onKey = escape
      ? (e: KeyboardEvent) => {
          if (e.key !== "Escape" || covered()) return;
          // The topmost popover owns Escape: without this, a native <dialog>'s cancel
          // would close the dialog underneath the picker that just closed.
          e.preventDefault();
          if (escapeFocusRef.current) e.stopPropagation();
          escapeFocusRef.current?.();
          onCloseRef.current();
        }
      : null;
    if (onDown) document.addEventListener("pointerdown", onDown);
    if (onKey) document.addEventListener("keydown", onKey, true);
    return () => {
      if (onDown) document.removeEventListener("pointerdown", onDown);
      if (onKey) document.removeEventListener("keydown", onKey, true);
    };
  }, [ref, open, escape, outside]);
}

/**
 * Slide a list in when its view changes, from the side the change goes (the
 * sidebar's all-projects list and a focused folder are the two views). Layout
 * timing, so the first painted frame is the slide's start rather than a flash
 * of the new list in place. Scroll goes back to the top with the slide: a
 * folder opens at its newest session, not at wherever the last list was.
 */
export function useViewSlide(ref: RefObject<HTMLElement | null>, view: string): void {
  const previous = useRef<string | null>(null);
  useLayoutEffect(() => {
    const before = previous.current;
    previous.current = view;
    const el = ref.current;
    if (!el || before === null || before === view) return;
    el.scrollTop = 0;
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    const forward = viewSlideDirection(before, view) === "forward";
    const from = forward ? VIEW_SLIDE_OFFSET : -VIEW_SLIDE_OFFSET;
    // Switching again before the last slide ends: start from the top, not mid-flight.
    for (const running of el.getAnimations()) running.cancel();
    el.animate(
      [
        { opacity: 0.3, transform: `translateX(${from}px)` },
        { opacity: 1, transform: "translateX(0)" },
      ],
      { duration: VIEW_SLIDE_MS, easing: "cubic-bezier(0.16, 1, 0.3, 1)" },
    );
  }, [ref, view]);
}

/** Whether a media query matches now, kept in step as it changes (a phone's width, a rotated screen). */
export function useMediaQuery(query: string): boolean {
  const [matches, setMatches] = useState(() => typeof window !== "undefined" && window.matchMedia?.(query).matches === true);
  useEffect(() => {
    const list = window.matchMedia?.(query);
    if (!list) return;
    const update = () => setMatches(list.matches);
    update();
    list.addEventListener("change", update);
    return () => list.removeEventListener("change", update);
  }, [query]);
  return matches;
}

/**
 * Animate a container between two layouts when `state` changes (FLIP): its height springs from the old
 * to the new, and each part named by `parts` (selectors inside it) glides from where it was to where it
 * is now. Parts are measured against the container's own top-left, since a container anchored at the
 * bottom (the composer) moves its top as it grows, and its parts ride along with it. Measured after every
 * render, so the "before" is always the last layout drawn. Off under reduced motion.
 */
export function useMorph(root: RefObject<HTMLElement | null>, state: unknown, parts: readonly string[], durationMs = 380): () => void {
  const last = useRef<{ box: DOMRect; parts: Array<DOMRect | null> } | null>(null);
  const contentHeight = useRef<number | null>(null);
  const active = useRef<Animation | null>(null);
  const was = useRef(state);
  const measureAndMorph = useCallback(() => {
    const el = root.current;
    if (!el) return;
    const changed = was.current !== state;
    if (active.current && !changed) return;
    // An earlier resize still running has its own transform: finish its native layout first, then measure a fresh base.
    // Never rebuild a glide from one of its own in-flight frames.
    for (const running of el.getAnimations().filter((run) => run.id === "use-morph:resize")) {
      running.onfinish = running.oncancel = null;
      running.cancel();
    }
    el.classList.remove("is-morphing");
    const before = last.current;
    was.current = state;
    // A card in flight paints the flight's boxes, not its own: morphing from one of those would throw it back out
    // after it has landed. The flight is asked, not a class a render can take away; the base is read when it lands.
    const flight = flightOf(el);
    if (flight) {
      last.current = null;
      contentHeight.current = null;
      flight.finished.then(() => {
        if (last.current || !el.isConnected || flightOf(el)) return;
        const box = el.getBoundingClientRect();
        contentHeight.current = box.height;
        last.current = { box, parts: parts.map((sel) => el.querySelector(sel)?.getBoundingClientRect() ?? null) };
      }, () => undefined);
      return;
    }
    const now = { box: el.getBoundingClientRect(), parts: parts.map((sel) => el.querySelector(sel)?.getBoundingClientRect() ?? null) };
    let heightBefore = before?.box;
    if (before && contentHeight.current !== null && now.box.height > contentHeight.current) {
      const oldHeight = contentHeight.current;
      // A later render measured the new target, but the source bottom still carries the previous content height.
      // Recover the bottom edge's displacement without inheriting its spring position.
      heightBefore = new DOMRect(before.box.left, before.box.bottom - oldHeight, before.box.width, oldHeight);
    }
    contentHeight.current = now.box.height;
    last.current = now;
    if ((!changed && (!before || !heightBefore || (heightBefore.width === now.box.width && heightBefore.height === now.box.height))) || !before || !heightBefore || typeof el.animate !== "function") return;
    if (window.matchMedia?.("(prefers-reduced-motion: reduce)").matches || !fluidEffectsOn()) return;
    // A keystroke that wraps no line moves nothing: gliding a box to where it already is would lay the composer out
    // on every frame of the spring, right through the typing.
    const still = (a: DOMRect | null | undefined, b: DOMRect | null | undefined) => a === b || (!!a && !!b && Math.abs(a.left - b.left) < 0.5 && Math.abs(a.top - b.top) < 0.5 && Math.abs(a.width - b.width) < 0.5 && Math.abs(a.height - b.height) < 0.5);
    if (still(heightBefore, now.box) && now.parts.every((part, i) => still(before.parts[i], part))) return;
    const shrinking = now.box.height < heightBefore.height;
    const timing = { duration: shrinking ? 120 : durationMs, easing: getComputedStyle(el).getPropertyValue(shrinking ? "--ease-out" : "--spring").trim() || "ease-out", id: "use-morph:resize" };
    const dx = heightBefore.left - now.box.left;
    const dy = heightBefore.top + heightBefore.height - now.box.bottom;
    el.classList.add("is-morphing");
    const grow = el.animate([
      { width: `${heightBefore.width}px`, height: `${heightBefore.height}px`, transform: `translate(${dx}px, ${dy}px)` },
      { width: `${now.box.width}px`, height: `${now.box.height}px`, transform: "none" },
    ], timing);
    active.current = grow;
    grow.onfinish = grow.oncancel = () => { if (active.current === grow) active.current = null; el.classList.remove("is-morphing"); };
    // A new width lays the parts out again on every frame, so what hangs off the right edge already rides it. Gliding it
    // as well moved Send twice, out past the card while the window narrowed.
    if (Math.abs(heightBefore.width - now.box.width) >= 0.5) return;
    parts.forEach((sel, i) => {
      const from = before.parts[i];
      const to = now.parts[i];
      const node = el.querySelector<HTMLElement>(sel);
      if (!from || !to || !node) return;
      const dx = from.left - before.box.left - (to.left - now.box.left);
      const dy = from.top - before.box.top - (to.top - now.box.top);
      if (Math.abs(dx) < 0.5 && Math.abs(dy) < 0.5) return;
      node.animate([{ transform: `translate(${dx}px, ${dy}px)` }, { transform: "none" }], { ...timing, id: `use-morph:${sel}` });
    });
  }, [root, state, parts, durationMs]);

  useLayoutEffect(() => { measureAndMorph(); }, [measureAndMorph]);
  return measureAndMorph;
}
