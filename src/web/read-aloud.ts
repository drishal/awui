// Read aloud: the answer's Markdown becomes speakable text, split into endpoint-sized chunks,
// and one module-level player streams them through a single HTMLAudioElement with blob: URLs.
// The pure text rules sit first so the endpoint receives words, not Markdown syntax; the
// player sits last so every caller (the answer row, a composer send, a chat switch) stops one
// reading rather than keeping one per element. Nothing is cached, logged, or kept after playing.
import { useSyncExternalStore } from "react";
import { VOICE_SPEAK_MAX_CHARS } from "../shared/protocol.js";

/** A reply's Markdown as the words a speech voice should read. */
export function speechText(markdown: string): string {
  const lines = markdown.replace(/\r\n?/g, "\n").split("\n");
  const out: string[] = [];
  let fenced = false;
  let table = false;
  const flushTable = () => {
    if (table) out.push("");
    table = false;
  };
  for (const line of lines) {
    if (/^\s*(?:```|~~~)/.test(line)) {
      fenced = !fenced;
      flushTable();
      if (fenced) out.push("code block");
      continue;
    }
    if (fenced) continue;
    if (/^\s*\|/.test(line)) {
      // The separator row (| --- | :---: |) carries no words; each body cell stays a spoken phrase.
      if (/^\s*\|?[\s:|-]+\|?\s*$/.test(line)) continue;
      table = true;
      out.push(line.replace(/^\s*\|/, "").replace(/\|\s*$/, "").split("|").map((cell) => cell.trim()).filter(Boolean).join(", "));
      continue;
    }
    flushTable();
    out.push(line);
  }
  flushTable();
  let text = out.join("\n");
  // Images say their alt text (or nothing when the alt is empty); links keep only their words.
  text = text.replace(/!\[([^\]]*)\]\([^)]*\)/g, "$1");
  text = text.replace(/\[([^\]]+)\]\([^)]*\)/g, "$1");
  text = text.replace(/\[([^\]]+)\]\[[^\]]*\]/g, "$1");
  text = text.replace(/^ {0,3}#{1,6}\s+/gm, "");
  text = text.replace(/^ {0,3}>\s?/gm, "");
  text = text.replace(/^ {0,3}(?:[-*+]|\d+[.)])\s+/gm, "");
  text = text.replace(/^ {0,3}(?:[-*_]\s*){3,}$/gm, "");
  text = text.replace(/`([^`]*)`/g, "$1");
  text = text.replace(/(\*\*|__)(.*?)\1/g, "$2");
  text = text.replace(/(?<![\w*])\*(?!\s)([^*\n]+?)\*(?![\w*])/g, "$1");
  text = text.replace(/(?<![\w_])_(?!\s)([^_\n]+?)_(?![\w_])/g, "$1");
  text = text.replace(/~~(.*?)~~/g, "$1");
  text = text.replace(/<[^>\n]+>/g, "");
  return text.replace(/[ \t]+/g, " ").replace(/\n{3,}/g, "\n\n").trim();
}

/** Splits text at paragraph and sentence ends into pieces of at most `max` characters. */
export function speechChunks(text: string, max = VOICE_SPEAK_MAX_CHARS): string[] {
  const chunks: string[] = [];
  const addWords = (paragraph: string) => {
    let current = "";
    const flush = () => {
      if (current) chunks.push(current);
      current = "";
    };
    for (const word of paragraph.split(/\s+/).filter(Boolean)) {
      // One word longer than the limit can only be cut inside it; a sentence rule cannot help there.
      if (word.length > max) {
        flush();
        for (let i = 0; i < word.length; i += max) chunks.push(word.slice(i, i + max));
        continue;
      }
      const next = current ? `${current} ${word}` : word;
      if (next.length > max) {
        flush();
        current = word;
      } else current = next;
    }
    flush();
  };
  for (const paragraph of text.split(/\n{2,}/)) {
    // Line ends stay: a voice pauses there, so list items do not run into one sentence.
    const trimmed = paragraph.trim();
    if (!trimmed) continue;
    if (trimmed.length <= max) {
      chunks.push(trimmed);
      continue;
    }
    const sentences = trimmed.match(/[^.!?…]+[.!?…]+(?:\s+|$)|[^.!?…]+$/g) ?? [trimmed];
    let piece = "";
    const flush = () => {
      if (piece.trim()) addWords(piece.trim());
      piece = "";
    };
    for (const sentence of sentences) {
      const s = sentence.trim();
      if (!s) continue;
      if (s.length > max) {
        flush();
        addWords(s);
      } else if (!piece) piece = s;
      else if (piece.length + 1 + s.length > max) {
        flush();
        piece = s;
      } else piece += ` ${s}`;
    }
    flush();
  }
  return chunks;
}

interface Reading {
  id: string;
  /** The chunk's index, for the tests and the aria state; the audio is what the person hears. */
  chunk: number;
  chunks: number;
}

let reading: Reading | null = null;
let audio: HTMLAudioElement | null = null;
let objectUrl: string | null = null;
let inflight: AbortController | null = null;
let generation = 0;
let reportFailure: ((message: string) => void) | null = null;
const listeners = new Set<() => void>();

function emit() {
  for (const listener of listeners) listener();
}

function setReading(next: Reading | null) {
  reading = next;
  emit();
}

/** The app's toast hook: one failure text for a refused or broken speech response. */
export function setReadAloudFailure(reporter: ((message: string) => void) | null): void {
  reportFailure = reporter;
}

async function fetchChunk(text: string, signal: AbortSignal): Promise<{ bytes: ArrayBuffer; type: string }> {
  const response = await fetch("/api/voice/speak", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ text }),
    signal,
  });
  if (!response.ok) {
    const body: unknown = await response.json().catch(() => null);
    const message = body && typeof body === "object" && "error" in body && typeof body.error === "string" ? body.error : `Reading aloud failed (${response.status})`;
    throw new Error(message);
  }
  return { bytes: await response.arrayBuffer(), type: response.headers.get("content-type") || "audio/mpeg" };
}

function playBlob(bytes: ArrayBuffer, type: string, signal: AbortSignal): Promise<void> {
  return new Promise((resolve, reject) => {
    if (signal.aborted) return resolve();
    const element = audio ?? (audio = new Audio());
    if (objectUrl) URL.revokeObjectURL(objectUrl);
    objectUrl = URL.createObjectURL(new Blob([bytes], { type }));
    const done = () => {
      element.onended = null;
      element.onerror = null;
      signal.removeEventListener("abort", onAbort);
      resolve();
    };
    const onAbort = () => {
      element.pause();
      done();
    };
    element.onended = done;
    element.onerror = () => {
      element.onerror = null;
      signal.removeEventListener("abort", onAbort);
      reject(new Error("The browser could not play the reading"));
    };
    signal.addEventListener("abort", onAbort, { once: true });
    element.src = objectUrl;
    void element.play().catch((error: unknown) => {
      if (signal.aborted) return resolve();
      reject(error instanceof Error ? error : new Error("The browser could not play the reading"));
    });
  });
}

/** Starts reading one reply aloud, replacing any reply already being read. */
export function readAloud(id: string, markdown: string): void {
  const chunks = speechChunks(speechText(markdown));
  if (chunks.length === 0) return;
  // Safari lets an element play later only if it was loaded inside the press; the first piece arrives after it.
  audio ??= new Audio();
  stopReading();
  const mine = ++generation;
  const controller = new AbortController();
  inflight = controller;
  setReading({ id, chunk: 0, chunks: chunks.length });
  void (async () => {
    try {
      let next = fetchChunk(chunks[0]!, controller.signal);
      for (let i = 0; i < chunks.length; i++) {
        const current = next;
        if (i + 1 < chunks.length) {
          next = fetchChunk(chunks[i + 1]!, controller.signal);
          // It may fail or be stopped while this piece still plays; awaiting it later reports that.
          next.catch(() => {});
        }
        const { bytes, type } = await current;
        if (mine !== generation) return;
        await playBlob(bytes, type, controller.signal);
        if (mine !== generation) return;
        if (i + 1 < chunks.length) setReading({ id, chunk: i + 1, chunks: chunks.length });
      }
      if (mine === generation) stopReading();
    } catch (error) {
      if (mine !== generation || controller.signal.aborted) return;
      stopReading();
      reportFailure?.(error instanceof Error ? error.message : "Reading aloud failed");
    }
  })();
}

/** Stops the reading (if any) and revokes the blob URL it was playing from. */
export function stopReading(): void {
  generation++;
  inflight?.abort();
  inflight = null;
  if (audio) {
    audio.pause();
    audio.removeAttribute("src");
    audio.load();
  }
  if (objectUrl) URL.revokeObjectURL(objectUrl);
  objectUrl = null;
  if (reading) setReading(null);
}

/** Toggles one reply: pressing the reading reply's button stops it, any other reply starts. */
export function toggleReading(id: string, markdown: string): void {
  if (reading?.id === id) stopReading();
  else readAloud(id, markdown);
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** The id of the reply being read, or null: drives the button's name and pressed state. */
export function useReading(): string | null {
  return useSyncExternalStore(subscribe, () => reading?.id ?? null, () => null);
}

let speakAvailable = false;

/** Whether this page may offer Read aloud (the server reports voiceSpeak and the session has chat.write). */
export function setSpeakAvailable(available: boolean): void {
  if (speakAvailable === available) return;
  speakAvailable = available;
  if (!available) stopReading();
  emit();
}

export function useSpeakAvailable(): boolean {
  return useSyncExternalStore(subscribe, () => speakAvailable, () => false);
}
