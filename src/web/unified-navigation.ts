// Unified navigation's browser-only choices and pure list rules. The session's native identity stays
// in the overview: a harness is an optional filter here, never a second session scope or transcript store.
import { useSyncExternalStore } from "react";
import { isModKey } from "./shortcuts.js";
import { load, save } from "./storage.js";
import type { ProjectSession, SessionsOverview, SidebarLayout } from "../shared/protocol.js";
import { recency } from "./session-groups.js";

const KEY = "unifiedNavigation";
const GROUP_KEY = "inboxGrouped";
const listeners = new Set<() => void>();
const emit = () => { for (const listener of listeners) listener(); };
/** config.yml's `sidebar_layout`, for a browser whose own switch was never touched. */
let layout: SidebarLayout | null = null;
export function setSidebarLayout(next: SidebarLayout | null): void {
  if (next === layout) return;
  layout = next;
  emit();
}
/** Setup's answer is the server's: this browser's own switch is forgotten, so the two agree. */
export function followSidebarLayout(): void {
  save(KEY, null);
  emit();
}
function readFlag(): boolean { return load<boolean | null>(KEY, null) ?? layout === "inbox"; }
function readGrouped(): boolean { return load<boolean>(GROUP_KEY, false); }
function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  const onStorage = (e: StorageEvent) => { if (e.key === null || e.key === `awui.${KEY}` || e.key === `awui.${GROUP_KEY}`) listener(); };
  window.addEventListener("storage", onStorage);
  return () => { listeners.delete(listener); window.removeEventListener("storage", onStorage); };
}

/** This browser's unified sidebar: its own choice, else the server's. Off leaves every classic navigation decision intact. */
export function useUnifiedNavigation(): [boolean, (enabled: boolean) => void] {
  const enabled = useSyncExternalStore(subscribe, readFlag, () => false);
  const set = (next: boolean) => { save(KEY, next); emit(); };
  return [enabled, set];
}

/** The inbox's own per-browser choice: its rows under their projects, or one list. */
export function useInboxGrouped(): [boolean, (grouped: boolean) => void] {
  const grouped = useSyncExternalStore(subscribe, readGrouped, () => false);
  const set = (next: boolean) => { save(GROUP_KEY, next); emit(); };
  return [grouped, set];
}

/** Keep live status changes from moving a row under a pointer or a keyboard action. New rows may append. */
export function stableOrder(previous: readonly string[], next: readonly string[], hold: boolean): string[] {
  if (!hold || previous.length === 0) return [...next];
  const available = new Set(next);
  const held = previous.filter((id) => available.delete(id));
  return [...held, ...next.filter((id) => available.has(id))];
}

/**
 * A section the inbox draws as its own list. The places are named for what a person reads (the All-work board's
 * words), while the marks behind them stay the server's: `needs` is the `asking` mark, `done` the `settled` one.
 */
export type InboxPlace = "pinned" | "needs" | "working" | "done" | "idle";

/** The inbox's places: what needs a person, then what runs, then the rest, with the two folds at its foot. */
export interface InboxSections {
  pinned: ProjectSession[];
  needs: ProjectSession[];
  working: ProjectSession[];
  /**
   * The rest: inbox rows that are not pinned, asking, running, settled, snoozed or archived. Usually idle, but a
   * session that ended in an error or was closed is here too and keeps its own words on its row.
   */
  idle: ProjectSession[];
  snoozed: ProjectSession[];
  /** Sessions settled here: finished for now, out of the list until a run starts in one again. */
  done: ProjectSession[];
}

/**
 * Which sessions the unified sidebar lists, and where. A session belongs to the inbox once a person ran a turn
 * in it here (the server's `inbox` mark), or while it is pinned, asks for an answer, or works: an old session
 * found on disk is browsed (Ctrl+Shift+H), never listed, until someone works in it. Archived ones leave the
 * list; settled ones sit under Done and snoozed ones in a fold at its foot (a question wakes a snoozed one).
 * The rows keep the classic sidebar's attention lists (needs you, working) over one rest: a person reads what
 * wants them without reading every row's mark.
 */
export function inboxSections(sessions: readonly ProjectSession[], opts: { working: (s: ProjectSession) => boolean; now?: number }): InboxSections {
  const now = opts.now ?? Date.now();
  const out: InboxSections = { pinned: [], needs: [], working: [], idle: [], snoozed: [], done: [] };
  for (const s of sessions) {
    if (s.archived) continue;
    const working = opts.working(s);
    if (!s.inbox && !s.pinned && !s.asking && !working) continue;
    if ((s.snoozedUntil ?? 0) > now && !s.asking) out.snoozed.push(s);
    else if (s.settled && !s.asking && !working) out.done.push(s);
    else if (s.pinned) out.pinned.push(s);
    else if (s.asking) out.needs.push(s);
    else if (working) out.working.push(s);
    else out.idle.push(s);
  }
  const rank = (s: ProjectSession) => (s.asking ? 0 : opts.working(s) ? 1 : 2);
  const byAttention = (a: ProjectSession, b: ProjectSession) => rank(a) - rank(b) || recency(b) - recency(a);
  const byRecency = (a: ProjectSession, b: ProjectSession) => recency(b) - recency(a);
  out.pinned.sort(byAttention);
  out.needs.sort(byRecency);
  out.working.sort(byRecency);
  out.idle.sort(byRecency);
  out.snoozed.sort((a, b) => (a.snoozedUntil ?? 0) - (b.snoozedUntil ?? 0));
  out.done.sort(byRecency);
  return out;
}

/** Every row the inbox draws above its folds, in draw order, each with the place it sits in. */
export function inboxPlaces(sections: InboxSections): Array<{ id: string; place: InboxPlace }> {
  const out: Array<{ id: string; place: InboxPlace }> = [];
  for (const place of ["pinned", "needs", "working", "done", "idle"] as const) for (const s of sections[place]) out.push({ id: s.id, place });
  return out;
}

/**
 * Where each row sits, as last drawn. Under a pointer or the keyboard a held row keeps the place it had, so a
 * run that starts asking never carries the row being clicked into another section; new rows take their own.
 */
export function heldPlaces(previous: ReadonlyMap<string, InboxPlace>, next: readonly { id: string; place: InboxPlace }[], hold: boolean): Map<string, InboxPlace> {
  const places = new Map<string, InboxPlace>();
  for (const row of next) places.set(row.id, (hold ? previous.get(row.id) : undefined) ?? row.place);
  return places;
}

/** The open rows under their projects, in the order each project's newest row has in the list. */
export function inboxByProject(rows: readonly ProjectSession[]): Array<{ workspaceId: string; sessions: ProjectSession[] }> {
  const groups = new Map<string, ProjectSession[]>();
  for (const s of rows) {
    const group = groups.get(s.workspaceId);
    if (group) group.push(s);
    else groups.set(s.workspaceId, [s]);
  }
  return [...groups].map(([workspaceId, sessions]) => ({ workspaceId, sessions }));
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

/** One session against Browse's filters: harness, project, state and age (the query is the caller's). */
export function matchesBrowserFilters(s: ProjectSession, filters: SessionBrowserFilters, now = Date.now()): boolean {
  if (filters.harnessId !== null && s.harnessId !== filters.harnessId) return false;
  if (filters.workspaceId !== null && s.workspaceId !== filters.workspaceId) return false;
  return statusMatches(s, filters.status, now) && ageMatches(s, filters.age, now);
}

/** Metadata-only Browse rows, newest first. Full-text search never calls this for content. */
export function browserSessions(overview: SessionsOverview, filters: SessionBrowserFilters, query: string, names: ReadonlyMap<string, string>, now = Date.now()): ProjectSession[] {
  const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  return overview.sessions.filter((s) => {
    if (!matchesBrowserFilters(s, filters, now)) return false;
    const project = overview.workspaces.find((w) => w.id === s.workspaceId)?.name ?? "";
    const harness = names.get(s.harnessId) ?? s.harnessId;
    return words.every((word) => `${s.title} ${project} ${harness} ${s.harnessId}`.toLowerCase().includes(word));
  }).sort((a, b) => recency(b) - recency(a));
}

/** A modifier click is a new-tab request even when a result has no visible text label. */
export function opensNewTab(e: Pick<MouseEvent, "ctrlKey" | "metaKey">): boolean { return isModKey(e); }
