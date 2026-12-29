// A lineup: a name for which model and level each agent runs on, kept by the native server (docs/orchestration.md).
// Saving one changes nothing; a client shows what switching would change and saves those agents the ordinary way.
// awui-view's lineups.rs is the native clients' twin.
import type { BotProfile } from "./protocol.js";
import { agentSlug } from "./agents.js";

export interface LineupAgent {
  botId: string;
  model: string | null;
  thinkingLevel: string | null;
}
export interface Lineup {
  id: string;
  name: string;
  agents: LineupAgent[];
}
/** A worker plan kept to draft from again; its prompts may hold `{{blanks}}`. */
export interface Recipe {
  id: string;
  title: string;
  tasks: { id: string; prompt: string }[];
  maxParallel: number;
}
type Seat = Pick<BotProfile, "id" | "name" | "model" | "thinkingLevel" | "revision">;
export interface LineupChange {
  bot: Seat;
  to: LineupAgent;
}

/** Every agent as it runs now, under this name. */
export function lineupOf(name: string, bots: readonly Seat[]): Lineup {
  return { id: agentSlug(name), name: name.trim(), agents: bots.map((bot) => ({ botId: bot.id, model: bot.model ?? null, thinkingLevel: bot.thinkingLevel ?? null })) };
}

/** The agents switching to this lineup would change; one deleted since is passed over. */
export function lineupChanges(lineup: Lineup, bots: readonly Seat[]): LineupChange[] {
  return lineup.agents.flatMap((to) => {
    const bot = bots.find((one) => one.id === to.botId);
    return bot && ((bot.model ?? null) !== to.model || (bot.thinkingLevel ?? null) !== to.thinkingLevel) ? [{ bot, to }] : [];
  });
}

/** "acme/good · high": what an agent runs on. */
export function seatWords(seat: { model?: string | null | undefined; thinkingLevel?: string | null | undefined }): string {
  return [seat.model || "default model", seat.thinkingLevel].filter(Boolean).join(" · ");
}

/** What a lineup's row says: how far it is from how the agents run now. */
export function lineupLine(lineup: Lineup, bots: readonly Seat[]): string {
  const here = lineup.agents.filter((to) => bots.some((bot) => bot.id === to.botId)).length;
  const changes = lineupChanges(lineup, bots).length;
  if (here === 0) return "None of its agents are left";
  return changes === 0 ? `In use · ${here} ${here === 1 ? "agent" : "agents"}` : `Differs on ${changes} of ${here}`;
}

/** What a recipe's row says: its steps in order, then what it asks for. */
export function recipeLine(recipe: Recipe): string {
  const blanks = [...new Set(recipe.tasks.flatMap((task) => [...task.prompt.matchAll(/\{\{([^{}\n]{1,60})\}\}/g)].map((found) => (found[1] as string).trim())).filter(Boolean))];
  return `${recipe.tasks.map((task) => task.id).join(" → ")}${blanks.length ? ` · asks for ${blanks.join(", ")}` : ""}`;
}
