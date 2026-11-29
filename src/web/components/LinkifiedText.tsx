// Raw pasted http(s) links inside a user prompt. The text of the user item never changes;
// this is render-only, so a quoted "see https://…" preserves its whole sentence.
import { linkedUrl } from "../link-text.js";

const URL_TOKEN = /https?:\/\/[^\s]+/giu;

export function LinkifiedText({ text }: { text: string }) {
  const out: React.ReactNode[] = [];
  let last = 0;
  for (const match of text.matchAll(URL_TOKEN)) {
    const raw = match[0];
    const start = match.index ?? 0;
    if (start > last) out.push(text.slice(last, start));
    const parsed = linkedUrl(raw);
    if (!parsed) out.push(raw);
    else {
      const shown = raw.slice(0, raw.length - parsed.tail.length);
      out.push(<a key={`${start}:${parsed.href}`} href={parsed.href} target="_blank" rel="noopener noreferrer nofollow" className="bubble-url">{shown}</a>, parsed.tail);
    }
    last = start + raw.length;
  }
  if (last < text.length) out.push(text.slice(last));
  if (out.length === 0) out.push(text);
  return <span>{out}</span>;
}
