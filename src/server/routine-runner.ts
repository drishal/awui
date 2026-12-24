// What "run a routine" means, kept out of index.ts so it can be tested: check the
// routine's precheck first (a non-zero exit, a timeout, or no shell skips this slot
// — with the reason for the list), then open a chat for the routine's project and
// harness and send its prompt. The timer claims the routine before calling this
// (routines-timer.ts), so a failure here is reported once, and the routine's next
// slot is its retry, whether it launched or skipped.
//
// A run is quiet: its chat is a session of the routine's, not one of the user's (the
// session list leaves it out), and it posts one note only when the agent ended with
// something to say (routine-runs.ts keeps the verdict, and the list shows it).
import type { BotProfile, InteractionAnswer, InteractionRequest, Routine, RoutineOutcome, RoutineRun, ChatItem, WorkspaceInfo } from "../shared/protocol.js";
import { approvalAnswers, approvalTimeoutReason, DENIED_NO_ANSWER_PREFIX, isApproval } from "../shared/approval.js";
import { botChatContract } from "./boards/context.js";
import { botStartConfig } from "./boards/bot-start.js";
import { errorMessage, type Chat } from "./chats/chat.js";
import type { ChatManager } from "./chats/manager.js";
import type { HarnessAdapter } from "./harness/types.js";
import { runPrecheck } from "./routine-precheck.js";
import { runDetail } from "./routines.js";
import { RoutineRuns } from "./routine-runs.js";
import type { Notifier } from "./notify.js";
/** A routine's slot: the chat it opened, or why it skipped (null only when it launched). */
export interface RoutineRunResult {
  chat: Chat | null;
  detail: string | null;
  /** The history record written when the run settled; null when nothing was kept. */
  run: RoutineRun | null;
}

/** Where a run's record and its verdict go: the two stores the list reads, and the note it may post. */
export interface RoutineRunHooks {
  runs?: RoutineRuns;
  /** The routine's own "how the last slot ended" line (routines.ts). */
  markOutcome?: (id: string, outcome: RoutineOutcome, detail: string | null) => Promise<unknown>;
  /** One note for a run that ended with something to say: the chat's title is the routine's. */
  post?: (routine: Routine, chat: Chat, detail: string) => void;
  /**
   * The routine budgets: when set and refusing, the slot is recorded skipped with the
   * reason and no chat opens. Absent runs the routine as it always did.
   */
  budgetGate?: () => Promise<{ ok: true } | { ok: false; reason: string }>;
  /** The bot a `botId` routine runs as (profile, harness, memory); null runs as today. */
  bot?: BotProfile | null;
  /** That bot's memory as injected ("" injects nothing). */
  memoryText?: (botId: string) => Promise<string>;
  /** Post the prompt into a `roomId` routine's room instead of opening a chat. */
  roomPost?: (roomId: string, text: string) => Promise<{ roomName: string }>;
}

/** What the agent ended with: the words the list shows as "posted", and what a run's silence is. */
const QUIET = /^quiet\b/i;
/** Only the first line of an answer is posted, and only this much of it. */
const MAX_POST_CHARS = 200;

/** The answer this run produced: the assistant text after the last prompt, or "" when it said nothing. */
export function answerText(chat: Chat): string {
  const items = chat.snapshot().items;
  const parts: string[] = [];
  for (let i = items.length - 1; i >= 0; i--) {
    const item = items[i] as ChatItem;
    if (item.kind === "user") break;
    if (item.kind === "assistant") parts.unshift(item.text);
  }
  return parts.join("\n\n").trim();
}

/** The first line of an answer, without Markdown marks, bounded for the list and the note. */
function firstLine(text: string): string | null {
  for (const line of text.split("\n")) {
    const plain = line.replace(/^[\s>#*+-]+|[*_`]/g, "").trim();
    if (!plain) continue;
    return plain.length > MAX_POST_CHARS ? `${plain.slice(0, MAX_POST_CHARS)}…` : plain;
  }
  return null;
}

/**
 * Why this run failed, or null: the last error after its prompt, on the answer itself
 * or in a notice. A harness that ends a run on an error still reports "settled" after
 * it, so the chat is idle by the time a run is read: the error is on the items.
 */
function failureLine(chat: Chat): string | null {
  const items = chat.snapshot().items;
  for (let i = items.length - 1; i >= 0; i--) {
    const item = items[i] as ChatItem;
    if (item.kind === "user") break;
    if (item.kind === "assistant" && item.error) return firstLine(item.error);
    if (item.kind === "notice" && item.level === "error") return firstLine(item.text);
  }
  return null;
}

/** How a finished run reads: what it posted, that it was quiet, or why it failed. */
export function runVerdict(chat: Chat): { outcome: "posted" | "quiet" | "failed"; detail: string | null } {
  const failure = failureLine(chat);
  if (chat.status === "error" || failure) return { outcome: "failed", detail: failure };
  const answer = answerText(chat);
  // A run with nothing to report says so by ending empty, or with QUIET on its first line.
  if (!answer || QUIET.test(answer)) return { outcome: "quiet", detail: null };
  return { outcome: "posted", detail: firstLine(answer) };
}

/** The one note a posted run sends: the routine's name and the answer's first line. */
export function routineNote(notifier: Notifier, routine: Routine, chat: Chat, text: string): void {
  notifier.notify({ kind: "done", chatId: chat.chatId, sessionId: chat.sessionId, title: routine.name, body: text });
}

export { DENIED_NO_ANSWER_PREFIX };
/**
 * Fail a routine approval closed when the harness already gave up on its own timeout
 * (`expiresAt` passed): deny it, never approve or drop it, and say how long it waited.
 * Non-approvals are left for the person: only an approval has a fail-closed answer.
 */
export function expiredApprovalDenial(request: InteractionRequest, now: number): { answer: InteractionAnswer; reason: string } | null {
  if (typeof request.expiresAt !== "number" || request.expiresAt > now) return null;
  const answers = approvalAnswers(request);
  const reason = approvalTimeoutReason(request);
  if (!answers || !reason) return null;
  return { answer: answers.deny, reason };
}
/**
 * Deny a routine chat's approvals the harness already gave up on. When the harness
 * accepted the answer the transcript keeps Denied; when its own timer won, the transcript
 * keeps Timed out and its fail-closed reason. Both feed the run history's
 * "denied: no answer in N min" line
 */
export async function denyExpiredRoutineApprovals(chat: Chat, now = Date.now()): Promise<string[]> {
  const denied: string[] = [];
  for (const request of chat.snapshot().pending) {
    const found = expiredApprovalDenial(request, now);
    if (!found) continue;
    try {
      chat.answer(request.id, found.answer, found.reason);
    } catch {
      // The harness already moved on: the transcript keeps Cancelled, the run history keeps why.
    }
    denied.push(found.reason);
  }
  return denied;
}
/** Timeout denials the transcript already carries, so the run history says them again. */
export function transcriptDenials(chat: Chat): string[] {
  const denied: string[] = [];
  for (const item of chat.snapshot().items) {
    if (item.kind !== "request") continue;
    // A harness item whose timer pre-dates the reducer's timeout reason still needs its
    // fail-closed denial read back for the run history.
    const timedOut = item.outcome === "Timed out" && isApproval(item.request) ? approvalTimeoutReason(item.request) : null;
    const reason = typeof item.denialReason === "string" && item.denialReason.startsWith(DENIED_NO_ANSWER_PREFIX) ? item.denialReason : timedOut;
    if (reason && !denied.includes(reason)) denied.push(reason);
  }
  return denied;
}
/** Record what the run came to, and post one note when it had something to say. */
async function finish(run: RoutineRun, chat: Chat, routine: Routine, hooks: RoutineRunHooks): Promise<void> {
  // Approvals the harness gave up on while the run settled are denied here, so expiry records
  // "denied: no answer in N min" in the run history instead of dropping silently.
  const expired = await denyExpiredRoutineApprovals(chat).catch(() => [] as string[]);
  const verdict = runVerdict(chat);
  const denials = [...expired, ...transcriptDenials(chat).filter((reason) => !expired.includes(reason))];
  const detail = runDetail([verdict.detail, ...denials].filter((part): part is string => part !== null).join("; ") || null);
  await hooks.runs?.finish(run.id, { outcome: verdict.outcome, detail, chatId: chat.chatId, sessionId: chat.sessionId });
  await hooks.markOutcome?.(routine.id, verdict.outcome, detail);
  if (verdict.outcome === "posted" && detail) hooks.post?.(routine, chat, detail);
}

/** Wait for a launched run's chat to settle, then record and (maybe) post what it came to. */
export async function followRoutineRun(chat: Chat, routine: Routine, run: RoutineRun, hooks: RoutineRunHooks, release?: () => void): Promise<void> {
  try {
    await chat.waitSettled();
    await finish(run, chat, routine, hooks);
  } finally {
    release?.();
  }
}

export async function runRoutine(routine: Routine, workspace: WorkspaceInfo, adapter: HarnessAdapter, manager: ChatManager, hooks: RoutineRunHooks = {}): Promise<RoutineRunResult> {
  const runs = hooks.runs ?? RoutineRuns.inMemory();
  const fail = async (reason: string): Promise<RoutineRunResult> => failRoutineRun(routine, runs, hooks, reason);
  // An empty precheck (the usual case, and every routine saved before the field
  // existed) runs the routine as it always did.
  if (routine.precheck) {
    const check = await runPrecheck(routine.precheck, workspace.path);
    if (!check.ok) {
      const run = await runs.start(routine);
      await runs.finish(run.id, { outcome: "skipped", detail: check.detail });
      await hooks.markOutcome?.(routine.id, "skipped", check.detail);
      return { chat: null, detail: check.detail, run: { ...run, outcome: "skipped", detail: runDetail(check.detail), endedAt: Date.now() } };
    }
  }
  const gate = await hooks.budgetGate?.();
  if (gate && !gate.ok) {
    const run = await runs.start(routine);
    await runs.finish(run.id, { outcome: "skipped", detail: gate.reason });
    await hooks.markOutcome?.(routine.id, "skipped", gate.reason);
    return { chat: null, detail: gate.reason, run: { ...run, outcome: "skipped", detail: runDetail(gate.reason), endedAt: Date.now() } };
  }
  // A room routine posts its prompt into the room instead of opening a chat: the room's
  // turn runs on its own, so the slot is posted with the room's name and opens nothing.
  if (routine.roomId) {
    if (!hooks.roomPost) return fail(`Room routines are not wired on this server (no roomPost for room ${routine.roomId})`);
    const run = await runs.start(routine);
    try {
      const { roomName } = await hooks.roomPost(routine.roomId, routine.prompt);
      const detail = `posted into room "${roomName}"`;
      await runs.finish(run.id, { outcome: "posted", detail, chatId: null, sessionId: null });
      await hooks.markOutcome?.(routine.id, "posted", detail);
      return { chat: null, detail: null, run: { ...run, outcome: "posted", detail: runDetail(detail), endedAt: Date.now() } };
    } catch (error) {
      return fail(error instanceof Error ? error.message : String(error));
    }
  }
  // A bot routine runs as that bot — its profile, memory, and budget, on the bot's own
  // harness — and its chat is tagged as the bot's. A routine without a bot runs as today.
  let bot: BotProfile | null = null;
  if (routine.botId) {
    bot = hooks.bot ?? null;
    if (!bot) return fail(`No such bot profile (${routine.botId}): re-save the routine on a bot that still exists`);
    if (bot.harnessId !== adapter.id) return fail(`"${bot.name}" runs on ${bot.harnessId}; the routine names ${adapter.id} (re-save it on the bot's harness)`);
  }
  const run = await runs.start(routine);
  // The initial attach claims a harness-assigned session; the callback below handles a late one.
  const memory = bot ? (await hooks.memoryText?.(bot.id).catch(() => "") ?? "") : "";
  const chat = await manager.create(adapter, workspace, undefined, { unattended: true, ...(bot ? { bot: { id: bot.id, contract: botChatContract(bot, memory), dispatcher: bot.dispatcher } } : {}) });
  // The routine drives this chat from open to settle: the reaper must not take it between open and send.
  const release = chat.reserveWork();
  try {
    await runs.attach(run.id, chat.chatId, chat.sessionId);
    // A harness can assign its session on the first prompt. Persist the ownership then,
    // not only at settle: a restart must still hide it and close this run as failed.
    // The manager's ownership callback must still run: replacing it loses the native-session claim
    // and the late bot/routine tags. Wrap it so this record follows the same session assignment.
    const onSession = chat.onSession;
    chat.onSession = (active) => {
      onSession?.(active);
      if (active.sessionId) void runs.attach(run.id, active.chatId, active.sessionId).catch(() => undefined);
    };
    const config = botStartConfig(bot, adapter);
    if (Object.keys(config).length > 0) {
      try {
        await chat.setConfig(config);
      } catch (error) {
        const reason = errorMessage(error);
        await chat.dispose(`The bot's startup settings were refused: ${reason}`).catch(() => undefined);
        // This run already exists, so close it rather than creating a second failed history row.
        const finished = await runs.finish(run.id, { outcome: "failed", detail: reason, chatId: chat.chatId, sessionId: chat.sessionId });
        await hooks.markOutcome?.(routine.id, "failed", reason);
        release();
        return { chat: null, detail: reason, run: finished ?? null };
      }
    }
    await chat.send(routine.prompt, "normal", [], { origin: "agent" });
  } catch (error) {
    release();
    throw error;
  }
  // The run outlives this call: the timer must not wait for the agent, and its
  // verdict is recorded whenever the chat settles.
  void followRoutineRun(chat, routine, run, hooks, release).catch(() => undefined);
  return { chat, detail: null, run };
}

/** Record a failed slot (an unknown bot or room, a refused post) without opening anything. */
export async function failRoutineRun(routine: Routine, runs: RoutineRuns, hooks: Pick<RoutineRunHooks, "markOutcome">, reason: string): Promise<RoutineRunResult> {
  const run = await runs.start(routine);
  await runs.finish(run.id, { outcome: "failed", detail: reason });
  await hooks.markOutcome?.(routine.id, "failed", reason);
  return { chat: null, detail: reason, run: { ...run, outcome: "failed", detail: runDetail(reason), endedAt: Date.now() } };
}

/** Where a `botId` routine's harness and project come from: the bot's own harness, the routine's project. */
export async function resolveRoutineTarget(
  routine: Routine,
  deps: {
    getBot: (id: string) => Promise<BotProfile>;
    adapterFor: (harnessId: string) => Promise<HarnessAdapter>;
    workspaceFor: (workspaceId: string) => Promise<WorkspaceInfo>;
  },
): Promise<{ adapter: HarnessAdapter; workspace: WorkspaceInfo; bot: BotProfile | null }> {
  const bot = routine.botId ? await deps.getBot(routine.botId).catch(() => null) : null;
  if (routine.botId && !bot) throw new Error(`No such bot profile (${routine.botId}): re-save the routine on a bot that still exists`);
  const harnessId = bot?.harnessId ?? routine.harnessId;
  // Save already enforces this match; retain a guard for a hand-edited routines file.
  if (bot && bot.harnessId !== routine.harnessId) throw new Error(`"${bot.name}" runs on ${bot.harnessId}; the routine names ${routine.harnessId} (re-save it on the bot's harness)`);
  const adapter = await deps.adapterFor(harnessId);
  return { adapter, workspace: await deps.workspaceFor(routine.workspaceId), bot };
}
