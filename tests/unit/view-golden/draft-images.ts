import { draftImages, forgetDraftImages, saveDraftImages } from "../../../src/web/draft-images.js";
import type { PendingImage } from "../../../src/web/images.js";
import type { Fn, GoldenModule } from "./types.js";

type Op =
  | { op: "save"; chat: string; images: PendingImage[] }
  | { op: "get"; chat: string }
  | { op: "forget" };

// The TS map is module-global; each case replays its op sequence from a fresh map and records every
// op's visible result (the images a read returns, by id), so LRU order and eviction are covered.
function run(ops: Op[]): Array<{ op: string; chat?: string; out: number[] | null }> {
  forgetDraftImages();
  const out: Array<{ op: string; chat?: string; out: number[] | null }> = [];
  for (const step of ops) {
    if (step.op === "save") { saveDraftImages(step.chat, step.images); out.push({ op: "save", chat: step.chat, out: null }); }
    else if (step.op === "get") out.push({ op: "get", chat: step.chat, out: draftImages(step.chat).map((image) => image.id) });
    else { forgetDraftImages(); out.push({ op: "forget", out: null }); }
  }
  forgetDraftImages();
  return out;
}

const image = (id: number): PendingImage => ({ id, mimeType: "image/png", data: "AAAA", width: 2, height: 2 });
const save = (chat: string, ...ids: number[]): Op => ({ op: "save", chat, images: ids.map(image) });
const get = (chat: string): Op => ({ op: "get", chat });
const forget: Op = { op: "forget" };

const cases: Op[][] = [
  [],
  [get("a")],
  [save("a", 1), get("a")],
  [save("a", 1, 2), save("b", 3), get("a"), get("b"), get("c")],
  [save("a", 1), save("a", 2, 3), get("a")],
  [save("a", 1), save("a"), get("a")],
  [save("a", 1), save("a"), save("a", 2), get("a")],
  [save("b", 1), save("b"), get("b"), save("b", 5), get("b")],
  // Read touches: a becomes newest, b is evicted when e arrives.
  [...["a", "b", "c", "d"].map((id) => save(id, 1)), get("a"), save("e", 1), get("b"), get("a"), get("e"), get("c"), get("d")],
  // No read: a is the oldest and goes.
  [...["a", "b", "c", "d"].map((id) => save(id, 1)), save("e", 1), get("a"), get("b")],
  // Re-saving an existing chat refreshes its recency and replaces its images.
  [...["a", "b", "c", "d"].map((id) => save(id, 1)), save("a", 9), save("e", 1), get("b"), get("a")],
  // Overflow evicts several at once when a read has not touched anything.
  [...["a", "b", "c", "d", "e", "f", "g"].map((id) => save(id, 1)), get("a"), get("b"), get("c"), get("d"), get("e"), get("f"), get("g")],
  [save("a", 1), forget, get("a")],
  [save("a", 1), forget, save("a", 2), get("a")],
  [save("", 1), get(""), get("a")],
  [save("chat ünïcode 三", 7), get("chat ünïcode 三")],
  [save("a", 1.5, -2, 0), get("a")],
  [save("a", 1), get("a"), get("a"), save("b", 1), save("c", 1), save("d", 1), save("e", 1), get("b"), get("a")],
  [...["a", "b", "c", "d"].map((id) => save(id, 1)), get("c"), get("b"), save("e", 1), get("a"), get("d"), get("c"), get("b")],
];
export const golden: GoldenModule = { name: "draft-images", fns: { run } as unknown as Record<string, Fn>, cases: cases.map((ops) => ["run", [ops]]) };
