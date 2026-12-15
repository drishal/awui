// A file's line and byte counts as one compact fact and one spoken form, the web twin of
// `awui_view::file_facts`: the compact form is read at a glance in a header (`10L · 137B`,
// `1.2kL · 48KB`); the spoken form is the tooltip (`10 lines, 137 bytes`). Line counts never
// put the number after the unit: `L10` would read as line 10. Both forms share one set of
// thresholds so the web and the native clients word a file alike.

/** A line count as `999L`, `1.0kL`, `1.2kL`, `10kL`, `1.0ML`. */
export function compactLines(lines: number): string {
  if (lines < 1_000) return `${lines}L`;
  if (lines < 10_000) return `${(lines / 1_000).toFixed(1)}kL`;
  if (lines < 1_000_000) return `${Math.round(lines / 1_000)}kL`;
  return `${(lines / 1_000_000).toFixed(1)}ML`;
}

/** A byte count as `137B`, `1.0KB`, `48KB`, `1.2MB`. */
export function compactBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes}B`;
  if (bytes < 10 * 1024) return `${(bytes / 1024).toFixed(1)}KB`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)}KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)}MB`;
}

/** `lines` and `bytes` as the compact and spoken facts. */
export function fileFacts(lines: number, bytes: number): { compact: string; spoken: string } {
  return {
    compact: `${compactLines(lines)} · ${compactBytes(bytes)}`,
    spoken: `${lines.toLocaleString("en-US")} ${lines === 1 ? "line" : "lines"}, ${bytes.toLocaleString("en-US")} ${bytes === 1 ? "byte" : "bytes"}`,
  };
}
