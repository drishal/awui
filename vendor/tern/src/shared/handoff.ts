// What a handoff offers and how it continues, in one place so the server and every client
// (web, atui, Tern) word and check the same choices. Pure: no harness types, only the one
// capability the rule reads. The server enforces `canCopy`; the clients draw the labels.

/**
 * How the new chat gets the conversation: `copy` sends it as it is (every turn, into the target's own store where it
 * can take past turns, else as a full record in its first message), `summary` sends it compacted (the first and
 * latest turns, the rest one line each, or a briefing a model writes).
 */
export type HandoffHow = "copy" | "summary";

/** What a client asks of a handoff besides its target: how, and the model the new chat starts on (absent: the target's default). */
export interface HandoffOptions {
  how: HandoffHow;
  model?: string;
  /**
   * The whole chat (every turn, not the first and latest ten) with a copy. A client's "as it is" always says so; a
   * request without it (an older client, a chain step) keeps the compact copy it always had.
   */
  whole?: boolean;
  /** Have a model write the summary (only with `how: "summary"`): `{}` is the server's own choice of writer, else the one named. Absent: the summary built from code. */
  writer?: { harness?: string; model?: string };
}

/**
 * The body of a handoff request, one way for every client. A writer means a summary, whatever `how` says, and is
 * left out entirely when none was asked for (the server reads its mere presence as the ask).
 */
export function handoffRequestBody(harness: string, opts: HandoffOptions, prompt?: string): Record<string, unknown> {
  return {
    harness,
    how: opts.writer ? "summary" : opts.how,
    // "As it is" means every turn: a client never asks for the older compact copy.
    ...(!opts.writer && opts.how === "copy" ? { whole: true } : {}),
    ...(opts.model ? { model: opts.model } : {}),
    ...(opts.writer ? { writer: opts.writer } : {}),
    ...(prompt ? { prompt } : {}),
  };
}

/** What a finished handoff did: `copied` and `summary` are the two requests; `written` is a summary a model wrote (a later phase). */
export type HandoffDone = "copied" | "summary" | "written";

/** The titles the user sees for each way (the dialog and the notes under it). */
export const HANDOFF_LABELS = { copy: "Send it as it is", summary: "Send it compacted", written: "Have a model write it" } as const;

/** The line under each choice in the dialog (the `written` one sits under the writer checkbox). */
export const HANDOFF_HINTS = {
  copy: "Every turn goes over. Harnesses that cannot store past turns read it as one record.",
  summary: "The first and latest turns go over, the rest one line each.",
  written: "Slower. Uses tokens. The writer reads this chat.",
} as const;

/** The short note on a target in a menu: the web's chip and sheet, in place of "Copies the conversation". */
export const HANDOFF_NOTES = { copy: "Sends it as it is", summary: "Sends it compacted" } as const;

/** atui's hint column, where there is room for little more than a verb and a noun. */
export const HANDOFF_SHORT_HINTS = { copy: "as it is", summary: "compacted" } as const;

/** Why "Copy the turns" is unavailable for a target (its display name, as the user knows it). */
export const cannotCopyReason = (displayName: string): string => `${displayName} cannot take past turns.`;

/**
 * The most a model-written briefing may hold, in characters (the handoff skill says the same, and a character is
 * what the server can count without a tokenizer per model). The writer is asked to stay under it; the server cuts
 * what comes back, at a paragraph break, and a cut is not a failure.
 */
export const BRIEFING_MAX_CHARS = 32_000;

/** A written briefing shorter than this is the writer failing to write one (a refusal, a stub), not a short chat. */
export const BRIEFING_MIN_CHARS = 200;

/** The headings of a briefing, as skills/handoff/SKILL.md names them: the writer is asked for these, so both features read alike. */
export const BRIEFING_HEADINGS = ["Goal", "Done", "Decisions", "Files", "Next steps", "Pitfalls"] as const;

/** A harness and model to write a briefing with (`model` null: the harness's own default). */
export interface WriterChoice {
  harness: string;
  model: string | null;
}

/**
 * Who writes the briefing when the user named no one. The source's own harness and model, which the user already
 * chose to spend on, unless the source is limited: then the target and the model picked for it, since the user is
 * about to spend there anyway and it is not the limited one. With both limited, or the harness not available, no one:
 * the server sends the summary it builds from code. No model name is built in (nothing in a catalog says which is
 * cheap or still exists), and a peer is never a writer, because only harnesses this machine runs are offered.
 */
export function defaultWriter(o: {
  source: string;
  sourceModel: string | null;
  sourceLimited: boolean;
  target: string;
  targetModel: string | null;
  targetLimited: boolean;
  available: (harnessId: string) => boolean;
}): WriterChoice | null {
  if (!o.sourceLimited && o.available(o.source)) return { harness: o.source, model: o.sourceModel };
  if (!o.targetLimited && o.available(o.target)) return { harness: o.target, model: o.targetModel };
  return null;
}

/** The one capability the choice reads. */
interface Copyable {
  capabilities: { supportsHandoff: boolean };
}

/** A target that takes past turns into its own store (`supportsHandoff`); every other one reads a copy as one record. */
export const copiesNatively = (target: Copyable): boolean => target.capabilities.supportsHandoff;

/** Every target can take a copy: natively where it stores past turns, else as a full record in its first message. */
export const canCopy = (_target: Copyable): boolean => true;

/**
 * The way a handoff goes when no one chose: copy where the target can, else a summary.
 * An old client that omits `how` and a chain step both land here, and neither ever
 * starts a model to write a briefing.
 */
export const howFor = (target: Copyable): HandoffHow => (copiesNatively(target) ? "copy" : "summary");

/** Whether `how` is allowed for this target: both always are (kept so the rule has one place if a target ever cannot). */
export const howAllowed = (how: HandoffHow, target: Copyable): boolean => how === "summary" || canCopy(target);

/** The button's and the status line's words while a handoff runs, with the target's name where there is room for it. */
export const HANDOFF_BUSY = "Handing off…";
export const handoffBusyFor = (displayName: string): string => `Handing off to ${displayName}…`;

/**
 * The line the new chat opens with, from what the server said it did: "Continued from Fake · copied 1 turn · Fake
 * Echo". A summary a model wrote says who ("summary of 12 turns written by Claude Code"); one that was asked for and
 * fell back to the summary built from code says why, after the rest ("… · no written summary (Fake stopped to ask a
 * question)"). `source` is the chat it came from, as the user knows it; `writer` is the writer's display name;
 * `fallback` is the result's own reason, as the server worded it.
 */
export function handoffNotice(done: { source: string; how: HandoffDone; turns: number; model?: string | null; writer?: string | null; fallback?: string | null }): string {
  const turns = `${done.turns} ${done.turns === 1 ? "turn" : "turns"}`;
  const what = done.how === "copied" ? `copied ${turns}` : done.how === "written" ? `summary of ${turns} written by ${done.writer || "a model"}` : `summary of ${turns}`;
  const fallback = done.fallback ? ` · no written summary (${done.fallback.replace(/[.\s]+$/, "")})` : "";
  return `Continued from ${done.source} · ${what}${done.model ? ` · ${done.model}` : ""}${fallback}`;
}

/**
 * The line the chat that was left keeps: "Continued in Claude Code". It names the new chat too (the notice's
 * `chatId`), so a client can open it from there; the pair reads one way round each, not "Continued in" twice.
 */
export const handoffWhere = (target: string): string => `Continued in ${target}`;

/** A model's name as the user knows it: the catalog's name for the key, else the key itself, or null for none. */
export function handoffModelName(config: { model: string | null; models: Array<{ key: string; name: string }> }): string | null {
  if (!config.model) return null;
  return config.models.find((m) => m.key === config.model)?.name ?? config.model;
}

/** What a failed handoff request looked like, as a client sees it (an ApiError's three fields). */
export interface HandoffFailure {
  status: number;
  code: string;
  message: string;
}

/**
 * Words for a handoff the server did not carry out, always ending with what happened to the source. `running`
 * is whether the chat was running when the user confirmed: only then can the server have stopped it, and it did
 * so only once its early checks passed (a refused draft, a duplicate, an unavailable target did not stop it).
 */
export function handoffFailureText(target: string, failure: HandoffFailure, running: boolean): string {
  if (failure.code === "handoff_running") return "A handoff of this chat is already in progress. This chat is unchanged.";
  if (failure.code === "handoff_stopped") return `The handoff was stopped and no new chat was made. This chat is unchanged${running ? ", but its run was already stopped" : ""}.`;
  if (failure.code === "handoff_chat_gone") return `The handoff to ${target} went through, but its new chat has since been closed; find it in the session list. This chat is unchanged.`;
  if (failure.code === "message_too_long") return `Your draft is too long to carry into ${target}. Shorten it and try again. This chat is unchanged.`;
  const stopped = running && (failure.status >= 500 || failure.code === "empty_handoff");
  const why = failure.message.replace(/[.\s]+$/, "");
  return `${target} could not start: ${why}. This chat is unchanged${stopped ? ", but its run was already stopped" : ""}.`;
}

/**
 * Whether the server gave a definite answer to the request: its key is then spent (a 4xx is kept for ten minutes,
 * so asking again with it would only hear the same thing), and a retry after the user changes something needs a new
 * one. No answer, a 5xx, and "still running" leave it unknown, so a retry keeps its key and cannot make a second chat.
 */
export const handoffAnswered = (failure: Pick<HandoffFailure, "status" | "code">): boolean => failure.status >= 400 && failure.status < 500 && failure.code !== "request_in_progress";

/** The stop button's words, and what it says once pressed. */
export const HANDOFF_STOP = "Stop";
export const HANDOFF_STOPPING = "Stopping…";

/** Why a Stop answered 404: the writer was already done, or the new chat is being made, and it is kept. */
export const HANDOFF_TOO_LATE = "Too late to stop: the new chat is being made.";

/** "0:42": elapsed milliseconds as minutes and seconds. */
export function elapsedClock(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  return `${Math.floor(total / 60)}:${String(total % 60).padStart(2, "0")}`;
}

/** While a model writes the summary there is no stream to show, only the time it has taken. */
export const handoffWriting = (ms: number): string => `Writing the summary… ${elapsedClock(ms)}`;
export const handoffWritingTo = (displayName: string, ms: number): string => `Handing off to ${displayName}… writing the summary ${elapsedClock(ms)}`;

/** The route a Stop calls (DELETE), for a source chat. */
export const handoffStopPath = (chatId: string): string => `/api/chats/${chatId}/handoff`;

/** The rows atui and Tern draw for a written summary: the default writer named, and the way to choose another. */
export const HANDOFF_WRITTEN_ROW = "Send a summary · model writes it";
export const HANDOFF_WRITTEN_CHOOSE = `${HANDOFF_WRITTEN_ROW} · choose…`;
export const handoffWrittenRow = (writerName: string, modelName: string | null): string => `${HANDOFF_WRITTEN_ROW} · ${writerName} / ${modelName ?? "default model"}`;

/** What a harness is, for choosing a writer: only these fields are read. */
export interface WriterCandidate {
  id: string;
  displayName: string;
  available: boolean;
  capabilities: { supportsReadOnlyOpen?: boolean; webOnly: boolean };
}

/**
 * The harnesses that may write a summary: available ones that can be opened read-only (the server refuses the rest).
 * A peer is never one (only harnesses this machine runs are listed). The terminal clients leave out `webOnly` ones,
 * as they do for a target.
 */
export function writerHarnesses<T extends WriterCandidate>(harnesses: readonly T[], opts: { includeWebOnly: boolean }): T[] {
  return harnesses.filter((h) => h.available && h.capabilities.supportsReadOnlyOpen === true && (opts.includeWebOnly || !h.capabilities.webOnly));
}

/** The harnesses a limits report says are limited, by display name (an account's `source`). */
export function limitedHarnessNames(limits: { accounts: Array<{ limited: boolean; source: string }> } | null | undefined): Set<string> {
  return new Set((limits?.accounts ?? []).filter((a) => a.limited).map((a) => a.source));
}

/** A chat's own side of a handoff, as every rule reads it: who it is, its model, the limit its harness stated while it ran, and its prompts. */
export interface HandoffSource {
  chatId: string;
  harnessId: string;
  /** The harness's name as the user knows it (its id when the list has none). */
  displayName: string;
  model: string | null;
  /** The accounts a usage limit was read from while this chat ran (`ChatSnapshot.limitedAccounts`). */
  limitedAccounts: string[];
  /** Its prompts: a command the harness answered itself is not one, and neither is a draft. */
  turns: number;
  hasSession: boolean;
}

/**
 * The chat being handed off, read once for the rules and the form. Every client built these three separately — the
 * harness's display name, its prompts, and whether it is limited — so they live here, and `handoffLimited` finishes
 * the limit rule with the limits report each client has.
 */
export function handoffSource(
  chat: { chatId: string; harnessId: string; sessionId: string | null; config: { model: string | null }; limitedAccounts: readonly string[]; items: ReadonlyArray<{ kind: string; command?: boolean }> },
  harnesses: ReadonlyArray<{ id: string; displayName: string }>,
): HandoffSource {
  return {
    chatId: chat.chatId,
    harnessId: chat.harnessId,
    displayName: harnesses.find((h) => h.id === chat.harnessId)?.displayName ?? chat.harnessId,
    model: chat.config.model,
    limitedAccounts: [...chat.limitedAccounts],
    turns: chat.items.filter((i) => i.kind === "user" && i.command !== true).length,
    hasSession: chat.sessionId !== null,
  };
}

/**
 * Whether the source's harness is limited: an account its own run was stopped on, or one a limits report names
 * (the harness was limited before this chat ever ran). A report that could not be read limits nothing.
 */
export const handoffLimited = (source: Pick<HandoffSource, "limitedAccounts" | "displayName">, limits: { accounts: Array<{ limited: boolean; source: string }> } | null | undefined): boolean =>
  source.limitedAccounts.length > 0 || limitedHarnessNames(limits).has(source.displayName);

export type WriterPlan = { ok: true; writer: WriterChoice; writerName: string; /** Said beside the writer when the source's limit moved it to the target. */ note: string | null } | { ok: false; reason: string };

/**
 * Whether a model can write the summary here, and who by default: nothing to summarise, or no one to write it, is a
 * reason the checkbox is off; otherwise `defaultWriter` over the harnesses that may write (a limited source hands the
 * writing to the target, and the note says so). `source` is `handoffSource`'s read of the chat; `target.model` is the
 * model picked for the target, if any.
 */
export function planWriter(o: {
  source: HandoffSource;
  /** The limits report the client read (`/api/limits`), when it has one: the rest of the limit rule (`handoffLimited`). */
  limits?: { accounts: Array<{ limited: boolean; source: string }> } | null;
  target: { id: string; displayName: string; model: string | null; limited: boolean };
  harnesses: readonly WriterCandidate[];
  includeWebOnly: boolean;
}): WriterPlan {
  if (o.source.turns === 0) return { ok: false, reason: "There is nothing in this chat to summarise yet." };
  const usable = new Set(writerHarnesses(o.harnesses, { includeWebOnly: o.includeWebOnly }).map((h) => h.id));
  const sourceLimited = handoffLimited(o.source, o.limits);
  const writer = defaultWriter({ source: o.source.harnessId, sourceModel: o.source.model, sourceLimited, target: o.target.id, targetModel: o.target.model, targetLimited: o.target.limited, available: (id) => usable.has(id) });
  if (!writer) return { ok: false, reason: sourceLimited && o.target.limited ? `${o.source.displayName} and ${o.target.displayName} have both reached a usage limit.` : "No harness is available to write the summary." };
  const writerName = o.harnesses.find((h) => h.id === writer.harness)?.displayName ?? writer.harness;
  return { ok: true, writer, writerName, note: sourceLimited && writer.harness !== o.source.harnessId ? `${o.source.displayName} is limited. ${writerName} writes it.` : null };
}

/** Why Hand off is off for a chat with nothing to hand over, or null. `turns` counts the chat's prompts; a draft alone can still go. */
export function handoffBlocked(o: { hasSession: boolean; turns: number; hasDraft: boolean }): string | null {
  if (!o.hasSession) return "This chat has no session to hand off yet.";
  if (o.turns === 0 && !o.hasDraft) return "There is nothing to hand off yet.";
  return null;
}
