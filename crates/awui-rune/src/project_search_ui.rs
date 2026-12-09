//! Search this project (Ctrl+Shift+F): the server's bounded fixed-string `git grep`, not a
//! local walk. A query never becomes a shell option or a regular expression.
use rune::{El, col, el, row, text};
use rune_kit::{Button, ButtonVariant, TextInput};
use crate::{State, session_nav, theme};
use crate::ui::icons;

pub fn open(s: &mut State) { session_nav::open(s, session_nav::Scope::Project); }

pub fn dialog(s: &State, window: (f32, f32)) -> El {
    let t = &s.theme;
    let field = TextInput::new(&s.nav.text).label("Search in project").plain().width(None).placeholder("Search in project")
        .on_edit(|s: &mut State| { session_nav::edit(s); &mut s.nav.text }).on_key(|s: &mut State, key: &rune::KeyEvent, tx: &mut rune::Tx| session_nav::key(s, key, tx))
        .on_submit(|s: &mut State, _tx| session_nav::select(s, false)).build(&s.kit).key("project-search-input");
    let status = if let Some(error) = &s.nav.error { error.clone() } else if s.nav.text.text.trim().is_empty() { "Search tracked and untracked files with a fixed string.".into() } else if s.nav.busy { "Searching…".into() } else { format!("{} matches{}", s.nav.matches.len(), if s.nav.truncated { " · first results only" } else { "" }) };
    let mut body = col().w_full().gap(8.0)
        .child(row().gap(8.0).center_y().child(field).child(Button::new(if s.nav.case_sensitive { "Case sensitive" } else { "Ignore case" }).variant(ButtonVariant::Outline).control_size(rune_kit::ControlSize::Small).on_press(|s: &mut State| { s.nav.case_sensitive = !s.nav.case_sensitive; session_nav::edit(s); s.nav.text.focused = true; }).build(&s.kit).key("project-search-case")))
        .child(text(status).font(theme::small()).color(if s.nav.error.is_some() { t.danger } else { t.muted }).wrap())
        .child(el().w_full().h(1.0).fill(t.hairline()));
    for (index, found) in s.nav.matches.iter().enumerate() {
        body = body.child(row().key(format!("project-match-{index}")).w_full().h(52.0).radius(8.0).px(12.0).gap(9.0).center_y().role("option").label(format!("{}, line {}, {}", found.path, found.line, found.text)).focusable(true).a11y_selected(index == s.nav.selected).fill(if index == s.nav.selected { t.active() } else { t.card() }).hover(t.hover()).on_press(move |s: &mut State| { s.nav.selected = index; session_nav::select(s, false); })
            .child(crate::ui::icon("file", icons::FILE, 16.0, t.muted))
            .child(col().grow(1.0).min_w(0.0).gap(3.0).child(text(format!("{}:{}", found.path, found.line)).font(theme::small()).color(t.text).truncate()).child(text(found.text.clone()).font(theme::mono()).color(t.muted).truncate())));
    }
    body = body.child(text("↑ ↓ move · Enter open in the file viewer · Escape close").font(theme::label()).color(t.muted));
    crate::dialog::shell(s, "project-search", "Search in project", 640.0, window, session_nav::close, body)
}
