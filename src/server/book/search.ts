/**
 * Keyword search over the memory book, ported from pi-book's search.ts. Phase 1
 * carries BM25 only: chunking, bullet units, tokenization and ranking. Embeddings
 * and reciprocal-rank fusion are a later phase; the status route says they are
 * off so no caller waits on a vector cache that does not exist yet.
 */
import type { Section } from "./book.js";
import { looksSecret } from "./privacy.js";

export interface Chunk {
  /** Section id plus the chunk's ordinal within it. */
  key: string;
  section: Section;
  text: string;
  /** Bullet units only: the bullet's position among the section's bullets. */
  line?: number;
}

export interface Hit {
  chunk: Chunk;
  score: number;
  /** Rank on this side (1-based), for debugging; absent = not in this list. */
  bm25?: number;
}

const CHUNK_CHARS = 1400;
const RRF_K = 60;

export function chunkSections(sections: Section[]): Chunk[] {
  const out: Chunk[] = [];
  for (const s of sections) {
    const [head, ...lines] = s.text.split("\n");
    let buf: string[] = [];
    let size = (head ?? "").length;
    let n = 0;
    const flush = () => {
      if (!buf.length) return;
      out.push({ key: `${s.id}~${n++}`, section: s, text: [head, ...buf].join("\n") });
      buf = [];
      size = (head ?? "").length;
    };
    for (const line of lines) {
      if (!line.trim()) continue;
      const piece = line.length > CHUNK_CHARS ? `${line.slice(0, CHUNK_CHARS)}…` : line;
      if (size + piece.length + 1 > CHUNK_CHARS) flush();
      buf.push(piece);
      size += piece.length + 1;
    }
    flush();
  }
  return out;
}

/**
 * One unit per bullet, each carrying its heading ("## Editor\n- … Uses Neovim")
 * so a fact is scored with its topic but can be returned on its own.
 */
export function bulletUnits(sections: Section[]): Chunk[] {
  const out: Chunk[] = [];
  for (const s of sections) {
    const [head, ...rest] = s.text.split("\n");
    const lines = rest.filter((l) => l.trim());
    lines.forEach((line, i) => {
      const piece = line.length > CHUNK_CHARS ? `${line.slice(0, CHUNK_CHARS)}…` : line;
      out.push({ key: `${s.id}~b${i}`, section: s, text: `${head}\n${piece}`, line: i });
    });
  }
  return out;
}

/** The section's bullets, in order — what budgeted reads pick lines from. */
export function sectionLines(s: Section): string[] {
  return s.text.split("\n").slice(1).filter((l) => l.trim());
}

const STOP = new Set(
  "a an and are as at be but by for from has have i if in is it its me my of on or our so that the their them then there these they this to was we were what when where which who why will with you your do does did how can not no".split(
    " ",
  ),
);

/** Light suffix stripping so "commits", "committed" and "committing" meet "commit". */
export function stem(t: string): string {
  if (t.length <= 4 || /\d/.test(t)) return t;
  if (t.endsWith("ies")) return `${t.slice(0, -3)}y`;
  if (t.endsWith("sses")) return t.slice(0, -2);
  if (t.endsWith("ing") && t.length > 6) return t.slice(0, -3).replace(/(.)\1$/, "$1");
  if (t.endsWith("ed") && t.length > 5) return t.slice(0, -2).replace(/(.)\1$/, "$1");
  if (t.endsWith("s") && !/(ss|us|is)$/.test(t)) return t.slice(0, -1);
  return t;
}

export function tokenize(text: string): string[] {
  return text
    .toLowerCase()
    .replace(/\d{4}-\d{2}-\d{2} · /g, " ")
    .split(/[^\p{L}\p{N}_.+#-]+/u)
    .map((t) => t.replace(/^[.\-+#]+|[.\-+#]+$/g, ""))
    .filter((t) => t.length > 1 && !STOP.has(t))
    .map(stem);
}

export function bm25Rank(chunks: Chunk[], query: string, k1 = 1.2, b = 0.75): Array<{ i: number; score: number }> {
  const q = [...new Set(tokenize(query))];
  if (!q.length || !chunks.length) return [];
  const docs = chunks.map((c) => tokenize(c.text));
  const avg = docs.reduce((a, d) => a + d.length, 0) / docs.length || 1;
  const df = new Map<string, number>();
  for (const d of docs) for (const t of new Set(d)) df.set(t, (df.get(t) ?? 0) + 1);
  const N = docs.length;
  const scored: Array<{ i: number; score: number }> = [];
  docs.forEach((d, i) => {
    const tf = new Map<string, number>();
    for (const t of d) tf.set(t, (tf.get(t) ?? 0) + 1);
    let score = 0;
    for (const t of q) {
      const f = tf.get(t);
      if (!f) continue;
      const n = df.get(t) ?? 0;
      const idf = Math.log(1 + (N - n + 0.5) / (n + 0.5));
      score += idf * ((f * (k1 + 1)) / (f + k1 * (1 - b + (b * d.length) / avg)));
    }
    if (score > 0) scored.push({ i, score });
  });
  return scored.sort((a, b2) => b2.score - a.score);
}

/** BM25-only index over chunks: skips secret-shaped queries and chunks, as pi-book does. */
export class KeywordIndex {
  search(chunks: Chunk[], query: string, k: number): { hits: Hit[]; mode: "keyword"; error?: string } {
    if (looksSecret(query)) return { hits: [], mode: "keyword", error: "sensitive query skipped" };
    const visible = chunks.filter((c) => !looksSecret(c.text));
    const lexical = bm25Rank(visible, query);
    const depth = Math.max(k * 4, 40);
    const hits: Hit[] = lexical.slice(0, depth).map((r, rank) => ({
      chunk: visible[r.i] as Chunk,
      score: 1 / (RRF_K + rank + 1),
      bm25: rank + 1,
    }));
    return { hits: hits.slice(0, k), mode: "keyword" };
  }
}
