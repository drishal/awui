//! The composer's "/" and "$" menus (`src/web/commands.ts`). App commands come first, then harness commands. Skills
//! stay in "$" unless "/" explicitly asks for them. Matching ranks a name prefix, then a name substring, then its
//! description; ties retain input order.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// A slash command as the harness reports it, with its argument hint and origin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlashCommand { pub name: String, #[serde(default, skip_serializing_if = "Option::is_none")] pub description: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] pub hint: Option<String>, pub source: String }

impl SlashCommand {
    pub fn new(name: &str, description: &str, source: &str) -> Self { Self { name: name.into(), description: Some(description.into()), hint: None, source: source.into() } }
}

/// The app-owned command catalogue, in its displayed order.
pub fn app_command_catalogue() -> Vec<SlashCommand> {
    vec![
        SlashCommand::new("new", "Start a new chat in this project", "app"),
        SlashCommand { hint: Some("[question]".into()), ..SlashCommand::new("btw", "Ask a side question; empty reopens the latest side chat", "app") },
        SlashCommand { hint: Some("[question]".into()), ..SlashCommand::new("side", "Alias for /btw", "app") },
        SlashCommand { hint: Some("[focus]".into()), ..SlashCommand::new("compact", "Summarize the conversation to free up context", "app") },
        SlashCommand { hint: Some("<title>".into()), ..SlashCommand::new("rename", "Give this chat a new title", "app") },
    ]
}

/// Whether the server advertised the side-chat commands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandFeatures { pub side_chats: Option<bool> }

/// App commands supported by this server. `None` is the browser's current-server case.
pub fn app_commands(features: Option<CommandFeatures>) -> Vec<SlashCommand> {
    app_command_catalogue().into_iter().filter(|command| features.is_none() || !is_side_name(&command.name) || features.unwrap().side_chats == Some(true)).collect()
}

fn is_side_name(name: &str) -> bool { matches!(name, "btw" | "side") }

/// App commands first; a harness command loses to an app name or the first duplicate harness name.
pub fn merge_commands(harness: &[SlashCommand], features: Option<CommandFeatures>) -> Vec<SlashCommand> {
    let app = app_commands(features);
    let taken = app.iter().map(|command| command.name.clone()).collect::<HashSet<_>>();
    let mut seen = HashSet::new();
    app.into_iter().chain(harness.iter().filter(|command| !taken.contains(&command.name) && seen.insert(command.name.clone())).cloned()).collect()
}

/// Commands for the text after "/": name prefix, name substring, description, with stable ties.
pub fn match_commands(all: &[SlashCommand], query: &str) -> Vec<SlashCommand> {
    let query = query.to_lowercase();
    if query.is_empty() { return all.to_vec(); }
    all.iter().enumerate().filter_map(|(index, command)| {
        let name = command.name.to_lowercase();
        let score = if name.starts_with(&query) { 0 } else if name.contains(&query) { 1 } else if command.description.as_deref().unwrap_or("").to_lowercase().contains(&query) { 2 } else { return None };
        Some((score, index, command))
    }).collect::<Vec<_>>().tap_sorted().into_iter().map(|(_, _, command)| command.clone()).collect()
}

trait StableScore { fn tap_sorted(self) -> Self; }
impl StableScore for Vec<(usize, usize, &SlashCommand)> {
    fn tap_sorted(mut self) -> Self { self.sort_by_key(|(score, index, _)| (*score, *index)); self }
}

/// A skill is explicitly labelled so, or is a Pi `skill:` command.
pub fn is_skill(command: &SlashCommand) -> bool { command.source == "skill" || command.name.starts_with("skill:") }

/// A skill's name without its `skill:` prefix, as "$" shows it.
pub fn skill_name(command: &SlashCommand) -> &str { command.name.strip_prefix("skill:").unwrap_or(&command.name) }

/// The "/" menu for `query`, skills left to "$" unless the query asks for them.
pub fn slash_menu(all: &[SlashCommand], query: &str) -> Vec<SlashCommand> {
    let pool = if query.to_lowercase().starts_with("skill") { all.to_vec() } else { all.iter().filter(|command| !is_skill(command)).cloned().collect::<Vec<_>>() };
    match_commands(&pool, query)
}

/// The "$" menu for `query`, matched against short skill names and descriptions.
pub fn skill_menu(all: &[SlashCommand], query: &str) -> Vec<SlashCommand> {
    let skills = all.iter().filter(|command| is_skill(command)).cloned().collect::<Vec<_>>();
    let short = skills.iter().map(|command| SlashCommand { name: skill_name(command).into(), ..command.clone() }).collect::<Vec<_>>();
    match_commands(&short, query).into_iter().filter_map(|short| skills.iter().find(|command| skill_name(command) == short.name && command.source == short.source).cloned()).collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedCommand { pub name: String, pub arg: String }

fn parse_command(text: &str) -> Option<(String, String)> {
    let trimmed = crate::strings::trim_js(text);
    let rest = trimmed.strip_prefix('/')?;
    if rest.is_empty() { return None; }
    let first_space = rest.find(is_js_whitespace);
    let (name, arg) = match first_space {
        None => (rest, ""),
        Some(index) => (&rest[..index], &rest[index..]),
    };
    if name.is_empty() || name.chars().any(is_js_whitespace) { return None; }
    Some((name.into(), crate::strings::trim_js(arg).into()))
}

use crate::strings::is_js_whitespace;

/// Parse either side-chat command and retain its multiline question, trimmed at the ends.
pub fn side_command(text: &str) -> Option<ParsedCommand> {
    let (name, arg) = parse_command(text)?;
    is_side_name(&name).then_some(ParsedCommand { name, arg })
}

/// Parse an app command, but leave side-chat handling to `side_command`.
pub fn app_command(text: &str) -> Option<ParsedCommand> {
    let (name, arg) = parse_command(text)?;
    if is_side_name(&name) || !app_command_catalogue().iter().any(|command| command.name == name) { return None; }
    Some(ParsedCommand { name, arg })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn harness() -> Vec<SlashCommand> { vec![SlashCommand::new("review", "Review the work so far", "skill"), SlashCommand::new("compact", "omp's own compact", "builtin"), SlashCommand::new("usage", "Show token usage and cost", "builtin"), SlashCommand::new("retry", "Retry the last message", "builtin")] }
    #[test]
    fn app_commands_win_and_side_commands_follow_server_support() {
        let all = merge_commands(&harness(), None);
        assert_eq!(all.iter().map(|c| format!("{}:{}", c.source, c.name)).collect::<Vec<_>>(), ["app:new", "app:btw", "app:side", "app:compact", "app:rename", "skill:review", "builtin:usage", "builtin:retry"]);
        assert_eq!(merge_commands(&harness(), Some(CommandFeatures::default())).iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["new", "compact", "rename", "review", "usage", "retry"]);
    }
    #[test]
    fn ranks_names_before_descriptions_with_stable_ties() {
        let all = merge_commands(&harness(), None);
        assert_eq!(match_commands(&all, "re").iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["rename", "review", "retry", "btw", "compact"]);
        assert_eq!(match_commands(&all, "sag").iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["usage", "retry"]);
        assert_eq!(match_commands(&all, "zzz").len(), 0);
    }
    #[test]
    fn separates_skill_menus_by_short_name() {
        let all = merge_commands(&[harness(), vec![SlashCommand::new("skill:tidy", "Tidy the imports", "skill"), SlashCommand::new("skill:release-notes", "Write release notes", "extension")]].concat(), None);
        assert!(!slash_menu(&all, "").iter().any(is_skill));
        assert_eq!(slash_menu(&all, "skill:t").iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["skill:tidy"]);
        assert_eq!(skill_menu(&all, "").iter().map(skill_name).collect::<Vec<_>>(), ["review", "tidy", "release-notes"]);
        assert_eq!(skill_menu(&all, "re").iter().map(skill_name).collect::<Vec<_>>(), ["review", "release-notes"]);
        assert_eq!(skill_menu(&all, "imports").iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["skill:tidy"]);
    }
    #[test]
    fn recognizes_only_the_right_command_parser() {
        assert_eq!(app_command("/new"), Some(ParsedCommand { name: "new".into(), arg: "".into() }));
        assert_eq!(app_command("  /compact keep the API notes "), Some(ParsedCommand { name: "compact".into(), arg: "keep the API notes".into() }));
        assert_eq!(app_command("/rename A better title").unwrap().arg, "A better title");
        assert!(app_command("/review the tests").is_none());
        assert_eq!(side_command("/btw why is it slow?").unwrap().arg, "why is it slow?");
        assert_eq!(side_command("/side one line\nand a second").unwrap().arg, "one line\nand a second");
        assert!(side_command("/btwx no").is_none());
        assert!(side_command("/compact").is_none());
    }
}
