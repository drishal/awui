// Adding a harness = one adapter file + one entry in `factories`.
import { asHarnessId, HARNESS_ACCENTS, type HarnessId, type HarnessStatus } from "../../shared/protocol.js";
import path from "node:path";
import type { AcpAgentConfig, HarnessPrefs, ServerConfig } from "../config.js";
import { withHarnessEnv } from "../platform-win.js";
import { INSTANCE_FOLDER_VARS, type HarnessInstance, type InstanceBase, type LaunchSetting } from "../user-config.js";
import { AcpAdapter, liveAcpAdapterChildren } from "./acp.js";
import { ClaudeAdapter } from "./claude.js";
import { CodexAdapter } from "./codex.js";
import { DshAdapter } from "./dsh.js";
import { FakeAdapter } from "./fake.js";
import { FakeAwuiAdapter } from "./fake-awui.js";
import { GrokAdapter } from "./grok.js";
import { HermesAdapter } from "./hermes.js";
import { OmpAdapter } from "./omp.js";
import { OpenCodeAdapter } from "./opencode.js";
import { PiAdapter } from "./pi.js";
import { AwuiAdapter } from "./awui.js";
import type { HarnessAdapter, HarnessLaunch } from "./types.js";

const fakeDelay = () => Number(process.env.AWUI_FAKE_DELAY_MS ?? 15);
const fakeResumeDelay = () => Number(process.env.AWUI_FAKE_RESUME_MS ?? 0);
/**
 * Test-only: `AWUI_FAKE_AWUI=1` swaps the Awui harness for its fake stand-in. The registry only builds a
 * harness named in `AWUI_HARNESSES`, so the flag on its own changes nothing unless `awui` is listed there;
 * Settings' own Awui tests keep the real adapter because they never set it.
 */
function fakeAwuiEnabled(): boolean {
  return process.env.AWUI_FAKE_AWUI === "1";
}
/** How long a refused harness's verdict is trusted before a route asks it again (discovery can spawn a CLI). */
const RECHECK_MS = 5_000;
/** Settings' Check again asks at once, but never more than once in this long per harness: a held button is not a spawn per click. */
const CHECK_AGAIN_MS = 2_000;

/**
 * One harness's launch as its adapter takes it: config.yml's variables laid over the server's environment and pinned
 * (withHarnessEnv), or no `env` at all when it sets none, so an adapter keeps reading the server's own.
 */
function launchOf(setting: LaunchSetting | undefined, drop: readonly string[] = []): HarnessLaunch {
  if (!setting) return {};
  const own = Object.fromEntries(Object.entries(setting.env).filter(([name]) => !drop.includes(name)));
  return { ...(setting.command ? { command: setting.command } : {}), args: setting.args, ...(Object.keys(own).length > 0 ? { env: withHarnessEnv(process.env, own) } : {}) };
}

/** omp's agent and session folders: config.yml's OMP_AGENT_DIR / OMP_SESSION_DIR for omp win over the server's. */
const OMP_DIR_VARS = ["OMP_AGENT_DIR", "OMP_SESSION_DIR", "PI_CODING_AGENT_DIR", "PI_CODING_AGENT_SESSION_DIR"] as const;
function ompDirs(config: ServerConfig, launch: LaunchSetting | undefined): { agentDir: string | null; sessionDir: string | null } {
  const own = launch?.env ?? {};
  const dir = (value: string | undefined, fallback: string | null) => (value ? path.resolve(value) : fallback);
  return { agentDir: dir(own.OMP_AGENT_DIR, config.ompAgentDir), sessionDir: dir(own.OMP_SESSION_DIR, config.ompSessionDir) };
}

/** A harness built from the config and the launch it runs with (its own, or an instance's in its place). */
type Factory = (config: ServerConfig, launch: LaunchSetting | undefined) => HarnessAdapter;
/**
 * Whether an adapter already runs this ACP entry: the id, command line, environment, and auth method
 * a new child would start from. Nothing else moves a child, so nothing else counts as a change.
 */
function sameAcpAdapter(adapter: AcpAdapter, agent: AcpAgentConfig): boolean {
  return adapter.id === agent.id
    && adapter.displayName === agent.name
    && adapter.cliCommand === agent.command
    && JSON.stringify(adapter.childArgs) === JSON.stringify(agent.args)
    && JSON.stringify(adapter.agentConfig.env) === JSON.stringify(agent.env)
    && adapter.authMethod === agent.authMethod;
}

const factories: Record<string, Factory> = {
  pi: (_config, launch) => new PiAdapter(launchOf(launch)),
  // omp's folders are options its reader and writer share, so they come from the variables once and never ride along
  // as variables of their own (buildOmpEnv sets the child's from the options).
  omp: (config, launch) => new OmpAdapter({ ...ompDirs(config, launch), home: config.home, ...launchOf(launch, OMP_DIR_VARS) }),
  hermes: (_config, launch) => new HermesAdapter(launch?.command ? { launcher: launch.command } : {}),
  claude: (config, launch) => new ClaudeAdapter({ home: config.home, ...(config.claude.subagentPromptCacheTtl ? { subagentPromptCacheTtl: config.claude.subagentPromptCacheTtl } : {}), ...(config.claude.entrypoint ? { entrypoint: config.claude.entrypoint } : {}), ...launchOf(launch) }),
  codex: (config, launch) => new CodexAdapter({ home: config.home, ...launchOf(launch) }),
  // One shared `opencode serve`: its command and environment, never per-chat arguments.
  opencode: (_config, launch) => {
    const { command, env } = launchOf(launch);
    return new OpenCodeAdapter({ ...(command ? { command } : {}), ...(env ? { env } : {}) });
  },
  grok: (config, launch) => new GrokAdapter({ home: config.home, ...launchOf(launch) }),
  dsh: (config, launch) => new DshAdapter({ home: config.home, stateDir: config.stateDir, ...launchOf(launch) }),
  // A locked-down pi child: chat-style, read-only (web search + read tools + read-only MCP), its own agent dir.
  awui: (config) => (fakeAwuiEnabled() ? new FakeAwuiAdapter() : new AwuiAdapter(config.stateDir, config.launch.pi?.command)),
  // Test-only adapters, selected with AWUI_HARNESSES=fake,fake-b.
  // fake-overflow supplies long model, permission and job labels for its dedicated fixture spec.
  // The awui entry above becomes a stand-in of its own only under AWUI_FAKE_AWUI=1 (see fakeAwuiEnabled).
  fake: () => new FakeAdapter({ chunkDelayMs: fakeDelay(), resumeDelayMs: fakeResumeDelay() }),
  "fake-overflow": () => new FakeAdapter({ id: "fake-overflow", displayName: "Fake Overflow", overflow: true, chunkDelayMs: fakeDelay(), resumeDelayMs: fakeResumeDelay() }),
  "fake-overflow-b": () => new FakeAdapter({ id: "fake-overflow-b", displayName: "Fake Overflow B", overflow: true, chunkDelayMs: fakeDelay(), resumeDelayMs: fakeResumeDelay(), capabilities: { supportsSteer: false, supportsRewind: false, supportsPermissionMode: false, supportsResumeCommand: false } }),
  "fake-b": () =>
    new FakeAdapter({ id: "fake-b", displayName: "Fake B", chunkDelayMs: fakeDelay(), capabilities: { supportsSteer: false, supportsRewind: false, supportsPermissionMode: false, supportsResumeCommand: false } }),
};

/**
 * An instance: its base's adapter, built with the instance's launch, then named as the instance. No adapter reads its
 * own id or name while it is built (each is a plain field, read when a status or a session is made), so the identity
 * set here is the one every route, session row and chat sees; `baseId` keeps what it copies (its mark, its words).
 */
function asInstance(adapter: HarnessAdapter, instance: HarnessInstance): HarnessAdapter {
  Object.defineProperties(adapter, {
    id: { value: asHarnessId(instance.id), enumerable: true },
    displayName: { value: instance.name, enumerable: true },
    baseId: { value: adapter.id, enumerable: true },
    // Its own colour, not its base's: the mark is the same, so the hue is what tells the two apart at a glance.
    accent: { value: undefined, enumerable: true },
  });
  return adapter;
}

/**
 * Where a harness keeps its sessions and sign-in: its launch's folder variable, else the server's, else its own
 * default under home. Two harnesses on one folder would list one session twice and could let two chats write it.
 */
function folderOf(config: ServerConfig, base: InstanceBase, launch: LaunchSetting | undefined): string {
  const name = INSTANCE_FOLDER_VARS[base];
  const set = launch?.env[name] || process.env[name];
  if (set) return path.resolve(set);
  if (base === "omp" && config.ompAgentDir) return config.ompAgentDir;
  const defaults: Record<InstanceBase, string> = { pi: ".pi/agent", omp: ".omp/agent", claude: ".claude", codex: ".codex", grok: ".grok", dsh: ".dsh" };
  return path.join(config.home, defaults[base]);
}

/**
 * Each adapter's colour: its own when it names one of the theme's accents,
 * else the first accent no other harness has claimed (cycling once all are taken).
 */
export function assignAccents(adapters: HarnessAdapter[]): Map<HarnessId, string> {
  const known = new Set<string>(HARNESS_ACCENTS);
  const out = new Map<HarnessId, string>();
  for (const a of adapters) if (a.accent && known.has(a.accent)) out.set(a.id, a.accent);
  const taken = new Set(out.values());
  let spare = HARNESS_ACCENTS.filter((t) => !taken.has(t));
  let i = 0;
  for (const a of adapters) {
    if (out.has(a.id)) continue;
    if (spare.length === 0) spare = [...HARNESS_ACCENTS];
    out.set(a.id, spare[i % spare.length] as string);
    i += 1;
  }
  return out;
}

export class HarnessRegistry {
  private adapters = new Map<HarnessId, HarnessAdapter>();
  private statuses = new Map<HarnessId, HarnessStatus>();
  /** When each status was last asked for: a route may re-ask, but not on every request. */
  private checkedAt = new Map<HarnessId, number>();
  /** A discovery already running, so a second tab joins it instead of spawning another CLI. */
  private inflight = new Map<HarnessId, Promise<void>>();
  /** The person's arrangement (Settings → Agents): ids in menu order, and the ones turned off. */
  private order: HarnessId[] = [];
  private off = new Set<HarnessId>();
  /**
   * Instances refused before any check, with the reason their status says: one on another harness's folder would list
   * that harness's sessions as its own and could open one of them as a second writer, so it is never discovered or started.
   */
  private refused = new Map<HarnessId, string>();
  /** Each instance's folder variable, for its resume line (resumeEnv). */
  private resumeVars = new Map<HarnessId, Record<string, string>>();
  /** The background check (config.yml's `harnesses.check_minutes`), when one is set. */
  private watchTimer: ReturnType<typeof setInterval> | null = null;
  private watchMinutes = 0;

  /**
   * Ask every harness that is on again every `minutes` (0 stops it), so a CLI installed, updated or signed out
   * after start shows as it is without a page asking first. Applied live from Settings; the timer never holds the
   * process open.
   */
  watch(minutes: number): void {
    if (minutes === this.watchMinutes && (minutes === 0) === (this.watchTimer === null)) return;
    if (this.watchTimer) clearInterval(this.watchTimer);
    this.watchTimer = null;
    this.watchMinutes = minutes;
    if (minutes <= 0) return;
    this.watchTimer = setInterval(() => void this.refreshStatus().catch(() => undefined), minutes * 60_000);
    this.watchTimer.unref?.();
  }

  /**
   * Settings' Check again: ask this harness now, past the routes' throttle, but at most once every
   * CHECK_AGAIN_MS (a second press inside it gets the answer just given). A harness that is off is not asked.
   */
  async checkAgain(id: string): Promise<HarnessStatus | undefined> {
    const adapter = this.get(id);
    if (!adapter) return undefined;
    const fresh = Date.now() - (this.checkedAt.get(adapter.id) ?? 0) < CHECK_AGAIN_MS;
    return this.recheck(id, !fresh);
  }

  /**
   * Apply config.yml's agent list, live: a harness turned off is never probed again, reads as unavailable to every
   * route (no new chat, resume, delegation, or session listing starts it), and draws as off in Settings; a chat
   * already running keeps running. Returns the harnesses this turned back on, which the caller asks again, since
   * their last verdict (if any) is from before they were off.
   */
  setPrefs(prefs: Pick<HarnessPrefs, "order" | "disabled">): HarnessId[] {
    const known = new Set(this.adapters.keys());
    const was = this.off;
    this.order = prefs.order.map((id) => asHarnessId(id)).filter((id) => known.has(id));
    this.off = new Set(prefs.disabled.map((id) => asHarnessId(id)).filter((id) => known.has(id)));
    return [...was].filter((id) => !this.off.has(id));
  }


  /**
   * Apply config.yml's changed ACP list, live, without disturbing a busy agent:
   * an added entry registers under its id at once; a changed entry whose adapter
   * has no live child (`liveAcpAdapterChildren` is 0) is replaced; a removed one
   * is dropped when idle. An entry that is busy (a chat of its is open) keeps its
   * old adapter and is returned as restart-pending, so the caller says so instead
   * of shutting a running chat down merely to apply a save.
   */
  syncAcpAgents(options: Pick<ServerConfig, "home" | "stateDir">, agents: AcpAgentConfig[]): { applied: HarnessId[]; pending: HarnessId[] } {
    const wanted = new Map(agents.map((agent) => [asHarnessId(agent.id), agent]));
    const applied: HarnessId[] = [];
    const pending: HarnessId[] = [];
    // Removed and changed entries first: an old adapter outlives a chat of its
    // only as this registry's reference, and a ChatManager-owned chat keeps its
    // own, so dropping the registry entry never closes a live writer.
    for (const [id, adapter] of [...this.adapters]) {
      if (!(adapter instanceof AcpAdapter)) continue;
      const next = wanted.get(id);
      if (next && adapter.id === id && sameAcpAdapter(adapter, next)) continue;
      if (liveAcpAdapterChildren(id) > 0) {
        if (!next) pending.push(id);
        else pending.push(id);
        continue;
      }
      this.adapters.delete(id);
      this.statuses.delete(id);
      this.checkedAt.delete(id);
      this.inflight.delete(id);
      if (!next) applied.push(id);
    }
    for (const [id, agent] of wanted) {
      const existing = this.adapters.get(id);
      if (existing instanceof AcpAdapter && existing.id === id && sameAcpAdapter(existing, agent)) continue;
      if (existing && liveAcpAdapterChildren(id) > 0) continue; // counted as pending above only when it differs; identical busy entries stay as they are
      if (existing && !(existing instanceof AcpAdapter)) continue; // a built-in or instance id cannot be taken over by an ACP entry
      this.adapters.set(id, new AcpAdapter(agent, { home: options.home, stateDir: options.stateDir }));
      this.statuses.delete(id);
      this.checkedAt.delete(id);
      this.inflight.delete(id);
      applied.push(id);
    }
    return { applied, pending };
  }
  /** Whether the person turned this harness off in Settings. */
  isOff(id: string): boolean {
    return this.off.has(asHarnessId(id));
  }

  /** Whether the person arranged the list (the first one on is then where a new page starts). */
  arranged(): boolean {
    return this.order.length > 0;
  }

  register(adapter: HarnessAdapter): void {
    this.adapters.set(adapter.id, adapter);
  }

  static fromConfig(config: ServerConfig): HarnessRegistry {
    const registry = new HarnessRegistry();
    const folders = new Map<string, string>();
    for (const name of config.harnesses) {
      const factory = factories[name];
      if (factory) {
        registry.register(factory(config, config.launch[name]));
        if (name in INSTANCE_FOLDER_VARS) folders.set(folderOf(config, name as InstanceBase, config.launch[name]), registry.get(name)?.displayName ?? name);
        continue;
      }
      const instance = config.instances.find((entry) => entry.id === name);
      if (instance) {
        const launch = config.launch[instance.id];
        registry.register(asInstance((factories[instance.of] as Factory)(config, launch), instance));
        // One folder, one harness: a second on it is listed, says why, and is never started (see `refused`).
        const folder = folderOf(config, instance.of, launch);
        const owner = folders.get(folder);
        if (owner) registry.refused.set(asHarnessId(instance.id), `Shares its folder with ${owner}: set ${INSTANCE_FOLDER_VARS[instance.of]} to a folder of its own (its gear in Settings → Agents), so its sessions and sign-in are its own.`);
        else folders.set(folder, instance.name);
        const folderVar = INSTANCE_FOLDER_VARS[instance.of];
        const value = launch?.env[folderVar];
        if (value) registry.resumeVars.set(asHarnessId(instance.id), { [folderVar]: value });
        continue;
      }
      // Not a built-in: config.yml's own ACP agents are harnesses under their own ids.
      const agent = config.acp.find((entry) => entry.id === name);
      if (!agent) throw new Error(`Unknown harness in AWUI_HARNESSES: ${name}`);
      registry.register(new AcpAdapter(agent, { home: config.home, stateDir: config.stateDir }));
    }
    if (config.harnessPrefs) registry.setPrefs(config.harnessPrefs);
    return registry;
  }

  list(): HarnessAdapter[] {
    return [...this.adapters.values()];
  }

  get(id: string): HarnessAdapter | undefined {
    return this.adapters.get(asHarnessId(id));
  }

  async refreshStatus(): Promise<HarnessStatus[]> {
    const accents = assignAccents(this.list());
    // A harness turned off is left alone: no CLI of its is spawned to ask for a version.
    await Promise.all(this.list().filter((adapter) => !this.off.has(adapter.id)).map((adapter) => this.discoverOne(adapter, accents)));
    return this.status();
  }

  /**
   * Ask one harness again, at most once every `RECHECK_MS` unless forced. A harness can
   * come back after this server booted — a Hermes gateway that finished starting, a CLI
   * just installed — and holding the boot-time verdict would refuse it (or grey it out in
   * the menu) until a restart. The throttle keeps a genuinely broken harness from
   * spawning its CLI on every request. A discovery already running is shared: several
   * tabs, a focus refresh, and a chat opening at once ask once.
   */
  async recheck(id: string, force = false): Promise<HarnessStatus | undefined> {
    const adapter = this.get(id);
    if (!adapter) return undefined;
    if (this.off.has(adapter.id)) return this.offStatus(adapter, assignAccents(this.list()));
    const running = this.inflight.get(adapter.id);
    if (running) {
      await running;
      return this.statuses.get(adapter.id);
    }
    if (!force && Date.now() - (this.checkedAt.get(adapter.id) ?? 0) < RECHECK_MS) return this.statuses.get(adapter.id);
    await this.discoverOne(adapter, assignAccents(this.list()));
    return this.statuses.get(adapter.id);
  }

  /**
   * Whether a harness can be used right now, believing a cached "no" only after asking
   * again (subject to `recheck`'s throttle, so a broken harness is not spawned per
   * request). Routes that would refuse work gate on this rather than on `isAvailable`.
   */
  async available(id: string): Promise<boolean> {
    if (this.off.has(asHarnessId(id))) return false;
    if (this.statuses.get(asHarnessId(id))?.available === true) return true;
    return (await this.recheck(id))?.available === true;
  }

  private discoverOne(adapter: HarnessAdapter, accents: Map<HarnessId, string>): Promise<void> {
    const running = this.inflight.get(adapter.id);
    if (running) return running;
    const job = this.runDiscover(adapter, accents).finally(() => {
      if (this.inflight.get(adapter.id) === job) this.inflight.delete(adapter.id);
    });
    this.inflight.set(adapter.id, job);
    return job;
  }

  private async runDiscover(adapter: HarnessAdapter, accents: Map<HarnessId, string>): Promise<void> {
    const refused = this.refused.get(adapter.id);
    const d = refused ? { available: false, reason: refused, warnings: [], overrides: {} } : await adapter.discover().catch((error: unknown) => ({
      available: false,
      reason: `Discovery failed: ${error instanceof Error ? error.message : String(error)}`,
      warnings: [],
      overrides: {},
    }));
    this.checkedAt.set(adapter.id, Date.now());
    this.statuses.set(adapter.id, {
      id: adapter.id,
      displayName: adapter.displayName,
      ...(adapter.baseId ? { baseId: adapter.baseId } : {}),
      available: d.available,
      ...("version" in d && d.version ? { version: d.version } : {}),
      ...("versionDetail" in d && d.versionDetail ? { versionDetail: d.versionDetail } : {}),
      ...(d.reason ? { reason: d.reason } : {}),
      warnings: d.warnings,
      capabilities: adapter.capabilities,
      overrides: d.overrides,
      accent: accents.get(adapter.id) ?? "muted",
      ...(adapter.setupCommand ? { setupCommand: adapter.setupCommand } : {}),
    });
  }

  /**
   * Every harness's status in the person's order (the arranged ones first, then the rest in registration order). A
   * harness turned off is listed too, marked `enabled: false`, so Settings can turn it back on and an old session
   * can still name its harness; every menu that starts work leaves it out.
   */
  status(): HarnessStatus[] {
    const accents = assignAccents(this.list());
    const rank = new Map(this.order.map((id, i) => [id, i]));
    return this.list()
      .map((a, i) => ({ a, i, at: rank.get(a.id) ?? this.order.length + i }))
      .sort((x, y) => x.at - y.at)
      .map(({ a }) => (this.off.has(a.id) ? this.offStatus(a, accents) : this.statuses.get(a.id)))
      .filter((s): s is HarnessStatus => s !== undefined);
  }

  /** A harness turned off: its last known version kept for the Settings row, never a fresh probe. */
  private offStatus(adapter: HarnessAdapter, accents: Map<HarnessId, string>): HarnessStatus {
    const last = this.statuses.get(adapter.id);
    return {
      id: adapter.id,
      displayName: adapter.displayName,
      ...(adapter.baseId ? { baseId: adapter.baseId } : {}),
      available: false,
      enabled: false,
      ...(last?.version ? { version: last.version } : {}),
      reason: "Turned off in Settings",
      warnings: [],
      capabilities: adapter.capabilities,
      overrides: last?.overrides ?? {},
      accent: accents.get(adapter.id) ?? "muted",
      ...(adapter.setupCommand ? { setupCommand: adapter.setupCommand } : {}),
    };
  }

  /**
   * What a terminal needs before an instance's resume line (`CLAUDE_CONFIG_DIR=… claude --resume <id>`): its folder
   * variable alone, which is a path the person chose, never one of its other variables (they may be keys). Empty for a built-in.
   */
  resumeEnv(id: string): Record<string, string> {
    return this.resumeVars.get(asHarnessId(id)) ?? {};
  }

  isAvailable(id: string): boolean {
    if (this.off.has(asHarnessId(id))) return false;
    return this.statuses.get(asHarnessId(id))?.available === true;
  }

  async shutdown(): Promise<void> {
    this.watch(0);
    await Promise.allSettled(this.list().map((a) => a.shutdown()));
  }
}
