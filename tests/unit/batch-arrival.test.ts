import { describe, expect, it } from "vitest";
import { batchEntry, batchIndices, BATCH_LIMIT, BATCH_STEP_MS } from "../../src/web/batch-arrival.js";

describe("bounded group entry", () => {
  it("allows up to four tiny entrance steps, never replaying streaming updates", () => {
    const orders = batchIndices(["a", "b", "c", "d", "e", "f"], ["a", "c"], true);
    expect(orders.length).toBe(6);
    expect(Math.max(...orders)).toBe(60);
    expect(orders.every((value) => [0, 20, 40, 60].includes(value))).toBe(true);
    expect(batchIndices(["a", "b"], [], false)).toEqual([0, 0]);
  });
  it("limits eligible arrivals and respects reduced motion", () => {
    expect(BATCH_LIMIT).toBe(4);
    expect(BATCH_STEP_MS).toBe(20);
    expect(batchEntry(0, true, false)).toBe(0);
    expect(batchEntry(3, true, false)).toBe(60);
    expect(batchEntry(300, true, false)).toBe(0);
    expect(batchEntry(1, false, false)).toBe(0);
    expect(batchEntry(1, true, true)).toBe(0);
  });
});
