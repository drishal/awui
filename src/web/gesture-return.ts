import { motionOff } from "./morph.js";
import { springFrames } from "./spring-flight.js";

/** A new press cancels the pending frame and takes over the last painted offset. */
export function springBack(x: number, v: number, write: (x: number) => void): () => void {
  // Appearance → Motion "Simple" clears this attribute: a released gesture snaps home instead of springing.
  const frames = motionOff() || !document.documentElement?.hasAttribute("data-fluid-effects") ? [] : springFrames(x, v);
  const start = performance.now();
  let frame = 0;
  const tick = (now: number) => {
    const i = Math.max(0, Math.floor((now - start) * 0.12));
    if (i >= frames.length - 1 || motionOff()) return write(0);
    write(frames[i]!.x);
    frame = requestAnimationFrame(tick);
  };
  tick(start);
  return () => cancelAnimationFrame(frame);
}
