// The Settings dialog's server side: config.yml read and rewritten in place
// (yaml's Document keeps comments and key order), every change checked the way
// startup checks it, so a save can never leave a server that will not start.
// The password is write-only: the browser learns whether one is set, never it.
import { existsSync, mkdirSync, readFileSync, renameSync, statSync, writeFileSync } from "node:fs";
import path from "node:path";
import { parseDocument } from "yaml";
import type { HarnessLaunchSettings, RestartSetting, ServerSettings, ServerSettingsValues, SettingsPatch } from "../shared/protocol.js";
import { ChatError } from "./chats/chat.js";
import { acpAgents, agentProfiles, ConfigError, fallbacksOf, harnessPrefs, type HarnessPrefs, DEFAULT_PORT, expandHome, loadConfig, normalizeAuthority, USERNAME_PATTERN, voiceConfigOf, type AcpAgentConfig } from "./config.js";
import { binEnvOf, checkUserConfig, CONFIG_FILE, configEnv, harnessInstances, modelPrefsOf, LAUNCH_HARNESS_IDS, launchSettings, UserConfigError, type LaunchHarnessId, type UserConfig } from "./user-config.js";
import { normalizerConfigOf, type NormalizerConfig } from "./normalizer/config.js";
import { unusableReason } from "./normalizer/service.js";
import { captureConfigOf } from "./book/model.js";

/** The settings the running server started with, as config.yml would state them. */
export interface RunningSettings {
  port: number;
  host: "127.0.0.1" | "0.0.0.0";
  username: string;
  /** config.yml's password at startup (to tell whether it changed since); never sent anywhere. */
  password: string | null;
  workspaceRoots: string[];
  allowedHosts: string[];
  allowedTailscaleUsers: string[];
  /** The ACP agents this server started with (config.acp, as JSON): a saved change needs a restart. */
  acpAgents: string;
  /** The harnesses' launch this server started with (config.launch, as JSON; values included, never sent): a change needs a restart. */
  harnessLaunch?: string;
  /** The instances this server started with (config.instances, as JSON): a change needs a restart. */
  harnessInstances?: string;
}

export interface SettingsContext {
  configDir: string | null;
  running: RunningSettings;
  /** Environment variables set when the server started: they beat config.yml. */
  envSet: ReadonlySet<string>;
  /** Where `npm run set-password` keeps a login. */
  credentialsFile: string;
  /** A supervisor brings the server back when it exits (systemd sets INVOCATION_ID). */
  canRestart: boolean;
  home: string;
}

const ENV_OF: Partial<Record<keyof ServerSettingsValues, string>> = {
  port: "PORT",
  host: "HOST",
  username: "AUTH_USERNAME",
  hasPassword: "AUTH_PASSWORD",
  workspaceRoots: "WORKSPACE_ROOTS",
  allowedHosts: "ALLOWED_HOSTS",
  allowedTailscaleUsers: "ALLOWED_TAILSCALE_USERS",
  herdr: "AWUI_HERDR",
  // The normalizer's two provider keys: a variable wins over config.yml, so the dialog says so.
  hasJevKey: "TYPESAFE_API_KEY",
  hasCommandCodeKey: "CMD_API_KEY",
};

function fileOf(ctx: SettingsContext): string | null {
  return ctx.configDir ? path.join(ctx.configDir, CONFIG_FILE) : null;
}

function readFile(file: string | null): string {
  if (!file) return "";
  try {
    return readFileSync(file, "utf8");
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === "ENOENT") return "";
    throw error;
  }
}

function parseConfig(text: string, file: string): UserConfig {
  const doc = parseDocument(text);
  if (doc.errors.length > 0) throw new UserConfigError(`${file} is not valid YAML: ${doc.errors[0]?.message.split("\n")[0]}`);
  return checkUserConfig(doc.toJS({ maxAliasCount: 10 }), file);
}

function credentialsUser(file: string): string | null {
  try {
    const raw = JSON.parse(readFileSync(file, "utf8")) as { username?: unknown };
    return typeof raw.username === "string" ? raw.username : null;
  } catch {
    return null;
  }
}

function valuesOf(c: UserConfig, ctx: SettingsContext): ServerSettingsValues {
  const stored = credentialsUser(ctx.credentialsFile);
  const voice = voiceConfigOf(c);
  return {
    port: c.port ?? DEFAULT_PORT,
    host: c.host === "0.0.0.0" ? "0.0.0.0" : "127.0.0.1",
    username: c.auth?.username ?? stored ?? "",
    hasPassword: Boolean(c.auth?.password) || stored !== null,
    voiceProvider: voice.provider,
    voiceEndpoint: voice.endpoint,
    voiceModel: voice.model,
    voiceSpeakModel: voice.speakModel,
    voiceSpeakVoice: voice.speakVoice,
    voiceWhisperModel: voice.whisperModel,
    voiceLanguage: voice.language,
    voiceShortcutMode: voice.shortcutMode,
    hasVoiceKey: Boolean(voice.apiKey),
    workspaceRoots: c.workspace_roots ?? [],
    allowedHosts: c.allowed_hosts ?? [],
    allowedTailscaleUsers: c.allowed_tailscale_users ?? [],
    theme: c.theme === "custom" ? "base16" : (c.theme ?? null),
    themeScheme: c.theme_scheme ?? null,
    textScale: c.text_scale ?? null,
    chatWidth: c.chat_width ?? null,
    density: c.density ?? null,
    sidebarStyle: c.sidebar_style ?? null,
    toolStyle: c.tool_style ?? null,
    sidebarLayout: c.sidebar_layout ?? null,
    statusPlace: c.status_place ?? null,
    followupMode: c.followup_mode ?? null,
    autoResume: c.auto_resume ?? true,
    promptSuggestions: c.prompt_suggestions ?? false,
    modelScores: c.model_scores ?? false,
    font: c.font ?? null,
    autocollapseSidebar: c.autocollapse_sidebar ?? true,
    showStatusBar: c.show_status_bar ?? false,
    herdr: c.herdr ?? true,
    desktopBackground: c.desktop_background ?? true,
    orchestrationEnabled: c.orchestration?.enabled ?? true,
    orchestrationAllowedModels: c.orchestration?.allowedModels ?? [],
    orchestrationDeniedModels: c.orchestration?.deniedModels ?? [],
    orchestrationRoles: c.orchestration?.roles ?? [],
    // The values never leave the server: a device learns which variables an entry sets, not their secrets.
    acpAgents: (c.harnesses?.acp ?? []).map((entry) => ({
      id: entry.id,
      name: entry.name ?? entry.id,
      command: entry.command,
      args: entry.args ?? [],
      envNames: Object.keys(entry.env ?? {}),
      authMethod: entry.auth_method ?? null,
    })),
    // Commands and arguments read as they are; a variable's value never leaves the server, only its name.
    harnessLaunch: LAUNCH_HARNESS_IDS.map((id): HarnessLaunchSettings => {
      const file = c.harnesses?.[id];
      return {
        id,
        command: file?.command ?? "",
        args: file && "args" in file ? (file.args ?? []) : [],
        envNames: Object.keys(file && "env" in file ? (file.env ?? {}) : {}),
        commandFromEnv: ctx.envSet.has(binEnvOf(id)) ? binEnvOf(id) : null,
        takesArgs: id !== "hermes" && id !== "opencode",
        takesEnv: id !== "hermes",
      };
    }).concat(
      // An instance's own launch: its command (empty runs its base's), arguments and variables, like any built-in's.
      (c.harnesses?.instances ?? []).map((entry) => ({ id: entry.id, command: entry.command ?? "", args: entry.args ?? [], envNames: Object.keys(entry.env ?? {}), commandFromEnv: null, takesArgs: true, takesEnv: true })),
    ),
    harnessInstances: harnessInstances(c),
    modelPrefs: modelPrefsOf(c),
    fallbacks: fallbacksOf(c),
    agentProfiles: agentProfiles(c),
    harnessOrder: harnessPrefs(c).order,
    harnessesOff: harnessPrefs(c).disabled,
    harnessCheckMinutes: harnessPrefs(c).checkMinutes,
    // The tool-card normalizer: every default is the dialog's too, and a key is only ever a flag here.
    ...(() => {
      const n = normalizerConfigOf(c.normalizer, environmentOf(ctx));
      return {
        normalizerEnabled: n.enabled,
        normalizerBackend: n.backend,
        normalizerEndpoint: n.endpoint,
        normalizerJevBaseUrl: n.jevBaseUrl,
        normalizerJevModel: n.jevModel,
        normalizerCloudflareAccountId: n.cloudflareAccountId,
        normalizerDecisionModel: n.decisionModel,
        normalizerAgentHarness: n.agentHarness,
        normalizerAgentModel: n.agentModel,
        normalizerApiBaseUrl: n.apiBaseUrl,
        normalizerApiModel: n.apiModel,
        normalizerLiveProgress: n.liveProgress,
        normalizerRequestsPerHour: n.requestsPerHour,
        normalizerMinChoiceProbability: n.minChoice,
        normalizerMinNoul: n.minNoul,
        normalizerCache: n.cache,
        normalizerTimeoutMs: n.timeoutMs,
        normalizerAllowFreeText: n.allowFreeText,
        hasJevKey: n.keys.jev !== null,
        hasCommandCodeKey: n.keys.commandCode !== null,
        hasCloudflareToken: n.keys.cloudflare !== null,
        hasNormalizerApiKey: n.keys.api !== null,
      };
    })(),
    // The memory book: off by default; the path follows pi-book's order when dir is blank.
    memoryEnabled: c.memory?.enabled ?? false,
    memoryDir: c.memory?.dir ?? "",
    // The web tools proxied from pi-web-access: off by default; harnesses not named stay on auto.
    memoryWebEnabled: c.memory?.web?.enabled ?? false,
    memoryWebHarnesses: c.memory?.web?.harnesses ?? {},
    // Automatic capture: off by default, and its key is only ever a flag here.
    ...(() => {
      const cap = captureConfigOf(c.memory?.capture, environmentOf(ctx));
      return {
        memoryCaptureEnabled: cap.enabled,
        memoryCaptureModel: cap.model,
        memoryCaptureBaseUrl: cap.baseUrl,
        memoryCaptureHasKey: cap.apiKey !== null,
        memoryCaptureMaxPerHour: cap.maxPerHour,
        memoryCaptureTtlDays: cap.ttlDays,
      };
    })(),
  };
}

/**
 * The variables this server saw at startup that a setting may be overridable by (`ctx.envSet`, which
 * startup fills: the eight awui ones plus the normalizer's two provider keys). Resolving a key here
 * rather than from `process.env` keeps a test's own settings context authoritative.
 */
function environmentOf(ctx: SettingsContext): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = {};
  for (const name of ctx.envSet) if (process.env[name] !== undefined) env[name] = process.env[name];
  return env;
}

/**
 * The selected source's own rejection, when a save would leave the feature on and unusable: an agent, an API
 * or your own server has nowhere to go until it is named. A decision service without a key is allowed — the
 * key may come from the environment — and the service simply stays inert.
 */
function normalizerRefusal(c: UserConfig): string | null {
  const n = normalizerConfigOf(c.normalizer, {});
  if (!n.enabled || !["agent", "openai-api", "local-clef-flash"].includes(n.backend)) return null;
  return unusableReason(n);
}

/** config.yml's `normalizer:` block with its keys resolved: server-side only, never sent to a browser. */
export function normalizerSettings(ctx: SettingsContext): NormalizerConfig {
  const file = fileOf(ctx);
  const config = file ? parseConfig(readFile(file), file) : {};
  return normalizerConfigOf(config.normalizer, environmentOf(ctx));
}

const sameList = (a: string[], b: string[]) => a.length === b.length && a.every((x, i) => x === b[i]);

/** Saved settings the running server does not use yet. */
function pending(c: UserConfig, ctx: SettingsContext): RestartSetting[] {
  const r = ctx.running;
  const v = valuesOf(c, ctx);
  const roots = (c.workspace_roots ?? []).map((p) => path.resolve(expandHome(p, ctx.home)));
  const out: RestartSetting[] = [];
  if (!ctx.envSet.has("PORT") && v.port !== r.port) out.push("port");
  if (!ctx.envSet.has("HOST") && v.host !== r.host) out.push("host");
  if (!ctx.envSet.has("AUTH_USERNAME") && (c.auth?.username ?? "") !== r.username && Boolean(c.auth?.username || r.username)) out.push("username");
  if (!ctx.envSet.has("AUTH_PASSWORD") && (c.auth?.password ?? null) !== r.password) out.push("password");
  if (!ctx.envSet.has("WORKSPACE_ROOTS") && !sameList(roots.length > 0 ? roots : [ctx.home], r.workspaceRoots)) out.push("workspaceRoots");
  if (!ctx.envSet.has("ALLOWED_HOSTS") && !sameList(v.allowedHosts.map((h) => normalizeAuthority(h)), r.allowedHosts)) out.push("allowedHosts");
  if (!ctx.envSet.has("ALLOWED_TAILSCALE_USERS") && !sameList(v.allowedTailscaleUsers.map((u) => u.toLowerCase()), r.allowedTailscaleUsers)) {
    out.push("allowedTailscaleUsers");
  }
  // ACP agents are built into the registry at startup (one adapter each), so a changed list waits for it.
  if (JSON.stringify(acpAgents(c, ctx.home)) !== r.acpAgents) out.push("acpAgents");
  // Each adapter is built with its command and environment at startup, so a changed launch waits for a restart too.
  if (r.harnessLaunch !== undefined && JSON.stringify(launchSettings(c, process.env, ctx.home)) !== r.harnessLaunch) out.push("harnessLaunch");
  // Each instance is an adapter built at startup, so one added, removed or renamed waits for it as well.
  if (r.harnessInstances !== undefined && JSON.stringify(harnessInstances(c)) !== r.harnessInstances) out.push("harnessInstances");
  return out;
}

/**
 * One saved ACP agent with its environment values, for the dialog's Test: a
 * handshake needs them, and the browser is never sent one. Null when config.yml
 * has no such entry (or no settings folder).
 */
export function savedAcpAgent(ctx: SettingsContext, id: string): AcpAgentConfig | null {
  const file = fileOf(ctx);
  if (!file) return null;
  return acpAgents(parseConfig(readFile(file), file), ctx.home).find((entry) => entry.id === id) ?? null;
}

/** The agent list as config.yml states it now, for the running registry to apply after a save (no restart). */
/** config.yml's ACP agents as they state it now, expanded, for the running registry to apply after a save (no restart). */
export function savedAcpAgents(ctx: SettingsContext): AcpAgentConfig[] {
  const file = fileOf(ctx);
  return file ? acpAgents(parseConfig(readFile(file), file), ctx.home) : [];
}

/** The agent list as config.yml states it now, for the running registry to apply after a save (no restart). */
export function savedHarnessPrefs(ctx: SettingsContext): HarnessPrefs {
  const file = fileOf(ctx);
  return harnessPrefs(file ? parseConfig(readFile(file), file) : undefined);
}

export function readSettings(ctx: SettingsContext, editable: boolean): ServerSettings {
  const file = fileOf(ctx);
  const config = file ? parseConfig(readFile(file), file) : {};
  return {
    editable,
    writable: file !== null,
    values: valuesOf(config, ctx),
    restartPending: pending(config, ctx),
    envOverrides: (Object.keys(ENV_OF) as Array<keyof ServerSettingsValues>).filter((k) => ctx.envSet.has(ENV_OF[k] as string)),
    canRestart: ctx.canRestart,
  };
}

const invalid = (message: string) => new ChatError(422, "invalid_settings", message);

/** Who is saving. A device other than this machine must still get in once the change takes effect. */
export interface Requester {
  local: boolean;
  kind: "loopback" | "lan" | "remote";
  /** The Host it came in on (a LAN address, or an allowed Serve name). */
  authority: string;
  /** Its Tailscale login, when it came through Tailscale Serve. */
  tailscaleUser: string | null;
}

const THIS_MACHINE: Requester = { local: true, kind: "loopback", authority: "127.0.0.1", tailscaleUser: null };

/** Why `effective` would shut out the device saving it, or null. */
function lockout(effective: ReturnType<typeof loadConfig>, who: Requester): string | null {
  if (who.local) return null;
  if (who.kind === "lan" && effective.host !== "0.0.0.0") return "the server would listen on its own machine only, and this device reaches it over the network";
  if (who.kind === "remote") {
    const hostname = who.authority.replace(/:\d+$/, "");
    const allowed = effective.allowedHosts.some((entry) => (entry.includes(":") ? entry === who.authority : entry === hostname));
    if (!allowed) return `${hostname} would no longer be an allowed host, and this device comes in through it`;
    if (effective.allowedTailscaleUsers.length > 0 && !(who.tailscaleUser && effective.allowedTailscaleUsers.includes(who.tailscaleUser))) {
      return "your Tailscale login would no longer be an allowed user";
    }
  }
  return null;
}

/**
 * Apply a change to config.yml. The result is checked before anything is
 * written: the schema, then loadConfig as startup runs it (host, username
 * rules, host names), then the start-up refusals (other devices with no login
 * to sign in with, no usable workspace root).
 */
/** JSON with keys sorted and unset (null or missing) fields left out, so two spellings of one list compare equal. */
function canonical(value: unknown): string {
  return JSON.stringify(value, (_key, item: unknown) => item && typeof item === "object" && !Array.isArray(item)
    ? Object.fromEntries(Object.entries(item).filter(([, field]) => field !== null && field !== undefined).sort(([a], [b]) => a.localeCompare(b)))
    : item);
}

export function writeSettings(ctx: SettingsContext, patch: SettingsPatch, who: Requester = THIS_MACHINE): ServerSettings {
  const file = fileOf(ctx);
  if (!file) throw new ChatError(409, "no_settings_folder", "This server runs without a settings folder (AWUI_CONFIG_DIR is empty)");
  const doc = parseDocument(readFile(file));
  if (doc.errors.length > 0) throw invalid(`${CONFIG_FILE} is not valid YAML; fix it by hand first`);
  // The role list is saved whole, so a page that loaded before an agent saved a role must not drop it.
  if (patch.orchestrationRolesBase !== undefined && canonical(patch.orchestrationRolesBase) !== canonical(parseConfig(readFile(file), file).orchestration?.roles ?? [])) {
    throw new ChatError(409, "settings_conflict", "Delegation roles changed since Settings opened (an agent may have saved one). Reopen Settings to see them, then make the change again.");
  }
  const set = (keys: string[], value: unknown) => {
    const empty = value === null || value === undefined || value === "" || (Array.isArray(value) && value.length === 0);
    if (empty) doc.deleteIn(keys);
    else doc.setIn(keys, value);
  };
  if (patch.port !== undefined) set(["port"], patch.port);
  if (patch.host !== undefined) set(["host"], patch.host);
  if (patch.username !== undefined) set(["auth", "username"], patch.username);
  if (patch.password !== undefined) set(["auth", "password"], patch.password);
  if (patch.workspaceRoots !== undefined) set(["workspace_roots"], patch.workspaceRoots);
  if (patch.allowedHosts !== undefined) set(["allowed_hosts"], patch.allowedHosts);
  if (patch.allowedTailscaleUsers !== undefined) set(["allowed_tailscale_users"], patch.allowedTailscaleUsers);
  if (patch.fallbacks !== undefined) set(["fallbacks"], patch.fallbacks);
  if (patch.theme !== undefined) set(["theme"], patch.theme);
  if (patch.themeScheme !== undefined) set(["theme_scheme"], patch.themeScheme);
  if (patch.textScale !== undefined) set(["text_scale"], patch.textScale);
  if (patch.chatWidth !== undefined) set(["chat_width"], patch.chatWidth);
  if (patch.density !== undefined) set(["density"], patch.density);
  if (patch.sidebarStyle !== undefined) set(["sidebar_style"], patch.sidebarStyle);
  if (patch.toolStyle !== undefined) set(["tool_style"], patch.toolStyle);
  if (patch.sidebarLayout !== undefined) set(["sidebar_layout"], patch.sidebarLayout);
  if (patch.statusPlace !== undefined) set(["status_place"], patch.statusPlace);
  if (patch.followupMode !== undefined) set(["followup_mode"], patch.followupMode);
  if (patch.autoResume !== undefined) set(["auto_resume"], patch.autoResume);
  if (patch.promptSuggestions !== undefined) set(["prompt_suggestions"], patch.promptSuggestions ? true : null);
  if (patch.modelScores !== undefined) set(["model_scores"], patch.modelScores ? true : null);
  if (patch.font !== undefined) set(["font"], patch.font);
  if (patch.autocollapseSidebar !== undefined) set(["autocollapse_sidebar"], patch.autocollapseSidebar);
  if (patch.showStatusBar !== undefined) set(["show_status_bar"], patch.showStatusBar);
  if (patch.herdr !== undefined) set(["herdr"], patch.herdr);
  if (patch.desktopBackground !== undefined) set(["desktop_background"], patch.desktopBackground);
  if (patch.acpAgents !== undefined) {
    // A blank value keeps the stored one: the dialog never sees a value, so a save cannot erase a secret it did not show.
    const stored = new Map((file ? parseConfig(readFile(file), file) : {}).harnesses?.acp?.map((entry) => [entry.id, entry.env ?? {}]) ?? []);
    const list = patch.acpAgents.map((entry) => {
      const env: Record<string, string> = {};
      for (const [name, value] of Object.entries(entry.env ?? {})) {
        const kept = value || stored.get(entry.id)?.[name];
        if (kept) env[name] = kept;
      }
      return {
        id: entry.id,
        ...(entry.name ? { name: entry.name } : {}),
        command: entry.command,
        ...(entry.args && entry.args.length > 0 ? { args: entry.args } : {}),
        ...(Object.keys(env).length > 0 ? { env } : {}),
        ...(entry.authMethod ? { auth_method: entry.authMethod } : {}),
      };
    });
    set(["harnesses", "acp"], list);
  }
  // A command, its arguments and its variables are a program this server runs as its own user, and an instance is one
  // more such program: only the machine itself may set them, never a device that signed in from elsewhere (app.ts
  // refuses it first; this holds for every caller).
  if ((patch.harnessLaunch !== undefined || patch.harnessInstances !== undefined || patch.acpAgents !== undefined) && (!who.local || who.kind !== "loopback" || who.tailscaleUser)) {
    throw new ChatError(403, "local_only", "A harness's command, arguments, environment and instances can only be changed on the machine running the server");
  }
  const storedHarnesses: NonNullable<UserConfig["harnesses"]> = patch.harnessLaunch !== undefined || patch.harnessInstances !== undefined ? ((file ? parseConfig(readFile(file), file) : {}).harnesses ?? {}) : {};
  type InstanceEntry = NonNullable<NonNullable<UserConfig["harnesses"]>["instances"]>[number];
  let instances: InstanceEntry[] = storedHarnesses.instances ?? [];
  let instancesTouched = false;
  if (patch.harnessInstances !== undefined) {
    // The whole list in order: an entry kept by id (and the harness it copies) keeps its launch; one left out goes with its own.
    instances = patch.harnessInstances.map((entry) => {
      const was = instances.find((stored) => stored.id === entry.id && stored.of === entry.of);
      return { id: entry.id, of: entry.of, name: entry.name, ...(was?.command ? { command: was.command } : {}), ...(was?.args?.length ? { args: was.args } : {}), ...(was?.env && Object.keys(was.env).length > 0 ? { env: was.env } : {}) };
    });
    const acp = new Set((storedHarnesses.acp ?? []).map((entry) => entry.id));
    const clash = instances.find((entry) => acp.has(entry.id));
    if (clash) throw new ChatError(400, "invalid_settings", `"${clash.id}" is already an ACP agent's id`);
    if (new Set(instances.map((entry) => entry.id)).size !== instances.length) throw new ChatError(400, "invalid_settings", "Two instances have the same id");
    instancesTouched = true;
  }
  if (patch.harnessLaunch !== undefined) {
    for (const entry of patch.harnessLaunch) {
      const builtIn = (LAUNCH_HARNESS_IDS as readonly string[]).includes(entry.id) ? (entry.id as LaunchHarnessId) : null;
      const at = builtIn ? -1 : instances.findIndex((stored) => stored.id === entry.id);
      if (!builtIn && at < 0) throw new ChatError(400, "invalid_settings", `${entry.id} is not a harness that takes a launch`);
      const before = builtIn ? storedHarnesses[builtIn] : instances[at];
      const kept = ((before && "env" in before ? before.env : undefined) ?? {}) as Record<string, string>;
      // A blank value keeps the stored one: the dialog never sees a value, so a save cannot erase a secret it did not show.
      const env: Record<string, string> = {};
      for (const [name, value] of Object.entries(entry.env ?? {})) {
        const next = value || kept[name];
        if (next) env[name] = next;
      }
      const block = {
        ...(entry.command ? { command: entry.command } : {}),
        ...(entry.args && entry.args.length > 0 && builtIn !== "hermes" && builtIn !== "opencode" ? { args: entry.args } : {}),
        ...(Object.keys(env).length > 0 && builtIn !== "hermes" ? { env } : {}),
      };
      if (!builtIn) {
        const self = instances[at] as InstanceEntry;
        instances[at] = { id: self.id, of: self.of, name: self.name, ...block };
        instancesTouched = true;
      } else if (Object.keys(block).length === 0) doc.deleteIn(["harnesses", builtIn]);
      else doc.setIn(["harnesses", builtIn], block);
    }
  }
  if (instancesTouched) set(["harnesses", "instances"], instances);
  // One harness's model prefs, replaced whole: each empty list is no key, and an empty block goes with them.
  if (patch.modelPrefs !== undefined) {
    const { harness, favorites = [], hidden = [], custom = [] } = patch.modelPrefs;
    set(["models", harness, "favorites"], favorites);
    set(["models", harness, "hidden"], hidden);
    set(["models", harness, "custom"], custom.map((m) => ({ key: m.key, ...(m.name ? { name: m.name } : {}) })));
    const block = doc.getIn(["models", harness]) as { items?: unknown[] } | undefined;
    if (block && Array.isArray(block.items) && block.items.length === 0) doc.deleteIn(["models", harness]);
    const all = doc.getIn(["models"]) as { items?: unknown[] } | undefined;
    if (all && Array.isArray(all.items) && all.items.length === 0) doc.deleteIn(["models"]);
  }
  if (patch.agentProfiles !== undefined) {
    set(["agent_profiles"], patch.agentProfiles.map((entry) => ({
      name: entry.name,
      harness: entry.harness,
      ...(entry.model ? { model: entry.model } : {}),
      ...(entry.thinking ? { thinking: entry.thinking } : {}),
      ...(entry.permissionMode ? { permission_mode: entry.permissionMode } : {}),
      ...(entry.note ? { note: entry.note } : {}),
    })));
  }
  // The agent list: written as arranged; an empty list (never arranged, nothing off) is no key at all.
  if (patch.harnessOrder !== undefined) set(["harnesses", "order"], [...new Set(patch.harnessOrder)]);
  if (patch.harnessesOff !== undefined) set(["harnesses", "disabled"], [...new Set(patch.harnessesOff)]);
  // Never (0) is the default, so it saves as no key at all.
  if (patch.harnessCheckMinutes !== undefined) set(["harnesses", "check_minutes"], patch.harnessCheckMinutes || null);
  const harnesses = doc.getIn(["harnesses"]) as { items?: unknown[] } | undefined;
  if (harnesses && Array.isArray(harnesses.items) && harnesses.items.length === 0) doc.deleteIn(["harnesses"]);
  const auth = doc.getIn(["auth"]) as { items?: unknown[] } | undefined;
  if (auth && Array.isArray(auth.items) && auth.items.length === 0) doc.deleteIn(["auth"]);
  // On is the default: the switch saves as no key at all, and the block goes when nothing else is in it.
  if (patch.orchestrationAllowedModels !== undefined) set(["orchestration", "allowedModels"], patch.orchestrationAllowedModels);
  if (patch.orchestrationDeniedModels !== undefined) set(["orchestration", "deniedModels"], patch.orchestrationDeniedModels);
  if (patch.orchestrationRoles !== undefined) set(["orchestration", "roles"], patch.orchestrationRoles.map((role) => ({
    id: role.id,
    route: role.route,
    ...(role.prompt ? { prompt: role.prompt } : {}),
    ...(role.access ? { access: role.access } : {}),
    ...(role.isolation ? { isolation: role.isolation } : {}),
    ...(role.harness ? { harness: role.harness } : {}),
    ...(role.model ? { model: role.model } : {}),
    ...(role.thinkingLevel ? { thinkingLevel: role.thinkingLevel } : {}),
    ...(role.fallbackHarness ? { fallbackHarness: role.fallbackHarness } : {}),
    ...(role.maxPerTask !== undefined ? { maxPerTask: role.maxPerTask } : {}),
    ...(role.maxConcurrent !== undefined ? { maxConcurrent: role.maxConcurrent } : {}),
    ...(role.maxPerSession !== undefined ? { maxPerSession: role.maxPerSession } : {}),
    ...(role.maxDepth !== undefined ? { maxDepth: role.maxDepth } : {}),
  })));
  if (patch.orchestrationEnabled !== undefined) {
    if (patch.orchestrationEnabled) doc.deleteIn(["orchestration", "enabled"]);
    else doc.setIn(["orchestration", "enabled"], false);
  }
  const orch = doc.getIn(["orchestration"]) as { items?: unknown[] } | undefined;
  if (orch && Array.isArray(orch.items) && orch.items.length === 0) doc.deleteIn(["orchestration"]);
  // The tool-card normalizer. The three keys follow the ACP env rule: a blank value keeps the stored
  // one (the dialog never sees a value, so a save cannot erase a secret it did not show), and "-"
  // clears it. Everything else is written as stated, and the block goes when nothing is left in it.
  const keys: Array<[keyof SettingsPatch, string]> = [
    ["normalizerJevApiKey", "jev_api_key"],
    ["normalizerCommandCodeApiKey", "command_code_api_key"],
    ["normalizerCloudflareApiToken", "cloudflare_api_token"],
    ["normalizerApiKey", "api_key"],
  ];
  const written: Array<[keyof SettingsPatch, string]> = [
    ["normalizerEnabled", "enabled"],
    ["normalizerBackend", "backend"],
    ["normalizerEndpoint", "endpoint"],
    ["normalizerJevBaseUrl", "jev_base_url"],
    ["normalizerJevModel", "jev_model"],
    ["normalizerCloudflareAccountId", "cloudflare_account_id"],
    ["normalizerDecisionModel", "decision_model"],
    ["normalizerAgentHarness", "agent_harness"],
    ["normalizerAgentModel", "agent_model"],
    ["normalizerApiBaseUrl", "api_base_url"],
    ["normalizerApiModel", "api_model"],
    ["normalizerLiveProgress", "live_progress"],
    ["normalizerRequestsPerHour", "requests_per_hour"],
    ["normalizerMinChoiceProbability", "min_choice_probability"],
    ["normalizerMinNoul", "min_noul"],
    ["normalizerCache", "cache"],
    ["normalizerTimeoutMs", "timeout_ms"],
    ["normalizerAllowFreeText", "allow_free_text"],
  ];
  // A key belongs to the address it was typed for: a new address without a new key never gets the old one.
  const apiAddress = String(doc.getIn(["normalizer", "api_base_url"]) ?? "").trim();
  if (patch.normalizerApiBaseUrl !== undefined && patch.normalizerApiBaseUrl.trim() !== apiAddress) set(["normalizer", "api_key"], null);
  for (const [field, key] of written) {
    const value = patch[field];
    if (value !== undefined) set(["normalizer", key], value);
  }
  for (const [field, key] of keys) {
    const value = patch[field];
    if (typeof value !== "string") continue;
    const trimmed = value.trim();
    if (trimmed === "-") set(["normalizer", key], null);
    else if (trimmed) set(["normalizer", key], trimmed);
  }
  const normalizerBlock = doc.getIn(["normalizer"]) as { items?: unknown[] } | undefined;
  if (normalizerBlock && Array.isArray(normalizerBlock.items) && normalizerBlock.items.length === 0) doc.deleteIn(["normalizer"]);
  // The memory book: off saves as no key; a blank dir saves as no key; an empty block goes with them.
  if (patch.memoryEnabled !== undefined) set(["memory", "enabled"], patch.memoryEnabled ? true : false);
  if (patch.memoryDir !== undefined) set(["memory", "dir"], patch.memoryDir.trim() || null);
  // Web tools: off saves as no key; a harness on auto keeps no override, and an empty table removes itself.
  if (patch.memoryWebEnabled !== undefined) set(["memory", "web", "enabled"], patch.memoryWebEnabled ? true : false);
  if (patch.memoryWebHarnesses !== undefined) {
    const table = Object.entries(patch.memoryWebHarnesses).filter(([, choice]) => choice !== "auto");
    set(["memory", "web", "harnesses"], Object.fromEntries(table));
  }
  // Automatic capture: the key follows the normalizer's rule (blank keeps, "-" clears).
  if (patch.memoryCaptureEnabled !== undefined) set(["memory", "capture", "enabled"], patch.memoryCaptureEnabled ? true : false);
  if (patch.memoryCaptureModel !== undefined) set(["memory", "capture", "model"], patch.memoryCaptureModel.trim() || null);
  if (patch.memoryCaptureBaseUrl !== undefined) set(["memory", "capture", "base_url"], patch.memoryCaptureBaseUrl.trim() || null);
  if (patch.memoryCaptureMaxPerHour !== undefined) set(["memory", "capture", "max_per_hour"], patch.memoryCaptureMaxPerHour);
  if (patch.memoryCaptureTtlDays !== undefined) set(["memory", "capture", "ttl_days"], patch.memoryCaptureTtlDays);
  if (typeof patch.memoryCaptureApiKey === "string") {
    const trimmed = patch.memoryCaptureApiKey.trim();
    if (trimmed === "-") set(["memory", "capture", "api_key"], null);
    else if (trimmed) set(["memory", "capture", "api_key"], trimmed);
  }
  for (const path of [["memory", "web"], ["memory", "capture"], ["memory"]]) {
    const block = doc.getIn(path) as { items?: unknown[] } | undefined;
    if (block && Array.isArray(block.items) && block.items.length === 0) doc.deleteIn(path);
  }

  const voiceFields = {
    voiceProvider: "provider",
    voiceEndpoint: "endpoint",
    voiceModel: "model",
    voiceSpeakModel: "speak_model",
    voiceSpeakVoice: "speak_voice",
    voiceWhisperModel: "whisper_model",
    voiceLanguage: "language",
    voiceShortcutMode: "shortcut_mode",
  } as const;
  for (const field of Object.keys(voiceFields) as Array<keyof typeof voiceFields>) {
    const value = patch[field];
    if (value !== undefined) set(["voice", voiceFields[field]], value || null);
  }
  if (patch.voiceApiKey) set(["voice", "api_key"], patch.voiceApiKey === "-" ? null : patch.voiceApiKey);
  const voiceBlock = doc.getIn(["voice"]) as { items?: unknown[] } | undefined;
  if (voiceBlock?.items?.length === 0) doc.deleteIn(["voice"]);

  let next: UserConfig;
  try {
    next = checkUserConfig(doc.toJS({ maxAliasCount: 10 }), CONFIG_FILE);
  } catch (error) {
    throw invalid(error instanceof Error ? error.message : String(error));
  }
  if (next.auth?.username && !USERNAME_PATTERN.test(next.auth.username)) throw invalid("The username takes 1-64 letters, digits, or . _ @ -");
  const normalizerProblem = normalizerRefusal(next);
  if (normalizerProblem) throw invalid(normalizerProblem);
  // As startup sees it: the file's values under whatever the environment overrides.
  const env: NodeJS.ProcessEnv = { ...configEnv(next) };
  for (const name of ctx.envSet) if (process.env[name] !== undefined) env[name] = process.env[name];
  env.HOME = ctx.home;
  let effective: ReturnType<typeof loadConfig>;
  try {
    effective = loadConfig(env);
  } catch (error) {
    throw invalid(error instanceof ConfigError ? error.message : String(error));
  }
  const remote = effective.host === "0.0.0.0" || effective.allowedHosts.length > 0;
  if (remote && !effective.login && !existsSync(ctx.credentialsFile) && !ctx.envSet.has("AUTH_PASSWORD")) {
    throw invalid("Other devices need a username and password to sign in with before the server can listen beyond this machine");
  }
  if (!effective.workspaceRoots.some((root) => existsSync(root) && statSync(root).isDirectory())) {
    throw invalid("None of the workspace roots is an existing folder");
  }
  const shut = lockout(effective, who);
  if (shut) throw invalid(`Not saved: ${shut}, which would lock this device out. Make that change on the machine running the server.`);

  mkdirSync(path.dirname(file), { recursive: true, mode: 0o700 });
  const tmp = `${file}.${process.pid}.tmp`;
  // 0600 always: the file may hold the sign-in password.
  writeFileSync(tmp, doc.toString(), { mode: 0o600 });
  renameSync(tmp, file);
  return readSettings(ctx, true);
}
