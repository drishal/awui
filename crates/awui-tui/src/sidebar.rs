//! Shared sidebar rows with the terminal's short age and state labels.
//! Grouping, occurrence selection and fold transitions are `sidebar_nav` and `awui_view::sidebar_nav`.
use crate::app::App;
use awui_client::SessionsOverview;
use awui_view::sidebar_nav::SidebarRow;
use std::collections::HashSet;

pub fn rows(app: &App) -> Vec<SidebarRow> {
    rows_with(&app.overview, &crate::sidebar_nav::options(app), &app.sidebar_folds)
}

pub fn rows_with(overview: &SessionsOverview, options: &awui_view::session_groups::GroupOptions, folded: &HashSet<String>) -> Vec<SidebarRow> {
    crate::sidebar_nav::rows(overview, options, folded)
}

pub fn state(row: &SidebarRow, now: i64) -> String {
    match crate::sidebar_nav::mark(row) {
        crate::sidebar_nav::Mark::Working => "working".into(),
        crate::sidebar_nav::Mark::Asking => "▲ asking".into(),
        crate::sidebar_nav::Mark::None => crate::sidebar_nav::age(row.session().and_then(|session| session.updated_at.as_deref()), now),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use awui_view::session_groups::GroupOptions;
    use awui_view::sidebar_nav::SectionId;

    #[test]
    fn group_folds_and_session_selection_reflow_without_losing_the_selected_occurrence() {
        let overview: SessionsOverview = serde_json::from_value(serde_json::json!({
            "workspaces":[{"id":"p","path":"/p","name":"Project"}],
            "sessions":[
                {"id":"a","harnessId":"fake","title":"A","workspaceId":"p","asking":true},
                {"id":"b","harnessId":"fake","title":"B","workspaceId":"p","status":"running"}
            ]
        })).unwrap();
        let options = GroupOptions { current_id: Some("p".into()), harness_id: Some("fake".into()), ..Default::default() };
        let rows = rows_with(&overview, &options, &HashSet::new());
        assert!(matches!(rows.first(), Some(SidebarRow::Section { id: SectionId::Needs, .. })));
        let selected = awui_view::sidebar_nav::sidebar_key(Some(&rows[1]), 1, &rows);
        let next = crate::sidebar_nav::fold(&rows, 0, &HashSet::new(), Some("p"));
        let closed = rows_with(&overview, &options, &next);
        assert!(closed.iter().all(|_| crate::sidebar_nav::tab_row(&closed, 0).is_none()));
        let open = crate::sidebar_nav::fold(&closed, 0, &next, Some("p"));
        let reopened = rows_with(&overview, &options, &open);
        assert_eq!(crate::sidebar_nav::selected(&reopened, selected.as_deref()), 1);
        assert_eq!(crate::sidebar_nav::tab_row(&reopened, 0).and_then(|row| row.session().map(|session| session.id.as_str())), Some("a"));
    }

    #[test]
    fn keyboard_folds_a_group_and_returns_to_its_first_child() {
        let mut app = App::new("http://127.0.0.1:9".into(), awui_client::Client::new("http://127.0.0.1:9").unwrap(), {
            serde_json::from_value(serde_json::json!({
                "workspaces":[{"id":"p","name":"P","path":"/tmp/p"}],
                "sessions":[{"id":"a","harnessId":"fake","title":"A","workspaceId":"p","asking":true}]
            })).unwrap()
        }, crate::theme::Theme::default(), String::new());
        app.focus = crate::input::Focus::Sessions;
        app.selected = 0;
        app.remember_selection();
        app.action(crate::input::Action::Space, 40);
        assert!(app.sidebar_folds.contains("shut:needs"), "selected={} rows={:?}", app.selected, app.rows);
        app.action(crate::input::Action::Space, 40);
        assert!(app.sidebar_folds.contains("open:needs"));
        assert!(!app.sidebar_folds.contains("shut:needs"));
        assert!(matches!(app.rows.first(), Some(SidebarRow::Section { .. })));
        app.action(crate::input::Action::Next(0), 40);
        assert!(matches!(app.rows.get(app.selected), Some(SidebarRow::Session { .. })));
        app.action(crate::input::Action::Right, 40);
        assert!(matches!(app.rows.get(app.selected), Some(SidebarRow::Project { .. })));
    }
}
