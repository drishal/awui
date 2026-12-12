// Project terminal: the chat shell keeps only a frame URL and a bounded status.
// The terminal screen (libghostty-vt on a canvas) runs in its own document, which is
// the only page whose CSP allows WebAssembly. The child never renders agent HTML.
// One live terminal at a time: the tab strip names what is open here — this
// machine's terminal, and one per remote terminal opened through the "New
// terminal on…" menu (linked computers whose outbound grant is full control,
// listed by GET /api/computers). Switching re-points the single frame; the PTY
// lives on that computer, and a link that drops shows the failed state with
// Retry, which reopens it through the same create route and clientRequestId.
import { useCallback, useEffect, useRef, useState } from "react";
import { themeFromTokens } from "../terminal/theme-tokens.js";
import type { WorkspaceInfo } from "../../shared/protocol.js";
import { IconX } from "../icons.js";
import { api } from "../api.js";
import { computerTerminals, openRequestId, type ComputerTerminalTarget } from "../terminal-computers.js";
import { reduceTerminal, terminalAnnouncement, terminalStatusLabel, type TerminalState } from "../terminal-state.js";

/** One entry of the tab strip: this machine, or a linked computer's terminal. */
interface TerminalTab {
  /** Stable key: the iframe remounts on it, so switching starts the chosen terminal. */
  key: string;
  /** What the tab reads: the workspace's name, or the linked computer's name. */
  label: string;
  /** The linked computer this terminal runs on; absent for this machine's own. */
  computer?: ComputerTerminalTarget;
  /** The folder there (`computerCwd` of the create: that computer's grant decides it). */
  computerCwd?: string;
  /** One stable id for this tab's open, so Retry reuses the shell instead of starting another. */
  clientRequestId?: string;
}

const initial = { phase: "starting", terminalId: null, exit: null, error: null } satisfies TerminalState;

export function TerminalPanel({ workspace, onClose }: { workspace: WorkspaceInfo; onClose: () => void }) {
  const frame = useRef<HTMLIFrameElement>(null);
  const [state, setState] = useState<TerminalState>(initial);
  const id = useRef<string | null>(state.terminalId);
  id.current = state.terminalId;
  const [tabs, setTabs] = useState<TerminalTab[]>([{ key: "local", label: workspace.name }]);
  const [activeKey, setActiveKey] = useState("local");
  // Bumped by Retry so the frame remounts and the start message is sent again.
  const [attempt, setAttempt] = useState(0);
  const [menuOpen, setMenuOpen] = useState(false);
  const [targets, setTargets] = useState<ComputerTerminalTarget[]>([]);
  // The computer a "New terminal on…" pick is waiting on a folder for: the
  // terminal opens at a cwd the caller names (that computer's grant decides it),
  // so the menu asks before the tab exists. Null while the menu lists computers.
  const [computerForm, setComputerForm] = useState<{ computer: ComputerTerminalTarget; cwd: string } | null>(null);
  const menu = useRef<HTMLSpanElement>(null);
  const active = tabs.find((tab) => tab.key === activeKey) ?? (tabs[0] as TerminalTab);
  const setPhase = (phase: TerminalState["phase"]) => setState((current) => phase === "failed" ? reduceTerminal(current, { type: "fail", error: "The terminal could not connect" }) : phase === "closing" ? reduceTerminal(current, { type: "closing" }) : phase === "exited" ? reduceTerminal(current, { type: "exit", code: 0 }) : { ...current, phase });

  // Computers that may host a terminal: read once when the panel opens. A server
  // without linked computers answers a payload with no usable rows, and the menu
  // then shows nothing rather than offering machines that would refuse.
  useEffect(() => {
    let gone = false;
    void api("/api/computers").then((payload) => {
      if (!gone) setTargets(computerTerminals(payload));
    }).catch(() => undefined);
    return () => { gone = true; };
  }, []);

  const theme = () => themeFromTokens(document.documentElement);
  const resize = useCallback((cols: number, rows: number) => {
    if (id.current === null) return;
    void api(`/api/workspaces/${workspace.id}/terminal/${id.current}/resize`, { method: "POST", body: { cols, rows } }).catch(() => undefined);
  }, [workspace.id]);
  const close = useCallback(() => {
    setState((current) => reduceTerminal(current, { type: "closing" }));
    frame.current?.contentWindow?.postMessage({ method: "stop" }, window.location.origin);
  }, []);

  useEffect(() => {
    const listener = (event: MessageEvent) => {
      if (event.origin !== window.location.origin || event.source !== frame.current?.contentWindow || typeof event.data !== "object" || event.data === null) return;
      const method = "method" in event.data ? event.data.method : undefined;
      if (typeof method !== "string") return;
      if (method === "created" && "id" in event.data && typeof event.data.id === "string") {
        // The frame posts its first resize right behind `created`, in the same task; React renders the state below
        // later, so the id the resize needs is stored now rather than at the next render.
        id.current = event.data.id;
        setState((current) => reduceTerminal(current, { type: "created", id: event.data.id as string }));
        return;
      }
      if (method === "resize" && "cols" in event.data && "rows" in event.data) {
        resize(event.data.cols as number, event.data.rows as number);
        return;
      }
      // Public method names are deliberately narrow; never forward HTML or commands.
      if (method === "live") setState((current) => current.phase === "starting" ? reduceTerminal(current, { type: "output" }) : current);
      if (method === "failed" || method === "error") setPhase("failed");
      // A natural shell exit closes the pane too. Do not send another delete: the server's exit cleanup owns its remaining processes.
      if (method === "exited") onClose();
      if (method === "connecting") setPhase("starting");
      if (method === "stopped") onClose();
    };
    window.addEventListener("message", listener);
    return () => window.removeEventListener("message", listener);
  }, [workspace.id, resize, onClose]);

  // Click-away for the computer menu.
  useEffect(() => {
    if (!menuOpen) return;
    const onDown = (event: PointerEvent) => {
      if (!menu.current?.contains(event.target as Node)) setMenuOpen(false);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        setMenuOpen(false);
      }
    };
    document.addEventListener("pointerdown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("pointerdown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [menuOpen]);

  const openComputer = (computer: ComputerTerminalTarget, cwd: string) => {
    setMenuOpen(false);
    setComputerForm(null);
    setTabs((current) => {
      const key = `computer:${computer.id}:${cwd}`;
      if (current.some((tab) => tab.key === key)) {
        setActiveKey(key);
        return current;
      }
      setActiveKey(key);
      return [...current, { key, label: computer.name, computer, computerCwd: cwd, clientRequestId: openRequestId() }];
    });
    setState(initial);
    setAttempt((at) => at + 1);
  };
  const show = (tab: TerminalTab) => {
    if (tab.key === activeKey) return;
    setActiveKey(tab.key);
    setState(initial);
    setAttempt((at) => at + 1);
  };
  const retry = () => {
    setState(initial);
    setAttempt((at) => at + 1);
  };

  return (
    <section className="terminal-window" aria-label={`Terminal for ${workspace.name}`}>
      <header className="terminal-head">
        <span className="terminal-title"><h2>{active?.label ?? workspace.name}</h2><span className="terminal-status">{terminalStatusLabel(state)}</span></span>
        <span className="terminal-tools">
          {targets.length > 0 ? (
            <span className="terminal-new" ref={menu}>
              <button type="button" className="icon-btn" aria-haspopup="menu" aria-expanded={menuOpen} aria-label="New terminal on…" onClick={() => setMenuOpen((open) => !open)}>＋</button>
              {menuOpen ? (
                computerForm === null ? (
                  <span className="terminal-new-menu" role="menu" aria-label="New terminal on…">
                    {targets.map((target) => (
                      <button type="button" role="menuitem" key={target.id} onClick={() => setComputerForm({ computer: target, cwd: "" })}>New terminal on {target.name}</button>
                    ))}
                  </span>
                ) : (
                  <form
                    className="terminal-new-menu"
                    aria-label={`New terminal on ${computerForm.computer.name}`}
                    onSubmit={(event) => {
                      event.preventDefault();
                      const cwd = computerForm.cwd.trim();
                      if (cwd !== "") openComputer(computerForm.computer, cwd);
                    }}
                  >
                    <label className="terminal-new-cwd-label" htmlFor="terminal-computer-cwd">folder on {computerForm.computer.name}</label>
                    <input
                      id="terminal-computer-cwd"
                      className="terminal-new-cwd"
                      autoFocus
                      value={computerForm.cwd}
                      placeholder="/home/you/project"
                      onChange={(event) => setComputerForm({ ...computerForm, cwd: event.target.value })}
                    />
                    <button type="submit" className="terminal-new-open" disabled={computerForm.cwd.trim() === ""}>Open</button>
                  </form>
                )
              ) : null}
            </span>
          ) : null}
          {state.phase === "failed" ? <button type="button" className="icon-btn" aria-label="Retry terminal" onClick={retry}>↻</button> : null}
          <button type="button" className="icon-btn" aria-label="Close terminal" onClick={close}><IconX size={14} /></button>
        </span>
      </header>
      {tabs.length > 1 ? (
        <nav className="terminal-tabs" aria-label="Open terminals">
          {tabs.map((tab) => (
            <button type="button" key={tab.key} className={`terminal-tab${tab.key === activeKey ? " is-active" : ""}`} aria-current={tab.key === activeKey ? "true" : undefined} onClick={() => show(tab)}>
              {tab.label}
              {tab.computer !== undefined ? <span className="visually-hidden"> (on {tab.computer.name})</span> : null}
            </button>
          ))}
        </nav>
      ) : null}
      <div className="terminal-body">
        <iframe
          ref={frame}
          key={`${activeKey}:${attempt}`}
          className="terminal-shell"
          title="Terminal"
          src="/terminal-shell.html"
          sandbox="allow-scripts allow-same-origin"
          onLoad={(event) => {
            const target = event.currentTarget;
            // A linked terminal is created through the same route with `computer`,
            // `computerCwd` and this tab's `clientRequestId`; the shell relays them,
            // and that computer's grant decides the folder and the open.
            target.contentWindow?.postMessage({ method: "start", workspace: { id: workspace.id, name: workspace.name, path: workspace.path }, ...(active?.computer !== undefined && active?.computerCwd !== undefined ? { computer: active.computer.id, computerCwd: active.computerCwd, clientRequestId: active.clientRequestId } : {}), theme: theme() }, window.location.origin);
          }}
        />
      </div>
      <p className="visually-hidden" role="status" aria-live="polite">{terminalAnnouncement(state)}</p>
    </section>
  );
}
