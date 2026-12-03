import { createHmac } from "node:crypto";
import { hostname } from "node:os";
import { existsSync, promises as fs } from "node:fs";
import http from "node:http";
import type { Socket } from "node:net";
import path from "node:path";
import readline from "node:readline";
import { fileURLToPath } from "node:url";
import { createApp, RECENT_SESSIONS_PER_HARNESS } from "./app.js";
import { ChatManager } from "./chats/manager.js";
import { ModelCatalog } from "./model-catalog.js";
import { RoomManager } from "./boards/manager.js";
import { ConfigError, loadConfig, migrateStateDir, orchestrationLimits, orchestrationModelPolicy } from "./config.js";
import type { OrchestrationLimits } from "./orchestration/limits.js";
import type { ModelPolicy } from "./orchestration/model-policy.js";
import { liveOmpChildren } from "./harness/omp.js";
import { HarnessRegistry } from "./harness/registry.js";
import { hashPassword, loadCredentials, PasswordAuth } from "./auth.js";
import { cachedLanHosts, sampleLanHosts } from "./network.js";
import { loadOrCreateSecret, Security } from "./security.js";
import { GuestStore } from "./guests.js";

import { InviteStore, invitesFileOf } from "./grants.js";
import { bindFoldStores, flushFoldStores } from "./harness/jsonl.js";
import { embeddedVersion, extractEmbeddedExtensions, isEmbedded } from "./embedded.js";
import "./assets.gen.js";
import { installTui } from "./install-tui.js";
import { installService } from "./install-service.js";
import { desktopHelp, installDesktop, installDesktopIcon, runDesktop } from "./desktop-app.js";
import { ENDPOINT_FILE } from "../shared/desktop.js";
import { writeJson } from "./state-file.js";
import { clientCommand, runClient } from "./clients.js";
import { runDoctor } from "./doctor.js";
import { runMcpBridge } from "./mcp-bridge.js";
import { applyOneTimeSetup, gatherMcpSetup, renderSetup, setupJson, type ApplyResult } from "./mcp-setup.js";
import { runHeadlessCli } from "./cli-run.js";
import { SessionMarks, staleSessions, type SweepCandidate } from "./session-marks.js";
import { AgentStatuses } from "./agent-status.js";
import { ProjectConfigTrust } from "./project-config.js";
import { ResumeIntents, sessionsToResume } from "./resume-intent.js";
import { Handovers } from "./handover.js";
import { TerminalManager } from "./terminal.js";
import { Routines } from "./routines.js";
import { RoutineRuns } from "./routine-runs.js";
import { SideChats } from "./side-chats.js";
import { startDue } from "./routines-timer.js";
import { startDueHeartbeats } from "./heartbeat-runner.js";
import { Heartbeats } from "./heartbeats.js";
import { denyExpiredRoutineApprovals, failRoutineRun, resolveRoutineTarget, routineNote, runRoutine } from "./routine-runner.js";
import type { RoutineOutcome } from "../shared/protocol.js";
import { SessionOrder } from "./session-order.js";
import { AgentPresets } from "./agent-presets.js";
import { SavedPrompts } from "./saved-prompts.js";
import { ProjectIcons } from "./project-icons.js";
import { ReviewThreads } from "./review-threads.js";
import { SecondOpinions } from "./second-opinions.js";
import { Races, raceChatsFor } from "./races.js";
import { PrStacks } from "./stacks.js";
import { Limits } from "./limits.js";
import { Notifier, roomPushNote } from "./notify.js";
import { PresenceTable } from "./presence.js";
import { ThemeStore } from "./theme.js";
import { ThemeLibrary } from "./theme-library.js";
import { Herdr, herdrSocketPath } from "./herdr.js";
import { configDir, configEnv, herdrEnabled, meshEnabled, meshListen, migrateConfigDir, readUserConfig, THEMES_DIR, uiSettings, UserConfigError, type UserConfig } from "./user-config.js";
import { PeerManager } from "./mesh/manager.js";
import { syncPeersToConfig } from "./mesh/config-edit.js";
import { PinStore } from "./mesh/pins.js";
import { PeerPeersStore } from "./mesh/peer-store.js";
import { loadOrCreateIdentity } from "./mesh/identity.js";
import { AuditLog } from "./mesh/audit.js";
import { runPeerCli } from "./mesh/cli.js";
import { startMeshAttach, startMeshTls, meshApprovalQueue, meshInviteStore } from "./mesh/daemon.js";
import { TaskHost } from "./mesh/host.js";
import { TermHost } from "./mesh/terms.js";
import { PeerTerminals } from "./mesh/peer-terms.js";
import { Workspaces } from "./workspaces.js";
import { cleanupPastes } from "./paste-store.js";

const here = path.dirname(fileURLToPath(import.meta.url));
/** Bad settings (EX_CONFIG): retrying cannot help, so supervisors should not restart on it. */
const EXIT_CONFIG = 78;
/** One sweep settles at most this many sessions: a first run on a huge history writes one batch, not thousands. */
const MAX_SETTLE_PER_SWEEP = 500;

async function findRoot(): Promise<string> {
  let dir = here;
  for (let i = 0; i < 5; i++) {
    try {
      const pkg = JSON.parse(await fs.readFile(path.join(dir, "package.json"), "utf8")) as { name?: string };
      if (pkg.name === "awui") return dir;
    } catch {
      // keep walking up
    }
    dir = path.dirname(dir);
  }
  throw new Error("Cannot locate the awui package root");
}

/** config.yml's `herdr`, read again at most every two seconds, so the Settings dialog turns it on and off without a restart. */
function herdrSetting(dir: string | null, initial: Parameters<typeof herdrEnabled>[0]): () => boolean {
  let on = herdrEnabled(initial);
  let at = Date.now();
  return () => {
    if (Date.now() - at < 2000) return on;
    at = Date.now();
    try {
      on = herdrEnabled(readUserConfig(dir)?.config);
    } catch {
      // A config.yml broken since startup keeps the last good answer; startup logged the file's problems.
    }
    return on;
  };
}

/**
 * The whole user config, read again at most every two seconds, the way the
 * orchestration limits are: config.yml's `mesh:` block (the manager's peers and
 * policies) and its on/off switch apply without a restart, and a file broken
 * since startup keeps the last good answer.
 */
function meshSetting(dir: string | null, initial: UserConfig | undefined): () => UserConfig | undefined {
  let user = initial;
  let at = Date.now();
  return () => {
    if (Date.now() - at < 2000) return user;
    at = Date.now();
    try {
      user = readUserConfig(dir)?.config;
    } catch {
      // Startup logged the file's problems, and the last good answer is better than none.
    }
    return user;
  };
}

/**
 * config.yml's `orchestration:`, read again at most every two seconds: its numbers (depth, caps,
 * the wall clock, the call and wake budgets) and its on/off switch apply without a restart, the way
 * `herdr` does. A file broken since startup keeps the last good answer.
 */
interface OrchestrationSetting {
  (): OrchestrationLimits;
  modelPolicy(): ModelPolicy;
}
function orchestrationSetting(dir: string | null, initial: UserConfig | undefined): OrchestrationSetting {
  let limits = orchestrationLimits(initial);
  let policy = orchestrationModelPolicy(initial);
  let at = 0;
  const reload = () => {
    if (Date.now() - at >= 2000) {
      at = Date.now();
      try {
        const config = readUserConfig(dir)?.config;
        limits = orchestrationLimits(config);
        policy = orchestrationModelPolicy(config);
      } catch {
        // Startup logged the file's problems, and the last good answer is better than none.
      }
    }
  };
  const effective = () => { reload(); return limits; };
  effective.modelPolicy = () => { reload(); return policy; };
  return effective;
}

async function main(): Promise<void> {
  // In the binary there is no package root or dist tree on disk: the version is
  // baked in and the web bundle is embedded, so root/webDir only matter to the
  // source layout.
  const root = isEmbedded ? null : await findRoot();
  let settings: ReturnType<typeof readUserConfig> = null;
  let config;
  try {
    if (migrateConfigDir(process.env) === "moved") console.log(`  config: moved from agentwebui to ${configDir()}`);
    settings = readUserConfig(configDir());
    // Real environment variables win over config.yml; the password never enters process.env.
    config = loadConfig({ ...(settings ? configEnv(settings.config) : {}), ...process.env }, settings?.config);
  } catch (error) {
    if (error instanceof ConfigError || error instanceof UserConfigError) {
      console.error(`awui: ${error.message}`);
      process.exit(EXIT_CONFIG);
    }
    throw error;
  }
  if (migrateStateDir(config.stateDir) === "moved") console.log(`  state: moved from agent-web-ui to ${config.stateDir}`);
  // The binary's extension sources need to be real files for pi/omp's -e; write them before the adapters resolve them.
  await extractEmbeddedExtensions(config.stateDir);
  // Listing metadata folded last run is picked up where it ended, instead of parsing every session again.
  await bindFoldStores(config.stateDir);
  // Which settings the environment overrides (they beat config.yml), noted before the password leaves it.
  // The two provider keys are the tool-card normalizer's: the dialog says they are set, never what they are.
  const envSet = new Set(["PORT", "HOST", "AUTH_USERNAME", "AUTH_PASSWORD", "WORKSPACE_ROOTS", "ALLOWED_HOSTS", "ALLOWED_TAILSCALE_USERS", "AWUI_HERDR", "CMD_API_KEY", "TYPESAFE_API_KEY"].filter((n) => process.env[n] !== undefined));
  // The agents' shells inherit process.env; the password must not reach them.
  delete process.env.AUTH_PASSWORD;
  const herdr = new Herdr(herdrSocketPath(process.env, config.home, settings?.config.herdr_socket), herdrSetting(config.configDir, settings?.config));
  // A server started in a herdr pane must not hand that pane to its harness children: herdr's Claude Code
  // and Hermes hooks would report every chat's session as the pane's own.
  for (const name of ["HERDR_ENV", "HERDR_SOCKET_PATH", "HERDR_PANE_ID", "HERDR_WORKSPACE_ID", "HERDR_TAB_ID"]) delete process.env[name];
  if (settings) console.log(`  settings: ${settings.file}`);
  if (settings?.tightened) console.log(`  ${settings.file} holds a password; its mode is now 0600`);
  const pkg = { version: embeddedVersion ?? JSON.parse(await fs.readFile(path.join(root as string, "package.json"), "utf8")).version };
  const secret = await loadOrCreateSecret(config.stateDir);
  // Other devices (LAN via HOST=0.0.0.0, or Tailscale Serve) sign in with a
  // password; this machine never needs to.
  const remote = config.host === "0.0.0.0" || config.allowedHosts.length > 0;
  let password: PasswordAuth | undefined;
  if (config.login) {
    // Salt from the install secret: the same password keeps the same cookie
    // fingerprint, so a restart does not sign devices out; a new one does.
    const salt = createHmac("sha256", secret).update(`login-salt\0${config.login.username}`).digest().subarray(0, 16);
    password = new PasswordAuth(await hashPassword(config.login.username, config.login.password, salt));
  } else {
    try {
      password = new PasswordAuth(await loadCredentials(config.credentialsFile));
    } catch (error) {
      if (remote) {
        console.error(`awui: ${error instanceof Error ? error.message : String(error)}`);
        console.error(
          "awui: host 0.0.0.0 and allowed_hosts need a login for other devices (auth.username and auth.password in config.yml, or `npm run set-password`); refusing to start.",
        );
        process.exit(EXIT_CONFIG);
      }
    }
  }
  const security = new Security({
    port: config.port,
    allowedHosts: config.allowedHosts,
    allowedTailscaleUsers: config.allowedTailscaleUsers,
    secret,
    ...(password ? { password } : {}),
    ...(config.host === "0.0.0.0" ? { lanHosts: cachedLanHosts() } : {}),
    log: (m) => console.error(`awui: ${m}`),
    revokedFile: path.join(config.stateDir, "signed-out.json"),
  });
  await security.ready;
  const { workspaces, warnings } = await Workspaces.create(config.workspaceRoots, config.home);
  for (const w of warnings) console.error(`awui: ${w}`);
  if (workspaces.rootList.length === 0) {
    console.error("awui: no usable WORKSPACE_ROOTS");
    process.exit(EXIT_CONFIG);
  }
  const registry = HarnessRegistry.fromConfig(config);
  // The background check (config.yml's `harnesses.check_minutes`); Settings re-applies it on save. Only the server
  // watches: doctor and `setup mcp` build a registry of their own for one look.
  registry.watch(config.harnessPrefs.checkMinutes);
  for (const status of await registry.refreshStatus()) {
    const state = status.available ? `available (${status.versionDetail ?? status.version ?? "unknown version"})` : `unavailable: ${status.reason}`;
    console.log(`  ${status.displayName}: ${state}`);
    for (const w of status.warnings) console.log(`    warning: ${w}`);
    for (const [name, value] of Object.entries(status.overrides)) console.log(`    ${name}: ${value}`);
  }
  // Warm each harness's session listing now, so the first sidebar load does
  // not wait for it (a Hermes probe gateway alone takes ~2.4 s to start).
  for (const adapter of registry.list()) {
    if (registry.isAvailable(adapter.id)) void adapter.listRecentSessions(RECENT_SESSIONS_PER_HARNESS).catch(() => undefined);
  }
  const themeLog = (m: string) => console.error(`awui: ${m}`);
  // The library pick is read from config.yml on each request, so the Settings dialog's switch needs no restart;
  // a config.yml that no longer parses keeps theme.yml (startup already said why).
  const selectedTheme = () => {
    try {
      return uiSettings(readUserConfig(config.configDir)?.config).themeScheme;
    } catch {
      return null;
    }
  };
  const theme = new ThemeStore(config.themeFile, config.themeFileExplicit, themeLog, {
    library: new ThemeLibrary(config.configDir ? path.join(config.configDir, THEMES_DIR) : null, themeLog),
    selected: selectedTheme,
  });
  const active = await theme.get();
  console.log(`  theme: ${active.name ?? "built-in light/dark"}`);
  const manager = new ChatManager();
  // Chats' render tools always post back over loopback, even when the server
  // also serves the LAN: the page stays on the machine the project is on.
  manager.render = { baseUrl: `http://127.0.0.1:${config.port}` };
  // The orchestration tools call back the same way, for the same reason. Its limits (and its
  // on/off switch) come from config.yml, read again as it changes, so `enabled: false` leaves the
  // next child spawned with no tools at all and every call answering orch_off.
  const orchLimits = orchestrationSetting(config.configDir, settings?.config);
  manager.orchestration = { baseUrl: `http://127.0.0.1:${config.port}`, enabled: () => orchLimits().enabled };
  // The mesh's leader side: one manager for every configured peer, wired the way the
  // orchestration limits are (config.yml's `mesh:` re-read as it changes). Nothing here
  // touches the disk or spawns a link on its own: the identity loads on the first
  // connect, the pins file is read on its first use, and a link exists only while a
  // delegate_task names a peer. With the mesh off the manager sits inert and every
  // peer task is refused, exactly as if it were not wired.
  const userNow = meshSetting(config.configDir, settings?.config);
  // The mesh name the way the worker CLI spells it: config.yml's, else the hostname sanitized.
  const meshLocalName = () => userNow()?.mesh?.name ?? (hostname().replace(/[^A-Za-z0-9._-]/g, "-").slice(0, 64) || "awui");
  // Peers the UI or CLI added (P2) live in the state folder and merge with
  // config's, config winning on a name clash; read per call, so a `peer` CLI
  // write in another process lands on the next lookup without a restart.
  const meshSavedPeers = PeerPeersStore(path.join(config.stateDir, "mesh", "peers.json"));
  const meshPeers = new PeerManager({
    identity: () => loadOrCreateIdentity(config.stateDir),
    pins: PinStore(path.join(config.stateDir, "mesh", "pins.json")),
    config: () => userNow()?.mesh,
    enabled: () => meshEnabled(userNow(), process.env),
    localName: meshLocalName,
    savedPeers: () => meshSavedPeers.snapshot(),
    log: (m) => console.error(`awui: mesh: ${m}`),
  });
  // The mesh's target side (P1.5): while the mesh is on, this service also listens on a
  // local Unix socket that a peer's `serve-stdio` can attach to, so its tasks outlive the
  // SSH session that carried them. The same 2 s config re-read turns the socket on and off
  // without a restart; with the mesh off nothing listens, exactly as before.
  const meshLog = (m: string) => console.error(`awui: mesh: ${m}`);
  // One audit log and one TaskHost for both ways a peer reaches this service:
  // the same decisions, the same task ownership, whichever door they used.
  const meshAudit = new AuditLog(path.join(config.stateDir, "mesh", "audit.jsonl"), meshLog);
  const meshHost = new TaskHost({
    chats: manager,
    registry,
    // Through the server's own Workspaces: a mesh root must also sit inside this
    // server's workspace roots, so the target's UI never shows a chat in a folder
    // it would itself refuse to open.
    workspace: (real) => workspaces.open(real),
    clock: Date.now,
    log: meshLog,
    detachedTtlHours: () => userNow()?.mesh?.detached_ttl_hours ?? 24,
  });
  // The service's own interactive terminals: one manager for local PTYs and, through
  // the mesh hook, terminals a create request opens on a peer (P3). It sits before the
  // daemons only because the terminal host below is served over their links.
  const terminals = new TerminalManager({ peerTerms: new PeerTerminals({ manager: meshPeers }) });
  // P3 §1: the daemon's shared terminal host. A peer's terminal outlives the link that
  // opened it, replays to a reattaching one, and is closed after an hour detached.
  const meshTerms = new TermHost({ manager: terminals, clock: Date.now, log: meshLog });
  const meshAttach = startMeshAttach({
    env: process.env,
    stateDir: config.stateDir,
    identity: () => loadOrCreateIdentity(config.stateDir),
    name: meshLocalName,
    pins: PinStore(path.join(config.stateDir, "mesh", "pins.json")),
    audit: meshAudit,
    registry,
    config: () => userNow()?.mesh,
    enabled: () => meshEnabled(userNow(), process.env),
    home: config.home,
    saved: () => meshSavedPeers.snapshot(),
    host: meshHost,
    terms: meshTerms,
    log: meshLog,
  });
  // The mesh's direct TLS listener (P2): while `mesh.listen` names an address,
  // the same service also answers peers over TLS 1.3 — the same serve loop, the
  // same per-call policy, no forced ceiling (a TLS link's trust is its pin).
  // Off unless mesh.listen is set; the same 2 s poll turns it on and off.
  const meshTls = startMeshTls({
    stateDir: config.stateDir,
    identity: () => loadOrCreateIdentity(config.stateDir),
    name: meshLocalName,
    pins: PinStore(path.join(config.stateDir, "mesh", "pins.json")),
    audit: meshAudit,
    registry,
    config: () => userNow()?.mesh,
    enabled: () => meshEnabled(userNow(), process.env),
    home: config.home,
    saved: () => meshSavedPeers.snapshot(),
    host: meshHost,
    terms: meshTerms,
    listen: () => meshListen(userNow()),
    log: meshLog,
  });
  const marks = await SessionMarks.open(config.stateDir);
  const agentStatuses = await AgentStatuses.open(path.join(config.stateDir, "agent-status.json"));
  const projectConfigTrust = await ProjectConfigTrust.open(path.join(config.stateDir, "project-config-trust.json"));
  const resumeIntents = await ResumeIntents.open(config.stateDir);
  const handovers = await Handovers.open(config.stateDir);
  const routines = await Routines.open(config.stateDir);
  const routineRuns = await RoutineRuns.open(config.stateDir, routines);
  // Side chats' records: which parent session each child belongs to, so a reopened parent finds
  // its children again and every ordinary list keeps a discarded one hidden.
  const sideChats = await SideChats.open(config.stateDir);
  const heartbeats = await Heartbeats.open(config.stateDir);

  // Scheduled runs: every 30 seconds, start whatever is due. The store claims a
  // routine before it starts, so overlapping ticks cannot run one twice; a failure
  // is logged and the routine's next slot is its retry.
  const routineTimer = setInterval(() => {
    void startDue(
      routines,
      async (routine) => {
        const markOutcome = (id: string, outcome: RoutineOutcome, detail: string | null) => routines.markOutcome(id, outcome, detail);
        // A bot routine runs on the bot's own harness; a room routine posts into its room.
        // Either may refuse to resolve (an unknown bot, room, or harness): the slot is
        // recorded failed and the throw keeps the timer's own failure line.
        let target;
        try {
          target = await resolveRoutineTarget(routine, {
            getBot: (id) => boards.getBot(id),
            adapterFor: async (harnessId) => {
              const adapter = registry.get(harnessId);
              if (!adapter) throw new Error(`no ${harnessId} adapter`);
              if (!(await registry.available(adapter.id))) throw new Error(`${adapter.displayName} is unavailable right now`);
              return adapter;
            },
            workspaceFor: (id) => workspaces.get(id),
          });
        } catch (error) {
          await failRoutineRun(routine, routineRuns, { markOutcome }, error instanceof Error ? error.message : String(error));
          throw error;
        }
        // A run is quiet: its chat is the routine's, and only a run that ends with something
        // to say posts a note (its verdict and its session are kept in routine-runs.json).
        const ran = await runRoutine(routine, target.workspace, target.adapter, manager, {
          runs: routineRuns,
          markOutcome,
          post: (r, chat, text) => routineNote(notifier, r, chat, text),
          bot: target.bot,
          memoryText: (botId) => boards.memoryText(botId),
          roomPost: async (roomId, text) => {
            await boards.postMessage(roomId, { text, mentions: [] });
            return { roomName: (await boards.roomSnapshot(roomId)).room.name };
          },
          budgetGate: async () => {
            const reason = await boards.checkRoutineBudgets({ botId: routine.botId ?? null, roomId: routine.roomId ?? null });
            return reason === null ? { ok: true } as const : { ok: false, reason } as const;
          },
        });
        if (ran.chat) {
          // Where the session came from, once the harness has assigned one: the sidebar's
          // hide toggle needs it after this process is gone, and no client can set it.
          if (ran.chat.sessionId) void marks.setOrigin(ran.chat.sessionId, "routine").catch((error: unknown) => console.error(`awui: could not record a routine's session: ${error instanceof Error ? error.message : String(error)}`));
          return { outcome: "launched" };
        }
        if (ran.run?.outcome === "posted") {
          // A room routine posted its prompt: the room's turn runs on its own from here.
          console.log(`awui: routine "${routine.name}" ${ran.run.detail ?? "posted into its room"}`);
          return { outcome: "posted", detail: ran.run.detail };
        }
        // Skipped before any chat: the precheck said there is nothing to do. The slot
        // is used up either way (the claim above said so), and the list says why.
        console.log(`awui: routine "${routine.name}" skipped: ${ran.detail ?? "precheck failed"}`);
        return { outcome: "skipped", detail: ran.detail };
      },
      Date.now(),
      (routine, error) => console.error(`awui: routine "${routine.name}" did not start: ${error instanceof Error ? error.message : String(error)}`),
    );
    // Routine approvals never expire silently: a harness that gave up on its own timeout while
    // the run still waits gets its fail-closed denial now (the run history records why when it
    // settles), instead of a card that can never be answered.
    for (const chat of manager.list()) {
      if (chat.status === "disposed" || !routineRuns.ownsChat(chat.chatId)) continue;
      void denyExpiredRoutineApprovals(chat).catch((error: unknown) => console.error(`awui: could not deny an expired routine approval: ${error instanceof Error ? error.message : String(error)}`));
    }
    // Agent heartbeats sweep on the same tick: a beat whose target session is gone is
    // recorded skipped, so a vanished scheduler neither spins nor respawns itself.
    void startDueHeartbeats(heartbeats, registry, manager, Date.now(), (line) => console.log(`awui: heartbeat ${line}`), notifier).catch((error: unknown) => console.error(`awui: heartbeat sweep failed: ${error instanceof Error ? error.message : String(error)}`));
  }, 30_000);
  routineTimer.unref();
  // Settling by age: config.yml's settle_after_days settles sessions nobody has touched for
  // that long, so a year of routine nights does not pile up in the sidebar. The harness has the
  // veto: a session with a live chat here is not stale, whatever its file says, and neither is
  // one already pinned, archived, settled, or snoozed.
  let settleTimer: NodeJS.Timeout | null = null;
  if (config.settleAfterDays > 0) {
    const settleDays = config.settleAfterDays;
    const sweep = async (): Promise<void> => {
      const candidates: SweepCandidate[] = [];
      for (const adapter of registry.list().filter((a) => registry.isAvailable(a.id))) {
        try {
          for (const session of await adapter.listRecentSessions(RECENT_SESSIONS_PER_HARNESS)) {
            if (manager.liveChatFor(adapter.id, session.nativeId)) continue;
            candidates.push({ id: `${adapter.id}:${session.nativeId}`, updatedAt: session.updatedAt ? session.updatedAt.toISOString() : null });
          }
        } catch {
          // A harness that cannot list right now keeps its sessions: they are not old, just unread.
        }
      }
      const stale = staleSessions(candidates, marks, settleDays).slice(0, MAX_SETTLE_PER_SWEEP);
      if (stale.length > 0) await marks.setMany(stale, { settled: true });
    };
    const first = setTimeout(() => void sweep().catch((error: unknown) => console.error(`awui: could not settle old sessions: ${error instanceof Error ? error.message : String(error)}`)), 60_000);
    first.unref();
    settleTimer = setInterval(() => void sweep().catch((error: unknown) => console.error(`awui: could not settle old sessions: ${error instanceof Error ? error.message : String(error)}`)), 60 * 60_000);
    settleTimer.unref();
  }
  await cleanupPastes().catch(() => undefined);
  const pasteCleanupTimer = setInterval(() => void cleanupPastes().catch(() => undefined), 24 * 60 * 60_000);
  pasteCleanupTimer.unref();
  // The start screen's model answers, shared with the app's models route: after listen, the saved ones are
  // refreshed behind startup so a restart names a model at the first look (model-catalog.ts, warmSaved).
  const modelCatalog = new ModelCatalog(path.join(config.stateDir, "model-catalog.json"));
  const order = await SessionOrder.open(config.stateDir);
  const prompts = await SavedPrompts.open(config.stateDir);
  const projectIcons = await ProjectIcons.open(config.stateDir, config.home);
  const agentPresets = await AgentPresets.open(config.stateDir);
  const reviewThreads = await ReviewThreads.open(config.stateDir);
  const secondOpinions = await SecondOpinions.open(config.stateDir);
  const races = await Races.open(config.stateDir, raceChatsFor(manager));
  const prStacks = await PrStacks.open(config.stateDir, workspaces);
  const limits = await Limits.open(registry, config.stateDir);
  limits.warm();
  const notifier = await Notifier.open(config.stateDir, (m) => console.error(`awui: ${m}`));
  const presence = PresenceTable.inMemory();
  // Board rooms: load their durable state before any route exists, and mark
  // work interrupted by the previous process as interrupted (nothing paid resumes).
  const boards = new RoomManager({
    registry,
    workspaces,
    chats: manager,
    stateDir: config.stateDir,
    log: (m) => console.error(`awui: boards: ${m}`),
    // The daily all-bots caps come from config.yml's `orchestration:` block, read again as it
    // changes, so a new number applies without a restart.
    dailyBudgets: () => ({ maxCost: orchLimits().dailyBotCostMax, maxInvocations: orchLimits().dailyBotInvocationsMax }),
    // The room's own notes respect presence like a chat's do (app.ts).
    notify: (note) => {
      if (presence.viewed({ roomId: note.roomId })) return;
      void notifier.notify(roomPushNote(note));
    },
  });
  await boards.start();
  const lanUrls = config.host === "0.0.0.0" ? sampleLanHosts().ipv4.map((ip) => `http://${ip}:${config.port}/`) : [];
  const pairingUrls = [...lanUrls, ...config.allowedHosts.map((h) => `https://${h}/`)];
  const webDir = process.env.AWUI_WEB_DIR ?? (root === null ? null : path.join(root, "dist", "web"));
  const app = await createApp({
    version: pkg.version,
    home: config.home,
    registry,
    manager,
    modelCatalog,
    workspaces,
    security,
    theme,
    pairingUrls,
    webDir,
    configDir: config.configDir,
    herdr,
    marks,
    agentStatuses,
    projectConfigTrust,
    resumeIntents,
    handovers,
    routines,
    routineRuns,
    sideChats,
    order,
    prompts,
    projectIcons,
    agentPresets,
    reviewThreads,
    secondOpinions,
    races,
    prStacks,
    limits,
    notifier,
    presence,
    boards,
    checkpointsDir: path.join(config.stateDir, "checkpoints"),
    guests: new GuestStore(path.join(config.stateDir, "guest-sessions.json")),
    pages: boards.pageStore,
    stateDir: config.stateDir,
    invites: new InviteStore(invitesFileOf(config.stateDir)),
    orchestrationLimits: orchLimits,
    orchestrationModelPolicy: orchLimits.modelPolicy,
    orchestrationPeers: {
      manager: meshPeers,
      enabled: () => meshEnabled(userNow(), process.env),
      chats: () => userNow()?.mesh?.chats ?? "lead-only",
      maxRemoteTasks: () => userNow()?.mesh?.max_remote_tasks ?? 8,
      // The owner's half of the same mesh: peers added from a chat go to the
      // same peers.json the Settings dialog writes, and can be moved into
      // config.yml when that file is a plain one this process may rewrite.
      admin: {
        saved: meshSavedPeers,
        localName: meshLocalName,
        syncConfig: (names?: string[]) => syncPeersToConfig(config.configDir, meshSavedPeers, names),
      },
      // Every add and pairing attempt leaves a line the owner can read in `awui peer log`.
      audit: meshAudit,
    },
    // The owner-facing half of the same mesh (P2 §4): the Settings dialog's
    // Peers routes, over the same pins, peers, policies, and host tasks the
    // daemons serve — one store pair either way, so a card raised over TLS and
    // a button in the dialog answer the same queue.
    mesh: {
      enabled: () => meshEnabled(userNow(), process.env),
      name: meshLocalName,
      identity: () => loadOrCreateIdentity(config.stateDir),
      pins: PinStore(path.join(config.stateDir, "mesh", "pins.json")),
      saved: meshSavedPeers,
      config: () => userNow()?.mesh,
      listen: () => meshListen(userNow()),
      host: meshHost,
      // Finding #2: the service's shared terminal host, so the owner's own
      // Peers view lists and kills the PTYs peers opened here.
      terms: meshTerms,
      approvals: () => meshApprovalQueue(),
      invites: () => meshInviteStore(),
      peers: meshPeers,
      audit: meshAudit,
      notify: (note) => {
        void notifier.notify(note);
      },
      log: meshLog,
    },
    // Finished chats nobody has looked at for this long get their harness child parked; opening
    // the chat again resumes the same native session. 0 (config.yml unset) is off.
    ...(config.hibernateAfterMinutes > 0 ? { hibernateAfterMs: config.hibernateAfterMinutes * 60_000 } : {}),
    terminals,
    settings: {
      configDir: config.configDir,
      running: {
        port: config.port,
        host: config.host === "0.0.0.0" ? "0.0.0.0" : "127.0.0.1",
        username: settings?.config.auth?.username ?? "",
        password: settings?.config.auth?.password ?? null,
        workspaceRoots: config.workspaceRoots,
        allowedHosts: config.allowedHosts,
        allowedTailscaleUsers: config.allowedTailscaleUsers,
        // The ACP agents the registry was built with: a saved change to them waits for a restart.
        acpAgents: JSON.stringify(config.acp),
        // The harnesses' launch the registry was built with (command, args, variables): a saved change waits for a restart.
        harnessLaunch: JSON.stringify(config.launch),
        harnessInstances: JSON.stringify(config.instances),
      },
      envSet,
      credentialsFile: config.credentialsFile,
      // systemd sets INVOCATION_ID for its services; the unit restarts on any exit.
      canRestart: Boolean(process.env.INVOCATION_ID),
      home: config.home,
    },
    ...(process.env.AWUI_HEARTBEAT_MS ? { heartbeatMs: Number(process.env.AWUI_HEARTBEAT_MS) } : {}),
  });

  const server = http.createServer(app);
  const sockets = new Set<Socket>();
  server.on("connection", (socket) => {
    sockets.add(socket);
    socket.once("close", () => sockets.delete(socket));
  });
  server.on("error", (error: NodeJS.ErrnoException) => {
    if (error.code === "EADDRINUSE") {
      console.error(`awui: port ${config.port} on 127.0.0.1 is already in use. Stop the other process or set PORT.`);
    } else {
      console.error(`awui: cannot listen: ${error.message}`);
    }
    process.exit(1);
  });
  // A server on a configured port other than 4783 is invisible to a port scan of
  // the defaults, so it says where it is. A stale file after a crash is fine: the
  // reader still asks the port who it is (src/shared/desktop.ts, parseEndpoint).
  const endpointFile = path.join(config.stateDir, ENDPOINT_FILE);
  server.listen(config.port, config.host, () => {
    void writeJson(endpointFile, { port: config.port, host: config.host, pid: process.pid, version: pkg.version, startedAt: new Date().toISOString() });
    console.log(`awui ${pkg.version} listening on http://${config.host}:${config.port}`);
    console.log(`Local: http://127.0.0.1:${config.port}/ (no sign-in on this machine)`);
    for (const url of lanUrls) console.log(`LAN:   ${url}`);
    for (const h of config.allowedHosts) console.log(`Serve: https://${h}/`);
    if (password && remote) {
      console.log(`  other devices sign in as "${password.username}" (${config.login ? "AUTH_PASSWORD" : "npm run set-password"})`);
    }
    if (lanUrls.length > 0) {
      console.log("  warning: LAN access is plain HTTP; the password and chats are not encrypted on the network. Prefer Tailscale.");
    }
    if (webDir !== null && !existsSync(path.join(webDir, "index.html"))) {
      console.log("  (no built UI found; run `npm run build`, or use `npm run dev`)");
    }
  });

  // The start screen names a model at the first look after a restart: the saved answers for the projects
  // looked at last are refreshed behind startup, one harness at a time, never holding the server's start.
  // With nothing saved, the first workspace root's project is filled in; a harness that is down is noted once.
  void modelCatalog.warmSaved(
    registry.list().filter((adapter) => registry.isAvailable(adapter.id)),
    {
      fallbackCwd: workspaces.rootList[0] ?? config.home,
      onError: (error) => console.error(`awui: could not warm the model catalog: ${error instanceof Error ? error.message : String(error)}`),
    },
  );

  let stopping = false;
  const shutdown = async (signal: string) => {
    if (stopping) return;
    stopping = true;
    console.log(`awui: ${signal}, shutting down`);
    // A stuck harness child (one that ignores SIGTERM, or whose exit never
    // surfaces) must not hold the process: this is systemd's Restart=always
    // unit, and a wedged stop leaves it deactivated until the stop timeout.
    // Bound the whole teardown; whatever is left is reaped with the process.
    // Not unref'd — the exit below would race a detached timer.
    const force = setTimeout(() => {
      console.log(`awui: shutdown hit its deadline; forcing exit`);
      process.exit(0);
    }, 5_000);
    clearInterval(routineTimer);
    clearInterval(pasteCleanupTimer);
    if (settleTimer) clearInterval(settleTimer);
    server.close();
    // The attach socket and the TLS listener go down with the service: no peer link outlives its own shutdown.
    meshAttach.stop();
    meshTls.stop();
    // Peer terminals die with the service exactly as host tasks do.
    await meshTerms.shutdown().catch(() => undefined);
    if (app.locals.prWatchStore) await app.locals.prWatchStore.stop();
    terminals.shutdown();
    for (const socket of sockets) socket.destroy();
    try {
      // A chat that is running right now loses its child with this process: record the intent
      // to carry on, so the first open after the restart sends "Resume working." once.
      const running = sessionsToResume(manager.list());
      if (running.length > 0) await resumeIntents.markMany(running).catch(() => undefined);
      // Rooms first: their schedulers may still reach chats the manager is about to close.
      await boards.shutdown();
      await manager.shutdown();
      await registry.shutdown();
      await flushFoldStores().catch(() => undefined);
      // A shell that ignored the hang-up still gets its SIGKILL: wait out the grace (it ran alongside the work above).
      await terminals.drain().catch(() => undefined);
    } finally {
      clearTimeout(force);
    }
    await fs.rm(endpointFile, { force: true }).catch(() => undefined);
    const left = liveOmpChildren();
    console.log(`awui: stopped (omp children left: ${left})`);
    process.exit(0);
  };
  // A stray rejection (a write that failed, a child's pipe that broke) is logged, not fatal: one failure
  // in a side feature must not take every live chat down with the server.
  process.on("unhandledRejection", (reason) => {
    console.error(`awui: unhandled rejection: ${reason instanceof Error ? (reason.stack ?? reason.message) : String(reason)}`);
  });
  process.on("SIGINT", () => void shutdown("SIGINT"));
  process.on("SIGTERM", () => void shutdown("SIGTERM"));
}


const MCP_SETUP_HELP = `awui setup mcp [--json] [--apply [harness]] [--yes]

Prints how awui's own tools (render_html, delegate_task, …) reach each harness's
chats: automatic, per chat, or one entry in the harness's own config.

  --json             the same data, for scripts
  --apply [harness]  run the one-time step with the harness's own command (today:
                     Hermes), after asking; --yes answers the question for scripts
  --yes, -y          do not ask, only with --apply
  --help, -h         this help

Nothing here edits a harness's config: --apply runs the command that harness itself
provides, and an entry already there is never overwritten.`;

/** Ask before running a one-time step; null means there is no terminal to ask on. */
function askToRun(output: NodeJS.WriteStream = process.stdout): (() => Promise<boolean>) | null {
  if (!process.stdin.isTTY) return null;
  return () =>
    new Promise<boolean>((resolve) => {
      const rl = readline.createInterface({ input: process.stdin, output });
      rl.question("Run it? [y/N] ", (answer) => {
        rl.close();
        resolve(/^y(es)?$/i.test(answer.trim()));
      });
    });
}

/**
 * `awui setup mcp [--json] [--apply [harness]] [--yes]`: the per-harness report on how
 * awui's own tools reach a chat, and with `--apply` the harness's own one-time command
 * (today only Hermes has one). Read-only otherwise, and no model is called either way.
 */
async function runSetup(args: string[]): Promise<number> {
  if (args[0] !== "mcp") {
    console.error(`awui setup: expected \`mcp\`${args[0] ? `, not \`${args[0]}\`` : ""}\n\n${MCP_SETUP_HELP}`);
    return 64;
  }
  let json = false;
  let yes = false;
  let apply = false;
  let only: string | null = null;
  const rest = args.slice(1);
  for (let i = 0; i < rest.length; i++) {
    const word = rest[i]!;
    if (word === "--json") json = true;
    else if (word === "--yes" || word === "-y") yes = true;
    else if (word === "--help" || word === "-h") {
      console.log(MCP_SETUP_HELP);
      return 0;
    } else if (word === "--apply") {
      apply = true;
      const next = rest[i + 1];
      if (next !== undefined && !next.startsWith("-")) {
        only = next;
        i++;
      }
    } else {
      console.error(`awui setup mcp: unknown option: ${word}\n\n${MCP_SETUP_HELP}`);
      return 64;
    }
  }
  let config;
  try {
    const settings = readUserConfig(configDir());
    config = loadConfig({ ...(settings ? configEnv(settings.config) : {}), ...process.env }, settings?.config);
  } catch (error) {
    if (error instanceof ConfigError || error instanceof UserConfigError) {
      console.error(`awui setup mcp: ${error.message}`);
      return EXIT_CONFIG;
    }
    throw error;
  }
  const registry = HarnessRegistry.fromConfig(config);
  const statuses = await registry.refreshStatus();
  const report = await gatherMcpSetup({
    harnesses: statuses.map((s) => ({ id: s.id, displayName: s.displayName, available: s.available })),
    // The Hermes adapter's own command: config.yml's `harnesses.hermes.command`, else HERMES_BIN, else `hermes`.
    hermesBin: registry.get("hermes")?.cliCommand ?? "hermes",
  });
  if (!apply) {
    console.log(json ? setupJson(report) : renderSetup(report));
    return 0;
  }
  const targets = report.entries.filter((entry) => entry.kind === "one-time" && entry.installed && (only === null || entry.harnessId === only));
  if (only !== null && targets.length === 0) {
    console.error(`awui setup mcp: ${only} needs no one-time setup here (or is not installed)`);
    return 64;
  }
  if (targets.length === 0) {
    // Under --json, stdout is the report and nothing else: the sentence would make it unreadable.
    if (json) console.log("[]");
    else console.log("Nothing to set up: every installed harness is given awui's tools per chat.");
    return 0;
  }
  const ask = yes ? async () => true : askToRun(json ? process.stderr : process.stdout);
  // A step's own progress lines are notes, not the report: with --json they go to stderr so a script
  // reading stdout gets one JSON document.
  const log = json ? (line: string) => console.error(line) : (line: string) => console.log(line);
  const results: Array<ApplyResult & { harnessId: string }> = [];
  for (const entry of targets) {
    results.push({ harnessId: entry.harnessId, ...(await applyOneTimeSetup(entry, { log, ask })) });
  }
  if (json) console.log(JSON.stringify(results, null, 2));
  return results.every((result) => result.ok) ? 0 : 1;
}
/** awui's CLI surface. Beyond the subcommands, a few flags; everything else is env or config.yml. */
const HELP = `awui ${embeddedVersion ?? ""} — local web UI for coding agents

Usage:
  awui [flags]           Run the web UI + API (default)
  awui tui [options]     atui, awui in the terminal (also \`atui\`; awui tui --help)
  awui tern [options]    awui drawn natively in a Tern pane (also awui --tern; awui tern --help)
  awui doctor [--json]   Check the setup (config, harnesses, state folder, port) and print a report; exit 1 on a problem
  awui run "<prompt>"    Start a chat on a running server and print its id (--wait prints the answer; run --help)
  awui send <chatId> "<prompt>"  Send another prompt to a chat that is open there
  awui wait <chatId>     Wait for that chat's run to settle and print its answer [--timeout <seconds>]
  awui chats [--json]    List the chats open on the running server
  awui inspect <chatId>  Print one chat's state (status, counts, the last answer) [--json]
  awui logs <chatId>     Print a chat's transcript, one item per line [--tail <n>] [--json]
  awui attach <sessionId> --harness <id> --project <path>
                         Resume a session from the sidebar's list as a live chat here
  awui desktop [args]    The optional desktop app (Electron): attaches to a running server, or starts one
                         [--install-icon: add it to the application menu (~/.local/share/applications)]
  awui install tui       Put the \`atui\` command on the PATH (~/.local/bin/atui, a link to this awui)
  awui install desktop   Put the \`awui-desktop\` command on the PATH (~/.local/bin, a link to the built app)
  awui install service   Install the binary for autostart: ~/.local/bin (with atui) + systemd on Linux/macOS,
                         a logon Scheduled Task on Windows
                         [--link symlinks it instead of copying (POSIX only), for a dev checkout]
  awui peer status       The mesh's state here: on/off, this node's id and key, pins (awui peer --help)
  awui peer add <name>   First contact: pin a configured peer's key (TOFU, asked; --yes for scripts)
  awui peer accept <name> --policy <p>   On the target: pin a pending caller under a policy
  awui peer serve-stdio [--peer <name>] [--policy <p>]   The worker end of a mesh link (SSH/docker)
  awui peer ls/cat <name> <path>   A folder or file on a paired peer (tasks <name>: its live tasks)
  awui peer bootstrap <ssh-dest> [--run]   The setup commands a worker machine needs (with --run: over ssh, asked)
  awui setup mcp         What each harness needs before awui's own tools reach its chats; --apply runs a one-time step
  awui mcp               awui's orchestration MCP server on stdio, for a harness config that names a program (Hermes)

Flags:
  --port <n>             Listen port (default 4783; env PORT)
  --host <addr>          127.0.0.1 (this machine) or 0.0.0.0 (LAN, sign-in) (env HOST)
  --state-dir <path>     State folder (default $XDG_STATE_HOME/awui; env AWUI_STATE_DIR)
  --version              Print version and exit
  --help                 This help
`;

/** Parse the small flag set into env overrides; unknown flags fail loudly instead of silently serving. */
function parseFlags(argv: string[]): { port?: string; host?: string; stateDir?: string; link?: boolean; help?: boolean; version?: boolean } | string {
  const out: { port?: string; host?: string; stateDir?: string; link?: boolean; help?: boolean; version?: boolean } = {};
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i]!;
    const take = (k: "port" | "host" | "stateDir") => {
      const v = argv[++i];
      if (v === undefined) throw new Error(`${a} needs a value`);
      out[k] = v;
    };
    try {
      if (a === "--port" || a === "-p") take("port");
      else if (a === "--host") take("host");
      else if (a === "--state-dir") take("stateDir");
      else if (a === "--link") out.link = true;
      else if (a === "--help" || a === "-h") out.help = true;
      else if (a === "--version" || a === "-v") out.version = true;
      else if (a.startsWith("-")) throw new Error(`unknown flag: ${a}`);
      // A stray word is a mistyped command (`awui instal tui`): say so rather than start serving.
      else throw new Error(`unknown command: ${a}`);
    } catch (e) {
      return e instanceof Error ? e.message : String(e);
    }
  }
  return out;
}

/** A client (`awui tui`, `awui tern`, the binary as `atui`), `awui doctor`, `awui install tui|service`, or flags that run the web server; anything else is a usage error. */
const args = process.argv.slice(2);
// First: the binary linked as `atui` hands atui every argument, `doctor` and `install` included.
const client = clientCommand(args, process.argv0);
if (client) {
  // The clients take their own options (--url, --harness, --resume, --chat), not the server's.
  runClient(client.client, client.args, { binary: isEmbedded, version: embeddedVersion }).catch((error: unknown) => {
    console.error(`awui: ${error instanceof Error ? error.message : String(error)}`);
    process.exit(1);
  });
} else if (args[0] === "doctor") {
  runDoctor(args.slice(1)).then(
    (code) => process.exit(code),
    (error: unknown) => {
      console.error(`awui: ${error instanceof Error ? error.message : String(error)}`);
      process.exit(1);
    },
  );
} else if (args[0] === "run" || args[0] === "send" || args[0] === "wait" || args[0] === "chats" || args[0] === "inspect" || args[0] === "logs" || args[0] === "attach") {
  // The headless CLI (cli-run.ts): a client of a server that is already running, so it starts no harness.
  runHeadlessCli(args, { env: process.env, out: (line) => process.stdout.write(`${line}\n`), err: (line) => process.stderr.write(`${line}\n`) }).then(
    (code) => process.exit(code),
    (error: unknown) => {
      console.error(`awui: ${error instanceof Error ? error.message : String(error)}`);
      process.exit(1);
    },
  );
} else if (args[0] === "peer") {
  // The mesh peer commands (mesh/cli.ts): pairing, tests, revocation, and the
  // worker's stdio end. Pinning asks on a terminal; a pipe or a script must say --yes.
  const ask = process.stdin.isTTY
    ? (question: string) =>
        new Promise<string>((resolve) => {
          const rl = readline.createInterface({ input: process.stdin, output: process.stdout });
          rl.question(question, (answer) => {
            rl.close();
            resolve(answer);
          });
        })
    : undefined;
  runPeerCli(args.slice(1), {
    env: process.env,
    out: (line) => process.stdout.write(`${line}\n`),
    // `awui peer cat` writes a peer file's bytes exactly, with no newline added.
    write: (chunk) => process.stdout.write(chunk),
    err: (line) => process.stderr.write(`${line}\n`),
    ...(ask ? { ask } : {}),
  }).then(
    (code) => process.exit(code),
    (error: unknown) => {
      console.error(`awui peer: ${error instanceof Error ? error.message : String(error)}`);
      process.exit(1);
    },
  );
} else if (args[0] === "setup") {
  // `awui setup mcp`: what each harness needs before awui's own tools reach its chats.
  // Read-only unless --apply, which runs the harness's own command after asking.
  runSetup(args.slice(1)).then(
    (code) => process.exit(code),
    (error: unknown) => {
      console.error(`awui setup: ${error instanceof Error ? error.message : String(error)}`);
      process.exit(1);
    },
  );
} else if (args[0] === "mcp") {
  // awui's orchestration MCP server on this process's stdio, for a harness whose own
  // config names a program (Hermes). Inert without a chat's two variables, by design.
  runMcpBridge().catch((error: unknown) => {
    console.error(`awui mcp: ${error instanceof Error ? error.message : String(error)}`);
    process.exit(1);
  });
} else if (args[0] === "desktop") {
  // The optional Electron app: the one this binary carries, else one installed or
  // built here. Started detached, so this command returns and the app outlives it.
  // `--install-icon` is this command's own flag; everything else goes to the app.
  let stateDir = "";
  try {
    stateDir = loadConfig().stateDir;
  } catch (error) {
    console.error(`awui desktop: ${error instanceof Error ? error.message : String(error)}`);
    process.exit(EXIT_CONFIG);
  }
  const rest = args.slice(1);
  if (rest.includes("--help") || rest.includes("help")) {
    await desktopHelp({ stateDir });
    process.exit(0);
  }
  const wantsIcon = rest.includes("--install-icon");
  const work = wantsIcon ? installDesktopIcon({ stateDir }) : runDesktop({ args: rest.filter((a) => a !== "--install-icon"), stateDir });
  work.catch((error: unknown) => {
    console.error(`awui desktop: ${error instanceof Error ? error.message : String(error)}`);
    process.exit(1);
  });
} else if (args[0] === "install" && args[1] !== "tui" && args[1] !== "service" && args[1] !== "desktop") {
  console.error(`awui install: expected \`tui\`, \`service\` or \`desktop\`${args[1] ? `, not \`${args[1]}\`` : ""}\n\n${HELP}`);
  process.exit(64);
} else if (args[0] === "install") {
  const what = args[1] as string;
  const rest = args.slice(2);
  const flags = parseFlags(rest);
  if (typeof flags === "string") {
    console.error(`awui install ${what}: ${flags}`);
    process.exit(64);
  }
  const link = flags.link === true;
  // process.env first, so a state folder set there is the one installed into; --state-dir wins.
  const config = loadConfig({ ...process.env, ...(flags.stateDir ? { AWUI_STATE_DIR: flags.stateDir } : {}) });
  if (what === "service") {
    installService({ link }).catch((error: unknown) => {
      console.error(`awui: ${error instanceof Error ? error.message : String(error)}`);
      process.exit(1);
    });
  } else if (what === "desktop") {
    installDesktop({ stateDir: config.stateDir }).catch((error: unknown) => {
      console.error(`awui install desktop: ${error instanceof Error ? error.message : String(error)}`);
      process.exit(1);
    });
  } else {
    installTui(config.stateDir).catch((error: unknown) => {
      console.error(`awui: ${error instanceof Error ? error.message : String(error)}`);
      process.exit(1);
    });
  }
} else {
  const flags = parseFlags(args);
  if (typeof flags === "string") {
    console.error(`awui: ${flags}\n\n${HELP}`);
    process.exit(64);
  }
  if (flags.help) {
    console.log(HELP);
    process.exit(0);
  }
  if (flags.version) {
    console.log(embeddedVersion ?? "dev");
    process.exit(0);
  }
  // Flags become env so a flag matches its documented precedence (it beats config.yml, loses to a real env var).
  if (flags.port && process.env.PORT === undefined) process.env.PORT = flags.port;
  if (flags.host && process.env.HOST === undefined) process.env.HOST = flags.host;
  if (flags.stateDir && process.env.AWUI_STATE_DIR === undefined) process.env.AWUI_STATE_DIR = flags.stateDir;
  main().catch((error: unknown) => {
    console.error(`awui: fatal: ${error instanceof Error ? error.message : String(error)}`);
    process.exit(1);
  });
}
