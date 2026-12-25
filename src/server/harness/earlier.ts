// What a session's file still holds from before its last compaction. A reopened chat starts at the compaction, as
// the model does, and its turn numbers (edit, retry, fork) count from there, so these items are read apart: to show
// on their own, and to hand the whole conversation on.
import type { ChatItem } from "../../shared/protocol.js";
import { visibleItems } from "../envelope.js";
import type { HarnessAdapter } from "./types.js";

/** The items before the compaction `items` start at. Empty when they start anywhere else, or nothing was kept. */
export async function earlierItems(adapter: HarnessAdapter | undefined, req: { cwd: string; nativeId: string }, items: ChatItem[]): Promise<ChatItem[]> {
  const first = items[0];
  if (first?.kind !== "notice" || !first.earlier || !adapter?.readEarlier) return [];
  return visibleItems((await adapter.readEarlier({ ...req, at: first.at ?? null }).catch(() => null)) ?? []);
}
