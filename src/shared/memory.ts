/**
 * Memory book wire rules shared by the server and its clients: relative path
 * shapes, bounds, and the book-directory resolution order (PI_MEMORY_DIR →
 * config.yml memory.dir → pi-book.json dir → <pi agent dir>/book). Pure: no
 * disk access here, so the server and tests agree on what a valid rel is.
 */
/** A chapter or appendix path relative to the book root, or the generated index. */
export const BOOK_REL =
  /^(?:(?:user|projects\/[a-z0-9-]+)\/[a-z0-9-]+\.md|(?:user|projects\/[a-z0-9-]+)\/appendix\/[a-z0-9-]+\.md|INDEX\.md)$/;
export const MAX_BOOK_REL = 200;
export const MAX_MEMORY_QUERY = 500;
export const MAX_MEMORY_FACT = 300;
export const MAX_MEMORY_SUMMARY = 200;
export const MAX_MEMORY_APPENDIX = 6000;
export const MAX_MEMORY_TITLE = 80;
export const MAX_MEMORY_CHAPTER_BYTES = 64 * 1024;
export const MAX_MEMORY_CHAPTERS = 100;
export const MAX_MEMORY_HITS = 100;
export const MAX_MEMORY_CHANGES = 20;
export const MAX_MEMORY_CHANGE_TEXT = 64 * 1024;

export type MemoryScope = "user" | "project";

/** What the last capture attempt did: saved notes or bullets, found nothing, skipped, or failed. Never holds a key. */
export interface MemoryCaptureLast {
  at: number;
  model: string;
  outcome: "saved" | "nothing" | "skipped" | "failed";
  notes: number;
  bullets: number;
  detail?: string;
}

/** Automatic capture's state, as GET /api/memory/status reports it (no key ever). */
export interface MemoryCaptureStatus {
  available: boolean;
  /** Why capture cannot run, one sentence; absent when available. */
  reason?: string;
  usedThisHour: number;
  last?: MemoryCaptureLast;
}

export interface MemoryStatus {
  enabled: boolean;
  /** The resolved book root, or "" while memory is off (nothing is created for it). */
  path: string;
  /** How many chapters under `path` were skipped for being over 64 KB (never cut, so undo stays exact). */
  oversized: number;
  chapters: number;
  notes: number;
  journalDigests: number;
  appendices: number;
  embeddings: { enabled: false; reason: string };
  recall: { enabled: boolean; budgetTokens: number; maxChars: number };
  capture: MemoryCaptureStatus;
  web: { enabled: boolean };
}

export interface MemoryChapterRow {
  rel: string;
  scope: MemoryScope;
  project?: string;
  chapter: string;
  title: string;
  summary: string;
  sections: string[];
  notes: number;
}

export interface MemoryAppendixRow {
  rel: string;
  scope: MemoryScope;
  project?: string;
  summary: string;
  date: string;
}

export interface MemoryHitRow {
  rel: string;
  section: string;
  text: string;
  score: number;
}

export interface MemoryList {
  chapters: MemoryChapterRow[];
  appendices: MemoryAppendixRow[];
  hits?: MemoryHitRow[];
}

export interface MemoryChapterText {
  rel: string;
  text: string;
  /** SHA-256 of the bytes on disk, so a later undo can tell whether the file moved on. */
  hash: string;
}

export interface MemoryChangeView {
  id: string;
  at: number;
  kind: "add" | "edit" | "delete" | "appendix-save" | "appendix-delete";
  rel: string;
  note: string;
  undone: boolean;
}

export interface MemoryNoteResult {
  ok: boolean;
  rel: string;
  note: string;
  changeId: string | null;
  undo: MemoryChangeView | null;
}

export interface MemoryUndoResult {
  ok: true;
  rel: string;
  text: string | null;
  state: MemoryChangeView;
}

/** Expand a leading `~/` the way the rest of the server expands home paths. */
export function expandHomePath(p: string, home: string): string {
  return p === "~" ? home : p.startsWith("~/") ? `${home.replace(/\/+$/, "")}/${p.slice(2)}` : p;
}
