// Agents: config.yml's roles and shared profiles and the saved presets fold into Team bots once each, a deleted one
// stays deleted, and `/api/presets` is a view of the bare agents that a written-back list can only change within.
import { describe, expect, it } from "vitest";
import { agentNameOf, agentSlug, isBareAgent, revisionWords } from "../../src/shared/agents.js";
import { makeTestApp } from "../helpers/app.js";
import { agent } from "../helpers/board.js";

describe("an earlier version's words", () => {
  it("names each differing field once, in the person's words", () => {
    expect(revisionWords(["instructions", "route", "maxDepth", "maxPerTask"])).toBe("instructions, when to use, caps");
    expect(revisionWords([])).toBe("same as now");
  });
});

describe("agent names", () => {
  it("slugs a name to its role id and back", () => {
    expect(agentSlug("  Rust reviewer!! ")).toBe("rust-reviewer");
    expect(agentSlug("UI/UX -- designer")).toBe("ui-ux-designer");
    expect(agentSlug(agentNameOf("rust-reviewer"))).toBe("rust-reviewer");
    expect(isBareAgent({ id: "a", instructions: " "}, new Set())).toBe(true);
    expect(isBareAgent({ id: "a", instructions: "", route: "when stuck" }, new Set())).toBe(false);
    expect(isBareAgent({ id: "a", instructions: ""}, new Set(["a"]))).toBe(false);
  });
});

describe("folding legacy settings into agents", () => {
  it("adds each role, profile and preset once, and never brings back one the person deleted", async () => {
    const t = await makeTestApp();
    try {
      const legacy = {
        roles: [{ id: "oracle", route: "hard questions", access: "read-only" as const, prompt: "Think first." }],
        profiles: [{ name: "Review team", harness: "fake-b", model: "fake/slow", thinking: null, permissionMode: null, note: "second look" }],
        presets: [{ name: "Quick", harnessId: "fake" }],
        startHarness: "fake",
      };
      expect(await t.boards.importLegacy(legacy)).toEqual(["Oracle", "Review team", "Quick"]);
      const a = await agent(t);
      const bots = (await a.get("/api/bots")).body as Array<Record<string, unknown>>;
      expect(bots.find((b) => b.name === "Oracle")).toMatchObject({ harnessId: "fake", followCaller: true, route: "hard questions", instructions: "Think first." });
      expect(bots.find((b) => b.name === "Review team")).toMatchObject({ harnessId: "fake-b", model: "fake/slow", route: "second look" });
      expect((await a.get("/api/presets")).body.presets).toEqual([{ name: "Quick", harnessId: "fake" }]);

      const oracle = bots.find((b) => b.name === "Oracle")!;
      expect((await a.delete(`/api/bots/${String(oracle.id)}`)).status).toBeLessThan(300);
      expect(await t.boards.importLegacy(legacy)).toEqual([]);
      expect(((await a.get("/api/bots")).body as Array<{ name: string }>).map((b) => b.name)).not.toContain("Oracle");
    } finally {
      await t.close();
    }
  });

  it("writes a preset list back without touching an agent outside the view", async () => {
    const t = await makeTestApp();
    try {
      const a = await agent(t);
      await a.post("/api/bots").send({ name: "Lead", harnessId: "fake", instructions: "Lead the room." }).expect(201);
      await a.put("/api/presets").send({ presets: [{ name: "Fast", harnessId: "fake", model: "fake/fast" }] }).expect(200);
      expect((await a.get("/api/presets")).body.presets).toEqual([{ name: "Fast", harnessId: "fake", model: "fake/fast" }]);
      // An empty list drops only the presets it showed; Lead has instructions, so it was never one.
      await a.put("/api/presets").send({ presets: [] }).expect(200);
      expect(((await a.get("/api/bots")).body as Array<{ name: string }>).map((b) => b.name)).toEqual(["Lead"]);
    } finally {
      await t.close();
    }
  });
});
