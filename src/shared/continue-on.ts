// Continue on a linked computer and bring its work back: the destinations, reasons and request body every client
// uses. The server's grant is the only authorization; this never substitutes the computer's inbound grant.
import type { HandoffOptions } from "./handoff.js";

/** Only the parts of GET /api/computers' rows this choice reads. */
export interface ContinueComputer {
  id: string;
  name: string;
  nickname?: string | null;
  state: "online" | "offline" | "paused" | "identity_changed";
  paused: boolean;
  grant: { level: string };
  outboundGrant?: { level: string } | null;
}

export interface ContinueDestination {
  id: string;
  name: string;
  blocked: string | null;
}

export const CONTINUE_DESTINATION = "Continue on…";
export const CONTINUE_THIS_HARNESS = "This computer";
/** The dialog for the chat's own harness, which can only go to another computer. */
export const CONTINUE_ELSEWHERE = "Continue on another computer";
export const CONTINUE_BUSY = "Continuing on…";
export const CONTINUE_GRANT_REASON = "Continue on requires full control with agent access on the linked computer";
export const BRING_BACK = "Bring back";
export const BRING_BACK_BUSY = "Bringing back…";

/** The linked computers the dialog offers, in server order, including why one cannot be picked. */
export function continueDestinations(computers: readonly ContinueComputer[]): ContinueDestination[] {
  return computers.map((computer) => {
    let blocked: string | null = null;
    if (computer.outboundGrant?.level !== "full_control") blocked = CONTINUE_GRANT_REASON;
    else if (computer.state === "identity_changed") blocked = "Identity changed";
    else if (computer.paused || computer.state === "paused") blocked = "Paused";
    else if (computer.state !== "online") blocked = "Offline";
    return { id: computer.id, name: computer.nickname?.trim() || computer.name, blocked };
  });
}

/** The picked harness cannot start on the chosen computer. */
export function continueHarnessMissing(harness: string, computer: string): string {
  return `${harness} is not available on ${computer}.`;
}

/** What crosses, where it lands, and the harness that takes it there; the model is the target computer's own default. */
export function continueRequestBody(opts: HandoffOptions, targetRepo: string, prompt?: string, harness?: string): Record<string, unknown> {
  return {
    how: opts.writer ? "summary" : opts.how,
    ...(!opts.writer && opts.how === "copy" ? { whole: true } : {}),
    targetRepo: targetRepo.trim(),
    ...(harness ? { harness } : {}),
    ...(opts.writer ? { writer: opts.writer } : {}),
    ...(prompt ? { prompt } : {}),
  };
}

/** The one fact the proxy carries that distinguishes a remote chat; the server further checks continuation ownership. */
export function continuedRemoteChat(chat: { chatId: string; computer?: { id: string } | null } | null): boolean {
  return chat !== null && typeof chat.computer?.id === "string" && chat.chatId.startsWith("r-");
}

/** A fetched ref is not a checkout: say exactly what changed, and size only when the server returned it. */
export function broughtBackText(result: { ref: string; size?: number }): string {
  const size = typeof result.size === "number" ? ` (${result.size.toLocaleString("en-US")} bytes)` : "";
  return `Brought back ${result.ref}${size}. Your working tree and index are unchanged.`;
}
