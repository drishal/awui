import type { UserItem } from "../shared/protocol.js";

// Replayed harness prompts may have lost their source. Require the wake envelope and its
// matching continuation footer before replacing a plain prompt with a disclosure.
export function delegateReport(item: UserItem) {
  if (item.source === "guest" || item.imageCount || item.images?.length || !item.text.startsWith("[awui delegate ")) return null;
  const headers = [...item.text.matchAll(/^\[awui delegate ([\w-]+) · ([^·\n]+) · ([^·\n]+) · ([^\]\n]+)\]\r?\n"(.+)"\r?$/gm)];
  const first = headers[0];
  if (!first || first.index !== 0) return null;
  const [, id, status, harness, elapsed, title] = first;
  if (item.source !== "agent" && !item.text.includes(`\nthread_read("${id}") for more; thread_send("${id}", …) to continue it.`)) return null;
  return headers.length === 1
    ? { label: `Subagent · ${status}`, summary: `${harness} · ${title} · ${elapsed}` }
    : { label: "Subagents", summary: `${headers.length} reports · ${headers.map((h) => h[5]).join(" · ")}` };
}

/** The same short description follows the turn in the sticky bar, chapters and jump rail. */
export function promptPreview(prompt: UserItem | null): string {
  if (!prompt) return "";
  const report = delegateReport(prompt);
  return report ? `${report.label} · ${report.summary}` : prompt.text;
}
