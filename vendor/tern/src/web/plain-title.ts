// A chat's title as plain words. Harnesses name a session after its first prompt, Markdown
// and all, and a tab, a sidebar row, or the chat's heading that shows `**bold**` or a
// backticked span reads as noise. Display only: the title itself (rename, search, export,
// accessible names a test or a screen reader already knows) keeps its characters. Pure.

/** The hidden envelope's own markers: a bot's prompt carries how the bot works inside them (server/envelope.ts). */
const ENVELOPE_START = "<<<AWUI_BOARD_CONTROL";
const ENVELOPE_END = "AWUI_BOARD_CONTROL";

/**
 * A thread's title as the person wrote it. A harness names a session after its first prompt, and a bot's first
 * prompt carries the hidden envelope, so the marker and what it wraps are dropped for display (the stored title
 * is untouched). A title cut off inside the envelope leaves nothing, which the caller words itself.
 */
export function threadTitle(title: string): string {
  let text = title;
  for (let at = text.indexOf(ENVELOPE_START); at >= 0; at = text.indexOf(ENVELOPE_START)) {
    const end = text.indexOf(ENVELOPE_END, at + ENVELOPE_START.length);
    text = end < 0 ? text.slice(0, at) : `${text.slice(0, at)} ${text.slice(end + ENVELOPE_END.length)}`;
  }
  return text.replace(/\s+/g, " ").trim();
}

/** The title with inline Markdown markers and the hidden bot envelope taken out (emphasis, code, strikes, links, a leading heading/list/quote marker); the original when nothing would be left. */
export function plainTitle(title: string): string {
  // Envelope first: its JSON is not the person's words, and stripping Markdown inside it is not useful.
  const withoutEnvelope = threadTitle(title);
  const plain = withoutEnvelope
    // A link or image keeps its words: [text](url) → text.
    .replace(/!?\[([^\]]*)\]\([^)\s]*\)/g, "$1")
    // Code spans: `x`, ``x``.
    .replace(/(?<!`)(`+)(?!`)(.+?)(?<!`)\1(?!`)/g, (_, _ticks: string, body: string) => body.trim())
    // Strong, then emphasis with *, then strikes. Underscores are left alone: snake_case is common in prompts.
    .replace(/(\*\*|__)(?=\S)(.+?)(?<=\S)\1/g, "$2")
    .replace(/(^|[^\w*])\*(?=[^\s*])([^*]*?[^\s*])\*(?![\w*])/g, "$1$2")
    .replace(/~~(?=\S)(.+?)(?<=\S)~~/g, "$1")
    // A leading heading, quote, or list marker.
    .replace(/^\s{0,3}(?:#{1,6}|>|[-*+]|\d{1,3}[.)])\s+/, "")
    .replace(/\s+/g, " ")
    .trim();
  // A cut-off envelope leaves no words: return "" so the caller keeps its own fallback ("New chat"/etc.),
  // but preserve the original-title fallback for a normal title that Markdown stripping empties.
  if (plain) return plain;
  return withoutEnvelope !== title.trim().replace(/\s+/g, " ") ? "" : title;
}
