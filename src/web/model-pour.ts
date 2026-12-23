// The model picker pours out of its chip. Behind the panel's words a bare surface grows from the chip's own box to the
// panel's, on the status island's springs (island-motion.ts), and the words come into focus inside it once it has most
// of its size. Shutting draws it back into the chip.
//
// Only that empty surface changes size: the words are laid out once, at rest, and are cut to the surface while it moves,
// so nothing is scaled and no row is laid out twice. At rest the surface is gone and the panel wears its own face again.
import { useLayoutEffect, useRef, type RefObject } from "react";
import { stepSpring, type SpringState } from "./effort-spring.js";
import { appear, bloom, damped, SHAPES, type Axis, type Shape } from "./island-motion.js";
import { boxOf } from "./measure.js";
import { motionOff } from "./morph.js";

const AXES: Axis[] = ["w", "h", "r", "x", "b", "o", "s", "t"];

/** How open a sheet's surface is when it is whole: under this it is melting out of what was pressed. */
const MELT = 0.08;

/** The surface's shape over a box, both in the panel's own coordinates: `x` its middle, `b` its foot. */
export function shapeOf(box: { left: number; top: number; width: number; height: number }, radius: number, open: number): Shape {
  return { w: box.width, h: box.height, r: radius, x: box.left + box.width / 2, b: box.top + box.height, o: open, s: 1, t: 1 };
}

/**
 * Pour `shell` (and the cut of `body`) from the trigger to the panel while it opens, and back while it leaves. `panel`
 * wears `data-pouring` meanwhile, so its own face stays off. A phone's sheet, reduced motion, and a panel that glides
 * in from the menu beside it (model-morph.ts sets `data-glide`) keep their own arrival. A `sheet` (sheet-pour.ts) is
 * fixed and pours all the same; its surface melts out of what was pressed and into it again, whose words stay put.
 */
export function usePour(trigger: RefObject<HTMLElement | null>, panel: RefObject<HTMLElement | null>, shell: RefObject<HTMLElement | null>, body: RefObject<HTMLElement | null>, visible: boolean, leaving: boolean, sheet = false): void {
  const springs = useRef<Record<Axis, SpringState> | null>(null);
  useLayoutEffect(() => {
    if (!visible) {
      springs.current = null;
      return;
    }
    const face = panel.current;
    const surface = shell.current;
    const inside = body.current;
    const chip = trigger.current;
    if (!face || !surface || !inside || !chip) return;
    const style = getComputedStyle(face);
    if (motionOff() || document.hidden || (style.position === "fixed" && !sheet) || (!leaving && face.dataset.glide !== undefined)) return;
    let at = face.getBoundingClientRect();
    const from = boxOf(chip);
    let width = face.offsetWidth;
    let height = face.offsetHeight;
    const corner = Number.parseFloat(style.borderTopLeftRadius) || 0;
    const whole = shapeOf({ left: 0, top: 0, width, height }, corner, 1);
    const seed = shapeOf({ left: from.left - at.left, top: from.top - at.top, width: from.width, height: from.height }, Number.parseFloat(getComputedStyle(chip).borderTopLeftRadius) || 0, 0);
    let target = leaving ? seed : whole;
    const start = leaving ? whole : seed;
    const s = (springs.current ??= Object.fromEntries(AXES.map((axis) => [axis, { x: start[axis], v: 0 }])) as Record<Axis, SpringState>);
    const motion = leaving ? "shut" : "open";
    const damping = damped(motion, s, target);
    // The foot travels a short way beside the height, and must not run past the panel's own.
    damping.b = 2 * Math.sqrt(SHAPES.open.b);

    const draw = () => {
      const mid = bloom(s.o.x);
      const w = Math.max(0, s.w.x * (1 - 0.05 * mid));
      const h = Math.max(0, s.h.x);
      const left = s.x.x - w / 2;
      const top = s.b.x - h;
      const r = Math.max(0, s.r.x + 14 * mid);
      surface.style.width = `${w}px`;
      surface.style.height = `${h}px`;
      surface.style.transform = `translate(${left}px, ${top}px)`;
      surface.style.borderRadius = `${r}px`;
      inside.style.clipPath = `inset(${top}px ${width - left - w}px ${height - top - h}px ${left}px round ${r}px)`;
      inside.style.opacity = String(appear(s.o.x));
      if (sheet) surface.style.opacity = String(Math.min(1, Math.max(0, s.o.x / MELT)));
    };
    const rest = () => {
      resized.disconnect();
      delete face.dataset.pouring;
      inside.style.clipPath = "";
      inside.style.opacity = "";
      springs.current = null;
    };
    face.dataset.pouring = "";
    draw();
    // The panel is given the room it may take only once it is up, and a search can shorten it on the way: the surface
    // keeps its place on the page and heads for the panel as it is now.
    const resized = new ResizeObserver(() => {
      if (!springs.current || (face.offsetWidth === width && face.offsetHeight === height)) return;
      const now = face.getBoundingClientRect();
      const [dx, dy] = [now.left - at.left, now.top - at.top];
      at = now;
      width = face.offsetWidth;
      height = face.offsetHeight;
      s.x.x -= dx;
      s.b.x -= dy;
      target = leaving ? { ...target, x: target.x - dx, b: target.b - dy } : shapeOf({ left: 0, top: 0, width, height }, corner, 1);
      draw();
    });
    resized.observe(face);
    let before = performance.now();
    let frame = requestAnimationFrame(function step(now) {
      // A dropped frame is caught up in small steps, and a long stall is not replayed.
      const dt = Math.min(0.048, Math.max(0.001, (now - before) / 1000));
      before = now;
      const parts = Math.ceil(dt / 0.004);
      let moving = false;
      for (const axis of AXES) {
        const stiffness = axis === "b" ? SHAPES.open.b : SHAPES[motion][axis];
        for (let i = 0; i < parts; i++) stepSpring(s[axis], target[axis], stiffness, damping[axis], dt / parts);
        const unit = axis === "o" ? 0.004 : 0.2;
        if (Math.abs(target[axis] - s[axis].x) > unit || Math.abs(s[axis].v) > unit * 12) moving = true;
      }
      draw();
      if (moving) frame = requestAnimationFrame(step);
      // A leave stays as it is until the owner unmounts it.
      else if (!leaving) rest();
    });
    return () => {
      cancelAnimationFrame(frame);
      resized.disconnect();
      // Turned round midway (`springs` keeps its place and speed), or gone.
      if (!springs.current) rest();
    };
  }, [visible, leaving, trigger, panel, shell, body, sheet]);
}
