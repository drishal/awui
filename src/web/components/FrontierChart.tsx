// Compare's chart: the listed models by score and price, and the frontier through the ones no cheaper model outscores.
// Where everything goes is shared/model-frontier.ts's; this draws it and hands a pointer to the list under it, which is
// also its table: the highlighted row's dot is the one named here, and each row says its own score and price.
import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { frontierChart, nearestDot, priceWords, type FrontierPoint } from "../../shared/model-frontier.js";

/** The chart's height, and what it keeps where the panel is short, so its list still has rows to show. */
const HEIGHT = 156;
const SHORT = 124;
/** How far from a dot a pointer still means it. */
const REACH = 22;

export function FrontierChart({ points, short, active, current, onPoint, onPick }: {
  points: FrontierPoint[];
  short: boolean;
  /** The highlighted row's model, and the chat's own, as `ModelInfo.key`s. */
  active: string | null;
  current: string | null;
  onPoint: (point: FrontierPoint) => void;
  onPick: (point: FrontierPoint) => void;
}) {
  const height = short ? SHORT : HEIGHT;
  const box = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const read = () => setWidth(el.clientWidth);
    read();
    const watch = new ResizeObserver(read);
    watch.observe(el);
    return () => watch.disconnect();
  }, []);
  const chart = useMemo(() => frontierChart(points, { width, height, left: 28, right: 10, top: 20, bottom: 24 }), [points, width, height]);
  const [near, setNear] = useState(false);
  const at = (e: React.PointerEvent | React.MouseEvent) => {
    const rect = e.currentTarget.getBoundingClientRect();
    // The panel may still be growing: a pointer's place is a share of the box as it is drawn now.
    const key = nearestDot(chart.dots, ((e.clientX - rect.left) / rect.width) * width, ((e.clientY - rect.top) / rect.height) * height, REACH);
    return points.find((p) => p.key === key) ?? null;
  };
  const lit = points.findIndex((p) => active !== null && p.models.includes(active));
  const point = points[lit];
  const dot = chart.dots[lit];
  const line = chart.line.map(([x, y], i) => `${i === 0 ? "M" : "L"}${x.toFixed(1)} ${y.toFixed(1)}`).join("");
  const best = points.filter((p) => p.frontier).map((p) => p.name);
  return (
    <div
      ref={box}
      className={`frontier${near ? " is-near" : ""}`}
      style={{ height }}
      data-testid="model-frontier"
      onPointerMove={(e) => {
        const hit = at(e);
        setNear(hit !== null);
        if (hit && hit !== point) onPoint(hit);
      }}
      onPointerLeave={() => setNear(false)}
      onClick={(e) => {
        const hit = at(e);
        if (hit) onPick(hit);
      }}
    >
      {width > 0 ? (
        <svg width={width} height={height} role="img" aria-label={`${points.length} models by score and price. Best at their price: ${best.join(", ")}`}>
          {chart.yTicks.map((tick) => (
            <g key={tick.label}>
              <line className="frontier-grid" x1={28} x2={width - 10} y1={tick.at} y2={tick.at} />
              <text className="frontier-tick" x={22} y={tick.at} textAnchor="end" dominantBaseline="central">{tick.label}</text>
            </g>
          ))}
          {chart.xTicks.map((tick) => (
            <text key={tick.label} className="frontier-tick" x={tick.at} y={height - 9} textAnchor="middle" dominantBaseline="central">{tick.label}</text>
          ))}
          <text className="frontier-tick" x={8} y={9} dominantBaseline="central">Score by price per million tokens</text>
          <path key={line} className="frontier-line" d={line} />
          {points.map((p, i) => {
            const place = chart.dots[i]!;
            return (
              <g key={p.key} className={`frontier-dot${p.frontier ? " is-best" : ""}${i === lit ? " is-active" : ""}${current !== null && p.models.includes(current) ? " is-current" : ""}`} style={{ transform: `translate(${place.x}px, ${place.y}px)` }}>
                <circle className="frontier-ring" r={8} />
                <circle className="frontier-mark" r={4.5} />
              </g>
            );
          })}
          {chart.labels.filter((label) => label.key !== point?.key).map((label) => (
            <text key={label.key} className="frontier-name" x={label.x} y={label.y} dominantBaseline="central">{label.text}</text>
          ))}
        </svg>
      ) : null}
      {point && dot ? (
        <div className={`frontier-tip${dot.y < 52 ? " is-under" : ""}${dot.x > width / 2 ? " is-left" : ""}`} aria-hidden="true" style={{ left: dot.x, top: dot.y }}>
          <strong>{point.name}</strong>
          <span>{point.score} · {priceWords(point.price)}</span>
        </div>
      ) : null}
    </div>
  );
}
