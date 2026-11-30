// The capacity meter's appearance follows Settings → Appearance → Motion. Its filled/free/category
// composition remains actual ContextUsage data; fluid motion happens along that measured width without
// remaking the reasons for it. A narrow bar (the chip's popover) draws the measured slices and takes the
// one shared CSS leading edge (fluid-progress.css); the chip's full view asks for the legend alone, because
// its segmented window meter is the one bar there and a second one read as a duplicate.
// No shader script, runtime dependency, external layout, or meter-local settings.
import type { CSSProperties } from "react";
import type { CapacityMix } from "../usage.js";
import { visibleShare } from "../usage.js";
import { contextSwatch } from "../context-swatch.js";

const vars = (v: Record<string, string | number>) => v as CSSProperties;
const full = (n: number) => n.toLocaleString("en-US");

export function ContextCapacity({
  mix,
  bar = true,
}: {
  mix: CapacityMix;
  /** The narrow measured bar; the full view passes false and keeps only the legend above its own meter. */
  bar?: boolean;
}) {
  const label =
    `Context capacity: ${Math.round(mix.filledShare)}% of the window used` +
    (mix.freeTokens !== null ? `, ${full(mix.freeTokens)} tokens free` : "");
  return (
    <div className="capacity" data-testid="context-capacity">
      {bar ? (
        <div className="capacity-bar fluid-fill is-partial" role="img" aria-label={label} style={vars({ "--filled": `${visibleShare(mix.filledShare)}%` })}>
          {mix.categories.map((c, i) => (
            <span key={c.id} style={vars({ "--w": `${visibleShare(c.share)}%`, "--c": contextSwatch(c, i) })} />
          ))}
          {mix.freeTokens !== null ? <span className="is-free" style={vars({ "--w": `${visibleShare(mix.freeShare)}%` })} /> : null}
        </div>
      ) : null}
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
