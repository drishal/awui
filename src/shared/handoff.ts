// What a handoff offers and how it continues, in one place so the server and every client
// (web, atui, Tern) word and check the same choices. Pure: no harness types, only the one
// capability the rule reads. The server enforces `canCopy`; the clients draw the labels.

/** How the new chat gets the conversation: its turns copied into the target's own store, or a summary as its first message. */
export type HandoffHow = "copy" | "summary";

/** What a client asks of a handoff besides its target: how, and the model the new chat starts on (absent: the target's default). */
export interface HandoffOptions {
  how: HandoffHow;
  model?: string;
}

/** What a finished handoff did: `copied` and `summary` are the two requests; `written` is a summary a model wrote (a later phase). */
export type HandoffDone = "copied" | "summary" | "written";

/** The titles the user sees for each way (the dialog and the notes under it). */
export const HANDOFF_LABELS = { copy: "Copy the turns", summary: "Send a summary", written: "Have a model write it" } as const;

/** The line under each choice in the dialog (the `written` one sits under the writer checkbox). */
export const HANDOFF_HINTS = {
  copy: "The new session holds this conversation. Pi and omp only.",
  summary: "The new chat starts with a summary as its first message.",
  written: "Slower. Uses tokens. The writer reads this chat.",
} as const;

/** The short note on a target in a menu: the web's chip and sheet, in place of "Copies the conversation". */
export const HANDOFF_NOTES = { copy: "Copies the turns", summary: "Sends a summary" } as const;

/** atui's hint column, where there is room for little more than a verb and a noun. */
export const HANDOFF_SHORT_HINTS = { copy: "copies turns", summary: "sends summary" } as const;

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

/** A target can take past turns into its own store only when it declares `supportsHandoff`. */
export const canCopy = (target: Copyable): boolean => target.capabilities.supportsHandoff;

/**
 * The way a handoff goes when no one chose: copy where the target can, else a summary.
 * An old client that omits `how` and a chain step both land here, and neither ever
 * starts a model to write a briefing.
 */
export const howFor = (target: Copyable): HandoffHow => (canCopy(target) ? "copy" : "summary");

/** Whether `how` is allowed for this target: a summary always is, a copy only where the target stores turns. */
export const howAllowed = (how: HandoffHow, target: Copyable): boolean => how === "summary" || canCopy(target);

/** The button's and the status line's words while a handoff runs, with the target's name where there is room for it. */
export const HANDOFF_BUSY = "Handing off…";
export const handoffBusyFor = (displayName: string): string => `Handing off to ${displayName}…`;

/**
 * The line a new chat opens with, from what the server said it did: "Continued in Fake B · copied 1 turn · Fake Echo".
 * A summary a model wrote says who ("summary of 12 turns written by Claude Code"); one that was asked for and fell
 * back to the summary built from code says why, after the rest ("… · no written summary (Fake stopped to ask a
 * question)"). `writer` is the writer's display name; `fallback` is the result's own reason, as the server worded it.
 */
export function handoffNotice(done: { target: string; how: HandoffDone; turns: number; model?: string | null; writer?: string | null; fallback?: string | null }): string {
  const turns = `${done.turns} ${done.turns === 1 ? "turn" : "turns"}`;
  const what = done.how === "copied" ? `copied ${turns}` : done.how === "written" ? `summary of ${turns} written by ${done.writer || "a model"}` : `summary of ${turns}`;
  const fallback = done.fallback ? ` · no written summary (${done.fallback.replace(/[.\s]+$/, "")})` : "";
  return `Continued in ${done.target} · ${what}${done.model ? ` · ${done.model}` : ""}${fallback}`;
}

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
