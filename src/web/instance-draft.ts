// Settings → Agents' instances, the pure side: a built-in harness started again under a name of its own (a second
// Claude Code account), each on a folder of its own. An instance's id is fixed when it is added (its sessions, the
// agent list's order and its launch are keyed by it), so renaming changes only the name every menu shows. Its folder
// is the one variable that moves its base's sessions and sign-in (CLAUDE_CONFIG_DIR, CODEX_HOME, …), set as the first
// variable of its launch; the server refuses to start an instance that would share another harness's folder.
import { INSTANCE_FOLDER_VARS, type HarnessInstanceSettings, type InstanceBaseId } from "../shared/protocol.js";
import type { LaunchDraft } from "./launch-draft.js";

/** A slug of the name for the id: lowercase letters and digits joined by single dashes, at most 24 characters. */
function slug(name: string): string {
  return name
    .toLowerCase()
    .normalize("NFKD")
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 24)
    .replace(/-+$/, "");
}

/** The id a new instance takes: its base, a dash, the name's slug without the base's own name (or "2" when nothing is left), unique among `taken`. */
export function instanceIdFor(of: InstanceBaseId, name: string, taken: readonly string[]): string {
  // "Claude (work)" is claude-work, not claude-claude-work: the base already leads the id.
  const own = slug(name);
  const stem = `${of}-${(own.startsWith(`${of}-`) ? own.slice(of.length + 1) : own === of ? "" : own) || "2"}`;
  if (!taken.includes(stem)) return stem;
  for (let n = 2; ; n += 1) {
    const id = `${stem.slice(0, of.length + 1 + 21)}-${n}`;
    if (!taken.includes(id)) return id;
  }
}

/** The launch a new instance starts with: its folder as its one variable, typed, so the save writes it. */
export function instanceLaunchDraft(of: InstanceBaseId, folder: string): LaunchDraft {
  return { command: "", args: "", env: [{ name: INSTANCE_FOLDER_VARS[of], value: folder.trim(), stored: false }] };
}

/** Why the instances cannot be saved, or null: a name left empty, or two with the same name (the menus would read alike). */
export function instancesIssue(rows: readonly HarnessInstanceSettings[]): string | null {
  const seen = new Set<string>();
  for (const row of rows) {
    const name = row.name.trim();
    if (!name) return "An instance needs a name.";
    if (seen.has(name.toLowerCase())) return `Two instances are called ${name}.`;
    seen.add(name.toLowerCase());
  }
  return null;
}
