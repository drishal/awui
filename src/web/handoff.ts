// A handoff target as a menu draws it: blocked with a reason, or a note on how it would continue. The words are
// shared/handoff.ts's, the same ones the dialog and the terminal clients use.
import { HANDOFF_NOTES, howFor } from "../shared/handoff.js";
import type { HarnessStatus } from "../shared/protocol.js";

export function handoffChoice(h: HarnessStatus) {
  if (!h.available) return { harness: h, blocked: h.reason ?? "Not available" };
  return { harness: h, blocked: null, note: HANDOFF_NOTES[howFor(h)] };
}
