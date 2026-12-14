//! The classic sidebar's inline title search and active quick-filter chip.
//! It uses the browser's own `GroupOptions.query`, never the cross-chat Browse sheet.
use rune::{El, col, row, text};
use rune_kit::TextInput;
use crate::{State, session_nav, theme};
use crate::ui::{icon, icons};

pub fn search(s: &State) -> El {
    let t = &s.theme;
    let input = TextInput::new(&s.nav.query).label("Search sessions").plain().width(None).placeholder(if crate::sidebar_ui::sidebar_width(s, rune::memo::layout_with("root", |r| r[2]).unwrap_or(1280.0)) < 260.0 { "Search" } else { "Search sessions" })
        .on_edit(|s: &mut State| { session_nav::edit_query(s); &mut s.nav.query })
        .on_key(|s: &mut State, key: &rune::KeyEvent, _tx: &mut rune::Tx| {
            if key.key != rune::Key::Escape && key.key != rune::Key::Enter { return false; }
            if key.key == rune::Key::Enter {
                if s.nav.query.text.trim().chars().count() >= 2 { session_nav::search_everywhere(s); }
                return true;
            }
            if key.key != rune::Key::Escape { return false; }
            if !s.nav.query.text.is_empty() { session_nav::set_query(s, String::new()); }
            else if let Some(filter) = s.nav.quick { session_nav::toggle_quick(s, filter); }
            s.nav.query.focused = false;
            true
        }).build(&s.kit).key("sidebar-query");
    col().key("classic-search").w_full().gap(4.0)
        .child(row().key("classic-query-field").w_full().h(36.0).pl(10.0).gap(8.0).radius(10.0).center_y().fill(t.hover())
            .child(icon("classic-query-glyph", icons::SEARCH, 14.0, t.muted)).child(input))
        .children(active_filter(s))
}

fn active_filter(s: &State) -> Vec<El> {
    let Some(filter) = s.nav.quick else { return Vec::new() };
    let name = format!("Clear {} filter", awui_view::sidebar_filter::quick_label(filter));
    vec![row().key("classic-active-filter").h(24.0).ml(4.0).px(10.0).gap(5.0).radius(8.0).center_y().role("button").label(name.clone()).focusable(true)
        .fill(s.theme.accent.alpha(0.12)).hover(s.theme.active()).motion(theme::SPRING).on_press(move |s: &mut State| { session_nav::toggle_quick(s, filter); })
        .child(text(awui_view::sidebar_filter::quick_label(filter)).font(theme::small()).color(s.theme.accent))
        .child(icon("classic-filter-clear", icons::X, 12.0, s.theme.accent))]
}

/// Recent / Projects / Team lives beside the inline query, not inside the Filters dialog.
pub fn view_menu(s: &State) -> El {
    let t = &s.theme;
    let mut menu = crate::menus_ui::popup(t, "classic-view-menu", "view-menu", 180.0)
        .role("menu").label("Sidebar view").focus_group()
        .on_escape(|s: &mut State, _tx| s.nav.view_menu = false);
    for view in session_nav::views(s) {
        let current = s.nav.view == view;
        menu = menu.child(crate::menus_ui::item(t, format!("classic-view-{}", view.as_str()), match view {
            awui_view::sidebar_view::SidebarView::Recent => "Recent",
            awui_view::sidebar_view::SidebarView::Projects => "Projects",
            awui_view::sidebar_view::SidebarView::Team => "Team",
        }, "", current, move |s: &mut State| session_nav::choose_view(s, view)));
    }
    rune_kit::popover::anchored(&s.kit, menu, "view-menu", rune_kit::Placement::BottomStart, 4.0)
}

/// Search failure names itself without replacing the local narrowing with a modal.
pub fn empty(s: &State) -> El {
    col().key("classic-empty").w_full().px(12.0).py(8.0)
        .child(text("No matching sessions").font(theme::small()).color(s.theme.text_2).wrap())
}
