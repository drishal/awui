// Settings → Agents' delegation roles: one collapsible agent-row per named child contract, its description and
// harness/model/access defaults laid out like the neighbouring Launch editor. The existing DelegationModelList supplies
// the model picker and removable chips; role-draft.ts owns every validation and stored-shape rule. Remove offers Undo so
// a mistaken row removal is reversible before Save. Read-only is the execution's own access word, never a tooltip promise.
import { useEffect, useState } from "react";
import type { DelegationRoleSettings, HarnessStatus, ModelInfo } from "../../shared/protocol.js";
import { asHarnessId } from "../../shared/protocol.js";
import { api, errorText } from "../api.js";
import { IconSettings, IconX } from "../icons.js";
import { addRoleModel, newRoleDraft, removeRoleModel, roleDraftOf, roleModelGlob, type RoleDraft } from "../role-draft.js";
import { missingStarters } from "../../shared/starter-roles.js";
import { Collapse } from "./Collapse.js";
import { HarnessMark } from "./HarnessMark.js";
import { Select } from "./Select.js";
import { Switch } from "./Switch.js";
import { ModelPicker } from "./ModelPicker.js";

export type RoleUndo = { role: RoleDraft; saved?: DelegationRoleSettings; at: number };

interface Props {
  roles: RoleDraft[];
  saved: DelegationRoleSettings[];
  harnesses: HarnessStatus[];
  workspaceId: string | null;
  editable: boolean;
  issueFor: (index: number) => string | null;
  onChange: (roles: RoleDraft[]) => void;
  undo: RoleUndo | null;
  onRemove: (undo: RoleUndo) => void;
  onUndo: () => void;
}

export function RoleList({ roles, saved, harnesses, workspaceId, editable, issueFor, onChange, undo, onRemove, onUndo }: Props) {
  const [opened, setOpened] = useState<ReadonlySet<number>>(new Set());
  const [models, setModels] = useState<Record<string, ModelInfo[]>>({});
  const [catalogErrors, setCatalogErrors] = useState<Record<string, string>>({});

  // A role can point at a harness that is now off or unavailable: keep its saved assignment visible and editable rather
  // than silently routing to another harness. The launch refuses an unavailable or incapable read-only target itself.
  const choices = (draft: RoleDraft) => {
    const list = [...harnesses];
    if (draft.harness && !list.some((h) => h.id === draft.harness)) list.push({ id: asHarnessId(draft.harness), displayName: draft.harness, available: false, reason: "Not registered", warnings: [], capabilities: {} as never, overrides: {}, accent: "muted" });
    return [{ id: "", name: "Caller harness", hint: undefined }, ...list.map((h) => ({ id: h.id, name: h.displayName, hint: h.available ? h.version : h.reason }))];
  };

  const starters = missingStarters(roles.map((role) => role.name.trim()));
  const patch = (at: number, change: Partial<RoleDraft>) => onChange(roles.map((role, i) => i === at ? { ...role, ...change } : role));
  const toggle = (at: number) => setOpened((old) => {
    const next = new Set(old);
    if (next.has(at)) next.delete(at);
    else next.add(at);
    return next;
  });

  return (
    <div className="role-list">
      {roles.length > 0 ? (
        <ol className="agent-list" aria-label="Delegation roles">
          {roles.map((draft, at) => {
            const harness = harnesses.find((h) => h.id === draft.harness);
            const open = opened.has(at);
            const issue = issueFor(at);
            const rule = draft.models[0] ?? null;
            return (
              <li className="agent-row role-row" key={at}>
                <div className="agent-row-head">
                  <HarnessMark harness={draft.harness} size={18} className="agent-mark" />
                  <span className="agent-text">
                    <span className="agent-name">{draft.name.trim() || "New role"}</span>
                    <span className="agent-line" title={draft.description.trim() || "No description yet"}>{draft.description.trim() || "No description yet"}</span>
                  </span>
                  <button type="button" className={`ghost-icon agent-launch${open ? " is-on" : ""}`} aria-label={`${draft.name.trim() || "New role"} role settings`} aria-expanded={open} title="Description, harness, model and read-only access" onClick={() => toggle(at)}>
                    <IconSettings size={14} />
                  </button>
                  <button type="button" className="ghost-icon" aria-label={`Remove ${draft.name.trim() || "new role"}`} title="Remove role; you can undo before saving" disabled={!editable} onClick={() => onRemove({ role: draft, saved: saved[at], at })}>
                    <IconX size={14} />
                  </button>
                </div>
                <Collapse open={open} unfurl>
                  <div className="launch-editor role-editor">
                    <label className="launch-field">
                      <span className="launch-label">Name</span>
                      <input className="input launch-mono" aria-label={`Role ${at + 1} name`} placeholder="explorer" maxLength={64} spellCheck={false} autoComplete="off" disabled={!editable} value={draft.name} onChange={(e) => patch(at, { name: e.target.value })} />
                      <span className="launch-hint">A lowercase id the delegating agent supplies as `role`; editing it defines a different role.</span>
                    </label>
                    <label className="launch-field">
                      <span className="launch-label">Description</span>
                      <textarea className="input" aria-label={`Role ${at + 1} description`} rows={2} maxLength={2_000} placeholder="Find concrete evidence; cite file:line." disabled={!editable} value={draft.description} onChange={(e) => patch(at, { description: e.target.value })} />
                      <span className="launch-hint">What this role is for, the routing sentence a delegating agent reads first.</span>
                    </label>
                    <label className="launch-field">
                      <span className="launch-label">Instructions</span>
                      <textarea className="input" aria-label={`Role ${at + 1} instructions`} rows={3} maxLength={16_000} placeholder="How the child reports its work (optional)." disabled={!editable} value={draft.prompt} onChange={(e) => patch(at, { prompt: e.target.value })} />
                      <span className="launch-hint">Extra instructions for the child. Empty uses only the role's access and your brief.</span>
                    </label>
                    <label className="launch-field">
                      <span className="launch-label">Harness</span>
                      <Select label={`Role ${at + 1} harness`} value={draft.harness} disabled={!editable} options={choices(draft).map((h) => ({ value: h.id, label: h.id ? `${h.name}${h.hint ? ` · ${h.hint}` : ""}` : h.name }))} onChange={(harness) => patch(at, { harness, models: [] })} />
                      <span className="launch-hint">{draft.harness ? (harness?.reason ?? "The child runs in this harness; its own defaults fill fields left blank.") : "Use the caller's harness and its defaults."}</span>
                    </label>
                    <div className="launch-field" role="group" aria-label={`Role ${at + 1} model`}>
                      <span className="launch-label">Model</span>
                      {rule ? (
                        <ul className="delegation-model-chips" aria-label={`Role ${at + 1} model patterns`}>
                          <li className="delegation-model-chip">
                            <span className="delegation-model-chip-text" title={rule}>{rule}</span>
                            <button type="button" className="ghost-icon delegation-model-chip-remove" aria-label={`Remove ${rule} from role ${at + 1}`} title="Use the harness default" disabled={!editable} onClick={() => patch(at, { models: removeRoleModel(draft.models, rule) })}>
                              <IconX size={12} />
                            </button>
                          </li>
                        </ul>
                      ) : <p className="form-empty">Harness default</p>}
                      {draft.models.length > 0 && rule?.includes("*") ? <p className="form-error" role="alert">Choose a concrete model, or remove this pattern to use the harness default.</p> : null}
                      <ModelDefaultsPicker harnessId={draft.harness} workspaceId={workspaceId} disabled={!editable || draft.models.length > 0} models={models[draft.harness] ?? []} error={catalogErrors[draft.harness] ?? null} onModels={(list) => setModels((old) => ({ ...old, [draft.harness]: list }))} onError={(error) => setCatalogErrors((old) => ({ ...old, [draft.harness]: error }))} onSelect={(model) => {
                        const next = addRoleModel(draft.models, roleModelGlob(draft.harness, model));
                        if (next.ok) patch(at, { models: next.models });
                      }} />
                      <RoleModelPattern value="" disabled={!editable || draft.models.length > 0} onAdd={(pattern) => {
                        const next = addRoleModel(draft.models, pattern);
                        if (next.ok) patch(at, { models: next.models });
                        return next.issue;
                      }} />
                      <span className="launch-hint">Use the picker's concrete model or remove its chip to leave the harness default. A glob does not become a concrete role target.</span>
                    </div>
                    <label className="launch-field">
                      <span className="launch-label">Thinking level</span>
                      <input className="input" aria-label={`Role ${at + 1} thinking level`} placeholder="Harness default" maxLength={64} autoComplete="off" disabled={!editable} value={draft.thinkingLevel} onChange={(e) => patch(at, { thinkingLevel: e.target.value })} />
                      <span className="launch-hint">The target harness's own level id; checked when the child starts.</span>
                    </label>
                    <div className="launch-field role-access">
                      <span className="launch-label">Access</span>
                      <Switch label={`Role ${at + 1} read-only`} checked={draft.readOnly} disabled={!editable} onChange={(readOnly) => patch(at, { readOnly })} />
                      <span className="launch-hint">{draft.readOnly ? "The server refuses a target without its declared read-only open; it never silently makes a writable child." : "A child may edit files in its workspace and any configured write scope."}</span>
                    </div>
                    {issue ? <span className="launch-issue" role="alert">{issue}</span> : null}
                    {!editable ? <span className="launch-hint">Change these on the machine running the server: they are execution contracts it loads.</span> : null}
                  </div>
                </Collapse>
              </li>
            );
          })}
        </ol>
      ) : <p className="form-empty">No roles yet.</p>}
      <div className="role-actions">
        <button type="button" className="btn btn-small settings-add" disabled={!editable} onClick={() => {
          onChange([...roles, newRoleDraft(harnesses.find((h) => h.available && h.enabled !== false)?.id ?? harnesses[0]?.id ?? "")]);
          setOpened((old) => new Set(old).add(roles.length));
        }}>Add a delegation role</button>
        <button type="button" className="btn btn-small settings-add" disabled={!editable || starters.length === 0} title="Explorer, oracle and designer read; fixer writes in its own worktree. Each runs on the caller's harness until you pick one." onClick={() => onChange([...roles, ...starters.map((role) => ({ ...roleDraftOf(role), isolation: role.isolation }))])}>
          {starters.length === 0 ? "Starter roles added" : "Add starter roles"}
        </button>
      </div>
      {undo ? <div className="role-undo" role="status"><span>Removed {undo.role.name.trim() || "new role"}.</span><button type="button" className="btn btn-small" onClick={onUndo}>Undo</button></div> : null}
    </div>
  );
}

function RoleModelPattern({ value, disabled, onAdd }: { value: string; disabled: boolean; onAdd: (pattern: string) => string | null }) {
  const [draft, setDraft] = useState(value);
  const [issue, setIssue] = useState<string | null>(null);
  const add = () => {
    const refusal = onAdd(draft);
    setIssue(refusal);
    if (!refusal) {
      setDraft("");
    }
  };
  return (
    <>
      <div className="delegation-model-custom">
        <input className="input" type="text" aria-label="Custom role model pattern" placeholder="harness/provider/model" autoComplete="off" spellCheck={false} value={draft} disabled={disabled} onChange={(e) => { setDraft(e.target.value); setIssue(null); }} onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); add(); } }} />
        <button type="button" className="btn btn-small" aria-label="Add role model pattern" disabled={disabled} onClick={add}>Add</button>
      </div>
      {issue ? <p className="form-error" role="alert">{issue}</p> : null}
    </>
  );
}

/** The existing picker adds concrete models only; the outer glob picker remains for policy-wide wildcard lists. */
function ModelDefaultsPicker({ harnessId, workspaceId, disabled, models, error, onModels, onError, onSelect }: {
  harnessId: string;
  workspaceId: string | null;
  disabled: boolean;
  models: ModelInfo[];
  error: string | null;
  onModels: (models: ModelInfo[]) => void;
  onError: (error: string) => void;
  onSelect: (key: string) => void;
}) {
  // The server still owns model catalogues. Workspace scoping matters: a harness can offer different providers per project.
  const load = async () => {
    if (!harnessId || !workspaceId) return;
    try {
      const response = await api<{ models: ModelInfo[] }>(`/api/harnesses/${encodeURIComponent(harnessId)}/models?workspaceId=${encodeURIComponent(workspaceId)}`);
      onModels(response.models);
      onError("");
    } catch (e) { onError(errorText(e)); }
  };
  useEffect(() => { void load(); }, [harnessId, workspaceId]);
  return (
    <div className="role-model-choice">
      <ModelPickerAnchor harnessId={harnessId} workspaceId={workspaceId} disabled={disabled} models={models} onModels={onModels} onSelect={onSelect} load={load} />
      {error ? <p className="muted">Model list unavailable: {error}</p> : null}
    </div>
  );
}

// A wrapper keeps the picker's refresh on this row's loaded catalogue, rather than making its parent drive network state.
function ModelPickerAnchor({ harnessId, workspaceId, disabled, models, onSelect, load }: { harnessId: string; workspaceId: string | null; disabled: boolean; models: ModelInfo[]; onModels: (models: ModelInfo[]) => void; onSelect: (key: string) => void; load: () => Promise<void> }) {
  return (
    <ModelPicker
      models={models}
      current={null}
      harnessId={harnessId || "pi"}
      disabled={disabled || !harnessId || !workspaceId}
      loading={!models.length && !!harnessId && !!workspaceId}
      onSelect={onSelect}
      onRefresh={load}
      emptyLabel="Choose a model"
      triggerLabel="Choose a model"
      triggerAriaLabel="Choose role model"
    />
  );
}
