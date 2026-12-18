// Reading a project document beside chat: safe GFM through the same Markdown renderer,
// an outline derived from the source, and a plain source mode. The server remains the
// path/listing gate; the browser never reads an arbitrary path or pretends a binary is prose.
export type DocumentFormat = "markdown" | "text" | "json" | "table";
export interface DocumentKind { supported: boolean; format: DocumentFormat; kind: string; }
export interface DocumentHeading { level: number; text: string; line: number; }

/** The heading leading the reader's top: last rendered heading already at or above the scroll mark.
 *  Positions are the rendered block's own start offsets, never a guessed proportion of the source lines. */
export function activeHeading(headings: readonly DocumentHeading[], positions: readonly number[], scrollMark: number): number {
  let active = 0;
  for (let index = 1; index < positions.length; index++) {
    if ((positions[index] ?? Number.POSITIVE_INFINITY) > scrollMark) break;
    active = index;
  }
  return Math.min(active, Math.max(0, headings.length - 1));
}

const FORMATS: Record<string, Omit<DocumentKind, "supported">> = {
  md: { format: "markdown", kind: "Markdown" }, markdown: { format: "markdown", kind: "Markdown" },
  txt: { format: "text", kind: "Plain text" }, text: { format: "text", kind: "Plain text" },
  log: { format: "text", kind: "Log" }, rst: { format: "text", kind: "Plain text" },
  json: { format: "json", kind: "JSON" }, jsonl: { format: "text", kind: "JSON Lines" },
  csv: { format: "table", kind: "CSV" }, tsv: { format: "table", kind: "TSV" },
};

  /** Source type offered by the reader. The existing review/code viewer keeps its wider range. */
export function documentKind(path: string): DocumentKind | null {
  const base = path.split("/").pop() ?? path;
  const dot = base.lastIndexOf(".");
  const found = FORMATS[base.slice(dot + 1).toLowerCase()];
  if (found) return { supported: true, ...found };
  return /^(?:readme|agents|contributing|changelog)$/i.test(base) ? { supported: true, format: "markdown", kind: "Markdown" } : null;
}

/** All paths already reported by the confined file index that the preview can represent honestly. */
export function documentMatches(paths: readonly string[], query: string): string[] {
  const terms = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  return paths.filter(p => documentKind(p)?.supported && terms.every(t => p.toLowerCase().includes(t))).sort((a, b) => score(a) - score(b) || a.localeCompare(b)).slice(0, 100);
}
const score = (path: string): number => documentKind(path)?.format === "markdown" ? 0 : 1;

/** Plain headings only: fenced examples and tables are not document chapters. */
export function documentHeadings(text: string): DocumentHeading[] {
  const lines = text.split("\n");
  let fence: string | null = null;
  const found: DocumentHeading[] = [];
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i] ?? "";
    const mark = /^ {0,3}(```+|~~~+)/.exec(line)?.[1];
    if (mark) {
      if (!fence) fence = mark;
      else if (mark.startsWith(fence[0] as string) && mark.length >= fence.length) fence = null;
      continue;
    }
    if (fence) continue;
    const match = /^ {0,3}(#{1,6})[ \t]+(.+?)[ \t]*#*[ \t]*$/.exec(line);
    if (!match?.[1] || !match[2]) continue;
    found.push({ level: match[1].length, text: match[2].replace(/[*_`]/g, "").slice(0, 180), line: i + 1 });
    if (found.length === 100) break;
  }
  return found;
}

/** A source heading's ordinal maps to the renderer's true h1…h6 order, not pixel estimation. */
export function scrollToHeading(content: HTMLElement, line: number): void {
  const raw = content.dataset.source?.split("\n") ?? [];
  const before = documentHeadings(raw.slice(0, Math.max(0, line - 1)).join("\n"));
  const target = content.querySelectorAll<HTMLElement>("h1, h2, h3, h4, h5, h6").item(before.length);
  target?.scrollIntoView({ block: "start", behavior: "smooth" });
}

/** Rendered wide content stays within its bounded reading area. */
export function formatByteCount(bytes: number): string {
  return bytes >= 1024 ? `${(bytes / 1024).toFixed(bytes >= 10240 ? 0 : 1)} KiB` : `${bytes} B`;
}
