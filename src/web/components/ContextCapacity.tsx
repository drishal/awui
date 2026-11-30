// The capacity meter's appearance follows Settings → Appearance → Motion. Its filled/free/category
// composition remains actual ContextUsage data; fluid motion happens along that measured width without
// remaking the reasons for it. Only the full view's hero bar draws the SVG wash; a narrow bar (the chip's
// popover, and every other meter) takes the one shared CSS leading edge (fluid-progress.css).
// No shader script, runtime dependency, external layout, or meter-local settings.
import type { CSSProperties } from "react";
import { useEffect, useId, useRef, useState } from "react";
import type { CapacityMix } from "../usage.js";
import { visibleShare } from "../usage.js";
import { capillaryAmp, capillaryMotionEnabled, fluidEffectsOn } from "../capillary.js";
import { motionOff } from "../morph.js";
import { contextSwatch } from "../context-swatch.js";

const vars = (v: Record<string, string | number>) => v as CSSProperties;
const full = (n: number) => n.toLocaleString("en-US");

/** The hero's wash: an SVG body and meniscus, drawn only by the chip's full view. */
function LiquidBar({ mix }: { mix: CapacityMix }) {
  const id = useId().replace(/[^-\w]/g, "");
  const [width, setWidth] = useState(0);
  const [visible, setVisible] = useState(() => !document.hidden);
  const creek = useRef<HTMLDivElement>(null);
  const reduce = motionOff();
  const motion = capillaryMotionEnabled("ambient", reduce, !visible);
  const depth = Math.min(100, mix.filledShare) / 100;
  const widthFill = (width / 100) * Math.max(depth * 100, depth > 0 ? 1 : 0);

  useEffect(() => {
    const root = creek.current;
    if (!root) return;
    const observer = new ResizeObserver(([reading]) => {
      const next = reading?.contentRect.width ?? 0;
      setWidth(Math.round(next));
    });
    observer.observe(root);
    const page = () => setVisible(!document.hidden);
    document.addEventListener("visibilitychange", page);
    return () => { observer.disconnect(); document.removeEventListener("visibilitychange", page); };
  }, []);

  const height = 18;
  const base = height / 2;
  const fluidDepth = capillaryAmp(depth);
  const pathX = Math.max(0, widthFill + height);
  const steps = 14;
  const parts: Array<{ end: number; color: string }> = [];
  for (const category of mix.categories) parts.push({ end: category.share, color: contextSwatch(category, parts.length) });
  if (mix.freeTokens !== null) parts.push({ end: 100, color: "var(--muted-text)" });
  const tide = (offset: number) => Array.from({ length: steps + 1 }, (_, i) => {
    const x = -height + ((pathX + height) * i / steps);
    const rise = motion ? Math.sin((x / 85) + 0.15) * fluidDepth : 0;
    return `${x.toFixed(1)},${(base + offset + rise).toFixed(1)}`;
  });
  return (
    <div ref={creek} className={`capillary${motion ? " is-moving" : ""}`} style={{ "--filled": `${widthFill}%`, "--depth": depth } as CSSProperties}>
      {width > 0 ? <svg role="presentation" width={width} height={height} viewBox={`0 0 ${width} ${height}`} preserveAspectRatio="none" aria-hidden="true">
        <defs>
          <clipPath id={`cap-${id}-channel`}><rect width={widthFill} height={height} /></clipPath>
          <linearGradient id={`cap-${id}-wash`} x1="0%" x2="100%" y1="100%" y2="0%">
            {parts.map((part, i) => { const start = parts[i - 1]?.end ?? 0; return <stop key={`${part.color}-${i}`} offset={`${start}%`} stopColor={part.color} />; })}
            {parts.map((part, i) => <stop key={`${part.color}-${i}-end`} offset={`${part.end}%`} stopColor={part.color} />)}
          </linearGradient>
        </defs>
        <g clipPath={`url(#cap-${id}-channel)`}><path className="capillary-depth-water" d={`M ${tide(-1).join(" L ")} L ${pathX},${height} L 0,${height} Z`} fill={`url(#cap-${id}-wash)`} /><path className="capillary-meniscus" d={`M ${tide(1).join(" L ")} L ${pathX},${base + 2.5} L 0,${base + 2.5} Z`} fill="var(--surface)" fillOpacity="0.1" /></g>
        <path d={`M ${widthFill},${base - 1.5} v 3`} stroke="currentColor" strokeOpacity="0.48" strokeWidth="0.65" />
      </svg> : null}
    </div>
  );
}

export function ContextCapacity({
  mix,
  hero = false,
}: {
  mix: CapacityMix;
  /** The chip's full view draws the SVG wash; every narrower bar keeps the plain one with the shared CSS edge. */
  hero?: boolean;
}) {
  const [liquid, setLiquid] = useState(fluidEffectsOn);
  useEffect(() => {
    const change = (event: Event) => setLiquid(Boolean((event as CustomEvent<boolean>).detail));
    window.addEventListener("awui:fluid-effects", change);
    return () => window.removeEventListener("awui:fluid-effects", change);
  }, []);
  const wash = hero && liquid;
  const label =
    `Context capacity: ${Math.round(mix.filledShare)}% of the window used` +
    (mix.freeTokens !== null ? `, ${full(mix.freeTokens)} tokens free` : "");
  return (
    <div className="capacity" data-testid="context-capacity">
      {wash ? <LiquidBar mix={mix} /> : null}
      <div className={`capacity-bar fluid-fill${wash ? " is-liquid-bar" : ""}`} role="img" aria-label={label} style={vars({ "--filled": `${visibleShare(mix.filledShare)}%` })}>
        {mix.categories.map((c, i) => (
          <span key={c.id} style={vars({ "--w": `${visibleShare(c.share)}%`, "--c": contextSwatch(c, i) })} />
        ))}
        {mix.freeTokens !== null ? <span className="is-free" style={vars({ "--w": `${visibleShare(mix.freeShare)}%` })} /> : null}
      </div>
      <p className="capacity-legend">
        <span>
          Filled <b>{full(mix.filledTokens)}</b> · {Math.round(mix.filledShare)}%
        </span>
        {mix.freeTokens !== null ? (
          <span>
            Free <b>{full(mix.freeTokens)}</b> · {Math.round(mix.freeShare)}%
          </span>
        ) : null}
        {mix.categories.length > 0 ? (
          <span title="What the harness's named categories add up to; an estimate that may not cover the whole window">
            Reported <b>{full(mix.reportedTokens)}</b> · {Math.round(mix.reportedShare)}% (estimate)
          </span>
        ) : null}
      </p>
    </div>
  );
}
