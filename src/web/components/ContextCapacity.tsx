// The context capacity meter: the window as filled, free, and the harness's reported
// categories in one thin gauge, drawn inside the section the popover and the full
// dialog already have — no new panel, no new decorative effect. Fractions travel as
// custom properties through the style prop (CSSOM, so the strict CSP allows them);
// colours come from the caller, which owns the category swatches.
import type { CSSProperties } from "react";
import type { CapacityMix } from "../usage.js";

const vars = (v: Record<string, string | number>) => v as CSSProperties;
const full = (n: number) => n.toLocaleString("en-US");

export function ContextCapacity({
  mix,
  colorAt,
}: {
  mix: CapacityMix;
  /** Colour of the category at `mix.categories`' index; the caller owns the swatches. */
  colorAt: (index: number) => string;
}) {
  const label =
    `Context capacity: ${Math.round(mix.filledShare)}% of the window used` +
    (mix.freeTokens !== null ? `, ${full(mix.freeTokens)} tokens free` : "");
  return (
    <div className="capacity" data-testid="context-capacity">
      <div className="capacity-bar" role="img" aria-label={label}>
        {mix.categories.map((c, i) => (
          <span key={c.id} style={vars({ "--w": `${c.share}%`, "--c": colorAt(i) })} />
        ))}
        {mix.freeTokens !== null ? <span className="is-free" style={vars({ "--w": `${mix.freeShare}%` })} /> : null}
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
