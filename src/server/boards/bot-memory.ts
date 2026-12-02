// Per-bot memory (GRO-44 Phase 2): one file per bot in the state folder
// (`bot-memory/<botId>.json`, 0600 through state-file.ts), plus one small
// global About you the user edits. Memory is injected with every invocation
// the same way `BotProfile.instructions` already is, for every bot on any
// harness; a per-bot toggle disables it (the rollback), and deleting the
// folder restores today's behavior. awui never writes a harness memory file
// (no CLAUDE.md, no Grok memory): this store is the only place bot memory lives.
import { promises as fs } from "node:fs";
import path from "node:path";
import {
  BOARD_MAX_MEMORY_BYTES,
  BOARD_MAX_MEMORY_PREFS,
  BOARD_MAX_MEMORY_RULES,
  BOARD_MAX_MEMORY_WORKLOG,
  aboutYouSchema,
  botMemorySchema,
  type AboutYou,
  type BotMemory,
  type MemoryChange,
  type MemoryRowOp,
  type RowOpResult,
} from "../../shared/protocol.js";
import { isObj, readJson, writeJson } from "../state-file.js";
import { redactNote } from "../orchestration/residents.js";
import { randomUUID } from "node:crypto";

export type { AboutYou, BotMemory };

/** A memory with nothing in it: what a new bot reads before the user writes. */
export const EMPTY_MEMORY: BotMemory = { rules: [], preferences: [], worklog: [] };

const BOT_ID_PATTERN = /^[A-Za-z0-9_-]{1,64}$/;

function cleanMemory(raw: unknown): BotMemory {
  const parsed = botMemorySchema.safeParse(raw);
  if (!parsed.success) return { ...EMPTY_MEMORY, rules: [], preferences: [], worklog: [] };
  return { rules: [...parsed.data.rules], preferences: [...parsed.data.preferences], worklog: [...parsed.data.worklog] };
}

function cleanAbout(raw: unknown): AboutYou {
  const parsed = aboutYouSchema.safeParse(raw);
  if (!parsed.success) return { name: "", timezone: "", languages: "" };
  return { ...parsed.data };
}

/** True when the text looks credential-shaped: refused on save, never stored. */
export function looksSecret(text: string): boolean {
  return redactNote(text) !== text;
}

/** The injection one bot's memory becomes, before the cap. Rules first: they are never dropped. */
export function formatMemory(memory: BotMemory, about: AboutYou): string {
  const lines: string[] = [];
  if (memory.rules.length > 0) lines.push(`Rules:\n${memory.rules.map((rule) => `- ${rule}`).join("\n")}`);
  if (memory.preferences.length > 0) lines.push(`Preferences:\n${memory.preferences.map((pref) => `- ${pref}`).join("\n")}`);
  if (memory.worklog.length > 0) lines.push(`Work log:\n${memory.worklog.map((line) => `- ${line}`).join("\n")}`);
  const who = [about.name.trim(), about.timezone.trim(), about.languages.trim()].filter((part) => part.length > 0).join(" · ");
  if (who) lines.push(`About you: ${who}`);
  return lines.join("\n\n");
}

/**
/**
 * Cut formatted memory to the hard cap. The work log sheds its OLDEST lines
 * first — trimming newest-first would starve the very lines just added, the
 * cap-ordering bug — then Preferences; Rules are never dropped, and when Rules
 * alone exceed the cap they go whole (the cap bounds the log, not what the
 * user authored as law).
 */
export function capMemoryText(text: string, memory: BotMemory, about: AboutYou): string {
  if (Buffer.byteLength(text, "utf8") <= BOARD_MAX_MEMORY_BYTES) return text;
  const kept = [...memory.worklog];
  while (kept.length > 0) {
    kept.shift();
    const cut = formatMemory({ ...memory, worklog: kept }, about);
    if (Buffer.byteLength(cut, "utf8") <= BOARD_MAX_MEMORY_BYTES) return cut;
  }
  const keptPrefs = [...memory.preferences];
  while (keptPrefs.length > 0) {
    keptPrefs.shift();
    const cut = formatMemory({ ...memory, worklog: [], preferences: keptPrefs }, about);
    if (Buffer.byteLength(cut, "utf8") <= BOARD_MAX_MEMORY_BYTES) return cut;
  }
  return formatMemory({ ...memory, worklog: [], preferences: [] }, about);
}

/** What one bot injects ("" when there is nothing to say): formatted, then capped. */
export function memoryTextFor(memory: BotMemory, about: AboutYou): string {
  const full = formatMemory(memory, about);
  if (!full) return "";
  return capMemoryText(full, memory, about);
}

export class BotMemoryStore {
  private constructor(
    private readonly dir: string | null,
    private readonly memos = new Map<string, BotMemory>(),
    private about: AboutYou = { name: "", timezone: "", languages: "" },
    private ready: Promise<void> | null = null,
    private queues = new Map<string, Promise<unknown>>(),
  ) {}

  static inMemory(): BotMemoryStore {
    return new BotMemoryStore(null);
  }

  /** File-backed without waiting: the first read loads (routes may arrive before start). */
  static lazy(stateDir: string | null): BotMemoryStore {
    return new BotMemoryStore(stateDir === null ? null : path.join(stateDir, "bot-memory"));
  }

  static async open(stateDir: string): Promise<BotMemoryStore> {
    const store = new BotMemoryStore(path.join(stateDir, "bot-memory"));
    await store.load();
    return store;
  }

  /**
   * One read-modify-write at a time per key: a bot's memory and its change list share the
   * bot's chain, and the proposals file has its own. Without it, two concurrent writers
   * (an Accept landing while a delegated child auto-accepts) each read, change, and write,
   * and the second write loses the first's rows. Chains reject silently so a failed task
   * does not poison the ones queued behind it.
   */
  private serial<T>(key: string, task: () => Promise<T>): Promise<T> {
    const next = (this.queues.get(key) ?? Promise.resolve()).then(task, task);
    this.queues.set(key, next.catch(() => undefined));
    return next;
  }
  private file(botId: string): string | null {
    if (this.dir === null) return null;
    if (!BOT_ID_PATTERN.test(botId)) throw new Error("A bot id names its memory file");
    return path.join(this.dir, `${botId}.json`);
  }

  private aboutFile(): string | null {
    return this.dir === null ? null : path.join(this.dir, "about.json");
  }

  private async load(): Promise<void> {
    if (this.ready) return this.ready;
    this.ready = (async () => {
      const raw = await readJson(this.aboutFile());
      if (isObj(raw) || raw === null) this.about = cleanAbout(raw ?? {});
    })();
    await this.ready;
  }

  /** One bot's memory; unknown bots and bots with none read empty (never an error). */
  async get(botId: string): Promise<BotMemory> {
    await this.load();
    const cached = this.memos.get(botId);
    if (cached) return { rules: [...cached.rules], preferences: [...cached.preferences], worklog: [...cached.worklog] };
    return this.serial(this.memKey(botId), () => this.readNow(botId));
  }

  private memKey(botId: string): string {
    // Memory and its change list change together (a row op writes both), so one chain guards both files.
    return `mem:${botId}`;
  }

  /** Unserialized read: call only inside the bot's chain (or before any write of this bot). */
  /** Unserialized read: call only inside the bot's chain (or before any write of this bot). */
  private async readNow(botId: string): Promise<BotMemory> {
    const raw = await readJson(this.file(botId));
    const memory = cleanMemory(raw ?? {});
    // The empty result is cached too: bots without memory are the common case, and
    // listBots/getBot would otherwise hit the disk for every one of them on every call.
    // Every write goes through writeMemory, which refreshes the cache, so it cannot
    // go stale behind this process's own writes.
    this.memos.set(botId, memory);
    return { rules: [...memory.rules], preferences: [...memory.preferences], worklog: [...memory.worklog] };
  }

  /** Replace one bot's memory whole; credential-shaped rows are refused with a reason. */
  async save(botId: string, input: unknown): Promise<BotMemory> {
    await this.load();
    const parsed = botMemorySchema.parse(input);
    for (const row of [...parsed.rules, ...parsed.preferences, ...parsed.worklog]) {
      if (looksSecret(row)) throw new Error("That looks like a credential: memory never stores secrets — use your keychain or password manager instead");
    }
    // Rules are never cut to fit: refuse when they alone would breach the cap.
    if (rulesBytes(parsed.rules) > BOARD_MAX_MEMORY_BYTES) throw new Error(RULES_OVER_CAP);
    const memory: BotMemory = { rules: [...parsed.rules], preferences: [...parsed.preferences], worklog: [...parsed.worklog] };
    await this.serial(this.memKey(botId), () => this.writeMemory(botId, memory));
    return this.get(botId);
  }

  /** Unvalidated, unserialized write: call only inside the bot's chain. */
  private async writeMemory(botId: string, memory: BotMemory): Promise<void> {
    this.memos.set(botId, memory);
    await writeJson(this.file(botId), memory);
  }

  /** What one bot injects ("" when disabled, empty, or unknown): formatted, capped, bounded. */
  async textFor(botId: string, enabled: boolean): Promise<string> {
    if (!enabled) return "";
    await this.load();
    return memoryTextFor(await this.get(botId), this.about);
  }

  /** Injected memory's bytes for the size chip; 0 when there is nothing to inject. */
  async bytesFor(botId: string, enabled: boolean): Promise<number> {
    const text = await this.textFor(botId, enabled);
    return text ? Buffer.byteLength(text, "utf8") : 0;
  }

  async getAbout(): Promise<AboutYou> {
    await this.load();
    return { ...this.about };
  }

  /** The global About you is user-edited only: no model path writes it (no secrets in it either). */
  async saveAbout(input: unknown): Promise<AboutYou> {
    await this.load();
    const parsed = aboutYouSchema.parse(input);
    for (const row of [parsed.name, parsed.timezone, parsed.languages]) {
      if (row && looksSecret(row)) throw new Error("That looks like a credential: memory never stores secrets — use your keychain or password manager instead");
    }
    this.about = { ...parsed };
    await writeJson(this.aboutFile(), this.about);
    return this.getAbout();
  }

  /**
   * One-way import of a resident's notes into a bot's memory (the stores stay
   * separate). Note keys starting with `rule` land in Rules, `pref` in
   * Preferences, everything else in the Work log; credential-shaped notes are
   * skipped and named in the returned report.
   */
  /**
   * One-way import of a resident's notes into a bot's memory (the stores stay
   * separate). The notes are the resident's own, read server-side and already
   * redacted; note keys starting with `rule` land in Rules, `pref` in
   * Preferences, everything else in the Work log. Credential-shaped notes and
   * already-redacted placeholders are skipped and named in the report; existing
   * rows are never cut — a note past its list's limit is skipped too.
   */
  importResidentNotes(botId: string, notes: Array<{ key: string; text: string }>): Promise<{ added: number; skipped: string[]; noteCount: number }> {
    return this.serial(this.memKey(botId), () => this.importResidentNotesNow(botId, notes));
  }

  /** The import proper: serialized on the bot's chain, so it cannot lose a concurrent row op. */
  private async importResidentNotesNow(botId: string, notes: Array<{ key: string; text: string }>): Promise<{ added: number; skipped: string[]; noteCount: number }> {
    const current = await this.readNow(botId);
    const next: BotMemory = { rules: [...current.rules], preferences: [...current.preferences], worklog: [...current.worklog] };
    let added = 0;
    const skipped: string[] = [];
    let noteCount = 0;
    const addedRows: Array<{ kind: "rule" | "preference" | "worklog"; text: string }> = [];
    for (const note of notes) {
      noteCount += 1;
      const text = note.text.trim().slice(0, 500);
      if (!text) continue;
      if (looksSecret(note.text) || note.text.includes("[redacted")) {
        skipped.push(note.key);
        continue;
      }
      const lower = note.key.toLowerCase();
      const list = lower.startsWith("rule") ? "rules" : lower.startsWith("pref") ? "preferences" : ("worklog" as const);
      const rows = next[list];
      if (rows.includes(text)) continue;
      // The import adds only what fits: existing rows — Rules included — are
      // never cut, and a note past its list's limit is skipped and named.
      if (rows.length >= maxOf(list)) {
        skipped.push(note.key);
        continue;
      }
      rows.push(text);
      added += 1;
      addedRows.push({ kind: list === "rules" ? "rule" : list === "preferences" ? "preference" : "worklog", text });
    }
    await this.writeMemory(botId, next);
    if (added > 0) await this.logChangeNow(botId, { kind: "import", rowKind: "worklog", index: null, text: `${added} imported`, prevText: null, fromKind: null, fromIndex: null, added: addedRows });
    return { added, skipped, noteCount };
  }

  /** One row change from the Memory tab: validated, saved, and logged for Undo. */
  applyRowOp(botId: string, op: MemoryRowOp): Promise<RowOpResult> {
    return this.serial(this.memKey(botId), () => this.applyRowOpNow(botId, op));
  }

  /** The row op proper: serialized on the bot's chain, so two writers cannot interleave. */
  private async applyRowOpNow(botId: string, op: MemoryRowOp): Promise<RowOpResult> {
    const current = await this.readNow(botId);
    const next: BotMemory = { rules: [...current.rules], preferences: [...current.preferences], worklog: [...current.worklog] };
    const text = "text" in op ? op.text.trim() : "";
    if (text && looksSecret(text)) throw new Error("That looks like a credential: memory never stores secrets — use your keychain or password manager instead");
    let change: Omit<MemoryChange, "id" | "at" | "undone">;
    if (op.op === "add") {
      const list = listOf(op.kind);
      // Work-log rows are dated one-liners: a model- or user-written line that lacks a
      // leading date gets today's (About you's zone when set, else the server's), so the
      // log stays sortable and the injection reads as a dated history.
      const stamped = op.kind === "worklog" ? dateStamp(text, this.about) : text;
      // Pre-emptive: the memory on disk never breaches the cap, so no later save
      // has to cut Rules to fit and the cap stays hard for row ops too.
      next[list].push(stamped);
      if (op.kind === "rule" && rulesBytes(next.rules) > BOARD_MAX_MEMORY_BYTES) throw new Error(RULES_OVER_CAP);
      // A full work log rolls its oldest line off instead of failing the add — an
      // auto-accept must not turn into a tool error at the cap — and the drop is
      // logged as its own change, so Undo puts the rolled-off line back.
      const drop: Omit<MemoryChange, "id" | "at" | "undone"> | null =
        list === "worklog" && next.worklog.length > BOARD_MAX_MEMORY_WORKLOG
          ? { kind: "delete", rowKind: "worklog", index: 0, text: "", prevText: next.worklog[0] ?? "", fromKind: null, fromIndex: null, added: null }
          : null;
      if (drop) next.worklog.splice(0, 1);
      else if (next[list].length > maxOf(list)) throw new Error(`Those ${list} are full (at most ${maxOf(list)} rows): delete or pin one first`);
      change = { kind: "add", rowKind: op.kind, index: next[list].length - 1, text: stamped, prevText: null, fromKind: null, fromIndex: null, added: null };
      if (drop) await this.logChangeNow(botId, drop);
    } else if (op.op === "edit") {
      const list = listOf(op.kind);
      const prev = next[list][op.index];
      if (prev === undefined) throw new Error("No such memory row: the list changed under it");
      next[list][op.index] = text;
      if (op.kind === "rule" && rulesBytes(next.rules) > BOARD_MAX_MEMORY_BYTES) throw new Error(RULES_OVER_CAP);
      change = { kind: "edit", rowKind: op.kind, index: op.index, text, prevText: prev, fromKind: null, fromIndex: null, added: null };
    } else if (op.op === "delete") {
      const list = listOf(op.kind);
      const prev = next[list][op.index];
      if (prev === undefined) throw new Error("No such memory row: the list changed under it");
      next[list].splice(op.index, 1);
      change = { kind: "delete", rowKind: op.kind, index: op.index, text: "", prevText: prev, fromKind: null, fromIndex: null, added: null };
    } else {
      // Pin promotes to Rules, which the injection cap never drops; Undo puts it back.
      const list = listOf(op.kind);
      const row = next[list][op.index];
      if (row === undefined) throw new Error("No such memory row: the list changed under it");
      if (next.rules.length >= BOARD_MAX_MEMORY_RULES) throw new Error("Rules are full: delete or edit one first");
      if (rulesBytes([...next.rules, row]) > BOARD_MAX_MEMORY_BYTES) throw new Error(RULES_OVER_CAP);
      next[list].splice(op.index, 1);
      next.rules.unshift(row);
      change = { kind: "pin", rowKind: "rule", index: 0, text: row, prevText: null, fromKind: op.kind, fromIndex: op.index, added: null };
    }
    await this.writeMemory(botId, next);
    const logged = await this.logChangeNow(botId, change);
    return { memory: await this.readNow(botId), change: logged };
  }

  /** Undo one logged change once; a second Undo of the same change is refused. */
  undoChange(botId: string, changeId: string): Promise<BotMemory> {
    return this.serial(this.memKey(botId), () => this.undoChangeNow(botId, changeId));
  }
  /** The undo proper: serialized on the bot's chain, so it cannot race a row op. */
  private async undoChangeNow(botId: string, changeId: string): Promise<BotMemory> {
    const changes = await this.readChanges(botId);
    const change = changes.find((entry) => entry.id === changeId);
    if (!change) throw new Error("No such memory change: it may have been pruned");
    if (change.undone) throw new Error("That change is already undone");
    const current = await this.readNow(botId);
    const next: BotMemory = { rules: [...current.rules], preferences: [...current.preferences], worklog: [...current.worklog] };
    const dropFirst = (list: RowList, row: string): boolean => {
      const at = next[list].indexOf(row);
      if (at < 0) return false;
      next[list].splice(at, 1);
      return true;
    };
    if (change.kind === "add") {
      if (!dropFirst(listOf(change.rowKind), change.text)) throw new Error("That row is already gone, so there is nothing to undo");
    } else if (change.kind === "delete") {
      const list = listOf(change.rowKind);
      // A restored row needs a free slot: the row cap would otherwise make the
      // whole file re-read as empty, so refuse with the way out instead.
      if (next[list].length >= maxOf(list)) throw new Error("That list is full: undo or delete a newer row first, then restore this one");
      next[list].splice(Math.min(change.index ?? next[list].length, next[list].length), 0, change.prevText ?? "");
    } else if (change.kind === "edit") {
      const list = listOf(change.rowKind);
      const at = next[list][change.index ?? -1] === change.text ? (change.index as number) : next[list].indexOf(change.text);
      if (at < 0) throw new Error("That row changed since, so Undo cannot put it back safely");
      next[list][at] = change.prevText ?? "";
    } else if (change.kind === "pin") {
      if (!dropFirst("rules", change.text)) throw new Error("That row is already gone, so there is nothing to undo");
      const list = listOf(change.fromKind ?? "worklog");
      if (next[list].length >= maxOf(list)) throw new Error("That list is full: undo or delete a newer row first, then restore this one");
      next[list].splice(Math.min(change.fromIndex ?? next[list].length, next[list].length), 0, change.text);
    } else {
      for (const row of change.added ?? []) dropFirst(listOf(row.kind), row.text);
    }
    // Restored rows are the user's own words; a save's secret check still runs, and a
    // refusal here means the row cannot come back (it was credential-shaped all along).
    await this.writeMemory(botId, next);
    await this.writeChanges(botId, changes.map((entry) => (entry.id === changeId ? { ...entry, undone: true } : entry)));
    return this.readNow(botId);
  }

  /** A bot's change list, newest first: every accepted change, each undoable once. */
  async listChanges(botId: string): Promise<MemoryChange[]> {
    const changes = await this.readChanges(botId);
    return [...changes].reverse().map((entry) => ({ ...entry, added: entry.added ? [...entry.added] : null }));
  }

  private changesFile(botId: string): string | null {
    if (this.dir === null) return null;
    if (!BOT_ID_PATTERN.test(botId)) throw new Error("A bot id names its memory file");
    return path.join(this.dir, "changes", `${botId}.json`);
  }

  private proposalsFile(): string | null {
    return this.dir === null ? null : path.join(this.dir, "proposals.json");
  }

  private async readChanges(botId: string): Promise<MemoryChange[]> {
    const raw = await readJson(this.changesFile(botId));
    if (!isObj(raw) || !Array.isArray(raw.changes)) return [];
    return raw.changes.map(cleanChange).filter((entry): entry is MemoryChange => entry !== null);
  }

  private async writeChanges(botId: string, changes: MemoryChange[]): Promise<void> {
    await writeJson(this.changesFile(botId), { changes: changes.slice(-MAX_MEMORY_CHANGES) });
  }

  /** Append one change: always called inside the bot's chain (a row op, an import, an undo). */
  private async logChangeNow(botId: string, entry: Omit<MemoryChange, "id" | "at" | "undone">): Promise<MemoryChange> {
    const change: MemoryChange = { ...entry, added: entry.added ? [...entry.added] : null, id: randomUUID(), at: Date.now(), undone: false };
    const changes = await this.readChanges(botId);
    changes.push(change);
    await this.writeChanges(botId, changes);
    return { ...change };
  }
  /** Record a bot's proposal; the card's answer moves it to applied or declined. */
  createProposal(botId: string, kind: MemoryProposal["kind"], text: string, chatId: string, sessionId: string | null): Promise<MemoryProposal> {
    return this.serial("proposals", () => this.createProposalNow(botId, kind, text, chatId, sessionId));
  }

  private async createProposalNow(botId: string, kind: MemoryProposal["kind"], text: string, chatId: string, sessionId: string | null): Promise<MemoryProposal> {
    const raw = await readJson(this.proposalsFile());
    const proposals = isObj(raw) && Array.isArray(raw.proposals) ? raw.proposals.map(cleanProposal).filter((p): p is MemoryProposal => p !== null) : [];
    // A card a person must answer is a favor the bot asks for, not a queue: past five
    // unanswered proposals from one bot, the sixth is refused with a reason instead of
    // pushing an older pending one out silently (which would strand its parked tool call).
    if (proposals.filter((p) => p.botId === botId && p.state === "pending").length >= MAX_PENDING_PER_BOT) {
      throw new Error(`That bot already has ${MAX_PENDING_PER_BOT} unanswered memory proposals: answer or decline one before proposing again`);
    }
    const proposal: MemoryProposal = { id: randomUUID(), botId, kind, text, chatId, sessionId, createdAt: Date.now(), state: "pending" };
    proposals.push(proposal);
    const pending = proposals.filter((p) => p.state === "pending");
    const settled = proposals.filter((p) => p.state !== "pending");
    await writeJson(this.proposalsFile(), { proposals: [...settled.slice(-MAX_PROPOSALS), ...pending].slice(-MAX_PROPOSALS * 2) });
    return proposal;
  }

  async getProposal(id: string): Promise<MemoryProposal | undefined> {
    const raw = await readJson(this.proposalsFile());
    if (!isObj(raw) || !Array.isArray(raw.proposals)) return undefined;
    return raw.proposals.map(cleanProposal).find((p): p is MemoryProposal => p !== null && p.id === id);
  }

  /** Pending proposals for one chat, so a reopened thread gets its cards back. */
  async pendingForChat(chatId: string, sessionId: string | null): Promise<MemoryProposal[]> {
    const raw = await readJson(this.proposalsFile());
    if (!isObj(raw) || !Array.isArray(raw.proposals)) return [];
    return raw.proposals.map(cleanProposal).filter((p): p is MemoryProposal => p !== null && p.state === "pending" && (p.chatId === chatId || (sessionId !== null && p.sessionId === sessionId)));
  }

  setProposalState(id: string, state: "applied" | "declined"): Promise<MemoryProposal | undefined> {
    return this.serial("proposals", () => this.setProposalStateNow(id, state));
  }

  private async setProposalStateNow(id: string, state: "applied" | "declined"): Promise<MemoryProposal | undefined> {
    const raw = await readJson(this.proposalsFile());
    if (!isObj(raw) || !Array.isArray(raw.proposals)) return undefined;
    const proposals = raw.proposals.map(cleanProposal).filter((p): p is MemoryProposal => p !== null);
    const proposal = proposals.find((p) => p.id === id);
    if (!proposal) return undefined;
    proposal.state = state;
    await writeJson(this.proposalsFile(), { proposals });
    return { ...proposal };
  }
  /** Everything a deleted bot leaves behind: the memory and its change list go, its pending
   * proposals are declined so no card waits on a bot that no longer exists, and the cache
   * entry drops (a recreated bot with the same id starts empty, never with the old memory). */
  async forgetBot(botId: string): Promise<void> {
    await this.load();
    await this.serial(this.memKey(botId), async () => {
      this.memos.delete(botId);
      // `force` ignores ENOENT: a bot that never saved memory leaves nothing to remove.
      await Promise.all([fs.rm(this.file(botId) ?? "", { force: true }), fs.rm(this.changesFile(botId) ?? "", { force: true })]);
    });
    await this.serial("proposals", async () => {
      const raw = await readJson(this.proposalsFile());
      if (!isObj(raw) || !Array.isArray(raw.proposals)) return;
      const proposals = raw.proposals.map(cleanProposal).filter((p): p is MemoryProposal => p !== null);
      let changed = false;
      for (const proposal of proposals) if (proposal.botId === botId && proposal.state === "pending") {
        proposal.state = "declined";
        changed = true;
      }
      if (changed) await writeJson(this.proposalsFile(), { proposals });
    });
  }

}
/** A bot's pending `memory_propose`: the card the person answers, then it applies or drops. */
export interface MemoryProposal {
  id: string;
  botId: string;
  kind: "rule" | "preference" | "worklog";
  text: string;
  chatId: string;
  /** The harness session, so a reopened thread gets its pending cards back under a new chat id. */
  sessionId: string | null;
  createdAt: number;
  state: "pending" | "applied" | "declined" | "expired";
}

/** This server's own memory-card request ids: a harness never mints one, so the watcher can tell them apart. */
export const MEM_REQUEST_PREFIX = "mem-";
/** How many changes one bot's list keeps: enough to undo a session of edits, not a log. */
export const MAX_MEMORY_CHANGES = 20;
/** How many proposals wait at once across bots: a stuck card never holds the file. */
const MAX_PROPOSALS = 50;
/** How many unanswered proposals one bot may keep: a card is a question, not a queue. */
const MAX_PENDING_PER_BOT = 5;
type RowList = "rules" | "preferences" | "worklog";
const listOf = (kind: "rule" | "preference" | "worklog"): RowList => (kind === "rule" ? "rules" : kind === "preference" ? "preferences" : "worklog");
const maxOf = (list: RowList): number => (list === "rules" ? BOARD_MAX_MEMORY_RULES : list === "preferences" ? BOARD_MAX_MEMORY_PREFS : BOARD_MAX_MEMORY_WORKLOG);
/** Rules' own bytes at injection: a rule can be cut to nothing but never dropped. */
function rulesBytes(rules: string[]): number {
  // Longest-form injection (rules only — a shorter form only shrinks the text).
  const longest = formatMemory({ rules, preferences: [], worklog: [] }, { name: "", timezone: "", languages: "" });
  return Buffer.byteLength(longest, "utf8");
}

const ISO_DATE_HEAD = /^\d{4}-\d{2}-\d{2}(?:[ T:]|$)/;
/** Today in `zone` (About you's when set, else the server's), as `YYYY-MM-DD: ` for an undated work-log row. */
function dateStamp(text: string, about: AboutYou): string {
  if (ISO_DATE_HEAD.test(text)) return text;
  const zone = about.timezone.trim();
  const today = new Intl.DateTimeFormat("en-CA", zone ? { timeZone: zone } : undefined).format(new Date());
  return `${today}: ${text}`;
}
const RULES_OVER_CAP = "Rules alone exceed the 6 KB memory cap: delete or shorten a rule first";
function cleanChange(raw: unknown): MemoryChange | null {
  if (!isObj(raw)) return null;
  const { id, at, kind, rowKind, index, text, prevText, fromKind, fromIndex, undone, added } = raw as Record<string, unknown>;
  if (typeof id !== "string" || !id || typeof at !== "number") return null;
  if (!["add", "delete", "edit", "pin", "import"].includes(kind as string)) return null;
  if (!["rule", "preference", "worklog"].includes(rowKind as string)) return null;
  return {
    id,
    at,
    kind: kind as MemoryChange["kind"],
    rowKind: rowKind as MemoryChange["rowKind"],
    index: typeof index === "number" ? index : null,
    text: typeof text === "string" ? text : "",
    prevText: typeof prevText === "string" ? prevText : null,
    fromKind: fromKind === "preference" || fromKind === "worklog" ? fromKind : null,
    fromIndex: typeof fromIndex === "number" ? fromIndex : null,
    added: Array.isArray(added) ? added.filter((row): row is { kind: "rule" | "preference" | "worklog"; text: string } => isObj(row) && ["rule", "preference", "worklog"].includes((row as { kind: unknown }).kind as string) && typeof (row as { text: unknown }).text === "string") : null,
    undone: undone === true,
  };
}

function cleanProposal(raw: unknown): MemoryProposal | null {
  if (!isObj(raw)) return null;
  const { id, botId, kind, text, chatId, sessionId, createdAt, state } = raw as Record<string, unknown>;
  if (typeof id !== "string" || !id || typeof botId !== "string" || !botId) return null;
  if (!["rule", "preference", "worklog"].includes(kind as string) || typeof text !== "string" || !text) return null;
  if (typeof chatId !== "string" || !chatId || typeof createdAt !== "number") return null;
  if (!["pending", "applied", "declined", "expired"].includes(state as string)) return null;
  return { id, botId, kind: kind as MemoryProposal["kind"], text, chatId, createdAt, sessionId: typeof sessionId === "string" ? sessionId : null, state: state as MemoryProposal["state"] };
}


export type { RowOpResult } from "../../shared/protocol.js";
