// Native PTY process selected for the actual server runtime. Source Node uses
// node-pty's supplied native binding; Bun compiles with Bun.Terminal instead of
// risky external CJS and .node loaders. This isn't a command execution API.
/// <reference types="bun-types/bun.d.ts" />
import type { IDisposable } from "@lydell/node-pty";
import type * as NodePty from "@lydell/node-pty";
import type { Terminal as BunTerminal } from "bun";
import { createRequire } from "node:module";
import os from "node:os";
import path from "node:path";
import { pathToFileURL } from "node:url";

/** TerminalManager's process surface; Node's native object is compatible. */
export interface ProjectPty {
  readonly pid: number;
  onData(listener: (data: string) => void): IDisposable;
  onExit(listener: (event: { exitCode: number; signal?: number }) => void): IDisposable;
  write(data: string): void;
  resize(cols: number, rows: number): void;
  kill(): void;
}

// PTYs use node-pty's package in source mode; Bun's compile selects native Bun.Terminal.
/** Avoid Bun.execPath being used as a CJS namespace instead of a JS filename. */
function requiredBackend<T>(id: string): T {
  const parent = process.versions.bun ? pathToFileURL(path.join(path.dirname(process.execPath), "package.js")) : import.meta.url;
  return createRequire(parent)(id) as T;
}

export function spawnPty(file: string, options: Parameters<typeof NodePty.spawn>[2]): ProjectPty {
  if (!process.versions.bun) {
    const child = requiredBackend<typeof NodePty>("@lydell/node-pty").spawn(file, [], options);
    return {
      pid: child.pid,
      onData: (listener) => child.onData(listener),
      onExit: (listener) => child.onExit(listener),
      write: (data) => child.write(data),
      resize: (cols, rows) => child.resize(cols, rows),
      kill: () => child.kill(),
    };
  }
  if (process.platform === "win32") throw new Error("The compiled terminal needs a native Bun.ConPTY provider on Windows");
  // Bun makes the pty the child's controlling terminal (setsid + TIOCSCTTY) only for the inline `terminal`
  // options form; a Terminal object made beforehand never becomes one (oven-sh/bun#33237), which left the
  // shell without a tty ("No TTY for interactive shell") and ^C unable to reach the foreground job.
  // The inline form also makes the child a session leader, so no `detached` is needed for the group kill.
  const decoder = new TextDecoder();
  const listeners = new Set<(data: string) => void>();
  const exits = new Set<(event: { exitCode: number; signal?: number }) => void>();
  const child = Bun.spawn([file], {
    terminal: {
      name: options.name,
      cols: options.cols ?? 80,
      rows: options.rows ?? 24,
      // Streaming decode: a multi-byte character split across two reads must not turn into U+FFFD.
      data: (_terminal: BunTerminal, data: Uint8Array) => { const text = decoder.decode(data, { stream: true }); if (text) for (const listener of listeners) listener(text); },
    },
    cwd: options.cwd,
    // An undefined env means inherit, as in node-pty. node-pty sets TERM from `name`; Bun's `name` leaves env alone, so do the same here.
    env: { ...(options.env ?? process.env), ...(options.name ? { TERM: options.name } : {}) },
  });
  const terminal = child.terminal;
  if (!terminal) { child.kill(); throw new Error("Bun did not attach a terminal to the shell"); }
  void child.exited.then((code: number) => {
    // Bun names the signal ("SIGTERM") and reports 128+n as the code; node-pty says {exitCode: 0, signal: n}.
    const signal = child.signalCode ? os.constants.signals[child.signalCode as keyof typeof os.constants.signals] : undefined;
    const event = signal ? { exitCode: 0, signal } : { exitCode: code };
    for (const listener of exits) listener(event);
  });
  return {
    pid: child.pid,
    onData: (listener) => { listeners.add(listener); return { dispose: () => listeners.delete(listener) }; },
    onExit: (listener) => { exits.add(listener); return { dispose: () => exits.delete(listener) }; },
    // Bun closes the terminal itself when the child exits, a moment before `exited` resolves; a write then throws.
    write: (data) => { if (!terminal.closed) terminal.write(data); },
    resize: (cols, rows) => { if (!terminal.closed) terminal.resize(cols, rows); },
    kill: () => { if (!terminal.closed) terminal.close(); child.kill(); },
  };
}
