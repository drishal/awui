// A component as a chunk of its own, and a way to have it before it is asked for. A lazy component always waits once,
// even for a module that has arrived, and React then keeps the wait on screen for 300 ms; what is already here is handed
// over at once instead, so what a press opens is drawn in the next frame.
import { lazy, type ComponentType, type LazyExoticComponent } from "react";

// eslint-disable-next-line @typescript-eslint/no-explicit-any -- any component's props
export function warmLazy<T extends ComponentType<any>>(load: () => Promise<T>): { Component: LazyExoticComponent<T>; warm: () => void } {
  let ready: { default: T } | null = null;
  const fetch = () => load().then((component) => (ready = { default: component }));
  return {
    Component: lazy(() => {
      const now = ready;
      return now ? ({ then: (take: (module: { default: T }) => void) => take(now) } as unknown as Promise<{ default: T }>) : fetch();
    }),
    /** Fetch it now: something that opens it is on screen. */
    warm: () => {
      if (!ready) void fetch().catch(() => undefined);
    },
  };
}
