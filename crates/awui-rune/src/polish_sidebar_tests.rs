//! Geometry and behaviour proofs for the classic sidebar: the Recent view picker and filter live inside
//! the search field (as the web's `SidebarViewMenu`/`SidebarFilters` do), the first date heading follows
//! without the empty band four placeholder children used to add, and selecting a session is in the row menu.
use rune::Runtime;

use crate::State;

fn runtime(mut s: State, width: f32, height: f32) -> Runtime<State> {
    s.prefs = crate::prefs::Prefs::memory();
    let mut rt = Runtime::new(s, crate::view, (width, height), rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    rt.frame(0.0);
    rt
}

fn inside(inner: [f32; 4], outer: [f32; 4]) -> bool {
    inner[0] >= outer[0] - 0.6
        && inner[1] >= outer[1] - 0.6
        && inner[0] + inner[2] <= outer[0] + outer[2] + 0.6
        && inner[1] + inner[3] <= outer[1] + outer[3] + 0.6
}

fn classic_state() -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.sidebar_pref = Some(true);
    s.player.no_stream = true;
    *s.sessions = crate::inbox::demo_overview(&crate::feed::inbox(12), crate::wall_ms());
    s.apply_listing(&s.sessions.clone());
    s
}

#[test]
fn classic_search_row_holds_the_view_picker_and_filter_with_no_empty_band() {
    let rt = runtime(classic_state(), 1280.0, 800.0);
    let elements = rt.elements();
    let field = elements.iter().find(|e| e.key.as_deref() == Some("classic-query-field")).expect("search field").rect;
    let query = elements.iter().find(|e| e.key.as_deref() == Some("sidebar-query")).expect("query input").rect;
    let view = elements.iter().find(|e| e.key.as_deref() == Some("view-menu")).expect("view picker").rect;
    let filter = elements.iter().find(|e| e.key.as_deref() == Some("filter")).expect("filter button").rect;
    assert!(inside(view, field), "view picker sits in the search field: {view:?} in {field:?}");
    assert!(inside(filter, field), "filter sits in the search field: {filter:?} in {field:?}");
    assert!(query[0] >= field[0] && query[0] + query[2] <= view[0] + 0.6, "query input stays between the icon and the view picker: {query:?} view {view:?}");
    let heading = elements.iter().find(|e| e.key.as_deref().is_some_and(|k| k.starts_with("head-") || k.starts_with("date-"))).expect("first section or date heading").rect;
    let band = heading[1] - (field[1] + field[3]);
    assert!(band <= 44.0, "no empty band between the search row and the first heading: {band} px (field bottom {}, heading top {})", field[1] + field[3], heading[1]);
    assert!(band >= 0.0, "the first heading follows the field: {band}");
}

#[test]
fn classic_row_menu_select_sessions_enters_selection_mode() {
    let mut rt = runtime(classic_state(), 1280.0, 800.0);
    let row_index = crate::session_nav::items(&rt.state).into_iter().find_map(|item| match item {
        crate::session_nav::ListItem::Session(index) => Some(index),
        _ => None,
    }).expect("a session row in view");
    rt.update(|s, _| s.nav.row_menu = Some(row_index));
    rt.frame(0.0);
    rt.frame(0.0);
    rt.click_by_role("menuitem", "Select sessions");
    rt.frame(0.0);
    assert!(rt.state.nav.selecting, "selecting mode is on");
    assert_eq!(rt.state.nav.selection.len(), 1, "the row was selected");
}
