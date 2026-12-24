// Attribution's server half: the lines a chat's own edits wrote are the transcript's
// business (shared/review.ts), but whether those lines are still in the file is the
// working tree's. This reads each edited file as it is now — the same confinement and
// 512 KB bound as the file viewer — and hands back the hashes of its lines, so a line
// the agent wrote that is no longer there can say so. The review panel asks on every
// edit and on every remount, so each file's hashes are kept by its (mtime, size) and
// a whole answer is kept by its edit signature and those stamps.
import { promises as fs } from "node:fs";
import path from "node:path";
import type { Chat } from "./chats/chat.js";
import { viewFile } from "./file-view.js";
import { MAX_ATTRIBUTION_FILES, MAX_ATTRIBUTION_LINES, type AttributionSnapshot } from "../shared/protocol.js";
import { hashLine } from "../shared/review.js";

const EDITS = new Set(["edit", "write"]);

/** The paths a chat's edits touched, in the order they were first touched, bounded and project-relative. */
function editedPaths(chat: Chat): string[] {
  const base = chat.workspace.path.endsWith("/") ? chat.workspace.path : `${chat.workspace.path}/`;
  const paths: string[] = [];
  const seen = new Set<string>();
  for (const item of chat.snapshot().items) {
    if (item.kind !== "tool" || !EDITS.has(item.category) || !item.diff) continue;
    const path = item.paths[0];
    if (!path) continue;
    const relative = path.startsWith(base) ? path.slice(base.length) : path;
    if (!relative.startsWith("/") && !seen.has(relative)) {
      seen.add(relative);
      paths.push(relative);
    }
  }
  return paths;
}

/** One file's answer: its hashes, or `null` when the file is not one the project lists or holds text. */
interface FileEntry {
  mtimeMs: number;
  size: number;
  result: { path: string; hashes: string[]; truncated: boolean } | null;
}

const MAX_CACHED_FILES = 1_000;
/** Per `(project root, relative path)`: the file's last read, valid while its mtime and size hold. */
const fileCache = new Map<string, FileEntry>();

/** Per chat: the last answer, valid while its paths and every file's stamp hold. */
interface SnapshotEntry {
  paths: string;
  stamps: string;
  snapshot: AttributionSnapshot;
}
const snapshotCache = new WeakMap<Chat, SnapshotEntry>();

async function stampOf(root: string, rel: string): Promise<{ stamp: string; mtimeMs: number; size: number } | null> {
  const stat = await fs.stat(path.resolve(root, rel)).catch(() => null);
  if (!stat) return null;
  return { stamp: `${stat.mtimeMs}:${stat.size}`, mtimeMs: stat.mtimeMs, size: stat.size };
}

async function hashesOf(root: string, rel: string, stamp: { mtimeMs: number; size: number }): Promise<FileEntry> {
  const key = `${root}\0${rel}`;
  const hit = fileCache.get(key);
  if (hit && hit.mtimeMs === stamp.mtimeMs && hit.size === stamp.size) return hit;
  const view = await viewFile(root, rel).catch(() => null);
  let result: FileEntry["result"] = null;
  if (view && view.text !== null) {
    // A file's last newline ends its last line; it does not start an empty one.
    const lines = view.text.split("\n");
    if (lines[lines.length - 1] === "") lines.pop();
    const kept = lines.slice(0, MAX_ATTRIBUTION_LINES);
    result = { path: view.path, hashes: kept.map(hashLine), truncated: view.truncated || kept.length < lines.length };
  }
  const entry: FileEntry = { mtimeMs: stamp.mtimeMs, size: stamp.size, result };
  // A file that could not be read is asked for again: `git add` can list it without touching it.
  if (result) {
    if (fileCache.size >= MAX_CACHED_FILES) fileCache.delete(fileCache.keys().next().value as string);
    fileCache.set(key, entry);
  }
  return entry;
}

/**
 * Each edited file's present lines as hashes, bounded by count and by lines: what the
 * gutter compares the agent's lines against. A file the project does not list (a
 * gitignored build output, one the agent never created here) is skipped rather than
 * read, and nothing about it flips.
 */
export async function attributionSnapshot(chat: Chat): Promise<AttributionSnapshot> {
  const root = chat.workspace.path;
  const paths = editedPaths(chat);
  const stamps = await Promise.all(paths.map((rel) => stampOf(root, rel)));
  const signature = paths.join("\0");
  const stampKey = stamps.map((stamp) => stamp?.stamp ?? "missing").join("\0");
  const cached = snapshotCache.get(chat);
  if (cached && cached.paths === signature && cached.stamps === stampKey) return cached.snapshot;
  const out: AttributionSnapshot["paths"] = [];
  let skipped = 0;
  for (let i = 0; i < paths.length; i++) {
    if (out.length >= MAX_ATTRIBUTION_FILES) {
      skipped += 1;
      continue;
    }
    const rel = paths[i] as string;
    const stamp = stamps[i];
    const entry = stamp ? await hashesOf(root, rel, stamp) : await hashesOf(root, rel, { mtimeMs: -1, size: -1 });
    if (!entry.result) {
      skipped += 1;
      continue;
    }
    out.push(entry.result);
  }
  const snapshot: AttributionSnapshot = { paths: out, skipped };
  if (skipped === 0) snapshotCache.set(chat, { paths: signature, stamps: stampKey, snapshot });
  return snapshot;
}
