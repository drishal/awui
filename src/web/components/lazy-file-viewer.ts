// The file viewer as a chunk of its own, and a way to have it before it is asked for. A lazy component always waits once,
// even for a module that has arrived, and React then keeps the wait on screen for 300 ms; what is already here is handed
// over at once instead, so the viewer pours out of the row that was pressed in the next frame.
import { lazy } from "react";

type Loaded = { default: typeof import("./FileViewer.js").FileViewer };
let ready: Loaded | null = null;

const load = (): Promise<Loaded> => import("./FileViewer.js").then((m) => (ready = { default: m.FileViewer }));

/** Fetch it now: something that opens it is on screen. */
export function warmFileViewer(): void {
  if (!ready) void load().catch(() => undefined);
}

export const FileViewer = lazy(() => {
  const now = ready;
  return now ? ({ then: (take: (module: Loaded) => void) => take(now) } as unknown as Promise<Loaded>) : load();
});
