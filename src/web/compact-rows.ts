// Whether the sidebar draws its compact style (config.yml's `sidebar_style: compact`): one line per session.
// App.tsx states it as an attribute on <html>, which sidebar.css reads; the rows and the list read the same
// attribute here, so what React draws and what the stylesheet expects can never disagree for a frame.
import { useSyncExternalStore } from "react";

const listeners = new Set<() => void>();
let observer: MutationObserver | null = null;

const compactNow = () => document.documentElement.dataset.sidebar === "compact";

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  // One observer for every row of the list, alive only while something draws one.
  if (observer === null) {
    observer = new MutationObserver(() => listeners.forEach((l) => l()));
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ["data-sidebar"] });
  }
  return () => {
    listeners.delete(listener);
    if (listeners.size > 0) return;
    observer?.disconnect();
    observer = null;
  };
}

export function useCompactRows(): boolean {
  return useSyncExternalStore(subscribe, compactNow, () => false);
}
