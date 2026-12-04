// Settings' local-only installation check for known ACP agents. Commands come
// from a finite static catalogue; the response is a boolean keyed by the same
// public token, never a server path or an error from trying to start a program.
// A `~/` directory prefix is resolved against home; an executable file on an
// explicit path and a bare name on PATH are the two accepted forms. The lookup
// shares resolveWin's decision for Windows .cmd/.bat shims and keeps the native
// executable extension rules on that platform; no shell is involved.
import { accessSync, constants as fsConstants, statSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { IS_WINDOWS, resolveWin } from "./platform-win.js";

/** Accept only the static form: no shell metacharacters or separators. */
const BARE_COMMAND = /^(?:\/|\\|~|[a-zA-Z0-9])[a-zA-Z0-9_@%+=:,./~^\\-]*$/;
const ABSOLUTE = (command: string): boolean => path.isAbsolute(command) || command.startsWith("~/");

/** One command's executability as a path; a directory or unreadable file is not a program. */
function executableFile(file: string): boolean {
  if (IS_WINDOWS) return false;
  try {
    if (!statSync(file).isFile()) return false;
    accessSync(file, fsConstants.X_OK);
    return true;
  } catch {
    return false;
  }
}

/** Whether a bare command resolves to one of the Windows shims spawnHarness prefers. */
function windowsShimExists(command: string): boolean {
  if (!IS_WINDOWS) return false;
  try {
    const [argv0, prefix] = resolveWin(command, []);
    return prefix.length > 0 && path.basename(argv0).toLowerCase() !== path.basename(command).toLowerCase() && executableFile(argv0);
  } catch {
    return false;
  }
}

/** Whether this command is runnable, with no side effects or answer path. */
export function commandFound(command: string, home: string): boolean {
  if (!BARE_COMMAND.test(command) && command !== "") return false;
  if (command.startsWith("~/")) return executableFile(path.join(home, command.slice(2)));
  if (ABSOLUTE(command) || path.extname(command)) return executableFile(path.resolve(command));
  if (IS_WINDOWS && windowsShimExists(command)) return true;
  if (IS_WINDOWS) return executableFile(command);
  // A bare command needs PATH's directories. The spawn implementation's
  // Windows search resolves a batch shim above; on POSIX an x-bit is enough.
  for (const dir of (process.env.PATH ?? "").split(path.delimiter).filter(Boolean)) {
    if (executableFile(path.join(dir, command))) return true;
  }
  return false;
}

/** Bounded boolean results; missing entries are false instead of omitted. */
export function commandsFound(commands: string[], home = os.homedir()): { found: Record<string, boolean> } {
  return { found: Object.fromEntries(commands.map((command) => [command, commandFound(command, home)])) };
}

/** Alias for the route and its tests: the boolean classification of one command. */
export const commandIsFile = (command: string): boolean => commandFound(command, os.homedir());
