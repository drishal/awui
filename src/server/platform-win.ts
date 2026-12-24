// Native-Windows support. One home for every decision that differs between
// POSIX and a native Windows host (process.platform === "win32"), so the rest
// of the server never branches on process.platform itself.
//
// Why the branches exist:
//  - Node's spawn() runs only native executables on Windows. An npm-installed
//    CLI (pi, claude) is a `<name>.cmd` batch file in the npm prefix, which
//    CreateProcess rejects with EINVAL since Node's CVE-2024-27980 fix unless
//    a shell interprets it. Native binaries (omp.exe, bun.exe, git.exe, python)
//    spawn directly. So only a command that on win32 spells a `.cmd`/`.bat` is
//    wrapped in the command interpreter; everything else is spawned as-is.
//  - There is no SIGTERM/SIGKILL on Windows. child.kill() maps to
//    TerminateProcess for a direct child, but a `.cmd` shim spawns the real
//    node.exe below it and TerminateProcess on the shim leaves that tree alive.
//    `taskkill /PID <pid> /T /F` kills the whole tree, matching the ladder.
//  - XDG base dirs (~/.config, ~/.local/state) are POSIX, and Windows shells
//    are cmd/PowerShell, not bash/sh/zsh/fish.
import { execFile, spawn, spawnSync, type ChildProcess, type ChildProcessWithoutNullStreams, type SpawnOptions } from "node:child_process";
import { accessSync } from "node:fs";
import path from "node:path";
import { envForSpawn } from "./direnv.js";

export const IS_WINDOWS = process.platform === "win32";

/** Where user settings live by default: XDG_CONFIG_HOME always wins, then the platform base. */
function configBase(env: NodeJS.ProcessEnv, home: string): string {
  if (env.XDG_CONFIG_HOME) return env.XDG_CONFIG_HOME;
  if (IS_WINDOWS) return env.APPDATA ?? path.join(home, "AppData", "Roaming");
  return path.join(home, ".config");
}

/** Where running state lives by default: XDG_STATE_HOME always wins, then the platform base. */
function stateBase(env: NodeJS.ProcessEnv, home: string): string {
  if (env.XDG_STATE_HOME) return env.XDG_STATE_HOME;
  if (IS_WINDOWS) return env.LOCALAPPDATA ?? path.join(home, "AppData", "Local");
  return path.join(home, ".local", "state");
}

/** Default awui config dir (~/.config/awui, or %APPDATA%\awui). */
export function defaultConfigDir(env: NodeJS.ProcessEnv, home: string): string {
  return path.join(configBase(env, home), "awui");
}

/** Default awui state dir with the platform base (~/.local/state/awui, or %LOCALAPPDATA%\awui). */
export function defaultStateDir(env: NodeJS.ProcessEnv, home: string): string {
  return path.join(stateBase(env, home), "awui");
}

/** cmd.exe's metacharacters, each escaped with a caret (cross-spawn's set). */
const CMD_META = /([()\][%!^"`<>&|;, *?])/g;

/** The shim's path on a cmd line: every metacharacter (spaces too) caret-escaped, no quotes. */
function cmdCommand(command: string): string {
  return command.replace(CMD_META, "^$1");
}

/**
 * One argument on a cmd line that runs an npm `.cmd` shim, the way cross-spawn
 * escapes it. First the C runtime's rules, which the node.exe at the end of the
 * shim parses with: backslashes before a quote or the end are doubled and an
 * inner quote becomes \". Then every cmd metacharacter is caret-escaped, and
 * escaped again, because the shim hands its arguments on through `%*`, which
 * cmd reads a second time. Quoting alone is not enough: cmd takes no backslash
 * escape and expands %VAR% inside quotes, so a path holding `&` or `%` would
 * otherwise break the line or run part of it.
 */
function cmdArg(arg: string): string {
  const quoted = `"${arg.replace(/(?=(\\+?)?)\1"/g, '$1$1\\"').replace(/(?=(\\+?)?)\1$/, "$1$1")}"`;
  return quoted.replace(CMD_META, "^$1").replace(CMD_META, "^$1");
}

/** The `cmd /d /s /c` argv that runs a batch shim: /s strips the outer quotes and runs the line inside verbatim. */
function cmdLine(shim: string, args: string[]): [string, string[]] {
  const line = [cmdCommand(shim), ...args.map(cmdArg)].join(" ");
  return [process.env.ComSpec ?? "cmd.exe", ["/d", "/s", "/c", `"${line}"`]];
}

export interface ExecResult {
  stdout: string;
  stderr: string;
}

/** cmd.exe escaping, exported for tests. */
export { cmdArg, cmdCommand };

/**
 * On Windows, turn the command the adapters were given into what Node can
 * actually start plus the interpreter prefix.
 *
 * A POSIX run is unchanged. On Windows:
 *  - a command spelled as a path or with an explicit extension spawns as-is
 *    (omp.exe) or, if it is a `.cmd`/`.bat`, through `cmd /d /s /c`;
 *  - a bare name (`pi`, `claude`) is searched on PATH with the batch-shim
 *    extensions first. npm-global CLIs install only a `.cmd` beside a POSIX
 *    launch script with no extension; that bare `pi` file is not executable by
 *    CreateProcess, so we prefer `<dir>\pi.cmd` and wrap it in cmd. A native
 *    `.exe` (omp) is found without an extension by libuv, so it stays as-is.
 *
 * Returns `[argv0, prefix]` where argv0 is what to spawn and prefix is any
 * leading args (the cmd switches + built line) before the caller's real args.
 * Exported for tests.
 */
export function resolveWin(command: string, args: string[]): [string, string[]] {
  const hasSep = /[/\\]/.test(command) || /^[A-Za-z]:/.test(command);
  if (hasSep || /\.[A-Za-z0-9]+$/.test(command)) {
    // Explicit path or extension: .cmd/.bat need the interpreter, .exe runs bare.
    if (/\.(cmd|bat)$/i.test(command)) return cmdLine(command, args);
    return [command, []];
  }
  // Bare name: prefer the .cmd shim, since that is what npm writes on Windows.
  const pathExt = (process.env.PATHEXT ?? ".COM;.EXE;.BAT;.CMD").split(";").map((e) => e.toUpperCase());
  const dirs = (process.env.PATH ?? "").split(path.delimiter).filter(Boolean);
  for (const dir of dirs) {
    for (const ext of [".CMD", ".BAT"].filter((e) => pathExt.includes(e))) {
      const shim = path.join(dir, command + ext);
      try {
        accessSync(shim);
        return cmdLine(shim, args);
      } catch {
        /* not here */
      }
    }
  }
  // No .cmd shim on PATH: leave the name to libuv (finds a native .exe).
  return [command, []];
}

/**
 * Where an adapter's base environment carries config.yml's `harnesses.<id>.env`, the owner's own variables for that
 * harness, so spawnHarness can lay them over a project's direnv diff. A symbol key rides along every `{ ...env }`
 * copy an adapter makes (spread copies enumerable symbols) and never reaches a child (Node builds a child's
 * environment from string keys only).
 */
const HARNESS_ENV = Symbol.for("awui.harnessEnv");

/**
 * The environment a harness's children start from: `base` with `own` laid over it, and `own` pinned so a project's
 * .envrc cannot move it (a `CLAUDE_CONFIG_DIR` that chose an account must hold in every project). Per-chat tool
 * credentials still win over it: config.yml refuses those four names.
 */
export function withHarnessEnv(base: NodeJS.ProcessEnv, own: Readonly<Record<string, string>>): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = { ...base, ...own };
  Object.defineProperty(env, HARNESS_ENV, { value: { ...own }, enumerable: true });
  return env;
}

function harnessEnvOf(env: NodeJS.ProcessEnv | undefined): Readonly<Record<string, string>> | undefined {
  return env ? ((env as Record<symbol, unknown>)[HARNESS_ENV] as Record<string, string> | undefined) : undefined;
}

/** The six names awui mints per chat for its own tool extensions: render_html, orchestration, and the catalogue paths the extensions read at load. */
export const PER_CHAT_ENV_KEYS = ["AWUI_RENDER_TOKEN", "AWUI_RENDER_URL", "AWUI_RENDER_TOOLS_FILE", "AWUI_ORCH_TOKEN", "AWUI_ORCH_URL", "AWUI_ORCH_TOOLS_FILE"] as const;

/**
 * Applies one chat's own tool credentials to a child environment. `toolEnv` is the
 * per-chat values alone (`OpenChatRequest.toolEnv`), never `{ ...process.env, ...toolEnv }`:
 * a merged object cannot tell this chat's token from one the server inherited, and
 * that inherited one is exactly how another chat's endpoint reached every child.
 * An absent value is deleted rather than inherited. Mutates and returns `env`.
 */
export function applyPerChatToolEnv(env: NodeJS.ProcessEnv, toolEnv?: NodeJS.ProcessEnv): NodeJS.ProcessEnv {
  for (const key of PER_CHAT_ENV_KEYS) {
    const value = toolEnv?.[key];
    if (value === undefined) delete env[key];
    else env[key] = value;
  }
  // Only ever set, never cleared: a person may turn pi-book off themselves.
  if (toolEnv?.PI_BOOK !== undefined) env.PI_BOOK = toolEnv.PI_BOOK;
  return env;
}

/**
 * The spawn site for every harness child. On POSIX this is spawn() with the
 * project's direnv diff applied: a .envrc the user allowed (in the child's cwd
 * or a parent) gives the harness the same environment a terminal there would.
 * The diff wins over adapters' copied process.env, which may describe another
 * project's shell. Intentional per-chat additions (the render credentials) are
 * applied after it, never as a source of stale project variables. Every adapter must
 * first run applyPerChatToolEnv over its raw toolEnv, since by the time an env reaches
 * here it is already merged with the server's own; this site repeats the per-chat-key rule
 * on both platforms so a `.envrc` or the server's shell can never add one.
 * On Windows a bare npm CLI (pi, claude) resolves to its `.cmd` shim and runs
 * through the command interpreter, since CreateProcess cannot execute a batch
 * file directly; a native `.exe` (omp) or an explicit path spawns as-is.
 */
export function spawnHarness(command: string, args: string[], opts: SpawnOptions): ChildProcessWithoutNullStreams {
  if (!IS_WINDOWS) {
    // direnv is POSIX-first; on Windows there is nothing to merge.
    const dir = typeof opts.cwd === "string" ? opts.cwd : process.cwd();
    const spawnEnv = { ...process.env, ...(opts.env ?? {}) };
    // A project's .envrc is not a per-chat credential channel: its own AWUI_* never reach
    // the child, whatever the server's shell inherited.
    const projectEnv = applyPerChatToolEnv({ ...envForSpawn(dir).env });
    // Only what the project changes: the rest is the server's own environment again, and laying that
    // over the adapter's would undo every variable the adapter set (its agent folder, a test's HOME).
    for (const name of Object.keys(projectEnv)) if (projectEnv[name] === process.env[name]) delete projectEnv[name];
    const env = { ...spawnEnv, ...projectEnv };
    // PATH is special: it both locates the harness binary (which the project's direnv
    // env doesn't know about — pi lives in ~/.pi/agent/bin, only on the server's PATH)
    // and selects the project's tools. Prepend the project's PATH entries so its tools
    // (nightly cargo, MinGW) win and the binary still resolves from the inherited tail.
    if (projectEnv.PATH && spawnEnv.PATH) env.PATH = `${projectEnv.PATH}:${spawnEnv.PATH}`;
    // The owner's variables for this harness (config.yml's `harnesses.<id>.env`) win over the project's.
    Object.assign(env, harnessEnvOf(opts.env));
    // The caller's per-chat values win, and an absent one is removed rather than inherited
    // from the server's own shell. `opts.env` must already be an adapter's per-chat env
    // (applyPerChatToolEnv over the raw OpenChatRequest.toolEnv): a merged object cannot
    // tell the chat's own token from the server's, and that inherited one is the leak.
    applyPerChatToolEnv(env, opts.env);
    opts = { ...opts, env };
  }
  if (IS_WINDOWS) {
    // No direnv on Windows, so the caller's env is the only source; the same per-chat names
    // are taken from it and never inherited from the server's shell.
    opts = { ...opts, env: applyPerChatToolEnv({ ...process.env, ...(opts.env ?? {}) }, opts.env) };
    const [argv0, prefix] = resolveWin(command, args);
    // resolveWin already folded the real args into the cmd line when it wrapped. That line is escaped for cmd
    // already, so Node must pass it verbatim: its own quoting would wrap it again and /s would strip the wrong quotes.
    if (prefix.length > 0) return spawn(argv0, prefix, { ...opts, windowsVerbatimArguments: true }) as ChildProcessWithoutNullStreams;
    return spawn(argv0, args, opts) as ChildProcessWithoutNullStreams;
  }
  return spawn(command, args, opts) as ChildProcessWithoutNullStreams;
}

/**
 * The version/discovery probe counterpart to spawnHarness: the adapters run
 * `execFile(cli, ["--version"])` to decide a harness is installed, which hits
 * the same Windows batch-shim EINVAL. Same shell-only-for-.cmd rule.
 *
 * `closeStdin` ends the child's stdin at once, for a CLI that would otherwise
 * wait on a prompt: with an open pipe and no answer it hangs until the timeout,
 * where a closed one takes its own default (Hermes's `Save config anyway? [Y/n]`).
 */
export function execHarness(
  command: string,
  args: string[],
  opts: { timeout?: number; env?: NodeJS.ProcessEnv; maxBuffer?: number; closeStdin?: boolean },
): Promise<ExecResult> {
  let resolve!: (r: ExecResult) => void;
  let reject!: (e: Error) => void;
  const promise = new Promise<ExecResult>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  const finish = (error: Error | null, stdout: string, stderr: string) => {
    if (error) reject(error);
    else resolve({ stdout, stderr });
  };
  const { closeStdin, ...execOpts } = opts;
  const started = IS_WINDOWS
    ? (() => {
        const [argv0, prefix] = resolveWin(command, args);
        // A wrapped line is already escaped for cmd: Node passes it verbatim (see spawnHarness).
        return execFile(argv0, prefix.length > 0 ? prefix : args, { encoding: "utf8", ...execOpts, ...(prefix.length > 0 ? { windowsVerbatimArguments: true } : {}) }, finish);
      })()
    : execFile(command, args, { encoding: "utf8", ...execOpts }, finish);
  if (closeStdin) started.stdin?.end();
  return promise;
}

/**
 * Kill a harness child and, on Windows, its whole tree. POSIX is the caller's
 * SIGTERM→SIGKILL ladder. Windows has no signals for this, and a batch shim's
 * real process sits below the shim, so the tree kill goes through taskkill.
 */
export function killChildTree(child: ChildProcessWithoutNullStreams): void {
  const pid = child.pid;
  if (pid === undefined) return;
  if (IS_WINDOWS) {
    try {
      spawnSync("taskkill.exe", ["/PID", String(pid), "/T", "/F"], { stdio: "ignore" });
      return; // taskkill is the tree kill; nothing further to escalate to
    } catch {
      /* fall through to a direct kill */
    }
  }
  try {
    child.kill("SIGKILL");
  } catch {
    /* already gone */
  }
}

/** One graceful stop, portable: the caller's timer escalates to killChildTree. */
export function terminateHarnessChild(child: ChildProcessWithoutNullStreams): void {
  if (child.pid === undefined) return;
  try {
    // On Windows child.kill() is TerminateProcess for a native child; for a
    // batch shim it ends only the shim, so the escalation timer must reach the
    // tree (killChildTree), which is why it is the ladder's second rung.
    child.kill("SIGTERM");
  } catch {
    /* already gone */
  }
}

// ---- Owned harness process groups (POSIX) ----------------------------------
//
// A harness child (Pi, omp, Claude, Codex, ACP, Hermes's stdio, OpenCode's server) is
// spawned as its own session and process group with `detached: true` on POSIX, so the
// whole group — the wrapper and every grandchild that stayed in it (MCP servers, tool
// children) — can be signalled and waited on. The server keeps the ChildProcess and
// its group id in this private record; no unref, because a group we own must be
// drained. Positive IDs are the group id; negative ones on POSIX mean a whole group.

export interface OwnedHarnessChild {
  readonly child: ChildProcessWithoutNullStreams;
  /** The group id the child leads on POSIX; undefined on Windows (taskkill /T is the tree kill). */
  readonly pgid?: number;
  /** The pid the child was spawned with, kept so a reused pid is never signalled. */
  readonly pid?: number;
}

/** Every owned harness child still alive, by ChildProcess: what termination is keyed on. */
const ownedHarnesses = new Map<ChildProcessWithoutNullStreams, OwnedHarnessChild>();
/** Coalesced termination promises: repeated requests share the one teardown. */
const ownedTerminations = new Map<ChildProcessWithoutNullStreams, Promise<void>>();
let ownedExitHookInstalled = false;

function ownedRecordOf(child: ChildProcess): OwnedHarnessChild | undefined {
  for (const [candidate, record] of ownedHarnesses) {
    if (candidate === child) return record;
  }
  return undefined;
}

/** Whether `pid` is still a live process (ESRCH means gone). A reused pid is not detectable here. */
function processAlive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    const code = (error as NodeJS.ErrnoException).code;
    return code === "EPERM";
  }
}

/** Whether any process in the group `pgid` is still alive (ESRCH from `kill(-pgid, 0)`). */
function groupAlive(pgid: number): boolean {
  if (pgid <= 1) return false;
  try {
    process.kill(-pgid, 0);
    return true;
  } catch (error) {
    return (error as NodeJS.ErrnoException).code === "EPERM";
  }
}

/** Signal every process in the group, refusing any ID that is not a positive group we spawned. */
function signalGroup(pgid: number | undefined, signal: NodeJS.Signals): boolean {
  if (pgid === undefined || pgid <= 1 || pgid === process.pid) return false;
  try {
    process.kill(-pgid, signal);
    return true;
  } catch {
    return false;
  }
}

/**
 * Spawn a harness child that this server owns on POSIX: its own session and group, piped
 * stdio, not detached from the event loop (no unref). Environment handling is spawnHarness's,
 * including direnv and the per-chat keys. On Windows the record has no pgid: taskkill /T
 * remains the tree kill. The child's unexpected exit starts the group cleanup so inherited
 * pipes held by grandchildren cannot keep the parent's output open.
 */
export function spawnOwnedHarness(command: string, args: string[], opts: SpawnOptions): ChildProcessWithoutNullStreams {
  const child = spawnHarness(command, args, IS_WINDOWS ? opts : { ...opts, detached: true });
  const record: OwnedHarnessChild = IS_WINDOWS ? { child } : { child, pgid: child.pid, pid: child.pid };
  ownedHarnesses.set(child, record);
  if (!ownedExitHookInstalled) {
    ownedExitHookInstalled = true;
    // Last-chance synchronous fallback: known groups get SIGKILL even if shutdown never ran.
    process.once("exit", killOwnedHarnessesSync);
  }
  child.once("error", () => {
    // A spawn that never produced a process (a wrong command) has no group to drain.
    if (child.pid === undefined) retireOwned(child);
  });
  if (!IS_WINDOWS) {
    child.once("exit", () => {
      // Leader exit alone never cancels cleanup: the group may outlive it with grandchildren.
      void terminateOwnedHarness(child).catch(() => undefined);
    });
  }
  return child;
}

/** Forget an owned child once its group is confirmed gone. */
function retireOwned(child: ChildProcessWithoutNullStreams): void {
  ownedHarnesses.delete(child);
}

/** The owned record for a running child, if the server spawned it through spawnOwnedHarness. */
export function ownedHarnessOf(child: ChildProcess): OwnedHarnessChild | undefined {
  return ownedRecordOf(child);
}

/** Number of owned harness groups not yet confirmed gone (tests assert zero after teardown). */
export function liveOwnedHarnesses(): number {
  return ownedHarnesses.size;
}

/**
 * Terminate one owned harness child and its whole POSIX process group. Coalesced: a second
 * request for the same child shares the first promise. Closes stdin, sends SIGTERM to the
 * verified group, waits for the group to disappear, then SIGKILLs survivors after `timeoutMs`.
 * The leader exit alone does not end the wait: grandchildren in the group keep it alive until
 * gone. A group id is only signalled when it is positive, not the server's own, not 0 or 1,
 * and still known here. On Windows it keeps the taskkill /T tree kill. A child that never
 * spawned (no pid) is already gone.
 */
export function terminateOwnedHarness(child: ChildProcessWithoutNullStreams, timeoutMs = 3_000): Promise<void> {
  const ongoing = ownedTerminations.get(child);
  if (ongoing) return ongoing;
  const run = (async () => {
    const record = ownedRecordOf(child);
    if (IS_WINDOWS) {
      if (child.pid === undefined) {
        retireOwned(child);
        return;
      }
      killChildTree(child);
      retireOwned(child);
      return;
    }
    const pgid = record?.pgid;
    if (pgid === undefined || pgid <= 1 || pgid === process.pid) {
      // Not an owned group: fall back to the child's own portable stop.
      await terminateHarnessChild(child);
      retireOwned(child);
      return;
    }
    try {
      child.stdin.end();
    } catch {
      // The pipe is already gone; the signals below still tear the group down.
    }
    // The leader may have exited already; the group can still hold descendants.
    if (!groupAlive(pgid)) {
      retireOwned(child);
      return;
    }
    signalGroup(pgid, "SIGTERM");
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
      if (!groupAlive(pgid)) {
        retireOwned(child);
        return;
      }
      await new Promise((resolve) => setTimeout(resolve, 25));
    }
    // Escalate only if the same group is still there; identity is the group id we recorded.
    if (groupAlive(pgid)) signalGroup(pgid, "SIGKILL");
    // Give the kernel a moment to drop the group, bounded.
    const killDeadline = Date.now() + 500;
    while (Date.now() < killDeadline) {
      if (!groupAlive(pgid)) break;
      await new Promise((resolve) => setTimeout(resolve, 25));
    }
    if (!groupAlive(pgid)) retireOwned(child);
  })().finally(() => {
    ownedTerminations.delete(child);
  });
  ownedTerminations.set(child, run);
  return run;
}

/** Wait for every owned harness group still alive to be drained (server shutdown). */
export async function drainOwnedHarnesses(timeoutMs = 3_000): Promise<void> {
  const targets = [...ownedHarnesses.keys()];
  await Promise.allSettled(targets.map((child) => terminateOwnedHarness(child, timeoutMs)));
}

/** Synchronous exit fallback: signal every known group immediately (for process.once("exit")). */
export function killOwnedHarnessesSync(): void {
  for (const record of ownedHarnesses.values()) {
    if (IS_WINDOWS) {
      try {
        record.child.kill("SIGKILL");
      } catch {
        // already gone
      }
      continue;
    }
    if (record.pgid !== undefined && record.pgid > 1 && record.pgid !== process.pid) {
      try {
        process.kill(-record.pgid, "SIGKILL");
      } catch {
        // already gone
      }
    }
  }
}

