// A standing-routine proposal: a chat's agent asks for one, a person answers a single card, and
// only that answer creates anything. Nothing here runs on a timer — the routine a person accepts
// is an ordinary routine the Routines dialog lists, switches off, and deletes. The record lives in
// the state folder beside the tasks and the decisions, and the card is an ordinary select request,
// so no client draws a second surface for it. Pure enough to test without a chat: the bounds, the
// parse, the prune, the store, the cadence mapping, and the card's words are all here.
import { randomBytes } from "node:crypto";
import type { InteractionRequest } from "../../shared/protocol.js";
import { cadenceLabel, type RoutineCadence } from "../../shared/routine-schedule.js";
import { isObj, readJson, writeJsonChecked } from "../state-file.js";

/**
 * A routine card's request id. `rtn-` is awui's own: a harness never mints one, so the answer
 * route and the gate can tell a proposal's card from a question the harness asked itself.
 */
export const RTN_REQUEST_PREFIX = "rtn-";

/** The card's title and its four answers, in the order the card draws them. */
export const ROUTINE_CARD_TITLE = "Add a routine?";
export const ROUTINE_ACCEPT = "Accept";
export const ROUTINE_ACCEPT_ON = "Accept and turn on";
export const ROUTINE_EDIT = "Edit";
export const ROUTINE_DECLINE = "Decline";
export const ROUTINE_CARD_OPTIONS: readonly string[] = [ROUTINE_ACCEPT, ROUTINE_ACCEPT_ON, ROUTINE_EDIT, ROUTINE_DECLINE];

/** The prompt one card shows in full: bounded, so a whole prompt fits on a card. */
export const MAX_PROPOSED_PROMPT_CHARS = 4_000;
/** A proposal's name is the routine's own name, at the routine schema's bound. */
export const MAX_PROPOSED_NAME_CHARS = 80;
/** The shortest interval a routine may be proposed on: the heartbeat's own floor. */
export const MIN_PROPOSED_INTERVAL_MINUTES = 5;
/** The longest: a week. A longer routine is one nobody reads. */
export const MAX_PROPOSED_INTERVAL_MINUTES = 10_080;
/** Unanswered cards one chat may hold: a card is a question, not a queue. */
export const MAX_PENDING_PER_CHAT = 3;
/** Records the file keeps, and how long a finished one stays. A pending row is never dropped. */
export const MAX_ROUTINE_PROPOSALS = 200;
export const ROUTINE_PROPOSAL_AGE_MS = 7 * 24 * 60 * 60_000;
export const ROUTINE_PROPOSAL_SCHEMA_VERSION = 1;

/** The one sentence a refused credential gets: the card, the notice, and the agent's answer all say it. */
export const ROUTINE_SECRET_REFUSAL = "That looks like a credential: a routine never stores secrets — use your keychain or password manager instead";

/** Where a proposal stands: waiting for a person, being created by their answer, created, or
 * declined. `creating` lasts only while that answer is writing the routine, and is what makes a
 * double answer create one routine rather than two. */
export type RoutineProposalState = "pending" | "creating" | "created" | "declined";

/** One proposed routine, as the state folder keeps it: what the card shows and what Accept creates. */
export interface RoutineProposal {
  /** Server-minted record id; the card on the chat is `rtn-<id>`. */
  id: string;
  name: string;
  prompt: string;
  cadence: RoutineCadence;
  /** Whose routine it becomes: the caller's own bot, or a room post; never both. */
  botId: string | null;
  roomId: string | null;
  /** The harness it runs on (the bot's own when it names a bot) and the project it works in. */
  harnessId: string;
  workspaceId: string;
  chatId: string;
  /** The harness session, so a reopened thread answers its own card under a new chat id. */
  sessionId: string | null;
  createdAt: number;
  state: RoutineProposalState;
  /** The routine a person's Accept created, and whether it was created turned on. */
  routineId: string | null;
  routineEnabled: boolean | null;
  answeredAt: number | null;
}

/** A refusal the per-chat cap causes: the caller hears why, instead of a silent drop. */
export class RoutineProposalFull extends Error {
  constructor(message: string) {
    super(message);
    this.name = "RoutineProposalFull";
  }
}

/**
 * What a proposed interval becomes: one of the cadences a routine already runs on, or why it has
 * none. A routine's cadence is a wall clock one (hourly, daily, a cron expression), so an interval
 * that is not a whole number of minutes, hours, or days has no exact form and is refused rather
 * than rounded into something the person did not ask for.
 */
export function intervalCadence(minutes: number): { cadence: RoutineCadence } | { problem: string } {
  if (!Number.isInteger(minutes) || minutes < MIN_PROPOSED_INTERVAL_MINUTES || minutes > MAX_PROPOSED_INTERVAL_MINUTES) {
    return { problem: `an interval is a whole number of minutes, ${MIN_PROPOSED_INTERVAL_MINUTES} to ${MAX_PROPOSED_INTERVAL_MINUTES}` };
  }
  if (minutes === 60) return { cadence: { kind: "hourly", minute: 0 } };
  if (minutes === 1440) return { cadence: { kind: "daily", hour: 0, minute: 0 } };
  if (minutes < 60) return { cadence: { kind: "cron", expr: `*/${minutes} * * * *` } };
  if (minutes % 60 === 0 && minutes / 60 < 24) return { cadence: { kind: "cron", expr: `0 */${minutes / 60} * * *` } };
  if (minutes % 1440 === 0 && minutes / 1440 < 32) return { cadence: { kind: "cron", expr: `0 0 */${minutes / 1440} * *` } };
  return { problem: `every ${minutes} minutes has no routine cadence; pass a cron expression instead, e.g. "0 */2 * * *" for every two hours` };
}

/**
 * The card one proposal puts on the caller's chat. The schedule is one line, so the person reads
 * when it would run before they answer; the prompt follows in full, because that is what the
 * routine would send. `botName` names whose routine it becomes, when it names a bot.
 */
export function routineCardOf(proposal: RoutineProposal, botName: string | null): InteractionRequest {
  const target = proposal.botId !== null ? `as ${botName ?? "the bot"}` : proposal.roomId !== null ? "posting into the room" : `on ${proposal.harnessId}`;
  return {
    id: `${RTN_REQUEST_PREFIX}${proposal.id}`,
    kind: "select",
    title: ROUTINE_CARD_TITLE,
    message: `${proposal.name} · ${cadenceLabel(proposal.cadence)} · ${target}\n\n${proposal.prompt}`,
    options: [...ROUTINE_CARD_OPTIONS],
    createdAt: proposal.createdAt,
  };
}

/** A fresh record id: hex, so a card id cannot collide with a harness's own request ids. */
export function newProposalId(): string {
  return randomBytes(8).toString("hex");
}

const CADENCE_KINDS = ["hourly", "daily", "weekdays", "weekly", "cron", "once"] as const;

/** A stored cadence, kept only when its shape is one the routine schema itself would accept. */
function parseCadence(raw: unknown): RoutineCadence | null {
  if (!isObj(raw) || typeof raw.kind !== "string") return null;
  if (!CADENCE_KINDS.includes(raw.kind as (typeof CADENCE_KINDS)[number])) return null;
  return raw as unknown as RoutineCadence;
}

/** One row from the file, or null when it is malformed: the record is awui's own, so a bad row is dropped. */
export function parseRoutineProposal(raw: unknown): RoutineProposal | null {
  if (!isObj(raw)) return null;
  const { id, name, prompt, cadence, botId, roomId, harnessId, workspaceId, chatId, sessionId, createdAt, state, routineId, routineEnabled, answeredAt } = raw as Record<string, unknown>;
  if (typeof id !== "string" || !id || id.length > 64) return null;
  if (typeof name !== "string" || !name || name.length > MAX_PROPOSED_NAME_CHARS) return null;
  if (typeof prompt !== "string" || !prompt || prompt.length > MAX_PROPOSED_PROMPT_CHARS) return null;
  const parsedCadence = parseCadence(cadence);
  if (!parsedCadence) return null;
  if (typeof harnessId !== "string" || !harnessId || typeof workspaceId !== "string" || !workspaceId) return null;
  if (typeof chatId !== "string" || !chatId || typeof createdAt !== "number") return null;
  if (botId !== null && typeof botId !== "string") return null;
  if (roomId !== null && typeof roomId !== "string") return null;
  if (sessionId !== null && typeof sessionId !== "string") return null;
  if (!["pending", "creating", "created", "declined"].includes(state as string)) return null;
  return {
    id,
    name,
    prompt,
    cadence: parsedCadence,
    botId: (botId as string | null) ?? null,
    roomId: (roomId as string | null) ?? null,
    harnessId,
    workspaceId,
    chatId,
    sessionId: (sessionId as string | null) ?? null,
    createdAt,
    state: state as RoutineProposalState,
    routineId: typeof routineId === "string" ? routineId : null,
    routineEnabled: typeof routineEnabled === "boolean" ? routineEnabled : null,
    answeredAt: typeof answeredAt === "number" ? answeredAt : null,
  };
}

/** Finished rows older than a week pruned, then the oldest finished rows past the cap; a pending
 * row is never dropped, because an unanswered proposal is what its chat is waiting on. */
export function pruneRoutineProposals(list: RoutineProposal[], now: number): RoutineProposal[] {
  const live = list.filter((proposal) => proposal.state === "pending" || (proposal.answeredAt ?? proposal.createdAt) >= now - ROUTINE_PROPOSAL_AGE_MS);
  live.sort((a, b) => b.createdAt - a.createdAt);
  while (live.length > MAX_ROUTINE_PROPOSALS) {
    let victim = -1;
    for (let i = live.length - 1; i >= 0; i--) {
      if (live[i]?.state !== "pending") {
        victim = i;
        break;
      }
    }
    if (victim < 0) break;
    live.splice(victim, 1);
  }
  return live;
}

/**
 * The proposals' one file in the state folder: read leniently, written whole through a checked
 * temp-and-rename (a write that fails rejects, so an unanswered proposal never reports an answer).
 * Every mutation is serialized, so two chats proposing at once cannot lose one another's row.
 */
export class RoutineProposalStore {
  private queue: Promise<unknown> = Promise.resolve();

  constructor(private readonly file: string | null) {}

  /** The pending cards this chat must show: matched by the harness session too, because a
   * reopened thread has a new chat id and the same question. */
  async pendingForChat(chatId: string, sessionId: string | null): Promise<RoutineProposal[]> {
    const all = await this.read();
    return all.filter((proposal) => proposal.state === "pending" && (proposal.chatId === chatId || (sessionId !== null && proposal.sessionId === sessionId)));
  }

  async get(id: string): Promise<RoutineProposal | undefined> {
    return (await this.read()).find((proposal) => proposal.id === id);
  }

  /** Record one proposal, refusing past this chat's cap with the reason the agent reads. */
  /** Record one proposal, refusing past this chat's cap with the reason the agent reads. */
  add(proposal: Omit<RoutineProposal, "state" | "routineId" | "routineEnabled" | "answeredAt">): Promise<RoutineProposal> {
    return this.serial(async () => {
      const all = await this.readNow();
      const pending = all.filter((item) => item.state === "pending" && (item.chatId === proposal.chatId || (proposal.sessionId !== null && item.sessionId === proposal.sessionId)));
      if (pending.length >= MAX_PENDING_PER_CHAT) {
        throw new RoutineProposalFull(`${MAX_PENDING_PER_CHAT} routine proposals are already waiting on this chat's answer: answer or decline one before asking for another`);
      }
      const stored: RoutineProposal = { ...proposal, state: "pending", routineId: null, routineEnabled: null, answeredAt: null };
      await this.write([stored, ...all]);
      return stored;
    });
  }

  /**
   * Take a pending proposal for one answer: only the first caller gets true, so two answers racing
   * on one card write one routine (the loser settles the card as already answered).
   */
  claim(id: string): Promise<boolean> {
    return this.serial(async () => {
      const all = await this.readNow();
      const proposal = all.find((item) => item.id === id);
      if (!proposal || proposal.state !== "pending") return false;
      await this.write(all.filter((item) => item.id !== id).concat({ ...proposal, state: "creating" }));
      return true;
    });
  }

  /** A person's Accept created the routine: the card's record says which, and whether it is on. */
  markCreated(id: string, routineId: string, enabled: boolean): Promise<RoutineProposal | undefined> {
    return this.serial(async () => {
      const all = await this.readNow();
      const proposal = all.find((item) => item.id === id);
      // Only a claimed proposal becomes created: a finished record is never rewritten by a late caller.
      if (!proposal || proposal.state !== "creating") return undefined;
      const next: RoutineProposal = { ...proposal, state: "created", routineId, routineEnabled: enabled, answeredAt: Date.now() };
      await this.write(all.filter((item) => item.id !== id).concat(next));
      return next;
    });
  }

  /** A person declined it, or an Accept could not create the routine: nothing runs either way. */
  markDeclined(id: string): Promise<RoutineProposal | undefined> {
    return this.serial(async () => {
      const all = await this.readNow();
      const proposal = all.find((item) => item.id === id);
      // A routine that was created stays created: declining is only for a card still waiting or being answered.
      if (!proposal || (proposal.state !== "pending" && proposal.state !== "creating")) return undefined;
      const next: RoutineProposal = { ...proposal, state: "declined", answeredAt: Date.now() };
      await this.write(all.filter((item) => item.id !== id).concat(next));
      return next;
    });
  }

  /** Every well-formed record, pruned. Reads queue behind a mutation, so a list never sees half a write. */
  private read(): Promise<RoutineProposal[]> {
    return this.serial(() => this.readNow());
  }

  /** The read itself: call only from inside the queue (a public read would deadlock behind itself). */
  private async readNow(): Promise<RoutineProposal[]> {
    const raw = await readJson(this.file);
    const rows = isObj(raw) && Array.isArray(raw.proposals) ? raw.proposals : [];
    const proposals: RoutineProposal[] = [];
    for (const row of rows) {
      const proposal = parseRoutineProposal(row);
      if (proposal) proposals.push(proposal);
    }
    return pruneRoutineProposals(proposals, Date.now());
  }

  private write(proposals: RoutineProposal[]): Promise<void> {
    return writeJsonChecked(this.file, { schemaVersion: ROUTINE_PROPOSAL_SCHEMA_VERSION, proposals: pruneRoutineProposals(proposals, Date.now()) });
  }

  private serial<T>(task: () => Promise<T>): Promise<T> {
    const next = this.queue.then(task, task);
    this.queue = next.catch(() => undefined);
    return next;
  }
}
