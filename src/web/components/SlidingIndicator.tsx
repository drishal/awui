// An absolutely positioned face that glides to the active child of a strip (a tab underline, a segmented pill,
// the settings rail's open section). It measures the children's boxes — across the strip for a tab list, down it
// for the rail — in a layout effect and writes both of that axis's edges plus `--lead`, so the CSS gives the edge
// toward the target the shorter transition and lets the trailing edge lag a beat: the face stretches through the
// move even when the two boxes are the same length, as every rail row is. Decorative only: the children keep
// aria-selected.
import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type RefObject } from "react";
import { edgeInsets, indicatorRect, leadingEdge, type IndicatorBox } from "../indicator.js";
import { boxOf } from "../measure.js";
import { glide, motionOff } from "../morph.js";

const simpleBars = () => !document.documentElement.hasAttribute("data-fluid-effects");

const sameBox = (a: IndicatorBox | null, b: IndicatorBox): boolean => a !== null && Math.abs(a.offset - b.offset) < 0.01 && Math.abs(a.size - b.size) < 0.01;

export function SlidingIndicator<T extends Element = Element>({
  target,
  active,
  of,
  arrival = 0,
  axis = "x",
  enabled = true,
  dragging = false,
  className,
  style,
}: {
  /** The strip whose boxes are measured (the tab list, the segmented row, the rail's list). */
  target: RefObject<T | null>;
  /** Index of the active child. */
  active: number;
  /** A CSS selector for the children to measure, against the strip. */
  of: string;
  /** Advances for a distant keyboard jump: arrive on TAB_IN instead of sweeping over intervening tabs. */
  arrival?: number;
  /** Which way the strip runs: across the page (a tab underline) or down it (the settings rail). */
  axis?: "x" | "y";
  enabled?: boolean;
  /** Follow the lifted tab on every pointer move without restarting either edge. */
  dragging?: boolean;
  className?: string;
  style?: CSSProperties;
}) {
  const bar = useRef<HTMLDivElement>(null);
  const prev = useRef<IndicatorBox | null>(null);
  const oldActive = useRef(active);
  const arrived = useRef(0);
  /** The strip's own length when the face was last placed: a strip still being laid out moves both edges. */
  const placedAlong = useRef<number | null>(null);
  // A child's layout effect runs before its parent's ref is set, so an indicator inside its own strip (Segmented)
  // finds no strip on the first render. It measures again once the strip is there, and only then observes it.
  const [attached, setAttached] = useState(false);
  const vertical = axis === "y";

  /** Write a placement with no glide: the far edge follows the strip's own layout, which is not a move to follow. */
  const snap = () => {
    const el = bar.current;
    if (!el) return;
    el.classList.add("is-placing");
    // Commit the insets synchronously so even a second selection this frame can glide.
    void el.offsetWidth;
    el.classList.remove("is-placing");
  };
  /** Put the face over the active child; false when there is nothing to measure (the caller hides it). */
  const place = (forceSnap = false): boolean => {
    const el = bar.current;
    const strip = target.current;
    if (!el || !strip || !enabled || active < 0) return false;
    // Measured through `boxOf`, which takes a press give back out: the face ends on the child's layout box, not
    // on a box it is painting mid-release (measure.ts).
    const boxes = Array.from(strip.querySelectorAll<HTMLElement>(of), (c): IndicatorBox => {
      const box = boxOf(c);
      return vertical ? { offset: box.top, size: box.height } : { offset: box.left, size: box.width };
    });
    // The strip's visible length, and where its content starts: a scrolling strip moves its children but not the
    // face's containing block, so the scroll comes back out of the offsets. Measuring from the visible edge
    // instead put an item past the strip's width at `right: 0`, and its width resolved to nothing.
    const along = vertical ? strip.clientHeight : strip.clientWidth;
    const stripBox = boxOf(strip);
    const origin = vertical
      ? stripBox.top + strip.clientTop - strip.scrollTop
      : stripBox.left + strip.clientLeft - strip.scrollLeft;
    const rect = indicatorRect(boxes, active, origin);
    if (!rect) return false;
    const moved = !sameBox(prev.current, rect);
    const jumping = !dragging && !vertical && moved && arrival > 0 && arrival !== arrived.current && Math.abs(active - oldActive.current) > 1;
    oldActive.current = active;
    const immediate = dragging || forceSnap || jumping || placedAlong.current !== along || simpleBars() || motionOff();
    let from = prev.current;
    if (!vertical && moved && !immediate && el.getAnimations().length) {
      // Native transition reversal shortens each edge independently. Freeze both presentation
      // insets in one style pass so the return trip starts together, with the full two tempos.
      const css = getComputedStyle(el);
      const left = parseFloat(css.left);
      const right = parseFloat(css.right);
      if (Number.isFinite(left) && Number.isFinite(right)) {
        from = { offset: left, size: along - left - right };
        el.style.left = `${left}px`;
        el.style.right = `${right}px`;
        snap();
      }
    }
    const lead = leadingEdge(from, rect);
    // The near edge leads a move back, the far one a move on (indicator.css reads `--lead` for both axes).
    const near = vertical ? "top" : "left";
    const far = vertical ? "bottom" : "right";
    el.style.setProperty("--lead", lead === "start" ? near : far);
    // Both edges are written, not an offset and a length: a stretch then happens on every move, whatever the two
    // boxes' sizes are (equal rail rows never changed a length), and the two tempos still differ.
    const edges = edgeInsets(rect, along);
    el.style[vertical ? "top" : "left"] = `${edges.start}px`;
    el.style[vertical ? "bottom" : "right"] = `${edges.end}px`;
    // The trailing edge is pinned to the strip's own end, so a strip that is still being laid out (a dialog
    // opening, a font arriving) drags it along. That is layout, not a move the eye should follow, and it is
    // written after the insets so the flush in `snap` sees them.
    if (immediate) {
      if (dragging) for (const running of el.getAnimations()) running.cancel();
      placedAlong.current = along;
      snap();
    }
    if (moved || !arrival) arrived.current = arrival;
    if (jumping && !simpleBars() && !motionOff()) {
      for (const running of el.getAnimations()) running.cancel();
      void el.offsetWidth;
      const to = boxOf(el);
      glide({ left: to.left, top: to.top + 4, width: to.width, height: to.height }, el, { id: `indicator:${className ?? "tab"}`, duration: 200, from: { opacity: 0.35 } });
    }
    prev.current = rect;
    return true;
  };

  const hide = () => {
    bar.current?.setAttribute("hidden", "");
    prev.current = null;
  };

  useLayoutEffect(() => {
    const strip = target.current;
    if (!strip && !attached) {
      // Not attached yet: look again on the next frame.
      const frame = requestAnimationFrame(() => setAttached(target.current !== null));
      return () => cancelAnimationFrame(frame);
    }
    if (strip && !attached) setAttached(true);
    if (!bar.current || !strip || !enabled || active < 0 || !place()) return hide();
    bar.current.removeAttribute("hidden");
  });

  // A strip that scrolls needs no listener: both edges are measured in the strip's content coordinates (the scroll
  // comes back out of the offsets), so a scroll writes the same two insets and there is nothing to follow. TabStrip
  // scrolls the active tab into view after this component's layout effect, and that is not a move of the face.

  // Measure again when the strip's size changes (fonts, density, the sidebar).
  useLayoutEffect(() => {
    const strip = target.current;
    if (!strip || typeof ResizeObserver === "undefined") return;
    let t: ReturnType<typeof setTimeout> | undefined;
    const ro = new ResizeObserver(() => {
      // Writing styles inside the observer's own frame races it; defer.
      window.clearTimeout(t);
      t = setTimeout(() => {
        const el = bar.current;
        if (!el || !enabled || active < 0 || !place()) return;
        // A strip first measured before it had a size (inside a dialog still being laid out) was hidden then: show it now.
        el.removeAttribute("hidden");
      }, 0);
    });
    ro.observe(strip);
    return () => {
      window.clearTimeout(t);
      ro.disconnect();
    };
  }, [target, of, active, enabled, attached, dragging]);

  const current = useRef<HTMLDivElement | null>(null);
  current.current = bar.current;
  const pending = useRef<() => void>(() => {});
  pending.current = () => place(true);
  useEffect(() => {
    const settle = () => {
      if (!motionOff() && !simpleBars()) return;
      for (const running of current.current?.getAnimations() ?? []) running.cancel();
      pending.current();
    };
    const media = window.matchMedia("(prefers-reduced-motion: reduce)");
    const observer = new MutationObserver((records) => {
      if (records.some((record) => record.attributeName === "data-fluid-effects")) settle();
    });
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ["data-fluid-effects"] });
    media.addEventListener("change", settle);
    window.addEventListener("awui:motion-preference", settle);
    return () => {
      media.removeEventListener("change", settle);
      observer.disconnect();
      window.removeEventListener("awui:motion-preference", settle);
    };
  }, [target, of, active, enabled, attached, arrival]);

  return <div ref={bar} className={`sliding-indicator${vertical ? " is-vertical" : ""} ${className ?? ""}`} style={style} hidden aria-hidden="true" />;
}
