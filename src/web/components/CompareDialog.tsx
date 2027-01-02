// One prompt, several runs: each an agent, a model and a level, chosen on the composer's own pickers and added with a
// plus. Any of them may repeat, so a comparison can hold the model still and change the agent, or the other way round.
// The server gives every run its own worktree and chat, and reports each one's start failure on its own.
import { useEffect, useRef, useState } from "react";
import { MAX_COMPARE_CHOICES, type ChatSnapshot, type HarnessStatus, type WorkspaceInfo } from "../../shared/protocol.js";
import { api, errorText, idempotencyKey } from "../api.js";
import { MIN_COMPARE_RUNS, addRun, firstRuns, pickAgent, pickModel, runChoices, settleRun, type CompareRun, type RunCatalog } from "../compare-runs.js";
import { IconPlus, IconX } from "../icons.js";
import { memberLabels } from "../race-words.js";
import { AgentModelPicker } from "./AgentModelPicker.js";
import { COLLAPSE_MS, Collapse } from "./Collapse.js";
import { Dialog } from "./Dialog.js";

export function CompareDialog({ workspace, harnesses, initialHarness, initialModel, onDone, onClose }: {
  workspace: WorkspaceInfo;
  harnesses: HarnessStatus[];
  initialHarness: string | null;
  initialModel: string | null;
  /** The started chats, and the comparison's record id when the server kept one. */
  onDone(chats: ChatSnapshot[], raceId: string | null): void;
  onClose(): void;
}) {
  const available = harnesses.filter((h) => h.available).map((h) => h.id);
  const [rows, setRows] = useState<CompareRun[]>(() => firstRuns(available, { harnessId: initialHarness, model: initialModel }));
  // A removed row stays drawn while it folds away; it is no longer one of the runs.
  const [leaving, setLeaving] = useState<number[]>([]);
  const [catalogs, setCatalogs] = useState<Record<string, RunCatalog | undefined>>({});
  const [prompt, setPrompt] = useState("");
  const [name, setName] = useState("compare");
  const [base, setBase] = useState("HEAD");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [failures, setFailures] = useState<string[]>([]);
  const asked = useRef(new Set<string>());
  const plus = useRef<HTMLButtonElement>(null);
  // The rows the dialog opened with are simply there; one added later grows in.
  const opening = useRef(true);
  useEffect(() => { opening.current = false; }, []);
  useEffect(() => {
    if (rows.length === 0 && available.length > 0) setRows(firstRuns(available, { harnessId: initialHarness, model: initialModel }));
  }, [available.length]);

  const runs = rows.filter((row) => !leaving.includes(row.id));
  const nameOf = (id: string) => harnesses.find((h) => h.id === id)?.displayName ?? id;
  const label = (run: CompareRun) => ({ harnessId: run.harnessId, model: run.model, thinkingLevel: run.thinkingLevel || null });
  const labels = memberLabels(runs.map(label), runs.map((run) => nameOf(run.harnessId)));

  const read = async (harnessId: string, refresh = false) => {
    let catalog: RunCatalog = { models: [], thinkingLevels: [], defaultModel: null };
    try {
      const answer = await api<Pick<RunCatalog, "models"> & Partial<RunCatalog>>(
        `/api/harnesses/${encodeURIComponent(harnessId)}/models?workspaceId=${encodeURIComponent(workspace.id)}${refresh ? "&refresh=1" : ""}`,
      );
      catalog = { models: answer.models, thinkingLevels: answer.thinkingLevels ?? [], defaultModel: answer.defaultModel ?? null };
    } catch (e) {
      // The run can still start on the agent's own default.
      setError(`Could not read ${nameOf(harnessId)}'s models: ${errorText(e)}`);
      if (refresh) return;
    }
    setCatalogs((current) => ({ ...current, [harnessId]: catalog }));
    setRows((current) => current.map((row) => (row.harnessId === harnessId ? settleRun(row, catalog) : row)));
  };
  const agents = [...new Set(runs.map((run) => run.harnessId))].join("\n");
  useEffect(() => {
    for (const id of agents.split("\n")) {
      if (id === "" || asked.current.has(id)) continue;
      asked.current.add(id);
      void read(id);
    }
    // Each agent's list is read once, when the first run names it.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [agents]);

  const change = (id: number, next: (run: CompareRun) => CompareRun) => setRows((current) => current.map((row) => (row.id === id ? next(row) : row)));
  const add = () => setRows((current) => {
    const live = current.filter((row) => !leaving.includes(row.id));
    const added = addRun(live).slice(live.length);
    // A row still folding away keeps its number.
    return [...current, ...added.map((run) => ({ ...run, id: Math.max(...current.map((row) => row.id)) + 1 }))];
  });
  const remove = (id: number) => {
    if (runs.length <= MIN_COMPARE_RUNS) return;
    setLeaving((current) => [...current, id]);
    plus.current?.focus();
    window.setTimeout(() => {
      setRows((current) => current.filter((row) => row.id !== id));
      setLeaving((current) => current.filter((gone) => gone !== id));
    }, COLLAPSE_MS);
  };

  // One key per attempt: pressing Compare again with the same inputs after a lost answer must not
  // create a second set of worktrees, while any change of them is a new attempt.
  const attempt = useRef<{ key: string; fingerprint: string } | null>(null);
  const start = async () => {
    setBusy(true); setError(null); setFailures([]);
    const body = { workspaceId: workspace.id, name, base, prompt, choices: runChoices(runs) };
    const fingerprint = JSON.stringify(body);
    const key = attempt.current?.fingerprint === fingerprint ? attempt.current.key : idempotencyKey();
    attempt.current = { key, fingerprint };
    try {
      const response = await api<{ raceId: string | null; results: Array<{ harnessId: string; snapshot: ChatSnapshot | null; error?: string }> }>("/api/compare", { body, idempotencyKey: key });
      if (response.results.length === 0) throw new Error("No worktrees were created");
      attempt.current = null;
      onDone(response.results.flatMap((r) => (r.snapshot ? [r.snapshot] : [])), response.raceId);
      // The started chats are open already; the dialog stays only to show what failed. Results come in the runs' order.
      const problems = response.results.flatMap((r, i) => (r.error ? [`${labels[i] ?? nameOf(r.harnessId)}: ${r.error}`] : []));
      if (problems.length === 0) onClose();
      else setFailures(problems);
    } catch (e) { setError(errorText(e)); }
    finally { setBusy(false); }
  };
  const ready = runs.length >= MIN_COMPARE_RUNS && prompt.trim() !== "" && /^[a-z0-9][a-z0-9-]{0,63}$/.test(name) && base.trim() !== "";
  return (
    <Dialog title={`Compare agents in ${workspace.name}`} subtitle="Each run gets its own worktree and chat. Nothing merges on its own." onClose={onClose} className="dialog-wide">
      <div className="compare-form">
        {/* The prompt and where its worktrees start, as one card: the composer's own shape (words, then a row of capsules). */}
        <div className="compare-card">
          <textarea className="compare-prompt" aria-label="Prompt" rows={3} placeholder="What should the agents do?" value={prompt} disabled={busy} onChange={(e) => setPrompt(e.target.value)} autoFocus />
          <div className="compare-from">
            <label className="compare-chip" title="The branch or commit every worktree starts from">
              <span aria-hidden="true">From</span>
              <input aria-label="Base branch or commit" value={base} disabled={busy} onChange={(e) => setBase(e.target.value)} maxLength={256} required spellCheck={false} autoCapitalize="off" />
            </label>
            <label className="compare-chip" title="The first word of every worktree's name: lowercase letters, digits and dashes">
              <span aria-hidden="true">Prefix</span>
              <input aria-label="Task prefix" value={name} disabled={busy} onChange={(e) => setName(e.target.value)} pattern="[a-z0-9][a-z0-9\-]{0,63}" maxLength={64} required spellCheck={false} autoCapitalize="off" />
            </label>
          </div>
        </div>
        {/* One list with its columns in line, so the runs can be read against each other. Its last row adds one. */}
        <div className="compare-list">
          <div role="list" aria-label="Runs">
            {rows.map((run) => {
              const at = runs.indexOf(run);
              const catalog = catalogs[run.harnessId];
              return (
                <RunRow key={run.id} shown={at >= 0} grow={!opening.current} label={labels[at] ?? nameOf(run.harnessId)}>
                  <div className="compare-run-line">
                    <AgentModelPicker
                      choices={harnesses.map((h) => ({ harness: h, blocked: h.available ? null : (h.reason ?? "Not available") }))}
                      harnessId={run.harnessId}
                      caps={harnesses.find((h) => h.id === run.harnessId)?.capabilities}
                      catalog={catalog ?? null}
                      model={run.model}
                      thinkingLevel={run.thinkingLevel}
                      groupLabel={`Run ${at + 1}`}
                      agentLabel={`Agent for run ${at + 1}: ${nameOf(run.harnessId)}`}
                      menuLabel="Run with"
                      disabled={busy}
                      onAgent={(harnessId) => change(run.id, (row) => pickAgent(row, harnessId, catalogs))}
                      onModel={(model) => change(run.id, (row) => pickModel(row, model, catalog))}
                      onLevel={(thinkingLevel) => change(run.id, (row) => ({ ...row, thinkingLevel }))}
                      onRefresh={() => read(run.harnessId, true)}
                    />
                    {runs.length > MIN_COMPARE_RUNS || at < 0 ? (
                      <button type="button" className="ghost-icon" aria-label={`Remove run ${at + 1}`} title="Remove this run" disabled={busy} onClick={() => remove(run.id)}><IconX size={14} /></button>
                    ) : null}
                  </div>
                </RunRow>
              );
            })}
          </div>
          <button type="button" ref={plus} className="compare-add" aria-label="Add a run" aria-describedby="compare-count" disabled={busy || runs.length === 0 || runs.length >= MAX_COMPARE_CHOICES} onClick={add}>
            <IconPlus size={16} />
            <span>Add a run</span>
            <span className="compare-count" id="compare-count">{runs.length >= MAX_COMPARE_CHOICES ? `${MAX_COMPARE_CHOICES} runs at most` : `${runs.length} of ${MAX_COMPARE_CHOICES}`}</span>
          </button>
        </div>
        {error ? <p className="notice notice-error" role="alert">{error}</p> : null}
        {failures.length > 0 ? <div className="notice notice-error" role="alert">{failures.map((line, i) => <p key={i}>{line}</p>)}<p>The other runs are going.</p></div> : null}
      </div>
      <div className="dialog-actions compare-actions">
        <button type="button" className="btn" onClick={onClose}>{busy ? "Run in the background" : failures.length > 0 ? "Close" : "Cancel"}</button>
        <button type="button" className="btn btn-primary" disabled={busy || !ready} onClick={() => void start()}>{busy ? `Starting ${runs.length} runs…` : `Compare ${runs.length} runs`}</button>
      </div>
    </Dialog>
  );
}

/** One run's row: it grows in when it was added here and folds away when it is removed. */
function RunRow({ shown, grow, label, children }: { shown: boolean; grow: boolean; label: string; children: React.ReactNode }) {
  const [open, setOpen] = useState(!grow);
  useEffect(() => setOpen(shown), [shown]);
  return (
    <div role="listitem" aria-label={label}>
      <Collapse open={open}><div className="compare-run">{children}</div></Collapse>
    </div>
  );
}
