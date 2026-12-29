//! Lineups and recipes as Settings → Agents lists them: `src/shared/lineups.ts` ported. A lineup names which model and
//! level each agent runs on; switching is a client's work, through each agent's own save.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::session_groups::BotProfile;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LineupAgent { pub bot_id: String, #[serde(default)] pub model: Option<String>, #[serde(default)] pub thinking_level: Option<String> }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lineup { pub id: String, pub name: String, pub agents: Vec<LineupAgent> }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecipeStep { pub id: String, pub prompt: String, #[serde(flatten)] pub rest: Map<String, Value> }
/// `rest` keeps what this list does not draw, so Undo puts the same recipe back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recipe { pub id: String, pub title: String, pub tasks: Vec<RecipeStep>, #[serde(flatten)] pub rest: Map<String, Value> }

/// Every agent as it runs now, under this name.
pub fn lineup_of(name: &str, bots: &[BotProfile]) -> Lineup {
    Lineup { id: awui_api::agent_slug(name), name: name.trim().into(), agents: bots.iter().map(|bot| LineupAgent { bot_id: bot.id.clone(), model: bot.model.clone(), thinking_level: bot.thinking_level.clone() }).collect() }
}
/// The agents switching to this lineup would change; one deleted since is passed over.
pub fn lineup_changes<'a>(lineup: &'a Lineup, bots: &'a [BotProfile]) -> Vec<(&'a BotProfile, &'a LineupAgent)> {
    lineup.agents.iter().filter_map(|to| bots.iter().find(|bot| bot.id == to.bot_id).filter(|bot| bot.model != to.model || bot.thinking_level != to.thinking_level).map(|bot| (bot, to))).collect()
}
/// "acme/good · high": what an agent runs on.
pub fn seat_words(model: Option<&str>, level: Option<&str>) -> String {
    let model = model.filter(|model| !model.is_empty()).unwrap_or("default model");
    level.filter(|level| !level.is_empty()).map_or_else(|| model.to_string(), |level| format!("{model} · {level}"))
}
/// What a lineup's row says: how far it is from how the agents run now.
pub fn lineup_line(lineup: &Lineup, bots: &[BotProfile]) -> String {
    let here = lineup.agents.iter().filter(|to| bots.iter().any(|bot| bot.id == to.bot_id)).count();
    let changes = lineup_changes(lineup, bots).len();
    if here == 0 { return "None of its agents are left".into(); }
    if changes == 0 { format!("In use · {here} {}", if here == 1 { "agent" } else { "agents" }) } else { format!("Differs on {changes} of {here}") }
}
/// What a recipe's row says: its steps in order, then what it asks for.
pub fn recipe_line(recipe: &Recipe) -> String {
    let mut blanks: Vec<&str> = Vec::new();
    for task in &recipe.tasks {
        let mut rest = task.prompt.as_str();
        while let Some(open) = rest.find("{{") {
            let label = rest[open + 2..].split_once("}}").map(|(label, _)| label).filter(|label| !label.is_empty() && label.encode_utf16().count() <= 60 && !label.contains(['{', '}', '\n']));
            // Past the whole blank, or one brace on: `{{{x}}` still holds one.
            rest = &rest[open + label.map_or(1, |label| label.len() + 4)..];
            if let Some(label) = label.map(str::trim).filter(|label| !label.is_empty() && !blanks.contains(label)) { blanks.push(label); }
        }
    }
    let steps = recipe.tasks.iter().map(|task| task.id.as_str()).collect::<Vec<_>>().join(" → ");
    if blanks.is_empty() { steps } else { format!("{steps} · asks for {}", blanks.join(", ")) }
}
