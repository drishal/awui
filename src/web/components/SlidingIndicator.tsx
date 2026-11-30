// An absolutely positioned face that glides to the active child of a strip (a tab underline, a segmented pill,
// the settings rail's open section). It measures the children's boxes — across the strip for a tab list, down it
// for the rail — in a layout effect and writes both of that axis's edges plus `--lead`, so the CSS gives the edge
// toward the target the shorter transition and lets the trailing edge lag a beat: the face stretches through the
// move even when the two boxes are the same length, as every rail row is. Decorative only: the children keep
// aria-selected.
import { useLayoutEffect, useRef, useState, type CSSProperties, type RefObject } from "react";
import { edgeInsets, indicatorRect, leadingEdge, type IndicatorBox } from "../indicator.js";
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
    // One style read while the class is on: a requestAnimationFrame callback runs before that frame's own style
    // pass, so a class added and removed across one frame would never be seen and the transition would still
    // play. The read commits the flush, so the placement below lands with no glide.
    void el.offsetWidth;
    requestAnimationFrame(() => el.classList.remove("is-placing"));
  };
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
    const lead = leadingEdge(prev.current, rect);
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
    if (placedAlong.current !== along) {
      placedAlong.current = along;
      snap();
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

  // A strip that scrolls carries its children under the face. Place again after the scroll, which TabStrip runs
  // after this component's own layout effect (it scrolls the active tab into view): the face lands where the item
  // now is, and re-writing the same two insets starts no glide, because a scroll is not a move to follow.
  useLayoutEffect(() => {
    const strip = target.current;
    if (!strip) return;
    const onScroll = () => {
      const el = bar.current;
      if (!el || !enabled || active < 0 || !place()) return;
      el.removeAttribute("hidden");
    };
    strip.addEventListener("scroll", onScroll, { passive: true });
    return () => strip.removeEventListener("scroll", onScroll);
  }, [target, of, active, enabled, attached]);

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
