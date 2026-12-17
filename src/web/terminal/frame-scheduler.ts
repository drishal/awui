// When the terminal draws. Painting is requested by what changes (output, a resize, a scroll, a selection, focus) and
// happens at most once per animation frame; with nothing requested there is no requestAnimationFrame at all, so an idle
// terminal costs no wake-ups. Painting is also held back while the terminal cannot be seen (a hidden tab, a panel scrolled
// out of view, a zero-size box) and done once when it can again. The browser's functions are injected so this is
// testable without one. Persistent CSS indicators reuse the same scheduler with an optional 30 Hz cap.

export interface FrameDeps {
  requestFrame: (callback: (timestamp?: number) => void) => number;
  cancelFrame: (handle: number) => void;
}

export class FrameScheduler {
  private handle: number | null = null;
  private wanted = false;
  private visible = true;
  private paintedAt = Number.NEGATIVE_INFINITY;

  /** `paint` runs in a frame, only while visible, after a request. */
  constructor(private readonly paint: (timestamp: number) => void, private readonly deps: FrameDeps, private readonly minFrameMs = 0) {}

  /** Something changed: draw it in the next frame (or when the terminal can be seen again). */
  request(): void {
    this.wanted = true;
    this.arm();
  }

  /** Whether anything can be seen. Becoming visible with a draw outstanding schedules it. */
  setVisible(visible: boolean): void {
    this.visible = visible;
    if (visible && this.wanted && this.handle === null) this.arm();
    else if (!visible && this.handle !== null) {
      this.deps.cancelFrame(this.handle);
      this.handle = null;
    }
  }

  /** A frame is waiting. */
  get pending(): boolean { return this.handle !== null; }

  /** Drops anything outstanding (the terminal is gone). */
  dispose(): void {
    this.wanted = false;
    if (this.handle !== null) this.deps.cancelFrame(this.handle);
    this.handle = null;
  }

  private arm(): void {
    if (!this.wanted || !this.visible || this.handle !== null) return;
    this.handle = this.deps.requestFrame((timestamp) => {
      const now = timestamp ?? performance.now();
      this.handle = null;
      if (!this.wanted || !this.visible) return;
      if (this.minFrameMs > 0 && now - this.paintedAt < this.minFrameMs) {
        // Do not repaint before the cap. Keep the requested draw for the next frame.
        this.arm();
        return;
      }
      if (this.minFrameMs > 0 && now - this.paintedAt < this.minFrameMs * 2) {
        this.paintedAt += this.minFrameMs;
      } else {
        this.paintedAt = now;
      }
      this.wanted = false;
      this.paint(now);
    });
  }
}
