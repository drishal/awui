// A streaming answer cut into pieces that no longer change, so each new word re-parses the paragraph it lands in
// and not the whole reply: a long answer parsed in full thirty times a second is what made its last page stutter.
// A cut is only made where Markdown itself has closed everything before it, so the pieces rendered one after the
// other are the same elements as the whole. Where that is not certain, the text stays in one piece: slower, never wrong.

/** A link or footnote definition: any part of the text may refer to it, so the text cannot be cut at all. */
const DEFINITION = /^[ >]*(?:[-*+] +|\d+[.)] +)*\[[^\]\n]+\]:/m;
const FENCE = /^( *)(`{3,}|~{3,})(.*)$/;
/** A fence opened on a list marker's or a quote's own line, whose end depends on the container's. */
const NESTED_FENCE = /^\s*(?:[-*+]|\d+[.)]|>)\s.*(?:`{3}|~{3})/;
/** Raw HTML whose block runs past blank lines (CommonMark's kinds 1 to 5). */
const OPEN_HTML = /^ {0,3}<(?:script|pre|style|textarea|!|\?)/i;
const LIST_ITEM = /^(?:[-*+]|\d+[.)])(?:\s|$)/;

/**
 * `text` as consecutive pieces, each ending at a blank line outside any list, fence or HTML block. Joined, they are
 * the text again. The last piece is the one still being written.
 */
export function markdownBlocks(text: string): string[] {
  if (DEFINITION.test(text)) return [text];
  const out: string[] = [];
  let from = 0;
  let fence: { mark: string; indent: number } | null = null;
  let blank = false;
  for (let at = 0; at < text.length; ) {
    const newline = text.indexOf("\n", at);
    const end = newline < 0 ? text.length : newline;
    const line = text.slice(at, end);
    const open = FENCE.exec(line);
    if (fence) {
      const [, indent = "", mark = "", rest = ""] = open ?? [];
      if (open && mark[0] === fence.mark[0] && mark.length >= fence.mark.length && !rest.trim()) {
        // Closed at another depth than it opened: which block that ends depends on the list around it.
        if (indent.length !== fence.indent) break;
        fence = null;
      }
    } else if (line.trim() === "") {
      blank = true;
    } else {
      // A line at the margin after a blank one starts a block of its own, unless it may carry a list on.
      if (blank && !/^\s/.test(line) && !LIST_ITEM.test(line) && at > from) {
        out.push(text.slice(from, at));
        from = at;
      }
      blank = false;
      if (OPEN_HTML.test(line) || NESTED_FENCE.test(line)) break;
      if (open && !(open[2]?.[0] === "`" && open[3]?.includes("`"))) {
        // Four columns in is indented code, or a list's own fence: only the whole text can tell.
        if ((open[1] ?? "").length > 3) break;
        fence = { mark: open[2] as string, indent: (open[1] ?? "").length };
      }
    }
    at = end + 1;
  }
  out.push(text.slice(from));
  return out;
}
