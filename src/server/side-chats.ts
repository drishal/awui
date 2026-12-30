// Side chats' durable records, in $XDG_STATE_HOME/awui/side-chats.json: which child belongs
// to which parent's native session, how it was given that parent's context, and what its last
// run came to. Metadata only: no parent chat id (that is ephemeral), no transcript, no digest,
// no question, no answer, no path. A side chat is hidden from every ordinary list while it
// exists, and its native sessions stay hidden after it is discarded, so a discarded one cannot
// come back as an ordinary chat. The file is bounded: at most MAX_SIDE_CHATS_PER_PARENT active
// children per parent and MAX_SIDE_CHATS in total (a new one is refused, never a silent drop),
// and the newest MAX_HIDDEN_SESSIONS hidden ids are kept.
import path from "node:path";
import type { SideChatContextMode, SideChatStatus, SideChatSummary } from "../shared/protocol.js";
import type { SideAttachment } from "./chats/chat.js";
import { isObj, readJson, writeJson } from "./state-file.js";

/** Active side chats one parent may have; past this a new one is refused (409 side_limit). */
export const MAX_SIDE_CHATS_PER_PARENT = 20;
/** Every active side chat together, so the file and the right rail stay small. */
export const MAX_SIDE_CHATS = 200;
/** Native sessions remembered as never-listable, after their side chat was discarded. */
export const MAX_HIDDEN_SESSIONS = 2_000;

/** One side chat as the server records it: everything a later open, list, or discard needs. */
export interface SideChatRecord {
  /** The durable id a client names to reopen or discard it. */
  id: string;
  /** The parent's stable native session (`harnessId:nativeId`): the durable parent link. */
  parentSessionId: string;
  parentWorkspaceId: string;
  /** The child's namespaced native session; empty until the harness assigns one. */
  sessionId: string;
  harnessId: string;
  workspaceId: string;
  /** One line, at most 80 characters: the question's opening words, or a title the harness gave. */
  title: string;
  anchorTurn: number | null;
  throughTurn: number;
  /** How many of its first prompts are copies of the parent's; null on a record older than this field. */
  inheritedTurns: number | null;
  contextMode: SideChatContextMode;
  /** True only when the harness enforces read-only; a chat asked to change nothing says false. */
  readOnly: boolean;
  /** A prompt-only chat's first tool call: the guard can no longer trust the shared worktree. */
  toolActivity: boolean;
  lastStatus: SideChatStatus;
  /** Its run was cut by an awui restart: needs attention until a new side turn starts. */
  interrupted: boolean;
  createdAt: number;
  updatedAt: number;
  lastOpenedAt: number;
}

const MODES: readonly SideChatContextMode[] = ["fork", "seed", "brief"];
const STATUSES: readonly SideChatStatus[] = ["running", "done", "error", "needs_attention"];

const shortText = (raw: unknown, max: number): string | null => (typeof raw === "string" && raw.length > 0 && raw.length <= max ? raw : null);
const finite = (raw: unknown): number | null => (typeof raw === "number" && Number.isFinite(raw) ? raw : null);
const modeOf = (raw: unknown): SideChatContextMode | null => (MODES.includes(raw as SideChatContextMode) ? (raw as SideChatContextMode) : null);
const statusOf = (raw: unknown): SideChatStatus | null => (STATUSES.includes(raw as SideChatStatus) ? (raw as SideChatStatus) : null);

/** A stored record, kept only when it still reads (a hand-edited file loses nothing else). */
function clean(raw: unknown): SideChatRecord | null {
  if (!isObj(raw)) return null;
  const id = shortText(raw.id, 64);
  const parentSessionId = shortText(raw.parentSessionId, 400);
  const sessionId = shortText(raw.sessionId, 400);
  const harnessId = shortText(raw.harnessId, 40);
  if (!id || !parentSessionId || !sessionId || !harnessId) return null;
  const createdAt = finite(raw.createdAt);
  if (createdAt === null) return null;
  const anchorTurn = finite(raw.anchorTurn);
  const throughTurn = finite(raw.throughTurn) ?? 0;
  const inheritedTurns = finite(raw.inheritedTurns);
  const status = statusOf(raw.lastStatus) ?? "needs_attention";
  // A run that was going when the last process stopped is not running now: nothing resumes it.
  const interrupted = raw.interrupted === true || status === "running";
  return {
    id,
    parentSessionId,
    parentWorkspaceId: shortText(raw.parentWorkspaceId, 64) ?? "",
    sessionId,
    harnessId,
    workspaceId: shortText(raw.workspaceId, 64) ?? "",
    title: typeof raw.title === "string" ? raw.title.slice(0, 80) : "",
    anchorTurn: anchorTurn !== null && anchorTurn >= 1 ? Math.floor(anchorTurn) : null,
    throughTurn: Math.max(0, Math.floor(throughTurn)),
    inheritedTurns: inheritedTurns === null ? null : Math.max(0, Math.floor(inheritedTurns)),
    contextMode: modeOf(raw.contextMode) ?? "brief",
    readOnly: raw.readOnly === true,
    toolActivity: raw.toolActivity === true,
    lastStatus: interrupted ? "needs_attention" : status,
    interrupted,
    createdAt,
    updatedAt: finite(raw.updatedAt) ?? createdAt,
    lastOpenedAt: finite(raw.lastOpenedAt) ?? createdAt,
  };
}

export class SideChats {
  /** Active records, oldest first, so a trim (if one ever is needed) drops the oldest. */
  private records: SideChatRecord[] = [];
  /** Native sessions never listed again: discarded, or left behind by a re-key. Newest last. */
  private hidden = new Set<string>();

  private constructor(private readonly file: string | null) {}

  static inMemory(): SideChats {
    return new SideChats(null);
  }

  static async open(stateDir: string): Promise<SideChats> {
    const store = new SideChats(path.join(stateDir, "side-chats.json"));
    const raw = await readJson(store.file);
    if (isObj(raw)) {
      if (Array.isArray(raw.records)) store.records = raw.records.map(clean).filter((r): r is SideChatRecord => r !== null);
      if (Array.isArray(raw.hidden)) for (const value of raw.hidden) if (typeof value === "string" && value) store.remember(value);
    }
    // What load reconciled (an interrupted run) is written once, so the file says what the list says.
    if (store.records.some((r) => r.interrupted)) await store.persist();
    return store;
  }

  /** Why another side chat cannot start here, or null: the parent's own cap, or the global one. */
  limitProblem(parentSessionId: string): "parent" | "total" | null {
    if (this.records.length >= MAX_SIDE_CHATS) return "total";
    if (this.records.filter((r) => r.parentSessionId === parentSessionId).length >= MAX_SIDE_CHATS_PER_PARENT) return "parent";
    return null;
  }

  /**
   * Take a new record. One with an empty `sessionId` stays in memory only: it has no native
   * session yet to orphan, and it becomes durable the moment the harness names one.
   */
  async add(record: SideChatRecord): Promise<void> {
    this.records.push(record);
    if (record.sessionId) await this.persist();
  }

  get(id: string): SideChatRecord | undefined {
    return this.records.find((r) => r.id === id);
  }

  /** The active record of one namespaced native session, when it is a side chat's. */
  forSession(sessionId: string): SideChatRecord | undefined {
    return this.records.find((r) => r.sessionId === sessionId);
  }

  /** The records of one parent, most recently used first: what the right rail lists. */
  of(parentSessionId: string): SideChatRecord[] {
    return this.records
      .filter((r) => r.parentSessionId === parentSessionId)
      .sort((a, b) => b.lastOpenedAt - a.lastOpenedAt || b.createdAt - a.createdAt);
  }

  /**
   * Whether a native session is a side chat's, active or discarded: such a session is never
   * listed, previewed, shared, handed over, or resumed as an ordinary chat.
   */
  ownsSession(sessionId: string): boolean {
    return this.hidden.has(sessionId) || this.records.some((r) => r.sessionId === sessionId);
  }

  /** The live parent's id is ephemeral, so it is filled from the live chat rather than stored. */
  attachment(record: SideChatRecord, parentChatId: string | null): SideAttachment {
    return {
      id: record.id,
      parentSessionId: record.parentSessionId,
      parentChatId,
      readOnly: record.readOnly,
      contextMode: record.contextMode,
      anchorTurn: record.anchorTurn,
      throughTurn: record.throughTurn,
      inheritedTurns: record.inheritedTurns,
      createdAt: record.createdAt,
      toolActivity: record.toolActivity,
    };
  }

  /** What every client sees of one record; `chatId` is the live chat, when one is open. */
  summary(record: SideChatRecord, chatId: string | null): SideChatSummary {
    return {
      id: record.id,
      chatId,
      sessionId: record.sessionId || null,
      title: record.title,
      status: record.lastStatus,
      anchorTurn: record.anchorTurn,
      throughTurn: record.throughTurn,
      ...(record.inheritedTurns !== null ? { inheritedTurns: record.inheritedTurns } : {}),
      contextMode: record.contextMode,
      readOnly: record.readOnly,
      toolActivity: record.toolActivity,
      createdAt: record.createdAt,
      updatedAt: record.updatedAt,
      ...(record.interrupted ? { interrupted: true as const } : {}),
    };
  }

  /**
   * The first assignment of a native session: the record becomes durable here. A record that
   * already had one is re-keyed instead (which keeps the old id hidden), so a changed session is
   * never moved by both halves.
   */
  async assignSession(id: string, sessionId: string): Promise<boolean> {
    const record = this.get(id);
    if (!record || !sessionId || record.sessionId) return false;
    record.sessionId = sessionId;
    record.updatedAt = Date.now();
    await this.persist();
    return true;
  }

  /** A structural change (a run, a title, a request, a first tool call); resolves false when nothing changed. */
  async update(id: string, patch: Partial<Omit<SideChatRecord, "id" | "createdAt">>, at = Date.now()): Promise<boolean> {
    const record = this.get(id);
    if (!record) return false;
    let changed = false;
    for (const [field, value] of Object.entries(patch) as Array<[keyof SideChatRecord, unknown]>) {
      if (value === undefined) continue;
      if (record[field] === value) continue;
      (record as unknown as Record<string, unknown>)[field] = value;
      changed = true;
    }
    if (!changed) return false;
    record.updatedAt = at;
    await this.persist();
    return true;
  }

  /** An open: the record moves to the front of the right rail without any other change. */
  async opened(id: string, at = Date.now()): Promise<void> {
    const record = this.get(id);
    if (!record) return;
    record.lastOpenedAt = at;
    await this.persist();
  }

  /**
   * Discard: the record goes, and its native session joins the hidden list, so it can never
   * return as an ordinary chat and no list has to carry a tombstone. The native transcript
   * itself is left to its harness: adapters have no common delete.
   */
  async discard(id: string): Promise<boolean> {
    const record = this.get(id);
    if (!record) return false;
    if (record.sessionId) this.remember(record.sessionId);
    this.records = this.records.filter((r) => r.id !== id);
    await this.persist();
    return true;
  }

  /**
   * A side chat's own native id changed (a harness /clear, /new, or a session-replacing
   * compaction): the record follows it, and the old id stays hidden.
   */
  async rekey(id: string, sessionId: string): Promise<boolean> {
    const record = this.get(id);
    if (!record || !sessionId || record.sessionId === sessionId) return false;
    if (record.sessionId) this.remember(record.sessionId);
    record.sessionId = sessionId;
    record.updatedAt = Date.now();
    await this.persist();
    return true;
  }

  /** A live parent's own native id changed: its children follow it, or they would detach. */
  async reparent(parentSessionId: string, nextParentSessionId: string): Promise<boolean> {
    if (!parentSessionId || !nextParentSessionId || parentSessionId === nextParentSessionId) return false;
    const mine = this.records.filter((r) => r.parentSessionId === parentSessionId);
    if (mine.length === 0) return false;
    for (const record of mine) {
      record.parentSessionId = nextParentSessionId;
      record.updatedAt = Date.now();
    }
    await this.persist();
    return true;
  }

  /**
   * Side chats whose shared worktree may not be checkpointed: prompt-only children that are
   * running or have already used a tool. A parent's file restore while one of these is live
   * could silently undo work it recorded nowhere.
   */
  untrackedFor(parentSessionId: string): SideChatRecord[] {
    return this.records.filter((r) => r.parentSessionId === parentSessionId && !r.readOnly && (r.toolActivity || r.lastStatus === "running"));
  }

  /** Remember a session as never-listable, keeping the newest MAX_HIDDEN_SESSIONS. */
  private remember(sessionId: string): void {
    this.hidden.delete(sessionId);
    this.hidden.add(sessionId);
    while (this.hidden.size > MAX_HIDDEN_SESSIONS) {
      const oldest = this.hidden.values().next().value;
      if (oldest === undefined) break;
      this.hidden.delete(oldest);
    }
  }

  private persist(): Promise<void> {
    return writeJson(this.file, { records: this.records, hidden: [...this.hidden] });
  }
}
