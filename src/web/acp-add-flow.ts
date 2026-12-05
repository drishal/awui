// The Add an ACP agent dialog's rules, without React: the draft a reviewed preset
// or a registry entry starts from, the environment rows a draft edits, and the
// row it becomes. Everything here is checked by tests/unit/acp-add-flow.test.ts,
// so the flow's decisions do not live inside the component that draws them.
import { BUILT_IN_HARNESS_IDS, slugFor } from "../shared/acp-command.js";
import type { AcpPreset } from "../shared/acp-presets.js";
import { ACP_AGENT_ID, type AcpRegistryAgent } from "../shared/protocol.js";
import type { AcpAgentRow } from "./acp-agent-rows.js";

/** One environment line the dialog edits. A preset's own words stay with it as `label`. */
export interface AcpEnvRow {
  name: string;
  value: string;
  /** The preset's words for this name: a secret's purpose, or why a fixed value is set. */
  label?: string;
  /** A secret the person may leave empty; an empty value keeps what the server stores. */
  optional?: boolean;
  /** A non-secret value the invocation needs, shown in clear text. */
  fixed?: boolean;
}

/** What the dialog collects before it becomes a settings row. */
export interface AcpDraft {
  name: string;
  id: string;
  command: string;
  args: string;
  env: AcpEnvRow[];
  authMethod: string;
}

/** A blank draft, for "Enter manually" and "Local ACP command". */
export function emptyDraft(): AcpDraft {
  return { name: "", id: "", command: "", args: "", env: [], authMethod: "" };
}

/** The environment string as rows; a blank string is no rows, not one empty row. */
export function envRowsOf(env: string): AcpEnvRow[] {
  return env === "" ? [] : env.split("\n").map((line) => {
    const at = line.indexOf("=");
    return at >= 0 ? { name: line.slice(0, at), value: line.slice(at + 1) } : { name: line, value: "" };
  });
}

/** The rows as the settings row's one string: `NAME=value` lines, in order. */
export function envTextOf(rows: readonly AcpEnvRow[]): string {
  return rows.map((row) => `${row.name}=${row.value}`).join("\n");
}

/** A preset's environment entries: a fixed value in clear text, an optional secret blank and masked. */
export function presetEnvRows(preset: AcpPreset): AcpEnvRow[] {
  return (preset.env ?? []).map((entry) => entry.value === undefined
    ? { name: entry.name, value: "", label: entry.label, optional: true }
    : { name: entry.name, value: entry.value, label: entry.label, fixed: true });
}

/** The reviewed id when it is free and valid, else a unique slug of it: never the program's bare name. */
function preferredId(preferred: string, name: string, taken: ReadonlySet<string>): string {
  const free = ACP_AGENT_ID.test(preferred) && !(BUILT_IN_HARNESS_IDS as readonly string[]).includes(preferred) && !taken.has(preferred);
  return free ? preferred : slugFor(preferred, name, taken);
}

export function draftFromPreset(preset: AcpPreset, taken: ReadonlySet<string>): AcpDraft {
  return {
    name: preset.name,
    id: preferredId(preset.id, preset.name, taken),
    command: preset.bin,
    args: preset.args.join("\n"),
    env: presetEnvRows(preset),
    authMethod: "",
  };
}

/** A registry entry's draft; an entry that makes no launch for this platform has none. */
export function draftFromRegistry(agent: AcpRegistryAgent, taken: ReadonlySet<string>): AcpDraft | null {
  const launch = agent.launch;
  if (!launch) return null;
  return {
    name: agent.name,
    id: preferredId(agent.id, agent.name, taken),
    command: launch.command,
    args: launch.args.join("\n"),
    env: Object.entries(launch.env).map(([name, value]) => ({ name, value, fixed: true })),
    authMethod: "",
  };
}

/** The settings row the dialog adds, in the shape every other row takes. */
export function draftToRow(draft: AcpDraft): AcpAgentRow {
  return {
    id: draft.id.trim(),
    name: draft.name.trim(),
    command: draft.command,
    args: draft.args,
    env: envTextOf(draft.env),
    authMethod: draft.authMethod,
  };
}

/** Why an id cannot be used, in the field's words; null when it is free. */
export function idProblem(id: string, taken: ReadonlySet<string>): string | null {
  const value = id.trim();
  if (value === "") return "Enter an id";
  if (!ACP_AGENT_ID.test(value)) return "Use up to 32 lowercase letters, digits and dashes";
  if ((BUILT_IN_HARNESS_IDS as readonly string[]).includes(value)) return "That id belongs to a built-in harness";
  if (taken.has(value)) return "Another agent already uses that id";
  return null;
}

/** Whether the preset's program (or its npm runner) is on this machine. */
export function presetFound(preset: AcpPreset, found: Readonly<Record<string, boolean>>): boolean {
  return found[preset.bin] === true || (preset.npx !== undefined && found.npx === true);
}

/** Whether the preset's program is known to be missing: an answer not back yet is not "Not found". */
export function presetMissing(preset: AcpPreset, found: Readonly<Record<string, boolean>>): boolean {
  if (found[preset.bin] !== false) return false;
  return preset.npx === undefined || found.npx === false;
}

/** The built-in harness mark a bundled preset's program stands for, when it is one awui ships. */
const PRESET_MARK: Record<string, string> = {
  "opencode-agent": "opencode",
  "claude-agent": "claude",
  "codex-agent": "codex",
  "pi-agent": "pi",
};

export function presetBuiltInMark(preset: AcpPreset): string | undefined {
  return PRESET_MARK[preset.id];
}

/** One or two letters for a tile with no icon: a rounded square with a neutral fill. */
export function monogramOf(name: string): string {
  const words = name.trim().split(/\s+/).filter(Boolean);
  const letters = words.slice(0, 2).map((word) => [...word][0] ?? "").join("");
  return (letters || "?").toUpperCase();
}

/** Whether a saved row was already added from this exact launch (its own icon and name are not compared). */
export function rowHasLaunch(row: AcpAgentRow, command: string, args: readonly string[]): boolean {
  const rowArgs = row.args.trim() === "" ? [] : row.args.split("\n");
  return row.command.trim() === command && rowArgs.join("\n") === args.join("\n");
}

/** Whether the list already holds this preset: its id, or the same launch saved under another id. */
export function presetAdded(preset: AcpPreset, existing: readonly AcpAgentRow[]): boolean {
  return existing.some((row) => row.id.trim() === preset.id || rowHasLaunch(row, preset.bin, preset.args));
}
