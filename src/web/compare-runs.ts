// The Compare dialog's list, the pure side: the runs one prompt goes to, each an agent, a model and a level. Any of them
// may repeat, so one model can run on several agents (what the agent adds), several models on one agent, or one setup
// twice (how much it varies). Changing a run's agent keeps its model when the new agent offers it, under whatever id:
// that is what makes "the same model, another agent" one press. Rust's twin is awui-view's compare_runs.rs, held to this
// one by the view-golden fixtures.
import { modelScoreKey } from "../shared/model-frontier.js";
import { MAX_COMPARE_CHOICES, type ModelInfo } from "../shared/protocol.js";
import { levelsFor, type RunCatalog } from "./side-pick.js";

export type { RunCatalog };

export const MIN_COMPARE_RUNS = 2;

export interface CompareRun {
  /** The row's own name in the list, never sent. */
  id: number;
  harnessId: string;
  /** Null: the agent's own default. */
  model: string | null;
  /** "" is the model's own default. */
  thinkingLevel: string;
  /** The model this run is meant to be on, kept while its agent does not offer it (or has not answered yet). */
  wanted: WantedModel | null;
}

export type WantedModel = Pick<ModelInfo, "key" | "id" | "name" | "provider"> & { thinkingLevel: string };

/** What the dialog opens with: the chat's own agent and model, and the next agent on its default. */
export function firstRuns(available: string[], own: { harnessId: string | null; model: string | null }): CompareRun[] {
  const first = own.harnessId !== null && available.includes(own.harnessId) ? own.harnessId : available[0];
  if (first === undefined) return [];
  const second = available.find((id) => id !== first) ?? first;
  return [
    { id: 1, harnessId: first, model: first === own.harnessId ? own.model : null, thinkingLevel: "", wanted: null },
    { id: 2, harnessId: second, model: null, thinkingLevel: "", wanted: null },
  ];
}

/** One more run, a copy of the last: whatever differs is then one press away. */
export function addRun(runs: CompareRun[]): CompareRun[] {
  const last = runs[runs.length - 1];
  if (!last || runs.length >= MAX_COMPARE_CHOICES) return runs;
  return [...runs, { ...last, id: Math.max(...runs.map((run) => run.id)) + 1 }];
}

export function removeRun(runs: CompareRun[], id: number): CompareRun[] {
  return runs.length > MIN_COMPARE_RUNS ? runs.filter((run) => run.id !== id) : runs;
}

/** The model a run is on now, its agent's default included. */
function modelOf(run: CompareRun, catalog: RunCatalog | undefined): ModelInfo | undefined {
  const key = run.model ?? catalog?.defaultModel?.model ?? null;
  return catalog?.models.find((model) => model.key === key);
}

/** The same model in another agent's list: the same key, else the same model under that agent's id for it. Of several
 *  routes the agent's own default comes first, then the same provider. */
export function sameModel(wanted: WantedModel, catalog: RunCatalog): ModelInfo | undefined {
  const exact = catalog.models.find((model) => model.key === wanted.key);
  if (exact) return exact;
  const name = modelScoreKey(wanted.id);
  const routes = catalog.models.filter((model) => modelScoreKey(model.id) === name);
  return routes.find((model) => model.key === catalog.defaultModel?.model)
    ?? routes.find((model) => model.provider === wanted.provider)
    // Claude Code lists its default twice, once under that word: the named row says more.
    ?? routes.find((model) => model.key !== "default")
    ?? routes[0];
}

/** Put a run on the model it is meant to be on, once its agent's list is known. */
export function settleRun(run: CompareRun, catalog: RunCatalog | undefined): CompareRun {
  if (!run.wanted || run.model !== null || !catalog) return run;
  const found = sameModel(run.wanted, catalog);
  if (!found) return run;
  const takes = levelsFor(catalog.models, found.key, catalog.thinkingLevels).includes(run.wanted.thinkingLevel);
  return { ...run, model: found.key, thinkingLevel: takes ? run.wanted.thinkingLevel : "" };
}

/** Another agent for a run, on the same model when it offers it. */
export function pickAgent(run: CompareRun, harnessId: string, catalogs: Record<string, RunCatalog | undefined>): CompareRun {
  if (harnessId === run.harnessId) return run;
  const model = modelOf(run, catalogs[run.harnessId]);
  const wanted = run.wanted && run.model === null ? run.wanted
    : model ? { key: model.key, id: model.id, name: model.name, provider: model.provider, thinkingLevel: run.thinkingLevel } : null;
  return settleRun({ ...run, harnessId, model: null, thinkingLevel: "", wanted }, catalogs[harnessId]);
}

/** Another model for a run: a level it does not take goes back to the model's own. */
export function pickModel(run: CompareRun, model: string, catalog: RunCatalog | undefined): CompareRun {
  const takes = levelsFor(catalog?.models ?? [], model, catalog?.thinkingLevels ?? []).includes(run.thinkingLevel);
  return { ...run, model, thinkingLevel: takes ? run.thinkingLevel : "", wanted: null };
}

/** The runs as the request carries them: a default is left out, so the agent applies its own. */
export function runChoices(runs: CompareRun[]): Array<{ harnessId: string; model?: string; thinkingLevel?: string }> {
  return runs.map((run) => ({ harnessId: run.harnessId, ...(run.model ? { model: run.model } : {}), ...(run.thinkingLevel ? { thinkingLevel: run.thinkingLevel } : {}) }));
}
