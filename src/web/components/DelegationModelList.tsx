// Allowed/denied delegation-model list: removable glob chips plus the existing model picker.
// Chips are the source of truth; the saved value is the same string[] the server stores.
import { useEffect, useMemo, useState } from "react";
import type { HarnessStatus, ModelInfo } from "../../shared/protocol.js";
import { modelRuleMatches } from "../../shared/model-policy.js";
import { api, errorText } from "../api.js";
import { IconX } from "../icons.js";
import { ModelPicker } from "./ModelPicker.js";

/** The same rules as the server's settings schema (protocol.ts / user-config.ts). */
const MAX_RULES = 64;
const MAX_RULE_LEN = 512;
const RULE_SHAPE = /^\S+\/\S+$/;

type Catalog = { models: ModelInfo[]; error: string | null };

export function validateDelegationModelRule(value: string): string | null {
  const rule = value.trim();
  if (!rule) return "Enter a harness/model glob.";
  if (rule.length > MAX_RULE_LEN) return `A pattern must be at most ${MAX_RULE_LEN} characters.`;
  if (!RULE_SHAPE.test(rule)) return "must be a harness/model glob";
  return null;
}

/** The next list after adding a rule, or the reason it was not added. */
export function addDelegationModelRule(value: string[], rule: string): { next: string[]; hint: string | null; error: string | null } {
  const next = rule.trim();
  const problem = validateDelegationModelRule(next);
  if (problem) return { next: value, hint: null, error: problem };
  if (value.includes(next)) return { next: value, hint: `"${next}" is already in the list.`, error: null };
  if (value.length >= MAX_RULES) return { next: value, hint: null, error: `At most ${MAX_RULES} patterns are allowed.` };
  return { next: [...value, next], hint: null, error: null };
}

/** The stored glob for a picked model: the harness id plus the model key the harness reports. */
export function modelGlob(harnessId: string, model: ModelInfo): string {
  return `${harnessId}/${model.key}`;
}

/** True when any loaded model matches the glob. Unknown harness ids only warn when some catalog is loaded. */
export function matchesKnownModel(rule: string, catalogs: Record<string, Catalog>, knownHarnessIds: readonly string[] = []): boolean | null {
  const harnessId = rule.trim().split("/")[0] ?? "";
  for (const [id, catalog] of Object.entries(catalogs)) {
    if (catalog.error) continue;
    if (catalog.models.some((m) => modelRuleMatches(rule, id, m.key))) return true;
  }
  const known = new Set<string>([...Object.keys(catalogs), ...knownHarnessIds]);
  const catalog = catalogs[harnessId];
  if (known.has(harnessId) && (!catalog || catalog.error)) return null;
  const hasLoaded = Object.values(catalogs).some((c) => !c.error);
  if (!hasLoaded) return null;
  return false;
}

export function DelegationModelList({
  label,
  value,
  onChange,
  disabled,
  workspaceId,
  harnesses,
  emptyLabel,
}: {
  label: string;
  value: string[];
  onChange: (next: string[]) => void;
  disabled: boolean;
  workspaceId: string | null;
  harnesses: HarnessStatus[];
  /** Words shown when the list is empty. */
  emptyLabel: string;
}) {
  const choices = useMemo(() => harnesses.filter((h) => h.available && h.enabled !== false), [harnesses]);
  const [harnessId, setHarnessId] = useState(() => choices[0]?.id ?? harnesses[0]?.id ?? "");
  const [catalogs, setCatalogs] = useState<Record<string, Catalog>>({});
  const [draft, setDraft] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [hint, setHint] = useState<string | null>(null);

  // Keep the selected harness valid as the list of choices changes.
  useEffect(() => {
    if (choices.some((h) => h.id === harnessId)) return;
    setHarnessId(choices[0]?.id ?? harnesses[0]?.id ?? "");
  }, [choices, harnesses, harnessId]);

  const loadModels = async (id: string) => {
    if (!id || !workspaceId) return;
    try {
      const res = await api<{ models: ModelInfo[] }>(`/api/harnesses/${encodeURIComponent(id)}/models?workspaceId=${encodeURIComponent(workspaceId)}`);
      setCatalogs((prev) => ({ ...prev, [id]: { models: res.models, error: null } }));
    } catch (e) {
      setCatalogs((prev) => ({ ...prev, [id]: { models: [], error: errorText(e) } }));
    }
  };

  // Load the selected harness's models; others load on demand when their chip is picked.
  useEffect(() => {
    if (!harnessId || !workspaceId || catalogs[harnessId]) return;
    void loadModels(harnessId);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [harnessId, workspaceId]);

  const catalog = harnessId ? catalogs[harnessId] : undefined;
  const models = catalog?.models ?? [];

  const add = (rule: string) => {
    const next = rule.trim();
    const problem = validateDelegationModelRule(next);
    if (problem) {
      setError(problem);
      setHint(null);
      return false;
    }
    if (value.includes(next)) {
      setError(null);
      setHint(`"${next}" is already in the list.`);
      return false;
    }
    if (value.length >= MAX_RULES) {
      setError(`At most ${MAX_RULES} patterns are allowed.`);
      setHint(null);
      return false;
    }
    const known = matchesKnownModel(next, catalogs, harnesses.map((h) => h.id));
    setHint(known === false ? `No known model matches "${next}". It is still saved.` : null);
    setError(null);
    onChange([...value, next]);
    return true;
  };

  const remove = (rule: string) => {
    setError(null);
    setHint(null);
    onChange(value.filter((v) => v !== rule));
  };

  const addCustom = () => {
    if (add(draft)) setDraft("");
  };

  const addModel = (key: string) => {
    const model = models.find((m) => m.key === key);
    if (!model || !harnessId) return;
    add(modelGlob(harnessId, model));
  };

  const harnessName = harnesses.find((h) => h.id === harnessId)?.displayName ?? harnessId;

  return (
    <div className="delegation-models" aria-label={label}>
      {value.length > 0 ? (
        <ul className="delegation-model-chips" aria-label={`${label} patterns`}>
          {value.map((rule) => (
            <li key={rule} className="delegation-model-chip">
              <span className="delegation-model-chip-text" title={rule}>{rule}</span>
              <button
                type="button"
                className="ghost-icon delegation-model-chip-remove"
                aria-label={`Remove ${rule} from ${label.toLowerCase()}`}
                title="Remove"
                disabled={disabled}
                onClick={() => remove(rule)}
                onKeyDown={(e) => {
                  if (e.key === "Delete" || e.key === "Backspace") {
                    e.preventDefault();
                    remove(rule);
                  }
                }}
              >
                <IconX size={12} />
              </button>
            </li>
          ))}
        </ul>
      ) : (
        <p className="form-empty delegation-model-empty">{emptyLabel}</p>
      )}

      <div className="delegation-model-actions">
        <ModelPicker
          models={models}
          current={null}
          harnessId={harnessId || "pi"}
          disabled={disabled || !harnessId}
          loading={!catalog && !!harnessId && !!workspaceId}
          onSelect={addModel}
          onRefresh={() => loadModels(harnessId)}
          emptyLabel="Add model"
          triggerLabel="Add model"
          triggerAriaLabel={`Add model to ${label.toLowerCase()}`}
          listAction={harnessId ? { label: `All models of ${harnessName}`, onSelect: () => add(`${harnessId}/**`) } : undefined}
          header={
            choices.length > 1 ? (
              <div className="board-harness-chips" role="group" aria-label="Harness">
                {choices.map((h) => (
                  <button
                    key={h.id}
                    type="button"
                    className="board-harness-chip"
                    aria-pressed={h.id === harnessId}
                    title={h.version ?? h.displayName}
                    onClick={() => setHarnessId(h.id)}
                  >
                    <span className="harness-dot" style={{ ["--harness" as string]: `var(--harness-${h.id}, var(--muted))` }} aria-hidden="true" />
                    {h.displayName}
                  </button>
                ))}
              </div>
            ) : undefined
          }
        />
        <div className="delegation-model-custom">
          <input
            className="input"
            type="text"
            aria-label={`Custom ${label.toLowerCase()} pattern`}
            placeholder="harness/model-glob"
            autoComplete="off"
            spellCheck={false}
            value={draft}
            disabled={disabled}
            onChange={(e) => {
              setDraft(e.target.value);
              setError(null);
              setHint(null);
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                addCustom();
              }
            }}
          />
          <button type="button" className="btn btn-small" disabled={disabled} aria-label={`Add ${label.toLowerCase()} pattern`} onClick={addCustom}>Add</button>
        </div>
      </div>
      {!workspaceId ? <p className="muted delegation-model-note">No project is open, so the model list may be empty. Custom patterns and “All models of &lt;harness&gt;” still work.</p> : null}
      {error ? <p className="form-error delegation-model-note" role="alert">{error}</p> : null}
      {!error && hint ? <p className="muted delegation-model-note">{hint}</p> : null}
    </div>
  );
}
