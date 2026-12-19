import { describe, expect, it } from "vitest";
import { QueueLinks } from "../../src/server/chats/queue-links.js";

const queue = (...followUp: string[]) => ({ steering: [], followUp });
describe("live queue occurrences", () => {
  for (const lane of ["steering", "followUp"] as const) {
    for (const first of [true, false]) {
      it(`consumes ${lane} once with removal ${first ? "before" : "after"} the echo`, () => {
        const links = new QueueLinks();
        const q = { ...queue(), [lane]: ["a"] };
        const id = links.sync(q).ids![0];
        expect(links.sync(q).ids).toEqual([id]);
        if (first) links.sync(queue());
        expect(links.userMessage("a", lane)).toBe(id);
        links.sync(queue());
        expect(links.userMessage("a", lane)).toBeUndefined();
      });
    }
  }

  it("keeps only surviving IDs when Pi clears and rebuilds the queue", () => {
    const links = new QueueLinks();
    const b = links.sync(queue("a", "b")).ids![1];
    links.revise(queue("b"));
    expect(links.sync(queue()).ids).toBeUndefined();
    expect(links.sync(queue("b")).ids).toEqual([b]);
    expect(links.userMessage("b", "followUp")).toBe(b);
    expect(links.userMessage("a", "followUp")).toBeUndefined();
  });

  it("does not rearm an echo received before the clear", () => {
    const links = new QueueLinks();
    const b = links.sync(queue("a", "b")).ids![1];
    links.revise(queue("b"));
    expect(links.userMessage("b", "followUp")).toBe(b);
    links.sync(queue());
    links.sync(queue("b"));
    expect(links.userMessage("b", "followUp")).toBeUndefined();
  });

  it("preserves the survivor and its edit, withdrawing only the omitted row", () => {
    const links = new QueueLinks();
    const [a, b] = links.sync(queue("a", "b")).ids!;
    links.revise(queue("b"));
    expect(links.sync(queue("b")).ids).toEqual([b]);
    links.revise(queue("c"));
    expect(links.sync(queue("c")).ids).toEqual([b]);
    expect(links.userMessage("a", "followUp")).toBeUndefined();
    links.sync(queue());
    expect(links.userMessage("c", "followUp")).toBe(b);
    expect(links.sync(queue("a")).ids![0]).not.toBe(a);
  });

  it("invalidates ambiguous replacements and duplicate drains", () => {
    const links = new QueueLinks();
    const ids = links.sync(queue("a", "a")).ids!;
    expect(ids[0]).not.toBe(ids[1]);
    expect(ids).not.toContain(links.sync(queue("a")).ids![0]);
    expect(links.userMessage("a", "followUp")).toBeUndefined();
    const before = links.sync(queue("b", "c")).ids!;
    links.revise(queue("d"));
    expect(before).not.toContain(links.sync(queue("d")).ids![0]);
  });

  it("cancels rejected edits and forgets all sources on abort", () => {
    const links = new QueueLinks();
    const id = links.sync(queue("a")).ids![0];
    const cancel = links.revise(queue());
    cancel();
    links.sync(queue());
    expect(links.userMessage("a", "followUp")).toBe(id);
    links.sync(queue("a", "b"));
    links.sync(queue("b"));
    links.reset();
    for (const text of ["a", "b"]) expect(links.userMessage(text, "followUp")).toBeUndefined();
  });

  it("bounds unclaimed departures and releases every consumed row", () => {
    const links = new QueueLinks();
    for (let i = 0; i < 100; i++) {
      links.sync(queue(String(i)));
      links.sync(queue());
    }
    expect(links.userMessage("0", "followUp")).toBeUndefined();
    for (let i = 36; i < 100; i++) expect(links.userMessage(String(i), "followUp")).toBeTruthy();
    expect(links["departed"]).toHaveLength(0);
  });
});
