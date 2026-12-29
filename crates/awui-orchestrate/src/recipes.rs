//! Recipes: a worker plan kept to be used again, such as trace → fix → verify. Its prompts may hold `{{blanks}}` (as saved
//! prompts do) that are filled when a chat drafts a plan from it. A recipe starts nothing: it becomes an ordinary draft.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::plans::{validate_plan, Plan, PlanProblem, PlanTask};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recipe { pub id: String, pub title: String, pub tasks: Vec<PlanTask>, pub max_parallel: usize }

fn problem(message: impl Into<String>) -> PlanProblem { PlanProblem { code: "invalid_recipe", message: message.into() } }

/// `text` in pieces: what stands between blanks (`Ok`), and each blank's label (`Err`).
fn pieces(text: &str) -> Vec<Result<&str, &str>> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find("{{") {
        let after = &rest[open + 2..];
        // Only a short label on one line is a blank, so code with braces in a prompt stays as written.
        let label = after.find("}}").map(|close| &after[..close]).filter(|label| !label.trim().is_empty() && label.chars().count() <= 60 && !label.contains(['{', '}', '\n']));
        let end = label.map_or(open + 2, |label| open + label.len() + 4);
        match label {
            Some(label) => { found.push(Ok(&rest[..open])); found.push(Err(label.trim())); }
            None => found.push(Ok(&rest[..end])),
        }
        rest = &rest[end..];
    }
    found.push(Ok(rest));
    found
}

impl Recipe {
    /// A recipe from a plan, its id the title's slug. It is checked as a plan is, blanks and all.
    pub fn new(title: &str, tasks: Vec<PlanTask>, max_parallel: usize) -> Result<Self, PlanProblem> {
        let recipe = Self { id: crate::roles::agent_slug(title), title: title.trim().into(), tasks, max_parallel };
        if recipe.id.is_empty() { return Err(problem("A recipe needs a title with a letter in it")); }
        validate_plan(&Plan { title: recipe.title.clone(), tasks: recipe.tasks.clone(), max_parallel })?;
        Ok(recipe)
    }
    /// The blanks its prompts leave, each once, in order.
    pub fn blanks(&self) -> Vec<&str> {
        let mut found: Vec<&str> = Vec::new();
        for label in self.tasks.iter().flat_map(|task| pieces(&task.prompt)).filter_map(Result::err) { if !found.contains(&label) { found.push(label); } }
        found
    }
    /// The plan it makes. What a skipped step waited for, the steps after it wait for instead.
    pub fn plan(&self, inputs: &BTreeMap<String, String>, skip: &[String]) -> Result<Plan, PlanProblem> {
        if let Some(unknown) = skip.iter().find(|id| !self.tasks.iter().any(|task| task.id == **id)) { return Err(problem(format!("{} has no step {unknown} to skip", self.title))); }
        let mut tasks = self.tasks.clone();
        for id in skip {
            let Some(at) = tasks.iter().position(|task| task.id == *id) else { continue };
            let gone = tasks.remove(at);
            for task in tasks.iter_mut().filter(|task| task.depends_on.contains(id)) {
                task.depends_on.retain(|dependency| dependency != id);
                for before in &gone.depends_on { if !task.depends_on.contains(before) { task.depends_on.push(before.clone()); } }
            }
        }
        let left = Self { tasks, ..self.clone() };
        let missing = left.blanks().into_iter().filter(|label| inputs.get(*label).is_none_or(|value| value.trim().is_empty())).collect::<Vec<_>>();
        if !missing.is_empty() { return Err(problem(format!("Fill these in with inputs: {}", missing.join(", ")))); }
        let filled = left.tasks.iter().map(|task| PlanTask { prompt: pieces(&task.prompt).into_iter().map(|piece| piece.unwrap_or_else(|label| &inputs[label])).collect(), ..task.clone() }).collect();
        let plan = Plan { title: self.title.clone(), tasks: filled, max_parallel: self.max_parallel };
        validate_plan(&plan)?;
        Ok(plan)
    }
    /// Its line in list_profiles.
    pub fn line(&self) -> String {
        let blanks = self.blanks();
        format!("- recipe:{} · {} · inputs: {}", self.id, self.tasks.iter().map(|task| task.id.as_str()).collect::<Vec<_>>().join(" → "), if blanks.is_empty() { "none".into() } else { blanks.join(", ") })
    }
}
/// The saved recipes' ids, for a refusal that names them.
pub fn names(recipes: &[Recipe]) -> String { if recipes.is_empty() { "none".into() } else { recipes.iter().map(|recipe| recipe.id.as_str()).collect::<Vec<_>>().join(", ") } }

#[cfg(test)]
mod tests {
    use super::*;
    fn recipe() -> Recipe {
        let task = |id: &str, prompt: &str, after: &[&str]| serde_json::from_value::<PlanTask>(serde_json::json!({ "id": id, "prompt": prompt, "dependsOn": after })).unwrap();
        Recipe::new("Trace, fix, verify", vec![task("trace", "Trace {{ bug }} in {{area}}; keep {{ and fn() {}}} as written", &[]), task("fix", "Fix {{bug}}", &["trace"]), task("verify", "Run {{command}}", &["fix"])], 1).unwrap()
    }
    fn inputs(pairs: &[(&str, &str)]) -> BTreeMap<String, String> { pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect() }
    #[test]
    fn blanks_are_filled_and_other_braces_kept() {
        let recipe = recipe();
        assert_eq!((recipe.id.as_str(), recipe.blanks()), ("trace-fix-verify", vec!["bug", "area", "command"]));
        let plan = recipe.plan(&inputs(&[("bug", "the {{area}} crash"), ("area", "src/"), ("command", "npm test")]), &[]).unwrap();
        assert_eq!(plan.tasks[0].prompt, "Trace the {{area}} crash in src/; keep {{ and fn() {}}} as written", "a value is never read for blanks itself");
        assert_eq!(recipe.plan(&inputs(&[("bug", "x")]), &[]).unwrap_err().message, "Fill these in with inputs: area, command");
    }
    #[test]
    fn a_skipped_step_hands_its_order_on_and_needs_no_input() {
        let plan = recipe().plan(&inputs(&[("bug", "x"), ("area", "y"), ("command", "z")]), &["fix".into()]).unwrap();
        assert_eq!(plan.tasks.iter().map(|task| (task.id.as_str(), task.depends_on.clone())).collect::<Vec<_>>(), [("trace", vec![]), ("verify", vec!["trace".to_string()])]);
        assert!(recipe().plan(&inputs(&[("bug", "x"), ("area", "y")]), &["verify".into()]).is_ok());
        assert!(recipe().plan(&inputs(&[]), &["deploy".into()]).unwrap_err().message.contains("no step deploy"));
        assert!(recipe().plan(&inputs(&[]), &["trace".into(), "fix".into(), "verify".into()]).is_err(), "nothing left is no plan");
    }
}
