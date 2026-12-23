// What the pane tells Tern about its chat, as the Program Status sequence (OSC 7501): working and at what, waiting for
// you and on what, finished, failed. Tern marks the pane's tab with it, files it in the inbox when the pane is out of
// sight, and peeks at it, so an awui chat is followed like Tern's own agents without its window being open.
//
// The surface is not opened with `chat: true`, which says more but also lays the user's Reader, Spine or Console style
// over our sheet: three looks we would have to undo, one per release.
import type { ChatState } from "../web/chat-state.js";
import { isBusy } from "../web/session-groups.js";
import { isApproval } from "../shared/approval.js";

/** How long a line of news may be, in bytes (the protocol takes 2048). The chat's name is not in it: the pane's title says it beside the news. */
const MESSAGE_BYTES = 300;

/** One line without control characters, cut to MESSAGE_BYTES of UTF-8 on a character's edge: a report with bad text is dropped whole. */
function line(text: string): string {
  let out = "";
  let used = 0;
  for (const ch of text.replace(/[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]+/gu, " ").replace(/\s+/g, " ").trim()) {
    used += Buffer.byteLength(ch);
    if (used > MESSAGE_BYTES) return `${out.trimEnd()}…`;
    out += ch;
  }
  return out;
}

const encoded = (text: string) => Buffer.from(line(text), "utf8").toString("base64");

/** The answer's first line with words in it, without Markdown's marks, for the inbox. */
function firstLine(markdown: string): string {
  const found = markdown.split("\n").find((l) => /[\p{L}\p{N}]/u.test(l) && !l.trim().startsWith("```")) ?? "";
  return found.replace(/^[\s#>*+-]+/, "").replace(/[*`]|__/g, "");
}

/**
 * The report for `chat`, or for none (the start screen). `ran` says a run ended here since the chat was opened: a chat
 * that only rests is idle, not news.
 */
export function programStatus(chat: ChatState | null, phase: string, ran: boolean): string {
  const report = (state: string, more: Record<string, string> = {}) => {
    // The harness's own name gives the pane its icon (Tern knows Claude, Codex, omp and the rest).
    const app = chat?.harnessId && /^[\w-]{1,32}$/.test(chat.harnessId) ? chat.harnessId : "awui";
    const fields = { state, app, ...more };
    return `\x1b]7501;${Object.entries(fields).filter(([, v]) => v !== "").map(([k, v]) => `${k}=${v}`).join(":")}\x1b\\`;
  };
  if (!chat || chat.gone) return report("idle");
  const asks = chat.pending?.[0];
  if (asks) return report("blocked", { kind: isApproval(asks) ? "permission" : "question", msg: encoded(asks.title) });
  if (isBusy(chat.status)) return report("working", { msg: encoded(phase || "Working") });
  if (chat.status === "error") return report("error");
  if (!ran) return report("idle");
  const answer = chat.items.findLast((i) => i.kind === "assistant" && i.text.trim() !== "");
  return report("done", { msg: answer?.kind === "assistant" ? encoded(firstLine(answer.text)) : "" });
}

/** Takes the report back, for when the client quits: the pane is a shell again, and the run is the server's. */
export const CLEAR_STATUS = "\x1b]7501;state=clear\x1b\\";
