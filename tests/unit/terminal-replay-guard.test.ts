import { describe, expect, it } from "vitest";
import { ReplayGuard } from "../../src/web/terminal/replay-guard.js";

describe("telling a reconnect's replay from live output", () => {
  it("does not mute the first connection's replay, so its queries are answered", () => {
    const g = new ReplayGuard();
    expect(g.open()).toBe(false);
    expect(g.replayMuted()).toBe(false);
  });
  it("starts over on a reconnect and mutes every replay event of that connection, however many there are", () => {
    const g = new ReplayGuard();
    g.open();
    g.drop();
    expect(g.open()).toBe(true);
    expect(g.replayMuted()).toBe(true);
    expect(g.replayMuted()).toBe(true); // a second and a third piece of the same replay
    expect(g.replayMuted()).toBe(true);
  });
  it("is not fooled by an open with no drop before it", () => {
    const g = new ReplayGuard();
    g.open();
    expect(g.open()).toBe(false);
    expect(g.replayMuted()).toBe(false);
  });
  it("handles several reconnects, each with its own replay", () => {
    const g = new ReplayGuard();
    g.open();
    for (let i = 0; i < 3; i++) {
      g.drop();
      g.drop();
      expect(g.open()).toBe(true);
      expect(g.replayMuted()).toBe(true);
    }
  });
});
