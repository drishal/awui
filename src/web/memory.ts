// The memory dialog's data model, shared later with Rune: chapter groups, the
// scope filter, search hits by chapter and section, and count wording. No DOM or
// React here: the component only draws these rows and sends the matching queries.
import type { MemoryChangeView, MemoryChapterRow, MemoryHitRow, MemoryList } from "../shared/memory.js";

export type MemoryViewScope = "all" | "user" | "project" | "appendices";



export interface MemoryViewerRow {
  key: string;
  label: string;
  note?: string;
  edit?: boolean;
}

export interface MemorySectionView {
  heading: string;
  text: string;
  rows: MemoryViewerRow[];
}

export function memoryQuery(scope: MemoryViewScope, project: string | undefined, query: string): { scope?: "user" | "project" | "all"; project?: string; query?: string } {
  return {
    ...(scope === "user" || scope === "project" ? { scope } : {}),
    ...(scope === "project" && project ? { project } : {}),
    ...(query.trim().length >= 2 ? { query: query.trim() } : {}),
  };
}

export function filterMemory(list: MemoryList, scope: MemoryViewScope): MemoryList {
  if (scope === "user") return { chapters: list.chapters.filter((c) => c.scope === "user"), appendices: [] };
  // The book returns You appendices in every listing; only You hides those too.
  if (scope === "appendices") return { ...list, chapters: [] };
  return list;
}

export interface MemoryChapterGroup {
  rel: string;
  title: string;
  summary: string;
  notes: number;
  appendix: boolean;
}

export interface MemoryProjectGroup {
  id: string;
  title: string;
  chapters: MemoryChapterGroup[];
}

export interface MemoryGroups {
  you: MemoryChapterGroup[];
  projects: MemoryProjectGroup[];
}

/** You means `user/` on disk; project ids stay intact so a query uses the same one. */
export function memoryGroups(list: MemoryList): MemoryGroups {
  const you: MemoryChapterGroup[] = [];
  const projects = new Map<string, MemoryProjectGroup>();
  const add = (row: MemoryChapterGroup, scope: "user" | "project", project?: string) => {
    if (scope === "user") you.push(row);
    else {
      const id = project ?? "machine";
      let group = projects.get(id);
      if (!group) projects.set(id, (group = { id, title: id, chapters: [] }));
      group.chapters.push(row);
    }
  };
  for (const c of list.chapters) add({ rel: c.rel, title: c.title, summary: c.summary, notes: c.notes, appendix: false }, c.scope, c.project);
  for (const a of list.appendices) add({ rel: a.rel, title: a.summary, summary: a.date, notes: 0, appendix: true }, a.scope, a.project);
  return { you, projects: [...projects.values()] };
}

export interface MemoryHitGroup {
  rel: string;
  title: string;
  sections: Array<MemoryHitRow & { title: string }>;
}

export function memoryHitGroups(list: MemoryList): MemoryHitGroup[] {
  const chapters = new Map(list.chapters.map((c) => [c.rel, c.title] as const));
  const appendices = new Map(list.appendices.map((a) => [a.rel, a.summary] as const));
  const groups = new Map<string, MemoryHitGroup>();
  for (const hit of list.hits ?? []) {
    let group = groups.get(hit.rel);
    if (!group) groups.set(hit.rel, (group = { rel: hit.rel, title: chapters.get(hit.rel) ?? appendices.get(hit.rel) ?? hit.rel, sections: [] }));
    group.sections.push({ ...hit, title: group.title });
  }
  return [...groups.values()];
}

export function countWords(count: number, noun: "chapter" | "note" | "appendix" | "hit" | "section" | "change"): string {
  return `${count} ${count === 1 ? noun : noun === "appendix" ? "appendices" : `${noun}s`}`;
}

export function memoryChangeWords(change: MemoryChangeView): string {
  // The server records every applyNote as "edit"; its sentence distinguishes add, edit and delete.
  const kind = change.kind === "appendix-save" ? "Appendix saved" : change.kind === "appendix-delete" ? "Appendix deleted" : /^added\b/i.test(change.note) ? "Note added" : /^deleted\b/i.test(change.note) ? "Note deleted" : "Note edited";
  return `${kind}: ${change.note.length > 90 ? `${change.note.slice(0, 89)}…` : change.note}`;
}
/** One bullet as the server edits it: its full line, without the bullet marker. */
export function bulletsOf(text: string): string[] {
  return text.split("\n").filter((line) => line.startsWith("- ")).map((line) => line.slice(2));
}


/** Split only the h2 headings the book schema defines; other Markdown stays whole. */
export function memorySections(text: string): MemorySectionView[] {
  const starts: Array<{ at: number; heading: string }> = [];
  const re = /^## .+$/gm;
  for (let match = re.exec(text); match; match = re.exec(text)) starts.push({ at: match.index, heading: (match[0].match(/^## (.+)$/)?.[1] ?? "Notes").trim() });
  // Frontmatter is the book's metadata, not a section's prose.
  if (starts.length === 0) {
    const body = text.replace(/^---\n[\s\S]*?\n---\n?/, "");
    return [{ heading: "Document", text: body, rows: [] }];
  }
  return starts.map((start, i) => {
    const sectionText = text.slice(start.at, starts[i + 1]?.at ?? text.length).trim();
    const rows = bulletsOf(sectionText).map((note) => ({ key: note, label: note.replace(/^(?:\d{4}-\d{2}-\d{2})\s+·\s+/, ""), note, edit: true }));
    return { heading: start.heading, text: sectionText, rows };
  });
}

export function memoryDocumentRows(text: string): MemorySectionView[] {
  return memorySections(text);
}
