// The next prompt a harness suggests after a run, shown as grey text in the empty composer. Claude Code
// sends its own; the others are asked once per run (LiveChat.suggestPrompt). Either way it is an extra model
// call on the person's plan, so it is off until config.yml's `prompt_suggestions` turns it on.
import { ENVELOPE_BEGIN } from "./envelope.js";
import { readUserConfig } from "./user-config.js";

export function promptSuggestionsEnabled(configDir: string | null): boolean {
  try {
    return readUserConfig(configDir)?.config.prompt_suggestions === true;
  } catch {
    return false;
  }
}

/** What a harness with no suggestions of its own is asked, over the chat's own context. */
export const SUGGEST_INSTRUCTION =
  "Predict the human user's next message in their own words, under 20 words. Never mimic automatic notifications. If there's no clear follow-up, reply with nothing. Output only the message. Do not use tools.";

/** Longer than this is the model talking, not a next prompt. */
export const MAX_SUGGESTION_CHARS = 240;

/**
 * The suggestion as one line, or null when it is not worth offering: no words in it (models told to answer with
 * nothing often send a dash), too long, or an imitation of what awui itself puts into a chat (a task report's
 * `[Task …]`, a hidden block).
 */
export function offerableSuggestion(raw: string): string | null {
  const text = raw.replace(/\s+/g, " ").trim().replace(/^(["'`“])(.+)["'`”]$/, "$2").trim();
  if (!/[\p{L}\p{N}]/u.test(text) || text.length > MAX_SUGGESTION_CHARS) return null;
  if (/^[[<]/.test(text) || text.includes(ENVELOPE_BEGIN)) return null;
  return text;
}
