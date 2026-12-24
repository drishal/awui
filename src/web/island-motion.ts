// How the status island moves, as numbers (StatusIsland.tsx draws them, frame by frame). Pure, so a test can step it.
//
// Every part is a spring that keeps its velocity when it is sent somewhere new. How hard each is held is worked out from
// how far it has to go, so it runs the same few pixels past its mark whether that is a word away or half the window: a
// fixed damping makes a short trip look dead and a long one wobble.
import type { SpringState } from "./effort-spring.js";

/**
 * The pill's width, the surface's height and radius, the pair's shift off centre, how far out the bubble is (0–1), how open
 * the surface is (0–1), and the size of the surface and of the bubble (what a pointer does to them).
 */
export type Axis = "w" | "h" | "r" | "x" | "b" | "o" | "s" | "t";
export type Shape = Record<Axis, number>;
/** Pouring open, being drawn back in, another section while it is open, and everything smaller (a peek, a hover, words that got longer). */
export type ShapeMotion = "open" | "shut" | "turn" | "settle";

/** Stiffness per part. Leaving is quicker than arriving. */
export const SHAPES: Record<ShapeMotion, Shape> = {
  open: { w: 400, h: 400, r: 400, x: 400, b: 420, o: 330, s: 480, t: 480 },
  shut: { w: 520, h: 560, r: 560, x: 420, b: 150, o: 620, s: 480, t: 480 },
  turn: { w: 400, h: 340, r: 400, x: 400, b: 420, o: 400, s: 480, t: 480 },
  settle: { w: 380, h: 400, r: 400, x: 380, b: 150, o: 400, s: 480, t: 480 },
};

/** How many pixels past its mark each part may run; none is no overshoot at all. Shut, the width pinches in past the pill. */
const PAST: Record<ShapeMotion, Partial<Shape>> = {
  open: { w: 11, h: 10, x: 2 },
  shut: { w: 9, x: 3 },
  turn: { h: 6 },
  settle: { w: 5, h: 2, x: 3 },
};
/** The parts without a length have a share of critical damping instead: a press springs back, the bubble bobs once. */
const SHARE: Partial<Shape> = { s: 0.42, t: 0.4, b: 0.6 };
/** Never more than this share of the way there, or a two-pixel change would shake. */
const MOST = 0.09;

/** The damping ratio of a spring that runs `past` px beyond a mark `travel` px away (its step response, solved back). */
export function dampingRatio(travel: number, past: number): number {
  if (past <= 0) return 1;
  const l = Math.log(Math.min(MOST, past / Math.max(1, Math.abs(travel))));
  return -l / Math.sqrt(Math.PI * Math.PI + l * l);
}

/** The damping of every part for the trip it is about to make. */
export function damped(motion: ShapeMotion, from: Record<Axis, SpringState>, to: Shape): Shape {
  const out = {} as Shape;
  for (const axis of Object.keys(to) as Axis[]) {
    const ratio = SHARE[axis] ?? dampingRatio(to[axis] - from[axis].x, PAST[motion][axis] ?? 0);
    out[axis] = 2 * Math.sqrt(SHAPES[motion][axis]) * ratio;
  }
  return out;
}

const clamp = (n: number) => Math.min(1, Math.max(0, n));

/** Most in the middle of the way, nothing at either end: how much the surface thins and its corners round as it pours. */
export function bloom(open: number): number {
  const at = clamp(open);
  return 4 * at * (1 - at);
}

/** How clear the contents are: they come into focus once the surface has a fifth of its size, and are sharp before it lands. */
export function appear(open: number): number {
  const at = clamp((open - 0.18) / 0.62);
  return at * at * (3 - 2 * at);
}

/** The bubble before it is out: its size, and how much of its width still lies behind the pill. */
export const OUT = { from: 0.55, behind: 0.9 };

/** The gap (px) at which the neck breaks: just short of the 6 px the bubble comes to rest at. */
const BREAK = 5.6;
/** How deep the two overlap (px) when there is first a notch between their round ends for the neck to fill. */
const JOIN = 7;

/** A box's right side `y` px above its foot, as how far in from its widest: its corners are `r` round. */
function inset(y: number, h: number, r: number): number {
  const corner = Math.min(r, h / 2);
  const into = corner - Math.min(y, h - y);
  return into <= 0 ? 0 : corner - Math.sqrt(Math.max(0, corner * corner - into * into));
}

/** The surface's end the neck hangs from: its right edge, its height and its corners. The bubble's: its left edge, height, and size. */
export interface NeckEnds {
  end: number;
  height: number;
  radius: number;
  near: number;
  tall: number;
  size: number;
  /** How far the bubble's foot is above the surface's: beside a taller face (dictation) it hangs at the middle. */
  lift?: number;
}

/**
 * The neck between the surface's end and the bubble's near edge, with y 0 at their foot: `fill` joins the two outlines,
 * `edge` is only its two curves, for the hairline. Empty while the bubble is still behind the pill, and once it has broken
 * away.
 */
export function neckPath({ end, height, radius, near, tall, size, lift = 0 }: NeckEnds): { fill: string; edge: string } {
  const none = { fill: "", edge: "" };
  const gap = near - end;
  const middle = tall / 2;
  const r = middle * size;
  if (!(gap < BREAK) || gap < -JOIN) return none;
  const t = clamp((gap + JOIN) / (JOIN + BREAK));
  // It holds both ends high up while they overlap, and slides down to a thread between them as it stretches.
  const hold = r * (0.8 - 0.34 * t);
  const waist = hold * (0.16 + 0.84 * (1 - t));
  const pull = 2 * waist - hold;
  const far = near + inset(r - hold, 2 * r, r);
  const [topX, footX] = [end - inset(lift + middle + hold, height, radius), end - inset(lift + middle - hold, height, radius)];
  if (far - Math.max(topX, footX) < 0.5) return none;
  const f = (n: number) => n.toFixed(2);
  const top = `M${f(topX)} ${f(-middle - hold)}Q${f((topX + far) / 2)} ${f(-middle - pull)} ${f(far)} ${f(-middle - hold)}`;
  const foot = `${f(far)} ${f(-middle + hold)}Q${f((footX + far) / 2)} ${f(-middle + pull)} ${f(footX)} ${f(-middle + hold)}`;
  // The fill reaches a pixel under both outlines, over their own hairlines.
  const fill = `M${f(topX - 1.5)} ${f(-middle - hold)}L${top.slice(1)}h1.5V${f(-middle + hold)}L${foot}h-1.5Z`;
  return { fill, edge: `${top}M${foot}` };
}
