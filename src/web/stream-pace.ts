// A streaming answer drawn at a steady typing pace instead of in the chunks the harness sends it in, so it
// reads as one smooth flow. Pure: `revealStep` says how far to show after a frame, `revealCut` keeps a word
// or Markdown token from being shown half-made, `usePacedText` (hooks side) drives them from animation frames.
// The same two functions live in src/atui/fx.ts and crates/awui-view/src/stream_pace.rs, so the three clients pace alike.

/**
 * How many characters of a streaming text to show after `ms` more: at least a steady typing pace, faster the
 * further behind it is (so a big chunk catches up within a few frames instead of lagging for seconds).
 */
export function revealStep(shown: number, target: number, ms: number): number {
  if (shown >= target) return target;
  const behind = target - shown;
  const perSecond = Math.max(90, behind * 6);
  return Math.min(target, shown + Math.max(1, Math.ceil((perSecond * ms) / 1000)));
}

/** Where to cut `text` near `n` characters so a word is not shown half-made. */
export function revealCut(text: string, n: number): string {
  if (n >= text.length) return text;
  const space = text.lastIndexOf(" ", n);
  const newline = text.lastIndexOf("\n", n);
  const at = Math.max(space, newline);
  return text.slice(0, at > 0 && at > n - 12 ? at : n);
}
