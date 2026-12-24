// The in-page notification fallback: silent while the page is visible, and a hide never
// replays what arrived while the person was looking at it.
import { afterEach, expect, it, vi } from "vitest";

const asked: string[] = [];
let notes: { id: string; at: number }[] = [];
vi.mock("../../src/web/api.js", () => ({
  api: async (path: string) => {
    asked.push(path);
    const since = Number(new URL(path, "http://x").searchParams.get("since"));
    return { notes: notes.filter((note) => note.at > since), now: Date.now() };
  },
}));

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.resetModules();
});

it("asks only while hidden and shows only notes that came after the hide", async () => {
  vi.useFakeTimers({ now: 1_000_000 });
  const listeners = new Set<() => void>();
  const page = { hidden: false, get visibilityState() { return this.hidden ? "hidden" : "visible"; }, addEventListener: (_: string, run: () => void) => listeners.add(run), removeEventListener: (_: string, run: () => void) => listeners.delete(run) };
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", globalThis);
  const setHidden = async (hidden: boolean) => {
    page.hidden = hidden;
    for (const run of [...listeners]) run();
    await vi.advanceTimersByTimeAsync(0);
  };
  vi.resetModules();
  const { startNotePolling } = await import("../../src/web/notify.js");
  const shown: string[] = [];
  const stop = startNotePolling(async (note) => void shown.push(note.id));

  await vi.advanceTimersByTimeAsync(60_000);
  expect(asked).toEqual([]);

  const add = (id: string) => (notes = [...notes, { id, at: Date.now() }]);
  await setHidden(true);
  await vi.advanceTimersByTimeAsync(15_000);
  add("away-1");
  await vi.advanceTimersByTimeAsync(10_000);
  expect(shown).toEqual(["away-1"]);

  await setHidden(false);
  await vi.advanceTimersByTimeAsync(30_000);
  add("seen-on-the-page");
  await vi.advanceTimersByTimeAsync(30_000);
  await setHidden(true);
  await vi.advanceTimersByTimeAsync(20_000);
  expect(shown).toEqual(["away-1"]);

  add("away-2");
  await vi.advanceTimersByTimeAsync(10_000);
  expect(shown).toEqual(["away-1", "away-2"]);

  stop();
  expect(listeners.size).toBe(0);
});
