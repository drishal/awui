// Projects' icons as the badges draw them: the server's (SessionsOverview.icons: a person's pick, the repo's own
// logo, or what the folder holds; server/project-icons.ts), with the answer to a save laid over them at once so a
// pick shows before the next session list arrives. One small store, so every badge (folder heads, the switch
// menu, a row's project tag) reads the same icon without each call site passing it down.
//
// Picks used to live in this browser's storage only (one glyph per device). The first time the sidebar sees the
// server's icons, those old picks are sent up once and the browser copy is cleared, so they follow every device.
import { useSyncExternalStore } from "react";
import { api } from "./api.js";
import { load, save } from "./storage.js";
import type { ProjectIcon, ProjectIconPick } from "../shared/protocol.js";

const OLD_KEY = "projectIcons";
const listeners = new Set<() => void>();
let fromServer: Record<string, ProjectIcon> = {};
let saved: Record<string, ProjectIcon | null> = {};
let merged: Record<string, ProjectIcon> = {};
let migrated = false;

function publish(): void {
  const next: Record<string, ProjectIcon> = { ...fromServer };
  for (const [id, icon] of Object.entries(saved)) {
    if (icon) next[id] = icon;
    else delete next[id];
  }
  merged = next;
  for (const listener of listeners) listener();
}

/** The session list's icons arrived (or changed): what every badge draws from now on. */
export function feedProjectIcons(icons: Record<string, ProjectIcon> | undefined): void {
  if (!icons || icons === fromServer) return;
  fromServer = icons;
  publish();
  if (!migrated) {
    migrated = true;
    void migrateOldPicks(icons);
  }
}

async function migrateOldPicks(icons: Record<string, ProjectIcon>): Promise<void> {
  const old = load<Record<string, string>>(OLD_KEY, {});
  const ids = Object.keys(old);
  if (ids.length === 0) return;
  for (const id of ids) {
    const text = old[id]?.trim();
    // A pick the server already holds (made on another device since) wins over this browser's old one.
    if (!text || icons[id]?.pick) continue;
    await setProjectIcon(id, { text }).catch(() => undefined);
  }
  save(OLD_KEY, {});
}

/** Save a project's pick for every device (null goes back to the automatic icon); the badge changes at once. */
export async function setProjectIcon(id: string, pick: ProjectIconPick | null): Promise<void> {
  const result = pick
    ? await api<{ icon: ProjectIcon | null }>(`/api/workspaces/${encodeURIComponent(id)}/icon`, { method: "PUT", body: pick })
    : await api<{ icon: ProjectIcon | null }>(`/api/workspaces/${encodeURIComponent(id)}/icon`, { method: "DELETE" });
  saved = { ...saved, [id]: result.icon };
  publish();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** Every project's icon, by workspace id. */
export function useProjectIcons(): Record<string, ProjectIcon> {
  return useSyncExternalStore(subscribe, () => merged, () => merged);
}
