// Settings → Agents' list: the order every menu draws, which harnesses are on, and where a new page starts. The
// pure rules, the registry applying them (a harness turned off is never probed and refused for new work), and the
// save route applying them live.
import { readFileSync } from "node:fs";
import path from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { arrangeHarnesses, harnessLine, moveId, setHarnessOn, startHarnessOf } from "../../src/web/agent-order.js";
import { HarnessRegistry } from "../../src/server/harness/registry.js";
import type { HarnessAdapter } from "../../src/server/harness/types.js";
import type { Bootstrap, HarnessStatus } from "../../src/shared/protocol.js";
import { makeTestApp, signedIn, type TestApp } from "../helpers/app.js";

describe("the agent list's rules", () => {
  const rows = [{ id: "pi", available: true }, { id: "omp", available: true }, { id: "grok", available: false }, { id: "claude", available: true }];

  it("draws the stored order first and the rest after, in the order given", () => {
    expect(arrangeHarnesses(rows, []).map((h) => h.id)).toEqual(["pi", "omp", "grok", "claude"]);
    expect(arrangeHarnesses(rows, ["claude", "gone", "omp"]).map((h) => h.id)).toEqual(["claude", "omp", "pi", "grok"]);
  });

  it("moves an id, clamped, and returns the same list when nothing moves", () => {
    const ids = ["a", "b", "c"];
    expect(moveId(ids, 2, 0)).toEqual(["c", "a", "b"]);
    expect(moveId(ids, 0, 9)).toEqual(["b", "c", "a"]);
    expect(moveId(ids, 1, 1)).toBe(ids);
  });

  it("starts in the first harness on and available, else the first on", () => {
    expect(startHarnessOf(rows, [])).toBe("pi");
    expect(startHarnessOf(arrangeHarnesses(rows, ["grok", "claude"]), [])).toBe("claude");
    expect(startHarnessOf(rows, ["pi", "omp", "claude"])).toBe("grok");
  });

  it("never turns off the last harness that is on", () => {
    const ids = ["a", "b"];
    expect(setHarnessOn(ids, [], "a", false)).toEqual(["a"]);
    expect(setHarnessOn(ids, ["a"], "b", false)).toEqual(["a"]);
    expect(setHarnessOn(ids, ["a"], "a", true)).toEqual([]);
  });

  it("says why a row cannot start, that it is off, or its version", () => {
    expect(harnessLine({ available: true, version: "1.7.0" }, false)).toBe("1.7.0");
    expect(harnessLine({ available: false, reason: "The grok CLI is not installed." }, false)).toBe("The grok CLI is not installed.");
    expect(harnessLine({ available: true, version: "1.7.0" }, true)).toBe("Off · 1.7.0");
  });
});

function counting(id: string) {
  const state = { calls: 0 };
  const adapter = {
    id,
    displayName: id.toUpperCase(),
    capabilities: {},
    discover: async () => {
      state.calls += 1;
      return { available: true, version: "1.0.0", warnings: [], overrides: {} };
    },
  } as unknown as HarnessAdapter;
  return { adapter, state };
}

describe("HarnessRegistry's agent list", () => {
  it("orders the statuses, never probes a harness that is off, and asks one turned back on again", async () => {
    const a = counting("a");
    const b = counting("b");
    const c = counting("c");
    const registry = new HarnessRegistry();
    for (const x of [a, b, c]) registry.register(x.adapter);
    registry.setPrefs({ order: ["c", "nope", "a"], disabled: ["b"] });
    const statuses = await registry.refreshStatus();
    expect(statuses.map((s) => s.id)).toEqual(["c", "a", "b"]);
    expect(statuses[2]).toMatchObject({ id: "b", available: false, enabled: false, reason: "Turned off in Settings" });
    expect(b.state.calls).toBe(0);
    expect(registry.isAvailable("b")).toBe(false);
    expect(await registry.available("b")).toBe(false);
    expect(await registry.recheck("b", true)).toMatchObject({ enabled: false });
    expect(b.state.calls).toBe(0);
    expect(registry.arranged()).toBe(true);

    expect(registry.setPrefs({ order: [], disabled: [] })).toEqual(["b"]);
    expect(await registry.recheck("b", true)).toMatchObject({ available: true, version: "1.0.0" });
    expect(registry.status().map((s) => s.id)).toEqual(["a", "b", "c"]);
    expect(registry.arranged()).toBe(false);
  });
});

describe("checking the agents again", () => {
  afterEach(() => vi.useRealTimers());

  it("asks a harness at once from Check again, but at most once in two seconds, and never one that is off", async () => {
    const a = counting("a");
    const registry = new HarnessRegistry();
    registry.register(a.adapter);
    await registry.refreshStatus();
    expect(a.state.calls).toBe(1);
    // Inside two seconds of the last ask: the answer just given.
    expect(await registry.checkAgain("a")).toMatchObject({ available: true });
    expect(a.state.calls).toBe(1);
    const now = Date.now();
    vi.spyOn(Date, "now").mockReturnValue(now + 2_500);
    await registry.checkAgain("a");
    expect(a.state.calls).toBe(2);
    vi.restoreAllMocks();
    registry.setPrefs({ order: [], disabled: ["a"] });
    expect(await registry.checkAgain("a")).toMatchObject({ enabled: false });
    expect(a.state.calls).toBe(2);
    expect(await registry.checkAgain("nope")).toBeUndefined();
  });

  it("asks every harness that is on in the background, and stops when set to never", async () => {
    vi.useFakeTimers();
    const a = counting("a");
    const b = counting("b");
    const registry = new HarnessRegistry();
    registry.register(a.adapter);
    registry.register(b.adapter);
    registry.setPrefs({ order: [], disabled: ["b"] });
    registry.watch(5);
    await vi.advanceTimersByTimeAsync(5 * 60_000);
    expect(a.state.calls).toBe(1);
    expect(b.state.calls).toBe(0);
    await vi.advanceTimersByTimeAsync(5 * 60_000);
    expect(a.state.calls).toBe(2);
    registry.watch(0);
    await vi.advanceTimersByTimeAsync(30 * 60_000);
    expect(a.state.calls).toBe(2);
  });
});

describe("the agent list over the routes", () => {
  let t: TestApp;
  afterEach(async () => t?.close());

  it("saves the order and the switches to config.yml, applies them live, and starts a page in the first one on", async () => {
    t = await makeTestApp({ withSettings: true });
    const agent = await signedIn(t);
    const before = (await agent.get("/api/bootstrap").expect(200)).body as Bootstrap;
    expect(before.harnesses.map((h) => h.id)).toEqual(["fake", "fake-b"]);
    expect(before.startHarness).toBeNull();

    const saved = await agent.put("/api/settings").send({ harnessOrder: ["fake-b", "fake"], harnessesOff: ["fake"] }).expect(200);
    expect(saved.body.values).toMatchObject({ harnessOrder: ["fake-b", "fake"], harnessesOff: ["fake"] });
    const yaml = readFileSync(path.join(t.root, "settings", "config.yml"), "utf8");
    expect(yaml).toContain("order:");
    expect(yaml).toContain("disabled:");

    const list = (await agent.get("/api/harnesses").expect(200)).body as HarnessStatus[];
    expect(list.map((h) => [h.id, h.enabled ?? true])).toEqual([["fake-b", true], ["fake", false]]);
    const after = (await agent.get("/api/bootstrap").expect(200)).body as Bootstrap;
    expect(after.startHarness).toBe("fake-b");

    // A harness that is off takes no new chat.
    const ws = (await agent.post("/api/workspaces/open").send({ path: t.project }).expect(200)).body as { id: string };
    const refused = await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id });
    expect(refused.status).toBeGreaterThanOrEqual(400);

    // And back: on again, the default order, no key left in config.yml.
    await agent.put("/api/settings").send({ harnessOrder: [], harnessesOff: [] }).expect(200);
    expect(readFileSync(path.join(t.root, "settings", "config.yml"), "utf8")).not.toContain("disabled:");
    const back = (await agent.get("/api/harnesses").expect(200)).body as HarnessStatus[];
    expect(back.map((h) => [h.id, h.available, h.enabled ?? true])).toEqual([["fake", true, true], ["fake-b", true, true]]);
    expect(((await agent.get("/api/bootstrap").expect(200)).body as Bootstrap).startHarness).toBeNull();
  });

  it("saves the background check's interval, and Check again answers one harness's status", async () => {
    t = await makeTestApp({ withSettings: true });
    const agent = await signedIn(t);
    const saved = await agent.put("/api/settings").send({ harnessCheckMinutes: 15 }).expect(200);
    expect(saved.body.values.harnessCheckMinutes).toBe(15);
    expect(readFileSync(path.join(t.root, "settings", "config.yml"), "utf8")).toContain("check_minutes: 15");
    await agent.put("/api/settings").send({ harnessCheckMinutes: 2000 }).expect(400);
    await agent.put("/api/settings").send({ harnessCheckMinutes: 0 }).expect(200);
    expect(readFileSync(path.join(t.root, "settings", "config.yml"), "utf8")).not.toContain("check_minutes");

    const checked = (await agent.post("/api/harnesses/fake/check").expect(200)).body as HarnessStatus;
    expect(checked).toMatchObject({ id: "fake", available: true });
    await agent.post("/api/harnesses/nope/check").expect(404);
  });
});
