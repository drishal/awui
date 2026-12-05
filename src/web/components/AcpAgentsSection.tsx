// Settings → ACP agents: a picker for the reviewed static catalogue, then a
// single-line command editor. Existing entries are compact records; Advanced
// holds their id, one-argument-per-line spelling, auth method and mark upload.
// Environment values are write-only: empty lines preserve the server's value,
// so the browser never sees a stored secret.
import { useId, useRef, useState } from "react";
import type { AcpAgentPatch, AcpAgentProbe, HarnessStatus } from "../../shared/protocol.js";
import { ACP_PRESETS, type AcpPreset } from "../../shared/acp-presets.js";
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

export function AcpAgentsSection({ values, harnesses, editable, savedIds, icons, lateRows, onMark, onChange }: Props) {
  const [picker, setPicker] = useState(false);
  const [rows, setRows] = useState<Row[]>([]);
  const [loaded, setLoaded] = useState<AcpAgentRow[] | null>(null);
  const [advanced, setAdvanced] = useState<ReadonlySet<number>>(new Set());
  const [commandError, setCommandError] = useState<string | null>(null);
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
  const changeCommand = (i: number, command: string) => {
    const result = splitCommandLine(command);
    if (result.error) {
      setCommandError(result.error);
      change(i, { command });
      return;
    }
    setCommandError(null);
    change(i, { command: result.command, args: result.args.join("\n") });
  };
  const remove = (i: number) => emit(rows.filter((_, j) => j !== i));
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
          <span className="form-row-text"><span className="form-label">Agents</span><span className="form-desc">Advanced keeps the id, one-argument-per-line spelling, auth method and mark. Blank environment values keep the server's secret.</span></span>
          {rows.length > 0 ? <ul className="instance-rows" aria-label="ACP agents">{rows.map((row, i) => (
            <li key={`${row.id}:${i}`} className="acp-record">
              <div className="acp-record-head"><HarnessMark harness={icons[row.id.trim()] !== undefined ? { id: asHarnessId(row.id.trim()), icon: icons[row.id.trim()] } : harnesses.find((h) => h.id === row.id.trim())} size={18} /><span className="acp-record-name">{row.name || row.id}</span><span className="acp-record-command">{joinCommandLine(row.command, row.args.split("\n"))}</span></div>
              <div className="acp-record-actions"><button type="button" className="btn btn-small" disabled={!editable || !saved.has(row.id.trim()) || !hasCommand(row) || attempt[row.id]?.busy} onClick={() => void test(i)}>Test</button><button type="button" className="ghost-icon" aria-label={`Remove ${row.name || row.id || "agent"}`} title="Remove agent" disabled={!editable} onClick={() => remove(i)}><IconX size={14} /></button></div>
              {attempt[row.id]?.busy ? <span className="form-desc">Testing…</span> : null}
              {attempt[row.id]?.error ? <span className="notice notice-error" role="alert">{attempt[row.id]?.error}</span> : null}
              {attempt[row.id]?.result?.needsSignIn ? <span className="form-desc">Needs sign-in: {attempt[row.id]?.result?.signInMethods?.map((method) => method.name).join(", ")}.</span> : attempt[row.id]?.result?.ready ? <span className="form-desc">Ready.</span> : null}
              {uploadErrors[row.id] ? <span className="notice notice-error" role="alert">{uploadErrors[row.id]}</span> : null}
              <div className="acp-advanced-toggle"><button type="button" className="btn btn-small btn-ghost" aria-expanded={advanced.has(i)} aria-controls={`${id}-advanced-${i}`} onClick={() => setAdvanced((state) => { const next = new Set(state); if (next.has(i)) next.delete(i); else next.add(i); return next; })}>Advanced<IconChevronDown className="fold-chevron" size={13} /></button></div>
              <Collapse open={advanced.has(i)} unfurl><div id={`${id}-advanced-${i}`} className="acp-advanced">
                <label className="form-label" htmlFor={`${id}-id-${i}`}>Id</label><input className="input" id={`${id}-id-${i}`} aria-label="ACP agent id" placeholder="gemini" value={row.id} disabled={!editable} onChange={(e) => change(i, { id: e.target.value })} />
                <input className="input" aria-label="ACP agent command" placeholder="gemini --acp" value={row.command} disabled={!editable} onChange={(e) => changeCommand(i, e.target.value)} />
                {commandError ? <span className="form-desc">{commandError}</span> : null}
                <textarea className="input" aria-label="ACP agent arguments" placeholder="--acp" rows={2} value={row.args} disabled={!editable} onChange={(e) => change(i, { args: e.target.value })} />
                <input className="input" aria-label="ACP agent auth method" placeholder="auth method (optional)" value={row.authMethod ?? ""} disabled={!editable} onChange={(e) => change(i, { authMethod: e.target.value })} />
                <textarea className="input" aria-label="ACP agent environment" placeholder="GEMINI_API_KEY=" rows={2} value={row.env} disabled={!editable} onChange={(e) => change(i, { env: e.target.value })} />
                <div className="acp-agent-mark" data-icon-state={uploadErrors[row.id] ? "error" : markSaved[row.id] ? "Saved." : ""}>
                  <span className="form-label">Agent icon</span>
                  <span className="form-desc">Optional. Cropped to a square 64 × 64 PNG in the browser. Never fetched from an icon service.</span>
                  <label className={`btn btn-small${!editable || (icons[row.id.trim()] ?? harnesses.find((h) => h.id === row.id.trim())?.icon) ? "" : ""}`} aria-disabled={!editable}>{(icons[row.id.trim()] ?? harnesses.find((h) => h.id === row.id.trim())?.icon) ? "Change icon" : "Upload icon"}<input type="file" aria-label={`Upload icon for ${row.name || row.id}`} accept="image/png,image/jpeg,image/webp,image/gif,image/svg+xml" disabled={!editable || !saved.has(row.id.trim())} onChange={(e) => { const file = e.target.files?.[0] ?? null; e.target.value = ""; if (file) void changeMark(row, file); }} /></label>
                  {(icons[row.id.trim()] ?? harnesses.find((h) => h.id === row.id.trim())?.icon) ? <button type="button" className="btn btn-small btn-ghost" disabled={!editable} onClick={() => void changeMark(row, null)} aria-label={`Remove icon for ${row.name || row.id}`}>Remove</button> : null}
                </div>
              </div></Collapse>
            </li>
          ))}</ul> : <p className="form-empty">No ACP agents yet.</p>}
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
