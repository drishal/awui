// Settings → Agents' launch editor, the pure side: one built-in harness's command, its arguments (one per line, since
// an argument may hold a space) and its own environment variables as rows. A variable's value is never sent to the
// browser, so a stored one arrives as a name with an empty value and `stored: true`; leaving it empty keeps it, typing
// replaces it, removing the row removes it. LaunchEditor.tsx draws it; the server (settings.ts) keeps the rule.
import type { HarnessLaunchPatch, HarnessLaunchSettings } from "../shared/protocol.js";

export interface EnvRow {
  name: string;
  /** What was typed; empty keeps the stored value when `stored`. */
  value: string;
  /** The server holds a value for this name (which the page never sees). */
  stored: boolean;
}

export interface LaunchDraft {
  command: string;
  args: string;
  env: EnvRow[];
}

/** The draft a harness's saved launch starts from. */
export function launchDraftOf(s: Pick<HarnessLaunchSettings, "command" | "args" | "envNames">): LaunchDraft {
  return { command: s.command, args: s.args.join("\n"), env: s.envNames.map((name) => ({ name, value: "", stored: true })) };
}

const argLines = (text: string) =>
  text
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean);

/** Whether the draft says anything other than what is saved (an empty row and trailing blank lines are nothing). */
export function launchChanged(d: LaunchDraft, s: Pick<HarnessLaunchSettings, "command" | "args" | "envNames">): boolean {
  if (d.command.trim() !== s.command) return true;
  const args = argLines(d.args);
  if (args.length !== s.args.length || args.some((a, i) => a !== s.args[i])) return true;
  const rows = d.env.filter((row) => row.name.trim() !== "");
  if (rows.length !== s.envNames.length) return true;
  return rows.some((row, i) => row.name.trim() !== s.envNames[i] || row.value !== "" || !row.stored);
}

/** The whole entry as the dialog saves it: a blank value of a stored name keeps it, a name left out is removed. */
export function launchPatchOf(id: HarnessLaunchPatch["id"], d: LaunchDraft): HarnessLaunchPatch {
  const env: Record<string, string> = {};
  for (const row of d.env) {
    const name = row.name.trim();
    if (name) env[name] = row.value;
  }
  const args = argLines(d.args);
  return { id, command: d.command.trim(), ...(args.length > 0 ? { args } : {}), ...(Object.keys(env).length > 0 ? { env } : {}) };
}

const NAME = /^[A-Za-z_][A-Za-z0-9_]{0,63}$/;

/** Why the draft cannot be saved, or null: a bad or repeated name, awui's own per-chat names, a new name left empty. */
export function launchIssue(d: LaunchDraft): string | null {
  const seen = new Set<string>();
  for (const row of d.env) {
    const name = row.name.trim();
    if (!name) {
      if (row.value) return "A variable needs a name.";
      continue;
    }
    if (!NAME.test(name)) return `${name} is not a variable name: letters, digits or _, not starting with a digit.`;
    if (/^AWUI_(RENDER|ORCH)_/.test(name)) return `${name} is awui's own, set for each chat.`;
    if (seen.has(name)) return `${name} is set twice.`;
    seen.add(name);
    if (!row.stored && row.value === "") return `${name} needs a value.`;
  }
  return null;
}
