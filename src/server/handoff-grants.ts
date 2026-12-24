// Which conversation a handed-off chat came from, so its agent can read the original
// through the orchestration tool `handoff_read` (a turn the record folded to one line,
// a tool output it cut). One grant per handoff, keyed by the new chat's native session
// (its chat id until the harness names one), naming the source session only: the
// transcript itself stays in the source harness's own store and is read when asked.
// A grant has no expiry: it lasts while both sessions do, as t3code's thread reads do.
// Kept in the state folder, newest MAX_GRANTS only.
import type { FallbackLineage } from "./fallbacks.js";
import { isObj, readJson, writeJson } from "./state-file.js";

/** Grants kept; the oldest drop out first. */
export const MAX_GRANTS = 500;

/** Where a handed-off chat came from: the source session, as the harness stores it. */
export interface HandoffGrant {
  /** The new chat's native session (`harness:nativeId`), or `chat:<chatId>` until it has one. */
  key: string;
  sourceHarness: string;
  sourceNativeId: string;
  /** The project folder both chats run in (the transcript lookup needs it). */
  cwd: string;
  /** The source harness as the user knows it, for the tool's heading. */
  from: string;
  at: number;
  fallback?: FallbackLineage;
}

const valid = (g: Record<string, unknown>): boolean => ["key", "sourceHarness", "sourceNativeId", "cwd", "from"].every((k) => typeof g[k] === "string") && typeof g.at === "number";

export class HandoffGrants {
  private grants: HandoffGrant[] = [];

  private constructor(private readonly file: string | null) {}

  static async open(file: string | null): Promise<HandoffGrants> {
    const store = new HandoffGrants(file);
    const raw = await readJson(file);
    if (Array.isArray(raw)) store.grants = raw.filter((g): g is HandoffGrant => isObj(g) && valid(g)).slice(-MAX_GRANTS);
    return store;
  }

  /** Record a handoff (a later one for the same chat replaces it). */
  add(grant: HandoffGrant): Promise<void> {
    this.grants = [...this.grants.filter((g) => g.key !== grant.key), grant].slice(-MAX_GRANTS);
    return writeJson(this.file, this.grants);
  }

  /** The grant for a chat: by its native session, else by its chat id (moved to the session key once it has one). */
  forChat(chat: { chatId: string; harnessId: string; nativeId: string | null }): HandoffGrant | undefined {
    const session = chat.nativeId ? `${chat.harnessId}:${chat.nativeId}` : null;
    const bySession = session ? this.grants.find((g) => g.key === session) : undefined;
    if (bySession) return bySession;
    const byChat = this.grants.find((g) => g.key === `chat:${chat.chatId}`);
    if (byChat && session) void this.add({ ...byChat, key: session });
    return byChat;
  }
}
