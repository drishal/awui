// How the sidebar lists sessions, kept in this browser: "recent" is one flat list across projects (newest and
// most urgent first, each row carrying its project as a tag), "projects" groups the list by folder, and "team"
// lists bots with their threads from every harness plus the rooms — a view only the Awui scope draws, so any
// other scope shows Recent in its place without saving that switch. The view switch beside search and the
// phone's filter choice share this one browser store, so it is a subscription, written through storage.ts.
import { useSyncExternalStore } from "react";
import { load, save } from "./storage.js";

export type SidebarView = "recent" | "projects" | "team";

const VIEWS: readonly string[] = ["recent", "projects", "team"];
const KEY = "sidebarView";
const listeners = new Set<() => void>();

/** The saved view, "recent" until a person picks otherwise (anything else saved is ignored). */
export function readSidebarView(): SidebarView {
  const saved = load<string>(KEY, "recent");
  return VIEWS.includes(saved) ? (saved as SidebarView) : "recent";
}

/** Remember the view and tell every reader in this tab. Switching back to the default clears the key. */
export function writeSidebarView(view: SidebarView): void {
  save(KEY, view === "recent" ? "" : view);
  for (const listener of listeners) listener();
}

/**
 * The view a scope draws. Team lists bots and rooms, which only the Awui scope owns, so any other scope draws
 * Recent in its place. The saved choice is left alone: coming back to Awui shows Team again, because falling
 * back is what this scope does, not a pick the person made.
 */
export function effectiveSidebarView(saved: SidebarView, harnessId: string | null, harnesses: readonly { id: string }[]): SidebarView {
  if (saved !== "team") return saved;
  return harnessId === "awui" && harnesses.some((h) => h.id === "awui") ? "team" : "recent";
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  // Another tab changed it: the storage event carries the key, with the prefix.
  const onStorage = (e: StorageEvent) => {
    if (e.key === null || e.key === `awui.${KEY}`) listener();
  };
  window.addEventListener("storage", onStorage);
  return () => {
    listeners.delete(listener);
    window.removeEventListener("storage", onStorage);
  };
}

/** [the view, a setter], re-rendering when either this tab or another one changes it. */
export function useSidebarView(): [SidebarView, (view: SidebarView) => void] {
  const view = useSyncExternalStore(subscribe, readSidebarView, () => "recent" as SidebarView);
  return [view, writeSidebarView];
}
