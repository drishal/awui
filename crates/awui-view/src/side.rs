//! Pure selection rules for the chat beside and for checkpoint comparisons.
//! They mirror SidePane's picker and TimelineDialog's two endpoints, without IO.
use crate::context_panel::SideChatSummary;
use crate::session_groups::{ProjectSession, is_working, recency};
use serde::{Deserialize, Serialize};

/// Sessions that may be displayed beside the main one, live work first.
pub fn picker(sessions: &[ProjectSession], current_session: Option<&str>, current_chat: Option<&str>, query: &str) -> Vec<ProjectSession> {
    let query = query.trim().to_lowercase();
    let mut rows: Vec<ProjectSession> = sessions.iter().filter(|session| {
        session.archived != Some(true)
            && Some(session.id.as_str()) != current_session
            && session.live_chat_id.as_deref() != current_chat
            && (query.is_empty() || format!("{} {}", session.title, session.harness_id).to_lowercase().contains(&query))
    }).cloned().collect();
    rows.sort_by(|a, b| {
        let priority = |session: &ProjectSession| if session.live_chat_id.is_none() { 2 } else if is_working(session.status.as_ref()) { 0 } else { 1 };
        priority(a).cmp(&priority(b)).then_with(|| recency(b).total_cmp(&recency(a)))
    });
    rows.truncate(if query.is_empty() { 30 } else { 80 });
    rows
}

/// The side chats open as tabs beside one parent, in the order they were opened: use never reorders them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SideTabs(Vec<String>);
impl SideTabs {
    pub fn ids(&self) -> &[String] { &self.0 }
    pub fn show(&mut self, id: &str) { if !self.0.iter().any(|open| open == id) { self.0.push(id.into()); } }
    /// Close one, and say which of the tabs on screen stands beside it: the next, else the one before.
    pub fn close(&mut self, id: &str, seen: &[String]) -> Option<String> {
        self.0.retain(|open| open != id);
        let at = seen.iter().position(|open| open == id)?;
        seen.get(at + 1).or_else(|| at.checked_sub(1).and_then(|before| seen.get(before))).cloned()
    }
}

/// How many leading turns of a side chat are the parent's (web's `side-history.ts`): what it knows, not what was said in it.
/// With the question not there yet that is every turn. `cut` is a transcript that starts at a compaction: a seed's turns can
/// no longer be counted there, and drawing one of the parent's beats hiding one of its own.
pub fn inherited(side: &SideChatSummary, turns: &[crate::turns::Turn], cut: bool) -> usize {
    let number = |key: &str| side.extra.get(key).and_then(serde_json::Value::as_f64);
    let fork = side.extra.get("contextMode").and_then(serde_json::Value::as_str) == Some("fork");
    let known = number("inheritedTurns").or_else(|| number("throughTurn").filter(|_| fork)).unwrap_or(0.0);
    if known == 0.0 || (cut && !fork) { return 0; }
    let created = number("createdAt").unwrap_or(f64::INFINITY);
    turns.iter().position(|turn| turn.through > known || (fork && turn.through > 0.0 && turn.prompt.as_ref().and_then(|prompt| prompt.at).is_some_and(|at| at >= created)))
        .unwrap_or(turns.len())
}

/// "Add to chat": a side chat's newest answer as a quote for the parent's draft (web's `side-quote.ts`), which is read, and
/// may be edited, before anything is sent. None when there is nothing safe to quote: the newest turn still runs, stopped or
/// failed, said nothing, or is not the side chat's own (a fork opens on the parent's turns; after a restart cut its first
/// run, nobody knows whose the last one is).
pub fn side_quote(side: &SideChatSummary, turns: &[crate::turns::Turn]) -> Option<String> {
    let last = turns.last()?;
    let answer = last.answer.as_ref()?.text.trim();
    if last.prompt.is_none() || answer.is_empty() || last.live || last.ending.is_some() || side.interrupted { return None; }
    let number = |key: &str| side.extra.get(key).and_then(serde_json::Value::as_f64);
    if side.extra.get("contextMode").and_then(serde_json::Value::as_str) == Some("fork") && last.through <= number("throughTurn").unwrap_or(f64::INFINITY) { return None; }
    let about = number("anchorTurn").map(|turn| format!(" about turn {turn}")).unwrap_or_default();
    let title = if side.title.is_empty() { "Side chat" } else { &side.title };
    Some(format!("From side chat “{title}”{about}:\n\n{}\n\n", crate::prompt_parts::as_quote(answer)))
}

/// Who answers a new side question: what the form shows (web's `side-pick.ts`). A `None` model is the harness's own
/// default, an empty level the model's own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SidePick {
    pub harness: String,
    pub model: Option<String>,
    pub thinking: String,
}

/// The part of a pick the request carries: only what differs from the parent, so the server copies the rest and an
/// untouched form is the plain `/btw`.
pub fn pick_body(parent: &SidePick, pick: &SidePick) -> serde_json::Map<String, serde_json::Value> {
    let mut body = serde_json::Map::new();
    let foreign = pick.harness != parent.harness;
    let model = pick.model.is_some() && (foreign || pick.model != parent.model);
    // A changed model starts on its own level, so the one shown beside it is said too.
    let level = if foreign || model { !pick.thinking.is_empty() || (!foreign && pick.thinking != parent.thinking) } else { pick.thinking != parent.thinking };
    if foreign { body.insert("harnessId".into(), pick.harness.clone().into()); }
    if model { body.insert("model".into(), pick.model.clone().into()); }
    if level { body.insert("thinkingLevel".into(), pick.thinking.clone().into()); }
    body
}

/// One end of the file comparison. The current work tree sorts after every checkpoint.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum End {
    Turn(u64),
    #[default]
    Now,
}
impl End {
    pub fn word(&self) -> String {
        match self { Self::Turn(turn) => turn.to_string(), Self::Now => "now".into() }
    }
    fn rank(&self) -> u64 {
        match self { Self::Turn(turn) => *turn, Self::Now => u64::MAX }
    }
}
/// As the web rail does: a point before the current end moves `from`; after it, `to`.
pub fn choose_end(from: &mut End, to: &mut End, picked: &End) {
    if picked.rank() < to.rank() { *from = picked.clone(); }
    else if picked.rank() > from.rank() { *to = picked.clone(); }
}

/// A restore receipt, good only for its one previous restore.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreReceipt {
    pub tree: String,
    pub paths: Vec<String>,
}

/// Paths a restore preview has selected, with paths the person unchecked left alone.
pub fn selected_paths(files: &[serde_json::Value], skipped: &std::collections::BTreeSet<String>) -> Vec<String> {
    files.iter().filter_map(|file| file["path"].as_str()).filter(|path| !skipped.contains(*path)).map(str::to_string).collect()
}

/// The previous restore's tree and actual paths. Nothing is eligible if the server returned no undo tree.
pub fn restore_receipt(receipt: &serde_json::Value) -> Option<RestoreReceipt> {
    Some(RestoreReceipt {
        tree: receipt["undo"].as_str()?.to_string(),
        paths: receipt["files"].as_array()?.iter().filter_map(|file| file["path"].as_str().map(str::to_string)).collect(),
    })
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_tabs_keep_their_order_and_closing_one_names_its_neighbour() {
        let mut tabs = SideTabs::default();
        for id in ["a", "b", "c", "a"] { tabs.show(id); }
        assert_eq!(tabs.ids(), ["a", "b", "c"], "opening one again neither doubles nor moves it");
        let seen = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect::<Vec<_>>();
        assert_eq!(tabs.close("b", &seen(&["a", "b", "c"])).as_deref(), Some("c"));
        assert_eq!(tabs.close("c", &seen(&["a", "c"])).as_deref(), Some("a"));
        assert_eq!(tabs.close("a", &seen(&["a"])), None);
        assert!(tabs.ids().is_empty());
    }

    /// The same cases as `tests/unit/side-quote.test.ts`.
    #[test]
    fn a_side_quote_is_the_side_chats_own_finished_answer() {
        let cases: Vec<serde_json::Value> = serde_json::from_str(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/side-quote.json"))).unwrap();
        for case in cases {
            let side: SideChatSummary = serde_json::from_value(case["side"].clone()).unwrap();
            let items = serde_json::from_value(case["items"].clone()).unwrap();
            let turns = crate::turns::build_turns(items, serde_json::from_value(case["status"].clone()).unwrap(), None);
            assert_eq!(side_quote(&side, &turns).as_deref(), case["quote"].as_str(), "{}", case["name"]);
        }
    }

    /// The same cases as `tests/unit/side-history.test.ts`.
    #[test]
    fn a_side_chats_own_turns_begin_after_the_parents() {
        let cases: Vec<serde_json::Value> = serde_json::from_str(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/side-history.json"))).unwrap();
        for case in cases {
            let side: SideChatSummary = serde_json::from_value(case["side"].clone()).unwrap();
            let turns = crate::turns::build_turns(serde_json::from_value(case["items"].clone()).unwrap(), serde_json::from_value(serde_json::json!("idle")).unwrap(), None);
            assert_eq!(inherited(&side, &turns, case["cut"] == true) as u64, case["inherited"].as_u64().unwrap(), "{}", case["name"]);
        }
    }

    /// The same cases as `tests/unit/side-pick.test.ts`.
    #[test]
    fn a_side_pick_sends_only_what_was_changed() {
        let pick = |harness: &str, model: Option<&str>, thinking: &str| SidePick { harness: harness.into(), model: model.map(Into::into), thinking: thinking.into() };
        let parent = pick("pi", Some("a/one"), "high");
        let body = |next: SidePick| serde_json::Value::Object(pick_body(&parent, &next));
        assert_eq!(body(parent.clone()), serde_json::json!({}));
        assert_eq!(body(pick("pi", Some("a/two"), "high")), serde_json::json!({"model":"a/two","thinkingLevel":"high"}));
        assert_eq!(body(pick("pi", Some("a/two"), "")), serde_json::json!({"model":"a/two","thinkingLevel":""}));
        assert_eq!(body(pick("pi", Some("a/one"), "low")), serde_json::json!({"thinkingLevel":"low"}));
        assert_eq!(body(pick("omp", None, "")), serde_json::json!({"harnessId":"omp"}));
        assert_eq!(body(pick("omp", Some("b/x"), "low")), serde_json::json!({"harnessId":"omp","model":"b/x","thinkingLevel":"low"}));
    }

    #[test]
    fn picker_excludes_the_main_session_and_orders_live_then_recent() {
        let rows = vec![
            ProjectSession { id: "p:main".into(), live_chat_id: Some("main-chat".into()), title: "Main".into(), ..Default::default() },
            ProjectSession { id: "p:working".into(), live_chat_id: Some("working-chat".into()), status: Some(awui_client::ChatStatus::Running), ..Default::default() },
            ProjectSession { id: "p:idle".into(), live_chat_id: Some("idle-chat".into()), ..Default::default() },
        ];
        assert_eq!(picker(&rows, Some("p:main"), Some("main-chat"), "").iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["p:working", "p:idle"]);
        assert!(picker(&rows, Some("p:main"), Some("main-chat"), "missing").is_empty());
    }
    #[test]
    fn a_point_moves_one_end_at_a_time() {
        let (mut from, mut to) = (End::Turn(2), End::Now);
        choose_end(&mut from, &mut to, &End::Turn(4));
        assert_eq!((from.clone(), to.clone()), (End::Turn(4), End::Now));
        choose_end(&mut from, &mut to, &End::Turn(1));
        assert_eq!((from.clone(), to.clone()), (End::Turn(1), End::Now));
        let (mut from, mut to) = (End::Turn(1), End::Turn(4));
        choose_end(&mut from, &mut to, &End::Turn(5));
        assert_eq!((from.clone(), to.clone()), (End::Turn(1), End::Turn(5)));
        choose_end(&mut from, &mut to, &End::Now);
        assert_eq!((from, to), (End::Turn(1), End::Now));
    }
    #[test]
    fn inverse_restore_uses_the_returned_files_and_undo_tree() {
        let value = serde_json::json!({"files":[{"path":"a.ts"},{"path":"new.ts"}],"undo":"sha"});
        let receipt = restore_receipt(&value).expect("receipt");
        assert_eq!(receipt.tree, "sha");
        assert_eq!(receipt.paths, ["a.ts", "new.ts"]);
        assert!(restore_receipt(&serde_json::json!({"files":[]})).is_none());
    }
}
