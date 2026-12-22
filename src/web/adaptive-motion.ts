// Persistent CSS indicators, run as cheaply as each one can be. A mark that only moves or fades (transform,
// opacity) belongs to the browser's compositor: it plays natively, at the display's own rate, and keeps its
// pace while the page is busy, since no script and no style pass touches it. The rest (a gradient's sheen, a
// path inside an SVG) cost a style and a paint per step, so those are held paused and stepped together by one
// 30 Hz sample clock. Either way the CSS curve and duration decide appearance; this module only decides when a
// mark runs. Finite entrance, spring, and gesture animations never belong here.
// A mark is found by the browser's own animationstart event, never by searching the page: a scan per DOM
// change read every row's animations (and so forced a style pass) on each streamed word.
// Visibility is per element: one off-screen call cannot stop a visible Stop mark.

import { FrameScheduler, type FrameDeps } from "./terminal/frame-scheduler.js";

export const INDICATOR_STEP_MS = 1000 / 30;
export const INDICATORS = ".working-ring, .rays, .spinner, .typing, .round-btn.is-stop, .status-running, .status-compacting, .session.has-avatar, .drow-head, .composer-sending";

export interface IndicatorSchedule {
  requestFrame: (callback: FrameRequestCallback) => number;
  cancelFrame: (handle: number) => void;
  observe: (element: HTMLElement, callback: (visible: boolean) => void) => () => void;
  listen: (callback: () => void) => () => void;
  active: () => boolean;
  /** Low battery/data modes are read alongside visibility. */
  still?: () => boolean;
}

/** Browser visibility and progressive reduced-data signals. */
export function browserIndicatorSchedule(): IndicatorSchedule {
  const motion = matchMedia("(prefers-reduced-motion: reduce)");
  const data = matchMedia("(prefers-reduced-data: reduce)");
  const connection = (navigator as Navigator & { connection?: { saveData?: boolean; addEventListener?: (type: string, fn: () => void) => void } }).connection;
  const active = () => !document.hidden && document.hasFocus() && !motion.matches && !data.matches && !connection?.saveData;
  let observer: IntersectionObserver | undefined;
  const callbacks = new Map<Element, (visible: boolean) => void>();
  return {
    requestFrame: (callback) => requestAnimationFrame(callback),
    cancelFrame: (handle) => cancelAnimationFrame(handle),
    observe(element, callback) {
      if (typeof IntersectionObserver === "undefined") { callback(true); return () => undefined; }
      observer ??= new IntersectionObserver((entries) => {
        for (const entry of entries) callbacks.get(entry.target)?.(entry.isIntersecting);
      });
      callbacks.set(element, callback);
      // The observer answers in the next frame without a layout read here, and it answers for hidden nodes too:
      // scrolling into view must restart their clock.
      observer.observe(element);
      return () => { callbacks.delete(element); observer?.unobserve(element); };
    },
    listen(callback) {
      for (const [target, event] of [[document, "visibilitychange"], [window, "focus"], [window, "blur"]] as const) target.addEventListener(event, callback);
      motion.addEventListener("change", callback);
      data.addEventListener("change", callback);
      connection?.addEventListener?.("change", callback);
      return () => {
        document.removeEventListener("visibilitychange", callback);
        window.removeEventListener("focus", callback);
        window.removeEventListener("blur", callback);
        motion.removeEventListener("change", callback);
        data.removeEventListener("change", callback);
      };
    },
    active,
    // Explicit low-data modes keep a still ring after a visibility return too.
    still: () => data.matches || connection?.saveData === true,
  };
}

/** What the compositor can run by itself: nothing here is laid out or painted again per step. */
const COMPOSITED = new Set(["transform", "translate", "rotate", "scale", "opacity"]);
const KEYFRAME_FACTS = new Set(["offset", "computedOffset", "easing", "composite"]);

/** Whether the browser can play this animation off the main thread. A shape inside an SVG never can. */
export function runsOnCompositor(animation: Animation): boolean {
  const effect = animation.effect as KeyframeEffect | null;
  const frames = effect?.getKeyframes?.();
  if (!frames || frames.length === 0) return false;
  const svg = (effect?.target as SVGElement | null | undefined)?.ownerSVGElement;
  return !svg && frames.every((frame) => Object.keys(frame).every((name) => KEYFRAME_FACTS.has(name) || COMPOSITED.has(name)));
}

interface Mark {
  unobserve: () => void;
  visible: boolean;
  /** Its endless animations, and whether each plays by itself (true) or is stepped by the clock. */
  animations: Map<Animation, boolean>;
}

/** Persistent clocks in this window. Inactive clocks return to ordinary CSS. */
export class IndicatorClock {
  private readonly marks = new Map<HTMLElement, Mark>();
  /** The stepped animations of the marks that can be seen, by the time each was last given. */
  private readonly sampled = new Map<Animation, number>();
  private readonly scheduler: FrameScheduler;
  private stopListening?: () => void;

  constructor(private readonly schedule: IndicatorSchedule = browserIndicatorSchedule(), private readonly now: () => number = () => performance.now()) {
    const deps: FrameDeps = { requestFrame: schedule.requestFrame, cancelFrame: schedule.cancelFrame };
    this.scheduler = new FrameScheduler((time) => this.draw(time), deps, INDICATOR_STEP_MS);
  }

  start(): void {
    if (this.stopListening) return;
    const unlisten = this.schedule.listen(() => this.update());
    // Both events bubble, and a pseudo-element's name the element it belongs to.
    const changed = (event: Event) => {
      const element = (event.target as Element | null)?.closest?.<HTMLElement>(INDICATORS);
      if (element) this.adopt(element);
    };
    document.addEventListener?.("animationstart", changed);
    document.addEventListener?.("animationcancel", changed);
    this.stopListening = () => {
      unlisten();
      document.removeEventListener?.("animationstart", changed);
      document.removeEventListener?.("animationcancel", changed);
    };
    this.scan();
  }

  /** Read every indicator on the page afresh: what was already running when the clock starts. */
  scan(): void {
    for (const element of document.querySelectorAll<HTMLElement>(INDICATORS)) this.read(element);
    this.update();
  }

  private adopt(element: HTMLElement): void {
    this.read(element);
    this.update();
  }

  /** One element's endless animations, as the browser has them now. An element with none is not watched. */
  private read(element: HTMLElement): void {
    const animations = new Map<Animation, boolean>();
    const known = this.marks.get(element);
    for (const animation of element.getAnimations({ subtree: true })) {
      const timing = animation.effect?.getTiming();
      if (timing?.iterations !== Infinity || timing.duration === 0) continue;
      animations.set(animation, known?.animations.get(animation) ?? runsOnCompositor(animation));
    }
    if (known) {
      for (const animation of known.animations.keys()) if (!animations.has(animation)) this.sampled.delete(animation);
      known.animations = animations;
      return;
    }
    if (animations.size === 0) return;
    // Until the observer has answered, the mark simply runs as its CSS says.
    const mark: Mark = { unobserve: () => undefined, visible: true, animations };
    this.marks.set(element, mark);
    mark.unobserve = this.schedule.observe(element, (visible) => {
      mark.visible = visible;
      this.update();
    });
  }

  private forget(element: HTMLElement, mark: Mark): void {
    mark.unobserve();
    for (const animation of mark.animations.keys()) this.sampled.delete(animation);
    this.marks.delete(element);
  }

  /** Bring every mark in step with what can be seen and whether this window is in use. */
  private update(): void {
    const active = this.schedule.active() && this.schedule.still?.() !== true;
    for (const [element, mark] of this.marks) {
      if (!element.isConnected || mark.animations.size === 0) {
        element.toggleAttribute("data-motion-still", false);
        this.forget(element, mark);
        continue;
      }
      const on = active && mark.visible;
      element.toggleAttribute("data-motion-still", !on);
      for (const [animation, composited] of mark.animations) {
        if (composited) {
          if (on) { if (animation.playState === "paused") animation.play(); }
          else if (animation.playState === "running") animation.pause();
        } else if (!on) {
          // CSS does no work while an element is offscreen or this page is hidden: held at the known phase.
          animation.pause();
          this.sampled.delete(animation);
        } else if (!this.sampled.has(animation)) {
          animation.pause();
          this.sampled.set(animation, this.now());
        }
      }
    }
    if (this.sampled.size === 0) {
      this.scheduler.setVisible(false);
      this.scheduler.dispose();
      return;
    }
    this.scheduler.setVisible(true);
    this.scheduler.request();
  }

  private draw(time: number): void {
    let gone = false;
    for (const [animation, before] of this.sampled) {
      // A removed node fires no event the page can hear, so its clock ends here.
      if ((animation.effect as KeyframeEffect | null)?.target?.isConnected === false) { gone = true; continue; }
      animation.currentTime = Number(animation.currentTime ?? 0) + (time - before) * animation.playbackRate;
      this.sampled.set(animation, time);
    }
    if (gone) this.prune();
    if (this.sampled.size > 0) this.scheduler.request();
  }

  /** Let go of what left the page, whole marks and single animations alike. */
  private prune(): void {
    for (const [element, mark] of this.marks) {
      if (!element.isConnected) { this.forget(element, mark); continue; }
      for (const animation of mark.animations.keys()) {
        if ((animation.effect as KeyframeEffect | null)?.target?.isConnected !== false) continue;
        mark.animations.delete(animation);
        this.sampled.delete(animation);
      }
    }
  }

  dispose(): void {
    this.stopListening?.();
    this.stopListening = undefined;
    for (const mark of this.marks.values()) {
      mark.unobserve();
      for (const animation of mark.animations.keys()) animation.pause();
    }
    this.marks.clear();
    this.sampled.clear();
    this.scheduler.dispose();
  }
}

let clock: IndicatorClock | undefined;
/** Idempotent application bootstrap. Tests use their own clock and DOM. */
export function installAdaptiveMotion(): void {
  clock ??= new IndicatorClock();
  clock.start();
}
