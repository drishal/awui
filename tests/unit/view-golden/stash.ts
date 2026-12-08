import { stashDraft, takeFromStash, type StashedImage, type StashEntry } from "../../../src/web/stash.js";
import type { Fn, GoldenModule } from "./types.js";
const image = (n: number): StashedImage => ({ mimeType: "image/png", data: "x".repeat(n), width: 1, height: 1 });
let counter = 0;
const withCounter = (entries: readonly StashEntry[], draft: { text: string; images: readonly StashedImage[]; from: string }, now: number, current: number) => {
  // JSON supplies the counter state before a call; a non-stash consumes no id.
  while (counter < current) { stashDraft([], { text: `advance ${counter}`, images: [], from: "" }, -counter - 1); counter++; }
  const out = stashDraft(entries, draft, now);
  if (out !== null) counter++;
  return { entries: out, counter };
};
const old: StashEntry[] = Array.from({ length: 23 }, (_, i) => ({ id: `s-old-${i}`, text: `old ${i}`, images: [], dropped: 0, from: "c", at: i }));
const drafts = [
  { text: "  ", images: [], from: "c" }, { text: "later", images: [image(10), image(1500000)], from: "chat" },
  { text: "  original  ", images: [], from: "chat" }, { text: "large", images: [image(1500001)], from: "chat" },
  { text: "exact", images: [image(750000), image(750000)], from: "chat" }, { text: "over", images: [image(750000), image(750001), image(1)], from: "chat" },
  { text: "small second", images: [image(1499999), image(1), image(2)], from: "chat" },
];
const cases: Array<[string, unknown[]]> = [
  ...drafts.map((draft, i): [string, unknown[]] => ["stashDraft", [i === 1 ? old : [], draft, 1765000000000 + i, i + 1]]),
  ["takeFromStash", [old, "s-old-0"]], ["takeFromStash", [old, "none"]], ["takeFromStash", [[], "x"]],
];
export const golden: GoldenModule = { name: "stash", fns: { stashDraft: withCounter, takeFromStash } as unknown as Record<string, Fn>, cases };
