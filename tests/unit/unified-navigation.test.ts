import { describe, expect, it } from "vitest";
import { asHarnessId, type ProjectSession, type SessionsOverview } from "../../src/shared/protocol.js";
import { browserSessions, stableOrder, unifiedSessions, type SessionBrowserFilters } from "../../src/web/unified-navigation.js";

const NOW = new Date("2026-12-02T12:00:00Z").getTime();
const s = (id: string, harness = "pi", extra: Partial<ProjectSession> = {}): ProjectSession => ({ id: `${harness}:${id}`, harnessId: asHarnessId(harness), title: id, workspaceId: "w", updatedAt: new Date(NOW).toISOString(), ...extra });
const overview = (...sessions: ProjectSession[]): SessionsOverview => ({ workspaces: [{ id: "w", path: "/w", name: "Webui" }], sessions, errors: [] });

it("unified lists mix harnesses and filter only on an explicit choice", () => {
  const sessions = [s("one", "pi"), s("two", "claude", { title: "search this" }), s("one", "pi")];
  expect(unifiedSessions(sessions, null)).toHaveLength(3);
  expect(unifiedSessions(sessions, "claude").map((x) => x.harnessId)).toEqual(["claude"]);
  expect(unifiedSessions(sessions, null, "search")).toHaveLength(1);
});

it("stableOrder holds existing identity in place but appends genuine arrivals", () => {
  expect(stableOrder(["pi:a", "pi:b", "pi:c"], ["pi:c", "pi:d", "pi:a", "pi:b"], true)).toEqual(["pi:a", "pi:b", "pi:c", "pi:d"]);
  expect(stableOrder(["pi:a", "pi:b"], ["pi:b", "pi:a"], false)).toEqual(["pi:b", "pi:a"]);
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
