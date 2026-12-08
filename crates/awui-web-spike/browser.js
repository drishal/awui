// Measurement only: the fixture does not connect to a server or access the filesystem.
export function markReady() {
  if (!globalThis.__awuiReadyAt) {
    globalThis.__awuiReadyAt = performance.now();
  }
  globalThis.__awuiFramesDrawn = (globalThis.__awuiFramesDrawn || 0) + 1;
}
