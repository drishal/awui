// The Team sidebar mode as one model: the bots in the order a person put them (leads first), each with the
// threads it started on any harness, then the rooms. The words a card needs — what the bot may do, what it
// spent — are read from the harness's own capabilities and usage, never from the bot's role. Pure: the
// component draws this, and the fixture tests call it directly.
import type { BotProfile, HarnessCapabilities, HarnessStatus, ProjectSession, RoomSummary, Routine, RoutineOutcome, SessionUsage } from "../shared/protocol.js";
import { dollars, shortTokens, tokensOf } from "./usage.js";

/** The name the group of threads whose bot profile was deleted wears (the session keeps its bot tag). */
export const DELETED_BOT_NAME = "Deleted bot";

/** The empty Team's explanation, worded once for the web sidebar and the terminal clients. */
export const TEAM_EMPTY_WORDS = "Bots are named agents on any of your harnesses. Bots on the Awui harness only read; bots on coding harnesses can edit.";

/**
 * The bot a tagged session belongs to, as a row's mark and its hover line word it: the profile's name, the
 * accent token its dot wears, and the model the profile states. A tag whose profile is gone still names a
 * bot (the deleted group's name) so the row is never a mystery. Null when the session carries no tag, and
 * while the profiles have not arrived: nothing is known then to draw or to name.
 */
export interface TaggedBot {
  id: string;
  name: string;
  accent: string | null;
  model: string | null;
  deleted: boolean;
}

export function botOf(session: Pick<ProjectSession, "bot">, bots: readonly BotProfile[] | null | undefined): TaggedBot | null {
  const id = session.bot;
  if (!id || !bots) return null;
  const profile = bots.find((b) => b.id === id);
  if (!profile) return { id, name: DELETED_BOT_NAME, accent: null, model: null, deleted: true };
  return { id, name: profile.name, accent: profile.accent, model: profile.model, deleted: false };
}

/**
 * A bot thread's size chip, "Memory · 3.1 KB": what that bot's memory holds now, so a thread says
 * memory is in play without opening Team. Null when the profile is unknown, memory is off, or
 * nothing is stored yet, since a chip reading "0 B" beside the harness word would be noise.
 */
export function memoryChipWords(profile: Pick<BotProfile, "memoryBytes" | "memoryEnabled"> | null | undefined): string | null {
  if (!profile || profile.memoryEnabled === false) return null;
  const bytes = profile.memoryBytes ?? 0;
  if (bytes <= 0) return null;
  return `Memory · ${bytes < 1024 ? `${bytes} B` : `${(bytes / 1024).toFixed(1)} KB`}`;
}

/**
 * A session as Team reads it: an ordinary summary, plus the usage a later summary may carry beside it. No
 * listing carries one today, so a bot's spend reads "cost unavailable" rather than inventing a second request.
 */
export type TeamSession = ProjectSession & { usage?: SessionUsage | null };

export interface TeamRoutine {
  id: string;
  name: string;
  /** Null when it has no further run: a one-off that ran, or one that expired or hit its cap. */
  nextRunAt: number | null;
  /** Null before the first run. */
  lastRunOutcome: RoutineOutcome | null;
  lastRunDetail: string | null;
}
export interface TeamThread {
  session: TeamSession;
  /** The harness's display name, else its id. */
  harnessName: string;
  /** The bot's model as its profile states it (`provider/id`), the same on every thread of that bot. */
  model: string | null;
}

export interface TeamBot {
  /** The profile's id; "" for the deleted-bot group. */
  id: string;
  name: string;
  /** The profile's label, when it has one that is not just its name again. */
  role: string | null;
  harnessId: string | null;
  model: string | null;
  thinkingLevel: string | null;
  permissionMode: string | null;
  /** Its harness's status for the mark and its words; null for the deleted group and an uninstalled harness. */
  harness: HarnessStatus | null;
  deleted: boolean;
  /** "Read-only", "Can edit · read-only", "Can edit · no permission modes"; null when there is no harness. */
  capability: string | null;
  /** "12.4k tokens · $0.04", and "cost unavailable" where nothing was priced. */
  spend: string;
  /** Newest first, from every harness. */
  /** Newest first, from every harness. */
  threads: TeamThread[];
  /** The bot's routines (next run, last verdict), oldest-scheduled first. */
  routines: TeamRoutine[];
}

export interface TeamModel {
  bots: TeamBot[];
  rooms: RoomSummary[];
}

/** What a bot's words need from a harness: the mark is the component's business. */
type Capable = { capabilities: Pick<HarnessCapabilities, "readOnlyHarness" | "supportsPermissionMode"> };

/** A mode id that says the mode itself reads: the mode is a setting on a writable harness, not its limit. */
const READ_ONLY_MODE = /^read[-_]?only$/i;

/** The mode's own id, with the one id that reads as a limit spelled out ("Read-only mode"). */
export function modeWords(mode: string): string {
  return READ_ONLY_MODE.test(mode) ? "Read-only mode" : mode;
}

/**
 * What the bot may do, from the harness's declared capabilities: an Awui bot only reads, a coding bot edits.
 * Its permission mode is a setting on top of that, so a writable harness's read-only mode still says Can edit.
 */
export function capabilityWords(harness: Capable | null | undefined, permissionMode: string | null): string | null {
  const caps = harness?.capabilities;
  if (!caps) return null;
  if (caps.readOnlyHarness) return "Read-only";
  if (!caps.supportsPermissionMode) return "Can edit · no permission modes";
  return permissionMode ? `Can edit · ${modeWords(permissionMode)}` : "Can edit";
}

/** Which thread an earlier one sorts before: its last activity, newest first, then its id so the order is stable. */
function when(session: TeamSession): number {
  const at = session.updatedAt ? Date.parse(session.updatedAt) : Number.NaN;
  return Number.isFinite(at) ? at : Number.NEGATIVE_INFINITY;
}

export function newestFirst(a: TeamThread, b: TeamThread): number {
  const diff = when(b.session) - when(a.session);
  return diff === 0 || !Number.isFinite(diff) ? a.session.id.localeCompare(b.session.id) : diff;
}

/**
 * A bot's spend as one line: the tokens its threads moved and the dollars the harnesses priced, or "cost
 * unavailable" when none of them did (null is not zero). Worded as a room's run line words it.
 */
export function spendWords(usages: ReadonlyArray<SessionUsage | null | undefined>): string {
  let tokens = 0;
  let cost: number | null = null;
  let unpriced = 0;
  for (const usage of usages) {
    if (!usage) continue;
    tokens += tokensOf(usage);
    if (usage.cost === null || usage.cost === undefined) unpriced++;
    else cost = (cost ?? 0) + usage.cost;
  }
  if (tokens === 0 && cost === null) return "cost unavailable";
  return [`${shortTokens(tokens)} tokens`, unpriced > 0 || cost === null ? "cost unavailable" : dollars(cost, true)].join(" · ");
}

/**
 * One bot thread's running line: its own window's tokens and dollars (or "cost unavailable" when
 * nothing was priced), then a separate `Delegated` figure for the children its tasks spent on —
 * every task it started, not only those still running. The two are never added together: the
 * parent's window is its own, so a cheap parent cannot hide expensive children, and an unknown
 * own usage prints no "0 tokens". Null when there is nothing to say.
 */
export function threadSpend(usage: SessionUsage | null | undefined, delegated?: { count: number; usage: SessionUsage | null } | null): string | null {
  const own = usage ? spendWords([usage]) : null;
  const children = delegated && delegated.count > 0 ? delegatedWords(delegated) : null;
  if (!own && !children) return null;
  return [own, children].filter((part): part is string => part !== null).join(" · ");
}

/** What a thread's children spent: their tokens and dollars, or just how many there are when nothing is priced. */
function delegatedWords(delegated: { count: number; usage: SessionUsage | null }): string {
  const label = `Delegated ${delegated.count}${delegated.count === 1 ? " task" : " tasks"}`;
  if (!delegated.usage) return label;
  const tokens = tokensOf(delegated.usage);
  const priced = delegated.usage.cost !== null && delegated.usage.cost !== undefined;
  return [label, `${shortTokens(tokens)} tokens`, priced ? dollars(delegated.usage.cost as number, true) : null].filter((part): part is string => part !== null).join(" · ");
}

/** Bot profiles in the order they are listed: leads first, and the person's own order kept within each rank. */
export function orderBots(bots: readonly BotProfile[]): BotProfile[] {
  const lead = (bot: BotProfile) => (bot.role.trim().toLowerCase() === "lead" ? 1 : 0);
  // Array#sort is stable, so the input's order stands among equals.
  return [...bots].sort((a, b) => lead(b) - lead(a));
}

export { threadTitle } from "./plain-title.js";

/** `provider/id` shown as the id alone, as a chat's speaker line shows it (the whole id stays on hover). */
export function shortModel(model: string): string {
  return model.split("/").pop() ?? model;
}

export function buildTeam({ bots, sessions, rooms, harnesses, routines }: {
  /** null until the list arrives: no bot group is drawn from an empty answer that has not come. */
  bots: readonly BotProfile[] | null;
  sessions: readonly TeamSession[];
  rooms: RoomSummary[];
  harnesses: readonly HarnessStatus[];
  /** null until the list arrives: a bot's routines stay hidden, never guessed. */
  routines?: readonly Routine[] | null;
}): TeamModel {
  if (bots === null) return { bots: [], rooms };
  const known = new Map<string, HarnessStatus>(harnesses.map((h) => [h.id as string, h]));
  const profiles = new Map<string, BotProfile>(bots.map((b) => [b.id, b]));
  const byBot = new Map<string, TeamThread[]>();
  const byBotRoutines = new Map<string, TeamRoutine[]>();
  for (const routine of routines ?? []) {
    if (!routine.botId) continue;
    const listed: TeamRoutine = { id: routine.id, name: routine.name, nextRunAt: routine.nextRunAt, lastRunOutcome: routine.lastRunOutcome, lastRunDetail: routine.lastRunDetail };
    byBotRoutines.set(routine.botId, [...(byBotRoutines.get(routine.botId) ?? []), listed]);
  }
  for (const list of byBotRoutines.values()) list.sort((a, b) => (a.nextRunAt ?? Infinity) - (b.nextRunAt ?? Infinity) || a.name.localeCompare(b.name));
  const orphaned: TeamThread[] = [];
  for (const session of sessions) {
    const botId = session.bot;
    if (!botId) continue;
    const profile = profiles.get(botId) ?? null;
    const harness = known.get(session.harnessId) ?? null;
    const thread: TeamThread = { session, harnessName: harness?.displayName ?? session.harnessId, model: profile?.model ?? null };
    if (profile) byBot.set(botId, [...(byBot.get(botId) ?? []), thread]);
    else orphaned.push(thread);
  }
  const cards: TeamBot[] = orderBots(bots).map((bot) => {
    const harness = known.get(bot.harnessId) ?? null;
    const threads = (byBot.get(bot.id) ?? []).sort(newestFirst);
    return {
      id: bot.id,
      name: bot.name,
      role: bot.role.trim() || null,
      harnessId: bot.harnessId,
      model: bot.model,
      thinkingLevel: bot.thinkingLevel,
      permissionMode: bot.permissionMode,
      harness,
      deleted: false,
      capability: capabilityWords(harness, bot.permissionMode),
      spend: spendWords(threads.map((thread) => thread.session.usage)),
      threads,
      routines: byBotRoutines.get(bot.id) ?? [],
    };
  });
  // A deleted profile's thread keeps its tag: it is still a bot's chat, so it is listed rather than dropped.
  if (orphaned.length > 0) {
    const threads = orphaned.sort(newestFirst);
    cards.push({
      id: "",
      name: DELETED_BOT_NAME,
      role: null,
      harnessId: null,
      model: null,
      thinkingLevel: null,
      permissionMode: null,
      harness: null,
      deleted: true,
      capability: null,
      spend: spendWords(threads.map((thread) => thread.session.usage)),
      threads,
      routines: [],
    });
  }
  return { bots: cards, rooms };
}
