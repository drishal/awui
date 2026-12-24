// Dictation audio stays in memory. The only egress is the selected, server-configured provider.
import { execFile } from "node:child_process";
import { accessSync, constants, statSync } from "node:fs";
import path from "node:path";
import { ChatError } from "./chats/chat.js";
import type { VoiceConfig } from "./config.js";
import {
  VOICE_MAX_BYTES, VOICE_MAX_SECONDS, VOICE_MIME_TYPES, transcribeVoiceQuerySchema,
  type TranscribeVoiceQuery, type VoiceTranscript,
} from "../shared/protocol.js";

const AUDIO_FORMATS = {
  "audio/webm": ["webm", "matroska"],
  "audio/ogg": ["ogg", "ogg"],
  "audio/wav": ["wav", "wav"],
  "audio/mp4": ["mp4", "mov"],
  "audio/mpeg": ["mp3", "mp3"],
} as const;

function executable(name: string): string | undefined {
  const file = process.platform === "win32" ? `${name}.exe` : name;
  for (const dir of (process.env.PATH ?? "").split(path.delimiter).filter(Boolean)) {
    const candidate = path.resolve(dir, file);
    try {
      if (!statSync(candidate).isFile()) continue;
      accessSync(candidate, constants.X_OK);
      return candidate;
    } catch { /* Try the next PATH entry. */ }
  }
}

function localCommands(config: VoiceConfig) {
  if (config.provider !== "whisper-cli" || !path.isAbsolute(config.whisperModel)) return null;
  const whisper = executable("whisper-cli");
  const ffmpeg = executable("ffmpeg");
  return whisper && ffmpeg ? { whisper, ffmpeg } : null;
}

export function voiceModeOf(config: VoiceConfig) {
  return (config.provider === "openai-compatible" && config.endpoint && config.model) || localCommands(config)
    ? config.shortcutMode : undefined;
}

const SPEAK_TYPES = ["audio/mpeg", "audio/wav", "audio/x-wav", "audio/ogg", "audio/aac"] as const;
const SPEAK_MAX_BYTES = 16 * 1024 * 1024;

export function speaks(config: VoiceConfig): boolean {
  return config.provider === "openai-compatible" && Boolean(config.endpoint) && Boolean(config.speakModel);
}

export function voiceQuery(query: Record<string, unknown>, contentType?: string): TranscribeVoiceQuery {
  const mime = contentType?.split(";", 1)[0]?.trim().toLowerCase();
  if (!VOICE_MIME_TYPES.some((allowed) => allowed === mime && allowed === query.mime)) {
    throw new ChatError(415, "unsupported_audio", "Unsupported audio type");
  }
  if (typeof query.durationMs === "string" && /^\d+$/.test(query.durationMs) && Number(query.durationMs) > VOICE_MAX_SECONDS * 1000) {
    throw new ChatError(422, "recording_too_long", "Recordings can be up to 5 minutes");
  }
  return transcribeVoiceQuerySchema.parse(query);
}

function failed(message = "The transcription provider could not transcribe the recording") {
  return new ChatError(502, "voice_failed", message);
}

/** Reads at most `limit` bytes from a response body, cancelling the stream on overflow or error. */
async function readBounded(response: Response, limit: number, onOverflow: () => ChatError): Promise<Buffer> {
  if (!response.body) throw onOverflow();
  const reader = response.body.getReader();
  const chunks: Uint8Array[] = [];
  let size = 0;
  try {
    for (;;) {
      const { value, done } = await reader.read();
      if (done) break;
      size += value.byteLength;
      if (size > limit) throw onOverflow();
      chunks.push(value);
    }
  } finally {
    await reader.cancel();
  }
  return Buffer.concat(chunks);
}

async function openAiTranscript(config: VoiceConfig, audio: Buffer, query: TranscribeVoiceQuery, signal: AbortSignal): Promise<string> {
  const form = new FormData();
  form.set("file", new Blob([new Uint8Array(audio)], { type: query.mime }), `recording.${AUDIO_FORMATS[query.mime][0]}`);
  form.set("model", config.model);
  form.set("response_format", "json");
  const language = query.language ?? config.language;
  if (language !== "auto") form.set("language", language);
  const endpoint = config.endpoint.replace(/\/+$/, "") + "/audio/transcriptions";
  const response = await fetch(endpoint, {
    method: "POST", body: form, redirect: "error",
    headers: config.apiKey ? { authorization: `Bearer ${config.apiKey}` } : {},
    signal: AbortSignal.any([signal, AbortSignal.timeout(45_000)]),
  });
  if (!response.ok) {
    await response.body?.cancel();
    throw failed("The transcription provider rejected the recording");
  }
  const body = (await readBounded(response, 256 * 1024, () => failed())).toString("utf8");
  const result: unknown = JSON.parse(body);
  if (!result || typeof result !== "object" || !("text" in result) || typeof result.text !== "string") throw failed();
  return result.text;
}

function audioCommand(command: string, args: string[], audio: Buffer, maxBuffer: number, signal: AbortSignal): Promise<Buffer> {
  return new Promise((resolve, reject) => {
    const child = execFile(command, args, { encoding: "buffer", maxBuffer, signal, killSignal: "SIGKILL", windowsHide: true },
      (error, stdout) => error ? reject(failed()) : resolve(stdout));
    child.stdin?.on("error", () => { /* An exited child can close its input before the write completes. */ });
    child.stdin?.end(audio);
  });
}

/** Whisper reads the reported frame count before decoding, so stdin needs a sized WAV header. */
function wavForWhisper(pcm: Buffer): Buffer {
  if (pcm.length === 0 || pcm.length % 2 !== 0) throw failed();
  const header = Buffer.alloc(44);
  header.write("RIFF", 0);
  header.writeUInt32LE(36 + pcm.length, 4);
  header.write("WAVEfmt ", 8);
  header.writeUInt32LE(16, 16);
  header.writeUInt16LE(1, 20); // PCM
  header.writeUInt16LE(1, 22); // Mono
  header.writeUInt32LE(16_000, 24);
  header.writeUInt32LE(32_000, 28);
  header.writeUInt16LE(2, 32);
  header.writeUInt16LE(16, 34);
  header.write("data", 36);
  header.writeUInt32LE(pcm.length, 40);
  return Buffer.concat([header, pcm]);
}

export async function transcribeVoice(config: VoiceConfig, audio: Buffer, query: TranscribeVoiceQuery, signal: AbortSignal): Promise<VoiceTranscript> {
  if (audio.length > VOICE_MAX_BYTES) throw new ChatError(413, "audio_too_large", "Recordings can be up to 12 MB");
  if (audio.length === 0) throw new ChatError(400, "empty_audio", "The recording is empty");
  const commands = localCommands(config);
  try {
    let result: VoiceTranscript | undefined;
    if (config.provider === "openai-compatible" && config.endpoint && config.model) {
      result = { text: await openAiTranscript(config, audio, query, signal), provider: config.provider };
    } else if (commands) {
      const localSignal = AbortSignal.any([signal, AbortSignal.timeout(120_000)]);
      // Force a single audio demuxer and permit only stdin/stdout. No playlists, local files or network.
      const pcm = await audioCommand(commands.ffmpeg, [
        "-nostdin", "-hide_banner", "-loglevel", "error", "-protocol_whitelist", "pipe",
        "-f", AUDIO_FORMATS[query.mime][1], "-i", "pipe:0", "-map", "0:a:0",
        "-t", String(VOICE_MAX_SECONDS), "-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le", "-f", "s16le", "pipe:1",
      ], audio, 32_000 * VOICE_MAX_SECONDS, localSignal);
      const language = (query.language ?? config.language).split("-")[0]!;
      const transcript = await audioCommand(commands.whisper, [
        "-m", config.whisperModel, "-f", "-", "-l", language, "-nt", "-np",
      ], wavForWhisper(pcm), 256 * 1024, localSignal);
      result = { text: transcript.toString("utf8"), provider: "whisper-cli" };
    }
    if (result) {
      const text = config.apiKey && result.provider === "openai-compatible"
        ? result.text.replaceAll(config.apiKey, "[redacted]") : result.text;
      const trimmed = Array.from(text.trim());
      result.text = trimmed.length > 20_000 ? trimmed.slice(0, 19_999).join("") + "…" : trimmed.join("");
      return result;
    }
  } catch (error) {
    // Never expose or log a provider body, executable output, URL, or credential.
    throw error instanceof ChatError ? error : failed();
  }
  throw new ChatError(409, "voice_not_configured", "Configure a transcription provider in Settings → Voice");
}

export async function speak(config: VoiceConfig, text: string, signal: AbortSignal, format: "mp3" | "wav" = "mp3"): Promise<{ audio: Buffer; type: string }> {
  if (!speaks(config)) throw new ChatError(409, "voice_off", "Reading aloud is not set up");
  const endpoint = config.endpoint.replace(/\/+$/, "") + "/audio/speech";
  try {
    const response = await fetch(endpoint, {
      method: "POST", redirect: "error",
      headers: {
        "content-type": "application/json",
        ...(config.apiKey ? { authorization: `Bearer ${config.apiKey}` } : {}),
      },
      body: JSON.stringify({ model: config.speakModel, voice: config.speakVoice, input: text, response_format: format }),
      signal: AbortSignal.any([signal, AbortSignal.timeout(60_000)]),
    });
    const rawType = (response.headers.get("content-type") ?? "").trim().toLowerCase();
    if (!response.ok || !SPEAK_TYPES.some((allowed) => rawType.startsWith(allowed))) {
      await response.body?.cancel();
      throw failed("The speech provider could not read this aloud");
    }
    const audio = await readBounded(response, SPEAK_MAX_BYTES, () => failed("The speech provider could not read this aloud"));
    return { audio, type: rawType.split(";", 1)[0]!.trim() };
  } catch (error) {
    // Never expose or log a provider body, URL, or credential.
    throw error instanceof ChatError ? error : failed("The speech provider could not read this aloud");
  }
}
