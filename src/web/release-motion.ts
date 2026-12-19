// Signed distance along the gesture axis (px), event time (ms).
export interface Sample { dx: number; dy: number; at: number }
export const RELEASE_TRAVEL = 90;

export function sample(points: Sample[], point: Sample): void {
  while (points.length && point.at - points[0]!.at > 80) points.shift();
  points.push(point);
}

export function releaseIntent(samples: readonly Sample[], threshold = RELEASE_TRAVEL, cancelled = false) {
  const end = samples.at(-1);
  if (!end || cancelled) return { action: "back", dx: end?.dx ?? 0, vx: 0, vy: 0 } as const;
  const start = samples.find(s => end.at - s.at <= 80)!;
  const elapsed = end.at - start.at;
  const vx = elapsed > 0 ? (end.dx - start.dx) / elapsed : 0;
  const vy = elapsed > 0 ? (end.dy - start.dy) / elapsed : 0;
  const flick = Math.abs(vx) > 0.4 && end.dx * vx > 0 && Math.abs(vx) > Math.abs(vy);
  const dismiss = Math.abs(end.dx) > Math.abs(end.dy) && (Math.abs(end.dx) > threshold || flick);
  return { action: dismiss ? "dismiss" : "back", dx: end.dx, vx, vy } as const;
}
