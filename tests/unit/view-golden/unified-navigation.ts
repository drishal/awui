import type { ProjectSession, SessionsOverview } from "../../../src/shared/protocol.js";
import { asHarnessId } from "../../../src/shared/protocol.js";
import * as nav from "../../../src/web/unified-navigation.js";
import { NOW, type Fn, type GoldenModule } from "./types.js";

const s = (id: string, harness = "pi", extra: Partial<ProjectSession> = {}): ProjectSession => ({ id: `${harness}:${id}`, harnessId: asHarnessId(harness), title: id, workspaceId: "w", updatedAt: new Date(NOW).toISOString(), ...extra });
const at = (minutes: number) => new Date(NOW - minutes * 60_000).toISOString();
const overview = (...sessions: ProjectSession[]): SessionsOverview => ({ workspaces: [{ id: "w", path: "/w", name: "Webui" }, { id: "x", path: "/x", name: "Other" }], sessions, errors: [] });
const filters: nav.SessionBrowserFilters = { harnessId: null, workspaceId: null, status: "all", age: "all" };
const sections: nav.InboxSections = {
  pinned: [s("pinned", "pi", { pinned: true }), s("pin-ask", "pi", { pinned: true, asking: true })],
  needs: [s("ask", "pi", { asking: true })],
  working: [s("run", "pi", { status: "running" })],
  done: [s("done", "pi", { inbox: true, settled: true })],
  idle: [s("old", "pi", { inbox: true }), s("other", "claude", { inbox: true, workspaceId: "x" }), s("older", "pi", { inbox: true, updatedAt: at(10) })],
  snoozed: [s("later", "pi", { inbox: true, snoozedUntil: NOW + 60_000 })],
};
const lifecycle = [
  s("idle", "pi", { inbox: true }), s("run", "claude", { status: "running" }), s("start", "codex", { status: "starting" }), s("ask", "pi", { status: "running", asking: true }),
  s("done", "pi", { settled: true, inbox: true }), s("snoozed", "pi", { inbox: true, snoozedUntil: NOW + 60_000 }), s("woken", "pi", { snoozedUntil: NOW + 60_000, asking: true }),
  s("past", "pi", { inbox: true, snoozedUntil: NOW - 60_000 }), s("error", "pi", { status: "error", inbox: true }), s("archived", "pi", { archived: true, inbox: true }),
  s("pin", "pi", { pinned: true }), s("disk", "codex"), s("undated", "pi", { inbox: true, updatedAt: null }),
];
const statuses = ["all", "needs", "working", "settled", "snoozed", "archived"] as const;
const ages = ["all", "today", "week", "month", "older"] as const;
function withUtc<T>(call: () => T): T {
  const zone = process.env.TZ;
  process.env.TZ = "UTC";
  try { return call(); }
  finally { if (zone === undefined) delete process.env.TZ; else process.env.TZ = zone; }
}
const withUtcFn = <T extends unknown[]>(call: (...args: T) => unknown) => ((...args: T) => withUtc(() => call(...args))) as Fn;

export const golden: GoldenModule = {
  name: "unified-navigation",
  fns: {
    stableOrder: nav.stableOrder,
    inboxSections: ((sessions: ProjectSession[], now: number, forcedWorking?: boolean) => nav.inboxSections(sessions, { working: (session) => forcedWorking === undefined ? session.status === "running" : forcedWorking, now })) as Fn,
    inboxPlaces: nav.inboxPlaces,
    heldPlaces: ((previous: Array<[string, nav.InboxPlace]>, next: ReturnType<typeof nav.inboxPlaces>, hold: boolean) => [...nav.heldPlaces(new Map(previous), next, hold)]) as Fn,
    inboxByProject: nav.inboxByProject,
    matchesBrowserFilters: withUtcFn((session: ProjectSession, options: nav.SessionBrowserFilters, now: number, _offset: number) => nav.matchesBrowserFilters(session, options, now)),
    browserSessions: withUtcFn((data: SessionsOverview, options: nav.SessionBrowserFilters, query: string, entries: Array<[string, string]>, now: number, _offset: number) => nav.browserSessions(data, options, query, new Map(entries), now)),
    opensNewTab: nav.opensNewTab,
    constants: () => ({ emptyFilters: nav.EMPTY_BROWSER_FILTERS }),
  },
  cases: [
    ["stableOrder", [["pi:a", "pi:b", "pi:c"], ["pi:c", "pi:d", "pi:a", "pi:b"], true]],
    ["stableOrder", [["pi:a", "pi:b"], ["pi:b", "pi:a"], false]],
    ["stableOrder", [[], ["pi:b", "pi:a"], true]],
    ["stableOrder", [["pi:a", "pi:b"], [], true]],
    ["inboxSections", [lifecycle, NOW]],
    ["inboxSections", [lifecycle, NOW, true]],
    ["inboxSections", [lifecycle, NOW, false]],
    ["inboxSections", [[s("same", "pi", { inbox: true }), s("same", "claude", { inbox: true })], NOW]],
    ["inboxPlaces", [sections]],
    ["heldPlaces", [[[ "pi:run", "working" ], ["pi:idle", "idle" ]], [{ id: "pi:run", place: "needs" }, { id: "pi:idle", place: "idle" }, { id: "pi:new", place: "idle" }], true]],
    ["heldPlaces", [[[ "pi:run", "working" ], ["pi:idle", "idle" ]], [{ id: "pi:run", place: "needs" }, { id: "pi:idle", place: "idle" }, { id: "pi:new", place: "idle" }], false]],
    ["heldPlaces", [[], nav.inboxPlaces(sections), true]],
    ["inboxByProject", [[...sections.idle, s("newx", "pi", { workspaceId: "x" }), s("last", "pi")]]],
    ...lifecycle.flatMap((session): Array<[string, unknown[]]> => statuses.map((status) => ["matchesBrowserFilters", [session, { ...filters, status }, NOW, 0]])),
    ...lifecycle.flatMap((session): Array<[string, unknown[]]> => ages.map((age) => ["matchesBrowserFilters", [session, { ...filters, age }, NOW, 0]])),
    ["matchesBrowserFilters", [s("utc-day", "pi", { updatedAt: new Date(NOW - 12 * 3_600_000).toISOString() }), { ...filters, age: "today" }, NOW, -5.5 * 3_600_000]],
    ["matchesBrowserFilters", [s("claude", "claude"), { ...filters, harnessId: "claude" }, NOW, 0]],
    ["matchesBrowserFilters", [s("claude", "claude"), { ...filters, harnessId: "pi" }, NOW, 0]],
    ["matchesBrowserFilters", [s("x", "pi", { workspaceId: "x" }), { ...filters, workspaceId: "x" }, NOW, 0]],
    ["matchesBrowserFilters", [s("x", "pi"), { ...filters, workspaceId: "x" }, NOW, 0]],
    ["browserSessions", [overview(...lifecycle), filters, "", [], NOW, 0]],
    ["browserSessions", [overview(s("Fix the parser", "claude"), s("Another chat", "claude")), filters, " webui   claude ", [["claude", "Claude Code"]], NOW, 0]],
    ["browserSessions", [overview(s("old", "pi", { updatedAt: "2026-11-01T00:00:00Z" }), s("new", "pi")), filters, "", [], NOW, 0]],
    ["browserSessions", [overview(...lifecycle), { ...filters, status: "needs" }, "pi", [], NOW, 0]],
    ["browserSessions", [overview(...lifecycle), filters, "nothing matches", [], NOW, 0]],
    ["opensNewTab", [{ ctrlKey: false, metaKey: false }]],
    ["opensNewTab", [{ ctrlKey: true, metaKey: false }]],
    ["opensNewTab", [{ ctrlKey: false, metaKey: true }]],
    ["constants", []],
  ],
};
