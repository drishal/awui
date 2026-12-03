import { mkdtempSync, mkdirSync } from "node:fs";
import { rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { randomBytes } from "node:crypto";
import http from "node:http";
import type { AddressInfo } from "node:net";
import request from "supertest";
import { createApp } from "../../src/server/app.js";
import { hashPassword, PasswordAuth } from "../../src/server/auth.js";
import { ChatManager } from "../../src/server/chats/manager.js";
import { RoomManager } from "../../src/server/boards/manager.js";
import { FakeAdapter } from "../../src/server/harness/fake.js";
import type { HarnessAdapter } from "../../src/server/harness/types.js";
import { HarnessRegistry } from "../../src/server/harness/registry.js";
import type { Herdr } from "../../src/server/herdr.js";
import type { DeviceHost } from "../../src/server/device-host.js";
import { Security } from "../../src/server/security.js";
import { PressureMonitor } from "../../src/server/pressure.js";
import type { InteractionRequest, PushNote } from "../../src/shared/protocol.js";
import { ThemeStore } from "../../src/server/theme.js";
import { ThemeLibrary } from "../../src/server/theme-library.js";
import { readUserConfig, THEMES_DIR, uiSettings } from "../../src/server/user-config.js";
import { Workspaces } from "../../src/server/workspaces.js";
import { SessionMarks } from "../../src/server/session-marks.js";
import { TerminalManager } from "../../src/server/terminal.js";
import { Limits } from "../../src/server/limits.js";
import { DEFAULT_ORCHESTRATION_LIMITS, type OrchestrationLimits } from "../../src/server/orchestration/limits.js";
import { SecondOpinions } from "../../src/server/second-opinions.js";
import { SideChats } from "../../src/server/side-chats.js";
import type { RoutineRuns } from "../../src/server/routine-runs.js";
import type { ResumeIntents } from "../../src/server/resume-intent.js";
import { ApprovalQueue } from "../../src/server/mesh/approvals.js";
import { AuditLog } from "../../src/server/mesh/audit.js";
import { loadOrCreateIdentity } from "../../src/server/mesh/identity.js";
import { InviteStore } from "../../src/server/mesh/pairing.js";
import { PeerPeersStore } from "../../src/server/mesh/peer-store.js";
import { PinStore } from "../../src/server/mesh/pins.js";
import { TaskHost } from "../../src/server/mesh/host.js";
import type { TermHost } from "../../src/server/mesh/terms.js";
import type { PeerManager } from "../../src/server/mesh/manager.js";
import type { MeshConfig } from "../../src/server/user-config.js";
import { Notifier } from "../../src/server/notify.js";
import { PinnedPages } from "../../src/server/pinned-pages.js";
export const USER = "alice";
export const PASS = "correct horse battery";

export function tempDir(prefix = "awui-"): string {
  return mkdtempSync(path.join(tmpdir(), prefix));
}


export interface TestApp {
  app: Awaited<ReturnType<typeof createApp>>;
  /** Listening server: cookies are bound to host:port, so reuse one port. */
  server: http.Server;
  port: number;
  close(): Promise<void>;
  manager: ChatManager;
  registry: HarnessRegistry;
  root: string;
  project: string;
  security: Security;
  fake: FakeAdapter;
  boards: RoomManager;
  /** The subscription limits the app reports. */
  limits: Limits;
  stateDir: string;
  workspaces: Workspaces;
  /** The session marks (in memory unless a test passes its own): a test tags a session here, as the server's wiring would. */
  marks: SessionMarks;
  boardNotes: Array<{ kind: PushNote["kind"]; roomId: string; title: string; body: string; request?: InteractionRequest }>;
  /** The side-chat records this app runs over (a test can restart the app over the same store). */
  sideChats: SideChats;
  /** Every note the app raised: an approval's, a finished run's, a side approval's. */
  notifier: Notifier;
  /** The mesh handles a `mesh:` option built: its stores and host, the app's own notifier (a peer chat's ask note), and every note its routes raised. */
  mesh?: {
    pins: ReturnType<typeof PinStore>;
    approvals: ApprovalQueue;
    invites: InviteStore;
    host: TaskHost;
    /** The app's notifier, so a test can read a peer-owned chat's ask note (notifier.since(0)). */
    notifier: Notifier;
    /** The notes the mesh routes raised themselves (ask approvals). */
    notes: Array<Omit<PushNote, "id" | "at">>;
  };
}

export async function makeTestApp(options: {
  /** Extra real adapters for custom-ACP fixtures (not a mock: discovery still runs). */
  /** Smoke tests with a real adapter only omit the stock fakes; default unit tests keep them. */
  includeFakes?: boolean;
  extraHarnesses?: HarnessAdapter[];
  allowedHosts?: string[];
  allowedTailscaleUsers?: string[];
  /** Configure a login so other devices can sign in. */
  withPassword?: boolean;
  /** Hostnames treated as this machine's LAN addresses (HOST=0.0.0.0). */
  lanHosts?: string[];
  themeFile?: string | null;
  chunkDelayMs?: number;
  /** How long the fake harness takes to resume a stored session (the restart-resume tests). */
  fakeResumeDelayMs?: number;
  heartbeatMs?: number;
  /** Watch the room-level notes the manager sends (in place of ordinary per-chat news). */
  onBoardNote?: (note: { kind: PushNote["kind"]; roomId: string; title: string; body: string; request?: InteractionRequest }) => void;
  /** Fake B cannot store past turns (as Hermes and Claude Code): handoffs to it are briefings. */
  fakeBBriefOnly?: boolean;
  /** The fake harness takes this long to stop a run (the stop-timeout test). */
  fakeStopDelayMs?: number;
  /** How long a handoff's briefing writer may run before the summary from code goes instead. */
  handoffWriterTimeoutMs?: number;
  /** How long a repeat of a handoff with the same Idempotency-Key waits for the first. */
  handoffWaitMs?: number;
  /** How long a parent's finished delegated tasks gather before one report wakes it (the server's default is 2.5 s). */
  wakeCoalesceMs?: number;
  /** Serve the Settings routes over a config.yml in this test's own settings folder. */
  withSettings?: boolean;
  /** A built web folder to serve (the compressed static assets); null in most tests. */
  webDir?: string;
  /** Keep file checkpoints (in this test's own folder). */
  withCheckpoints?: boolean;
  /** Start tests needing a real PTY lifecycle; shuts down in close(). */
  withTerminal?: boolean;
  /** Herdr's panes (a stand-in socket's); none otherwise, whatever herdr runs on this machine. */
  herdr?: Herdr;
  /** Device hosts (the fake in tests); none otherwise, so the devices route answers 404. */
  deviceHosts?: DeviceHost[];
  /** The orchestration surface's limits, over the built-in defaults (config.yml's `orchestration:`). */
  orchestrationLimits?: Partial<OrchestrationLimits>;
  /** The mesh peers a delegation may name (manager.ts); absent leaves peer tasks refused. */
  orchestrationPeers?: NonNullable<Parameters<typeof createApp>[0]["orchestrationPeers"]>;
  /** The routines' run history, when a test drives a routine itself (in memory otherwise). */
  routineRuns?: RoutineRuns;
  /** The side-chat records, when a test reopens the app over the same store (this app's own state folder otherwise). */
  sideChats?: SideChats;
  /** The session marks, when a test tags a session itself (in memory otherwise). */
  marks?: SessionMarks;
  /** A temporary settings folder whose config.yml this server alone reads; absent stays isolated. */
  configDir?: string;
  /** The sessions a previous process left running, when a test drives the resume itself. */
  /** The sessions a previous process left running, when a test drives the resume itself. */
  resumeIntents?: ResumeIntents;
  /**
   * The mesh's owner-facing routes (mesh/routes.ts): absent leaves /api/mesh
   * answering 404, as in most tests. The stores live in this app's state
   * folder; pass your own host or queue to drive one a link opened.
   */
  mesh?: {
    /** mesh.enabled as the server reads it; default off, so the routes answer mesh_off. */
    enabled?: () => boolean;
    /** config.yml's `mesh:` block, read at each use; the policies an Accept may name come from it. */
    config?: () => MeshConfig | undefined;
    /** The host whose tasks the routes read; a fresh one over this app's chats when absent. */
    host?: TaskHost;
    /** The terminal host whose peer terminals the terms routes list and kill (finding #2); none when absent. */
    terms?: TermHost;
    /** The ask-approval queue; a fresh one when absent. */
    approvals?: ApprovalQueue;
    /** The invite store; a fresh one when absent. */
    invites?: InviteStore;
    /** The leader side the Test button dials; null (the default) leaves that route 501. */
    peers?: PeerManager | null;
    /** Where the routes' notes go; captured on TestApp.mesh.notes when absent. */
    onNote?: (note: Omit<PushNote, "id" | "at">) => void;
  };
} = {}): Promise<TestApp> {
  const root = tempDir();
  const project = path.join(root, "proj");
  mkdirSync(project);
  const registry = new HarnessRegistry();
  for (const adapter of options.extraHarnesses ?? []) registry.register(adapter);
  const fake = new FakeAdapter({ chunkDelayMs: options.chunkDelayMs ?? 2, ...(options.fakeResumeDelayMs ? { resumeDelayMs: options.fakeResumeDelayMs } : {}), ...(options.fakeStopDelayMs ? { stopDelayMs: options.fakeStopDelayMs } : {}) });
  if (options.includeFakes !== false) registry.register(fake);
  if (options.includeFakes !== false) registry.register(new FakeAdapter({ id: "fake-b", displayName: "Fake B", capabilities: { supportsSteer: false, supportsRewind: false, supportsPermissionMode: false, supportsResumeCommand: false, ...(options.fakeBBriefOnly ? { supportsHandoff: false } : {}) } }));
  await registry.refreshStatus();
  const { workspaces } = await Workspaces.create([root], root);
  // In memory, and the test's to fill: `limits.report({ …, limited: true })` makes a harness limited.
  const limits = Limits.inMemory(registry);
  // The orchestration limits this app runs under, as config.yml's `orchestration:` block would set them.
  const orchLimits: OrchestrationLimits = { ...DEFAULT_ORCHESTRATION_LIMITS, ...options.orchestrationLimits };
  const orchestrationLimits = () => orchLimits;
  const lan = options.lanHosts ? new Set(options.lanHosts) : null;
  const security = new Security({
    port: 4783,
    allowedHosts: options.allowedHosts ?? [],
    allowedTailscaleUsers: options.allowedTailscaleUsers ?? [],
    secret: randomBytes(32),
    ...(options.withPassword ? { password: new PasswordAuth(await hashPassword(USER, PASS)) } : {}),
    ...(lan ? { lanHosts: () => lan } : {}),
  });
  const manager = new ChatManager();
  const stateDir = path.join(root, ".state");
  const pages = PinnedPages.open(stateDir);
  const sideChats = options.sideChats ?? (await SideChats.open(stateDir));
  const marks = options.marks ?? SessionMarks.inMemory();
  const terminals = options.withTerminal ? new TerminalManager() : undefined;
  const boardNotes: TestApp["boardNotes"] = [];
  const boards = new RoomManager({
    registry,
    workspaces,
    chats: manager,
    stateDir,
    log: () => undefined,
    pages,
    // Tests with custom orchestration limits get the same daily caps a config.yml change would give.
    dailyBudgets: () => ({ maxCost: orchLimits.dailyBotCostMax, maxInvocations: orchLimits.dailyBotInvocationsMax }),
    notify: (note) => {
      boardNotes.push(note);
      options.onBoardNote?.(note);
    },
  });
  await boards.start();
  // The mesh's owner-facing half (P2 §4): only when a test asks for it, with the
  // same real stores the routes would use in a service — pins, peers.json, the
  // audit log, and (unless the test passes its own) a host over this app's
  // chats, so a task a link opened is answerable through /api/mesh.
  let mesh: TestApp["mesh"];
  let meshDeps: Parameters<typeof createApp>[0]["mesh"];
  // The app's own notifier: a test reads the notes a chat's news raised (an approval, a finished run).
  const notifier = Notifier.inMemory();
  if (options.mesh) {
    const pins = PinStore(path.join(stateDir, "mesh", "pins.json"));
    const approvals = options.mesh.approvals ?? new ApprovalQueue();
    const invites = options.mesh.invites ?? new InviteStore();
    const host =
      options.mesh.host ??
      new TaskHost({
        chats: manager,
        registry,
        workspace: async (real) => workspaces.open(real),
        clock: Date.now,
        log: () => undefined,
        detachedTtlHours: () => 24,
      });
    // The same notifier, given to the mesh deps so a peer-owned chat's ask note is read here too.
    const notes: Array<Omit<PushNote, "id" | "at">> = [];
    mesh = { pins, approvals, invites, host, notifier, notes };
    meshDeps = {
      enabled: options.mesh.enabled ?? (() => false),
      name: () => "test-box",
      identity: () => loadOrCreateIdentity(stateDir),
      pins,
      saved: PeerPeersStore(path.join(stateDir, "mesh", "peers.json")),
      config: options.mesh.config ?? (() => undefined),
      listen: () => null,
      host,
      ...(options.mesh.terms !== undefined ? { terms: options.mesh.terms } : {}),
      approvals: () => approvals,
      invites: () => invites,
      peers: options.mesh.peers ?? null,
      audit: new AuditLog(path.join(stateDir, "mesh", "audit.jsonl"), () => undefined),
      notify: options.mesh.onNote ?? ((note) => { notes.push(note); }),
      log: () => undefined,
    };
  }
  const app = await createApp({
    version: "test",
    home: root,
    registry,
    manager,
    workspaces,
    security,
    // The theme library sits beside the test's own config.yml (configDir), never the developer's.
    theme: new ThemeStore(options.themeFile ?? null, options.themeFile != null, () => undefined, {
      library: new ThemeLibrary(options.configDir ? path.join(options.configDir, THEMES_DIR) : null),
      selected: () => {
        try {
          return uiSettings(readUserConfig(options.configDir ?? null)?.config).themeScheme;
        } catch {
          return null;
        }
      },
    }),
    pairingUrls: [],
    webDir: options.webDir ?? null,
    heartbeatMs: options.heartbeatMs ?? 20_000,
    ...(options.configDir !== undefined ? { configDir: options.configDir } : { configDir: null }),
    // Nothing samples the machine in a test: the app under test gets a quiet monitor.
    pressure: new PressureMonitor(),
    stateDir,
    pages,
    secondOpinions: await SecondOpinions.open(stateDir),
    sideChats,
    marks,
    orchestrationLimits,
    limits,
    ...(options.handoffWriterTimeoutMs !== undefined ? { handoffWriterTimeoutMs: options.handoffWriterTimeoutMs } : {}),
    ...(options.handoffWaitMs !== undefined ? { handoffWaitMs: options.handoffWaitMs } : {}),
    ...(options.wakeCoalesceMs !== undefined ? { orchestrationWakeCoalesceMs: options.wakeCoalesceMs } : {}),
    ...(options.orchestrationPeers ? { orchestrationPeers: options.orchestrationPeers } : {}),
    ...(meshDeps ? { mesh: meshDeps } : {}),
    notifier,
    ...(options.routineRuns ? { routineRuns: options.routineRuns } : {}),
    ...(options.resumeIntents ? { resumeIntents: options.resumeIntents } : {}),
    ...(terminals ? { terminals } : {}),
    boards,
    ...(options.herdr ? { herdr: options.herdr } : {}),
    ...(options.deviceHosts ? { deviceHosts: options.deviceHosts } : {}),
    ...(options.withCheckpoints ? { checkpointsDir: path.join(root, ".state", "checkpoints") } : {}),
    ...(options.withSettings
      ? {
          settings: {
            configDir: options.configDir ?? path.join(root, "settings"),
            running: { port: 4783, host: "127.0.0.1" as const, username: "", password: null, workspaceRoots: [root], allowedHosts: [], allowedTailscaleUsers: [], acpAgents: "[]" },
            envSet: new Set<string>(),
            credentialsFile: path.join(root, "credentials.json"),
            canRestart: false,
            home: root,
          },
        }
      : {}),
    log: () => undefined,
  });
  const server = http.createServer(app);
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const port = (server.address() as AddressInfo).port;
  manager.render = { baseUrl: `http://127.0.0.1:${port}` };
  manager.orchestration = { baseUrl: `http://127.0.0.1:${port}`, enabled: () => orchLimits.enabled };
  const close = async () => {
    terminals?.shutdown();
    await boards.shutdown();
    await manager.shutdown();
    server.closeAllConnections();
    await new Promise<void>((resolve) => server.close(() => resolve()));
    // The root was created by this fixture. Its resources are closed before removal; other agents' roots are untouched.
    await rm(root, { recursive: true, force: true, maxRetries: 10, retryDelay: 50 });
  };
  return { app, server, port, close, manager, registry, root, project, security, fake, limits, boards, stateDir, workspaces, marks, boardNotes, sideChats, notifier, ...(mesh ? { mesh } : {}) };
}

/** A supertest agent on this machine: local requests need no sign-in. */
export async function signedIn(t: TestApp) {
  const agent = request.agent(t.server);
  return Object.assign(agent, { cookie: "" });
}

export interface SseMessage {
  id?: number;
  event: string;
  data: unknown;
}

/** Minimal SSE reader for tests. */
export function openSse(t: TestApp, chatId: string, cookie: string, lastEventId?: number, resource?: string) {
  const messages: SseMessage[] = [];
  const url = resource ?? `/api/chats/${chatId}/events`;
  let ended = false;
  const query = lastEventId !== undefined ? `?lastEventId=${lastEventId}` : "";
  const req = http.get(
    { host: "127.0.0.1", port: t.port, path: `${url}${query}`, headers: { cookie } },
    (res) => {
      let buf = "";
      res.setEncoding("utf8");
      res.on("data", (chunk: string) => {
        buf += chunk;
        let idx: number;
        while ((idx = buf.indexOf("\n\n")) >= 0) {
          const raw = buf.slice(0, idx);
          buf = buf.slice(idx + 2);
          const msg: SseMessage = { event: "message", data: null };
          let data = "";
          for (const line of raw.split("\n")) {
            if (line.startsWith("id: ")) msg.id = Number(line.slice(4));
            else if (line.startsWith("event: ")) msg.event = line.slice(7);
            else if (line.startsWith("data: ")) data += line.slice(6);
          }
          if (data) {
            msg.data = JSON.parse(data);
            messages.push(msg);
          }
        }
      });
      res.on("end", () => {
        ended = true;
      });
    },
  );
  req.on("error", () => {
    ended = true;
  });
  const chatEvents = () => messages.filter((m) => m.event === "chat").map((m) => m.data as { type: string } & Record<string, unknown>);
  return {
    messages,
    chatEvents,
    get ended() {
      return ended;
    },
    lastId: () => [...messages].reverse().find((m) => m.id !== undefined)?.id,
    close: () => req.destroy(),
    async waitFor(predicate: () => boolean, timeoutMs = 8000): Promise<void> {
      const start = Date.now();
      while (!predicate()) {
        if (Date.now() - start > timeoutMs) throw new Error("timed out waiting for SSE condition");
        await new Promise((r) => setTimeout(r, 10));
      }
    },
  };
}
