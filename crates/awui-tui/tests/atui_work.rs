//! Review, Git, GitHub, delegated, team and checkpoint scenarios from atui.
mod atui_support;
use atui_support::*;
use awui_tui::{app::App, minimap, panes::PaneKind, undo::{self, CheckpointFile, Undo}};
use crossterm::event::KeyCode;
use serde_json::json;

#[test]
fn review_groups_edits_and_comment_form_does_not_type_in_hidden_chat() {
    let mut app = App::recorded_snapshot(json!({"status":"idle","items":[]}));
    let items:Vec<awui_view::turns::ChatItem>=serde_json::from_value(json!([{"kind":"tool","id":"t1","name":"edit","category":"edit","args":"{}","paths":["src/main.rs"],"status":"done","output":"","truncated":false,"summary":"src/main.rs","diff":{"added":1,"removed":1,"lines":[{"kind":"del","line":1,"text":"let total = qty;"},{"kind":"add","line":1,"text":"let total = quantity;"}]}}])).expect("recorded edit");
    let files=awui_view::review::collect_changes(&items,"/tmp/project");
    let cursor=awui_view::atui_review::first_stop(&awui_view::atui_review::review_rows(&files));
    app.work_pane=Some(awui_tui::app::WorkPane::Review(awui_tui::review::State{chat_id:"recorded".into(),workspace:"project".into(),path:"/tmp/project".into(),files,cursor,..Default::default()}));
    let mut ui=mount(app,120,38);
    ui.show("Review changes");
    ui.show("quantity");
    ui.press(KeyCode::Char('c'));
    for ch in "rename this".chars() { ui.app.action(awui_tui::input::Action::Pane(awui_tui::app::PaneKey::Character(ch)),30); }
    assert!(matches!(&ui.app.work_pane,Some(awui_tui::app::WorkPane::Review(state)) if state.draft.is_some()));
    ui.show("rename this");
    assert!(ui.app.composer.draft.text.is_empty());
    ui.esc();
    assert!(matches!(ui.app.work_pane,Some(awui_tui::app::WorkPane::Review(_))));
    ui.press(KeyCode::Char('q'));
    assert!(ui.app.work_pane.is_none());
}

#[test]
fn git_status_groups_changed_files_and_commit_waits_for_staged_work() {
    let mut app=App::recorded_snapshot(json!({"status":"idle","items":[]}));
    app.work_pane=Some(awui_tui::app::WorkPane::Git(awui_tui::git_pane::State{status:Some(serde_json::from_value(json!({"branch":"main","counts":{"staged":0,"changed":1,"untracked":0,"conflicts":0},"files":[{"path":"src/main.rs","unstaged":"modified"}]})).unwrap()),cursor:1,..Default::default()}));
    let mut ui=mount(app,120,38);
    ui.show("main");
    ui.show("src/main.rs");
    ui.press(KeyCode::Char('c'));
    ui.show("Stage a change, then commit");
    let state=match &ui.app.work_pane{Some(awui_tui::app::WorkPane::Git(state))=>state,_=>panic!("git pane")};
    assert!(state.message.is_none());
}

#[test]
fn pull_request_checks_and_the_title_form_draw_real_fields() {
    let status:awui_client::GithubStatus=serde_json::from_value(json!({"available":true,"branch":"main","upstream":"origin/main","remoteUrl":"https://github.com/acme/repo"})).unwrap();
    let pr:awui_client::PullRequestRef=serde_json::from_value(json!({"url":"https://github.com/acme/repo/pull/7","title":"Ordered auth","state":"OPEN"})).unwrap();
    let checks:Vec<awui_client::GithubCheck>=serde_json::from_value(json!([{"name":"build","state":"pass"},{"name":"e2e","state":"fail"}])).unwrap();
    let mut app=App::recorded_snapshot(json!({"items":[],"status":"idle"}));
    app.work_pane=Some(awui_tui::app::WorkPane::Github(awui_tui::github_pane::State{status:Some(status),pr:Some(pr),checks,..Default::default()}));
    let mut ui=mount(app,120,40);
    ui.show("pull/7");
    ui.show("1/2 checks passing");
    ui.press(KeyCode::Char('n'));
    ui.ty("A change");
    ui.show("A change");
    ui.enter();
    ui.show("Target branch");
}

#[test]
fn undo_selects_files_only_after_confirming_and_inverse_requested() {
    let mut app=App::recorded_snapshot(json!({"status":"idle","items":[]}));
    app.undo=Some(Undo{turn:2,files:vec![CheckpointFile{path:"src/a.rs".into(),change:"restore".into()},CheckpointFile{path:"src/b.rs".into(),change:"delete".into()}],skipped:["src/b.rs".into()].into(),confirming:true,..Default::default()});
    app.pane=Some(PaneKind::Undo);
    let mut ui=mount(app,110,38);
    ui.show("src/a.rs");
    ui.show("Enter again");
    assert_eq!(undo::ticked(ui.app.undo.as_ref().unwrap()),vec!["src/a.rs"]);
    ui.leader('z');
    assert!(ui.app.pane.is_none() || ui.app.notice.contains("restore"));
}

#[test]
fn delegated_cancellation_waits_for_confirmation() {
    let mut app=App::recorded_snapshot(json!({"status":"idle","items":[]}));
    app.pane_delegated=Some(awui_tui::delegated::Delegated{tasks:Some(vec![awui_view::delegated_tasks::DelegatedTaskView{id:"worker".into(),title:"Fake delegated task".into(),state:"working".into(),..Default::default()}]),..Default::default()});
    app.pane=Some(PaneKind::Delegated);
    let mut ui=mount(app,140,40);
    ui.press(KeyCode::Char('x'));
    assert!(ui.app.pane_delegated.as_ref().is_some_and(|work|work.confirming.is_some()));
}

#[test]
fn team_fold_reveals_threads_and_web_only_reason_stays_explicit() {
    let model=awui_view::team::build_team(&awui_view::team::BuildTeamInput{
        bots:Some(vec![awui_view::session_groups::BotProfile{id:"bot".into(),name:"Researcher".into(),harness_id:Some("fake".into()),role:Some("researcher".into()),..Default::default()}]),
        sessions:vec![awui_view::session_groups::ProjectSession{id:"thread".into(),title:"Bot chat".into(),harness_id:"fake".into(),workspace_id:"w".into(),bot:Some("bot".into()),..Default::default()}],..Default::default()
    });
    let mut app=App::recorded_snapshot(json!({"items":[],"status":"idle"}));
    app.team=Some(awui_tui::team::Team{model:Some(model),..Default::default()});
    app.pane=Some(PaneKind::Team);
    let mut ui=mount(app,140,40);
    ui.show("Researcher");
    ui.show("Bot chat");
    ui.enter();
    assert!(ui.app.team.as_ref().unwrap().folded.contains("bot:bot"));
    ui.show("Researcher");
    assert!(ui.app.pane.is_some());
}

#[test]
fn minimap_failures_outrank_edits_and_clicks_land_on_real_bounds() {
    let folded=awui_view::fold::fold(&json!({"status":"idle","items":[{"kind":"user","id":"u","text":"run"},{"kind":"tool","id":"e","name":"edit","category":"edit","paths":["a.rs"],"status":"error","output":"can't edit"}]}));
    assert_eq!(minimap::tone(&folded.turns[0],folded.source.first()),minimap::Tone::Failed);
    let cells=minimap::cells(&[(0,minimap::Tone::Plain),(50,minimap::Tone::Edited),(90,minimap::Tone::Failed)],100,40,20,10);
    assert_eq!(cells[9].in_view,false);
    assert_eq!(minimap::row_to_scroll(9,10,100,20),80);
    let mut app=App::recorded_snapshot(json!({"status":"idle","items":[]}));app.viewport=(40,8,20);
    minimap::jump(&mut app,ratatui::layout::Rect::new(0,0,82,12),10);
    assert!(!app.follow);
}
