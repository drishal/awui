// Independent capillary-channel controls for the real capacity gauge. Shape is a
// bounded analytical wave around the actual used-space boundary, not inferred
// volume sent in a shader. No WebGL, audio, runtime dep, or external visual asset.
export function capillaryMotionEnabled(preference: "ambient" | "simple", reducedMotion: boolean, hidden: boolean): boolean {
  return preference === "ambient" && !reducedMotion && !hidden;
}

export function capillaryAmp(depth: number): number {
  return Math.min(1.1, 0.12 + Math.sqrt(Math.max(0, depth)) * 0.45);
}

/** Shallow depth carries 2 low-frequency waves (sub-pixel moving meniscus). */
export function capillaryWave(x: number, ticks: number): number {
  return Math.sin(x / 68 + ticks / 8) * 0.65 + Math.sin(x / 113 - ticks / 19) * 0.35;
}
