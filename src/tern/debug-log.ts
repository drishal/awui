// The AWUI_TERN_LOG debug log: every key and event the Tern client reads, one
// JSON line each. The file can hold secrets typed at masked prompts (a sudo
// password), so it is created 0600 and opens with a warning line.
import { appendFileSync, chmodSync, statSync, writeFileSync } from "node:fs";

/** First line of a new debug log, and the startup notice on stderr. */
export const DEBUG_LOG_WARNING =
  "This log records every key Tern reads, which can include passwords and other secrets you type. Review it and remove anything sensitive before you share it with a maintainer.";

/** Open the debug log at `file` (`AWUI_TERN_LOG`), or null when unset. */
export function openDebugLog(file: string | undefined): ((line: unknown) => void) | null {
  if (!file) return null;
  let empty = true;
  try {
    empty = statSync(file).size === 0;
    chmodSync(file, 0o600);
  } catch {
    writeFileSync(file, "", { mode: 0o600 });
    try {
      chmodSync(file, 0o600);
    } catch {
      // The log still works; the mode just stays as created.
    }
  }
  if (empty) appendFileSync(file, `${JSON.stringify({ warning: DEBUG_LOG_WARNING })}\n`, { mode: 0o600 });
  return (line: unknown) => appendFileSync(file, `${JSON.stringify(line)}\n`);
}
