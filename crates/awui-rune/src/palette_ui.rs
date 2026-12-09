//! The command palette (Ctrl+K; `CommandPalette.tsx`, `.palette` in `banners-dialogs.css`): one search box over one
//! list of the app's actions, under a dimmed window. A 600 px card on `--card` with a strong hairline and the float
//! shadow, 96 px from the top; the search is 16 px in a 12 x 14 field; a row is 40 px (a 16 px kind glyph, the label,
//! its quiet detail, the shortcut as keycaps), the keyboard's row washed, the last rows fading into the card's edge.
//!
//! It arrives by fading and rising a few pixels on the spring and leaves quickly. The search keeps focus the whole time
//! (Up/Down move the row, Enter runs it, Escape closes), so a pointer is never required.

use rune::{Color, El, ScrollSpec, TextEdit, TextStyle, Transition, col, el, row, text};
use rune_kit::TextInput;

use crate::icons::Glyph;
use crate::theme::{self, Theme};
use crate::ui::{icon, icons};
use crate::State;

/// What a row does when it runs.
#[derive(Clone, Copy)]
pub enum Act {
    NewChat,
    ToggleContext,
    Stop,
    Review,
    Usage,
    GitHub,
    Terminal,
    Settings,
    Shortcuts,
    Find,
    Rename,
    /// One prompt run by several agents, each in its own worktree.
    Compare,
    Races,
    Compact,
    /// Flip between the light and dark scheme.
    Scheme,
    /// Not wired to a pane yet: the row exists so the list reads as the web's, and running it only closes the palette.
    Nothing,
}

/// One command: its id, label, glyph, the second line, the shortcut's keys, and the section it sits in.
pub struct Item {
    pub label: &'static str,
    pub glyph: Glyph,
    pub detail: &'static str,
    pub keys: &'static [&'static str],
    pub section: &'static str,
    pub act: Act,
}

/// The three sections are the list's spine (`the chat`, `its work`, `the app`), as in the web.
pub const ITEMS: &[Item] = &[
    Item { label: "New chat", glyph: icons::PLUS, detail: "Start a chat in this project", keys: &["Ctrl", "N"], section: "This chat", act: Act::NewChat },
    Item { label: "Stop", glyph: icons::STOP, detail: "Stop the running agent", keys: &["Esc"], section: "This chat", act: Act::Stop },
    Item { label: "Rename", glyph: icons::EDIT, detail: "Give it a new title", keys: &[], section: "This chat", act: Act::Rename },
    Item { label: "Compact", glyph: icons::QUEUE, detail: "Free context for a longer run", keys: &[], section: "This chat", act: Act::Compact },
    Item { label: "Find in chat", glyph: icons::SEARCH, detail: "Find text inside this chat", keys: &["Ctrl", "F"], section: "This chat", act: Act::Find },
    Item { label: "Review changes", glyph: icons::FILE, detail: "Inspect files changed in this chat", keys: &[], section: "Its work", act: Act::Review },
    Item { label: "Open a terminal", glyph: icons::TERMINAL, detail: "Open a terminal in this project", keys: &[], section: "Its work", act: Act::Terminal },
    Item { label: "Pull request", glyph: icons::FORK, detail: "Inspect or create a pull request", keys: &[], section: "Its work", act: Act::GitHub },
    Item { label: "Compare agents", glyph: icons::SWAP, detail: "Compare isolated agent runs", keys: &[], section: "Its work", act: Act::Compare },
    Item { label: "Races", glyph: icons::FLASK, detail: "Review comparisons, pick a winner, clean up", keys: &[], section: "Its work", act: Act::Races },
    Item { label: "Active work", glyph: icons::SIDEBAR, detail: "Fold or open the context panel", keys: &[], section: "The app", act: Act::ToggleContext },
    Item { label: "Usage", glyph: icons::GAUGE, detail: "Inspect context and model usage", keys: &[], section: "The app", act: Act::Usage },
    Item { label: "Settings", glyph: icons::SETTINGS, detail: "Edit server and device settings", keys: &["Ctrl", ","], section: "The app", act: Act::Settings },
    Item { label: "Shortcuts", glyph: icons::MENU, detail: "Show every keyboard shortcut", keys: &["Ctrl", "/"], section: "The app", act: Act::Shortcuts },
    Item { label: "Themes", glyph: icons::PALETTE, detail: "Switch between the light and dark scheme", keys: &[], section: "The app", act: Act::Scheme },
];

/// The items a query keeps, best first, by the web's own ranking (`palette.ts`, ported: label start, word start, label
/// contains, detail, then every word anywhere), keeping `ITEMS` order within a rank. Empty keeps them all in their
/// sections' order. Returns indices into `ITEMS`; each item's id for the ranker is its index.
/// Session results stay beside the commands in the same one-line search field.
pub fn session_matches(s: &State) -> Vec<usize> {
    let query = s.palette.text.trim().to_lowercase();
    if query.is_empty() { return Vec::new(); }
    s.rows.iter().enumerate().filter(|(_, row)| format!("{} {} {}", row.title, row.subtitle, row.harness).to_lowercase().contains(&query)).take(12).map(|(index, _)| index).collect()
}

pub fn len(s: &State) -> usize { matches(&s.palette.text).len() + session_matches(s).len() }

pub fn matches(query: &str) -> Vec<usize> {
    let items = ITEMS
        .iter()
        .enumerate()
        .map(|(i, it)| awui_view::palette::PaletteItem { id: i.to_string(), section: it.section.into(), label: it.label.into(), hint: Some(it.detail.into()), ..Default::default() })
        .collect::<Vec<_>>();
    awui_view::palette::rank_items(&items, query, ITEMS.len()).into_iter().filter_map(|item| item.id.parse().ok()).collect()
}

/// Run the row at `index` of the current matches, then close.
fn choice(s: &State, position: usize) -> Option<Result<usize, usize>> {
    let commands = matches(&s.palette.text);
    if position < commands.len() { Some(Ok(commands[position])) } else { session_matches(s).get(position - commands.len()).copied().map(Err) }
}

pub fn run(s: &mut State, index: usize) {
    let Some(choice) = choice(s, index) else { return };
    let Err(row) = choice else { run_command(s, index); return };
    if let Some(row) = s.rows.get(row).map(|row| row.id.clone()) {
        if let Some(index) = s.rows.iter().position(|candidate| candidate.id == row) { s.open_row(index); }
    }
    close(s);
}

fn run_command(s: &mut State, index: usize) {
    let found = matches(&s.palette.text);
    if let Some(&i) = found.get(index.min(found.len().saturating_sub(1))) {
        match ITEMS[i].act {
            Act::NewChat => s.show_start(),
            Act::ToggleContext => s.ctx_open = !s.ctx_open,
            Act::Stop => s.stop_run(),
            Act::Review => s.open_review(),
            Act::Usage => s.open_usage(),
            Act::GitHub => s.open_github(),
            Act::Terminal => s.open_terminal(),
            Act::Settings => s.open_settings(),
            Act::Shortcuts => crate::shortcuts_ui::open(s),
            Act::Find => crate::find_ui::open(s),
            Act::Rename => crate::rename_ui::open(s),
            Act::Compare => s.open_compare(),
            Act::Races => s.open_race(None),
            Act::Compact => s.compact_chat(),
            Act::Scheme => {
                let light = !s.settings.light;
                s.settings.light = light;
                s.set_scheme(light);
            }
            Act::Nothing => {}
        }
    }
    close(s);
}

/// Open with an empty search and the first row chosen.
pub fn open(s: &mut State) {
    s.palette = TextEdit::new("");
    s.palette.focused = true;
    // One caret at a time: the composer gives its focus up while the palette is over it, and takes it back on close.
    s.draft.focused = false;
    s.palette_sel = 0;
    s.palette_open = true;
}

pub fn close(s: &mut State) {
    s.palette_open = false;
    s.draft.focused = true;
}

/// Up/Down while the palette is open (Enter is the field's own submit). Returns whether the key was used.
pub fn key(s: &mut State, key: &rune::Key) -> bool {
    let count = len(s);
    match key {
        rune::Key::Down if count > 0 => s.palette_sel = (s.palette_sel + 1) % count,
        rune::Key::Up if count > 0 => s.palette_sel = (s.palette_sel + count - 1) % count,
        _ => return false,
    }
    true
}

pub(crate) fn keycap(label: &str, t: &Theme) -> El {
    // `kbd`: 20 px min, a strong hairline with a 2 px floor, a whisper of fill, 11 / 16 medium.
    row()
        .key(format!("key-{label}"))
        .min_w(20.0)
        .h(20.0)
        .px(5.0)
        .radius(4.0)
        .center()
        .fill(t.text.alpha(0.04))
        .border(1.0, t.hairline_strong())
        .child(text(label.to_string()).font(TextStyle::new(11.0, 500.0).lh(16.0)).color(t.muted))
}

fn option(s: &State, pos: usize, i: usize, chosen: bool) -> El {
    let t = &s.theme;
    let it = &ITEMS[i];
    let mut keys = row().gap(3.0).center_y();
    for k in it.keys {
        keys = keys.child(keycap(k, t));
    }
    let mut r = row()
        .key(format!("option-{}", it.label))
        .w_full()
        .h(40.0)
        .px(10.0)
        .gap(10.0)
        .radius(8.0)
        .center_y()
        .role("option")
        .label(it.label)
        .focusable(false)
        .hover(t.hover())
        .on_press(move |s: &mut State| run(s, pos))
        .child(icon("g", it.glyph, 16.0, if chosen { t.text_2 } else { t.muted }))
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .gap(8.0)
                .center_y()
                .child(text(it.label).font(TextStyle::new(14.0, 400.0).lh(20.0)).color(t.text).truncate())
                .child(text(it.detail).font(TextStyle::new(12.0, 400.0).lh(16.0)).color(t.muted).truncate()),
        )
        .child(keys);
    if chosen {
        r = r.fill(t.active());
    }
    r
}

fn section_head(label: &str, t: &Theme, first: bool) -> El {
    row().key(format!("head-{label}")).w_full().px(8.0).pt(if first { 4.0 } else { 10.0 }).pb(4.0).child(text(label.to_string()).font(TextStyle::new(11.0, 500.0).lh(14.0)).color(t.muted))
}

/// The whole overlay: the dim, and the card centred 96 px down.
pub fn palette(s: &State, window: (f32, f32)) -> El {
    let t = &s.theme;
    let found = matches(&s.palette.text);
    let sel = s.palette_sel.min((found.len() + len(s)).saturating_sub(1));

    let field = TextInput::new(&s.palette)
        .label("Search commands")
        .plain()
        .width(None)
        .placeholder("Search actions, sessions, models…")
        .on_edit(|s: &mut State| &mut s.palette)
        // Up and Down walk the list instead of moving the caret in a one-line field.
        .on_key(|s: &mut State, k: &rune::KeyEvent, _tx: &mut rune::Tx| key(s, &k.key))
        .on_submit(|s: &mut State, _tx: &mut rune::Tx| {
            let sel = s.palette_sel;
            run(s, sel)
        })
        .build(&s.kit)
        .key("palette-input");
    let search = row()
        .key("palette-search")
        .w_full()
        .px(14.0)
        .py(12.0)
        .gap(10.0)
        .center_y()
        .child(icon("g", icons::SEARCH, 16.0, t.muted))
        .child(el().grow(1.0).child(field));

    let mut list = col().key("palette-list").w_full().px(6.0).pb(28.0).max_h(440.0).scroll(ScrollSpec { stick_bottom: false });
    if len(s) == 0 {
        list = list.child(row().w_full().h(40.0).px(10.0).center_y().child(text("Nothing matches").font(TextStyle::new(13.0, 400.0).lh(18.0)).color(t.muted)));
    }
    let mut last: Option<&str> = None;
    for (pos, &i) in found.iter().enumerate() {
        let section = ITEMS[i].section;
        // A query ranks across sections, so the heads belong to the browse view alone.
        if s.palette.text.trim().is_empty() && last != Some(section) {
            list = list.child(section_head(section, t, last.is_none()));
            last = Some(section);
        }
        list = list.child(option(s, pos, i, pos == sel));
    }
    let sessions = session_matches(s);
    if !sessions.is_empty() {
        for (offset, row_index) in sessions.iter().copied().enumerate() {
            let position = found.len() + offset;
            let Some(entry) = s.rows.get(row_index) else { continue };
            list = list.child(row().key(format!("palette-session-{row_index}")).w_full().h(40.0).px(10.0).gap(10.0).radius(8.0).center_y().role("option").label(format!("{}, {}", entry.title, entry.subtitle)).a11y_selected(position == sel).focusable(false).fill(if position == sel { t.active() } else { t.card() }).hover(t.hover())
                .on_press(move |s: &mut State| crate::palette_ui::run(s, position))
                .child(icon("session", icons::CHAT, 16.0, t.muted))
                .child(text(entry.title.clone()).font(TextStyle::new(14.0, 400.0).lh(20.0)).color(t.text).truncate().grow(1.0))
                .child(text(entry.subtitle.clone()).font(TextStyle::new(12.0, 400.0).lh(16.0)).color(t.muted).truncate()));
        }
    }

    let card = col()
        .key("palette-card")
        .w(600.0)
        .max_h(560.0)
        .radius(12.0)
        .clip_rounded(12.0)
        .fill(t.card())
        .border(1.0, t.hairline_strong())
        .shadow(16.0, 40.0, Color::p3(0.0, 0.0, 0.0).alpha(0.45))
        .on_escape(|s: &mut State, _tx: &mut rune::Tx| close(s))
        .transition(Transition::opacity().combined(Transition::offset(0.0, 6.0)))
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .child(search)
        .child(el().w_full().h(1.0).fill(t.hairline()))
        .child(list);

    col()
        .key("palette-scrim")
        .absolute(0.0, 0.0)
        .w(window.0)
        .h(window.1)
        .pt(96.0)
        .items_center()
        .fill(Color::p3(0.0, 0.0, 0.0).alpha(0.30))
        .on_press(|s: &mut State| close(s))
        .child(card)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_query_keeps_every_item_in_order() {
        assert_eq!(matches("  "), (0..ITEMS.len()).collect::<Vec<_>>());
    }

    #[test]
    fn a_label_that_starts_with_the_query_outranks_a_detail_that_contains_it() {
        // "terminal" opens the Terminal row (label starts with it) before any row whose detail mentions it.
        let found = matches("open a");
        assert_eq!(ITEMS[found[0]].label, "Open a terminal");
        let found = matches("usage");
        assert_eq!(ITEMS[found[0]].label, "Usage");
    }

    #[test]
    fn nothing_matches_gives_an_empty_list() {
        assert!(matches("zzzz-no-such-thing").is_empty());
    }
}
