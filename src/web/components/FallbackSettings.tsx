import { useEffect, useRef, useState } from "react";
import { MAX_FALLBACK_ENTRIES, MAX_FALLBACK_HOPS, type FallbackEntry, type FallbackSettings as Values, type HarnessStatus, type ModelInfo } from "../../shared/protocol.js";
import { moveId } from "../agent-order.js";
import { api } from "../api.js";
import { IconChevronDown, IconChevronUp, IconGrip, IconPlus, IconX } from "../icons.js";
import { FormRow } from "./FormRow.js";
import { Select, type SelectOption } from "./Select.js";
import { Switch } from "./Switch.js";

const MODES = [
  { value: "ask", label: "Ask in chat" },
  { value: "handoff", label: "Continue automatically" },
  { value: "wait", label: "Wait until reset" },
] satisfies { value: Values["on_limit"]; label: string }[];

function Target({ entry, index, harnesses, workspaceId, disabled, onChange }: {
  entry: FallbackEntry;
  index: number;
  harnesses: HarnessStatus[];
  workspaceId: string | null;
  disabled: boolean;
  onChange: (entry: FallbackEntry) => void;
}) {
  const harness = harnesses.find((h) => h.id === entry.harness);
  const [models, setModels] = useState<ModelInfo[] | null>(null);
  const source = harness?.available && harness.enabled !== false && harness.capabilities.supportsModelSelection ? entry.harness : null;
  useEffect(() => {
    setModels(null);
    if (!source || !workspaceId) return;
    let active = true;
    void api<{ models: ModelInfo[] }>(`/api/harnesses/${encodeURIComponent(source)}/models?workspaceId=${encodeURIComponent(workspaceId)}`)
      .then((catalog) => { if (active) setModels(catalog.models); })
      .catch(() => undefined);
    return () => { active = false; };
  }, [source, workspaceId]);
  const agents: SelectOption[] = harnesses.map((h) => ({ value: h.id, label: h.displayName, disabled: !h.available || h.enabled === false }));
  if (!harness) agents.push({ value: entry.harness, label: entry.harness, disabled: true });
  const choices = [{ value: "", label: "Harness default" }, ...(models ?? []).map((model) => ({ value: model.key, label: `${model.name} · ${model.provider}` }))];
  if (entry.model && !choices.some(({ value }) => value === entry.model)) choices.push({ value: entry.model, label: entry.model });
  return (
    <div className="fallback-target">
      <Select label={`Fallback ${index} harness`} value={entry.harness} options={agents} onChange={(value) => onChange({ harness: value })} disabled={disabled} wide />
      {models && models.length > 0 ? (
        <Select label={`Fallback ${index} model`} value={entry.model ?? ""} options={choices} onChange={(value) => onChange({ ...entry, model: value || undefined, thinking: undefined })} disabled={disabled} wide />
      ) : (
        <input className="input" aria-label={`Fallback ${index} model`} placeholder="Harness default model" value={entry.model ?? ""} maxLength={512}
          disabled={disabled || harness?.capabilities.supportsModelSelection === false} onChange={(e) => onChange({ ...entry, model: e.target.value || undefined })} />
      )}
      {harness?.capabilities.supportsThinkingLevel || entry.thinking ? (
        <input className="input" aria-label={`Fallback ${index} thinking level`} placeholder="Default thinking level" value={entry.thinking ?? ""} maxLength={128}
          disabled={disabled} onChange={(e) => onChange({ ...entry, thinking: e.target.value || undefined })} />
      ) : null}
    </div>
  );
}

export function FallbackSettings({ values, harnesses, workspaceId, editable, active, shows, onChange }: {
  values: Values;
  harnesses: HarnessStatus[];
  workspaceId: string | null;
  editable: boolean;
  active: boolean;
  shows: (row: string) => boolean;
  onChange: (values: Values) => void;
}) {
  const drag = useRef<number | null>(null);
  const move = (from: number, to: number) => {
    const indices = values.chain.map((_, i) => String(i));
    const shifted = moveId(indices, from, to);
    if (shifted !== indices) onChange({ ...values, chain: shifted.map((i) => values.chain[Number(i)]!) });
  };
  const add = harnesses.find((h) => h.available && h.enabled !== false && !values.chain.some((entry) => entry.harness === h.id && !entry.model))
    ?? harnesses.find((h) => h.available && h.enabled !== false);
  return (
    <>
      <h3>Fallbacks</h3>
      <div className="form-card">
        <FormRow row="on-limit" hidden={!shows("on-limit")} label="When a run reaches its usage limit">
          <Select label="When a run reaches its usage limit" value={values.on_limit} options={MODES} disabled={!editable}
            onChange={(value) => onChange({ ...values, on_limit: MODES.find((mode) => mode.value === value)!.value })} />
        </FormRow>
        <FormRow row="copy" hidden={!shows("copy")} label="Copy full transcript" desc="Turn off to carry over a compact briefing." toggle>
          <Switch label="Copy full transcript" checked={values.how === "copy"} disabled={!editable}
            onChange={(copy) => onChange({ ...values, how: copy ? "copy" : "summary" })} />
        </FormRow>
        <FormRow row="max-hops" hidden={!shows("max-hops")} label="Maximum handoffs" desc="Once this limit is reached, the chat waits for a known reset.">
          <Select label="Maximum handoffs" value={String(values.max_hops)}
            options={Array.from({ length: MAX_FALLBACK_HOPS + 1 }, (_, n) => ({ value: String(n), label: String(n) }))}
            disabled={!editable} onChange={(value) => onChange({ ...values, max_hops: Number(value) })} />
        </FormRow>
        <FormRow row="fallback-chain" hidden={!shows("fallback-chain")} label="Fallback chain" desc="Agents are tried in order. Unavailable agents are skipped." stack>
          {values.chain.length > 0 ? <div className="agent-profiles fallback-list">
            {values.chain.map((entry, index) => (
              <div key={index} className="agent-row fallback-row" role="group" aria-label={`Fallback ${index + 1}`}
                onDragOver={(e) => { if (drag.current !== null) e.preventDefault(); }}
                onDrop={(e) => {
                  if (drag.current === null) return;
                  e.preventDefault();
                  move(drag.current, index);
                  drag.current = null;
                }}>
                <Target entry={entry} index={index + 1} harnesses={harnesses} workspaceId={active ? workspaceId : null} disabled={!editable}
                  onChange={(next) => onChange({ ...values, chain: values.chain.map((old, i) => i === index ? next : old) })} />
                <div className="fallback-order">
                  <button type="button" className="ghost-icon" aria-label={`Move fallback ${index + 1} up`} disabled={!editable || index === 0} onClick={() => move(index, index - 1)}><IconChevronUp size={14} /></button>
                  <button type="button" className="ghost-icon" aria-label={`Move fallback ${index + 1} down`} disabled={!editable || index === values.chain.length - 1} onClick={() => move(index, index + 1)}><IconChevronDown size={14} /></button>
                  <button type="button" className="ghost-icon" aria-label={`Remove fallback ${index + 1}`} disabled={!editable}
                    onClick={() => onChange({ ...values, chain: values.chain.filter((_, i) => i !== index) })}><IconX size={14} /></button>
                  <span draggable={editable} aria-hidden="true" onDragStart={(e) => {
                    drag.current = index;
                    e.dataTransfer.effectAllowed = "move";
                    e.dataTransfer.setData("text/plain", String(index));
                  }} onDragEnd={() => { drag.current = null; }}><IconGrip size={14} /></span>
                </div>
              </div>
            ))}
          </div> : null}
          <button type="button" className="btn btn-small settings-add" disabled={!editable || !add || values.chain.length >= MAX_FALLBACK_ENTRIES}
            onClick={() => { if (add) onChange({ ...values, chain: [...values.chain, { harness: add.id }] }); }}><IconPlus size={14} /> Add fallback</button>
        </FormRow>
      </div>
    </>
  );
}
