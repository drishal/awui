// Settings → ACP agents: a picker for the reviewed static catalogue, then one
// compact record per entry. Advanced holds the entry's identity, launch and
// auth groups; environment values stay write-only, so a blank value keeps the
// server's secret and the browser never sees a stored secret.
import { useId, useRef, useState, type ReactNode } from "react";
import type { AcpAgentPatch, AcpAgentProbe, HarnessStatus } from "../../shared/protocol.js";
import { ACP_PRESETS, presetForCommand, type AcpPreset } from "../../shared/acp-presets.js";
import { joinCommandLine, slugFor, splitCommandLine } from "../../shared/acp-command.js";
import { asHarnessId } from "../../shared/protocol.js";
import { api, errorText } from "../api.js";
import { type AcpAgentRow } from "../acp-agent-rows.js";

import { IconChevronDown, IconPlus, IconX } from "../icons.js";
import { Dialog } from "./Dialog.js";
import { Collapse } from "./Collapse.js";
import { HarnessMark } from "./HarnessMark.js";

interface Props {
  values: AcpAgentRow[];
  harnesses: HarnessStatus[];
  editable: boolean;
  /** The ids config.yml has now: a row must be saved before the server can handshake with it or hold an icon. */
  savedIds: string[];
  /** Each saved agent's icon as the page holds it (an upload's URL before the next bootstrap). */
  icons: Record<string, string | undefined>;
  lateRows: () => void;
  /** Upload or remove one saved agent's icon: the parent owns the call and its override map. */
  onMark: (row: AcpAgentRow, file: File | null) => Promise<void>;
  onChange: (agents: AcpAgentRow[]) => void;
}

/** One record, with its write-only environment names. */
type Row = AcpAgentRow;


/** An environment entry the form edits; the patch converter still reads the joined string. */
interface EnvEntry {
  name: string;
  value: string;
}

/** Arguments as the command line shows them: a blank box is no arguments, not one empty one. */
const argsOf = (row: Row): string[] => (row.args.trim() === "" ? [] : row.args.split("\n"));

/** The one-line command form the Launch group edits. */
const commandOf = (row: Row): string => joinCommandLine(row.command, argsOf(row));

/** The environment string as rows; a blank string is no rows, not one empty row. */
const envEntriesOf = (env: string): EnvEntry[] =>
  env === "" ? [] : env.split("\n").map((line) => {
    const at = line.indexOf("=");
    return at >= 0 ? { name: line.slice(0, at), value: line.slice(at + 1) } : { name: line, value: "" };
  });

/** One labeled row in the Advanced grid: the words on the left, the control on the right. */
function AcpField({ label, help, controlId, children }: { label: string; help: string; controlId: string; children: ReactNode }) {
  return (
    <div className="acp-field">
      <span className="acp-field-text"><label className="form-label" htmlFor={controlId}>{label}</label><span className="form-desc">{help}</span></span>
      <span className="acp-field-control">{children}</span>
    </div>
  );
}
export function AcpAgentsSection({ values, harnesses, editable, savedIds, icons, lateRows, onMark, onChange }: Props) {
  const [picker, setPicker] = useState(false);
  const [rows, setRows] = useState<Row[]>([]);
  const [loaded, setLoaded] = useState<AcpAgentRow[] | null>(null);
  const [advanced, setAdvanced] = useState<ReadonlySet<number>>(new Set());
  const [commandError, setCommandError] = useState<string | null>(null);
  const [otherAuth, setOtherAuth] = useState<Record<number, string | undefined>>({});
  const [commandText, setCommandText] = useState<Record<number, string | undefined>>({});
  const [attempt, setAttempt] = useState<Record<string, { busy: boolean; result?: AcpAgentProbe; error?: string }>>({});
  const [uploadErrors, setUploadErrors] = useState<Record<string, string>>({});
  const [markSaved, setMarkSaved] = useState<Record<string, boolean>>({});
  const [found, setFound] = useState<Record<string, boolean>>({});
  const [asked, setAsked] = useState(false);
  const id = useId();
  const pickerButton = useRef<HTMLButtonElement>(null);
  const chars = values.map((value) => value.id).join(":");
  const saved = new Set(savedIds);
  // A successful save changes the server's list. Only then adopt the draft as
  // patches; an unrelated settings edit must not recreate a removed row.
  if (loaded?.map((value) => value.id).join(":") !== chars) {
    setLoaded(values);
    setRows(values);
    setCommandError(null);
    setAttempt({});
    setUploadErrors({});
    setMarkSaved({});
    setOtherAuth({});
    setCommandText({});
  }


  const emit = (next: Row[]) => {
    setRows(next);
    onChange(next);
  };

  const available = (preset: AcpPreset) => found[preset.bin] || (preset.npx !== undefined && found.npx);
  const listState = (preset: AcpPreset) => available(preset) ? "Available" : "Not found";
  const hint = (preset: AcpPreset) => available(preset) ? preset.blurb : `${preset.blurb} · ${preset.install}`;
  const hasCommand = (row: Row) => row.command.trim().length > 0;
  const change = (i: number, update: Partial<Row>) => emit(rows.map((row, j) => j === i ? { ...row, ...update } : row));
  const changeCommand = (i: number, text: string) => {
    // The draft stays on screen while it parses: an unfinished line must not rewrite the field.
    setCommandText((state) => ({ ...state, [i]: text }));
    const result = splitCommandLine(text);
    if (result.error) {
      setCommandError(result.error);
      // Clearing the line clears the program; an invalid line otherwise keeps the last good one.
      if (text.trim() === "") change(i, { command: "" });
      return;
    }
    setCommandError(null);
    setCommandText((state) => (state[i] === undefined ? state : { ...state, [i]: undefined }));
    change(i, { command: result.command, args: result.args.join("\n") });
  };
  /** Arguments edit the same line the command field shows, so a draft of that field goes. */
  const changeArgs = (i: number, args: string) => {
    setCommandText((state) => (state[i] === undefined ? state : { ...state, [i]: undefined }));
    change(i, { args });
  };
  /** The auth select's choices: Agent default, the preset's methods, the last Test's, then Other. */
  const authChoices = (row: Row) => {
    const preset = presetForCommand(row.command, argsOf(row));
    const known = new Set([""]);
    const options: Array<{ value: string; label: string }> = [{ value: "", label: "Agent default" }];
    for (const method of preset?.authMethods ?? []) {
      if (known.has(method.id)) continue;
      known.add(method.id);
      options.push({ value: method.id, label: method.label });
    }
    for (const method of attempt[row.id]?.result?.signInMethods ?? []) {
      if (known.has(method.id)) continue;
      known.add(method.id);
      options.push({ value: method.id, label: method.name });
    }
    const stored = row.authMethod ?? "";
    if (stored !== "" && !known.has(stored)) options.push({ value: stored, label: stored });
    return { preset, options, known, stored };
  };
  const remove = (i: number) => { setOtherAuth({}); setCommandText({}); emit(rows.filter((_, j) => j !== i)); };
  const test = async (i: number) => {
    const row = rows[i];
    // The Test handshakes with the saved entry only: an unsaved or command-less row has nothing to probe.
    if (!row || !hasCommand(row) || !saved.has(row.id.trim())) return;
    setAttempt((state) => ({ ...state, [row.id]: { busy: true } }));
    try {
      const result = await api<AcpAgentProbe>("/api/settings/acp/test", { method: "POST", body: { id: row.id } });
      setAttempt((state) => ({ ...state, [row.id]: { busy: false, result } }));
    } catch (e) {
      setAttempt((state) => ({ ...state, [row.id]: { busy: false, error: errorText(e) } }));
    }
  };
  const changeMark = async (row: Row, file: File | null) => {
    const name = row.id.trim();
    // An icon lives under the saved id only: an unsaved row would 404 the mark route.
    if (!name || !saved.has(name) || (!file && !harnesses.find((h) => h.id === name)?.icon)) return;
    setUploadErrors((state) => ({ ...state, [name]: "" }));
    setMarkSaved((state) => ({ ...state, [name]: false }));
    try {
      await onMark(row, file);
      setMarkSaved((state) => ({ ...state, [name]: true }));
    } catch (e) {
      setUploadErrors((state) => ({ ...state, [name]: errorText(e) }));
    }
  };

  // Open the picker only on demand; its detection query is one local, bounded
  // request for the preset bins and the npx runner, not a registry fetch.
  const choose = (open: boolean) => {
    setPicker(open);
    if (open && !asked) {
      setAsked(true);
      const commands = ["npx", ...ACP_PRESETS.map((preset) => preset.bin)];
      void api<{ found: Record<string, boolean> }>("/api/settings/acp/detect", { method: "POST", body: { commands } })
        .then((response) => setFound(response.found))
        .catch(() => setFound({}));
    }
  };
  const pick = (preset: AcpPreset) => {
    const taken = new Set(rows.map((row) => row.id));
    const id = slugFor(preset.bin, preset.name, taken);
    const env = [...(preset.env ?? [])].filter((entry) => entry.value === undefined).map((entry) => `${entry.name}=`).join("\n");
    emit([...rows, { id, name: preset.name, command: preset.bin, args: preset.args.join("\n"), env, authMethod: "" }]);
    setPicker(false);
  };
  const pickCustom = () => {
    setCommandError(null);
    emit([...rows, { id: "", name: "", command: "", args: "", env: "", authMethod: "" }]);
    setPicker(false);
  };

  return (
    <>
      <h3 id="settings-acp">ACP agents</h3>
      <p className="form-note">Known agents use the reviewed command presets. The agent keeps its own login and session files; awui only starts it.</p>
      <div className="form-card">
        <div className="form-row is-stack" data-settings-row="acp-list">
          <span className="form-row-text"><span className="form-label">Agents</span><span className="form-desc">Advanced keeps the name, id, command, arguments, auth method and mark. Blank environment values keep the server's secret.</span></span>
          {rows.length > 0 ? <ul className="instance-rows" aria-label="ACP agents">{rows.map((row, i) => {
            const auth = authChoices(row);
            const entries = envEntriesOf(row.env);
            const mark = icons[row.id.trim()] !== undefined ? { id: asHarnessId(row.id.trim()), icon: icons[row.id.trim()] } : harnesses.find((h) => h.id === row.id.trim());
            const hasMark = (icons[row.id.trim()] ?? harnesses.find((h) => h.id === row.id.trim())?.icon) !== undefined;
            return (
            <li key={`${row.id}:${i}`} className="acp-record">
              <div className="acp-record-head"><HarnessMark harness={icons[row.id.trim()] !== undefined ? { id: asHarnessId(row.id.trim()), icon: icons[row.id.trim()] } : harnesses.find((h) => h.id === row.id.trim())} size={18} /><span className="acp-record-name">{row.name || row.id}</span><span className="acp-record-command">{joinCommandLine(row.command, row.args.split("\n"))}</span></div>
              <div className="acp-record-actions"><button type="button" className="btn btn-small" disabled={!editable || !saved.has(row.id.trim()) || !hasCommand(row) || attempt[row.id]?.busy} onClick={() => void test(i)}>Test</button><button type="button" className="ghost-icon" aria-label={`Remove ${row.name || row.id || "agent"}`} title="Remove agent" disabled={!editable} onClick={() => remove(i)}><IconX size={14} /></button></div>
              {attempt[row.id]?.busy ? <span className="form-desc">Testing…</span> : null}
              {attempt[row.id]?.error ? <span className="notice notice-error" role="alert">{attempt[row.id]?.error}</span> : null}
              {attempt[row.id]?.result?.needsSignIn ? <span className="form-desc">Needs sign-in: {attempt[row.id]?.result?.signInMethods?.map((method) => method.name).join(", ")}.</span> : attempt[row.id]?.result?.ready ? <span className="form-desc">Ready.</span> : null}
              {uploadErrors[row.id] ? <span className="notice notice-error" role="alert">{uploadErrors[row.id]}</span> : null}
              <div className="acp-advanced-toggle"><button type="button" className="btn btn-small btn-ghost" aria-expanded={advanced.has(i)} aria-controls={`${id}-advanced-${i}`} onClick={() => setAdvanced((state) => { const next = new Set(state); if (next.has(i)) next.delete(i); else next.add(i); return next; })}>Advanced<IconChevronDown className="fold-chevron" size={13} /></button></div>
              <Collapse open={advanced.has(i)} unfurl><div id={`${id}-advanced-${i}`} className="acp-advanced">
                <div className="acp-group">
                  <span className="form-label acp-group-title">Identity</span>
                  <AcpField label="Name" help="Shown in the agent menu" controlId={`${id}-name-${i}`}>
                    <input className="input" id={`${id}-name-${i}`} aria-label="ACP agent name" value={row.name} disabled={!editable} onChange={(e) => change(i, { name: e.target.value })} />
                  </AcpField>
                  <AcpField label="Id" help="Used in config.yml. Letters, digits and dashes" controlId={`${id}-id-${i}`}>
                    <input className="input" id={`${id}-id-${i}`} aria-label="ACP agent id" placeholder="antigravity" value={row.id} disabled={!editable} onChange={(e) => change(i, { id: e.target.value })} />
                  </AcpField>
                  <div className="acp-field">
                    <span className="acp-field-text"><label className="form-label" htmlFor={`${id}-icon-${i}`}>Icon</label><span className="form-desc">Optional. Cropped to a 64 × 64 PNG. Save the agent first.</span></span>
                    <span className="acp-field-control"><div className="acp-agent-mark" data-icon-state={uploadErrors[row.id] ? "error" : markSaved[row.id] ? "Saved." : ""}>
                      <HarnessMark harness={mark} size={32} />
                      <label className="btn btn-small" aria-disabled={!editable}>{hasMark ? "Change icon" : "Upload icon"}<input id={`${id}-icon-${i}`} type="file" aria-label={`Upload icon for ${row.name || row.id}`} accept="image/png,image/jpeg,image/webp,image/gif,image/svg+xml" disabled={!editable || !saved.has(row.id.trim())} onChange={(e) => { const file = e.target.files?.[0] ?? null; e.target.value = ""; if (file) void changeMark(row, file); }} /></label>
                      {hasMark ? <button type="button" className="btn btn-small btn-ghost" disabled={!editable} onClick={() => void changeMark(row, null)} aria-label={`Remove icon for ${row.name || row.id}`}>Remove</button> : null}
                    </div></span>
                  </div>
                </div>
                <div className="acp-group">
                  <span className="form-label acp-group-title">Launch</span>
                  <AcpField label="Command line" help="The program and its arguments, as you would type them" controlId={`${id}-command-${i}`}>
                    <input className="input" id={`${id}-command-${i}`} aria-label="ACP agent command" placeholder="agy acp" spellCheck={false} autoComplete="off" value={commandText[i] ?? commandOf(row)} disabled={!editable} onChange={(e) => changeCommand(i, e.target.value)} />
                    {commandError ? <p className="notice notice-error" role="alert">{commandError}</p> : null}
                  </AcpField>
                  <AcpField label="Arguments" help="One argument per line. Edits here update the command line" controlId={`${id}-args-${i}`}>
                    <textarea className="input" id={`${id}-args-${i}`} aria-label="ACP agent arguments" placeholder="acp" rows={2} spellCheck={false} value={row.args} disabled={!editable} onChange={(e) => changeArgs(i, e.target.value)} />
                  </AcpField>
                </div>
                <div className="acp-group">
                  <span className="form-label acp-group-title">Auth &amp; environment</span>
                  <AcpField label="Auth method" help="Which sign-in the agent uses. Leave on default unless the agent asks" controlId={`${id}-auth-${i}`}>
                    <select className="input" id={`${id}-auth-${i}`} aria-label="ACP agent auth method" value={otherAuth[i] !== undefined ? "__other" : auth.stored} disabled={!editable} onChange={(e) => {
                      const value = e.target.value;
                      if (value === "__other") {
                        setOtherAuth((state) => ({ ...state, [i]: auth.known.has(auth.stored) ? "" : auth.stored }));
                        return;
                      }
                      setOtherAuth((state) => (state[i] === undefined ? state : { ...state, [i]: undefined }));
                      change(i, { authMethod: value });
                    }}>
                      {auth.options.map((option) => <option key={option.value === "" ? "default" : option.value} value={option.value}>{option.label}</option>)}
                      <option value="__other">Other…</option>
                    </select>
                    {otherAuth[i] !== undefined ? <><label className="visually-hidden" htmlFor={`${id}-auth-other-${i}`}>Custom auth method</label><input className="input" id={`${id}-auth-other-${i}`} aria-label="ACP agent custom auth method" placeholder="auth method (optional)" spellCheck={false} autoComplete="off" value={otherAuth[i]} disabled={!editable} onChange={(e) => { const value = e.target.value; setOtherAuth((state) => ({ ...state, [i]: value })); change(i, { authMethod: value }); }} /></> : null}
                  </AcpField>
                  <div className="acp-field">
                    <span className="acp-field-text"><label className="form-label" htmlFor={entries.length > 0 ? `${id}-env-${i}-0-name` : `${id}-env-add-${i}`}>Environment</label><span className="form-desc">Values are write-only. Leave a value blank to keep the saved secret.</span></span>
                    <span className="acp-field-control"><div className="acp-env-group" role="group" aria-label="ACP agent environment">
                      {entries.length > 0 ? <ul className="launch-env">{entries.map((entry, k) => {
                        const fixed = auth.preset?.env?.find((item) => item.name === entry.name);
                        const setEntry = (name: string, value: string) => change(i, { env: entries.map((item, j) => (j === k ? `${name}=${value}` : `${item.name}=${item.value}`)).join("\n") });
                        return (
                          <li key={`${entry.name}:${k}`} className="launch-env-row">
                            <label className="visually-hidden" htmlFor={`${id}-env-${i}-${k}-name`}>Environment variable {k + 1} name</label>
                            <input className="input launch-mono" id={`${id}-env-${i}-${k}-name`} aria-label={`Environment variable ${k + 1} name`} placeholder="GEMINI_API_KEY" spellCheck={false} autoComplete="off" value={entry.name} disabled={!editable} onChange={(e) => setEntry(e.target.value, entry.value)} />
                            <label className="visually-hidden" htmlFor={`${id}-env-${i}-${k}-value`}>Environment variable {k + 1} value</label>
                            <input className="input launch-mono" id={`${id}-env-${i}-${k}-value`} aria-label={`Environment variable ${k + 1} value`} type={fixed?.value !== undefined ? "text" : "password"} placeholder={fixed?.value ?? "Value"} spellCheck={false} autoComplete="off" value={entry.value} disabled={!editable} onChange={(e) => setEntry(entry.name, e.target.value)} />
                            <button type="button" className="ghost-icon" aria-label={`Remove ${entry.name.trim() || `variable ${k + 1}`}`} disabled={!editable} onClick={() => change(i, { env: entries.filter((_, j) => j !== k).map((item) => `${item.name}=${item.value}`).join("\n") })}><IconX size={14} /></button>
                          </li>
                        );
                      })}</ul> : null}
                      <button id={`${id}-env-add-${i}`} type="button" className="btn btn-small settings-add" disabled={!editable} onClick={() => change(i, { env: [...entries.map((item) => `${item.name}=${item.value}`), "="].join("\n") })}><IconPlus size={12} /> Add variable</button>
                    </div></span>
                  </div>
                </div>
              </div></Collapse>
            </li>
          );})}</ul> : <p className="form-empty">No ACP agents yet.</p>}
          <div><button ref={pickerButton} type="button" className="btn btn-small settings-add" disabled={!editable} onClick={() => choose(true)}><IconPlus size={12} /> Add an ACP agent</button></div>
        </div>
      </div>
      {picker ? <Dialog title="Add an ACP agent" className="acp-picker-dialog" onClose={() => setPicker(false)}><ul className="acp-picker" aria-label="Known ACP agents">
        {ACP_PRESETS.map((preset) => <li key={preset.id}><button type="button" onClick={() => pick(preset)} aria-label={`Add ${preset.name}`}><span className="acp-picker-name">{preset.name}</span><span className="acp-picker-hint">{hint(preset)}</span><span className={available(preset) ? "acp-picker-available" : "acp-picker-missing"}>{listState(preset)}</span></button></li>)}
        <li className="acp-picker-custom"><button type="button" onClick={pickCustom} aria-label="Custom command"><span className="acp-picker-name">Custom command</span><span className="acp-picker-hint">Enter one program and its arguments</span></button></li>
      </ul></Dialog> : null}
    </>
  );
}
