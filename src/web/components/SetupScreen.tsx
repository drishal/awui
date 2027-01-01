// The first run: two questions over the whole window, then awui. Which agents to use (the ones found on this computer,
// each with its switch and, where the agent can be asked, its sign-in), and how to work (the sidebar, the theme, both
// shown as they are picked). Nothing is saved until "Open awui"; Skip leaves every default alone. Settings opens the
// same screens again. setup.ts holds the rules; the agents' own logins run on the server, which opens the browser.
import { useEffect, useRef, useState } from "react";
import type { HarnessStatus, ServerSettings, SetupInfo, SidebarLayout, ThemeChoice, ThemeEntry, ThemeInfo } from "../../shared/protocol.js";
import { api, errorText } from "../api.js";
import { harnessColor } from "../harness-colors.js";
import { useSheetClose } from "../hooks.js";
import { IconCheck, IconChevronRight, IconRefresh, Spinner } from "../icons.js";
import { setupPatch, setupRows, setupToggle, setupWaiting, type SetupRow } from "../setup.js";
import { endPreview, previewTheme, themeModeOf } from "../theme.js";
import { Collapse } from "./Collapse.js";
import { HarnessMark } from "./HarnessMark.js";
import { Switch } from "./Switch.js";
import { ThemeSwatch } from "./ThemeSwatch.js";

/** How often a waiting sign-in is looked at. */
const POLL_MS = 1200;

interface Props {
  harnesses: readonly HarnessStatus[];
  themeInfo: ThemeInfo | null;
  theme: ThemeChoice | null;
  sidebarLayout: SidebarLayout;
  /** Opened from Settings: it can be closed without an answer. */
  again: boolean;
  /** A check or a sign-in changed what the page knows about an agent. */
  onHarness: (harness: HarnessStatus) => void;
  /** Saved, or skipped (null). */
  onDone: (saved: ServerSettings | null) => void;
}

function AgentRow({ row, on, first, lastOn, busy, onToggle, onAct }: { row: SetupRow; on: boolean; first: boolean; lastOn: boolean; busy: boolean; onToggle: (on: boolean) => void; onAct: () => void }) {
  const { harness, action, page } = row;
  const name = harness.displayName;
  return (
    <li className={`agent-row setup-row${row.caution ? " is-blocked" : ""}${row.ready && !on ? " is-off" : ""}`} style={harnessColor(harness.id)}>
      <div className="agent-row-head">
        <HarnessMark harness={harness} size={18} className="agent-mark" />
        <span className="agent-text">
          <span className="agent-name">
            {name}
            {first ? <span className="agent-default">Starts first</span> : null}
          </span>
          <span className="agent-line" role={action === "cancel" ? "status" : undefined} title={row.caution ? row.line : undefined}>{row.line}</span>
        </span>
        {action === "cancel" ? (
          <span className="setup-wait">
            <Spinner size={14} />
            {page ? <a className="btn btn-small" href={page} target="_blank" rel="noreferrer">Open the page</a> : null}
            <button type="button" className="btn btn-small btn-ghost" aria-label={`Cancel signing in to ${name}`} disabled={busy} onClick={onAct}>Cancel</button>
          </span>
        ) : null}
        {action === "install" && page ? <a className="btn btn-small" href={page} target="_blank" rel="noreferrer" aria-label={`Get ${name}`}>Get it</a> : null}
        {action === "sign-in" ? <button type="button" className="btn btn-small" aria-label={`Sign in to ${name}`} disabled={busy} onClick={onAct}>Sign in</button> : null}
        {action === "check" ? <button type="button" className="btn btn-small" aria-label={`Try ${name} again`} disabled={busy} onClick={onAct}>Try again</button> : null}
        {row.ready ? (
          <span className="agent-switch" title={lastOn ? "One agent always stays on: a new chat needs one to start in" : undefined}>
            <Switch label={`Use ${name}`} checked={on} disabled={lastOn} onChange={onToggle} />
          </span>
        ) : null}
      </div>
    </li>
  );
}

const SAMPLE = [["Fix the login redirect", "2m"], ["Review the parser", "14m"], ["Tidy the readme", "1h"], ["Add a CSV export", "3h"]] as const;

/** A few rows of the sidebar being offered, drawn with the agents that were found. */
function SidebarSample({ layout, agents }: { layout: SidebarLayout; agents: readonly HarnessStatus[] }) {
  const first = agents[0];
  return (
    <span className="setup-sample" aria-hidden="true">
      <span className="setup-sample-head" style={harnessColor(layout === "agents" ? first?.id : undefined)}>{layout === "inbox" ? "Sessions" : <>{first ? <HarnessMark harness={first} size={13} className="agent-mark" /> : null}{first?.displayName ?? "Your agent"}<IconChevronRight size={11} /></>}</span>
      {SAMPLE.map(([title, age], i) => {
        const agent = agents[i % Math.max(1, agents.length)];
        return (
          <span className="setup-sample-row" key={title} style={agent ? harnessColor(agent.id) : undefined}>
            {layout === "inbox" && agent ? <HarnessMark harness={agent} size={12} className="agent-mark" /> : null}
            <span>{title}</span>
            <small>{age}</small>
          </span>
        );
      })}
    </span>
  );
}

function Choice({ name, checked, onPick, label, note, children }: { name: string; checked: boolean; onPick: () => void; label: string; note?: string; children: React.ReactNode }) {
  return (
    <label className="setup-choice">
      <input type="radio" name={name} checked={checked} onChange={onPick} aria-label={label} />
      {children}
      <span className="setup-choice-name">{label}{checked ? <IconCheck size={14} /> : null}</span>
      {note ? <span className="setup-choice-note">{note}</span> : null}
    </label>
  );
}

export function SetupScreen({ harnesses, themeInfo, theme: savedTheme, sidebarLayout, again, onHarness, onDone }: Props) {
  const dialog = useRef<HTMLDialogElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const [step, setStep] = useState<1 | 2>(1);
  const moved = useRef(false);
  const [info, setInfo] = useState<SetupInfo | null>(null);
  const [off, setOff] = useState<readonly string[]>(() => harnesses.filter((h) => h.enabled === false).map((h) => h.id));
  const [layout, setLayout] = useState<SidebarLayout>(sidebarLayout);
  const file = themeInfo?.source === "file" ? themeInfo : null;
  const mode = themeModeOf(themeInfo, savedTheme);
  const [theme, setTheme] = useState<ThemeChoice>(mode === "scheme" ? "base16" : mode);
  const [othersOpen, setOthersOpen] = useState(false);
  const [busy, setBusy] = useState<ReadonlySet<string>>(new Set());
  const [checking, setChecking] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const result = useRef<ServerSettings | null>(null);
  const { leaving, close } = useSheetClose(() => onDone(result.current));

  const { found, others } = setupRows(harnesses, info);
  const ready = found.filter((row) => row.ready);
  const on = ready.filter((row) => !off.includes(row.harness.id));

  const read = async (fresh: boolean) => {
    try {
      setInfo(await api<SetupInfo>(`/api/setup${fresh ? "?fresh=1" : ""}`));
    } catch {
      // A server without these routes still lists its agents: they simply carry no sign-in.
      setInfo((was) => was ?? { pending: false, agents: {} });
    }
  };
  useEffect(() => {
    dialog.current?.showModal();
    void read(true);
    return endPreview;
  }, []);
  const waiting = setupWaiting(info);
  useEffect(() => {
    if (!waiting) return;
    const timer = window.setInterval(() => void read(false), POLL_MS);
    return () => window.clearInterval(timer);
  }, [waiting]);
  // A new step is read from its question; the first one was announced by the dialog itself.
  useEffect(() => {
    if (moved.current) heading.current?.focus();
  }, [step]);

  const go = (next: 1 | 2) => {
    moved.current = true;
    setError(null);
    setStep(next);
  };
  const during = async (id: string, work: () => Promise<void>) => {
    setBusy((was) => new Set(was).add(id));
    setError(null);
    try {
      await work();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy((was) => new Set([...was].filter((x) => x !== id)));
    }
  };
  const check = async (id: string) => onHarness(await api<HarnessStatus>(`/api/harnesses/${id}/check`, { body: {} }));
  const act = (row: SetupRow) => {
    const id = row.harness.id;
    void during(id, async () => {
      if (row.action === "check") {
        await check(id);
        await read(true);
      } else setInfo(await api<SetupInfo>(`/api/setup/agents/${id}/sign-in`, { method: row.action === "cancel" ? "DELETE" : "POST" }));
    });
  };
  const checkAll = async () => {
    setChecking(true);
    setError(null);
    await Promise.allSettled([...found, ...others].filter((row) => !row.ready).map((row) => check(row.harness.id)));
    await read(true);
    setChecking(false);
  };
  const answer = (status: "completed" | "skipped") => api("/api/setup", { body: { status } });
  const skip = () => {
    endPreview();
    // Refused or lost, it is only asked again next time.
    if (!again) void answer("skipped").catch(() => undefined);
    close();
  };
  const finish = async () => {
    setSaving(true);
    setError(null);
    try {
      result.current = await api<ServerSettings>("/api/settings", { method: "PUT", body: setupPatch({ off, sidebarLayout: layout, theme }, harnesses) });
      await answer("completed").catch(() => undefined);
      close();
    } catch (e) {
      setError(errorText(e));
      setSaving(false);
    }
  };
  const pickTheme = (next: ThemeChoice) => {
    setTheme(next);
    previewTheme(next === "base16" ? "scheme" : next, themeInfo);
  };
  const themes: { value: ThemeChoice; label: string }[] = [
    { value: "system", label: "System" },
    { value: "light", label: "Light" },
    { value: "dark", label: "Dark" },
    ...(file ? [{ value: "base16" as const, label: file.name ?? "Your theme" }] : []),
  ];

  return (
    <dialog
      ref={dialog}
      className={`setup${leaving ? " is-leaving" : ""}`}
      aria-labelledby="setup-title"
      onCancel={(e) => {
        e.preventDefault();
        if (again) skip();
      }}
    >
      <div className="setup-body">
        <div className="setup-column">
          <ol className="acp-steps setup-steps" aria-label="Setup steps">
            {(["Agents", "Look"] as const).map((label, i) => (
              <li key={label}>
                <button type="button" className={`acp-step${step === 2 && i === 0 ? " is-done" : ""}`} aria-current={step === i + 1 ? "step" : undefined} disabled={saving} onClick={() => step !== i + 1 && go(i === 0 ? 1 : 2)}>
                  <span className="acp-step-num">{step === 2 && i === 0 ? <IconCheck size={12} /> : i + 1}</span>
                  <span className="acp-step-label">{label}</span>
                </button>
              </li>
            ))}
          </ol>
          <div key={step} className={`setup-step${moved.current ? (step === 2 ? " is-forward" : " is-back") : ""}`}>
            {step === 1 ? (
              <>
                <h1 id="setup-title" ref={heading} tabIndex={-1}>Which agents do you use?</h1>
                <p className="setup-sub">
                  {info === null ? "Looking for the agents on this computer…" : found.length > 0 ? "awui found these on this computer. They keep their own accounts and settings." : "awui works with the coding agents on this computer, and found none yet. Install one, then check again."}
                </p>
                {found.length > 0 ? (
                  <ul className="setup-list" aria-label="Agents on this computer">
                    {found.map((row) => {
                      const id = row.harness.id;
                      const isOn = !off.includes(id);
                      return <AgentRow key={id} row={row} on={isOn} first={on.length > 1 && on[0]?.harness.id === id} lastOn={isOn && on.length === 1} busy={busy.has(id)} onToggle={(next) => setOff(setupToggle(found, off, id, next))} onAct={() => act(row)} />;
                    })}
                  </ul>
                ) : null}
                {others.length > 0 && found.length > 0 ? (
                  <button type="button" className="setup-more" aria-expanded={othersOpen} onClick={() => setOthersOpen((was) => !was)}>
                    <span className="fold-chevron"><IconChevronRight size={12} /></span>
                    {others.length} more agent{others.length === 1 ? "" : "s"} awui works with
                  </button>
                ) : null}
                <Collapse open={othersOpen || found.length === 0} unfurl>
                  <ul className="setup-list" aria-label="Other agents">
                    {others.map((row) => <AgentRow key={row.harness.id} row={row} on={false} first={false} lastOn={false} busy={busy.has(row.harness.id)} onToggle={() => undefined} onAct={() => act(row)} />)}
                  </ul>
                </Collapse>
                <button type="button" className="btn btn-small btn-ghost setup-check" disabled={checking || info === null} aria-busy={checking || undefined} onClick={() => void checkAll()}>
                  {checking ? <Spinner size={13} /> : <IconRefresh size={13} />}
                  Check again
                </button>
              </>
            ) : (
              <>
                <h1 id="setup-title" ref={heading} tabIndex={-1}>How would you like to work?</h1>
                <p className="setup-sub">You can change all of this later in Settings.</p>
                <fieldset className="setup-group">
                  <legend>Sidebar</legend>
                  <div className="setup-choices is-two">
                    <Choice name="setup-sidebar" checked={layout === "agents"} onPick={() => setLayout("agents")} label="By agent" note="Pick an agent to see its projects and chats.">
                      <SidebarSample layout="agents" agents={on.map((row) => row.harness)} />
                    </Choice>
                    <Choice name="setup-sidebar" checked={layout === "inbox"} onPick={() => setLayout("inbox")} label="One inbox" note="Chats from every agent in one list.">
                      <SidebarSample layout="inbox" agents={on.map((row) => row.harness)} />
                    </Choice>
                  </div>
                </fieldset>
                <fieldset className="setup-group">
                  <legend>Theme</legend>
                  <div className={`setup-choices ${themes.length === 4 ? "is-four" : "is-three"}`}>
                    {themes.map((option) => (
                      <Choice key={option.value} name="setup-theme" checked={theme === option.value} onPick={() => pickTheme(option.value)} label={option.label}>
                        <ThemeSwatch option={{ key: option.value, label: option.label, theme: option.value, themeScheme: null, ...(option.value === "base16" && file ? { entry: { ...file, id: null, readOnly: true, name: option.label, polarity: file.polarity ?? "dark", palette: {} } satisfies ThemeEntry } : {}) }} />
                      </Choice>
                    ))}
                  </div>
                </fieldset>
              </>
            )}
          </div>
        </div>
      </div>
      <footer className="setup-foot">
        <div className="setup-foot-row">
          {step === 1 ? <button type="button" className="btn btn-ghost" onClick={skip}>{again ? "Cancel" : "Skip setup"}</button> : <button type="button" className="btn" disabled={saving} onClick={() => go(1)}>Back</button>}
          <span className="setup-error" role="alert">{error}</span>
          {step === 1 ? <button type="button" className="btn btn-primary" onClick={() => go(2)}>Continue</button> : <button type="button" className="btn btn-primary" disabled={saving} onClick={() => void finish()}>{saving ? <Spinner size={14} /> : null}Open awui</button>}
        </div>
      </footer>
    </dialog>
  );
}
