// Shared turn geometry (turn-spy.ts): one read answers the chapter rail and sticky prompt. Its pure
// decision test supplies boxes directly; no DOM package or fake document is necessary.
import { describe, expect, it } from "vitest";
import { turnReading, sameTurnReading, type TurnBound } from "../../src/web/turn-spy.js";

function reading(count: number, scrollTop: number) {
  const bounds: TurnBound[] = Array.from({ length: count }, (_, index) => ({ top: 40 + index * 300, bottom: 340 + index * 300, promptBottom: 80 + index * 300 }));
  return turnReading(bounds, bounds.map((_, index) => `t-${index}`), scrollTop);
}

describe("one batched turn read", () => {
  it("answers both readers when a prompt has gone above the viewport", () => {
    expect(reading(20, 1200)).toEqual({ chapter: "t-4", sticky: "t-3" });
  });

  it("picks the next prompt when the previous answer is below the top", () => {
    expect(reading(20, 400)).toEqual({ chapter: "t-1", sticky: "t-1" });
  });

  it("keeps the current chapter at the end of a long scroll", () => {
    expect(reading(20, 5600)).toEqual({ chapter: "t-18", sticky: "t-18" });
  });

  it("detects equality, so neither consumer re-renders for the same scroll answer", () => {
    expect(sameTurnReading({ chapter: null, sticky: null }, { chapter: null, sticky: null })).toBe(true);
    expect(sameTurnReading({ chapter: "a", sticky: null }, { chapter: "b", sticky: null })).toBe(false);
  });
});
