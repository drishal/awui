//! Find in chat over the shared web turn model. Every matching turn is listed with its first snippet.
//! Landing opens its work folds; Alt+N/P then steps across turns without leaving the transcript.
use crate::app::App;
use awui_view::find::{ToolSentence, find_turns, folds_to_open};
use awui_view::turns::ToolItem;
use std::ops::Range;

#[derive(Clone, Debug)]
pub struct Find {
    pub editing: bool,
    pub query: String,
    pub selected: usize,
    pub matches: Vec<awui_view::find::TurnMatch>,
}

impl Find {
    pub fn new(query: String) -> Self { Self { editing: true, query, selected: 0, matches: Vec::new() } }
    pub fn selected(&self) -> Option<&awui_view::find::TurnMatch> { self.matches.get(self.selected) }
    pub fn page(&self, height: usize) -> (Range<usize>, usize) {
        let height = height.max(1);
        let start = self.selected.saturating_sub(height.saturating_sub(1));
        (start..(start + height).min(self.matches.len()), start)
    }
}

fn sentence(item: &ToolItem, workspace: &str) -> ToolSentence {
    let said = awui_view::tool_row::tool_sentence(item, workspace);
    ToolSentence { text: said.text, facts: said.facts, error: said.error }
}

pub fn workspace(app: &App) -> String { app.session.as_ref().and_then(|session| session.value.pointer("/workspace/path").and_then(serde_json::Value::as_str)).unwrap_or_default().into() }

pub fn matches(app: &App, query: &str) -> Vec<awui_view::find::TurnMatch> {
    let Some(folded) = &app.folded else { return Vec::new() };
    let workspace = workspace(app);
    let said = presented(app);
    find_turns(&folded.source, query, 60, |tool| said.get(&tool.id).cloned().unwrap_or_else(|| sentence(tool, &workspace)))
}

fn presented(app: &App) -> std::collections::HashMap<String, ToolSentence> {
    app.folded.as_ref().map(|folded| folded.turns.iter().filter_map(|turn| turn.process.as_ref()).flat_map(|process| process.tools()).map(|call| {
        let text = [call.verb.as_str(), call.target.as_str(), call.tail.as_str()].iter().filter(|part| !part.is_empty()).copied().collect::<Vec<_>>().join(" ");
        let facts = if call.fact.is_empty() { Vec::new() } else { vec![call.fact.clone()] };
        (call.id.clone(), ToolSentence { text, facts, error: Some(call.error.clone()).filter(|error| !error.is_empty()) })
    }).collect()).unwrap_or_default()
}

pub fn refresh(app: &mut App) -> bool {
    // With no open find, or a blank query, there is nothing to search: skip building the presented map.
    let Some(find) = &app.find else { return false };
    if find.query.trim().is_empty() {
        if find.matches.is_empty() { return false; }
        if let Some(find) = &mut app.find { find.matches.clear(); find.selected = 0; }
        return true;
    }
    let (query, selected) = (find.query.clone(), find.selected);
    let matches = matches(app, &query);
    let mut changed = false;
    if let Some(find) = &mut app.find {
        let next_selected = selected.min(matches.len().saturating_sub(1));
        changed = find.matches != matches || find.selected != next_selected;
        find.selected = next_selected;
        find.matches = matches;
    }
    changed
}

pub fn open(app: &mut App) {
    if app.session.is_none() { app.notice = "Open a chat first.".into(); return; }
    app.find = Some(Find::new(app.find.as_ref().map(|find| find.query.clone()).unwrap_or_default()));
    app.palette = None;
    app.picker = None;
    app.show_help = false;
    app.leader = false;
    refresh(app);
}

pub fn insert(app: &mut App, character: char) {
    if let Some(find) = &mut app.find { find.query.push(character); find.selected = 0; }
    refresh(app);
}

pub fn backspace(app: &mut App) {
    if let Some(find) = &mut app.find { find.query.pop(); find.selected = 0; }
    refresh(app);
}

pub fn paste(app: &mut App, text: &str) {
    if let Some(find) = &mut app.find { find.query.push_str(text); find.selected = 0; }
    refresh(app);
}
pub fn clear(app: &mut App) { app.find = None; app.notice = "Find marks cleared".into(); }

/// A match in folded work opens the drawn process that shares the web turn's id.
fn reveal(app: &mut App, turn_id: &str) {
    let query = app.find.as_ref().map(|find| find.query.clone()).unwrap_or_default();
    let Some(folded) = &app.folded else { return };
    let ws = workspace(app);
    let said = presented(app);
    let opens = folds_to_open(&folded.source, &query, |tool| said.get(&tool.id).cloned().unwrap_or_else(|| sentence(tool, &ws)));
    if !opens.iter().any(|id| id == turn_id) { scroll_to_turn(app, turn_id); return; }
    let Some(process) = folded.turns.iter().find(|turn| turn.id == turn_id).and_then(|turn| turn.process.as_ref()) else { return };
    // A folded stretch of looks hides its calls too.
    let groups = crate::turn_cards::arrange(process).into_iter().filter_map(|entry| match entry { crate::turn_cards::Entry::Explored { id, .. } => Some(id), _ => None }).collect::<Vec<_>>();
    let key = crate::app::shut(&process.id);
    app.open.remove(&key);
    app.open.extend(groups);
    scroll_to_turn(app, turn_id);
}

pub fn land(app: &mut App) {
    let Some(turn_id) = app.find.as_ref().and_then(|find| find.selected().map(|found| found.turn_id.clone())) else { return };
    reveal(app, &turn_id);
    notice(app);
}
pub fn step(app: &mut App, direction: i64) {
    if app.find.as_ref().is_some_and(|find| find.editing && !find.matches.is_empty()) {
        land(app);
        if let Some(find) = &mut app.find { find.editing = false; }
        return;
    }
    let count = app.find.as_ref().map(|find| find.matches.len()).unwrap_or(0) as f64;
    let current = app.find.as_ref().map(|find| find.selected as f64).unwrap_or(-1.0);
    let next = awui_view::find::step_match(current, count, direction);
    if next < 0.0 { app.notice = "No find matches.".into(); return; }
    if let Some(found) = &mut app.find { found.selected = next as usize; }
    land(app);
}

fn notice(app: &mut App) {
    let Some(find) = &app.find else { return };
    if let Some(found) = find.selected() {
        let work = if found.in_work { " · in the work" } else { "" };
        app.notice = format!("“{}” · match {}/{} · {}×{work} · M-n / M-p", find.query, find.selected + 1, find.matches.len(), found.count, work=work);
    }
}

fn scroll_to_turn(app: &mut App, turn_id: &str) {
    let Some(folded) = app.folded.as_ref() else { return };
    let Some(index) = folded.turns.iter().position(|turn| turn.id == turn_id) else { return };
    let lines = app.transcript(app.viewport.0);
    let Some(first) = lines.iter().position(|line| line.turn_index == Some(index)) else { return };
    app.follow = false;
    app.scroll = first.min(lines.len().saturating_sub(app.viewport.1 as usize));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_keeps_the_selected_match_visible() {
        let mut find = Find::new("needle".into());
        find.selected = 4;
        find.matches = (0..6).map(|index| awui_view::find::TurnMatch { index, turn_id: format!("turn-{index}"), count: 1, visible: 1, snippet: format!("hit {index}"), in_work: false }).collect();
        let (range, start) = find.page(3);
        assert_eq!(range, 2..5);
        assert_eq!(start, 2);
        assert_eq!(step_match_value(2.0, 6.0, 1), 3.0);
        assert_eq!(step_match_value(5.0, 6.0, 1), 0.0);
    }

    fn step_match_value(current: f64, count: f64, direction: i64) -> f64 { awui_view::find::step_match(current, count, direction) }

    #[test]
    fn search_opens_a_matching_turns_work_and_lands_on_it() {
        let mut app = crate::app::App::recorded(serde_json::json!({"status":"idle","items":[]}));
        app.session = Some(crate::app::fixture_session());
        app.folded = app.session.as_ref().map(|session| awui_view::fold::fold(&session.value));
        app.tabs = awui_view::tabs::TabState { tabs: vec![awui_view::tabs::Tab { key: "recorded".into(), chat_id: Some("recorded".into()), title: "Recorded".into(), ..Default::default() }], active: 0 };
        app.tab_id = "recorded".into();
        app.viewport = (60, 40, 20);
        let shows = |app: &App| app.transcript(60).iter().any(|line| line.cells.iter().map(|cell| cell.text.as_str()).collect::<String>().contains("src/server.ts"));
        app.action(crate::input::Action::ToggleWork, 40);
        assert!(!shows(&app), "the run is folded first");
        open(&mut app);
        for character in "src/server.ts".chars() { app.action(crate::input::Action::FindChar(character), 40); }
        assert_eq!(app.find.as_ref().map(|find| find.matches.len()), Some(1), "session={} query={:?} find={:?}", app.session.is_some(), app.find.as_ref().map(|find| &find.query), app.find.as_ref().map(|find| &find.matches));
        land(&mut app);
        assert!(shows(&app));
        assert!(app.visible_scroll(40, 60) < 5);
    }

    #[test]
    fn stepping_wraps_over_matching_turns_without_skipping_the_first_one() {
        let mut app = crate::app::App::recorded(serde_json::json!({
            "status":"idle",
            "items":[
                {"kind":"user","id":"one","text":"Needle here","at":1},
                {"kind":"assistant","id":"answer-one","text":"first","thinking":"","streaming":false,"at":2},
                {"kind":"user","id":"two","text":"Second needle","at":3},
                {"kind":"assistant","id":"answer-two","text":"second","thinking":"","streaming":false,"at":4}
            ]
        }));
        app.session = Some(crate::app::fixture_session_id("multi"));
        open(&mut app);
        for ch in "needle".chars() { insert(&mut app, ch); }
        assert_eq!(app.find.as_ref().unwrap().matches.len(), 2);
        step(&mut app, 1);
        assert_eq!(app.find.as_ref().unwrap().selected, 0);
        step(&mut app, 1);
        assert_eq!(app.find.as_ref().unwrap().selected, 1);
        step(&mut app, 1);
        assert_eq!(app.find.as_ref().unwrap().selected, 0);
        step(&mut app, -1);
        assert_eq!(app.find.as_ref().unwrap().selected, 1);
    }
}
