// Interpolation of real Mermaid node coordinates. `before` and `after` are Pele's
// own local transform centres, so this stays a presentation tween, never a new graph.
// The preview restores the newest valid diagram on every exit, reduced motion,
// cleanup or cancellation; no RAF or outgoing node survives afterward.
import { durationMs, motionOff } from "./morph.js";
export type Centre = [number, number];
export function centresOf(svg: SVGSVGElement): Map<string, Centre> {
  return new Map([...svg.querySelectorAll<SVGGraphicsElement>("g.pele-node[data-id]")].map((node) => {
    const matrix = node.transform.baseVal.consolidate()?.matrix ?? node.getCTM();
    return [node.dataset.id ?? "", [matrix?.e ?? 0, matrix?.f ?? 0]];
  }));
}
export function midpoint(from: Centre, to: Centre, progress: number): Centre {
  return [from[0] + (to[0] - from[0]) * progress, from[1] + (to[1] - from[1]) * progress];
}
export function edgeEnds(path: SVGPathElement): [string, string] | null {
  const parsed = /^L_(.+)_(.+)_\d+$/.exec(path.parentElement?.getAttribute("data-id") ?? "");
  return parsed ? [parsed[1]!, parsed[2]!] : null;
}
function nodeAt(svg: SVGSVGElement, id: string, progress: number, before: Map<string, Centre>, after: Map<string, Centre>): void {
  const origin = before.get(id) ?? after.get(id) ?? [0, 0];
  const target = after.get(id) ?? [0, 0];
  const [x, y] = midpoint(origin, target, progress);
  svg.querySelector<SVGGraphicsElement>(`g.pele-node[data-id="${CSS.escape(id)}"]`)?.setAttribute("transform", `translate(${x},${y})`);
}
export function followEndpoints(svg: SVGSVGElement, before: Map<string, Centre>, after: Map<string, Centre>, progress: number): void {
  for (const path of svg.querySelectorAll<SVGPathElement>("g.pele-edge path")) {
    const pair = edgeEnds(path);
    if (!pair) continue;
    for (const id of pair) nodeAt(svg, id, progress, before, after);
    const from = before.get(pair[0]) ?? after.get(pair[0]) ?? [0, 0];
    const fromEnd = after.get(pair[0]) ?? [0, 0];
    const to = before.get(pair[1]) ?? after.get(pair[1]) ?? [0, 0];
    const toEnd = after.get(pair[1]) ?? [0, 0];
    const a = midpoint(from, fromEnd, progress), b = midpoint(to, toEnd, progress);
    path.setAttribute("d", `M${a[0]},${a[1]}L${b[0]},${b[1]}`);
  }
}
/** The latest known-good graph, stripped of motion-only overlapping identities. */
export function finishSvg(svg: SVGSVGElement, before: Map<string, Centre>, after: Map<string, Centre>): void {
  for (const node of svg.querySelectorAll<SVGGraphicsElement>("[data-mermaid-leaving]")) node.remove();
  for (const node of nodes(svg)) {
    for (const animation of node.getAnimations()) animation.cancel();
    node.removeAttribute("style");
  }
  for (const node of nodes(svg)) if (!after.has(node.dataset.id ?? "")) node.remove();
  for (const [id, to] of after) nodeAt(svg, id, 1, before, after);
  followEndpoints(svg, before, after, 1);
}
function nodes(svg: SVGSVGElement): SVGGraphicsElement[] { return [...svg.querySelectorAll<SVGGraphicsElement>("g.pele-node[data-id]")]; }

export function animateMermaidLayout(svg: SVGSVGElement, before: Map<string, Centre>, after: Map<string, Centre>, previous?: SVGSVGElement | null): () => void {
  if (motionOff() || !previous || before.size === 0) { finishSvg(svg, before, after); return () => undefined; }
  const duration = durationMs(svg, "--dur-spring", 380);
  const arrive = durationMs(svg, "--dur-enter", 180);
  for (const [id, target] of after) {
    if (before.has(id)) continue;
    const node = svg.querySelector<SVGGraphicsElement>(`g.pele-node[data-id="${CSS.escape(id)}"]`);
    if (node) node.animate([{ opacity: 0, transform: `translate(${target[0]}px, ${target[1]}px) scale(0.96)` }, { opacity: 1, transform: `translate(${target[0]}px, ${target[1]}px)` }], { duration: arrive, easing: "ease-out", fill: "backwards" });
  }
  for (const [id, old] of before) {
    if (after.has(id)) continue;
    const previousNode = previous.querySelector<SVGGraphicsElement>(`g.pele-node[data-id="${CSS.escape(id)}"]`);
    if (!previousNode) continue;
    const ghost = previousNode.cloneNode(true) as SVGGraphicsElement;
    ghost.dataset.mermaidLeaving = "1";
    ghost.style.pointerEvents = "none";
    svg.appendChild(ghost);
    ghost.animate([{ opacity: 1 }, { opacity: 0 }], { duration: durationMs(svg, "--dur-hover", 120), easing: "ease-out", fill: "forwards" });
    void old;
  }
  let handle = 0, ended = false;
  const started = performance.now();
  const tick = () => {
    if (ended) return;
    const progress = Math.min(1, (performance.now() - started) / duration);
    for (const id of after.keys()) nodeAt(svg, id, progress, before, after);
    followEndpoints(svg, before, after, progress);
    if (progress < 1) handle = requestAnimationFrame(tick); else done();
  };
  function done(): void {
    if (ended) return;
    ended = true;
    cancelAnimationFrame(handle);
    finishSvg(svg, before, after);
  }
  handle = requestAnimationFrame(tick);
  return done;
}
