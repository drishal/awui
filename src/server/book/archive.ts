/**
 * The archive tier over the memory book: pi's own past session JSONL files,
 * searched in place and never copied or rewritten. Port of pi-book's
 * archive.ts: sessions belong to a project when the session header's cwd maps
 * to the same project id; search is BM25 over bounded windows of consecutive
 * messages. Only the `memory` tool's `history` action reaches it, so it costs
 * no tokens until asked.
 */
import * as fs from "node:fs";
import * as path from "node:path";
import { projectId } from "./book.js";
import { tokenize } from "./search.js";

export interface ArchiveHit {
  file: string;
  date: string;
  score: number;
  text: string;
}

const WINDOW_CHARS = 1600;
const TOOL_CHARS = 400;
const TEXT_CHARS = 1200;
/** Parsed sessions kept between searches; the newest-used stay. A project's whole history parsed is tens of MB. */
const CACHED_FILES = 64;
/** A longer session is skipped: this runs inside a tool call, on the server's own thread. */
const MAX_FILE_BYTES = 16 * 1024 * 1024;
/** pi writes the session header first; it is a few hundred bytes. */
const HEADER_BYTES = 4096;

type Part = { type?: string; text?: string; name?: string };
type Entry = { type?: string; cwd?: string; timestamp?: string; message?: { role?: string; content?: string | Part[]; toolName?: string } };

interface Window {
  date: string;
  text: string;
  tokens: string[];
}

function textOf(content: string | Part[] | undefined): string {
  if (typeof content === "string") return content;
  if (!Array.isArray(content)) return "";
  return content
    .filter((p) => p?.type === "text" && p.text)
    .map((p) => p.text)
    .join("\n");
}

const clip = (s: string, n: number) => (s.length > n ? `${s.slice(0, n)} …` : s);

export class Archive {
  private ids = new Map<string, string>();
  private cache = new Map<string, { mtime: number; windows: Window[] }>();

  constructor(private readonly root: string) {}

  private idOf(cwd: string): string {
    let id = this.ids.get(cwd);
    if (id === undefined) {
      id = fs.existsSync(cwd) ? projectId(cwd) : "";
      this.ids.set(cwd, id);
    }
    return id;
  }

  /** The folder a session ran in, from its first line alone. */
  private cwdOf(file: string): string {
    let fd: number | undefined;
    try {
      fd = fs.openSync(file, "r");
      const head = Buffer.alloc(HEADER_BYTES);
      const line = head.toString("utf8", 0, fs.readSync(fd, head, 0, HEADER_BYTES, 0)).split("\n")[0] ?? "";
      const entry = JSON.parse(line) as Entry;
      return entry.type === "session" ? (entry.cwd ?? "") : "";
    } catch {
      return "";
    } finally {
      if (fd !== undefined) fs.closeSync(fd);
    }
  }

  private load(file: string): { windows: Window[] } | undefined {
    let stat: fs.Stats;
    try {
      stat = fs.statSync(file);
    } catch {
      return undefined;
    }
    const hit = this.cache.get(file);
    if (hit && hit.mtime === stat.mtimeMs) {
      this.cache.delete(file);
      this.cache.set(file, hit);
      return hit;
    }
    if (stat.size > MAX_FILE_BYTES) return undefined;
    let raw: string;
    try {
      raw = fs.readFileSync(file, "utf-8");
    } catch {
      return undefined;
    }
    const windows: Window[] = [];
    let buf: string[] = [];
    let size = 0;
    let date = "";
    const flush = () => {
      if (!buf.length) return;
      const text = buf.join("\n");
      windows.push({ date, text, tokens: tokenize(text) });
      buf = [];
      size = 0;
    };
    for (const line of raw.split("\n")) {
      if (!line) continue;
      let e: Entry;
      try {
        e = JSON.parse(line) as Entry;
      } catch {
        continue;
      }
      const m = e.message;
      if (!m) continue;
      let piece = "";
      if (m.role === "user") piece = `User: ${clip(textOf(m.content), TEXT_CHARS)}`;
      else if (m.role === "assistant") {
        const t = textOf(m.content).trim();
        const tools = Array.isArray(m.content) ? m.content.filter((p) => p?.type === "toolCall").map((p) => p.name) : [];
        piece = [t ? `Assistant: ${clip(t, TEXT_CHARS)}` : "", tools.length ? `[tools: ${tools.join(", ")}]` : ""].filter(Boolean).join("\n");
      } else if (m.role === "toolResult") {
        const t = textOf(m.content).trim();
        if (t) piece = `[${m.toolName ?? "tool"} → ${clip(t.replace(/\s+/g, " "), TOOL_CHARS)}]`;
      }
      if (!piece.trim()) continue;
      if (size + piece.length > WINDOW_CHARS) flush();
      if (!buf.length) date = (e.timestamp ?? "").slice(0, 10);
      buf.push(piece);
      size += piece.length + 1;
    }
    flush();
    const entry = { mtime: stat.mtimeMs, windows };
    this.cache.delete(file);
    this.cache.set(file, entry);
    for (const oldest of this.cache.keys()) {
      if (this.cache.size <= CACHED_FILES) break;
      this.cache.delete(oldest);
    }
    return entry;
  }

  /** Session files whose cwd is this project, newest first; `exclude` is a session id, which pi puts in the file's name. */
  files(project: string, exclude?: string): string[] {
    const out: Array<{ file: string; name: string }> = [];
    let dirs: string[] = [];
    try {
      dirs = fs.readdirSync(this.root);
    } catch {
      return [];
    }
    for (const d of dirs) {
      const dir = path.join(this.root, d);
      let names: string[] = [];
      try {
        names = fs.readdirSync(dir).filter((n) => n.endsWith(".jsonl"));
      } catch {
        continue;
      }
      if (!names.length) continue;
      // One header read decides the whole directory: pi keeps one directory per cwd.
      const cwd = this.cwdOf(path.join(dir, names[0] as string));
      if (!cwd || this.idOf(cwd) !== project) continue;
      for (const n of names) {
        if (!exclude || !n.includes(exclude)) out.push({ file: path.join(dir, n), name: n });
      }
    }
    return out.sort((a, b) => (a.name < b.name ? 1 : -1)).map((o) => o.file);
  }

  search(query: string, project: string, k: number, exclude?: string, deadline = Number.POSITIVE_INFINITY): ArchiveHit[] {
    const q = [...new Set(tokenize(query))];
    if (!q.length) return [];
    const all: Array<{ file: string; w: Window }> = [];
    for (const file of this.files(project, exclude)) {
      if (Date.now() > deadline) break;
      const s = this.load(file);
      if (s) for (const w of s.windows) all.push({ file, w });
    }
    if (!all.length) return [];
    const avg = all.reduce((a, x) => a + x.w.tokens.length, 0) / all.length || 1;
    const df = new Map<string, number>();
    for (const x of all) for (const t of new Set(x.w.tokens)) if (q.includes(t)) df.set(t, (df.get(t) ?? 0) + 1);
    const N = all.length;
    const scored: ArchiveHit[] = [];
    for (const x of all) {
      const tf = new Map<string, number>();
      for (const t of x.w.tokens) if (df.has(t)) tf.set(t, (tf.get(t) ?? 0) + 1);
      let score = 0;
      for (const [t, f] of tf) {
        const n = df.get(t) ?? 0;
        const idf = Math.log(1 + (N - n + 0.5) / (n + 0.5));
        score += idf * ((f * 2.2) / (f + 1.2 * (0.25 + (0.75 * x.w.tokens.length) / avg)));
      }
      if (score > 0) scored.push({ file: path.basename(x.file), date: x.w.date, score, text: x.w.text });
    }
    return scored.sort((a, b) => b.score - a.score).slice(0, k);
  }
}
