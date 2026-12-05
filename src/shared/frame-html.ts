// Harness HTML (omp's whole form, an agent's rendered page) is placed verbatim in
// a document awui serves into an iframe. A `<meta http-equiv="refresh">` or a
// `<base>` navigates that frame without any script, so both are taken out before
// the markup is placed. The frame's channel token (frame-channel.ts) is the
// promise that an arriving document cannot reach the app; this is the second
// lock, and it keeps the served document the one awui wrote.

// One tag's attributes as the HTML tokenizer reads them: a `>` inside a quoted
// value does not end the tag, so a quoted `<meta content="a>b">` is matched whole.
const TAG_BODY = `(?:[^>"']|"[^"]*"|'[^']*')*`;

const META_TAG = new RegExp(`<meta\\b${TAG_BODY}>`, "gi");
const BASE_TAG = new RegExp(`<base\\b${TAG_BODY}>`, "gi");

/**
 * Harness HTML with every navigation-shaped tag taken out: `<base>`, and any
 * `<meta http-equiv=...>` whatever the header is. Everything else stays as
 * written, case-insensitively matched.
 */
export function stripFrameNavigationTags(html: string): string {
  return html
    .replace(META_TAG, (tag) => (/\bhttp-equiv\s*=/i.test(tag) ? "" : tag))
    .replace(BASE_TAG, "");
}
