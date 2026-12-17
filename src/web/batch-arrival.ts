/** User-initiated batch arrival: real controls exist at once; only painting is staggered. */
export const BATCH_STEP_MS = 20;
export const BATCH_LIMIT = 4;

/** One previously present list did not reveal this row until a direct group action exposed it. */
export function batchEntry(index: number, chosen: boolean, reducedMotion: boolean): number {
  return chosen && !reducedMotion && index >= 0 && index < BATCH_LIMIT ? index * BATCH_STEP_MS : 0;
}

/** The tiny index for an incoming row. Past four rows everything starts together, never a cascade. */
export function batchIndices(ids: readonly string[], previous: readonly string[], chosen: boolean): number[] {
  if (!chosen) return ids.map(() => 0);
  const old = new Set(previous);
  let at = 0;
  return ids.map((id) => old.has(id) ? 0 : Math.min(BATCH_LIMIT - 1, at++) * BATCH_STEP_MS);
}
