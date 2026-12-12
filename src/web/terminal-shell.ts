// Trusted awui terminal renderer in its own page, iframe-isolated from the chat app. The screen is libghostty-vt (the
// official WebAssembly build, served from this origin) drawn on a canvas by src/web/terminal/; this file is the thin
// part that talks to the app (postMessage) and the server (the terminal routes). The page's CSP lets scripts run
// WebAssembly ('wasm-unsafe-eval') and nothing else more than the app's own does; it never renders agent HTML.
import wasmUrl from "./terminal/ghostty-vt-1.0.2-small.wasm?url";
import { TerminalSurface, type SurfaceTheme } from "./terminal/surface.js";
import { writePieces } from "./terminal/paste.js";
import { ReplayGuard } from "./terminal/replay-guard.js";
import { fontFaceRules, monoFontFromTokens, themeFromTokens, themeIsComplete } from "./terminal/theme-tokens.js";
import { loadVt, onMac } from "./terminal/vt.js";
import "./styles/terminal-shell.css";

interface TerminalStart {
  method: "start";
  workspace: { id: string; path: string; name: string };
  /**
   * A linked-computer terminal (P3): the panel relays the computer it chose, and
   * the create POST carries it; that computer's grant decides. Absent for this
   * machine's own terminal.
   */
  computer?: string;
  computerCwd?: string;
  clientRequestId?: string;
  theme: SurfaceTheme;
}
interface TerminalMessage {
  method: string;
  workspace?: TerminalStart["workspace"];
  computer?: TerminalStart["computer"];
  computerCwd?: TerminalStart["computerCwd"];
  clientRequestId?: TerminalStart["clientRequestId"];
  theme?: TerminalStart["theme"];
  message?: unknown;
}
interface Created {
  id: string;
  createdAt: number;
}

const root = document.getElementById("terminal");
if (!root) throw new Error("missing terminal root");
let current: EventSource | null = null;
let identifier: string | null = null;
let workspaceId: string | null = null;
let disposed = false;

// Option on a Mac composes characters unless asked otherwise: decided once, for the engine's key encoder and the key rules alike.
const mac = onMac();
const optionAsAlt = !mac;

// One write at a time: concurrent POSTs travel separate connections and can
// reach the PTY out of order, turning fast typing or a paste into garbage.
// Everything the terminal sends (keys, pastes, the mouse, and its own answers to the shell's queries) goes through here.
// Text only: a legacy mouse report beyond column 95 carries bytes that are not UTF-8 and would not survive JSON (programs
// that ask for the mouse use the SGR format, which is plain text).
let writes: Promise<unknown> = Promise.resolve();
function sendInput(bytes: Uint8Array): void {
  if (identifier === null || workspaceId === null) return;
  const url = `/api/workspaces/${encodeURIComponent(workspaceId)}/terminal/${identifier}/write`;
  // The route takes at most TERMINAL_WRITE_MAX characters a request: a large paste goes in pieces, in order.
  for (const data of writePieces(bytes)) {
    writes = writes.then(() => fetch(url, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ data }) })).catch(() => undefined);
  }
}

/** The app's theme read from the same-origin parent document, or null when there is no parent or it carries none. */
function parentTheme(): SurfaceTheme | null {
  try {
    if (parent === window) return null;
    const theme = themeFromTokens(parent.document.documentElement);
    return themeIsComplete(theme) ? theme : null;
  } catch {
    return null; // a parent that is not readable
  }
}

/** The app's monospace stack read from the same-origin parent, or "" when there is no readable parent. */
function parentFont(): string {
  try {
    return parent === window ? "" : monoFontFromTokens(parent.document.documentElement);
  } catch {
    return ""; // a parent that is not readable
  }
}

/** Hands the app's `@font-face` rules to this document (a constructed sheet: the strict CSP refuses an inline <style>), so the bundled
 *  JetBrains Mono and the Nerd Font symbols resolve here as they do in the app. */
function adoptParentFonts(): void {
  try {
    if (parent === window) return;
    const rules = fontFaceRules(parent.document);
    if (rules.length === 0) return;
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(rules.join("\n"));
    document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
  } catch { /* a parent that is not readable, or no constructed sheets: the system fonts still apply */ }
}
adoptParentFonts();

/** The engine and the surface, made before any `start` is handled; null when the engine could not be loaded. */
const ready: Promise<TerminalSurface | null> = (async () => {
  try {
    // Streaming compile needs application/wasm (the server sends it); loadVt falls back to a plain download otherwise.
    const vt = await loadVt(fetch(wasmUrl));
    return await TerminalSurface.create({
      root,
      vt,
      ...(parentFont() !== "" ? { fontFamily: parentFont() } : {}),
      // Until the app's `start` brings its theme: the app's own colours, read from the same-origin parent (the panel reads the
      // same variables for `start`), so the first paint is already the right one. Where the parent cannot be read, or has none
      // (the frame opened on its own), neutral colours for the browser's light or dark setting. System colours would not do:
      // on a canvas they always resolve to light.
      theme: parentTheme() ?? (window.matchMedia("(prefers-color-scheme: dark)").matches
        ? { background: "#1e1e1e", foreground: "#d4d4d4", cursor: "#d4d4d4", cursorAccent: "#1e1e1e", selectionBackground: "rgba(120, 150, 255, 0.35)" }
        : { background: "#ffffff", foreground: "#1e1e1e", cursor: "#1e1e1e", cursorAccent: "#ffffff", selectionBackground: "rgba(0, 90, 200, 0.25)" }),
      onInput: sendInput,
      onGrid: (grid) => { if (identifier) parent.postMessage({ method: "resize", cols: grid.cols, rows: grid.rows }, window.location.origin); },
      optionAsAlt,
      mac,
    });
  } catch (error) {
    root.textContent = `The terminal engine could not start: ${error instanceof Error ? error.message : String(error)}`;
    root.className = "term-error";
    parent.postMessage({ method: "failed", error: "The terminal engine could not load" }, window.location.origin);
    return null;
  }
})();

window.addEventListener("message", async (event) => {
  if (event.origin !== window.location.origin) return;
  const value = event.data as TerminalMessage;
  if (typeof value.method !== "string") return;
  // Nothing is handled before the engine is up. With no engine, a start must never create a PTY nobody can see.
  const surface = await ready;
  if (surface === null) {
    if (value.method === "start") parent.postMessage({ method: "failed", error: "The terminal engine could not load" }, window.location.origin);
    return;
  }
  if (value.method === "start" && value.workspace && value.theme) {
    current?.close();
    disposed = false;
    identifier = null;
    surface.reset();
    surface.setTheme(value.theme);
    workspaceId = value.workspace.id;
    parent.postMessage({ method: "connecting" }, window.location.origin);
    try {
      // The create body names the linked computer only when the start message did:
      // the local terminal and a linked one share the one route, and the fields are
      // the only thing that tells them apart.
      // Fit first, so the pty is created at the grid the frame will show instead of a default size.
      const grid = surface.fit();
      const response = await fetch(`/api/workspaces/${encodeURIComponent(workspaceId)}/terminal`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ cols: grid.cols, rows: grid.rows, ...(value.computer ? { computer: value.computer, computerCwd: value.computerCwd, clientRequestId: value.clientRequestId } : {}) }) });
      if (!response.ok) throw new Error((await response.json()) as string);
      const created = (await response.json()) as Created;
      identifier = created.id;
      if (disposed) {
        await fetch(`/api/workspaces/${encodeURIComponent(workspaceId)}/terminal/${created.id}`, { method: "DELETE", headers: { "content-type": "application/json" }, body: "{}" });
        return;
      }
      parent.postMessage({ method: "created", id: created.id }, window.location.origin);
      current = new EventSource(`/api/workspaces/${encodeURIComponent(workspaceId)}/terminal/${created.id}/events`);
      // A reconnect makes the server send the last 1 MiB again, as `replay` events: the screen starts over before it
      // arrives, and what the terminal would answer in it is dropped (replay-guard.ts). Live output is `terminal` events.
      const guard = new ReplayGuard();
      current.onopen = () => { if (guard.open()) surface.reset(); };
      const output = (replay: boolean) => (e: Event) => {
        const frame = JSON.parse((e as MessageEvent<string>).data) as { text?: unknown };
        if (typeof frame.text === "string") {
          surface.write(frame.text, { replay: replay && guard.replayMuted() });
          parent.postMessage({ method: "live" }, window.location.origin);
        }
      };
      current.addEventListener("terminal", output(false));
      current.addEventListener("replay", output(true));
      current.addEventListener("exit", (e) => {
        const frame = JSON.parse((e as MessageEvent<string>).data) as { code?: number; signal?: number };
        parent.postMessage({ method: "exited", code: frame.code, signal: frame.signal }, window.location.origin);
      });
      current.onerror = () => {
        guard.drop();
        if (current?.readyState === EventSource.CLOSED) parent.postMessage({ method: "error", error: "Connection lost" }, window.location.origin);
      };
      const now = surface.fit();
      parent.postMessage({ method: "resize", cols: now.cols, rows: now.rows }, window.location.origin);
    } catch {
      parent.postMessage({ method: "failed", error: "The terminal could not start here" }, window.location.origin);
    }
    return;
  }
  if (value.method === "theme" && value.theme) {
    surface.setTheme(value.theme);
    // A theme change can bring a new `fonts.mono`; the font follows the app's stack.
    void surface.setFontFamily(parentFont());
    const grid = surface.fit();
    parent.postMessage({ method: "resize", cols: grid.cols, rows: grid.rows }, window.location.origin);
    return;
  }
  if (value.method === "resize") {
    const grid = surface.fit();
    if (identifier) parent.postMessage({ method: "resize", cols: grid.cols, rows: grid.rows }, window.location.origin);
    return;
  }
  if (value.method === "stop") {
    disposed = true;
    current?.close();
    const id = identifier;
    identifier = null;
    if (id && workspaceId) await fetch(`/api/workspaces/${encodeURIComponent(workspaceId)}/terminal/${id}`, { method: "DELETE", headers: { "content-type": "application/json" }, body: "{}" });
    parent.postMessage({ method: "stopped" }, window.location.origin);
  }
});
