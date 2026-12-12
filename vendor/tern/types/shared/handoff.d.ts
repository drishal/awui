/** How the new chat gets the conversation: its turns copied into the target's own store, or a summary as its first message. */
export type HandoffHow = "copy" | "summary";
/** What a client asks of a handoff besides its target: how, and the model the new chat starts on (absent: the target's default). */
export interface HandoffOptions {
    how: HandoffHow;
    model?: string;
    /** Have a model write the summary (only with `how: "summary"`): `{}` is the server's own choice of writer, else the one named. Absent: the summary built from code. */
    writer?: {
        harness?: string;
        model?: string;
    };
}
/**
 * The body of a handoff request, one way for every client. A writer means a summary, whatever `how` says, and is
 * left out entirely when none was asked for (the server reads its mere presence as the ask).
 */
export declare function handoffRequestBody(harness: string, opts: HandoffOptions, prompt?: string): Record<string, unknown>;
/** What a finished handoff did: `copied` and `summary` are the two requests; `written` is a summary a model wrote (a later phase). */
export type HandoffDone = "copied" | "summary" | "written";
/** The titles the user sees for each way (the dialog and the notes under it). */
export declare const HANDOFF_LABELS: {
    readonly copy: "Copy the turns";
    readonly summary: "Send a summary";
    readonly written: "Have a model write it";
};
/** The line under each choice in the dialog (the `written` one sits under the writer checkbox). */
export declare const HANDOFF_HINTS: {
    readonly copy: "The new session holds this conversation. Pi and omp only.";
    readonly summary: "The new chat starts with a summary as its first message.";
    readonly written: "Slower. Uses tokens. The writer reads this chat.";
};
/** The short note on a target in a menu: the web's chip and sheet, in place of "Copies the conversation". */
export declare const HANDOFF_NOTES: {
    readonly copy: "Copies the turns";
    readonly summary: "Sends a summary";
};
/** atui's hint column, where there is room for little more than a verb and a noun. */
export declare const HANDOFF_SHORT_HINTS: {
    readonly copy: "copies turns";
    readonly summary: "sends summary";
};
/** Why "Copy the turns" is unavailable for a target (its display name, as the user knows it). */
export declare const cannotCopyReason: (displayName: string) => string;
/**
 * The most a model-written briefing may hold, in characters (the handoff skill says the same, and a character is
 * what the server can count without a tokenizer per model). The writer is asked to stay under it; the server cuts
 * what comes back, at a paragraph break, and a cut is not a failure.
 */
export declare const BRIEFING_MAX_CHARS = 32000;
/** A written briefing shorter than this is the writer failing to write one (a refusal, a stub), not a short chat. */
export declare const BRIEFING_MIN_CHARS = 200;
/** The headings of a briefing, as skills/handoff/SKILL.md names them: the writer is asked for these, so both features read alike. */
export declare const BRIEFING_HEADINGS: readonly ["Goal", "Done", "Decisions", "Files", "Next steps", "Pitfalls"];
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
export declare function defaultWriter(o: {
    source: string;
    sourceModel: string | null;
    sourceLimited: boolean;
    target: string;
    targetModel: string | null;
    targetLimited: boolean;
    available: (harnessId: string) => boolean;
}): WriterChoice | null;
/** The one capability the choice reads. */
interface Copyable {
    capabilities: {
        supportsHandoff: boolean;
    };
}
/** A target can take past turns into its own store only when it declares `supportsHandoff`. */
export declare const canCopy: (target: Copyable) => boolean;
/**
 * The way a handoff goes when no one chose: copy where the target can, else a summary.
 * An old client that omits `how` and a chain step both land here, and neither ever
 * starts a model to write a briefing.
 */
export declare const howFor: (target: Copyable) => HandoffHow;
/** Whether `how` is allowed for this target: a summary always is, a copy only where the target stores turns. */
export declare const howAllowed: (how: HandoffHow, target: Copyable) => boolean;
/** The button's and the status line's words while a handoff runs, with the target's name where there is room for it. */
export declare const HANDOFF_BUSY = "Handing off\u2026";
export declare const handoffBusyFor: (displayName: string) => string;
/**
 * The line the new chat opens with, from what the server said it did: "Continued from Fake · copied 1 turn · Fake
 * Echo". A summary a model wrote says who ("summary of 12 turns written by Claude Code"); one that was asked for and
 * fell back to the summary built from code says why, after the rest ("… · no written summary (Fake stopped to ask a
 * question)"). `source` is the chat it came from, as the user knows it; `writer` is the writer's display name;
 * `fallback` is the result's own reason, as the server worded it.
 */
export declare function handoffNotice(done: {
    source: string;
    how: HandoffDone;
    turns: number;
    model?: string | null;
    writer?: string | null;
    fallback?: string | null;
}): string;
/**
 * The line the chat that was left keeps: "Continued in Claude Code". It names the new chat too (the notice's
 * `chatId`), so a client can open it from there; the pair reads one way round each, not "Continued in" twice.
 */
export declare const handoffWhere: (target: string) => string;
/** A model's name as the user knows it: the catalog's name for the key, else the key itself, or null for none. */
export declare function handoffModelName(config: {
    model: string | null;
    models: Array<{
        key: string;
        name: string;
    }>;
}): string | null;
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
export declare function handoffFailureText(target: string, failure: HandoffFailure, running: boolean): string;
/**
 * Whether the server gave a definite answer to the request: its key is then spent (a 4xx is kept for ten minutes,
 * so asking again with it would only hear the same thing), and a retry after the user changes something needs a new
 * one. No answer, a 5xx, and "still running" leave it unknown, so a retry keeps its key and cannot make a second chat.
 */
export declare const handoffAnswered: (failure: Pick<HandoffFailure, "status" | "code">) => boolean;
/** The stop button's words, and what it says once pressed. */
export declare const HANDOFF_STOP = "Stop";
export declare const HANDOFF_STOPPING = "Stopping\u2026";
/** Why a Stop answered 404: the writer was already done, or the new chat is being made, and it is kept. */
export declare const HANDOFF_TOO_LATE = "Too late to stop: the new chat is being made.";
/** "0:42": elapsed milliseconds as minutes and seconds. */
export declare function elapsedClock(ms: number): string;
/** While a model writes the summary there is no stream to show, only the time it has taken. */
export declare const handoffWriting: (ms: number) => string;
export declare const handoffWritingTo: (displayName: string, ms: number) => string;
/** The route a Stop calls (DELETE), for a source chat. */
export declare const handoffStopPath: (chatId: string) => string;
/** The rows atui and Tern draw for a written summary: the default writer named, and the way to choose another. */
export declare const HANDOFF_WRITTEN_ROW = "Send a summary \u00B7 model writes it";
export declare const HANDOFF_WRITTEN_CHOOSE = "Send a summary \u00B7 model writes it \u00B7 choose\u2026";
export declare const handoffWrittenRow: (writerName: string, modelName: string | null) => string;
/** What a harness is, for choosing a writer: only these fields are read. */
export interface WriterCandidate {
    id: string;
    displayName: string;
    available: boolean;
    capabilities: {
        supportsReadOnlyOpen?: boolean;
        webOnly: boolean;
    };
}
/**
 * The harnesses that may write a summary: available ones that can be opened read-only (the server refuses the rest).
 * A peer is never one (only harnesses this machine runs are listed). The terminal clients leave out `webOnly` ones,
 * as they do for a target.
 */
export declare function writerHarnesses<T extends WriterCandidate>(harnesses: readonly T[], opts: {
    includeWebOnly: boolean;
}): T[];
/** The harnesses a limits report says are limited, by display name (an account's `source`). */
export declare function limitedHarnessNames(limits: {
    accounts: Array<{
        limited: boolean;
        source: string;
    }>;
} | null | undefined): Set<string>;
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
export declare function handoffSource(chat: {
    chatId: string;
    harnessId: string;
    sessionId: string | null;
    config: {
        model: string | null;
    };
    limitedAccounts: readonly string[];
    items: ReadonlyArray<{
        kind: string;
        command?: boolean;
    }>;
}, harnesses: ReadonlyArray<{
    id: string;
    displayName: string;
}>): HandoffSource;
/**
 * Whether the source's harness is limited: an account its own run was stopped on, or one a limits report names
 * (the harness was limited before this chat ever ran). A report that could not be read limits nothing.
 */
export declare const handoffLimited: (source: Pick<HandoffSource, "limitedAccounts" | "displayName">, limits: {
    accounts: Array<{
        limited: boolean;
        source: string;
    }>;
} | null | undefined) => boolean;
export type WriterPlan = {
    ok: true;
    writer: WriterChoice;
    writerName: string; /** Said beside the writer when the source's limit moved it to the target. */
    note: string | null;
} | {
    ok: false;
    reason: string;
};
/**
 * Whether a model can write the summary here, and who by default: nothing to summarise, or no one to write it, is a
 * reason the checkbox is off; otherwise `defaultWriter` over the harnesses that may write (a limited source hands the
 * writing to the target, and the note says so). `source` is `handoffSource`'s read of the chat; `target.model` is the
 * model picked for the target, if any.
 */
export declare function planWriter(o: {
    source: HandoffSource;
    /** The limits report the client read (`/api/limits`), when it has one: the rest of the limit rule (`handoffLimited`). */
    limits?: {
        accounts: Array<{
            limited: boolean;
            source: string;
        }>;
    } | null;
    target: {
        id: string;
        displayName: string;
        model: string | null;
        limited: boolean;
    };
    harnesses: readonly WriterCandidate[];
    includeWebOnly: boolean;
}): WriterPlan;
/** Why Hand off is off for a chat with nothing to hand over, or null. `turns` counts the chat's prompts; a draft alone can still go. */
export declare function handoffBlocked(o: {
    hasSession: boolean;
    turns: number;
    hasDraft: boolean;
}): string | null;
export {};
