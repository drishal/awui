/**
 * Recall and budgeted reads over the memory book, ported from pi-book's
 * memory.ts (keywords only in this phase: BM25 via search.ts). One recall
 * function builds the hidden `<memory>…</memory>` block for a prompt; the
 * memory tool's search shares the same budgeted bullet read so the two never
 * disagree on which note is relevant. Appends answer by summary only.
 */
import type { Book, Appendix, Section } from "./book.js";
import { bulletUnits, chunkSections, KeywordIndex, sectionLines, type Hit } from "./search.js";
import { looksSecret } from "./privacy.js";
import { MEMORY_BEGIN, MEMORY_END } from "../envelope.js";

export interface ReadOptions {
  budgetTokens: number;
  unit?: "bullet" | "section";
  skip?: Set<string>;
  neighbors?: number;
}

export interface ReadGroup {
  section: Section;
  lines: string[];
}

export interface ReadResult {
  groups: ReadGroup[];
  tokens: number;
  mode: "keyword";
  error?: string;
}

const MAX_UNITS = 400;

/** Rank bullet (or section) units and pack the best ones into a token budget, keeping each note's heading. */
export function readUnits(book: Book, query: string, projects: string[] | undefined, opts: ReadOptions, index = new KeywordIndex()): ReadResult {
  const sections = book
    .chapters(projects)
    .flatMap((c) => c.sections)
    .filter((s) => !opts.skip?.has(s.id));
  const bullet = (opts.unit ?? "bullet") === "bullet";
  const units = bullet ? bulletUnits(sections) : chunkSections(sections);
  const { hits, mode, error } = index.search(units, query, Math.min(units.length, MAX_UNITS));
  const keep: Hit[] = hits.filter((h) => !opts.skip?.has(h.chunk.section.id));
  const budget = opts.budgetTokens * 4;
  const groups = new Map<string, { section: Section; picked: Set<number>; all: string[] }>();
  let used = 0;
  for (const h of keep) {
    const id = h.chunk.section.id;
    const g = groups.get(id);
    const all = g?.all ?? (bullet ? sectionLines(h.chunk.section) : []);
    let add: Array<{ i: number; text: string }>;
    if (bullet) {
      const n = opts.neighbors ?? 0;
      const i = h.chunk.line ?? 0;
      add = [];
      for (let j = Math.max(0, i - n); j <= Math.min(all.length - 1, i + n); j++) {
        const text = all[j];
        if (text !== undefined && !g?.picked.has(j)) add.push({ i: j, text });
      }
    } else {
      add = [{ i: g ? g.picked.size : 0, text: h.chunk.text.split("\n").slice(1).join("\n") }];
    }
    if (!add.length) continue;
    const head = g ? 0 : h.chunk.section.rel.length + h.chunk.section.heading.length + 8;
    const cost = head + add.reduce((a, x) => a + x.text.length + 1, 0);
    if (used + cost > budget) continue;
    let group = g;
    if (!group) {
      group = { section: h.chunk.section, picked: new Set(), all };
      groups.set(id, group);
    }
    for (const x of add) {
      group.picked.add(x.i);
      if (!bullet) group.all[x.i] = x.text;
    }
    used += cost;
    if (budget - used < 40) break;
  }
  const out: ReadGroup[] = [...groups.values()].map((g) => ({
    section: g.section,
    lines: [...g.picked].sort((a, b) => a - b).map((i) => g.all[i] ?? ""),
  }));
  return { groups: out, tokens: Math.round(used / 4), mode, ...(error ? { error } : {}) };
}

export function appendixUnits(appendices: Appendix[]) {
  return chunkSections(
    appendices.map((a) => ({
      id: a.rel,
      rel: a.rel,
      chapter: "appendix",
      scope: a.scope,
      ...(a.project ? { project: a.project } : {}),
      heading: a.summary,
      text: `## ${a.summary}\n${a.title}\n${a.body}`,
    })),
  );
}

/** Appendices matching a query, best first, one entry per appendix (summaries only). */
export function findAppendices(book: Book, query: string, projects: string[] | undefined, k: number, index = new KeywordIndex()): Appendix[] {
  const all = book.appendices(projects);
  if (!all.length) return [];
  const chunks = appendixUnits(all);
  const { hits } = index.search(chunks, query, chunks.length);
  const out: Appendix[] = [];
  for (const h of hits) {
    const a = all.find((x) => x.rel === h.chunk.section.rel);
    if (a && !out.includes(a)) out.push(a);
    if (out.length >= k) break;
  }
  return out;
}

/** Recall shows at most this many lines of each recent digest. */
const DIGEST_LINES = 5;
const RECALL_APPENDICES = 2;

function digestRank(b: string): number {
  const k = /^(Open|Next|Decided|Failed|Tried|Done):/i.exec(b)?.[1]?.toLowerCase();
  return k ? ["open", "next", "decided", "failed", "tried", "done"].indexOf(k) : 6;
}

export interface RecallOptions {
  sid?: string;
  budgetTokens?: number;
  maxChars?: number;
  ttlDays?: number;
}

/**
 * The `<memory>…</memory>` block for one prompt, in pi-book's exact shape, or "" when there is nothing to say:
 * matching notes first, recent journal digests next, matching appendix
 * summaries after, and the table of contents with whatever room is left.
 */
export function recall(book: Book, prompt: string, project: string, opts: RecallOptions = {}): string {
  const budgetTokens = opts.budgetTokens ?? 600;
  const maxChars = opts.maxChars ?? 4800;
  const ttlDays = opts.ttlDays ?? 30;
  // A key pasted into a prompt is not a query, and what it would match is not worth sending back beside it.
  if (looksSecret(prompt)) return "";
  // A temp folder has no project: the notes about the person still apply.
  const projects = project ? [project] : [];
  const all = book.chapters(projects);
  const chapters = all.filter((c) => c.chapter !== "journal");
  const recent = project ? book.journal(project).filter((e) => e.sid !== opts.sid).slice(-2).reverse() : [];
  if (!chapters.length && !recent.length) return "";
  const toc = chapters
    .filter((c) => c.scope === "project")
    .map((c) => {
      const heads = c.sections.map((s) => s.heading);
      const summary = c.summary && c.summary !== c.title ? ` — ${c.summary}` : "";
      return `- ${c.rel}${summary} [${heads.slice(0, 6).join(", ")}${heads.length > 6 ? `, +${heads.length - 6}` : ""}]`;
    });
  const userChapters = chapters.filter((c) => c.scope === "user").map((c) => c.chapter);
  if (userChapters.length) toc.unshift(`- user/: ${userChapters.join(", ")} (read "user/<name>.md")`);
  const appDirs = new Map<string, number>();
  for (const a of book.appendices(projects)) {
    const dir = a.rel.slice(0, a.rel.lastIndexOf("/"));
    appDirs.set(dir, (appDirs.get(dir) ?? 0) + 1);
  }
  for (const [dir, n] of appDirs) toc.push(`- ${dir}/ — ${n} long write-up${n === 1 ? "" : "s"} (search finds them by summary and text; read one by path)`);
  const journalCount = project ? book.journal(project).length : 0;
  if (journalCount) toc.push(`- ${book.journalRel(project)} — digests of the last ${journalCount} session${journalCount === 1 ? "" : "s"} (expire after ${ttlDays || "∞"} days)`);
  const lines = [MEMORY_BEGIN];
  const end = `\n${MEMORY_END}`;
  let remaining = maxChars - lines.join("\n").length - end.length;
  if (remaining < 1) return "";
  const append = (raw: string) => {
    // A note may quote the tag; inside the block it would end it early and show the rest as the person's words.
    const block = raw.replace(/<(?=\/?memory>)/gi, "‹");
    if (block.length + 1 > remaining || looksSecret(block)) return false;
    lines.push(block);
    remaining -= block.length + 1;
    return true;
  };
  const skip = new Set(all.filter((c) => c.chapter === "journal").flatMap((c) => c.sections.map((s) => s.id)));
  const r = readUnits(book, prompt, projects, { budgetTokens: Math.min(budgetTokens, Math.floor((remaining - 20) / 4)), unit: "bullet", skip });
  for (const g of r.groups) {
    const source = `${g.section.rel} › ${g.section.heading}`;
    append([`[${source}]`, ...g.lines].join("\n"));
  }
  for (const e of recent) {
    const ranked = e.bullets
      .map((b) => b.replace(/^- \d{4}-\d{2}-\d{2} · /, ""))
      .sort((a, b) => digestRank(a) - digestRank(b))
      .slice(0, DIGEST_LINES);
    let heading = `[Journal · ${e.heading.replace(/\s*\[s:[\w-]+\]$/, "")}]\n`;
    for (const bullet of ranked) {
      if (!append(heading + "- " + bullet)) continue;
      heading = "";
    }
  }
  if (remaining > 60) {
    const apps = findAppendices(book, prompt, projects, RECALL_APPENDICES);
    for (const a of apps) append(`Appendix: ${a.rel} — ${a.summary}`);
  }
  for (const line of toc.slice(0, 30)) append(line);
  if (lines.length === 1) return "";
  return lines.join("\n") + end;
}
