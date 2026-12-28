//! The shortcut sheet (`ShortcutSheet.tsx`, `shortcuts.css`): every key this window answers, grouped, drawn as
//! keycaps, with a box that narrows the list. The table is `awui-view::shortcuts` (the web's whole table, ported):
//! the sheet draws every row it carries, filtered and balanced into two columns by that module's own rules, so a
//! row here is never a hand-kept copy that can drift from the keys the clients share.
//! Opened by `?` outside a text box, Ctrl+/ anywhere, or the palette's Shortcuts row; Escape or the scrim closes it.

use rune::{Color, El, ScrollSpec, TextEdit, TextStyle, col, el, row, text};
use rune_kit::TextInput;
use awui_view::shortcuts::{Shortcut, ShortcutGroup};

use crate::palette_ui::keycap;
use crate::theme::{self, Theme};
use crate::ui::{hairline, icon, icon_button, icons};
use crate::State;

const RUNE_SHORTCUTS: &[ShortcutGroup] = &[ShortcutGroup {
    title: "Rune",
    items: &[
        Shortcut { id: "zoom-in", keys: &["Mod++", "Mod+="], label: "Zoom in" },
        Shortcut { id: "zoom-out", keys: &["Mod+-"], label: "Zoom out" },
        Shortcut { id: "zoom-reset", keys: &["Mod+0"], label: "Actual size" },
        Shortcut { id: "performance-hud", keys: &[crate::performance::KEY], label: "Toggle the Performance HUD" },
    ],
}];

fn groups(query: &str) -> Vec<awui_view::shortcuts::ShortcutGroupView> {
    let mut groups = awui_view::shortcuts::filter_shortcuts(query, mac());
    groups.extend(awui_view::shortcuts::filter_shortcut_groups(RUNE_SHORTCUTS, query, mac()));
    groups
}

/// Whether this build targets a Mac, for the keycap glyphs (`keyCaps` in `shortcuts.ts`).
fn mac() -> bool {
    cfg!(target_os = "macos")
}

/// Open with an empty filter and the composer giving its focus up (the web's autoFocus box).
pub fn open(s: &mut State) {
    s.shortcuts_query = TextEdit::new("");
    s.shortcuts_query.focused = true;
    s.draft.focused = false;
    s.shortcuts_open = true;
}

/// Close and hand the composer its focus back (the palette's close does the same).
pub fn close(s: &mut State) {
    s.shortcuts_open = false;
    s.draft.focused = true;
}

/// One combo as keycaps (each re-keyed unique: the same key appears in many rows).
fn combo(t: &Theme, id: &str, combo_idx: usize, combo_text: &str) -> El {
    let mut r = row().key(format!("keys-combo-{id}-{combo_idx}")).gap(3.0).center_y();
    for (j, cap) in awui_view::shortcuts::key_caps(combo_text, mac()).iter().enumerate() {
        r = r.child(keycap(cap, t).key(format!("keys-cap-{id}-{combo_idx}-{j}")));
    }
    r
}

/// One shortcut row: its label, then every way to press it joined by "or" (`ShortcutSheet.tsx`'s `Group` row).
fn entry(t: &Theme, item: &awui_view::shortcuts::ShortcutView, last: bool) -> El {
    let mut caps = row().key(format!("keys-row-caps-{}", item.id)).gap(4.0).center_y();
    for (i, combo_text) in item.keys.iter().enumerate() {
        if i > 0 {
            caps = caps.child(text("or").key(format!("keys-or-{}-{i}", item.id)).font(TextStyle::new(11.0, 400.0).lh(16.0)).color(t.muted));
        }
        caps = caps.child(combo(t, &item.id, i, combo_text));
    }
    // One text, wrapping as the web's `dt` does: a long label takes a second line whole rather than losing its
    // tail to an ellipsis, and the keycaps never wrap away. The hairline rides in flow under the content, so a
    // two-line label keeps its rule at its own foot.
    let content = row()
        .key(format!("keys-row-content-{}", item.id))
        .w_full()
        .px(2.0)
        .py(6.0)
        .gap(12.0)
        .center_y()
        .child(text(item.label.clone()).key(format!("keys-label-{}", item.id)).font(theme::small()).color(t.text_2).wrap().grow(1.0).min_w(0.0))
        .child(caps);
    let mut r = col().key(format!("keys-row-{}", item.id)).w_full().child(content);
    if !last {
        r = r.child(el().key(format!("keys-row-rule-{}", item.id)).w_full().h(1.0).fill(t.hairline()));
    }
    r
}

/// One group: an accent dot and its uppercase title (`keys-group h3`), then its rows.
fn group(t: &Theme, g: &awui_view::shortcuts::ShortcutGroupView) -> El {
    let mut rows = col().key(format!("keys-group-rows-{}", g.title)).w_full();
    for (i, item) in g.items.iter().enumerate() {
        rows = rows.child(entry(t, item, i + 1 == g.items.len()));
    }
    col()
        .key(format!("keys-group-{}", g.title))
        .w_full()
        .pt(10.0)
        .pb(6.0)
        .child(
            row()
                .key(format!("keys-group-head-{}", g.title))
                .gap(8.0)
                .center_y()
                .pb(4.0)
                .child(el().key(format!("keys-group-dot-{}", g.title)).size(6.0, 6.0).radius(3.0).fill(t.accent))
                .child(text(g.title.to_uppercase()).font(TextStyle::new(12.0, 600.0).lh(16.0)).color(t.muted)),
        )
        .child(rows)
}

/// The overlay: the dim, and the room over it.
pub fn dialog(s: &State, window: (f32, f32)) -> El {
    let t = &s.theme;
    // The web's `.keys-dialog`: min(860px, 100vw - 32px).
    let w = (window.0 - 32.0).clamp(280.0, 860.0);
    let groups = groups(&s.shortcuts_query.text);
    // Two stacks of groups side by side where there is room (the web's auto-fit minmax(300px, 1fr) grid with a
    // 28 px gap), one under the other on a phone.
    let two_columns = w - 36.0 >= 628.0;
    let mut stacks = row().key("keys-groups-row").w_full().gap(28.0).items_start();
    if groups.is_empty() {
        stacks = stacks.child(
            row()
                .key("keys-empty")
                .w_full()
                .py(20.0)
                .center()
                .child(text(format!("No shortcut matches \u{201c}{}\u{201d}", s.shortcuts_query.text.trim())).font(theme::small()).color(t.muted)),
        );
    } else if two_columns {
        let (left, right) = awui_view::shortcuts::balance_columns(&groups);
        let mut col_l = col().key("keys-col-left").grow(1.0).min_w(0.0);
        for g in &left {
            col_l = col_l.child(group(t, g));
        }
        stacks = stacks.child(col_l);
        if !right.is_empty() {
            let mut col_r = col().key("keys-col-right").grow(1.0).min_w(0.0);
            for g in &right {
                col_r = col_r.child(group(t, g));
            }
            stacks = stacks.child(col_r);
        }
    } else {
        let mut col_one = col().key("keys-col-left").grow(1.0).min_w(0.0);
        for g in &groups {
            col_one = col_one.child(group(t, g));
        }
        stacks = stacks.child(col_one);
    }
    let field = TextInput::new(&s.shortcuts_query)
        .label("Filter shortcuts")
        .plain()
        .width(None)
        .placeholder("Filter: send, tab, find\u{2026}")
        .on_edit(|s: &mut State| &mut s.shortcuts_query)
        // Escape closes the sheet at once, rather than first clearing the box (the web's input onKeyDown).
        .on_key(|s: &mut State, k: &rune::KeyEvent, _tx: &mut rune::Tx| {
            if k.key == rune::Key::Escape {
                close(s);
                true
            } else {
                false
            }
        })
        .build(&s.kit)
        .key("keys-filter");
    let search = row()
        .key("keys-search")
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(8.0)
        .center_y()
        .radius(8.0)
        .fill(t.bg)
        .border(1.0, t.hairline())
        .child(icon("keys-search-icon", icons::SEARCH, 15.0, t.muted))
        .child(el().grow(1.0).min_w(0.0).child(field));
    let foot = col()
        .key("keys-foot-wrap")
        .w_full()
        .child(el().key("keys-foot-rule").w_full().h(1.0).fill(t.hairline()))
        .child(
            row()
                .key("keys-foot")
                .w_full()
                .gap(5.0)
                .center_y()
                .wrap()
                .pt(10.0)
                .child(text("Press").font(TextStyle::new(12.0, 400.0).lh(16.0)).color(t.muted))
                .child(keycap("?", t).key("keys-foot-q"))
                .child(text("outside a text box, or").font(TextStyle::new(12.0, 400.0).lh(16.0)).color(t.muted))
                .child(combo(t, "foot", 0, "Mod+/"))
                .child(text("anywhere.").font(TextStyle::new(12.0, 400.0).lh(16.0)).color(t.muted)),
        );
    let body = col()
        .key("keys-body")
        .w_full()
        .px(18.0)
        .pt(16.0)
        .pb(18.0)
        .child(search)
        .child(
            col()
                .key("keys-groups")
                .w_full()
                .mt(6.0)
                .max_h((window.1 * 0.62).min(600.0))
                .scroll(ScrollSpec { stick_bottom: false })
                .child(stacks),
        )
        .child(foot);
    let room = col()
        .key("shortcuts-room")
        .w(w)
        .radius(14.0)
        .clip_rounded(14.0)
        .fill(t.card())
        .border(1.0, t.hairline())
        .shadow(2.0, 6.0, t.shadow_near()).shadow(16.0, 40.0, t.shadow_far())
        .on_press(|_s: &mut State| {})
        .on_escape(|s: &mut State, _tx: &mut rune::Tx| close(s))
        .transition(theme::dialog())
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .child(
            row()
                .key("shortcuts-head")
                .w_full()
                .h(56.0)
                .px(20.0)
                .center_y()
                .child(text("Keyboard shortcuts").font(theme::title()).color(t.text))
                .child(el().grow(1.0))
                .child(icon_button("shortcuts-close", icons::X, "Close shortcuts", t.muted, t).on_press(|s: &mut State| close(s))),
        )
        .child(hairline(t))
        .child(body);
    let scrim = col()
        .key("shortcuts-scrim")
        .absolute(0.0, 0.0)
        .w(window.0)
        .h(window.1)
        .center()
        .on_press(|s: &mut State| close(s))
        .child(room);
    crate::dialog::modal(scrim, "shortcuts", window, Color::p3(0.0, 0.0, 0.0).alpha(0.40))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Runtime, TextEdit};

    fn runtime_at(width: f32, height: f32) -> Runtime<State> {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        s.sidebar_pref = Some(true);
        s.player.no_stream = true;
        open(&mut s);
        let mut rt = Runtime::new(s, crate::view, (width, height), rune::Env::new(true, 1.0));
        rt.poll = Some(crate::poll);
        for _ in 0..6 {
            rt.frame(0.0);
        }
        rt
    }

    fn texts(rt: &Runtime<State>) -> Vec<String> {
        rt.elements().iter().filter_map(|e| e.text.clone()).collect()
    }

    /// The sheet's own row labels only: the chat behind the dim carries texts of its own.
    fn labels(rt: &Runtime<State>) -> Vec<String> {
        rt.elements().iter().filter(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.starts_with("keys-label-"))).filter_map(|e| e.text.clone()).collect()
    }

    #[test]
    fn every_row_of_the_shared_table_is_drawn_by_its_label() {
        let rt = runtime_at(1280.0, 900.0);
        let drawn = texts(&rt);
        for group in awui_view::shortcuts::SHORTCUTS.iter().chain(RUNE_SHORTCUTS) {
            assert!(drawn.iter().any(|text| *text == group.title.to_uppercase()), "the {} head draws", group.title);
            for item in group.items {
                assert!(drawn.iter().any(|text| text == item.label), "the row {:?} draws", item.label);
            }
        }
    }

    #[test]
    fn the_filter_narrows_by_label_and_by_key() {
        let mut rt = runtime_at(1280.0, 900.0);
        rt.update(|s, _tx| s.shortcuts_query = TextEdit::new("stash"));
        for _ in 0..30 { rt.frame(1.0 / 60.0); }
        let drawn = labels(&rt);
        assert!(drawn.iter().any(|text| text == "Stash the draft for later"), "the label match stands");
        assert!(!drawn.iter().any(|text| text == "New chat"), "the rest fall away");
        assert!(!drawn.iter().any(|text| text == "Send (while the agent works: steer)"));
        rt.update(|s, _tx| s.shortcuts_query = TextEdit::new("ctrl+shift+f"));
        for _ in 0..30 { rt.frame(1.0 / 60.0); }
        let drawn = labels(&rt);
        assert!(drawn.iter().any(|text| text == "Search in project"), "the key match stands: {drawn:?}");
        assert!(!drawn.iter().any(|text| text == "Stash the draft for later"));
        rt.update(|s, _tx| s.shortcuts_query = TextEdit::new("zzz-no-match"));
        for _ in 0..30 { rt.frame(1.0 / 60.0); }
        assert!(texts(&rt).iter().any(|text| text.contains("No shortcut matches")), "the empty state speaks");
    }

    #[test]
    fn typing_in_the_filter_narrows_the_sheet() {
        let mut rt = runtime_at(1280.0, 900.0);
        for ch in "stash".chars() {
            rt.key(rune::KeyEvent { key: rune::Key::Text(ch.to_string()), mods: rune::Mods::default() });
            rt.frame(0.0);
        }
        assert_eq!(rt.state.shortcuts_query.text, "stash");
        let drawn = labels(&rt);
        assert!(drawn.iter().any(|text| text == "Stash the draft for later"));
        assert!(!drawn.iter().any(|text| text == "New chat"));
    }

    #[test]
    fn two_columns_share_their_left_edges_and_keycaps_one_height() {
        let rt = runtime_at(1280.0, 900.0);
        let els = rt.elements();
        let rect = |key: &str| els.iter().find(|e| e.key.as_deref() == Some(key)).map(|e| e.rect).expect(key);
        let room = rect("shortcuts-room");
        let left_col = rect("keys-col-left");
        let right_col = rect("keys-col-right");
        // The body insets its rows 18 px (the web's dialog-body) plus the row's own 2 px.
        assert_eq!(rect("keys-label-palette")[0] - room[0], 20.0, "first label inset");
        let first_group = awui_view::shortcuts::SHORTCUTS[0].items[0].label;
        let _ = first_group;
        // Both columns start their labels on the same inset from their own column edge.
        let left_label = rect("keys-label-palette")[0] - left_col[0];
        let right_first = awui_view::shortcuts::balance_columns(&groups("")).1[0]
            .items[0]
            .id
            .clone();
        let right_label = rect(&format!("keys-label-{right_first}"))[0] - right_col[0];
        assert_eq!(left_label, right_label, "the columns' labels share their inset");
        assert_eq!(left_label, 2.0, "the row's own padding is the inset inside its column");
        // Every keycap one height, and every row the same height (no blank bands).
        let caps: Vec<[f32; 4]> = els.iter().filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("keys-cap-"))).map(|e| e.rect).collect();
        assert!(!caps.is_empty());
        assert!(caps.iter().all(|r| r[3] == 20.0), "keycap heights: {:?}", caps.iter().map(|r| r[3]).collect::<Vec<_>>());
        let rows: Vec<[f32; 4]> = els.iter().filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("keys-row-") && !k.contains("caps") && !k.contains("content") && !k.contains("rule"))).map(|e| e.rect).collect();
        assert_eq!(rows.len(), groups("").iter().map(|g| g.items.len()).sum::<usize>());
        // One-line rows share one height; a label that wraps (the web's `dt` wraps too) stands taller whole.
        assert!(rows.iter().all(|r| r[3] >= 32.0), "row heights: {:?}", rows.iter().map(|r| r[3]).collect::<Vec<_>>());
        // The labels are one text apiece, and none is cut: wrapping keeps every word.
        assert!(els.iter().filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("keys-label-"))).all(|e| !e.text_cut), "a label lost its tail to truncation");
        assert_eq!(els.iter().filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("keys-label-"))).count(), rows.len());
    }

    #[test]
    fn the_phone_sheet_is_one_column_inside_the_window() {
        let rt = runtime_at(390.0, 800.0);
        let els = rt.elements();
        let rect = |key: &str| els.iter().find(|e| e.key.as_deref() == Some(key)).map(|e| e.rect).expect(key);
        let room = rect("shortcuts-room");
        assert!(room[0] >= 0.0 && room[0] + room[2] <= 390.0, "the room fits the phone: {room:?}");
        assert!(els.iter().all(|e| e.key.as_deref() != Some("keys-col-right")), "one column on a phone");
        assert!(els.iter().any(|e| e.key.as_deref() == Some("keys-col-left")));
    }
}
