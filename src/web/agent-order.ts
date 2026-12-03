// Settings → Agents' list of harnesses: the order the person drags them into (every menu draws it, and the first one
// on is where a new page starts) and which ones are on. The server keeps both in config.yml (`harnesses.order`,
// `harnesses.disabled`) and applies them live; this module is the dialog's pure side. Pure; AgentList.tsx draws it.
import type { HarnessStatus } from "../shared/protocol.js";

/** The harnesses in the stored order: the ones it names first, as named, then the rest in the order given. */
export function arrangeHarnesses<T extends { id: string }>(harnesses: readonly T[], order: readonly string[]): T[] {
  const rank = new Map(order.map((id, i) => [id, i]));
  return harnesses
    .map((h, i) => ({ h, at: rank.get(h.id) ?? order.length + i }))
    .sort((a, b) => a.at - b.at)
    .map(({ h }) => h);
}

/** `ids` with the one at `from` moved to `to` (clamped); the same array when nothing would change. */
export function moveId(ids: readonly string[], from: number, to: number): readonly string[] {
  const target = Math.max(0, Math.min(ids.length - 1, to));
  if (from < 0 || from >= ids.length || target === from) return ids;
  const next = ids.slice();
  const [id] = next.splice(from, 1);
  if (id === undefined) return ids;
  next.splice(target, 0, id);
  return next;
}

/** Where a new page starts: the first harness in the list that is on and available, else the first that is on. */
export function startHarnessOf(harnesses: readonly { id: string; available: boolean }[], off: readonly string[]): string | null {
  const on = harnesses.filter((h) => !off.includes(h.id));
  return (on.find((h) => h.available) ?? on[0])?.id ?? null;
}

/** `off` with `id` turned on or off, never turning off the last harness that is on (a page needs one to start in). */
export function setHarnessOn(ids: readonly string[], off: readonly string[], id: string, on: boolean): readonly string[] {
  if (on) return off.includes(id) ? off.filter((x) => x !== id) : off;
  if (off.includes(id)) return off;
  const stillOn = ids.filter((x) => x !== id && !off.includes(x));
  return stillOn.length === 0 ? off : [...off, id];
}

/** The row's second line: why it cannot start, that it is off, or its version. */
export function harnessLine(h: Pick<HarnessStatus, "available" | "version" | "reason">, isOff: boolean): string {
  if (isOff) return h.version ? `Off · ${h.version}` : "Off";
  if (!h.available) return h.reason ?? "Not available";
  return h.version ?? "Ready";
}
