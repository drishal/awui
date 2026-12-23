// One surface across a swap. What leaves a screen leaves its box behind (`handoff`); what arrives glides
// in from that box (`land`). FLIP over the Web Animations API, so the content inside keeps streaming and a
// glide can be cancelled and restarted from where the element visibly is. Never a view-transition: those
// snapshot the page (a running chat would freeze under it) and need both ends named in one DOM update,
// while the two ends here arrive in separate commits (queue-glide.ts leaves them out for the same reason).
// The CSS reduced-motion rule (tokens.css) does not reach element.animate(), so `motionOff` is asked here,
// once, instead of by every caller. The boxes are kept a couple of seconds at most: a handoff nobody
// claims must not make an unrelated mount glide later.

import { springFrames } from "./spring-flight.js";

export interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}

/** How long a left-behind box can be claimed. */
const KEEP_MS = 2500;

const boxes = new Map<string, { box: Box; at: number }>();

// The page's own tokens, read once per task: a transcript mounting forty folds asked for the same one forty
// times, and each read after a write made the browser restyle the page. Forgotten when the task ends, so a
// theme or a motion setting changed between two moves is always seen.
const rootTokens = new Map<string, string>();
function rootToken(name: string): string {
  let text = rootTokens.get(name);
  if (text === undefined) {
    text = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
    if (rootTokens.size === 0) queueMicrotask(() => rootTokens.clear());
    rootTokens.set(name, text);
  }
  return text;
}

/**
 * A custom property's time in milliseconds (0.38s → 380), so a move runs on a token's clock rather than a
 * second number. Falls back when the token is missing or unreadable.
 */
export function tokenMs(el: Element, name: string, fallback: number): number {
  const text = el === document.documentElement ? rootToken(name) : getComputedStyle(el).getPropertyValue(name).trim();
  const value = Number.parseFloat(text);
  if (!Number.isFinite(value) || value <= 0) return fallback;
  return text.endsWith("ms") ? value : value * 1000;
}

/** No motion at all: the browser cannot animate an element, or the user asked for none. */
export function motionOff(): boolean {
  if (typeof Element === "undefined" || typeof Element.prototype.animate !== "function") return true;
  return window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? false;
}

/**
 * A phone or a touch screen: the keyboard opening or closing resizes the viewport mid-glide, so a whole card
 * does not travel there; only small things (a prompt lifting into its bubble) do.
 */
export function handheld(): boolean {
  return window.matchMedia?.("(pointer: coarse), (max-width: 600px)").matches ?? false;
}

/** Leave `box` behind for `key` (null forgets it): the place something was when it went away. */
export function handoff(key: string, box: Box | null, now = Date.now()): void {
  if (box) boxes.set(key, { box, at: now });
  else boxes.delete(key);
}

/** Whether a box is waiting for `key` (what a caller asks to know if it is the arriving end, without taking it). */
export function pending(key: string, now = Date.now()): boolean {
  const held = boxes.get(key);
  return held !== undefined && now - held.at < KEEP_MS;
}

/** The box waiting for `key` without claiming it (the caller wants to know where a handoff starts). */
export function peekBox(key: string, now = Date.now()): Box | null {
  const held = boxes.get(key);
  return held && now - held.at < KEEP_MS ? held.box : null;
}

/** The box left for `key`, taken: one claim per handoff, and nothing once it has gone stale. */
export function takeBox(key: string, now = Date.now()): Box | null {
  const held = boxes.get(key);
  boxes.delete(key);
  return held && now - held.at < KEEP_MS ? held.box : null;
}

/**
 * The move that puts `to` back where `from` was: whole pixels, null when it would not show. With `height`
 * the card's height changes too (`dh`), which counts as movement by itself. With `anchor: "bottom"` the move
 * is measured between the two bottom edges instead of the tops: a card pinned to the bottom of its column
 * grows its top upward when its height animates, so the bottom is the edge the reader was watching, and a
 * taller box takes off from it rather than from a top already offset by the height difference.
 */
export function flight(from: Box, to: Box, height = false, anchor: "top" | "bottom" = "top"): { dx: number; dy: number; dh: boolean } | null {
  const dx = Math.round(from.left - to.left);
  const fy = anchor === "bottom" ? from.top + from.height - (to.top + to.height) : from.top - to.top;
  const dy = Math.round(fy);
  const dh = height && Math.abs(from.height - to.height) > 0.5;
  return dx === 0 && dy === 0 && !dh ? null : { dx, dy, dh };
}

export interface LandOptions {
  /**
   * The animation's id. A caller that wants its glide told apart from another (a test sampling flights, a
   * second move of a different element) names it; the default follows the handoff key, or `morph:glide`.
   */
  id?: string;
  /** Milliseconds; the card-sized default is a calm one. */
  duration?: number;
  /** A start that waits a little behind the rest of the swap. */
  delay?: number;
  /** Land on the spring (what you sent), not eased out (a surface that should not bounce). */
  spring?: boolean;
  /** Carry the height from the old box to the new one (the element clips while it does). */
  height?: boolean;
  /**
   * Pin the first frame's edge: the two tops by default, or the two bottoms (`flight` says why — a card
   * pinned to the bottom of its column grows its top upward while its height animates).
   */
  anchor?: "top" | "bottom";
  /** Extra values for the first frame, e.g. an opacity to rise from. */
  from?: Keyframe;
  /** A class that holds while it glides (the CSS clips a card to its animated height with it, and holds its contents back). */
  while?: string;
}

/**
 * Glide `el` from the box left for `key`. Returns the animation, or null when nothing moved: no box,
 * motion off, no element, or the two places coincide. A glide already running for the key is cancelled,
 * and the new one measures the element where it is on screen now, so a reversal starts from where it
 * visibly is.
 */
export function land(key: string, el: HTMLElement | null, opts: LandOptions = {}, now = Date.now()): Animation | null {
  const from = takeBox(key, now);
  if (!from) return null;
  // The key names the handoff, so it names the glide too: two ends of one swap keep telling themselves apart by id.
  return glide(from, el, { ...opts, id: opts.id ?? `morph:${key.split(":")[0]}` });
}

// The layout target survives a reflow. Only the old transform belongs to the painted pose.
// Seek the outgoing animation back 1 ms before cancelling to read its instantaneous speed,
// including a previous reversal, without keeping a frame sampler alive.
const destinations = new WeakMap<Animation, Box>();

function freeze(el: HTMLElement, id: string, bottom: boolean) {
  const run = el.getAnimations().find(a => a.id === id && a.playState === "running");
  const base = run && destinations.get(run);
  if (!run || !base) return;
  const matrix = () => new DOMMatrixReadOnly(getComputedStyle(el).transform);
  const pose = matrix();
  const height = el.getBoundingClientRect().height;
  const time = Number(run.currentTime);
  const dt = Math.min(1, time);
  if (dt > 0) run.currentTime = time - dt;
  const before = matrix();
  const previousHeight = el.getBoundingClientRect().height;
  return {
    box: { width: base.width, left: base.left + pose.m41, top: base.top + pose.m42 + (bottom ? base.height - height : 0), height },
    vh: dt > 0 ? (height - previousHeight) * 1000 / dt : 0,
    vx: dt > 0 ? (pose.m41 - before.m41) * 1000 / dt : 0,
    vy: dt > 0 ? (pose.m42 - before.m42) * 1000 / dt : 0,
  };
}

/**
 * Glide `el` from a box the caller measured itself, for a move whose two ends live in one screen and so
 * need no handoff: a list's highlight travelling to the row that became active, a row's head opening into
 * the card beneath it. Same cancel-and-restart rules as `land`.
 */
export function glide(from: Box, el: HTMLElement | null, opts: LandOptions = {}): Animation | null {
  if (!el) return null;
  const id = opts.id ?? "morph:glide";
  const off = motionOff();
  const frozen = off ? undefined : freeze(el, id, opts.anchor === "bottom");
  cancelMove(el, id);
  if (off) {
    if (opts.while) el.classList.remove(opts.while);
    return null;
  }
  const to = el.getBoundingClientRect();
  const start = frozen?.box ?? from;
  const move = flight(start, to, opts.height === true, opts.anchor);
  if (!move) {
    if (opts.while) el.classList.remove(opts.while);
    return null;
  }
  const hold = opts.while;
  if (hold) el.classList.add(hold);
  const frame = (x: number, y: number, height: number): Keyframe => ({
    transform: x || y ? `translate(${x}px, ${y}px)` : "none",
    ...(move.dh ? { height: `${height}px` } : {}),
  });
  let frames = [{ ...frame(move.dx, move.dy, start.height), ...opts.from }, frame(0, 0, to.height)];
  let duration = opts.duration ?? 420;
  let easing = getComputedStyle(el).getPropertyValue(opts.spring ? "--spring" : "--ease-out").trim() || "ease-out";
  // Only a sprung glide carries the interrupted velocity; an eased one keeps its caller's clock and only
  // starts from the painted pose, so a short indicator slide never becomes a second-long spring.
  if (frozen && opts.spring) {
    // Long flights amplify integration error. Subdivide each sample to avoid
    // numerical damping of the landing while keeping the same spring and clock.
    const axis = (x: number, v: number) => springFrames(x, v, 4);
    const xs = axis(start.left - to.left, frozen.vx);
    const dy = start.top - to.top + (opts.anchor === "bottom" ? start.height - to.height : 0);
    const ys = axis(dy, frozen.vy);
    const hs = axis(move.dh ? start.height - to.height : 0, move.dh ? frozen.vh : 0);
    const count = Math.max(xs.length, ys.length, hs.length);
    frames = Array.from({ length: count }, (_, i) => frame(xs[i]?.x ?? 0, ys[i]?.x ?? 0, to.height + (hs[i]?.x ?? 0)));
    duration = (count - 1) * 1000 / 120;
    easing = "linear";
  }
  const run = el.animate(frames, { id, duration, delay: frozen && opts.spring ? 0 : opts.delay ?? 0, easing, fill: "backwards" });
  destinations.set(run, to);
  if (hold) run.onfinish = run.oncancel = () => el.classList.remove(hold);
  return run;
}

/** Stop the animation named `id` on `el` where it is: a second move of one element takes over from the first. */
function cancelMove(el: HTMLElement, id: string): void {
  // The old animation's cancel event fires after this call returns; unhooked, it cannot strip the new one's class.
  for (const running of el.getAnimations()) {
    if (running.id !== id) continue;
    running.oncancel = running.onfinish = null;
    running.cancel();
  }
}

/** The glide (`land`, `glide`) that is painting `el` away from its layout right now: its box is the flight's until it ends. */
export function flightOf(el: Element): Animation | undefined {
  return el.getAnimations?.().find((run) => run.id.startsWith("morph:"));
}

/**
 * The first line of text in `el` as a box, else the element's own box: a label that wrapped to two lines
 * hands over the one line it starts with, since a two-line box would drag both of them across the screen.
 */
export function firstLineBox(el: Element | null): Box | null {
  if (!el) return null;
  const box = el.getBoundingClientRect();
  if (typeof document === "undefined") return { left: box.left, top: box.top, width: box.width, height: box.height };
  const range = document.createRange();
  range.selectNodeContents(el);
  const line = range.getClientRects()[0];
  return line ? { left: line.left, top: line.top, width: line.width, height: line.height } : { left: box.left, top: box.top, width: box.width, height: box.height };
}

/** Whether a move is near enough for the eye to follow it: past `reach` it crosses whatever lies between. */
export function withinReach(from: Box, to: Box, reach: number): boolean {
  return Math.abs(from.top - to.top) <= reach;
}

/** The furthest a title may travel and still read as a move rather than a flicker across the rows in between. */
export const TITLE_REACH_PX = 280;
/** A title is a label, not a card: it arrives eased out and short, and never on the spring. */
const TITLE_LAND_MS = 240;
/** When it does not travel: partly visible, rising from a few pixels below, at the row-arrival tempo (--dur-enter). */
const TITLE_SETTLE_MS = 180;
const TITLE_SETTLE_LIFT = 3;

/**
 * A session title arriving in the header. It flies only from a row close enough for the eye to follow —
 * a 240 ms eased move over a few hundred pixels reads as a flicker past every row on the way — and
 * otherwise rises part-transparent where it belongs. Either way the label itself never bounces.
 */
export function landTitle(key: string, el: HTMLElement | null, now = Date.now()): Animation | null {
  const from = takeBox(key, now);
  if (!from) return null;
  const id = `morph:${key.split(":")[0]}`;
  const to = el?.getBoundingClientRect() ?? null;
  if (!el || !to || !withinReach(from, to, TITLE_REACH_PX)) return settle(el, { id, duration: TITLE_SETTLE_MS, lift: TITLE_SETTLE_LIFT });
  return glide(from, el, { id, duration: TITLE_LAND_MS, from: { opacity: 0.4 } });
}

/** Arrive in place: a short eased part-fade, with a small lift for a move the eye could not follow.
 * The first frame stays part-visible: a transparent title disappears completely between the rail and the header. */
function settle(el: HTMLElement | null, opts: { id: string; duration: number; lift: number }): Animation | null {
  if (!el || motionOff()) return null;
  cancelMove(el, opts.id);
  const easing = getComputedStyle(el).getPropertyValue("--ease-out").trim() || "ease-out";
  return el.animate([{ opacity: 0.35, transform: `translateY(${opts.lift}px)` }, { opacity: 1, transform: "none" }], { id: opts.id, duration: opts.duration, easing, fill: "backwards" });
}

/**
 * A motion token as milliseconds ("0.38s" and "380ms" both read as 380), for a caller that has to tell an
 * animation how long to run and must agree with the stylesheet. The fallback covers a sheet that has not
 * loaded or a token that is not a time.
 */
export function durationMs(el: Element | null, token: string, fallback: number): number {
  const raw = el ? getComputedStyle(el).getPropertyValue(token).trim() : "";
  const value = Number.parseFloat(raw);
  if (!raw || !Number.isFinite(value) || value <= 0) return fallback;
  return raw.endsWith("ms") ? value : value * 1000;
}

/** The pair a shared-element swap runs at: leaving is quick, arriving settles. Callers keep them equal so two
 *  swaps in one screen cannot disagree about tempo. */
export const MORPH_OUT_MS = 90;
export const MORPH_IN_MS = 160;

export interface ViewTransitionOptions {
  /** A surface on screen is streaming: its rows must never be photographed. The caller asks every surface it draws. */
  busy?: boolean;
}

/**
 * Swap whole surfaces (a route, a tab, a panel) as one piece, through the browser's view transition: name the
 * arriving element `.is-swapping` (view-transition.css), write the new surface inside `commit`, and the browser
 * fades it in at its final geometry while everything else cuts over at once.
 *
 * This is the one motion path for a whole-surface swap, and the guarded kind of view transition the app has;
 * `morph.ts`'s glides are for an element handed from one mount to the next, and no view transition is used for
 * those (both ends must be named in one DOM update). Never while any visible surface streams: a view transition
 * snapshots the page, and a run's rows would freeze under the frozen image of themselves. Never on a handheld
 * screen, where a coarse pointer or the keyboard resizes the page mid-swap, and never when the reader asked for
 * no motion. With no guard met — or no support at all — `commit` runs and the swap is the instant cut it was.
 *
 * `commit` must put the new surface in the DOM before it returns: React batches state updates, so a caller
 * flushes synchronously (`flushSync`) or returns a promise that resolves once the commit has painted.
 */
export function viewTransition(commit: () => void | Promise<void>, opts: ViewTransitionOptions = {}): ViewTransition | undefined {
  const start = typeof document === "undefined" ? undefined : document.startViewTransition;
  if (typeof start !== "function" || opts.busy || handheld() || motionOff()) {
    void commit();
    return undefined;
  }
  return start.call(document, commit);
}
