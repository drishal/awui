// Agents: the one concept Team bots, room seats, delegation roles and start-a-chat presets share. The record is a
// Board bot (`BotProfile` with its `AgentDelegation` fields); this module holds the rules every server and client
// reads it by, the same as crates/awui-http/src/agents.rs and awui-orchestrate's `agent_slug`: an agent's role id,
// and which agents are a preset (Tern's `/api/presets`).
import type { AgentPreset, BotProfile } from "./protocol.js";

/** An agent's role id: its name in lowercase, every run of other characters one dash ("Rust reviewer" is `rust-reviewer`). */
export function agentSlug(name: string): string {
  let slug = "";
  for (const c of name.trim().toLowerCase()) {
    if (/^[a-z0-9]$/.test(c)) slug += c;
    else if (slug !== "" && !slug.endsWith("-")) slug += "-";
  }
  return slug.replace(/-+$/, "").slice(0, 64);
}

/** Whether a delegating chat in this project is offered the agent: one that names no projects is offered in every one. */
/** How an earlier version's differing fields read in the editor's list, the person's words for each (Rune's team_ui says the same). */
const FIELD_WORDS: Record<string, string> = {
  name: "name", model: "model", thinkingLevel: "level", instructions: "instructions", role: "role", accent: "accent", permissionMode: "permission mode",
  preferredBotIds: "preferred delegates", maxCost: "dollar cap", maxInvocations: "runs cap", memoryEnabled: "memory", autoAcceptWorklog: "work log", tone: "tone",
  route: "when to use", access: "may change files", isolation: "own worktree", followCaller: "caller's harness", fallbackHarness: "fallback",
  maxPerTask: "caps", maxConcurrent: "caps", maxPerSession: "caps", maxDepth: "caps", projects: "offered in",
};

/** What restoring an earlier version would change back, as one phrase ("instructions, when to use"). */
export function revisionWords(changed: readonly string[]): string {
  const words = [...new Set(changed.map((key) => FIELD_WORDS[key] ?? key))];
  return words.length ? words.join(", ") : "same as now";
}

export function offeredIn(bot: Pick<BotProfile, "projects">, workspaceId: string): boolean {
  return !bot.projects?.length || bot.projects.includes(workspaceId);
}

/** As many presets as Tern keeps: the view is the first twelve, so a list written back can only drop what it showed. */
export const PRESET_VIEW = 12;

/** A preset is an agent that is only a seat: no instructions, no route, in no room. */
export function isBareAgent(bot: Pick<BotProfile, "id" | "instructions" | "route">, seated: ReadonlySet<string>): boolean {
  return bot.instructions.trim() === "" && (bot.route ?? "").trim() === "" && !seated.has(bot.id);
}

/** The agents Tern shows as presets, in the bot list's order. */
export function presetAgents<T extends Pick<BotProfile, "id" | "instructions" | "route">>(bots: readonly T[], seated: ReadonlySet<string>): T[] {
  return bots.filter((bot) => isBareAgent(bot, seated)).slice(0, PRESET_VIEW);
}

/** One agent as a preset. */
export function presetOf(bot: Pick<BotProfile, "name" | "harnessId" | "model" | "thinkingLevel" | "permissionMode">): AgentPreset {
  return {
    name: bot.name,
    harnessId: bot.harnessId,
    ...(bot.model ? { model: bot.model } : {}),
    ...(bot.thinkingLevel ? { thinkingLevel: bot.thinkingLevel } : {}),
    ...(bot.permissionMode ? { permissionMode: bot.permissionMode } : {}),
  };
}

/** An agent's name for a role id: `rust-reviewer` is "Rust reviewer", whose slug is the id again. */
export function agentNameOf(id: string): string {
  const words = id.replace(/-/g, " ");
  return words.charAt(0).toUpperCase() + words.slice(1);
}
