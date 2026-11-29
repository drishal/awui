// Explicit presentation-only reductions. Inputs remain untouched; markdown/copy/export
// continue to carry the complete content when a reader reveals it or copies the source.
export const CODE_FOLD_LINES = 48;
export const CODE_PREVIEW_LINES = 18;

export interface CodeFolding { available: boolean; folded: string; originalLines: number; }
export function codeFold(text: string): CodeFolding {
  const normalized = text.endsWith("\n") ? text.slice(0, -1) : text;
  const lines = normalized.split("\n");
  return { available: lines.length >= CODE_FOLD_LINES, folded: lines.slice(0, CODE_PREVIEW_LINES).join("\n"), originalLines: lines.length };
}

/** One restrained first reading panel; still reversible and never silently shortened while streaming. */
export function shouldReduceResponse(text: string): boolean {
  return text.trim().split("\n").length >= 32 || text.length >= 4500;
}
