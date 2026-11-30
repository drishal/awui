// An absolutely positioned face that glides to the active child of a strip (a tab underline, a segmented pill,
// the settings rail's open section). It measures the children's boxes — across the strip for a tab list, down it
// for the rail — in a layout effect and sets that axis's offset and size plus `--lead`, so the CSS can give the
// edge toward the target the shorter transition and let the trailing edge lag a beat. Decorative only: the
// children keep aria-selected.
import { useLayoutEffect, useRef, useState, type CSSProperties, type RefObject } from "react";
import { indicatorRect, leadingEdge, type IndicatorBox } from "../indicator.js";
import { boxOf } from "../measure.js";

export function SlidingIndicator<T extends Element = Element>({
  target,
  active,
  of,
  axis = "x",
  enabled = true,
  className,
  style,
}: {
  /** The strip whose boxes are measured (the tab list, the segmented row, the rail's list). */
  target: RefObject<T | null>;
  /** Index of the active child. */
  active: number;
  /** A CSS selector for the children to measure, against the strip. */
  of: string;
  /** Which way the strip runs: across the page (a tab underline) or down it (the settings rail). */
  axis?: "x" | "y";
  /** False while a drag is going: the old position would lag the pointer. */
  enabled?: boolean;
  className?: string;
  style?: CSSProperties;
}) {
  const bar = useRef<HTMLDivElement>(null);
  const prev = useRef<IndicatorBox | null>(null);
  // A child's layout effect runs before its parent's ref is set, so an indicator inside its own strip (Segmented)
  // finds no strip on the first render. It measures again once the strip is there, and only then observes it.
  const [attached, setAttached] = useState(false);
  const vertical = axis === "y";

  /** Put the face over the active child; false when there is nothing to measure (the caller hides it). */
  const place = (): boolean => {
    const el = bar.current;
    const strip = target.current;
    if (!el || !strip || !enabled || active < 0) return false;
    // Measured through `boxOf`, which takes a press give back out: the face ends on the child's layout box, not
    // on a box it is painting mid-release (measure.ts).
    const boxes = Array.from(strip.querySelectorAll<HTMLElement>(of), (c): IndicatorBox => {
      const box = boxOf(c);
      return vertical ? { offset: box.top, size: box.height } : { offset: box.left, size: box.width };
    });
    const stripBox = boxOf(strip);
    const rect = indicatorRect(boxes, active, vertical ? stripBox.top : stripBox.left);
    if (!rect) return false;
    const lead = leadingEdge(prev.current, rect);
    // The near edge leads a move back, the far one a move on (indicator.css reads `--lead` for both axes).
    const near = vertical ? "top" : "left";
    el.style.setProperty("--lead", lead === "start" ? near : vertical ? "bottom" : "right");
    el.style[vertical ? "top" : "left"] = `${rect.offset}px`;
    el.style[vertical ? "height" : "width"] = `${rect.size}px`;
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
  }, [target, of, active, enabled, attached]);

  return <div ref={bar} className={`sliding-indicator${vertical ? " is-vertical" : ""} ${className ?? ""}`} style={style} hidden aria-hidden="true" />;
}
