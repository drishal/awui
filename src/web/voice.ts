import { VOICE_MAX_SECONDS } from "../shared/protocol.js";

export function voiceElapsed(ms: number): string {
  const seconds = Math.floor(Math.min(Math.max(ms, 0) / 1000, VOICE_MAX_SECONDS));
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}

/** Insert at the caret without replacing selected text or dropping the text on either side. */
export function insertVoice(draft: string, caret: number, transcript: string) {
  const before = draft.slice(0, caret);
  const after = draft.slice(caret);
  const spoken = transcript.trim();
  const left = before && !/\s$/.test(before) && !/^[,.;:!?…)\]}]/.test(spoken) ? " " : "";
  const right = after && !/^[\s,.;:!?…)\]}]/.test(after) ? " " : "";
  return { text: before + left + spoken + right + after, caret: before.length + left.length + spoken.length };
}

export function microphoneError(error: unknown): string {
  switch (error instanceof Error ? error.name : undefined) {
    case "NotAllowedError": return "Microphone permission was denied";
    case "NotFoundError": return "No microphone was found";
    case "NotReadableError": return "The microphone is in use or unavailable";
    default: return "Could not record from the microphone";
  }
}
