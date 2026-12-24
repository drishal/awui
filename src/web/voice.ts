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

/** Quieter than this is silence, and this much louder fills the bars (dBFS): a room's hum stays flat, close speech does not clip. */
const FLOOR_DB = -50;
const SPAN_DB = 38;

/** How loud a moment of sound is, 0 to 1, as an ear would rank it. */
export function soundLevel(samples: Float32Array): number {
  let sum = 0;
  for (const sample of samples) sum += sample * sample;
  if (sum === 0) return 0;
  const db = 10 * Math.log10(sum / samples.length);
  return Math.min(1, Math.max(0, (db - FLOOR_DB) / SPAN_DB));
}

/** While the words are being worked out the bars pass one swell along, left to right: bar `at` (0 to 1) after `ms`. */
export function thinkingLevel(at: number, ms: number): number {
  const crest = ((ms / 1300) % 1) * 1.5 - 0.25;
  return 0.1 + 0.5 * Math.exp(-(((at - crest) / 0.13) ** 2));
}
