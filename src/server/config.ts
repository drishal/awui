import { existsSync, renameSync } from "node:fs";
import { homedir } from "node:os";
import path from "node:path";
import { z } from "zod";
import { configDir, harnessInstances, launchSettings, THEME_FILE, type HarnessInstance, type UserConfig } from "./user-config.js";
import { DEFAULT_ORCHESTRATION_LIMITS, type OrchestrationLimits } from "./orchestration/limits.js";
import type { ModelPolicy } from "./orchestration/model-policy.js";
import { expandHome as expandTilde } from "../shared/desktop.js";
import { fallbacksSchema, type FallbackSettings } from "../shared/protocol.js";
import { defaultStateDir } from "./platform-win.js";

export const DEFAULT_PORT = 4783;

/** Re-resolve from the current Settings file so dictation changes apply without a restart. */
export function voiceConfigOf(config: UserConfig | undefined) {
  const voice = config?.voice;
  return {
    provider: voice?.provider ?? null,
    endpoint: voice?.endpoint ?? "",
    model: voice?.model ?? "",
    speakModel: voice?.speak_model ?? "",
    speakVoice: voice?.speak_voice ?? "alloy",
    whisperModel: voice?.whisper_model ?? "",
    language: voice?.language ?? "auto",
    shortcutMode: voice?.shortcut_mode ?? "hold" as const,
    apiKey: voice?.api_key ?? "",
  };
}
export type VoiceConfig = ReturnType<typeof voiceConfigOf>;

export interface ServerConfig {
  port: number;
  /** Bind address: 127.0.0.1 (this machine, no sign-in) or 0.0.0.0 (LAN; other devices sign in). */
  host: "127.0.0.1" | "0.0.0.0";
  /** Password-mode credentials (scrypt hash written by `npm run set-password`). */
  credentialsFile: string;
  /** Login from AUTH_USERNAME/AUTH_PASSWORD; takes precedence over credentialsFile. */
  login: { username: string; password: string } | null;
  workspaceRoots: string[];
  allowedHosts: string[];
  allowedTailscaleUsers: string[];
  /** ~/.config/awui (config.yml, theme.yml), or null when ignored. */
  configDir: string | null;
  themeFile: string | null;
  themeFileExplicit: boolean;
  stateDir: string;
  ompAgentDir: string | null;
  ompSessionDir: string | null;
  /** Comma list selecting adapters; tests use `fake`. Default: the built-ins, then config.yml's ACP agents. */
  harnesses: string[];
  /** config.yml's own ACP agents (`harnesses.acp`), each a harness under its own id (acpAgents). */
  acp: AcpAgentConfig[];
  /** config.yml's instances (`harnesses.instances`): a built-in again under its own id, listed right after its base. */
  instances: HarnessInstance[];
  launch: ReturnType<typeof launchSettings>;
  /** config.yml's agent list: the order menus draw, and the harnesses turned off (see HarnessRegistry.setPrefs). */
  harnessPrefs: HarnessPrefs;
  fallbacks: FallbackSettings;
  /** The orchestration surface's bounds: config.yml's `orchestration:` over the defaults (orchestrationLimits). */
  /** Optional model allow/deny policy for agent orchestration; no restrictions by default. */
  modelPolicy: ModelPolicy;
  orchestration: OrchestrationLimits;
  /** config.yml's `claude:` block: what a delegated Claude child is spawned with beyond the defaults. */
  claude: ClaudeSettings;
  /**
   * config.yml's `settle_after_days`: an hourly sweep settles sessions nobody touched for
   * this many days. 0 turns the sweep off.
   */
  settleAfterDays: number;
  /**
   * config.yml's `hibernate_after_minutes`: the reaper releases the child of a chat idle for this
   * many minutes, keeping the chat, its id and transcript open; the next send wakes it. Absent:
   * default 10. 0 disables automatic child parking (and wins over any `max_live_chats`).
   * A positive explicit value with no max_live_chats defaults the cap to 0.
   */
  hibernateAfterMinutes: number;
  /** Whether `hibernate_after_minutes` was explicitly present in config.yml (drives early removal). */
  hibernateAfterMinutesExplicit: boolean;
  /** config.yml's `max_live_chats`: soft warm cap (default 4, 0 disables pressure eviction; 0 hibernate minutes wins). */
  maxLiveChats: number;
  home: string;
}

export function fallbacksOf(file?: UserConfig): FallbackSettings {
  return file?.fallbacks ?? fallbacksSchema.parse({});
}

export class ConfigError extends Error {}

/** Same rules as `npm run set-password`. */
export const USERNAME_PATTERN = /^[A-Za-z0-9._@-]{1,64}$/;

export function expandHome(p: string, home = homedir()): string {
  return expandTilde(p, home);
}

const portSchema = z.coerce
  .number()
  .int("PORT must be an integer")
  .min(1024, "PORT must be between 1024 and 65535")
  .max(65535, "PORT must be between 1024 and 65535");

const list = (value: string | undefined, sep: string | RegExp = ","): string[] =>
  (value ?? "")
    .split(sep)
    .map((s) => s.trim())
    .filter(Boolean);

export interface Authority {
  hostname: string;
  port: string;
  authority: string;
}

/** The one host/authority parser: trim, reject anything but `host[:port]` (no `\
 * whitespace, `/`, `@`, `?`, `#`, or `\`), and lowercase. Used for both Host
 * headers and ALLOWED_HOSTS, so neither can accept what the other refuses. */
export function parseAuthority(value: string | undefined): Authority | null {
  const trimmed = value?.trim();
  if (!trimmed || /[\s/@?#\\]/.test(trimmed)) return null;
  try {
    const url = new URL(`http://${trimmed.toLowerCase()}`);
    return { hostname: url.hostname, port: url.port, authority: url.port ? `${url.hostname}:${url.port}` : url.hostname };
  } catch {
    return null;
  }
}

/** Normalize an ALLOWED_HOSTS entry to a lowercase `host` or `host:port` authority. */
export function normalizeAuthority(entry: string): string {
  const auth = parseAuthority(entry);
  if (!auth) throw new ConfigError(`Invalid ALLOWED_HOSTS entry: ${entry}`);
  return auth.authority;
}

/** The state folder's name under $XDG_STATE_HOME; it was agent-web-ui before the rename to awui. */
export const STATE_DIR_NAME = "awui";
const OLD_STATE_DIR_NAME = "agent-web-ui";

/**
 * Move the state folder from its old name (agent-web-ui) the first time this
 * version starts, so the sign-in, cookie secret, checkpoints, pins, and push
 * keys carry over. Nothing happens once the new folder exists.
 */
export function migrateStateDir(stateDir: string): "moved" | null {
  if (path.basename(stateDir) !== STATE_DIR_NAME || existsSync(stateDir)) return null;
  const old = path.join(path.dirname(stateDir), OLD_STATE_DIR_NAME);
  if (!existsSync(old)) return null;
  try {
    renameSync(old, stateDir);
    return "moved";
  } catch {
    return null;
  }
}

/**
 * The orchestration surface's bounds: config.yml's `orchestration:` block over the defaults in
 * orchestration/limits.ts. The server reads this again while it runs (index.ts), so a changed
 * number applies without a restart.
 */
export function orchestrationLimits(c: UserConfig | undefined): OrchestrationLimits {
  const o = c?.orchestration;
  return {
    enabled: o?.enabled ?? DEFAULT_ORCHESTRATION_LIMITS.enabled,
    maxChildrenPerChat: o?.maxChildrenPerChat ?? DEFAULT_ORCHESTRATION_LIMITS.maxChildrenPerChat,
    maxTasksPerChat: o?.maxTasksPerChat ?? DEFAULT_ORCHESTRATION_LIMITS.maxTasksPerChat,
    maxLiveTasks: o?.maxLiveTasks ?? DEFAULT_ORCHESTRATION_LIMITS.maxLiveTasks,
    maxDepth: o?.maxDepth ?? DEFAULT_ORCHESTRATION_LIMITS.maxDepth,
    taskWallClockMs: o?.taskWallClockMs ?? DEFAULT_ORCHESTRATION_LIMITS.taskWallClockMs,
    wakeParents: o?.wakeParents ?? DEFAULT_ORCHESTRATION_LIMITS.wakeParents,
    maxWakesPerHour: o?.maxWakesPerHour ?? DEFAULT_ORCHESTRATION_LIMITS.maxWakesPerHour,
    callsPerMinute: o?.callsPerMinute ?? DEFAULT_ORCHESTRATION_LIMITS.callsPerMinute,
    dailyBotCostMax: o?.dailyBotCostMax ?? DEFAULT_ORCHESTRATION_LIMITS.dailyBotCostMax,
    dailyBotInvocationsMax: o?.dailyBotInvocationsMax ?? DEFAULT_ORCHESTRATION_LIMITS.dailyBotInvocationsMax,
    prTools: o?.prTools ?? DEFAULT_ORCHESTRATION_LIMITS.prTools,
  };
}

/** Model admission is independent of orchestration's task and spend limits; omitted lists restrict nothing. */
export function orchestrationModelPolicy(c: UserConfig | undefined): ModelPolicy {
  const o = c?.orchestration;
  return { ...(o?.allowedModels !== undefined ? { allowedModels: o.allowedModels } : {}), ...(o?.deniedModels !== undefined ? { deniedModels: o.deniedModels } : {}) };
}
/** Claude Code's own settings, as config.yml's `claude:` block states them. */
export interface ClaudeSettings {
  /**
   * `claude.subagent_prompt_cache_ttl`: the prompt cache lifetime (5 minutes or 1 hour) a delegated
   * child is given, as Claude Code gives its own subagents. null: the CLI's default (the main
   * conversation's).
   */
  subagentPromptCacheTtl: "5m" | "1h" | null;
  /**
   * `claude.entrypoint`: a name of awui's own for the `CLAUDE_CODE_ENTRYPOINT` its Claude chats announce
   * themselves with. `awui` unless the file opts out; null means send nothing, so the CLI labels the chat
   * `sdk-cli`. Never one of Claude Code's own labels (the schema refuses them).
   */
  entrypoint: string | null;
}

/** One ACP agent awui starts itself, as config.yml's `harnesses.acp` states it. */
export interface AcpAgentConfig {
  id: string;
  /** What the menus call it; the id when config.yml names nothing else. */
  name: string;
  command: string;
  args: string[];
  /** Extra environment for the child. Values are never logged or sent to a browser. */
  env: Record<string, string>;
  /** The `authenticate` method to call when the agent asks for one, or null to leave sign-in to the agent. */
  authMethod: string | null;
}

/** config.yml's ACP agents: id, name, command line, environment, and the auth
 * method to call. A `~/` command is expanded the way a harness's own command is;
 * nothing else is inferred, because the agent's own config is not awui's to read.
 */
export function acpAgents(c: UserConfig | undefined, home: string): AcpAgentConfig[] {
  const out: AcpAgentConfig[] = [];
  for (const entry of c?.harnesses?.acp ?? []) {
    const raw = entry.command.trim();
    const command = raw === "~" || raw.startsWith("~/") ? path.join(home, raw.slice(1)) : raw;
    out.push({
      id: entry.id,
      name: entry.name?.trim() || entry.id,
      command,
      args: entry.args ?? [],
      env: { ...(entry.env ?? {}) },
      authMethod: entry.auth_method?.trim() || null,
    });
  }
  return out;
}

export function claudeSettings(c: UserConfig | undefined): ClaudeSettings {
  const asked = c?.claude?.entrypoint;
  return {
    subagentPromptCacheTtl: c?.claude?.subagent_prompt_cache_ttl ?? null,
    // awui names itself unless config.yml says `false` (or leaves the key empty). A label of its own is what
    // keeps a chat metered like an interactive session instead of the CLI's `sdk-cli` default.
    entrypoint: asked === false || asked === null ? null : (asked ?? "awui"),
  };
}

/** One shared agent profile, as config.yml's `agent_profiles:` states it. */
export interface AgentProfileConfig {
  name: string;
  harness: string;
  /** `provider/id`; null is the harness's own default. */
  model: string | null;
  thinking: string | null;
  permissionMode: string | null;
  note: string | null;
}

/**
 * config.yml's shared agent profiles: named seats every room and delegation can
 * ask for by name. Nothing is inferred here beyond what the file says: a model
 * the harness refuses is reported when a seat is used, never rewritten.
 */
export function agentProfiles(c: UserConfig | undefined): AgentProfileConfig[] {
  return (c?.agent_profiles ?? []).map((entry) => ({
    name: entry.name,
    harness: entry.harness,
    model: entry.model ?? null,
    thinking: entry.thinking ?? null,
    permissionMode: entry.permission_mode ?? null,
    note: entry.note ?? null,
  }));
}

export interface HarnessPrefs {
  /** Harness ids in the order the person arranged them; empty when they never did (the registry's own order). */
  order: string[];
  disabled: string[];
  /** Minutes between background checks of every harness that is on; 0 is never. */
  checkMinutes: number;
}

/** config.yml's `harnesses.order` and `harnesses.disabled`, read as stated (the registry ignores an unknown id). */
export function harnessPrefs(c: UserConfig | undefined): HarnessPrefs {
  return { order: [...new Set(c?.harnesses?.order ?? [])], disabled: [...new Set(c?.harnesses?.disabled ?? [])], checkMinutes: c?.harnesses?.check_minutes ?? 0 };
}

/** `file`: config.yml's settings that are not environment variables (the harnesses' launch). */
export function loadConfig(env: NodeJS.ProcessEnv = process.env, file?: UserConfig): ServerConfig {
  const home = homedir();
  // config.yml's own ACP agents are harnesses too: named in AWUI_HARNESSES they win, else they join the built-ins.
  const acp = acpAgents(file, home);
  const named = list(env.AWUI_HARNESSES);
  const chosen = named.length > 0 ? named : ["pi", "omp", "hermes", "claude", "codex", "opencode", "grok", "dsh", "awui", ...acp.map((agent) => agent.id)];
  // An instance follows its base: listed right after it whenever the base is, unless AWUI_HARNESSES names it itself.
  const instances = harnessInstances(file);
  const harnessNames = chosen.flatMap((name) => [name, ...instances.filter((entry) => entry.of === name && !chosen.includes(entry.id)).map((entry) => entry.id)]);
  let port = DEFAULT_PORT;
  if (env.PORT !== undefined && env.PORT !== "") {
    const parsed = portSchema.safeParse(env.PORT);
    if (!parsed.success) throw new ConfigError(parsed.error.issues[0]?.message ?? "Invalid PORT");
    port = parsed.data;
  }
  const roots = list(env.WORKSPACE_ROOTS, path.delimiter).map((r) => path.resolve(expandHome(r, home)));
  const xdgConfig = env.XDG_CONFIG_HOME || path.join(home, ".config");
  const themeFile = env.THEME_FILE ? path.resolve(expandHome(env.THEME_FILE, home)) : null;
  const host = env.HOST === undefined || env.HOST === "" ? "127.0.0.1" : env.HOST;
  if (host !== "127.0.0.1" && host !== "0.0.0.0") {
    throw new ConfigError("host (HOST) must be 127.0.0.1 (default) or 0.0.0.0 (LAN, username/password sign-in)");
  }
  // AWUI_STATE_DIR (what --state-dir sets) wins; else the platform's state dir.
  const stateDir = env.AWUI_STATE_DIR ? path.resolve(expandHome(env.AWUI_STATE_DIR, home)) : defaultStateDir(env, home);
  let login: ServerConfig["login"] = null;
  if (env.AUTH_PASSWORD) {
    const username = (env.AUTH_USERNAME ?? "").trim();
    if (!USERNAME_PATTERN.test(username)) {
      throw new ConfigError("auth.password (AUTH_PASSWORD) needs auth.username (AUTH_USERNAME): 1-64 letters, digits, or . _ @ -");
    }
    login = { username, password: env.AUTH_PASSWORD };
  }
  return {
    port,
    host,
    credentialsFile: env.AUTH_CREDENTIALS_FILE ? path.resolve(expandHome(env.AUTH_CREDENTIALS_FILE, home)) : path.join(stateDir, "credentials.json"),
    login,
    workspaceRoots: roots.length > 0 ? roots : [home],
    allowedHosts: list(env.ALLOWED_HOSTS).map(normalizeAuthority),
    allowedTailscaleUsers: list(env.ALLOWED_TAILSCALE_USERS).map((u) => u.toLowerCase()),
    configDir: configDir(env),
    themeFile: themeFile ?? path.join(configDir(env) ?? path.join(xdgConfig, "awui"), THEME_FILE),
    themeFileExplicit: themeFile !== null,
    stateDir,
    ompAgentDir: env.OMP_AGENT_DIR ? path.resolve(expandHome(env.OMP_AGENT_DIR, home)) : null,
    ompSessionDir: env.OMP_SESSION_DIR ? path.resolve(expandHome(env.OMP_SESSION_DIR, home)) : null,
    harnesses: harnessNames,
    acp,
    instances,
    launch: launchSettings(file, env, home),
    harnessPrefs: harnessPrefs(file),
    orchestration: orchestrationLimits(file),
    modelPolicy: orchestrationModelPolicy(file),
    fallbacks: fallbacksOf(file),
    claude: claudeSettings(file),
    settleAfterDays: file?.settle_after_days ?? 0,
    hibernateAfterMinutes: file?.hibernate_after_minutes ?? 10,
    hibernateAfterMinutesExplicit: file?.hibernate_after_minutes !== undefined,
    maxLiveChats: file === undefined || file === null
      ? 4
      : file.max_live_chats !== undefined
        ? file.max_live_chats
        : file.hibernate_after_minutes !== undefined && file.hibernate_after_minutes > 0
          ? 0
          : 4,
    home,
  };
}
