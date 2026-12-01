// What a handoff offers and how it continues, in one place so the server and every client
// (web, atui, Tern) word and check the same choices. Pure: no harness types, only the one
// capability the rule reads. The server enforces `canCopy`; the clients draw the labels.

/** How the new chat gets the conversation: its turns copied into the target's own store, or a summary as its first message. */
export type HandoffHow = "copy" | "summary";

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
