// Hanging up what a terminal's shell started. A real terminal that closes sends SIGHUP to the shell and the job in front;
// bash, zsh and fish pass it on to their background jobs (nohup'd and disowned ones excepted), dash passes nothing. awui
// closes a terminal itself, so it does the hang-up for the session: every process group the shell's session still holds
// gets SIGHUP (and SIGCONT, for a stopped job), the shell's own group first. Every group gets it, so `disown` alone does
// not save a job; one that ignores SIGHUP itself (nohup, disown -h) lives on. Nothing here ever kills: SIGKILL stays with
// TerminalManager and only for the shell's own group, because whatever is still alive in another group after a SIGHUP
// ignores it on purpose. A program that leaves the session on its own (setsid, a daemon, tmux) is not in it and is untouched.
//
// Why a session and not the process tree: the shell is the session leader (forkpty and Bun's inline terminal both call
// setsid), so its pid is the session id for as long as any member lives, even after the shell itself has gone, and the
// kernel never reuses a number that is still some process's session or group id. Once the session is empty the number is
// free, so on Linux the caller also records the shell's start time and nothing is signalled if a process with that pid
// started at another time. macOS has no such check, and an exited shell is not swept there (no tty to name its session).
// Everything is best effort and silent:
// a listing or a signal that fails is ignored, and nothing about a user's processes is logged.
import { spawnSync } from "node:child_process";
import { readdirSync, readFileSync } from "node:fs";

export interface SweepOptions {
  /** The shell's controlling terminal (macOS: `ttys003`), where there is no /proc to read a session id from; read while the shell is alive. */
  tty?: string;
  /**
   * For a terminal whose shell has already exited, when it did (epoch ms). A group is only hung up if one of its members
   * was already running by then, so a stranger that has since been given the shell's old pid as a new session is left alone.
   */
  exitedAt?: number;
  /**
   * The shell's start time as /proc counts it (see startTicksOf), read when the terminal was created. Linux only. If a process
   * with the shell's pid exists and started at another time, that pid is a stranger's and nothing is signalled.
   */
  startTicks?: string;
  /** Optional host process lookup instead of the ordinary OS listing. */
  processes?: () => Proc[];
}

interface Proc {
  pid: number;
  pgid: number;
  session: number;
  /** When the process started (epoch ms); only Linux knows. */
  startedAt?: number;
  tty?: string;
}

/** USER_HZ: the unit of /proc's start times, 100 on every mainstream Linux. */
const CLOCK_TICKS = 100;

/** One process's group and session from /proc/<pid>/stat (split after the LAST ")": the name may hold spaces and parentheses). */
function linuxStat(pid: number): { pgid: number; session: number } | null {
  try {
    const stat = readFileSync(`/proc/${pid}/stat`, "latin1");
    const fields = stat.slice(stat.lastIndexOf(")") + 2).split(" ");
    return { pgid: Number(fields[2]), session: Number(fields[3]) };
  } catch { return null; }
}

/**
 * When a live process started, as the raw tick count in /proc/<pid>/stat (field 22): an exact identity for a pid, with no
 * boot-time arithmetic. Undefined where there is no /proc, or the process is gone.
 */
export function startTicksOf(pid: number): string | undefined {
  if (process.platform !== "linux") return undefined;
  try {
    const stat = readFileSync(`/proc/${pid}/stat`, "latin1");
    return stat.slice(stat.lastIndexOf(")") + 2).split(" ")[19];
  } catch { return undefined; }
}

function linuxProcs(): Proc[] {
  let boot = 0;
  try { boot = Number(/^btime (\d+)/m.exec(readFileSync("/proc/stat", "latin1"))?.[1] ?? 0) * 1000; } catch { /* no boot time: start times unknown */ }
  const out: Proc[] = [];
  let names: string[];
  try { names = readdirSync("/proc"); } catch { return []; } // a listing that fails is an empty session, not a crash
  for (const name of names) {
    if (!/^\d+$/.test(name)) continue;
    try {
      const stat = readFileSync(`/proc/${name}/stat`, "latin1");
      // "pid (comm) state ppid pgrp session tty_nr ...": comm may hold spaces and parentheses, so split after the LAST ")".
      const fields = stat.slice(stat.lastIndexOf(")") + 2).split(" ");
      const start = Number(fields[19]);
      out.push({ pid: Number(name), pgid: Number(fields[2]), session: Number(fields[3]), startedAt: boot > 0 && Number.isFinite(start) ? boot + (start / CLOCK_TICKS) * 1000 : undefined });
    } catch { /* gone while listing */ }
  }
  return out;
}

function psProcs(): Proc[] {
  const result = spawnSync("ps", ["-A", "-o", "pid=,pgid=,tty="], { encoding: "utf8", timeout: 3000 });
  if (result.status !== 0) return [];
  const out: Proc[] = [];
  for (const line of result.stdout.split("\n")) {
    const m = /^\s*(\d+)\s+(\d+)\s+(\S+)\s*$/.exec(line);
    if (m) out.push({ pid: Number(m[1]), pgid: Number(m[2]), session: 0, tty: m[3] });
  }
  return out;
}

/** The controlling terminal of a LIVE process (macOS: where `ps` has no session id), or undefined (none, not asked, or the process is gone). */
export function ttyOf(pid: number): string | undefined {
  if (process.platform === "linux" || process.platform === "win32") return undefined;
  try {
    const result = spawnSync("ps", ["-o", "tty=", "-p", String(pid)], { encoding: "utf8", timeout: 3000 });
    const tty = result.status === 0 ? result.stdout.trim() : "";
    return tty === "" || tty.startsWith("?") ? undefined : tty;
  } catch { return undefined; }
}

interface Group {
  pgid: number;
  pids: number[];
}

/** The groups of the shell's session as found by one scan, the shell's own first (see sessionGroups). */
function scanSession(shellPid: number, options: SweepOptions): Group[] {
  const linux = process.platform === "linux";
  if (!linux && options.tty === undefined) return [];
  let procs: Proc[];
  try {
    procs = options.processes?.() ?? (linux ? linuxProcs() : psProcs());
  } catch {
    return [];
  }
  const me = procs.find((p) => p.pid === process.pid);
  const mine = me?.pgid;
  // Never the server's own session (or terminal), and never init's: a shell that is not the leader of a session of its own
  // is not one this can speak for.
  if (shellPid <= 1 || (linux ? me?.session === shellPid : me?.tty === options.tty)) return [];
  // A process that has the shell's pid now but started at another time is a stranger's: the old session is empty and its number
  // was reused. (No process at that pid is the normal case of an exited shell whose jobs still hold the session.)
  if (linux && options.startTicks !== undefined) {
    const now = startTicksOf(shellPid);
    if (now !== undefined && now !== options.startTicks) return [];
  }
  const members = procs.filter((p) => (linux ? p.session === shellPid : p.tty === options.tty));
  const groups = new Map<number, Proc[]>();
  for (const p of members) {
    if (p.pgid <= 1 || p.pgid === mine || p.pgid === process.pid || p.pid === process.pid) continue;
    const list = groups.get(p.pgid) ?? [];
    list.push(p);
    groups.set(p.pgid, list);
  }
  const wanted = [...groups.entries()].filter(([, list]) => {
    if (options.exitedAt === undefined || !linux) return true;
    // The shell is gone: only a group with a member that was already running when it went belongs to it. A start time computed
    // from the truncated boot time is never later than the real one, and exitedAt is never earlier than the real exit.
    return list.some((p) => p.startedAt !== undefined && p.startedAt <= (options.exitedAt as number));
  }).map(([pgid, list]): Group => ({ pgid, pids: list.map((p) => p.pid) }));
  const shellGroup = procs.find((p) => p.pid === shellPid)?.pgid ?? shellPid;
  return wanted.sort((a, b) => (a.pgid === shellGroup ? -1 : b.pgid === shellGroup ? 1 : a.pgid - b.pgid));
}

/**
 * The process groups of the shell's session, the shell's own first, never the server's own group or init's.
 * Empty when the session cannot be told (no /proc, no tty) or has nothing left.
 */
export function sessionGroups(shellPid: number, options: SweepOptions = {}): number[] {
  return scanSession(shellPid, options).map((g) => g.pgid);
}

/** Whether a group found by a scan is still a group of this session, from its own members only (no new scan). */
function stillInSession(group: Group, shellPid: number, options: SweepOptions): boolean {
  if (process.platform === "linux") {
    return group.pids.some((pid) => { const stat = linuxStat(pid); return stat !== null && stat.session === shellPid && stat.pgid === group.pgid; });
  }
  const result = spawnSync("ps", ["-o", "pid=,pgid=,tty=", "-p", group.pids.join(",")], { encoding: "utf8", timeout: 3000 });
  if (result.status !== 0) return false;
  return result.stdout.split("\n").some((line) => {
    const m = /^\s*(\d+)\s+(\d+)\s+(\S+)\s*$/.exec(line);
    return m !== null && Number(m[2]) === group.pgid && m[3] === options.tty;
  });
}

/** SIGHUP then SIGCONT to every group of the shell's session (see the file's header). Never throws. */
export function hangUpSession(shellPid: number, options: SweepOptions = {}): void {
  try {
    for (const group of scanSession(shellPid, options)) {
      // The scan and the signal are not one step: look at the group's own members again just before, so a group that has
      // since ended (and whose number could be reused) is not signalled.
      if (!stillInSession(group, shellPid, options)) continue;
      try { process.kill(-group.pgid, "SIGHUP"); } catch { /* gone */ }
      try { process.kill(-group.pgid, "SIGCONT"); } catch { /* gone */ }
    }
  } catch { /* best effort */ }
}
