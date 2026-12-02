// A bot's settings must apply before its first prompt, wherever the chat came from.
// This pure block is shared by the start-screen route and the routine runner so a
// scheduled run cannot silently fall back to the harness's default model or trust mode.
import type { BotProfile, ConfigPatch } from "../../shared/protocol.js";
import type { HarnessAdapter } from "../harness/types.js";

/** What this bot's new chat needs configured; a request's own picks may replace model or thinking. */
export function botStartConfig(bot: BotProfile | null, adapter: HarnessAdapter): ConfigPatch {
  const config: ConfigPatch = {};
  if (bot?.model) config.model = bot.model;
  if (bot?.thinkingLevel) config.thinkingLevel = bot.thinkingLevel;
  // Only an adapter's own modes apply here; anything else is the harness's refusal.
  if (bot?.permissionMode && adapter.capabilities.supportsPermissionMode) config.permissionMode = bot.permissionMode;
  return config;
}
