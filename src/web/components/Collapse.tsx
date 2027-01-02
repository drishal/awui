// A body that grows open and shrinks shut: a tool card, an opened call, a
// thought. It animates grid rows from 0fr to 1fr (no height is measured, and
// Firefox does it as Chromium does, unlike interpolate-size), and keeps the
// content mounted until it has shrunk, so closing moves as opening does.
// Every fold of the transcript (`fill`: a tool card, a call, a thought, a notice) also fills down: a soft fade along the moving edge, widest as it
// starts and gone as it lands, so each line fades in as the spring's edge reaches it instead of being cut in half.
// Reduced motion turns the transition off (tokens.css); the timers still end
// the close, since a transition that never runs sends no transitionend.
//
// A tool card's body unfurls instead: its measured height grows on the open spring a
// popover lands on (--dur-open / --spring), which grid rows can't do (a 1fr track
// stops at its content). The surface runs a little past the body and settles back, a
// give in proportion to what opened, while the body, laid out whole, is uncovered by
// the moving edge. It shuts the same way: a snap closed, a few pixels of give as it
// lands, then still. Nothing travels under reduced motion: the body is there at its
// final height.
import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { motionOff, tokenMs } from "../morph.js";

/** How long a small disclosure's grow takes (motion.css's .collapse), and how long a closed body stays mounted. */
export const COLLAPSE_MS = 290;

/** An unfurl's grow when the open token cannot be read: --dur-open's own 0.38s. */
const UNFURL_FALLBACK_MS = 380;

/** An unfurl's shut: the same spring coming down, inside the time a closed body stays mounted. */
const SHUT_MS = 260;

/** How long an open body waits for the frame that grows it before a timer grows it instead. */
const LOST_FRAME_MS = 120;

/** How far the soft edge reaches into the text as it fills down (px): wide while the edge starts, gone as it lands. */
const FILL_FADE = 26;

/** How far above its place a filling body starts (px): under the head it comes out of. */
const DROP = 24;

/** A body's height, or only as much of it as its scroller shows below its top. */
function heightInView(el: Element, within: string | undefined): number {
  const box = el.getBoundingClientRect();
  const edge = within ? el.closest(within)?.getBoundingClientRect().bottom : undefined;
  return edge === undefined ? box.height : Math.max(0, Math.min(box.height, edge - box.top));
}

/** The box of the first visible character under `root` (a text's first glyph), or null when it has no text. */
export function firstGlyph(root: Element | null): DOMRect | null {
  if (!root) return null;
  const walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  for (let node = walk.nextNode(); node; node = walk.nextNode()) {
    const text = node.textContent ?? "";
    const at = text.search(/\S/);
    if (at < 0) continue;
    const range = document.createRange();
    range.setStart(node, at);
    range.setEnd(node, at + 1);
    const box = range.getBoundingClientRect();
    if (box.width > 0 || box.height > 0) return box;
  }
  return null;
}

/**
 * `unfurl`: a tool card's body, which unfurls on the spring instead of growing on grid rows (motion.css).
 * `fill` (with `unfurl`): the body also drops out from under its head and fades in along the moving edge.
 * `from`: where the body's words were drawn folded (the first glyph of a thought's one-line preview, read before the
 * row opened). The body's first line starts there and glides down into place on the spring while the rest unrolls
 * under the edge, so the folded line itself reads as expanding down into the paragraph. `anchor` runs it backwards
 * on the way shut.
 */
export function Collapse({
  open,
  unfurl = false,
  closeMs: closeDuration,
  fill = false,
  from,
  anchor,
  within,
  children,
}: {
  open: boolean;
  unfurl?: boolean;
  /** How quickly a transient summary returns to its pill; other folds use their measured 260 ms shut. */
  closeMs?: number | undefined;
  fill?: boolean;
  from?: { current: DOMRect | null } | undefined;
  /** The folded preview, drawn again as the row shuts: the body's first line furls back up into its words. */
  anchor?: { current: Element | null } | undefined;
  /** The scroller this stands in: a body taller than what it shows opens to, and shuts from, the edge in view, not one out of
      sight (the spring would cross the whole view in a frame or two, and land where nobody sees it). */
  within?: string;
  children: ReactNode;
}) {
  const [mounted, setMounted] = useState(open);
  const [expanded, setExpanded] = useState(open);
  // Open and done growing: the content may spill (a focus ring, a code block's shadow) instead of being clipped.
  const [settled, setSettled] = useState(open);
  // Shutting on the spring: the rows stay 1fr while the measured height comes down (motion.css), so the body is
  // clipped by the moving edge rather than reflowing under it.
  const [shutting, setShutting] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  // The shut holds its 0px (fill: forwards) until the body leaves, so the rows' own transition never runs after it.
  const shutAnim = useRef<Animation | null>(null);
  const fadeAnim = useRef<Animation | null>(null);
  // Open from the start (a card loaded open) never unfurls: only a body that was shut and opens does.
  const wasExpanded = useRef(expanded);

  useLayoutEffect(() => {
    const opening = expanded && !wasExpanded.current;
    const closing = !expanded && wasExpanded.current;
    wasExpanded.current = expanded;
    const el = root.current;
    function lift() {
      el?.classList.remove("is-from");
      el?.style.removeProperty("--fill-rise");
    }
    // Furling back: the body's first line glides up into the preview's words as the edge comes up under it, the
    // open run backwards. The [open] effect has already started the shut and drawn the preview again (hidden by
    // motion.css while the line travels), so the line's end is read here; it lands there as the body leaves.
    if (closing && fill && el && shutAnim.current) {
      const body = el.firstElementChild?.firstElementChild as HTMLElement | null | undefined;
      const target = firstGlyph(anchor?.current ?? null);
      if (!body || !target) return;
      el.classList.add("is-from");
      const now = firstGlyph(body);
      if (!now) return lift();
      const dx = target.left - now.left;
      const dy = target.top - now.top;
      el.style.setProperty("--fill-rise", `${Math.ceil(Math.max(0, -dy) + target.height)}px`);
      const back = body.animate(
        [
          { transform: "none", offset: 0 },
          { transform: `translate(${dx}px, ${dy}px)`, offset: 0.72 },
          { transform: `translate(${dx}px, ${dy}px)`, offset: 1 },
        ],
        { duration: SHUT_MS, easing: "ease-out", fill: "forwards" },
      );
      return () => {
        back.cancel();
        lift();
      };
    }
    if (!unfurl || !opening || !el || typeof el.animate !== "function") return;
    if (motionOff()) return;
    // The rows are already 1fr (motion.css), so this is the body's whole height (or what the scroller shows of it), read before the frame paints.
    const height = heightInView(el, within);
    if (height < 1) return;
    // The open spring a popover lands on: --dur-open's clock on --spring (motion.css).
    const tokens = getComputedStyle(document.documentElement);
    const easing = tokens.getPropertyValue("--spring").trim() || getComputedStyle(el).getPropertyValue("--ease-spring").trim() || "ease-out";
    const duration = tokenMs(document.documentElement, "--dur-open", UNFURL_FALLBACK_MS);
    const grow = el.animate([{ height: "0px" }, { height: `${height}px` }], { duration, easing });
    // The edge's fade closes up on a plain ease-out (a spring's overshoot would reach a negative length), over the same clock.
    const fade = fill ? el.animate([{ "--fill-fade": `${FILL_FADE}px` }, { "--fill-fade": "0px" }], { duration, easing: "ease-out" }) : null;
    // The folded line expands into the body: its first glyph starts where the preview's was, then rides the spring home.
    const start = fill ? (from?.current ?? null) : null;
    if (from) from.current = null;
    const body = el.firstElementChild?.firstElementChild as HTMLElement | null | undefined;
    let line: Animation | null = null;
    if (start && body) {
      // is-from lifts the clip above the edge (the line starts in the row above) and the CSS ride, so the box read here
      // is the glyph's resting place, not one 10px up.
      el.classList.add("is-from");
      const end = firstGlyph(body);
      const dx = end ? start.left - end.left : 0;
      const dy = end ? start.top - end.top : 0;
      if (end && (Math.abs(dx) > 0.5 || Math.abs(dy) > 0.5)) {
        el.style.setProperty("--fill-rise", `${Math.ceil(Math.max(0, -dy) + start.height)}px`);
        line = body.animate([{ transform: `translate(${dx}px, ${dy}px)` }, { transform: "none" }], { duration, easing });
        line.finished.then(lift, () => undefined);
      } else lift();
    } else if (fill && body) {
      // No preview to come from: the body drops out from under its head, clipped there, on the same spring.
      line = body.animate([{ transform: `translateY(${-DROP}px)` }, { transform: "none" }], { duration, easing });
    }
    // Shut again mid-grow: the shrink takes over from the rows' transition.
    return () => {
      grow.cancel();
      fade?.cancel();
      line?.cancel();
      lift();
    };
  }, [unfurl, fill, expanded, from, anchor]);

  useLayoutEffect(() => {
    if (open) {
      // Reopened mid-shut: the grow takes over from the held 0px.
      shutAnim.current?.cancel();
      shutAnim.current = null;
      fadeAnim.current?.cancel();
      fadeAnim.current = null;
      setShutting(false);
      setMounted(true);
      setSettled(false);
      // The mount paints at 0fr (this effect runs before that paint); the next frame grows it, as a transition, not a jump.
      // An unfurl needs no frame of its own: the layout effect above measures the body whole and runs the grow,
      // so it opens here and then — waiting for a frame only left the body shut under a head that already said
      // open whenever the browser ran no frame (a throttled or hidden window).
      const frame = unfurl ? null : requestAnimationFrame(() => setExpanded(true));
      if (unfurl) setExpanded(true);
      // A plain disclosure's frame can be lost the same way, and then nothing would ever grow it: a timer
      // backs the frame up, and whichever lands first wins (setting the same value twice changes nothing).
      const lost = window.setTimeout(() => setExpanded(true), LOST_FRAME_MS);
      // Done growing: an unfurl rides the open token, a small disclosure the rows' own transition; still, at once.
      const grown = unfurl ? tokenMs(document.documentElement, "--dur-open", UNFURL_FALLBACK_MS) : COLLAPSE_MS;
      const done = window.setTimeout(() => setSettled(true), motionOff() ? 0 : grown + 40);
      return () => {
        if (frame !== null) cancelAnimationFrame(frame);
        window.clearTimeout(lost);
        window.clearTimeout(done);
      };
    }
    setExpanded(false);
    setSettled(false);
    const el = root.current;
    const wasOpen = wasExpanded.current;
    const is_unfurl = unfurl && wasOpen && el && typeof el.animate === "function" && !motionOff();
    const quick = closeDuration !== undefined && is_unfurl;
    if (quick) {
      const height = el.getBoundingClientRect().height;
      if (height >= 1) {
        setShutting(true);
        // A request's details return to their compact control on the ordinary quick exit. Only a transient
        // disclosure opts in; the main approval stays in place and no new animation token is needed.
        shutAnim.current?.cancel();
        shutAnim.current = el.animate([{ height: `${height}px` }, { height: "0px" }], {
          duration: tokenMs(document.documentElement, "--dur-hover", closeDuration),
          easing: getComputedStyle(el).getPropertyValue("--ease-out").trim() || "ease-out",
          fill: "forwards",
        });
      }
    } else if (is_unfurl) {
      const height = heightInView(el, within);
      if (height >= 1) {
        setShutting(true);
        const give = Math.min(8, Math.round(height * 0.05));
        // Past the floor a hair, then still: the give is small beside a tall body, and never a visible gap.
        shutAnim.current?.cancel();
        shutAnim.current = el.animate(
          [
            { height: `${height}px`, offset: 0 },
            { height: "0px", offset: 0.72 },
            { height: `${give}px`, offset: 0.88 },
            { height: "0px", offset: 1 },
          ],
          { duration: SHUT_MS, easing: "ease-out", fill: "forwards" },
        );
        // The text goes under the same soft edge as it came in under, held with the shut until the body leaves.
        // (A line furling back into its preview needs no fade: it is the one line still showing as the edge closes.)
        if (fill && !anchor?.current) {
          fadeAnim.current?.cancel();
          fadeAnim.current = el.animate([{ "--fill-fade": "0px" }, { "--fill-fade": `${FILL_FADE}px` }], { duration: SHUT_MS * 0.8, easing: "ease-in", fill: "forwards" });
        }
      }
    }
    const gone = window.setTimeout(() => setMounted(false), quick ? closeDuration : COLLAPSE_MS + 40);
    return () => window.clearTimeout(gone);
  }, [open]);

  if (!mounted) return null;
  return (
    <div ref={root} className={`collapse${unfurl ? " is-unfurl" : ""}${fill ? " is-fill" : ""}${expanded ? " is-open" : ""}${shutting ? " is-shutting" : ""}${settled ? " is-settled" : ""}`} inert={!open || undefined}>
      <div className="collapse-inner">{children}</div>
    </div>
  );
}
