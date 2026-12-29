// The Compare list's chart: a harness's models by score and price, and the frontier through them (the models no cheaper
// one outscores). Scores and list prices come from Stencil's public model catalogue, read by the server only when
// config.yml's `model_scores` is on; this module is the pure side, for the server (`catalogueScores`) and for every client
// (crates/awui-view/src/model_frontier.rs is its Rust twin, held to it by the view-golden fixtures).
import type { ModelInfo, ModelScore } from "./protocol.js";

/** What one catalogue keeps at most: it scores about sixty models today. */
export const MAX_MODEL_SCORES = 400;

/**
 * One model under every name a provider gives it: `us.anthropic.claude-opus-5-6-v1:0`, `anthropic/claude-opus-5.6` and
 * `claude-opus-5-6-20261101` are `claude-opus-5-6`. A `-fast` or `-free` route stays its own model: it has another price.
 */
export function modelScoreKey(id: string): string {
  const last = id.toLowerCase().split("/").pop()!;
  return last
    .replace(/[:@[(].*$/, "")
    .trim()
    .replace(/^(?:[a-z]+\.)+(?=[a-z])/, "")
    .replace(/[._ ]+/g, "-")
    .replace(/-v1$/, "")
    .replace(/-(?:\d{8}|\d{4}-\d{2}-\d{2}|\d{4}|latest)$/, "");
}

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);
const positive = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v) && v > 0;

/** The value most of the routes agree on; the lowest among equals. */
function common(values: number[]): number {
  const counts = new Map<number, number>();
  for (const v of values) counts.set(v, (counts.get(v) ?? 0) + 1);
  return [...counts.entries()].sort((a, b) => b[1] - a[1] || a[0] - b[0])[0]![0];
}

/**
 * The scored models of a catalogue (provider → `{ models: { id: { int, cost, name } } }`), one per model however many
 * providers sell it. The price is dollars per million tokens, blended three input to one output. Untrusted input: an
 * entry of another shape is left out.
 */
export function catalogueScores(catalogue: unknown): ModelScore[] {
  const found = new Map<string, { names: Map<string, number>; scores: number[]; prices: number[] }>();
  for (const provider of isObj(catalogue) ? Object.values(catalogue) : []) {
    if (!isObj(provider) || !isObj(provider.models)) continue;
    for (const [id, model] of Object.entries(provider.models)) {
      if (!isObj(model) || !positive(model.int) || model.int > 100 || !isObj(model.cost)) continue;
      const { input, output } = model.cost;
      if (!positive(input) || !positive(output)) continue;
      const price = Math.round(((3 * input + output) / 4) * 1000) / 1000;
      const key = modelScoreKey(id);
      if (price <= 0 || !/^[a-z0-9][a-z0-9-]{0,95}$/.test(key)) continue;
      const at = found.get(key) ?? { names: new Map<string, number>(), scores: [], prices: [] };
      const name = typeof model.name === "string" ? model.name.replace(/[^\x20-\x7e]+/g, " ").trim().slice(0, 64).trim() : "";
      if (name) at.names.set(name, (at.names.get(name) ?? 0) + 1);
      at.scores.push(model.int);
      at.prices.push(price);
      found.set(key, at);
    }
  }
  return [...found.entries()]
    .map(([key, at]) => ({
      key,
      name: [...at.names.entries()].sort((a, b) => b[1] - a[1] || a[0].length - b[0].length || (a[0] < b[0] ? -1 : 1))[0]?.[0] ?? key,
      score: common(at.scores),
      price: common(at.prices),
    }))
    .sort((a, b) => b.score - a.score || a.price - b.price || (a.key < b.key ? -1 : 1))
    .slice(0, MAX_MODEL_SCORES);
}

/** One dot: a scored model, and the list's own models it stands for (one model through two providers is one dot). */
export interface FrontierPoint extends ModelScore {
  /** `ModelInfo.key`s, in the list's order. */
  models: string[];
  /** No cheaper model scores as high. */
  frontier: boolean;
}

export interface Frontier {
  /** Cheapest first. */
  points: FrontierPoint[];
  /** Models of the list the catalogue has no score for. */
  unscored: number;
}

/** A model list as dots. */
export function modelFrontier(models: Array<Pick<ModelInfo, "key" | "id">>, scores: ModelScore[]): Frontier {
  const byKey = new Map(scores.map((s) => [s.key, s]));
  const points = new Map<string, FrontierPoint>();
  let unscored = 0;
  for (const model of models) {
    const score = byKey.get(modelScoreKey(model.id));
    if (!score) {
      unscored += 1;
      continue;
    }
    const point = points.get(score.key);
    if (point) point.models.push(model.key);
    else points.set(score.key, { ...score, models: [model.key], frontier: false });
  }
  const sorted = [...points.values()].sort((a, b) => a.price - b.price || b.score - a.score || (a.key < b.key ? -1 : 1));
  let best = 0;
  for (const point of sorted) {
    if (point.score <= best) continue;
    best = point.score;
    point.frontier = true;
  }
  return { points: sorted, unscored };
}

/** The chart's size and the room its axes take inside it. */
export interface ChartBox {
  width: number;
  height: number;
  left: number;
  right: number;
  top: number;
  bottom: number;
}

export interface ChartDot {
  key: string;
  x: number;
  y: number;
}
export interface ChartTick {
  at: number;
  label: string;
}
/** A name beside its dot: `x` is where the text starts, `y` its middle. */
export interface ChartLabel {
  key: string;
  text: string;
  x: number;
  y: number;
}
export interface FrontierChart {
  dots: ChartDot[];
  /** The frontier's corners, left to right: flat until the next model outscores it, then up. */
  line: Array<[number, number]>;
  /** Prices, on a log scale. */
  xTicks: ChartTick[];
  yTicks: ChartTick[];
  labels: ChartLabel[];
}

const PRICES = [0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1, 2, 5, 10, 20, 50, 100, 200, 500];
/** How wide a letter of the chart's small type is taken to be, and how tall its line. */
const LETTER = 5.8;
const LINE = 13;

/** "$0.12", "$1.4", "$25": a price as short as it stays useful. */
export function priceWords(price: number): string {
  if (price >= 10) return `$${Math.round(price)}`;
  if (price >= 1) return `$${Math.round(price * 10) / 10}`;
  return `$${Math.round(price * 100) / 100}`;
}

/** A row's own words for its dot: "Score 62 · $10 per 1M". */
export function scoreWords(model: Pick<ModelScore, "score" | "price">): string {
  return `Score ${model.score} · ${priceWords(model.price)} per 1M`;
}

/** Where everything of the chart goes, in pixels of `box`. */
export function frontierChart(points: FrontierPoint[], box: ChartBox): FrontierChart {
  if (points.length === 0) return { dots: [], line: [], xTicks: [], yTicks: [], labels: [] };
  const prices = points.map((p) => p.price);
  const scores = points.map((p) => p.score);
  const [x0, x1] = [Math.log(Math.min(...prices) / 1.4), Math.log(Math.max(...prices) * 1.4)];
  const [y0, y1] = [Math.min(...scores) - 4, Math.max(...scores) + 4];
  const px = (price: number) => box.left + ((Math.log(price) - x0) / (x1 - x0)) * (box.width - box.left - box.right);
  const py = (score: number) => box.top + ((y1 - score) / (y1 - y0)) * (box.height - box.top - box.bottom);

  const shown = PRICES.filter((p) => Math.log(p) >= x0 && Math.log(p) <= x1);
  const every = Math.ceil(shown.length / 6);
  const step = [5, 10, 20].find((s) => (y1 - y0) / s <= 5) ?? 50;
  const yTicks: ChartTick[] = [];
  for (let s = Math.max(0, Math.ceil(y0 / step) * step); s <= y1; s += step) yTicks.push({ at: py(s), label: String(s) });

  const dots = points.map((p) => ({ key: p.key, x: px(p.price), y: py(p.score) }));
  const line: Array<[number, number]> = [];
  points.forEach((p, i) => {
    if (!p.frontier) return;
    const dot = dots[i]!;
    const last = line[line.length - 1];
    if (last) line.push([dot.x, last[1]]);
    line.push([dot.x, dot.y]);
  });

  // The frontier's names, best model first, each where it covers no dot and no other name; one without room goes unnamed.
  type Rect = [left: number, top: number, right: number, bottom: number];
  const taken: Rect[] = dots.map((d) => [d.x - 5, d.y - 5, d.x + 5, d.y + 5]);
  const labels: ChartLabel[] = [];
  for (let i = points.length - 1; i >= 0; i--) {
    const point = points[i]!;
    if (!point.frontier) continue;
    const { x, y } = dots[i]!;
    const wide = point.name.length * LETTER;
    // Up and to the left is the side no model can be on: one there would have taken this one's place on the line.
    const spots: Array<[number, number]> = [[x - 9 - wide, y - 7], [x - 9 - wide, y], [x - wide / 2, y - 14], [x + 9, y + 8]];
    for (const [left, middle] of spots) {
      const rect: Rect = [left, middle - LINE / 2, left + wide, middle + LINE / 2];
      if (rect[0] < box.left || rect[2] > box.width || rect[1] < 0 || rect[3] > box.height - box.bottom) continue;
      if (taken.some((t) => t[0] < rect[2] && t[2] > rect[0] && t[1] < rect[3] && t[3] > rect[1])) continue;
      taken.push(rect);
      labels.push({ key: point.key, text: point.name, x: left, y: middle });
      break;
    }
  }
  return { dots, line, xTicks: shown.filter((_, i) => i % every === 0).map((p) => ({ at: px(p), label: priceWords(p) })), yTicks, labels };
}

/** The dot nearest a pointer, within `reach` pixels: a dot is smaller than a finger. */
export function nearestDot(dots: ChartDot[], x: number, y: number, reach: number): string | null {
  let best: string | null = null;
  let least = reach * reach;
  for (const dot of dots) {
    const far = (dot.x - x) * (dot.x - x) + (dot.y - y) * (dot.y - y);
    if (far > least) continue;
    least = far;
    best = dot.key;
  }
  return best;
}
