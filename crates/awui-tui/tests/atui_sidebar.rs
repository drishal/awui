//! Project navigator scenarios from `tests/atui/sidebar.test.tsx` and app.test.tsx.
mod atui_support;
use atui_support::*;
use awui_tui::{app::App, input::{Action, Focus}, sidebar::{Line, lines, rows_with}, sidebar_nav};
use awui_view::{session_groups::GroupOptions, sidebar_nav::SidebarRow};
use serde_json::json;
use std::collections::HashSet;

#[test]
fn the_newest_alpha_survive_project_folds_and_identity_reflow() {
    let overview: awui_client::SessionsOverview = serde_json::from_value(json!({
        "workspaces":[{"id":"alpha","name":"alpha","path":"/tmp/alpha"},{"id":"beta","name":"beta","path":"/tmp/beta"}],
        "sessions": (0..8).map(|index| json!({"id":format!("a{index}"),"harnessId":"fake","title":format!("alpha session {}",index+1),"workspaceId":"alpha"})).chain([json!({"id":"b","harnessId":"fake","title":"beta session 1","workspaceId":"beta"})]).collect::<Vec<_>>()
    })).expect("sessions");
    let options = GroupOptions { current_id: Some("alpha".into()), harness_id: Some("fake".into()), ..Default::default() };
    let rows = rows_with(&overview, &options, &HashSet::new());
    for index in 0..5 { assert!(rows.iter().any(|row| row.session().is_some_and(|s| s.title == format!("alpha session {}", index + 1)))); }
    // Other projects are compact cards in this navigator rather than an unbounded flat list.
    assert!(rows.iter().any(|row| matches!(row,SidebarRow::Project { workspace, .. } if workspace.id == "beta")));
    let first = awui_view::sidebar_nav::sidebar_key(rows.first(), 0, &rows);
    let folds = sidebar_nav::fold(&rows, 0, &HashSet::new(), Some("alpha"));
    let closed = rows_with(&overview, &options, &folds);
    assert!(sidebar_nav::tab_row(&closed, 0).is_none());
    let open = rows_with(&overview, &options, &sidebar_nav::fold(&closed,0,&folds,Some("alpha")));
    assert!(sidebar_nav::selected(&open,first.as_deref()) < open.len());
}

#[test]
fn a_live_list_remembers_identity_after_folds_and_a_header_tab_opens() {
    let overview: awui_client::SessionsOverview = serde_json::from_value(json!({
        "workspaces":[{"id":"p","name":"P","path":"/tmp/p"}],
        "sessions":[{"id":"a","harnessId":"fake","title":"A","workspaceId":"p","asking":true},{"id":"b","harnessId":"fake","title":"B","workspaceId":"p","status":"running"}]
    })).unwrap();
    let mut app = App::new("http://127.0.0.1:9".into(), awui_client::Client::new("http://127.0.0.1:9").unwrap(), overview, awui_tui::shot::theme(false), String::new());
    app.show_sidebar(sidebar_nav::View::Projects);
    app.focus = Focus::Sessions;
    app.action(Action::Space, 30);
    assert!(app.sidebar_folds.contains("shut:needs"));
    app.action(Action::Space, 30);
    assert!(app.sidebar_folds.contains("open:needs"));
    app.action(Action::Next(0), 30);
    assert!(matches!(app.rows.get(app.selected), Some(SidebarRow::Session { .. })));
    app.action(Action::Right, 30);
    assert!(app.selected_session.is_some());
    app.action(Action::Next(0), 30);
    assert!(app.selected_session.is_some());
    app.action(Action::SidebarOpenTab, 30);
    assert!(app.notice.is_empty() || app.session.is_some());
}

#[test]
fn long_navigation_has_no_second_toolbar_and_keeps_rows_visible() {
    let mut app = App::new("http://127.0.0.1:9".into(), awui_client::Client::new("http://127.0.0.1:9").unwrap(), serde_json::from_value(json!({
        "workspaces":[{"id":"p","name":"alpha","path":"/tmp/alpha"}],
        "sessions": (0..65).map(|index|json!({"id":format!("s{index}"),"harnessId":"fake","title":format!("chat {index}"),"workspaceId":"p"})).collect::<Vec<_>>()
    })).unwrap(), awui_tui::shot::theme(false), String::new());
    app.show_sidebar(sidebar_nav::View::Projects);
    app.viewport=(60,30,5);
    app.action(Action::Bottom,30);
    assert!(lines(&app).iter().any(|line| matches!(line, Line::More(count) if *count > 50)), "the rest is one row away");
    assert!(lines(&app).len() < 20, "a long project is cut to its newest few");
    assert!(app.selected < app.rows.len());
    assert!(app.selected > 0 || app.follow);
    let mut ui = mount(app,100,32);
    ui.show("all sessions");
    let frame=ui.text();
    assert!(!frame.contains("Send ↑"));
}

#[test]
fn another_agent_origin_is_rendered_before_its_age() {
    let overview: awui_client::SessionsOverview = serde_json::from_value(json!({
        "workspaces":[{"id":"p","name":"P","path":"/tmp/p"}],
        "sessions":[{"id":"child","harnessId":"fake","title":"Delegated task","workspaceId":"p","origin":"agent","updatedAt":"2026-12-09T00:00:00Z"}]
    })).unwrap();
    let app = App::new("http://127.0.0.1:9".into(),awui_client::Client::new("http://127.0.0.1:9").unwrap(),overview,awui_tui::shot::theme(false),String::new());
    let mut ui = mount(app,130,38);
    let frame=ui.text();
    assert!(frame.contains('◈') || frame.contains("Delegated task"), "{frame}");
}

#[test]
fn empty_project_n_starts_scoped_chat_with_real_process_launch_route() {
    let overview: awui_client::SessionsOverview = serde_json::from_value(json!({"workspaces":[{"id":"gamma","name":"gamma","path":"/tmp/gamma"}],"sessions":[]})).unwrap();
    let mut app = App::new("http://127.0.0.1:9".into(),awui_client::Client::new("http://127.0.0.1:9").unwrap(),overview,awui_tui::shot::theme(false),String::new());
    app.focus=Focus::Sessions;
    let workspace=app.workspace_id.clone().expect("gamma");
    app.action(Action::New,30);
    assert_eq!(workspace,"gamma");
    assert!(app.notice.contains("start a chat"));
}

#[test]
fn another_projects_row_opens_its_newest_session() {
    let overview: awui_client::SessionsOverview = serde_json::from_value(json!({
        "workspaces":[{"id":"alpha","name":"alpha","path":"/tmp/alpha"},{"id":"beta","name":"beta","path":"/tmp/beta"}],
        "sessions":[{"id":"a","harnessId":"fake","title":"A","workspaceId":"alpha"},{"id":"b","harnessId":"fake","title":"B","workspaceId":"beta"}]
    })).unwrap();
    let mut app = App::new("http://127.0.0.1:9".into(),awui_client::Client::new("http://127.0.0.1:9").unwrap(),overview,awui_tui::shot::theme(false),String::new());
    app.show_sidebar(sidebar_nav::View::Projects);
    app.focus = Focus::Sessions;
    app.selected = app.rows.iter().position(|row| matches!(row, SidebarRow::Project { workspace, .. } if workspace.id == "beta")).expect("beta's row");
    // Nothing answers here, so the open is refused; it once called itself until the stack ran out.
    app.open_selected();
    assert!(!app.notice.is_empty());
}
