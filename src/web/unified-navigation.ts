// Unified navigation's browser-only choices and pure list rules. The session's native identity stays
// in the overview: a harness is an optional filter here, never a second session scope or transcript store.
import { useSyncExternalStore } from "react";
import { isModKey } from "./shortcuts.js";
import { load, save } from "./storage.js";
import type { ProjectSession, SessionsOverview } from "../shared/protocol.js";
import { recency } from "./session-groups.js";

const KEY = "unifiedNavigation";
const FILTER_KEY = "unifiedHarness";
const listeners = new Set<() => void>();
const emit = () => { for (const listener of listeners) listener(); };
function readFlag(): boolean { return load<boolean>(KEY, false); }
function readHarness(): string | null { return load<string | null>(FILTER_KEY, null); }
function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  const onStorage = (e: StorageEvent) => { if (e.key === null || e.key === `awui.${KEY}` || e.key === `awui.${FILTER_KEY}`) listener(); };
  window.addEventListener("storage", onStorage);
  return () => { listeners.delete(listener); window.removeEventListener("storage", onStorage); };
}

/** This browser's experimental unified sidebar. Off leaves every classic navigation decision intact. */
export function useUnifiedNavigation(): [boolean, (enabled: boolean) => void] {
  const enabled = useSyncExternalStore(subscribe, readFlag, () => false);
  const set = (next: boolean) => { save(KEY, next); emit(); };
  return [enabled, set];
}

/** A deliberate narrowing within the unified list, not the composer's default harness. */
export function useUnifiedHarness(): [string | null, (id: string | null) => void] {
  const harness = useSyncExternalStore(subscribe, readHarness, () => null);
  const set = (next: string | null) => { save(FILTER_KEY, next); emit(); };
  return [harness, set];
}

/** Keep live status changes from moving a row under a pointer or a keyboard action. New rows may append. */
export function stableOrder(previous: readonly string[], next: readonly string[], hold: boolean): string[] {
  if (!hold || previous.length === 0) return [...next];
  const available = new Set(next);
  const held = previous.filter((id) => available.delete(id));
  return [...held, ...next.filter((id) => available.has(id))];
}

/** True for every harness and project; optionally narrowed to one harness. */
export function unifiedSessions(sessions: readonly ProjectSession[], harnessId: string | null, query = ""): ProjectSession[] {
  const q = query.trim().toLowerCase();
  return sessions.filter((s) => (harnessId === null || s.harnessId === harnessId) && (!q || s.title.toLowerCase().includes(q)));
}

export type BrowserStatus = "all" | "needs" | "working" | "settled" | "snoozed" | "archived";
export type BrowserAge = "all" | "today" | "week" | "month" | "older";
export interface SessionBrowserFilters {
  harnessId: string | null;
  workspaceId: string | null;
  status: BrowserStatus;
  age: BrowserAge;
}

export const EMPTY_BROWSER_FILTERS: SessionBrowserFilters = { harnessId: null, workspaceId: null, status: "all", age: "all" };

function statusMatches(s: ProjectSession, status: BrowserStatus, now: number): boolean {
  if (status === "needs") return s.asking === true && !s.archived && !s.settled && (s.snoozedUntil ?? 0) <= now;
  if (status === "working") return s.status !== "idle" && s.status !== "error" && s.status !== null && s.status !== undefined && !s.asking && !s.archived && !s.settled && (s.snoozedUntil ?? 0) <= now;
  return status === "all" || (status === "archived" ? s.archived === true : status === "settled" ? s.settled === true : (s.snoozedUntil ?? 0) > now);
}

function ageMatches(s: ProjectSession, age: BrowserAge, now: number): boolean {
  if (age === "all") return true;
  const at = recency(s);
  if (at <= 0) return age === "older";
  const start = new Date(now); start.setHours(0, 0, 0, 0);
  return age === "today" ? at >= start.getTime() : age === "week" ? now - at <= 7 * 86_400_000 : age === "month" ? now - at <= 30 * 86_400_000 : at < start.getTime();
}

/** Metadata-only Browse rows, in the overview's native-session order. Full-text search never calls this for content. */
export function browserSessions(overview: SessionsOverview, filters: SessionBrowserFilters, query: string, names: ReadonlyMap<string, string>, now = Date.now()): ProjectSession[] {
  const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  return overview.sessions.filter((s) => {
    if (filters.harnessId !== null && s.harnessId !== filters.harnessId) return false;
    if (filters.workspaceId !== null && s.workspaceId !== filters.workspaceId) return false;
    if (!statusMatches(s, filters.status, now) || !ageMatches(s, filters.age, now)) return false;
    const project = overview.workspaces.find((w) => w.id === s.workspaceId)?.name ?? "";
    const harness = names.get(s.harnessId) ?? s.harnessId;
    return words.every((word) => `${s.title} ${project} ${harness} ${s.harnessId}`.toLowerCase().includes(word));
  });
}

/** A modifier click is a new-tab request even when a result has no visible text label. */
export function opensNewTab(e: Pick<MouseEvent, "ctrlKey" | "metaKey">): boolean { return isModKey(e); }
