// The context figure across a model change: which window is shown, and what a mid-run reading keeps of the last one.
import { describe, expect, it } from "vitest";
import { carryParts, ContextReading } from "../../src/server/harness/context-reading.js";

describe("ContextReading", () => {
  it("keeps the tokens and takes the new model's window", () => {
    const reading = new ContextReading();
    reading.report(20_000, 100_000, "a");
    reading.on("b", 200_000);
    expect(reading.usage()).toEqual({ tokens: 20_000, window: 200_000, percent: 10 });
    reading.on("c");
    expect(reading.usage()).toBeNull(); // nobody said c's window: a's is never shown for it
    reading.on("a", 1);
    expect(reading.usage()).toMatchObject({ window: 100_000 }); // what the agent itself said before beats a catalog
  });

  it("counts a figure sent with the switch for the new model", () => {
    const reading = new ContextReading();
    reading.report(20_000, 100_000, "a");
    reading.on("b");
    reading.report(20_000, 400_000, "a"); // before the adapter's own model name has moved
    expect(reading.usage()).toMatchObject({ window: 400_000 });
    reading.on("a");
    expect(reading.usage()).toMatchObject({ window: 100_000 });
  });

  it("does not take the old model's figure back out of the agent's store", () => {
    const reading = new ContextReading();
    reading.stored(20_000, 100_000, "a");
    reading.on("b");
    reading.stored(20_000, 100_000, "b");
    expect(reading.usage()).toBeNull();
    reading.stored(21_000, 50_000, "b");
    expect(reading.usage()).toMatchObject({ window: 50_000 });
  });
});

describe("carryParts", () => {
  const before = { tokens: 1000, window: 10_000, percent: 10, categories: [{ id: "tools", label: "Tools", tokens: 400 }, { id: "messages", label: "Messages", tokens: 600 }] };
  it("adds a run's growth to the messages until the parts are counted again", () => {
    expect(carryParts(before, { tokens: 1500, window: 10_000, percent: 15 })?.categories?.map((part) => part.tokens)).toEqual([400, 1100]);
  });
  it("leaves a reading with its own parts, and one that never had any, alone", () => {
    const own = { ...before, categories: [] };
    expect(carryParts(before, own)).toBe(own);
    expect(carryParts(null, { tokens: 1, window: 2, percent: 50 })?.categories).toBeUndefined();
    expect(carryParts(before, null)).toBeNull();
  });
});
