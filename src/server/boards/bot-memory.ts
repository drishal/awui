// Per-bot memory (GRO-44 Phase 2): one file per bot in the state folder
// (`bot-memory/<botId>.json`, 0600 through state-file.ts), plus one small
// global About you the user edits. Memory is injected with every invocation
// the same way `BotProfile.instructions` already is, for every bot on any
// harness; a per-bot toggle disables it (the rollback), and deleting the
// folder restores today's behavior. awui never writes a harness memory file
// (no CLAUDE.md, no Grok memory): this store is the only place bot memory lives.
import path from "node:path";
import {
  BOARD_MAX_MEMORY_BYTES,
  aboutYouSchema,
  botMemorySchema,
  type AboutYou,
  type BotMemory,
} from "../../shared/protocol.js";
import { redactNote } from "../orchestration/residents.js";
import { isObj, readJson, writeJson } from "../state-file.js";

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
 * Cut formatted memory to the hard cap. Rules (and preferences, then About
 * you) are never dropped: only the work log shrinks, newest lines first, and
 * when even rules alone exceed the cap they go whole (the cap bounds the log,
 * not what the user authored as law).
 */
export function capMemoryText(text: string, memory: BotMemory, about: AboutYou): string {
  if (Buffer.byteLength(text, "utf8") <= BOARD_MAX_MEMORY_BYTES) return text;
  const kept = [...memory.worklog];
  while (kept.length > 0) {
    kept.pop();
    const cut = formatMemory({ ...memory, worklog: kept }, about);
    if (Buffer.byteLength(cut, "utf8") <= BOARD_MAX_MEMORY_BYTES) return cut;
  }
  return formatMemory({ ...memory, worklog: [] }, about);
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
    const raw = await readJson(this.file(botId));
    const memory = cleanMemory(raw ?? {});
    if (raw !== null) this.memos.set(botId, memory);
    return { rules: [...memory.rules], preferences: [...memory.preferences], worklog: [...memory.worklog] };
  }

  /** Replace one bot's memory whole; credential-shaped rows are refused with a reason. */
  async save(botId: string, input: unknown): Promise<BotMemory> {
    await this.load();
    const parsed = botMemorySchema.parse(input);
    for (const row of [...parsed.rules, ...parsed.preferences, ...parsed.worklog]) {
      if (looksSecret(row)) throw new Error("That looks like a credential: memory never stores secrets — use your keychain or password manager instead");
    }
    const memory: BotMemory = { rules: [...parsed.rules], preferences: [...parsed.preferences], worklog: [...parsed.worklog] };
    this.memos.set(botId, memory);
    await writeJson(this.file(botId), memory);
    return this.get(botId);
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
  async importResidentNotes(botId: string, notes: Array<{ key: string; text: string }>): Promise<{ added: number; skipped: string[] }> {
    const current = await this.get(botId);
    const next: BotMemory = { rules: [...current.rules], preferences: [...current.preferences], worklog: [...current.worklog] };
    let added = 0;
    const skipped: string[] = [];
    for (const note of notes) {
      const text = note.text.trim().slice(0, 500);
      if (!text) continue;
      if (looksSecret(note.text)) {
        skipped.push(note.key);
        continue;
      }
      const lower = note.key.toLowerCase();
      const rows = lower.startsWith("rule") ? next.rules : lower.startsWith("pref") ? next.preferences : next.worklog;
      if (!rows.includes(text)) {
        rows.push(text);
        added += 1;
      }
    }
    next.rules = next.rules.slice(-200);
    next.preferences = next.preferences.slice(-200);
    next.worklog = next.worklog.slice(-200);
    await this.save(botId, next);
    return { added, skipped };
  }
}
