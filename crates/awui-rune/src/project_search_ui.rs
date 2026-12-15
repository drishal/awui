//! Search this project (Ctrl+Shift+F): the server's bounded fixed-string `git grep`, not a
//! local walk. A query never becomes a shell option or a regular expression. Matches group by
//! file and draw a window at a time (the web's `ProjectSearch.tsx`); Enter puts the line in the
//! message as `@path:line`, Alt+Enter or the file's name opens it in the viewer.
use std::rc::Rc;

use rune::{Color, El, Span, col, el, row, text};
use rune_kit::{Button, ButtonVariant, TextInput};
use crate::{State, session_nav, theme};

pub fn open(s: &mut State) { session_nav::open(s, session_nav::Scope::Project); }

fn plural(n: usize, word: &str) -> String { format!("{n} {word}{}", if n == 1 { "" } else { "s" }) }

/// The status line, worded as the web's: error, the two-character minimum, searching or stale,
/// no matches, else the count of matches and the files holding them.
fn status(s: &State) -> String {
    if let Some(error) = &s.nav.error {
        return error.clone();
    }
    let query = s.nav.text.text.trim();
    if query.chars().count() < 2 {
        return "Type two characters or more. Enter puts the line into your message as @path:line; Alt+Enter opens it.".into();
    }
    if s.nav.busy || session_nav::project_stale(s) {
        return "Searching…".into();
    }
    if s.nav.matches.is_empty() {
        return "No matches".into();
    }
    let files = s.nav.matches.iter().map(|found| found.path.as_str()).collect::<std::collections::HashSet<_>>().len();
    format!("{}{} {} in {}", s.nav.matches.len(), if s.nav.truncated { "+" } else { "" }, if s.nav.matches.len() == 1 { "match" } else { "matches" }, plural(files, "file"))
}

/// One match line with each occurrence of the query marked (the web's `<mark>`: warn wash, text ink).
fn match_text(t: &theme::Theme, found: &awui_api::ProjectSearchMatch, query: &str) -> El {
    let spans: Vec<Span> = awui_view::find::find_byte_ranges(&found.text, query)
        .into_iter()
        .map(|range| Span::new(range.start, range.end).bg(t.warn.alpha(0.35), 1.0).color(t.text))
        .collect();
    let base = text(found.text.clone()).font(theme::mono_small_plain()).color(t.text_2).truncate();
    if spans.is_empty() {
        return base;
    }
    El::rich_shared(found.text.clone(), Rc::from(spans)).font(theme::mono_small_plain()).color(t.text_2).truncate()
}

pub fn dialog(s: &State, window: (f32, f32)) -> El {
    let t = &s.theme;
    // The accessor stays pure (the kit reads it on every key and frame); the query-change
    // side effects ride on_change, as the Go to file field does.
    let field = TextInput::new(&s.nav.text).label("Search in project").plain().width(None).placeholder("Search in project")
        .on_edit(|s: &mut State| &mut s.nav.text)
        .on_change(|s: &mut State, _tx: &mut rune::Tx| session_nav::edit(s))
        .on_key(|s: &mut State, key: &rune::KeyEvent, tx: &mut rune::Tx| session_nav::key(s, key, tx))
        .on_submit(|s: &mut State, _tx| session_nav::select(s, false)).build(&s.kit).key("project-search-input");
    let visible = session_nav::project_visible(s);
    let query = s.nav.answered_query.clone();
    let mut body = col().key("project-search-body").w_full().px(12.0).gap(8.0)
        .child(row().gap(12.0).center_y().child(el().grow(1.0).min_w(0.0).child(field)).child(Button::new(if s.nav.case_sensitive { "Case sensitive" } else { "Ignore case" }).variant(ButtonVariant::Outline).control_size(rune_kit::ControlSize::Small).on_press(|s: &mut State| { s.nav.case_sensitive = !s.nav.case_sensitive; session_nav::edit(s); s.nav.text.focused = true; }).build(&s.kit).key("project-search-case")))
        .child(text(status(s)).key("project-search-status").font(theme::small()).color(if s.nav.error.is_some() { t.danger } else { t.muted }).wrap())
        .child(el().w_full().h(1.0).fill(t.hairline()));
    let mut results = col().key("project-search-results").role("listbox").label("Matches").w_full().opacity(if session_nav::project_stale(s) { 0.55 } else { 1.0 });
    let mut group_index = 0usize;
    for (index, found) in s.nav.matches.iter().take(visible).enumerate() {
        if index == 0 || s.nav.matches[index - 1].path != found.path {
            let first = index;
            let path = found.path.clone();
            results = results.child(row().key(format!("project-group-{group_index}")).w_full().px(4.0).pt(6.0).pb(3.0)
                .child(row().role("button").label(path.clone()).help(format!("Open {path}")).focusable(true).on_press(move |s: &mut State| session_nav::open_match(s, first))
                    .child(text(path.clone()).font(rune::TextStyle::new(12.5, 600.0).lh(18.0).mono()).color(t.text).truncate())));
            group_index += 1;
        }
        let selected = index == s.nav.selected;
        results = results.child(row().key(format!("project-match-{index}")).w_full().px(6.0).py(3.0).gap(10.0).center_y().radius(8.0)
            .role("option").label(format!("{}, line {}, {}", found.path, found.line, found.text)).focusable(true).a11y_selected(selected)
            .fill(if selected { t.hover() } else { Color::TRANSPARENT }).hover(t.hover())
            .on_hover_change(move |s: &mut State, inside: bool, _tx: &mut rune::Tx| { if inside { s.nav.selected = index; } })
            .on_press(move |s: &mut State| { s.nav.selected = index; session_nav::select(s, false); })
            .child(text(found.line.to_string()).font(theme::mono_small_plain()).color(t.muted).w(42.0).align(rune::Align::End))
            .child(el().grow(1.0).min_w(0.0).child(match_text(t, found, &query))));
    }
    if s.nav.shown < s.nav.matches.len() {
        let more = (s.nav.matches.len() - s.nav.shown).min(session_nav::SEARCH_WINDOW);
        results = results.child(row().w_full().center().pt(8.0).child(Button::new(format!("Show {more} more")).variant(ButtonVariant::Ghost).control_size(rune_kit::ControlSize::Small).on_press(|s: &mut State| session_nav::project_show_more(s)).build(&s.kit).key("project-search-more")));
    }
    body = body.child(results)
        .child(text("↑ ↓ move · Enter mention · Alt+Enter open · Escape close").font(theme::label()).color(t.muted));
    crate::dialog::shell(s, "project-search", "Search in project", 780.0, window, session_nav::close, body)
}

/// The project-search scene: a grouped answer with a file header, marked matches and the window's edge.
pub(crate) fn scene(s: &mut State) {
    s.load_fixture("showcase");
    open(s);
    s.nav.text = rune::TextEdit::new("theme");
    s.nav.text.focused = true;
    s.nav.answered_query = "theme".into();
    s.nav.sent_query = "theme".into();
    let mut matches = Vec::new();
    for line in [12, 40, 87] {
        matches.push(awui_api::ProjectSearchMatch { path: "src/theme.rs".into(), line, text: format!("fn theme_{line}() {{ paint_the_theme(); }}") });
    }
    for line in [3, 19] {
        matches.push(awui_api::ProjectSearchMatch { path: "docs/theme-guide.md".into(), line, text: format!("The theme guide's line {line} on themes.") });
    }
    for n in 0..90 {
        matches.push(awui_api::ProjectSearchMatch { path: "src/many.rs".into(), line: 100 + n, text: format!("theme filler {n}") });
    }
    s.nav.matches = matches;
    s.nav.selected = 1;
}
