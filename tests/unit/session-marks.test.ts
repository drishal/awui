import { describe, expect, it } from "vitest";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { SessionMarks, staleSessions } from "../../src/server/session-marks.js";
import { asHarnessId, type ProjectSession, type SessionsOverview } from "../../src/shared/protocol.js";
import { focusProject, groupByProject, placeOf, sidebarSections, snoozeInputAt, snoozeInputDefault, snoozeOptions } from "../../src/web/session-groups.js";

describe("session marks", () => {
  it("keeps a session in one place: pin, archive, settle, and snooze each clear the others", async () => {
    const m = SessionMarks.inMemory();
    expect(await m.set("s", { pinned: true })).toEqual({ pinned: true });
    expect(await m.set("s", { settled: true })).toEqual({ settled: true });
    expect(await m.set("s", { snoozedUntil: 5000 })).toEqual({ snoozedUntil: 5000 });
    expect(await m.set("s", { archived: true })).toEqual({ archived: true });
    expect(await m.set("s", { pinned: true, replace: true })).toEqual({ pinned: true });
    expect(await m.set("s", { replace: true })).toEqual({});
    expect(m.get("s")).toBeUndefined();
  });

  it("keeps unread beside a place, and clears it without moving the session", async () => {
    const m = SessionMarks.inMemory();
    await m.set("a", { pinned: true });
    expect(await m.set("a", { unread: true })).toEqual({ pinned: true, unread: true });
    expect(m.get("a")).toEqual({ pinned: true, unread: true });
    // Reading it leaves the pin where it was.
    expect(await m.set("a", { unread: false })).toEqual({ pinned: true });
    // Activity clears settled/snoozed but not unread.
    await m.set("b", { snoozedUntil: 9e12, unread: true });
    m.wake("b");
    await new Promise((r) => setTimeout(r, 5));
    expect(m.get("b")).toEqual({ unread: true });
    // A selection clears in one call.
    await m.setMany(["c", "d"], { unread: true });
    await m.setMany(["c", "d"], { unread: false });
    expect([m.get("c"), m.get("d")]).toEqual([undefined, undefined]);
  });

  it("keeps the inbox mark beside every place, through an undo, and in the file", async () => {
    const dir = mkdtempSync(path.join(tmpdir(), "awui-marks-"));
    const m = await SessionMarks.open(dir);
    expect(await m.noteWorked("s")).toEqual({ inbox: true });
    expect(await m.set("s", { settled: true })).toEqual({ settled: true, inbox: true });
    expect(await m.set("s", { pinned: true })).toEqual({ pinned: true, inbox: true });
    // An undo puts the places back, never the server's own marks.
    expect(await m.set("s", { replace: true })).toEqual({ inbox: true });
    // A burst is written once; the clean shutdown's flush puts it on disk.
    await m.flush();
    expect((await SessionMarks.open(dir)).get("s")).toEqual({ inbox: true });
  });

  it("a run starting unsettles a session but leaves a snooze alone", async () => {
    const m = SessionMarks.inMemory();
    await m.set("settled", { settled: true, unread: true });
    await m.set("snoozed", { snoozedUntil: 9e12 });
    m.unsettle("settled");
    m.unsettle("snoozed");
    await new Promise((r) => setTimeout(r, 5));
    expect(m.get("settled")).toEqual({ unread: true });
    expect(m.get("snoozed")).toEqual({ snoozedUntil: 9e12 });
    // Failing or asking wakes both.
    m.wake("snoozed");
    await new Promise((r) => setTimeout(r, 5));
    expect(m.get("snoozed")).toBeUndefined();
  });

  it("finds what an age sweep settles: old, and not already somewhere on purpose", async () => {
    const m = SessionMarks.inMemory();
    const now = Date.parse("2026-11-12T12:00:00Z");
    const day = 86_400_000;
    const ago = (days: number) => new Date(now - days * day).toISOString();
    await m.set("pinned", { pinned: true });
    await m.set("snoozed", { snoozedUntil: now + day });
    const sessions = [
      { id: "old", updatedAt: ago(10) },
      { id: "fresh", updatedAt: ago(1) },
      { id: "pinned", updatedAt: ago(30) },
      { id: "snoozed", updatedAt: ago(30) },
      { id: "unknown", updatedAt: null },
      { id: "junk", updatedAt: "not a date" },
    ];
    expect(staleSessions(sessions, m, 7, now)).toEqual(["old"]);
    // A week's grace: nothing is old enough yet.
    expect(staleSessions(sessions, m, 60, now)).toEqual([]);
  });

  it("applies one change to a selection, and clears the selection in one go", async () => {
    const m = SessionMarks.inMemory();
    await m.set("a", { pinned: true });
    await m.set("b", { snoozedUntil: 9e12 });
    expect(await m.setMany(["a", "b", "c"], { settled: true })).toEqual({ a: { settled: true }, b: { settled: true }, c: { settled: true } });
    expect(["a", "b", "c"].map((id) => m.get(id))).toEqual([{ settled: true }, { settled: true }, { settled: true }]);
    // replace clears the whole selection, which is its undo.
    await m.setMany(["a", "b", "c"], { replace: true });
    expect(["a", "b", "c"].map((id) => m.get(id))).toEqual([undefined, undefined, undefined]);
  });

  it("remembers how a session began, and keeps it through a place, an undo, and a wake", async () => {
    const m = SessionMarks.inMemory();
    expect(await m.setOrigin("r", "routine")).toEqual({ origin: "routine" });
    // A place sits beside the origin; an undo replaces the place, not where it came from.
    expect(await m.set("r", { settled: true })).toEqual({ settled: true, origin: "routine" });
    expect(await m.set("r", { replace: true })).toEqual({ origin: "routine" });
    await m.set("r", { snoozedUntil: 9e12 });
    m.wake("r");
    await new Promise((resolve) => setTimeout(resolve, 5));
    expect(m.get("r")).toEqual({ origin: "routine" });
  });

  it("tags a session with its bot, and the tag survives a restart and an undo", async () => {
    const dir = mkdtempSync(path.join(tmpdir(), "awui-marks-"));
    const m = await SessionMarks.open(dir);
    expect(await m.setBot("fake:s", "bot-1")).toEqual({ bot: "bot-1" });
    // A tag alone is a mark: it is written, and read back as one.
    await m.flush();
    expect((await SessionMarks.open(dir)).get("fake:s")).toEqual({ bot: "bot-1" });
    // A place sits beside the tag; an undo replaces the place, not whose the session is.
    expect(await m.set("fake:s", { settled: true })).toEqual({ settled: true, bot: "bot-1" });
    expect(await m.set("fake:s", { replace: true })).toEqual({ bot: "bot-1" });
    // The work stays with the bot that started it, and an unusable id is a wiring bug.
    expect(await m.setBot("fake:s", "bot-2")).toEqual({ bot: "bot-1" });
    expect(() => m.setBot("fake:s", " ")).toThrow(RangeError);
    expect(() => m.setBot("fake:s", "b".repeat(65))).toThrow(RangeError);
  });

  it("drops a bot tag the state file made unusable", async () => {
    const dir = mkdtempSync(path.join(tmpdir(), "awui-marks-"));
    writeFileSync(path.join(dir, "session-marks.json"), JSON.stringify({ "fake:number": { bot: 7 }, "fake:blank": { bot: "" } }));
    const m = await SessionMarks.open(dir);
    expect([m.get("fake:number"), m.get("fake:blank")]).toEqual([undefined, undefined]);
  });

  it("wakes a settled or snoozed session, and leaves pins alone", async () => {
    const m = SessionMarks.inMemory();
    await m.set("a", { settled: true });
    await m.set("b", { snoozedUntil: 9e12 });
    await m.set("c", { pinned: true });
    for (const id of ["a", "b", "c"]) m.wake(id);
    await new Promise((r) => setTimeout(r, 5));
    expect([m.get("a"), m.get("b"), m.get("c")]).toEqual([undefined, undefined, { pinned: true }]);
  });

  it("coalesces a burst of changes into one scheduled write, and the clean shutdown's flush lands the newest state", async () => {
    const dir = mkdtempSync(path.join(tmpdir(), "awui-marks-"));
    const m = await SessionMarks.open(dir);
    // A burst of run starts and settles: each saves, none waits for a write.
    for (let i = 0; i < 50; i++) await m.set(`fake:s${i}`, { pinned: i % 2 === 0 ? true : false, unread: true });
    m.wake("fake:s0");
    // Nothing written yet: the debounce is pending.
    expect((await SessionMarks.open(dir)).get("fake:s0")).toBeUndefined();
    await m.flush();
    const reopened = await SessionMarks.open(dir);
    expect(reopened.get("fake:s1")).toEqual({ unread: true });
    expect(reopened.get("fake:s49")).toEqual({ unread: true });
    // The pin is a place, which wake leaves alone; settled and snoozed it clears.
    expect(reopened.get("fake:s0")).toEqual({ pinned: true, unread: true });
  });
});

describe("the sidebar's places", () => {
  const s = (id: string, extra: Partial<ProjectSession> = {}): ProjectSession => ({ id, harnessId: asHarnessId("pi"), title: id, updatedAt: "2026-10-08T10:00:00Z", workspaceId: "w", ...extra });
  const now = 1_000_000;
  const overview: SessionsOverview = {
    workspaces: [{ id: "w", path: "/w", name: "w" }],
    sessions: [
      s("asks", { liveChatId: "c1", status: "running", asking: true }),
      s("busy", { liveChatId: "c2", status: "running" }),
      s("open", { liveChatId: "c3", status: "running" }),
      s("pin", { pinned: true }),
      s("done", { settled: true }),
      s("later", { snoozedUntil: now + 1 }),
      s("woke", { snoozedUntil: now - 1 }),
      s("old", { archived: true }),
      s("plain"),
    ],
    errors: [],
  };
  const opts = { currentId: "w", query: "", harnessId: "pi", now, isActive: (x: ProjectSession) => x.id === "open" };

  it("puts what needs you and what works above the pins, and keeps the open chat in its project", () => {
    expect(overview.sessions.map((x) => placeOf(x, opts))).toEqual(["needs", "working", "project", "pinned", "settled", "snoozed", "project", "archived", "project"]);
    const sections = sidebarSections(overview, opts);
    expect([sections.needs, sections.working, sections.pinned].map((l) => l.map((x) => x.id))).toEqual([["asks"], ["busy"], ["pin"]]);
    expect(sections.counts).toEqual({ snoozed: 1, settled: 1, archived: 1 });
    expect(groupByProject(overview, opts)[0]?.sessions.map((x) => x.id)).toEqual(["open", "woke", "plain"]);
    expect(groupByProject(overview, { ...opts, showSettled: true, showSnoozed: true })[0]?.sessions.map((x) => x.id)).toEqual(["open", "done", "later", "woke", "plain"]);
  });

  it("reads a picked snooze time, and refuses one that has passed", () => {
    const now = new Date(2026, 9, 9, 15, 30).getTime();
    expect(snoozeInputDefault(now)).toBe("2026-10-10T09:00");
    expect(snoozeInputAt("2026-10-10T09:00", now)).toBe(new Date(2026, 9, 10, 9, 0).getTime());
    expect(snoozeInputAt("2026-10-09T15:29", now)).toBeNull();
    expect(snoozeInputAt("", now)).toBeNull();
    expect(snoozeInputAt("tomorrow", now)).toBeNull();
  });

  it("the focused folder shows settled, snoozed, and archived rows when their toggles are on", () => {
    const shown = { ...opts, showSettled: true, showSnoozed: true, showArchived: true };
    const ids = (focused: ReturnType<typeof focusProject>) => (focused?.sections ?? []).flatMap((section) => section.sessions.map((x) => x.id));
    expect(ids(focusProject(overview, "w", shown))).toEqual(expect.arrayContaining(["done", "later", "old", "plain"]));
    // Needs you, Working, and Pinned keep their own sections above.
    expect(ids(focusProject(overview, "w", shown))).toEqual(expect.not.arrayContaining(["asks", "busy", "pin"]));
    // And they stay out of the date list until their toggle is on.
    expect(ids(focusProject(overview, "w", opts))).not.toContain("later");
  });

  it("offers an hour, tomorrow at 9, and next Monday at 9", () => {
    const friday = new Date(2026, 9, 9, 15, 30).getTime();
    const [hour, tomorrow, week] = snoozeOptions(friday);
    expect(hour?.until).toBe(friday + 3_600_000);
    expect(new Date(tomorrow?.until ?? 0).toString()).toContain("Sat Oct 10 2026 09:00");
    expect(new Date(week?.until ?? 0).toString()).toContain("Mon Oct 12 2026 09:00");
  });
});

describe("sidebarSections inside a focused project", () => {
  const s = (id: string, workspaceId: string, extra: Partial<ProjectSession> = {}): ProjectSession => ({ id, harnessId: asHarnessId("pi"), title: id, updatedAt: "2026-10-08T10:00:00Z", workspaceId, ...extra });
  const two: SessionsOverview = {
    workspaces: [
      { id: "alpha", path: "/alpha", name: "alpha" },
      { id: "beta", path: "/beta", name: "beta" },
    ],
    sessions: [
      s("alpha-plain", "alpha"),
      s("beta-asks", "beta", { liveChatId: "c1", status: "running", asking: true }),
      s("beta-busy", "beta", { liveChatId: "c2", status: "running" }),
      s("alpha-works", "alpha", { liveChatId: "c3", status: "running" }),
    ],
    errors: [],
  };
  const opts = { currentId: "alpha", query: "", harnessId: "pi" };

  it("scopes needs and working to the focused workspace when the overview is narrowed to it", () => {
    const focused: SessionsOverview = { ...two, sessions: two.sessions.filter((x) => x.workspaceId === "alpha") };
    const sections = sidebarSections(focused, opts);
    expect(sections.needs.map((x) => x.id)).toEqual([]);
    expect(sections.working.map((x) => x.id)).toEqual(["alpha-works"]);
    // The unscoped overview keeps the global sections (the rail's and the tab title's counts read that one).
    const global = sidebarSections(two, opts);
    expect(global.needs.map((x) => x.id)).toEqual(["beta-asks"]);
    expect(global.working.map((x) => x.id)).toEqual(["beta-busy", "alpha-works"]);
  });
});
