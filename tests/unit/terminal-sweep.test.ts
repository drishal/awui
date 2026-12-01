// Closing a terminal hangs up what its shell started, with a real PTY and real shells (Linux, or macOS where ps exists):
// a plain background job is gone, a nohup'd one and one that left the session by itself (setsid) are not touched, and
// only the shell's own group is ever killed. Everything started here is killed afterwards, whatever the test did.
import { spawn, spawnSync, type ChildProcess } from "node:child_process";
import { copyFileSync, existsSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { hangUpSession, sessionGroups, startTicksOf } from "../../src/server/session-sweep.js";
import type { ProjectPty } from "../../src/server/terminal-backend.js";
import { TerminalManager } from "../../src/server/terminal.js";

const supported = process.platform === "linux" || (process.platform === "darwin" && spawnSync("ps", ["-o", "pid=", "-p", "1"]).status === 0);
const hasBash = existsSync("/bin/bash") || existsSync("/usr/bin/bash");
/** Where `sleep` is on this machine (not always /bin: NixOS has no /bin/sleep). */
const SLEEP = spawnSync("sh", ["-c", "command -v sleep"], { encoding: "utf8" }).stdout.trim();
const dir = mkdtempSync(path.join(tmpdir(), "awui-sweep-"));
const ws = { id: "w-sweep", name: "sweep", path: realpathSync(dir) };
const spawned = new Set<number>();
const managers: TerminalManager[] = [];
const children: ChildProcess[] = [];

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
async function until<T>(read: () => T | undefined | false, ms = 8000): Promise<T> {
  const end = Date.now() + ms;
  for (;;) {
    const value = read();
    if (value) return value;
    if (Date.now() > end) throw new Error("timed out");
    await sleep(40);
  }
}
/** Alive and not a zombie (a killed orphan lingers as one where init does not reap). */
function alive(pid: number): boolean {
  try { process.kill(pid, 0); } catch { return false; }
  try {
    const stat = readFileSync(`/proc/${pid}/stat`, "latin1");
    return stat.slice(stat.lastIndexOf(")") + 2, stat.lastIndexOf(")") + 3) !== "Z";
  } catch {
    return process.platform !== "linux" ? spawnSync("ps", ["-o", "stat=", "-p", String(pid)], { encoding: "utf8" }).stdout.trim().startsWith("Z") === false : false;
  }
}
const pidFile = (name: string) => path.join(dir, `${name}.pid`);
const readPid = (name: string) => { try { const n = Number(readFileSync(pidFile(name), "utf8").trim()); return n > 0 ? n : undefined; } catch { return undefined; } };

afterEach(() => {
  // The pid files go too: a later test must wait for its own jobs' files, not read a dead pid out of an earlier test's.
  for (const name of readdirSync(dir)) if (name.endsWith(".pid")) rmSync(path.join(dir, name), { force: true });
  for (const pid of spawned) { try { process.kill(pid, "SIGKILL"); } catch { /* already gone */ } }
  spawned.clear();
  for (const child of children.splice(0)) { try { if (child.pid) process.kill(-child.pid, "SIGKILL"); } catch { /* gone */ } }
  for (const m of managers.splice(0)) m.shutdown();
});

/** Opens a terminal running `shell`, and returns what is needed to type into and close it. */
async function open(shell: string, opts: { replayKeepMs?: number } = {}) {
  const manager = new TerminalManager({ killGraceMs: 400, ...opts });
  managers.push(manager);
  const before = process.env.SHELL;
  process.env.SHELL = shell; // the manager starts $SHELL
  try {
    const { id } = await manager.create(ws, 100, 30);
    let out = "";
    let exited = false;
    const stop = manager.subscribe(ws, id, { onOutput: (t) => { out += t; }, onExit: () => { exited = true; } });
    return { manager, id, type: (line: string) => manager.write(ws, id, `${line}\n`), output: () => out, exited: () => exited, stop };
  } finally {
    if (before === undefined) delete process.env.SHELL; else process.env.SHELL = before;
  }
}

/**
 * The calls made to process.kill while `run` goes on. Every call is recorded; only one for a real process or group is passed
 * through (the real signals are what the test is about). Pids 0, 1 and -1 are never delivered, whatever the code under test does:
 * kill(-1) reaches every process the user owns, kill(0) and kill(-0) the test's own group.
 */
async function watchKills(run: () => Promise<void>, forward: typeof process.kill = process.kill.bind(process)): Promise<Array<[number, string | number | undefined]>> {
  const calls: Array<[number, string | number | undefined]> = [];
  const spy = vi.spyOn(process, "kill").mockImplementation(((pid: number, signal?: string | number) => {
    calls.push([pid, signal]);
    return Math.abs(pid) > 1 ? forward(pid, signal) : true;
  }) as typeof process.kill);
  try { await run(); } finally { spy.mockRestore(); }
  return calls;
}

/** A background job whose pid goes to a file: the shell's `$!` is not the job's pid when setsid forks. */
const job = (name: string, seconds: number, prefix = "") => `${prefix}sh -c 'echo $$ > ${pidFile(name)}; exec sleep ${seconds}' >/dev/null 2>&1 &`;

describe.skipIf(!supported)("closing a terminal hangs up what it started", () => {
  it("under sh -i: a plain job goes, a nohup job and a setsid job stay, and the shell goes", async () => {
    const t = await open("/bin/sh");
    t.type(job("plain", 100));
    t.type(job("nohup", 101, "nohup "));
    t.type(job("setsid", 102, "setsid "));
    const pids = { plain: await until(() => readPid("plain")), nohup: await until(() => readPid("nohup")), setsid: await until(() => readPid("setsid")) };
    for (const pid of Object.values(pids)) spawned.add(pid);
    expect(Object.values(pids).every(alive)).toBe(true);
    t.manager.close(ws, t.id);
    await until(() => !alive(pids.plain), 4000);
    await sleep(900); // past the grace: nothing else is killed
    expect(alive(pids.plain)).toBe(false);
    expect(alive(pids.nohup)).toBe(true);
    expect(alive(pids.setsid)).toBe(true);
  }, 30_000);

  it.skipIf(!hasBash)("under bash -i: nohup + disown -h stays; a job that was only disowned still gets the hang-up", async () => {
    const t = await open(existsSync("/bin/bash") ? "/bin/bash" : "/usr/bin/bash");
    t.type(job("plain", 100));
    t.type(`${job("kept", 101, "nohup ")} disown -h`);
    t.type(`${job("disowned", 103)} disown`);
    const pids = { plain: await until(() => readPid("plain")), kept: await until(() => readPid("kept")), disowned: await until(() => readPid("disowned")) };
    for (const pid of Object.values(pids)) spawned.add(pid);
    t.manager.close(ws, t.id);
    await until(() => !alive(pids.plain) && !alive(pids.disowned), 4000);
    await sleep(900);
    expect(alive(pids.kept)).toBe(true); // nohup says to ignore the hang-up, whatever the shell's job table says
    expect(alive(pids.plain)).toBe(false);
    expect(alive(pids.disowned)).toBe(false); // disown alone only stops the shell forwarding it; awui hangs the session up itself
  }, 30_000);

  it("hangs up the jobs of a shell that has already exited when the terminal is closed", async () => {
    const t = await open("/bin/sh");
    t.type(job("orphan", 104));
    const pid = await until(() => readPid("orphan"));
    spawned.add(pid);
    t.type("exit");
    await until(() => t.exited());
    expect(alive(pid)).toBe(true); // dash does not hang its jobs up, and the session outlives the shell
    t.manager.close(ws, t.id);
    await until(() => !alive(pid), 4000);
  }, 30_000);

  it("hangs up the jobs of a shell that exited and was never closed when its replay expires, and never SIGKILLs", async () => {
    const t = await open("/bin/sh", { replayKeepMs: 600 });
    t.type(job("orphan", 106));
    const pid = await until(() => readPid("orphan"));
    spawned.add(pid);
    t.type("exit");
    await until(() => t.exited());
    expect(alive(pid)).toBe(true);
    const calls = await watchKills(async () => { await until(() => !alive(pid), 4000); await sleep(700); });
    expect(calls.filter(([, signal]) => signal === "SIGKILL")).toEqual([]);
    expect(() => t.manager.close(ws, t.id)).toThrow(/No such terminal/); // the record is gone
  }, 30_000);

  it("shutdown keeps the SIGKILL of a shell that ignores the hang-up: drain waits out the grace", async () => {
    const t = await open("/bin/sh");
    t.type(`trap '' HUP; echo $$ > ${pidFile("stubborn")}`);
    const shell = await until(() => readPid("stubborn"));
    spawned.add(shell);
    t.manager.shutdown();
    await t.manager.drain();
    await until(() => !alive(shell), 1000); // killed by the time drain returned (or at once after)
  }, 30_000);

  it("hangs up on shutdown too", async () => {
    const t = await open("/bin/sh");
    t.type(job("plain", 105));
    const pid = await until(() => readPid("plain"));
    spawned.add(pid);
    t.manager.shutdown();
    await until(() => !alive(pid), 4000);
  }, 30_000);
});

describe.skipIf(!supported)("what is killed, and when", () => {
  it("watchKills records a dangerous pid and never delivers it", async () => {
    const delivered: number[] = [];
    const forward = ((pid: number) => { delivered.push(pid); return true; }) as typeof process.kill;
    const calls = await watchKills(async () => {
      for (const pid of [0, 1, -1, 4242, -4242]) process.kill(pid, "SIGKILL");
    }, forward);
    expect(calls.map(([pid]) => pid)).toEqual([0, 1, -1, 4242, -4242]);
    expect(delivered).toEqual([4242, -4242]);
  });

  it("arms no SIGKILL for a shell that has already exited: its pid may be a stranger's by now", async () => {
    const t = await open("/bin/sh");
    let exited = false;
    t.manager.subscribe(ws, t.id, { onOutput: () => undefined, onExit: () => { exited = true; } });
    t.type("exit");
    await until(() => exited);
    const calls = await watchKills(async () => {
      t.manager.close(ws, t.id);
      await sleep(900); // well past the 400 ms grace
    });
    expect(calls.filter(([, signal]) => signal === "SIGKILL")).toEqual([]);
  }, 30_000);

  it("does not SIGKILL a live shell that hung up and is gone by the end of the grace", async () => {
    const t = await open("/bin/sh");
    t.type(job("plain", 100));
    spawned.add(await until(() => readPid("plain")));
    const calls = await watchKills(async () => {
      t.manager.close(ws, t.id);
      await sleep(900);
    });
    expect(calls.filter(([, signal]) => signal === "SIGKILL")).toEqual([]);
  }, 30_000);

  it("still kills the shell's own group when the shell ignores the hang-up", async () => {
    const t = await open("/bin/sh");
    t.type(`trap '' HUP; echo $$ > ${pidFile("stubborn")}`);
    const shell = await until(() => readPid("stubborn"));
    spawned.add(shell);
    expect(alive(shell)).toBe(true);
    t.manager.close(ws, t.id);
    await until(() => !alive(shell), 4000);
  }, 30_000);

  it("signals nothing for a pty with no real pid: it only closes it", async () => {
    for (const pid of [0, 1, -1]) {
      let killed = 0;
      const fake: ProjectPty = { pid, onData: () => ({ dispose: () => undefined }), onExit: () => ({ dispose: () => undefined }), write: () => undefined, resize: () => undefined, kill: () => { killed++; } };
      const manager = new TerminalManager({ spawn: () => fake, killGraceMs: 50 });
      managers.push(manager);
      const { id } = await manager.create(ws, 80, 24);
      const calls = await watchKills(async () => { manager.close(ws, id); await sleep(150); });
      expect(calls.filter(([p]) => Math.abs(p) <= 1)).toEqual([]);
      expect(calls).toEqual([]);
      expect(killed).toBe(1);
    }
  }, 30_000);
});

describe.skipIf(process.platform !== "linux")("a reused session id", () => {
  const detached = async () => {
    const child = spawn(SLEEP, ["30"], { detached: true, stdio: "ignore" });
    children.push(child);
    const pid = child.pid as number;
    await until(() => sessionGroups(pid).length > 0);
    return pid;
  };

  it("is not hung up when the process with the shell's pid started at another time", async () => {
    const pid = await detached();
    const ticks = startTicksOf(pid) as string;
    expect(ticks).toMatch(/^\d+$/);
    expect(sessionGroups(pid, { startTicks: String(Number(ticks) + 1) })).toEqual([]);
    expect(sessionGroups(pid, { startTicks: ticks })).toEqual([pid]);
    hangUpSession(pid, { startTicks: String(Number(ticks) + 1) });
    await sleep(300);
    expect(alive(pid)).toBe(true); // the stranger was not signalled
    hangUpSession(pid, { startTicks: ticks });
    await until(() => !alive(pid), 4000);
  }, 30_000);

  it("is not killed by the SIGKILL re-check either, and the hang-up before it skips it too", async () => {
    const first = await detached();
    await sleep(60); // start times are in 10 ms ticks: two processes spawned together can share one
    const second = await detached();
    expect(startTicksOf(second)).not.toBe(startTicksOf(first));
    // The terminal's pty reports the first process while it is created (that is when the start time is recorded), then the second:
    // as if the shell had gone and a stranger had been given its pid.
    let swapped = false;
    const fake: ProjectPty = { get pid() { return swapped ? second : first; }, onData: () => ({ dispose: () => undefined }), onExit: () => ({ dispose: () => undefined }), write: () => undefined, resize: () => undefined, kill: () => undefined };
    const manager = new TerminalManager({ spawn: () => fake, killGraceMs: 100 });
    managers.push(manager);
    const { id } = await manager.create(ws, 80, 24);
    swapped = true;
    const calls = await watchKills(async () => { manager.close(ws, id); await sleep(400); });
    expect(calls).toEqual([]); // no SIGHUP, SIGCONT or SIGKILL to the stranger's group
    expect(alive(second)).toBe(true);
  }, 30_000);
});

describe.skipIf(process.platform !== "linux")("listing a session", () => {
  it("finds a group whose process name has spaces and parentheses in it", async () => {
    const odd = path.join(dir, "we) ird (n");
    copyFileSync(SLEEP, odd);
    const child = spawn(odd, ["30"], { detached: true, stdio: "ignore" });
    children.push(child);
    const pid = child.pid as number;
    await until(() => sessionGroups(pid).length > 0);
    expect(sessionGroups(pid)).toEqual([pid]); // the session leader's own group
  });

  it("never lists the server's own group, or a session that is not the one asked for", () => {
    expect(sessionGroups(process.pid)).toEqual([]);
    expect(sessionGroups(999_999)).toEqual([]);
    expect(sessionGroups(1)).toEqual([]);
  });

  it("skips a stranger that was given the shell's old pid as a new session after it exited", async () => {
    const child = spawn(SLEEP, ["30"], { detached: true, stdio: "ignore" });
    children.push(child);
    const pid = child.pid as number;
    await until(() => sessionGroups(pid).length > 0);
    // As if the shell had exited a minute before this process started.
    expect(sessionGroups(pid, { exitedAt: Date.now() - 60_000 })).toEqual([]);
    expect(sessionGroups(pid, { exitedAt: Date.now() + 1000 })).toEqual([pid]);
  });
});

// The temporary folder goes with the process; it holds only pid files.
process.on("exit", () => { try { rmSync(dir, { recursive: true, force: true }); } catch { /* ignore */ } });
