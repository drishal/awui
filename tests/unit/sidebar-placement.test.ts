// Status commentary must not change a session's placement. That updates the row, not its group,
// calendar count, quick-filter count, or recent date bucket.
import { describe, expect, it } from "vitest";
import { asHarnessId, type ProjectSession } from "../../src/shared/protocol.js";
import { placementKey, placementRows } from "../../src/web/sidebar-placement.js";

const row = (rest: Partial<ProjectSession>): ProjectSession => ({ id: "fake:one", harnessId: asHarnessId("fake"), workspaceId: "work", title: "Title", updatedAt: "2026-01-01", ...rest });

describe("sidebar placement", () => {
  it("ignores commentary and usage without discarding fields the grouping helpers read", () => {
    const before = row({ title: "First" });
    const next = { ...before, agentStatus: { state: "blocked" as const, comment: "Waiting on the person", at: 3 }, usage: { turns: 8, steps: 10, input: 20, cachedInput: 2, cacheWrite: 1, output: 5, cost: null, unpriced: 0, llmMs: 100, ttftMs: 20, tokensPerSecond: 10 } };
    expect(placementKey([before], null, null, 123)).toBe(placementKey([next], null, null, 123));
    expect(placementRows([next])[0]).toMatchObject({ id: "fake:one", title: "First" });
    expect(placementRows([next])[0]).not.toHaveProperty("agentStatus");
    expect(placementRows([next])[0]).not.toHaveProperty("usage");
  });

  it("changes on a title, recency or status that actually changes placement", () => {
    expect(placementKey([row({ title: "One" })], null, null, 123)).not.toBe(placementKey([row({ title: "Two" })], null, null, 123));
    expect(placementKey([row({ status: "idle" })], null, null, 123)).not.toBe(placementKey([row({ status: "running" })], null, null, 123));
    expect(placementKey([row({ updatedAt: "2027-01-01" })], null, null, 123)).not.toBe(placementKey([row({ updatedAt: "2026-01-01" })], null, null, 123));
  });

  it("honors the quick filter and active chat's current status", () => {
    expect(placementKey([row({})], "running", "idle", 123)).not.toBe(placementKey([row({})], "running", "running", 123));
    expect(placementKey([row({})], "running", "idle", 123)).not.toBe(placementKey([row({})], "needs", "idle", 123));
  });
});
