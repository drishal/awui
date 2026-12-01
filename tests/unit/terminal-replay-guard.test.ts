import { describe, expect, it } from "vitest";
import { ReplayGuard } from "../../src/web/terminal/replay-guard.js";

describe("telling a reconnect's replay from live output", () => {
  it("treats the first connection's output as live, so its queries are answered", () => {
    const g = new ReplayGuard();
    expect(g.open()).toBe(false);
    expect(g.chunk()).toBe(false); // the replay of output from before the stream opened
    expect(g.chunk()).toBe(false);
  });
  it("starts over on a reconnect and marks the first chunk after it as the replay", () => {
    const g = new ReplayGuard();
    g.open();
    g.chunk();
    g.drop();
    expect(g.open()).toBe(true);
    expect(g.chunk()).toBe(true);
    expect(g.chunk()).toBe(false); // live again
  });
  it("is not fooled by an open with no drop before it", () => {
    const g = new ReplayGuard();
    g.open();
    expect(g.open()).toBe(false);
    expect(g.chunk()).toBe(false);
  });
  it("handles several reconnects", () => {
    const g = new ReplayGuard();
    g.open();
    for (let i = 0; i < 3; i++) {
      g.drop();
      g.drop();
      expect(g.open()).toBe(true);
      expect(g.chunk()).toBe(true);
      expect(g.chunk()).toBe(false);
    }
  });
});
