// A pasted raw URL inside a user's message. Keep all text unchanged; only a valid
// destination gets an anchor. No HTML or Markdown is evaluated for this path.
const PUNCTUATION = /[.,;:!?]+$/u;

/** A valid http(s) URL and any closing sentence punctuation outside it. */
export function linkedUrl(raw: string): { href: string; tail: string } | null {
  if (/\s/.test(raw)) return null;
  const candidate = raw.replace(PUNCTUATION, "");
  if (!candidate) return null;
  const opens = [...candidate].filter(c => c === "(").length;
  const closes = [...candidate].filter(c => c === ")").length;
  const target = closes > opens ? candidate.slice(0, -(closes - opens)) : candidate;
  if (target.endsWith("]") && target.indexOf("[") < 0) return null;
  try {
    const parsed = new URL(target);
    if ((parsed.protocol !== "http:" && parsed.protocol !== "https:") || !parsed.hostname) return null;
    return { href: parsed.href, tail: raw.slice(target.length) };
  } catch {
    return null;
  }
}
