// A strip that scrolls sideways with its scrollbar hidden, for a person with a plain mouse: the wheel moves it, and a pair
// of buttons beside it pages it while it holds more than fits. The model picker's filters use it.
import { useLayoutEffect, useState, type RefObject } from "react";
import { motionOff } from "./morph.js";

/** One line of a wheel that reports lines (Firefox, three to a notch), in px: a notch then moves what Chromium's does. */
const LINE_PX = 40;

/** How far a wheel event moves the strip sideways: only a plain vertical turn, a sideways one already scrolls it. */
export function sideways(e: Pick<WheelEvent, "deltaX" | "deltaY" | "deltaMode" | "ctrlKey" | "shiftKey">, page: number): number {
  if (e.deltaX !== 0 || e.ctrlKey || e.shiftKey) return 0;
  return e.deltaY * (e.deltaMode === 1 ? LINE_PX : e.deltaMode === 2 ? page : 1);
}

export interface SideScroll {
  /** Holds more than fits, so the buttons are shown. */
  over: boolean;
  /** There is more before what is shown, and after it. */
  back: boolean;
  on: boolean;
  page: (dir: 1 | -1) => void;
}

/** Drives `strip`; `content` names what is in it (null while it is not on screen), so new content is measured again. */
export function useSideScroll(strip: RefObject<HTMLElement | null>, content: string | null): SideScroll {
  const [at, setAt] = useState({ over: false, back: false, on: false });
  useLayoutEffect(() => {
    const el = strip.current;
    if (!el) return;
    const read = () => {
      // Against the bar, not the strip: the buttons take room from the strip, and must not decide that they are needed.
      const over = el.scrollWidth > (el.parentElement ?? el).clientWidth + 1;
      const next = { over, back: over && el.scrollLeft > 1, on: over && el.scrollLeft + el.clientWidth < el.scrollWidth - 1 };
      setAt((was) => (was.over === next.over && was.back === next.back && was.on === next.on ? was : next));
    };
    // Where a glide is going: a second notch adds to it rather than to the middle of the first.
    let going: number | null = null;
    const settle = () => { going = null; };
    const wheel = (e: WheelEvent) => {
      const by = sideways(e, el.clientWidth);
      const from = going ?? el.scrollLeft;
      const to = Math.min(el.scrollWidth - el.clientWidth, Math.max(0, from + by));
      if (by === 0 || Math.abs(to - from) < 1) return;
      e.preventDefault();
      // A trackpad's small steps are already smooth; a wheel's notch glides.
      const glide = Math.abs(by) >= LINE_PX && !motionOff();
      going = glide ? to : null;
      el.scrollTo({ left: to, behavior: glide ? "smooth" : "auto" });
    };
    read();
    const watch = new ResizeObserver(read);
    watch.observe(el);
    el.addEventListener("scroll", read, { passive: true });
    el.addEventListener("scrollend", settle);
    el.addEventListener("wheel", wheel, { passive: false });
    return () => {
      watch.disconnect();
      el.removeEventListener("scroll", read);
      el.removeEventListener("scrollend", settle);
      el.removeEventListener("wheel", wheel);
    };
  }, [strip, content]);
  const page = (dir: 1 | -1) => {
    const el = strip.current;
    // Short of a whole width, so the filter cut at the edge is whole on the next page.
    el?.scrollBy({ left: dir * el.clientWidth * 0.8, behavior: motionOff() ? "auto" : "smooth" });
  };
  return { ...at, page };
}
