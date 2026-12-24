// Labels update on a whole period boundary, not an arbitrary interval from mount.
// A hidden page retains no timer. Returning to it updates immediately, then aligns.
export interface AlignedTimer {
  set: (callback: () => void, delay: number) => number;
  cancel: (handle: number) => void;
  listen: (callback: () => void) => () => void;
  visible: () => boolean;
}

/** Milliseconds to the next whole period; negative timestamps are handled too. */
export function nextAlignedDelay(now: number, periodMs: number): number {
  const remainder = ((now % periodMs) + periodMs) % periodMs;
  return remainder === 0 ? periodMs : periodMs - remainder;
}

/** The same timer inverted: ticks only while the page is hidden, and once when it goes hidden. */
export function hiddenAlignedTimer(deps: AlignedTimer = browserAlignedTimer()): AlignedTimer {
  return { ...deps, visible: () => !deps.visible() };
}

export function browserAlignedTimer(): AlignedTimer {
  return {
    set: (callback, delay) => window.setTimeout(callback, delay),
    cancel: (handle) => window.clearTimeout(handle),
    listen(callback) { document.addEventListener("visibilitychange", callback); return () => document.removeEventListener("visibilitychange", callback); },
    visible: () => !document.hidden,
  };
}

/** Schedule aligned callbacks until disposed. Event-callback may expose the newest clock. */
export function startAlignedTimer(callback: () => void, periodMs: number, now: () => number = Date.now, deps: AlignedTimer = browserAlignedTimer()): () => void {
  let handle: number | undefined;
  let stopped = false;
  const tick = () => {
    if (handle !== undefined) deps.cancel(handle);
    handle = undefined;
    if (stopped || !deps.visible()) return;
    callback();
    handle = deps.set(tick, nextAlignedDelay(now(), periodMs));
  };
  const stopListening = deps.listen(tick);
  handle = deps.set(tick, nextAlignedDelay(now(), periodMs));
  return () => { stopped = true; if (handle !== undefined) deps.cancel(handle); stopListening(); };
}
