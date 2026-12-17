// Persistent CSS indicators share a 30 Hz sample clock. Paused CSS animations
// receive explicit currentTime samples: their existing curve and duration decide
// appearance; this module only decides when a visible indicator draws. Finite
// entrance, spring, and gesture animations never belong to this clock.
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
      const box = element.getBoundingClientRect();
      callback(box.bottom > 0 && box.right > 0 && box.top < innerHeight && box.left < innerWidth);
      // Observe hidden nodes too. Scrolling into view must restart their clock.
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

/** Persistent clocks in this window. Inactive clocks return to ordinary CSS. */
export class IndicatorClock {
  private readonly watched = new Map<HTMLElement, () => void>();
  private readonly visible = new Set<HTMLElement>();
  private readonly sampled = new Map<Animation, number>();
  private activeAnimations = new Set<Animation>();
  private readonly scheduler: FrameScheduler;
  private mutations?: MutationObserver;
  private stopListening?: () => void;

  constructor(private readonly schedule: IndicatorSchedule = browserIndicatorSchedule(), private readonly now: () => number = () => performance.now()) {
    const deps: FrameDeps = { requestFrame: schedule.requestFrame, cancelFrame: schedule.cancelFrame };
    this.scheduler = new FrameScheduler((time) => this.draw(time), deps, INDICATOR_STEP_MS);
  }

  start(): void {
    if (this.stopListening) return;
    this.stopListening = this.schedule.listen(() => this.scan());
    if (typeof MutationObserver !== "undefined") {
      this.mutations = new MutationObserver(() => this.scan());
      this.mutations.observe(document.documentElement, { childList: true, subtree: true });
    }
    this.scan();
  }

  /** Reconcile mounted nodes before looking at their CSS animations. */
  scan(): void {
    for (const element of document.querySelectorAll<HTMLElement>(INDICATORS)) {
      if (this.watched.has(element)) continue;
      this.watched.set(element, this.schedule.observe(element, (visible) => {
        if (visible) this.visible.add(element); else this.visible.delete(element);
        this.reconcile();
      }));
    }
    for (const [element, unobserve] of this.watched) {
      if (element.isConnected) continue;
      unobserve();
      this.visible.delete(element);
      this.watched.delete(element);
    }
    this.reconcile();
  }

  private reconcile(): void {
    const active = this.schedule.active() && this.schedule.still?.() !== true;
    const next = new Set<Animation>();
    for (const element of this.watched.keys()) {
      const on = active && this.visible.has(element);
      element.toggleAttribute("data-motion-still", !on || this.schedule.still?.() === true);
      if (!on) continue;
      for (const animation of element.getAnimations({ subtree: true })) {
        const timing = animation.effect?.getTiming();
        if (timing?.iterations !== Infinity || timing.duration === 0) continue;
        next.add(animation);
        if (!this.activeAnimations.has(animation)) {
          animation.pause();
          this.sampled.set(animation, this.now());
        }
      }
    }
    // CSS does no work while an element is offscreen or this page is hidden.
    // Stay paused at the known phase; a new run never shares this clock.
    for (const animation of this.activeAnimations) if (!next.has(animation)) {
      animation.pause();
      this.sampled.delete(animation);
    }
    this.activeAnimations = next;
    if (next.size === 0 || !active) {
      this.scheduler.setVisible(false);
      this.scheduler.dispose();
      return;
    }
    this.scheduler.setVisible(true);
    this.scheduler.request();
  }

  private draw(time: number): void {
    for (const animation of this.activeAnimations) {
      const before = this.sampled.get(animation);
      if (before === undefined) continue;
      animation.currentTime = Number(animation.currentTime ?? 0) + (time - before) * animation.playbackRate;
      this.sampled.set(animation, time);
    }
    // A settled no-iteration indicator must stop even without a DOM mutation.
    this.scan();
  }

  dispose(): void {
    this.stopListening?.();
    this.stopListening = undefined;
    this.mutations?.disconnect();
    for (const unobserve of this.watched.values()) unobserve();
    for (const animation of this.activeAnimations) animation.pause();
    this.watched.clear();
    this.visible.clear();
    this.activeAnimations.clear();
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
