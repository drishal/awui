//! The Compare dialog's list, the pure side (`src/web/compare-runs.ts`, held to it by the view-golden fixtures): the runs
//! one prompt goes to, each an agent, a model and a level. Any of them may repeat, so one model can run on several agents
//! (what the agent adds), several models on one agent, or one setup twice (how much it varies). Changing a run's agent
//! keeps its model when the new agent offers it, under whatever id.
use std::collections::BTreeMap;

use awui_client::{COMPARE_RUNS, CompareChoice, ModelCatalog, ModelInfo};
use serde::{Deserialize, Serialize};

use crate::model_frontier::model_score_key;

pub const MIN_COMPARE_RUNS: usize = *COMPARE_RUNS.start();
pub const MAX_COMPARE_RUNS: usize = *COMPARE_RUNS.end();

/// What each agent offers in this project, once it has answered.
pub type Catalogs = BTreeMap<String, ModelCatalog>;

/// The model a run is meant to be on, kept while its agent does not offer it (or has not answered yet).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wanted {
    pub key: String,
    pub id: String,
    pub name: String,
    pub provider: String,
    pub thinking_level: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompareRun {
    /// The row's own name in the list, never sent.
    pub id: u64,
    pub harness_id: String,
    /// None: the agent's own default.
    pub model: Option<String>,
    /// "" is the model's own default.
    pub thinking_level: String,
    pub wanted: Option<Wanted>,
}

/// What the dialog opens with: the chat's own agent and model, and the next agent on its default.
pub fn first_runs(available: &[String], own: Option<&str>, own_model: Option<&str>) -> Vec<CompareRun> {
    let Some(first) = own.filter(|own| available.iter().any(|id| id == own)).or(available.first().map(String::as_str)) else { return Vec::new() };
    let second = available.iter().map(String::as_str).find(|id| *id != first).unwrap_or(first);
    let model = own_model.filter(|_| own == Some(first)).map(str::to_string);
    vec![
        CompareRun { id: 1, harness_id: first.into(), model, ..Default::default() },
        CompareRun { id: 2, harness_id: second.into(), ..Default::default() },
    ]
}

/// One more run, a copy of the last: whatever differs is then one press away.
pub fn add_run(runs: &mut Vec<CompareRun>) {
    if runs.len() >= MAX_COMPARE_RUNS { return; }
    let id = runs.iter().map(|run| run.id).max().unwrap_or(0) + 1;
    if let Some(last) = runs.last().cloned() { runs.push(CompareRun { id, ..last }); }
}

pub fn remove_run(runs: &mut Vec<CompareRun>, id: u64) {
    if runs.len() > MIN_COMPARE_RUNS { runs.retain(|run| run.id != id); }
}

/// Whether an agent offers `level` on `model`: the model's own levels when it lists them, else the harness's.
fn takes(catalog: Option<&ModelCatalog>, model: &str, level: &str) -> bool {
    let Some(catalog) = catalog else { return false };
    let own = catalog.models.iter().find(|m| m.key == model).map(|m| &m.levels).filter(|levels| !levels.is_empty());
    own.unwrap_or(&catalog.thinking_levels).iter().any(|offered| offered == level)
}

/// The model a run is on now, its agent's default included.
fn model_of<'a>(run: &CompareRun, catalog: Option<&'a ModelCatalog>) -> Option<&'a ModelInfo> {
    let catalog = catalog?;
    let key = run.model.as_deref().or(catalog.default_model.as_ref().map(|d| d.model.as_str()))?;
    catalog.models.iter().find(|model| model.key == key)
}

/// The same model in another agent's list: the same key, else the same model under that agent's id for it. Of several
/// routes the agent's own default comes first, then the same provider.
pub fn same_model<'a>(wanted: &Wanted, catalog: &'a ModelCatalog) -> Option<&'a ModelInfo> {
    if let Some(exact) = catalog.models.iter().find(|model| model.key == wanted.key) { return Some(exact); }
    let name = model_score_key(&wanted.id);
    let routes: Vec<&ModelInfo> = catalog.models.iter().filter(|model| model_score_key(&model.id) == name).collect();
    let default = catalog.default_model.as_ref().map(|d| d.model.as_str());
    let find = |test: &dyn Fn(&ModelInfo) -> bool| routes.iter().copied().find(|model| test(model));
    find(&|model| Some(model.key.as_str()) == default)
        .or_else(|| find(&|model| model.provider == wanted.provider))
        // Claude Code lists its default twice, once under that word: the named row says more.
        .or_else(|| find(&|model| model.key != "default"))
        .or_else(|| routes.first().copied())
}

/// Put a run on the model it is meant to be on, once its agent's list is known.
pub fn settle_run(run: &mut CompareRun, catalog: Option<&ModelCatalog>) {
    let (Some(wanted), None, Some(offered)) = (&run.wanted, &run.model, catalog) else { return };
    let Some(found) = same_model(wanted, offered) else { return };
    run.thinking_level = if takes(catalog, &found.key, &wanted.thinking_level) { wanted.thinking_level.clone() } else { String::new() };
    run.model = Some(found.key.clone());
}

/// Another agent for a run, on the same model when it offers it.
pub fn pick_agent(run: &mut CompareRun, harness: &str, catalogs: &Catalogs) {
    if harness == run.harness_id { return; }
    if run.wanted.is_none() || run.model.is_some() {
        run.wanted = model_of(run, catalogs.get(&run.harness_id))
            .map(|m| Wanted { key: m.key.clone(), id: m.id.clone(), name: m.name.clone(), provider: m.provider.clone(), thinking_level: run.thinking_level.clone() });
    }
    run.harness_id = harness.into();
    run.model = None;
    run.thinking_level.clear();
    settle_run(run, catalogs.get(harness));
}

/// Another model for a run: a level it does not take goes back to the model's own.
pub fn pick_model(run: &mut CompareRun, model: &str, catalog: Option<&ModelCatalog>) {
    if !takes(catalog, model, &run.thinking_level) { run.thinking_level.clear(); }
    run.model = Some(model.into());
    run.wanted = None;
}

/// The runs as the request carries them: a default is left out, so the agent applies its own.
pub fn run_choices(runs: &[CompareRun]) -> Vec<CompareChoice> {
    runs.iter().map(|run| CompareChoice {
        harness_id: run.harness_id.clone(),
        model: run.model.clone().filter(|model| !model.is_empty()),
        thinking_level: Some(run.thinking_level.clone()).filter(|level| !level.is_empty()),
        extra: Default::default(),
    }).collect()
}
