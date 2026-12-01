// The composer's "/" menu: the app's own commands, then the harness's; and
// its "$" menu (T3 Code's): the harness's skills, which would otherwise crowd
// the commands (Pi lists one `skill:` entry per skill). Typing "/skill:" still
// finds them under "/".
import type { SlashCommand } from "../shared/protocol.js";

/** Run by the app itself, the same for every harness. */
export const APP_COMMANDS: SlashCommand[] = [
  { name: "new", description: "Start a new chat in this project", source: "app" },
  { name: "btw", description: "Ask a side question; empty reopens the latest side chat", hint: "[question]", source: "app" },
  { name: "side", description: "Alias for /btw", hint: "[question]", source: "app" },
  { name: "compact", description: "Summarize the conversation to free up context", hint: "[focus]", source: "app" },
  { name: "rename", description: "Give this chat a new title", hint: "<title>", source: "app" },
];

/** The commands that start or reopen a side chat: handled before any send mode, image, or attachment gate. */
const SIDE_COMMANDS = new Set(["btw", "side"]);

/**
 * `/btw why is it slow?` → { name: "btw", arg: "why is it slow?" }, for either alias, with a
 * multiline question kept whole; a bare command reopens the latest side chat (arg "").
 */
export function sideCommand(text: string): { name: "btw" | "side"; arg: string } | null {
  const match = /^\/(\S+)(?:\s+([\s\S]*))?$/.exec(text.trim());
  const name = match?.[1];
  if (name !== "btw" && name !== "side") return null;
  return { name, arg: (match?.[2] ?? "").trim() };
}

/**
 * What the app itself offers against a server of this vintage: a command a server must advertise is
 * left out when it does not, which is how an older server keeps `/btw` out of a terminal client's
 * menu. The browser passes no flags: it is served by the server it talks to.
 */
export function appCommands(features?: { sideChats?: true }): SlashCommand[] {
  if (features === undefined) return APP_COMMANDS;
  return APP_COMMANDS.filter((c) => !SIDE_COMMANDS.has(c.name) || features.sideChats === true);
}

/** App commands first; a harness command with the same name is left out, since the app runs that one. */
export function mergeCommands(harness: SlashCommand[], features?: { sideChats?: true }): SlashCommand[] {
  const app = appCommands(features);
  const taken = new Set(app.map((c) => c.name));
  const seen = new Set<string>();
  return [...app, ...harness.filter((c) => !taken.has(c.name) && !seen.has(c.name) && seen.add(c.name))];
}

/** Commands for what is typed after "/": name prefix, then name substring, then description. */
export function matchCommands(all: SlashCommand[], query: string): SlashCommand[] {
  const q = query.toLowerCase();
  if (!q) return all;
  return all
    .map((c, i) => {
      const name = c.name.toLowerCase();
      const score = name.startsWith(q) ? 0 : name.includes(q) ? 1 : c.description?.toLowerCase().includes(q) ? 2 : -1;
      return { c, i, score };
    })
    .filter((x) => x.score >= 0)
    .sort((a, b) => a.score - b.score || a.i - b.i)
    .map((x) => x.c);
}

/** A skill: Pi's `skill:name` commands, or any harness's entry it labels a skill. */
export function isSkill(c: SlashCommand): boolean {
  return c.source === "skill" || c.name.startsWith("skill:");
}

/** A skill's name as the "$" menu shows it: "skill:review" → "review". */
export const skillName = (c: SlashCommand): string => c.name.replace(/^skill:/, "");

/** The "/" menu for `query`: the commands, skills left to "$" unless the query asks for them ("skill:…"). */
export function slashMenu(all: SlashCommand[], query: string): SlashCommand[] {
  const pool = query.toLowerCase().startsWith("skill") ? all : all.filter((c) => !isSkill(c));
  return matchCommands(pool, query);
}

/** The "$" menu for `query`: the skills, matched by their short name, then their description. */
export function skillMenu(all: SlashCommand[], query: string): SlashCommand[] {
  const skills = all.filter(isSkill);
  const byShort = matchCommands(
    skills.map((c) => ({ ...c, name: skillName(c) })),
    query,
  );
  return byShort.map((short) => skills.find((c) => skillName(c) === short.name && c.source === short.source) as SlashCommand);
}

/**
 * "/compact keep the API notes" → { name: "compact", arg: "keep the API notes" } for an app command, else null.
 * A side-chat command is never an app command here: `sideCommand` answers it before the send gates, so a
 * caller that only knows this one falls through to an ordinary send rather than half-running it.
 */
export function appCommand(text: string): { name: string; arg: string } | null {
  const m = /^\/(\S+)(?:\s+([\s\S]*))?$/.exec(text.trim());
  if (!m?.[1] || SIDE_COMMANDS.has(m[1]) || !APP_COMMANDS.some((c) => c.name === m[1])) return null;
  return { name: m[1], arg: (m[2] ?? "").trim() };
}
