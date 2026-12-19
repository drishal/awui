import { springRested, stepSpring, THUMB_SPRING, type SpringState } from "./effort-spring.js";

/** Sample the effort spring at fixed steps, independently of display refresh rate. */
export function springFrames(x: number, v: number, substeps = 1): SpringState[] {
  const state = { x, v };
  const frames = [];
  while (!springRested(state, 0) && frames.length < 120) {
    frames.push({ ...state });
    for (let i = 0; i < substeps; i++) {
      stepSpring(state, 0, THUMB_SPRING.stiffness, THUMB_SPRING.damping, 1 / (120 * substeps));
    }
  }
  frames.push({ x: 0, v: 0 });
  return frames;
}
