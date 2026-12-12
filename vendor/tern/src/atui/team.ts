// The Team listing as the terminal clients draw it: the browser's grouping (web/team.ts) flattened
// into rows — a bot, then the threads it started on any harness — with the words a row carries and
// the folds the reader sets. The grouping, the order, the capability words, and the spend are the
// web model's, so a bot reads the same in every client; this file only decides what a row is and
// which harness a terminal can open. Pure, so the keys and the words are tested without a terminal.
import type { HarnessStatus, ProjectSession } from "../shared/protocol.js";
import { plainTitle } from "../web/plain-title.js";
import { shortModel, threadSpend, type TeamBot, type TeamModel, type TeamThread } from "../web/team.js";

/** One drawn row: a bot's head, or one of its threads under it. */
export type TeamRow =
  | { kind: "bot"; key: string; bot: TeamBot }
  | { kind: "thread"; key: string; bot: TeamBot; thread: TeamThread };

/**
 * The row key of a bot, and what its threads fold under: the profile's id, or the deleted group's
 * one key (its id is ""). The features a fold keeps are these keys, never the row's index.
 */
export const teamBotKey = (bot: TeamBot): string => (bot.id === "" ? "bot:deleted" : `bot:${bot.id}`);

/**
 * The rows in the browser's order: bots as orderBots and buildTeam leave them, each followed by its
 * threads newest first, unless the reader folded that bot. A bot always keeps its own row, so a
 * folded bot still says what it is and how much it spent; a deleted profile's group is a row too,
 * because its tagged chats are still a bot's chats.
 */
export function teamRows(model: TeamModel, folded: ReadonlySet<string> = new Set()): TeamRow[] {
  const rows: TeamRow[] = [];
  for (const bot of model.bots) {
    const key = teamBotKey(bot);
    rows.push({ kind: "bot", key, bot });
    if (folded.has(key)) continue;
    for (const thread of bot.threads) rows.push({ kind: "thread", key: `thread:${thread.session.id}`, bot, thread });
  }
  return rows;
}

/** The cursor `by` rows from `at`, held at the ends: a list never wraps, so its ends are its ends. */
export function moveTeam(rows: readonly TeamRow[], at: number, by: number): number {
  if (rows.length === 0) return 0;
  return Math.max(0, Math.min(rows.length - 1, at + by));
}

/** The folds with `key` folded or opened: a new set, so a signal holding it sees one change. */
export function teamFold(folded: ReadonlySet<string>, key: string, open: boolean): ReadonlySet<string> {
  const next = new Set(folded);
  if (open) next.delete(key);
  else next.add(key);
  return next;
}

/** The folds with `key` turned over. */
export function toggleTeamFold(folded: ReadonlySet<string>, key: string): ReadonlySet<string> {
  return teamFold(folded, key, folded.has(key));
}

/** A bot's facts without its name and role, in one line: harness, model, thinking, what it may do, what it spent. */
export function botFacts(bot: TeamBot): string {
  return [
    bot.harness?.displayName ?? bot.harnessId ?? "",
    bot.model ? shortModel(bot.model) : "",
    bot.thinkingLevel ?? "",
    bot.capability ?? "",
    bot.spend,
  ]
    .filter(Boolean)
    .join(" · ");
}

/** A thread's facts: the harness it runs on, the bot's model, and its own window's spend when the list carries one. */
export function threadFacts(thread: TeamThread): string {
  return [thread.harnessName, thread.model ? shortModel(thread.model) : "", threadSpend(thread.session.usage, thread.session.delegated ?? null) ?? ""].filter(Boolean).join(" · ");
}

/** A thread's title as the person wrote it (the hidden bot envelope and Markdown out), else the fallback the web row uses. */
export function threadName(thread: TeamThread): string {
  return plainTitle(thread.session.title) || "Bot chat";
}

/**
 * Why this terminal cannot open a thread, or null when it can. The Awui harness is the web UI's
 * surface, so its chats open in the browser; a harness the server does not list, or one that is not
 * installed here, says so with the server's own reason rather than a dead Enter.
 */
export function openThreadReason(harnesses: readonly HarnessStatus[], thread: TeamThread): string | null {
  const id = thread.session.harnessId;
  const harness = harnesses.find((h) => h.id === id);
  if (!harness) return `${thread.harnessName} is not on this server`;
  if (harness.capabilities.webOnly) return `${harness.displayName} chats open in the web UI`;
  if (!harness.available) return `${harness.displayName} is not available${harness.reason ? `: ${harness.reason}` : ""}`;
  return null;
}

/** What the listing holds, as its head says it: "2 bots · 5 threads". */
export function teamCounts(model: TeamModel): string {
  const threads = model.bots.reduce((n, bot) => n + bot.threads.length, 0);
  return `${model.bots.length} ${model.bots.length === 1 ? "bot" : "bots"} · ${threads} ${threads === 1 ? "thread" : "threads"}`;
}

/** The sessions Team lists: the tagged ones, from every harness (the browser's model ignores untagged ones too). */
export function taggedSessions(sessions: readonly ProjectSession[]): ProjectSession[] {
  return sessions.filter((session) => session.bot !== undefined);
}
