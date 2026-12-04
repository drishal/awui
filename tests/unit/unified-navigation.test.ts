import { describe, expect, it } from "vitest";
import { asHarnessId, type ProjectSession, type SessionsOverview } from "../../src/shared/protocol.js";
import { browserSessions, heldPlaces, inboxByProject, inboxPlaces, inboxSections, matchesBrowserFilters, stableOrder, type InboxSections, type SessionBrowserFilters } from "../../src/web/unified-navigation.js";

const NOW = new Date("2026-12-02T12:00:00Z").getTime();
const s = (id: string, harness = "pi", extra: Partial<ProjectSession> = {}): ProjectSession => ({ id: `${harness}:${id}`, harnessId: asHarnessId(harness), title: id, workspaceId: "w", updatedAt: new Date(NOW).toISOString(), ...extra });
const overview = (...sessions: ProjectSession[]): SessionsOverview => ({ workspaces: [{ id: "w", path: "/w", name: "Webui" }], sessions, errors: [] });
/** Every row the inbox draws above its folds, the way the sidebar reads them. */
const drawn = (sections: InboxSections): ProjectSession[] => [...sections.pinned, ...sections.needs, ...sections.working, ...sections.done, ...sections.idle];

describe("the unified inbox", () => {
  const working = (x: ProjectSession) => x.status === "running";
  const at = (minutes: number) => new Date(NOW - minutes * 60_000).toISOString();
  it("lists only sessions worked in here, pinned, asking or running; never an old one found on disk", () => {
    const sections = inboxSections(
      [
        s("disk", "codex"),
        s("worked", "claude", { inbox: true }),
        s("pin", "pi", { pinned: true }),
        s("asks", "pi", { asking: true }),
        s("runs", "pi", { status: "running" }),
        s("gone", "pi", { inbox: true, archived: true }),
      ],
      { working, now: NOW },
    );
    expect(sections.needs.map((x) => x.title)).toEqual(["asks"]);
    expect(sections.working.map((x) => x.title)).toEqual(["runs"]);
    expect(sections.idle.map((x) => x.title)).toEqual(["worked"]);
    expect(sections.pinned.map((x) => x.title)).toEqual(["pin"]);
    expect(drawn(sections).map((x) => x.title)).not.toContain("disk");
    expect(drawn(sections).map((x) => x.title)).not.toContain("gone");
  });

  it("keeps the same id under two harnesses as two rows", () => {
    const sections = inboxSections([s("same", "pi", { inbox: true }), s("same", "claude", { inbox: true })], { working, now: NOW });
    expect(sections.idle.map((x) => x.id).sort()).toEqual(["claude:same", "pi:same"]);
  });

  it("moves settled rows under Done and snoozed ones to their fold, and wakes them on a question or a run", () => {
    const sections = inboxSections(
      [
        s("done", "pi", { inbox: true, settled: true, updatedAt: at(5) }),
        s("older", "pi", { inbox: true, settled: true, updatedAt: at(50) }),
        s("later", "pi", { inbox: true, snoozedUntil: NOW + 60_000 }),
        s("woken", "pi", { inbox: true, snoozedUntil: NOW + 60_000, asking: true }),
        s("rerun", "pi", { inbox: true, settled: true, status: "running" }),
      ],
      { working, now: NOW },
    );
    expect(sections.done.map((x) => x.title)).toEqual(["done", "older"]);
    expect(sections.snoozed.map((x) => x.title)).toEqual(["later"]);
    expect(sections.needs.map((x) => x.title)).toEqual(["woken"]);
    expect(sections.working.map((x) => x.title)).toEqual(["rerun"]);
  });

  it("orders the rest by the newest activity, and groups them by project in that order", () => {
    const rows = inboxSections(
      [s("a", "pi", { inbox: true, updatedAt: at(30) }), s("b", "pi", { inbox: true, updatedAt: at(1), workspaceId: "x" }), s("c", "pi", { inbox: true, updatedAt: at(10) })],
      { working, now: NOW },
    ).idle;
    expect(rows.map((x) => x.title)).toEqual(["b", "c", "a"]);
    expect(inboxByProject(rows).map((g) => [g.workspaceId, g.sessions.map((x) => x.title)])).toEqual([
      ["x", ["b"]],
      ["w", ["c", "a"]],
    ]);
  });

  it("draws what needs you, then what runs, above the rest, and places each row where it belongs", () => {
    const sections = inboxSections(
      [s("idle", "pi", { inbox: true, updatedAt: at(40) }), s("run", "pi", { status: "running", updatedAt: at(30) }), s("ask", "pi", { asking: true, updatedAt: at(20) }), s("pin", "pi", { pinned: true }), s("done", "pi", { inbox: true, settled: true, updatedAt: at(50) })],
      { working, now: NOW },
    );
    expect(inboxPlaces(sections).map((p) => [p.id, p.place])).toEqual([
      ["pi:pin", "pinned"],
      ["pi:ask", "needs"],
      ["pi:run", "working"],
      ["pi:done", "done"],
      ["pi:idle", "idle"],
    ]);
  });

it("holds a row in the section it was drawn in while the list is under a pointer", () => {
  const before = inboxPlaces(inboxSections([s("run", "pi", { status: "running" }), s("idle", "pi", { inbox: true })], { working, now: NOW }));
  // The run starts asking mid-click: its place is held, and a row that arrives meanwhile takes its own.
  const after = inboxPlaces(inboxSections([s("run", "pi", { status: "running", asking: true }), s("idle", "pi", { inbox: true }), s("new", "pi", { inbox: true })], { working, now: NOW }));
  expect([...heldPlaces(new Map(before.map((p) => [p.id, p.place])), after, true)]).toEqual([
    ["pi:run", "working"],
    ["pi:idle", "idle"],
    ["pi:new", "idle"],
  ]);
  // Released, a row is where it now belongs.
  expect(heldPlaces(new Map(before.map((p) => [p.id, p.place])), after, false).get("pi:run")).toBe("needs");
});
});

it("stableOrder holds existing identity in place but appends genuine arrivals", () => {
  expect(stableOrder(["pi:a", "pi:b", "pi:c"], ["pi:c", "pi:d", "pi:a", "pi:b"], true)).toEqual(["pi:a", "pi:b", "pi:c", "pi:d"]);
  expect(stableOrder(["pi:a", "pi:b"], ["pi:b", "pi:a"], false)).toEqual(["pi:b", "pi:a"]);
});

it("Browse filters apply to a full-text answer by the same rules, and Titles lists the newest first", () => {
  const filters: SessionBrowserFilters = { harnessId: null, workspaceId: null, status: "settled", age: "all" };
  expect(matchesBrowserFilters(s("x", "pi", { settled: true }), filters, NOW)).toBe(true);
  expect(matchesBrowserFilters(s("y", "pi"), filters, NOW)).toBe(false);
  const rows = browserSessions(overview(s("old", "pi", { updatedAt: "2026-11-01T00:00:00Z" }), s("new", "pi")), { ...filters, status: "all" }, "", new Map(), NOW);
  expect(rows.map((x) => x.title)).toEqual(["new", "old"]);
});

it("metadata Browse matches project and harness without revealing unreadable content", () => {
  const rows = browserSessions(overview(s("Fix the parser", "claude")), { harnessId: null, workspaceId: null, status: "all", age: "all" }, "webui claude", new Map([["claude", "Claude Code"]]), NOW);
  expect(rows).toHaveLength(1);
});

describe("session lifecycle filters", () => {
  const filters: SessionBrowserFilters = { harnessId: null, workspaceId: null, status: "all", age: "all" };
  it("keeps attention distinct from working and preserves archive choices", () => {
    const items = [s("ask", "pi", { asking: true, status: "running" }), s("run", "claude", { status: "running" }), s("old", "codex", { archived: true, updatedAt: "2020-01-01T00:00:00Z" })];
    const data = overview(...items);
    expect(browserSessions(data, filters, "", new Map(), NOW)).toHaveLength(3);
    expect(browserSessions(data, { ...filters, status: "needs" }, "", new Map(), NOW)[0]?.title).toBe("ask");
    expect(browserSessions(data, { ...filters, status: "working" }, "", new Map(), NOW)[0]?.title).toBe("run");
    expect(browserSessions(data, { ...filters, status: "archived" }, "", new Map(), NOW)[0]?.title).toBe("old");
    expect(browserSessions(data, { ...filters, age: "older" }, "", new Map(), NOW)[0]?.title).toBe("old");
  });
});
