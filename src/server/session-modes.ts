// The permission mode a person last picked in a session, in the state folder. A
// harness keeps a mode for its own process only (Claude Code's set_permission_mode,
// an ACP agent's session/set_mode), and awui starts a new process each time a chat
// is reopened, wakes from hibernation, or outlives a server restart: without this, a
// chat set to "Skip all permissions" would be back to asking. The manager puts the
// mode back before the reopened chat takes a prompt. Only what a person picked in the
// chat is recorded, and what that chat's mode then became (an approved plan leaves
// plan mode); a mode the harness opened in by itself is not. A new chat starts at the
// harness's own default, as before.
import path from "node:path";
import { CoalescedJson, isObj, readJson } from "./state-file.js";

/** Sessions whose mode is kept; the ones picked longest ago drop out first. */
export const MAX_SESSION_MODES = 500;

interface KeptMode {
  mode: string;
  at: number;
}

export class SessionModes {
  /** Session id (`<harness>:<native id>`) → its mode, oldest pick first. */
  private readonly bySession = new Map<string, KeptMode>();
  private readonly writer: CoalescedJson;

  private constructor(file: string | null) {
    this.writer = new CoalescedJson(file, () => Object.fromEntries(this.bySession));
  }

  static inMemory(): SessionModes {
    return new SessionModes(null);
  }

  static async open(stateDir: string): Promise<SessionModes> {
    const file = path.join(stateDir, "session-modes.json");
    const store = new SessionModes(file);
    const raw = await readJson(file);
    if (!isObj(raw)) return store;
    const kept = Object.entries(raw).flatMap(([id, v]) =>
      isObj(v) && typeof v.mode === "string" && valid(id, v.mode) && typeof v.at === "number" && Number.isFinite(v.at) ? [[id, { mode: v.mode, at: v.at }] as const] : [],
    );
    for (const [id, value] of kept.sort((a, b) => a[1].at - b[1].at).slice(-MAX_SESSION_MODES)) store.bySession.set(id, value);
    return store;
  }

  get(sessionId: string): string | null {
    return this.bySession.get(sessionId)?.mode ?? null;
  }

  set(sessionId: string, mode: string, at = Date.now()): void {
    if (!valid(sessionId, mode) || this.get(sessionId) === mode) return;
    this.bySession.delete(sessionId);
    this.bySession.set(sessionId, { mode, at });
    for (const oldest of this.bySession.keys()) {
      if (this.bySession.size <= MAX_SESSION_MODES) break;
      this.bySession.delete(oldest);
    }
    this.writer.save();
  }

  /** Write anything pending now (shutdown). */
  flush(): Promise<void> {
    return this.writer.flush();
  }
}

const valid = (sessionId: string, mode: string): boolean => sessionId.length > 0 && sessionId.length <= 300 && mode.length > 0 && mode.length <= 100;
