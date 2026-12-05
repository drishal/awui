// The "Add an ACP agent" dialog: three steps (Agent, Identity, Config) over the
// reviewed preset catalogue, the ACP registry, or a command typed by hand. It
// builds the settings row only; the server tests the agent after Settings saves.
//
// The registry is a list fetched when the dialog opens, so the dialog never
// blocks on it: the presets are there at once, and the list is a bounded scroll
// that falls back to the built-in presets when the registry cannot be reached.
import { useEffect, useId, useMemo, useRef, useState } from "react";
import type { AcpPreset } from "../../shared/acp-presets.js";
import { ACP_PRESETS, presetForCommand } from "../../shared/acp-presets.js";
import { joinCommandLine, slugFor, splitCommandLine } from "../../shared/acp-command.js";
import type { AcpDetectResponse, AcpRegistryAgent, AcpRegistryResponse } from "../../shared/protocol.js";
import type { AcpAgentRow } from "../acp-agent-rows.js";
import {
  draftFromPreset,
  draftFromRegistry,
  draftToRow,
  emptyDraft,
  envTextOf,
  idProblem,
  monogramOf,
  presetAdded,
  presetBuiltInMark,
  presetMissing,
  rowHasLaunch,
  type AcpDraft,
  type AcpEnvRow,
} from "../acp-add-flow.js";
import { api } from "../api.js";
import { IconCheck, IconNewTab, IconSearch, IconX } from "../icons.js";
import { Dialog } from "./Dialog.js";
import { HarnessMark } from "./HarnessMark.js";

type Step = 1 | 2 | 3;

/** The preset or registry entry the person picked in step 1. */
type Selection = { kind: "preset"; preset: AcpPreset } | { kind: "agent"; agent: AcpRegistryAgent };

const STEPS: ReadonlyArray<{ step: Step; label: string }> = [
  { step: 1, label: "Agent" },
  { step: 2, label: "Identity" },
  { step: 3, label: "Config" },
];

/** A pointer that hovers decides focus: a phone's keyboard would cover the list on open. */
const finePointer = (): boolean => !(window.matchMedia?.("(pointer: coarse)").matches ?? false);

/** Registry ids a reviewed preset already covers: the preset wins, so the entry is left out. */
const PRESET_REGISTRY_IDS = new Set(ACP_PRESETS.map((preset) => preset.registryId).filter((id): id is string => id !== undefined));

/** A mark for a tile or row: the registry's icon, a built-in harness's, else a monogram square. */
function Mark({ icon, harness, name, large = false }: { icon?: string; harness?: string; name: string; large?: boolean }) {
  if (icon) return <HarnessMark maskUrl={icon} size={large ? 32 : 20} />;
  if (harness) return <HarnessMark harness={harness} size={large ? 32 : 20} />;
  return <span className={`acp-monogram${large ? " is-large" : ""}`} aria-hidden="true">{monogramOf(name)}</span>;
}

/** A preset's words with `spans` as inline code: the catalogue writes the commands a person runs that way. */
function Words({ text }: { text: string }) {
  const parts = text.split("`");
  if (parts.length === 1) return <>{text}</>;
  return <>{parts.map((part, index) => (index % 2 === 1 ? <code key={index}>{part}</code> : part))}</>;
}

export function AcpAddDialog({ existing, onAdd, onClose }: {
  /** The rows the form holds now: an entry they already have is "Added", and its id is taken. */
  existing: readonly AcpAgentRow[];
  onAdd: (row: AcpAgentRow) => void;
  onClose: () => void;
}) {
  const uid = useId();
  const [step, setStep] = useState<Step>(1);
  /** Where Back goes from the Config step: the Identity step, or the Agent step for a typed command. */
  const [backTo, setBackTo] = useState<Step>(1);
  const [selection, setSelection] = useState<Selection | null>(null);
  const [draft, setDraft] = useState<AcpDraft | null>(null);
  /** A manual draft takes its id from its name until the id is edited. */
  const [autoId, setAutoId] = useState(true);
  const [idTouched, setIdTouched] = useState(false);
  const [commandText, setCommandText] = useState("");
  const [otherAuth, setOtherAuth] = useState<string | undefined>(undefined);
  const [registry, setRegistry] = useState<AcpRegistryResponse | null>(null);
  const [registryFailed, setRegistryFailed] = useState(false);
  const [found, setFound] = useState<Record<string, boolean>>({});
  const [query, setQuery] = useState("");
  const [expanded, setExpanded] = useState(false);
  const search = useRef<HTMLInputElement>(null);
  const commandField = useRef<HTMLInputElement>(null);
  const wantsCommandFocus = useRef(false);
  const asked = useRef(new Set<string>());
  const taken = useMemo(() => new Set(existing.map((row) => row.id.trim()).filter(Boolean)), [existing]);

  // One local detection per program, in request-sized batches: the tile's
  // "Not found" and a registry row's "Install first" both read it.
  const detect = (commands: ReadonlyArray<string | undefined>) => {
    const fresh = [...new Set(commands.filter((command): command is string => command !== undefined && command !== ""))].filter((command) => !asked.current.has(command));
    for (const command of fresh) asked.current.add(command);
    for (let at = 0; at < fresh.length; at += 32) {
      const batch = fresh.slice(at, at + 32);
      void api<AcpDetectResponse>("/api/settings/acp/detect", { method: "POST", body: { commands: batch } })
        .then((response) => setFound((state) => ({ ...state, ...response.found })))
        .catch(() => undefined);
    }
  };

  useEffect(() => {
    let live = true;
    api<AcpRegistryResponse>("/api/settings/acp/registry")
      .then((response) => { if (live) setRegistry(response); })
      .catch(() => { if (live) setRegistryFailed(true); });
    return () => { live = false; };
  }, []);

  useEffect(() => {
    detect(["npx", "uvx", ...ACP_PRESETS.map((preset) => preset.bin)]);
    if (finePointer()) search.current?.focus();
    // Once, when the dialog opens: the search is where a person decides.
  }, []);

  useEffect(() => {
    if (registry) detect(registry.agents.map((agent) => agent.launch?.command));
    // The registry's own programs are asked once the list arrives.
  }, [registry]);

  useEffect(() => {
    if (step !== 3 || !wantsCommandFocus.current) return;
    wantsCommandFocus.current = false;
    if (finePointer()) commandField.current?.focus();
  }, [step]);

  const offline = registryFailed || registry?.source === "offline";
  const loading = registry === null && !registryFailed;
  const registryIcons = useMemo(() => {
    const map = new Map<string, string>();
    for (const agent of registry?.agents ?? []) if (agent.icon) map.set(agent.id, agent.icon);
    return map;
  }, [registry]);
  const presetIcon = (preset: AcpPreset): string | undefined => (preset.registryId ? registryIcons.get(preset.registryId) : undefined);

  const matches = (name: string, description: string): boolean => {
    const text = query.trim().toLowerCase();
    return text === "" || name.toLowerCase().includes(text) || description.toLowerCase().includes(text);
  };
  const gridPresets = (expanded ? ACP_PRESETS : ACP_PRESETS.filter((preset) => preset.featured).slice(0, 8))
    .filter((preset) => matches(preset.name, preset.blurb));

  /** The list's rows: the registry, or the built-in presets it was reviewed from when it is unreachable. */
  const listRows = useMemo(() => {
    if (offline) {
      return ACP_PRESETS.filter((preset) => !preset.featured)
        .filter((preset) => matches(preset.name, preset.blurb))
        .map((preset) => ({
          key: `preset-${preset.id}`,
          name: preset.name,
          description: preset.blurb,
          homepage: preset.docs,
          icon: undefined,
          harness: presetBuiltInMark(preset),
          preset,
          agent: undefined as AcpRegistryAgent | undefined,
          command: preset.bin,
          args: preset.args,
        }));
    }
    return (registry?.agents ?? [])
      .filter((agent) => !PRESET_REGISTRY_IDS.has(agent.id))
      .filter((agent) => matches(agent.name, agent.description))
      .map((agent) => ({
        key: agent.id,
        name: agent.name,
        description: agent.description,
        homepage: agent.homepage,
        icon: agent.icon,
        harness: undefined,
        preset: undefined as AcpPreset | undefined,
        agent,
        command: agent.launch?.command ?? "",
        args: agent.launch?.args ?? [],
      }));
    // `matches` reads the query, so it is a dependency.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [offline, registry, query]);

  const selectedPreset = selection?.kind === "preset" ? selection.preset : undefined;
  const selectedAgent = selection?.kind === "agent" ? selection.agent : undefined;

  const begin = (next: Selection) => {
    const built = next.kind === "preset" ? draftFromPreset(next.preset, taken) : draftFromRegistry(next.agent, taken);
    if (!built) return;
    setSelection(next);
    setDraft(built);
    setCommandText(joinCommandLine(built.command, built.args === "" ? [] : built.args.split("\n")));
    setAutoId(false);
    setIdTouched(false);
    setOtherAuth(undefined);
    setBackTo(1);
    setStep(2);
  };
  const manual = (atConfig: boolean) => {
    const next = emptyDraft();
    setSelection(null);
    setDraft(next);
    setCommandText("");
    setAutoId(true);
    setIdTouched(false);
    setOtherAuth(undefined);
    setBackTo(1);
    if (atConfig) {
      wantsCommandFocus.current = true;
      setStep(3);
    } else {
      setStep(2);
    }
  };
  const startConfig = () => {
    if (!draft) return;
    setBackTo(2);
    setStep(3);
  };
  const changeName = (name: string) => setDraft((state) => (state === null ? state : {
    ...state,
    name,
    ...(autoId ? { id: name.trim() === "" ? "" : slugFor(name, name, taken) } : {}),
  }));
  const changeId = (id: string) => {
    setIdTouched(true);
    setDraft((state) => (state === null ? state : { ...state, id }));
  };
  const changeEnv = (index: number, patch: Partial<AcpEnvRow>) => setDraft((state) => (state === null ? state : {
    ...state,
    env: state.env.map((row, at) => (at === index ? { ...row, ...patch } : row)),
  }));
  const removeEnv = (index: number) => setDraft((state) => (state === null ? state : { ...state, env: state.env.filter((_, at) => at !== index) }));

  const parsed = splitCommandLine(commandText);
  const commandProblem = commandText.trim() !== "" && parsed.error ? parsed.error : null;
  const preset = parsed.command === "" ? undefined : presetForCommand(parsed.command, parsed.args);
  const problem = draft && (idTouched || draft.id !== "") ? idProblem(draft.id, taken) : null;
  const ready = draft !== null && draft.name.trim() !== "" && idProblem(draft.id, taken) === null;

  const add = () => {
    if (!draft || parsed.error || parsed.command === "") return;
    const name = draft.name.trim() || (parsed.command.split(/[\\/]/).pop() ?? parsed.command);
    const id = draft.id.trim() || slugFor(parsed.command, name, taken);
    onAdd(draftToRow({ ...draft, id, name, command: parsed.command, args: parsed.args.join("\n") }));
    onClose();
  };

  const authOptions: Array<{ value: string; label: string }> = [{ value: "", label: "Agent default" }];
  for (const method of preset?.authMethods ?? []) authOptions.push({ value: method.id, label: method.label });
  if (draft && draft.authMethod !== "" && !authOptions.some((option) => option.value === draft.authMethod)) authOptions.push({ value: draft.authMethod, label: draft.authMethod });
  authOptions.push({ value: "__other", label: "Other…" });

  return (
    <Dialog title="Add an ACP agent" subtitle="Pick an agent awui can start on this machine." className="acp-add-dialog" onClose={onClose}>
      <ol className="acp-steps" aria-label="Steps">
        {STEPS.map((item) => {
          const done = item.step < step;
          const label = (
            <>
              <span className="acp-step-num" aria-hidden="true">{done ? <IconCheck size={11} /> : item.step}</span>
              <span className="acp-step-label">{item.label}</span>
            </>
          );
          return (
            <li key={item.step}>
              {done
                ? <button type="button" className="acp-step is-done" onClick={() => setStep(item.step)}>{label}</button>
                : <span className="acp-step" aria-current={item.step === step ? "step" : undefined}>{label}</span>}
            </li>
          );
        })}
      </ol>

      {step === 1 ? (
        <div className="acp-add-step">
          <p className="form-label acp-add-label">Featured</p>
          <ul className={`acp-tiles${expanded ? "" : " is-closed"}`} aria-label="Featured agents">
            {gridPresets.map((item) => {
              const selected = selectedPreset?.id === item.id;
              const added = presetAdded(item, existing);
              const missing = !added && presetMissing(item, found);
              return (
                <li key={item.id}>
                  <button type="button" className={`acp-tile${selected ? " is-selected" : ""}`} aria-pressed={selected} onClick={() => setSelection({ kind: "preset", preset: item })}>
                    <span className="acp-tile-mark"><Mark icon={presetIcon(item)} harness={presetBuiltInMark(item)} name={item.name} /></span>
                    <span className="acp-tile-name">{item.name}</span>
                    <span className="acp-tile-state">
                      {selected ? <IconCheck size={13} className="acp-tile-check" /> : added ? "Added" : missing ? "Not found" : null}
                    </span>
                  </button>
                </li>
              );
            })}
          </ul>
          <button type="button" className="acp-more" onClick={() => setExpanded((state) => !state)}>{expanded ? "Show less" : "Show more"}</button>

          <div className="acp-divider"><span>Or choose from the ACP registry</span></div>

          <div className="acp-toolbar">
            <div className="acp-search">
              <IconSearch size={14} className="acp-search-icon" />
              <label className="visually-hidden" htmlFor={`${uid}-search`}>Search agents</label>
              <input ref={search} id={`${uid}-search`} className="input acp-search-input" type="search" placeholder="Search agents…" autoComplete="off" spellCheck={false} value={query} onChange={(event) => setQuery(event.target.value)} />
            </div>
            <div className="acp-toolbar-actions">
              <button type="button" className="btn btn-small" onClick={() => manual(false)}>Enter manually</button>
              <button type="button" className="btn btn-small" onClick={() => manual(true)}>Local ACP command</button>
            </div>
          </div>

          {offline ? <p className="acp-registry-note">Registry not reachable. Showing built-in presets.</p> : null}
          {loading ? (
            <div className="acp-registry is-loading" aria-hidden="true">
              {[0, 1, 2].map((row) => (
                <div key={row} className="acp-skel">
                  <span className="acp-skel-mark" />
                  <span className="acp-skel-lines"><span className="acp-skel-bar" /><span className="acp-skel-bar is-sub" /></span>
                </div>
              ))}
            </div>
          ) : listRows.length === 0 ? (
            <p className="form-empty acp-registry-empty">No agents match.</p>
          ) : (
            <ul className="acp-registry" aria-label="ACP registry">
              {listRows.map((row) => {
                const isSelected = row.agent !== undefined ? selectedAgent?.id === row.agent.id : selectedPreset?.id === row.preset?.id;
                const added = existing.some((saved) => saved.id.trim() === (row.preset?.id ?? row.agent?.id ?? "") || rowHasLaunch(saved, row.command, row.args));
                const launchable = row.agent === undefined || row.agent.launch !== undefined;
                // A binary the person has not installed says so beside its name; Add is one button on every row.
                const installFirst = row.agent?.launch?.kind === "binary" && found[row.command] === false;
                return (
                  <li key={row.key} className="acp-reg">
                    <button
                      type="button"
                      className={`acp-reg-select${isSelected ? " is-selected" : ""}`}
                      aria-pressed={isSelected}
                      disabled={!launchable}
                      onClick={() => {
                        if (row.preset) setSelection({ kind: "preset", preset: row.preset });
                        else if (row.agent) setSelection({ kind: "agent", agent: row.agent });
                      }}
                    >
                      <Mark icon={row.icon} harness={row.harness} name={row.name} />
                      <span className="acp-reg-text">
                        <span className="acp-reg-title">
                          <span className="acp-reg-name">{row.name}</span>
                          {!added && installFirst ? <span className="acp-reg-tag">Install first</span> : null}
                          {!added && !launchable ? <span className="acp-reg-tag">Unavailable</span> : null}
                        </span>
                        <span className="acp-reg-desc">{row.description}</span>
                      </span>
                    </button>
                    {row.homepage ? <a className="icon-btn acp-reg-link" href={row.homepage} target="_blank" rel="noreferrer" aria-label={`Open ${row.name} website`}><IconNewTab size={13} /></a> : <span className="acp-reg-link" aria-hidden="true" />}
                    {added ? <button type="button" className="btn btn-small acp-reg-action" disabled>Added</button> : null}
                    {added ? null : launchable ? (
                      <button
                        type="button"
                        className="btn btn-small acp-reg-action"
                        aria-label={`Add ${row.name}`}
                        onClick={() => {
                          if (row.preset) begin({ kind: "preset", preset: row.preset });
                          else if (row.agent) begin({ kind: "agent", agent: row.agent });
                        }}
                      >Add</button>
                    ) : <span className="acp-reg-action" aria-hidden="true" />}
                  </li>
                );
              })}
            </ul>
          )}
        </div>
      ) : null}

      {step === 2 && draft ? (
        <div className="acp-add-step acp-form">
          <div className="acp-form-field">
            <label className="form-label" htmlFor={`${uid}-name`}>Name</label>
            <input id={`${uid}-name`} className="input" value={draft.name} autoComplete="off" onChange={(event) => changeName(event.target.value)} />
            <span className="form-desc">What the agent menus call it.</span>
          </div>
          <div className="acp-form-field">
            <label className="form-label" htmlFor={`${uid}-id`}>Id</label>
            <input
              id={`${uid}-id`}
              className="input"
              value={draft.id}
              autoComplete="off"
              spellCheck={false}
              aria-invalid={problem ? true : undefined}
              aria-describedby={problem ? `${uid}-id-error` : undefined}
              onChange={(event) => changeId(event.target.value)}
            />
            {problem
              ? <p className="acp-error" id={`${uid}-id-error`} role="alert">{problem}</p>
              : <span className="form-desc">Used in config.yml and URLs. Lowercase letters, digits and dashes.</span>}
          </div>
          <div className="acp-form-field">
            <span className="form-label">Icon</span>
            <div className="acp-icon-preview">
              <Mark large icon={selectedPreset ? presetIcon(selectedPreset) : selectedAgent?.icon} harness={selectedPreset ? presetBuiltInMark(selectedPreset) : undefined} name={draft.name || draft.id} />
              <span className="form-desc">You can upload your own icon after you save.</span>
            </div>
          </div>
        </div>
      ) : null}

      {step === 3 && draft ? (
        <div className="acp-add-step acp-form">
          <div className="acp-form-field">
            <label className="form-label" htmlFor={`${uid}-command`}>Command line</label>
            <input
              ref={commandField}
              id={`${uid}-command`}
              className="input acp-mono-field"
              value={commandText}
              placeholder="agy acp"
              autoComplete="off"
              spellCheck={false}
              aria-invalid={commandProblem ? true : undefined}
              aria-describedby={commandProblem ? `${uid}-command-error` : undefined}
              onChange={(event) => setCommandText(event.target.value)}
            />
            {commandProblem ? <p className="acp-error" id={`${uid}-command-error`} role="alert">{commandProblem}</p> : null}
            <span className="form-desc">The program and its arguments, as you would type them.</span>
          </div>
          <p className="acp-preview"><span className="acp-preview-label">Runs</span><code>{parsed.error || parsed.command === "" ? "—" : joinCommandLine(parsed.command, parsed.args)}</code></p>
          <div className="acp-form-field">
            <label className="form-label" htmlFor={`${uid}-auth`}>Auth method</label>
            <select
              id={`${uid}-auth`}
              className="input"
              value={otherAuth !== undefined ? "__other" : draft.authMethod}
              onChange={(event) => {
                const value = event.target.value;
                if (value === "__other") {
                  setOtherAuth(draft.authMethod);
                  return;
                }
                setOtherAuth(undefined);
                setDraft({ ...draft, authMethod: value });
              }}
            >
              {authOptions.map((option) => <option key={option.value === "" ? "default" : option.value} value={option.value}>{option.label}</option>)}
            </select>
            {otherAuth !== undefined ? (
              <>
                <label className="visually-hidden" htmlFor={`${uid}-auth-other`}>Custom auth method</label>
                <input
                  id={`${uid}-auth-other`}
                  className="input acp-mono-field"
                  placeholder="auth method id"
                  autoComplete="off"
                  spellCheck={false}
                  value={otherAuth}
                  onChange={(event) => {
                    setOtherAuth(event.target.value);
                    setDraft({ ...draft, authMethod: event.target.value });
                  }}
                />
              </>
            ) : null}
            <span className="form-desc">Which sign-in the agent uses. Leave on default unless the agent asks.</span>
          </div>
          <div className="acp-form-field">
            <span className="form-label">Environment</span>
            {draft.env.length === 0 ? null : (
              <ul className="acp-env" aria-label="Environment variables">
                {draft.env.map((entry, index) => (
                  <li key={`${entry.name}:${index}`} className="acp-env-row">
                    <div className="acp-env-fields">
                      <label className="visually-hidden" htmlFor={`${uid}-env-${index}-name`}>Environment variable {index + 1} name</label>
                      <input id={`${uid}-env-${index}-name`} className="input acp-mono-field acp-env-name" placeholder="GEMINI_API_KEY" autoComplete="off" spellCheck={false} value={entry.name} onChange={(event) => changeEnv(index, { name: event.target.value })} />
                      <label className="visually-hidden" htmlFor={`${uid}-env-${index}-value`}>Environment variable {index + 1} value</label>
                      <input
                        id={`${uid}-env-${index}-value`}
                        className="input acp-mono-field acp-env-value"
                        placeholder={entry.optional ? "Leave empty" : "Value"}
                        type={entry.fixed ? "text" : "password"}
                        autoComplete="off"
                        spellCheck={false}
                        value={entry.value}
                        onChange={(event) => changeEnv(index, { value: event.target.value })}
                      />
                      <button type="button" className="ghost-icon acp-env-remove" aria-label={`Remove ${entry.name.trim() || `variable ${index + 1}`}`} onClick={() => removeEnv(index)}><IconX size={13} /></button>
                    </div>
                    {entry.label ? <span className="form-desc acp-env-help">{entry.label}</span> : null}
                  </li>
                ))}
              </ul>
            )}
            <button type="button" className="btn btn-small acp-env-add" onClick={() => setDraft({ ...draft, env: [...draft.env, { name: "", value: "" }] })}>Add variable</button>
            <span className="form-desc">Values are write-only. A blank value keeps the saved secret.</span>
          </div>
          {preset?.signIn ? <p className="acp-note"><span className="acp-note-label">Sign in</span> <Words text={preset.signIn} /></p> : null}
          {preset?.install ? (
            <p className="acp-note">
              <span className="acp-note-label">Setup</span> <Words text={preset.install} />
              {preset.docs ? <> · <a href={preset.docs} target="_blank" rel="noreferrer">Docs</a></> : null}
            </p>
          ) : null}
          <p className="acp-note">After you save Settings, awui tests the agent and shows Ready, Needs sign-in or Failed.</p>
        </div>
      ) : null}

      <div className="acp-add-foot">
        <button type="button" className="btn btn-ghost" onClick={onClose}>Cancel</button>
        {step > 1 ? <button type="button" className="btn btn-ghost" onClick={() => setStep(step === 3 ? backTo : 1)}>Back</button> : null}
        <span className="acp-add-spacer" />
        {step === 1 ? <button type="button" className="btn btn-ghost" onClick={() => manual(false)}>Configure manually</button> : null}
        {step === 1
          ? <button type="button" className="btn btn-primary" disabled={selection === null} onClick={() => selection && begin(selection)}>Continue</button>
          : step === 2
            ? <button type="button" className="btn btn-primary" disabled={!ready} onClick={startConfig}>Continue</button>
            : <button type="button" className="btn btn-primary" disabled={parsed.error !== undefined || parsed.command === ""} onClick={add}>Add agent</button>}
      </div>
    </Dialog>
  );
}
