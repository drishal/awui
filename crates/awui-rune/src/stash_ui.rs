//! The composer's stash (`Composer.tsx`'s stash menu; pure budgeting in `awui-view::stash`):
//! park the half-written draft, take one back (what is here then goes in its place), drop one,
//! or save the draft as a saved prompt. Entries live in this device's prefs under the web's own
//! `stash` key; the newest twenty are kept and an entry's images stay inside the web's budget.
//! The menu is a `menu-list` above the Stash button, like the web's: Stash this draft (Alt+S),
//! Save the draft as a prompt…, then the entries newest first, each with its drop mark.

use rune::{El, TextStyle, col, el, row, text};

use awui_view::draft_chips::ImageRefRange;
use awui_view::images::{ImageMimeType, PendingImage};
use awui_view::stash::{StashDraft, StashEntry, StashedImage};

use crate::State;
use crate::composer_send::MAX_IMAGES;
use crate::icons::Glyph;
use crate::theme::{self, Theme};
use crate::ui::{icon, icons};

/// How many seconds the "Stashed" note stays (the web's 2.5 s timer).
pub const NOTE_SECS: f64 = 2.5;
/// Entries drawn in the menu at once; the stash keeps twenty, the menu does not grow past the window.
const SHOWN: usize = 10;

/// The stash as the device prefs hold it, newest first (the web reloads it from storage on open).
pub fn entries(s: &State) -> Vec<StashEntry> {
    s.prefs.stashed()
}

fn title(s: &State) -> String {
    s.session
        .as_ref()
        .and_then(|session| session.value.get("title").and_then(serde_json::Value::as_str))
        .filter(|title| !title.is_empty())
        .unwrap_or("New chat")
        .to_string()
}

fn to_stashed(images: &[PendingImage]) -> Vec<StashedImage> {
    images
        .iter()
        .map(|image| StashedImage {
            mime_type: image.mime_type.as_str().to_string(),
            data: image.data.clone(),
            width: image.width.map(|w| w as i64),
            height: image.height.map(|h| h as i64),
        })
        .collect()
}

fn to_pending(s: &mut State, images: &[StashedImage]) -> Vec<PendingImage> {
    let mut out = Vec::new();
    for image in images.iter().take(MAX_IMAGES) {
        let mime_type = match image.mime_type.as_str() {
            "image/png" => ImageMimeType::Png,
            "image/jpeg" | "image/jpg" => ImageMimeType::Jpeg,
            "image/gif" => ImageMimeType::Gif,
            "image/webp" => ImageMimeType::Webp,
            _ => continue,
        };
        out.push(PendingImage {
            id: s.composer.ids.take(),
            mime_type,
            data: image.data.clone(),
            width: image.width.map(|w| w as f64),
            height: image.height.map(|h| h as f64),
        });
    }
    out
}

fn current(s: &State) -> StashDraft {
    StashDraft { text: s.draft.text.clone(), images: to_stashed(&s.composer.images), from: title(s) }
}

/// Save the entries whole and read them back, as the web checks its storage write stuck.
fn persist(s: &mut State, next: &[StashEntry]) -> bool {
    s.prefs.set_stashed(next);
    awui_view::stash::save_stash(next, Some(s.prefs.stashed().len()))
}

/// Park this draft (the menu's first row, and Alt+S): the composer empties and the note says so,
/// counting any images the budget left out. A refused save keeps the draft where it is.
pub fn stash_now(s: &mut State) {
    let Some(next) = awui_view::stash::stash_draft(&entries(s), &current(s), crate::wall_ms() as i64, &mut s.composer.stash_counter) else {
        return;
    };
    if !persist(s, &next) {
        s.composer.error = Some("The browser's storage is full: the draft stays here".into());
        return;
    }
    let dropped = next.first().map_or(0, |entry| entry.dropped);
    let mut draft = rune::TextEdit::new("");
    draft.focused = true;
    s.draft = draft;
    s.composer.images.clear();
    s.composer.refs.clear();
    s.composer.stash_open = false;
    let note = if dropped > 0 {
        format!("Stashed; {dropped} image{} too big to keep", if dropped == 1 { " was" } else { "s were" })
    } else {
        "Stashed".to_string()
    };
    s.composer.stash_note = Some((note, s.now));
}

/// Park a prompt that could not be sent while something else is in its composer.
pub fn keep(s: &mut State, text: &str, images: &[PendingImage]) {
    let draft = StashDraft { text: text.to_string(), images: to_stashed(images), from: title(s) };
    if let Some(next) = awui_view::stash::stash_draft(&entries(s), &draft, crate::wall_ms() as i64, &mut s.composer.stash_counter) { persist(s, &next); }
}

/// Take an entry back into the composer: what is here is stashed in its place, as the web swaps.
pub fn take(s: &mut State, id: &str) {
    let taken = awui_view::stash::take_from_stash(&entries(s), id);
    let Some(entry) = taken.entry else { return };
    let swapped = awui_view::stash::stash_draft(&taken.entries, &current(s), crate::wall_ms() as i64, &mut s.composer.stash_counter).unwrap_or(taken.entries);
    persist(s, &swapped);
    let images = to_pending(s, &entry.images);
    let (text, refs) = refs_for(&entry.text, &images);
    let mut draft = rune::TextEdit::new(&text);
    draft.focused = true;
    draft.set_caret(text.len());
    s.draft = draft;
    s.composer.images = images;
    s.composer.refs = refs;
    s.composer.stash_open = false;
}

/// Rebuild the `[Image #N]` ranges a taken-back text carries, against the restored images in
/// token order, so the chips and the prose read agree (the web's normalize on the new images).
fn refs_for(text: &str, images: &[PendingImage]) -> (String, Vec<ImageRefRange>) {
    let mut ranges = Vec::new();
    for (n, (at, _)) in text.match_indices("[Image #").enumerate() {
        let Some(image) = images.get(n) else { break };
        let token_end = text[at..].find(']').map_or(text.len(), |end| at + end + 1);
        let token = &text[at..token_end];
        ranges.push(ImageRefRange {
            id: image.id as i64,
            start: awui_view::strings::utf16_len(&text[..at]) as i64,
            length: awui_view::strings::utf16_len(token) as i64,
        });
    }
    let scope = awui_view::image_tags::normalize_image_tags(text, &ranges);
    (scope.text, scope.refs)
}

/// Drop one stashed entry; the menu stays up, as the web's does.
pub fn drop_entry(s: &mut State, id: &str) {
    let taken = awui_view::stash::take_from_stash(&entries(s), id);
    persist(s, &taken.entries);
}

/// Open the saved-prompts manager holding this draft, as the web's second menu row does.
pub fn save_as_prompt(s: &mut State) {
    s.composer.stash_open = false;
    crate::prompt_ui::open(s, Some(s.draft.text.clone()));
}

/// Toggle the menu from the Stash button: opening closes the composer's other popovers.
pub fn toggle(s: &mut State) {
    if s.composer.stash_open {
        s.composer.stash_open = false;
    } else {
        s.close_pops();
        s.composer.stash_open = true;
    }
}

/// The Stash button: the stash glyph in the bar's 28 px icon buttons, with the kept count as a
/// badge over its corner while anything is parked (the web's `.stash-count`).
pub fn button(s: &State) -> El {
    let t = &s.theme;
    let count = entries(s).len();
    let label = if count > 0 { format!("Stash ({count} kept)") } else { "Stash".to_string() };
    let btn = el()
        .key("stash-btn")
        .role("button")
        .label(label)
        .expanded(s.composer.stash_open)
        .focusable(true)
        .size(32.0, 32.0)
        .radius(16.0)
        .hover(t.hover())
        .press_scale(theme::PILL_PRESS)
        .press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
        .center()
        .on_press(|s: &mut State| toggle(s))
        .child(icon("glyph", icons::STASH, 16.0, t.muted));
    let mut wrap = el()
        .key("stash")
        .size(32.0, 32.0)
        .center()
        .child(crate::ripple::on(btn, "stash-btn", 16.0, t.text, 0.14));
    if count > 0 {
        wrap = wrap.child(
            el()
                .key("stash-count")
                .absolute(17.0, 1.0)
                .min_w(14.0)
                .h(14.0)
                .px(3.0)
                .radius(7.0)
                .fill(t.accent)
                .center()
                .child(text(count.to_string()).font(TextStyle::new(11.0, 700.0).lh(14.0)).color(t.accent_fg)),
        );
    }
    wrap
}

/// One menu-list row with a leading glyph, a quiet right-aligned note, and a disabled face while
/// the action cannot run (the web's disabled menuitem).
fn action_row(t: &Theme, key: &str, glyph: Glyph, label: &str, note: &str, enabled: bool, on_press: impl Fn(&mut State) + 'static) -> El {
    let mut r = row()
        .key(key.to_string())
        .role("menuitem")
        .label(label.to_string())
        .focusable(enabled)
        .w_full()
        .h(36.0)
        .px(10.0)
        .gap(8.0)
        .radius(8.0)
        .center_y()
        .child(icon("glyph", glyph, 14.0, t.muted))
        .child(text(label.to_string()).font(theme::body_medium_13()).color(if enabled { t.text } else { t.muted }).truncate().min_w(0.0).shrink());
    if enabled {
        r = r.hover(t.hover()).on_press(on_press);
    }
    if !note.is_empty() {
        r = r.child(el().grow(1.0)).child(text(note.to_string()).font(theme::label()).color(t.muted));
    }
    crate::ripple::row(r, key, 8.0, t.text, 0.16)
}

fn first_line(text: &str) -> String {
    awui_view::strings::trim_js(text).split('\n').next().unwrap_or("").to_string()
}

/// The stash menu over its button, pushed onto the overlay layer while it is open.
pub fn menu(s: &State, layer: &mut Vec<El>) {
    if !s.composer.stash_open {
        return;
    }
    let t = &s.theme;
    let all = entries(s);
    let nothing_to_stash = awui_view::strings::trim_js(&s.draft.text).is_empty() && s.composer.images.is_empty();
    let empty = awui_view::strings::trim_js(&s.draft.text).is_empty();
    let mut m = crate::menus_ui::menu_up(crate::menus_ui::popup(t, "stash-menu", "stash", 340.0)).role("menu").label("Stash");
    m = m.child(action_row(t, "stash-this-draft", icons::STASH, "Stash this draft", "Alt+S", !nothing_to_stash, |s: &mut State| stash_now(s)));
    m = m.child(action_row(t, "stash-as-prompt", icons::PLAN, "Save the draft as a prompt\u{2026}", "", !empty, |s: &mut State| save_as_prompt(s)));
    if all.is_empty() {
        m = m.child(
            row()
                .key("stash-empty")
                .w_full()
                .h(30.0)
                .px(10.0)
                .center_y()
                .child(text("Nothing stashed").font(theme::small()).color(t.muted)),
        );
    }
    for entry in all.iter().take(SHOWN) {
        let shown = {
            let line = first_line(&entry.text);
            if !line.is_empty() { line } else { format!("{} image{}", entry.images.len(), if entry.images.len() == 1 { "" } else { "s" }) }
        };
        let meta = if entry.images.is_empty() {
            entry.from.clone()
        } else {
            format!("{} \u{b7} {} image{}", entry.from, entry.images.len(), if entry.images.len() == 1 { "" } else { "s" })
        };
        let take_id = entry.id.clone();
        let take_btn = col()
            .key(format!("stash-take-{}", entry.id))
            .role("menuitem")
            .label(shown.clone())
            .focusable(true)
            .grow(1.0)
            .min_w(0.0)
            .min_h(36.0)
            .px(10.0)
            .py(5.0)
            .gap(1.0)
            .radius(8.0)
            .hover(t.hover())
            .on_press(move |s: &mut State| take(s, &take_id))
            .child(text(shown).font(theme::body_medium_13()).color(t.text).truncate().min_w(0.0))
            .child(text(meta).font(TextStyle::new(11.0, 400.0).lh(15.0)).color(t.muted).truncate().min_w(0.0));
        let key = format!("stash-take-{}", entry.id);
        let take_btn = crate::ripple::row(take_btn, &key, 8.0, t.text, 0.16);
        let drop_id = entry.id.clone();
        let drop_label = format!("Drop stashed \u{201c}{}\u{201d}", awui_view::strings::trim_js(&entry.text).chars().take(40).collect::<String>());
        let drop_btn = el()
            .key(format!("stash-drop-{}", entry.id))
            .role("button")
            .label(drop_label)
            .focusable(true)
            .size(26.0, 26.0)
            .radius(7.0)
            .hover(t.hover())
            .center()
            .on_press(move |s: &mut State| drop_entry(s, &drop_id))
            .child(icon("glyph", icons::X, 11.0, t.muted));
        let key = format!("stash-drop-{}", entry.id);
        let drop_btn = crate::ripple::on(drop_btn, &key, 7.0, t.text, 0.14);
        m = m.child(
            row()
                .key(format!("stash-entry-{}", entry.id))
                .w_full()
                .gap(2.0)
                .center_y()
                .child(take_btn)
                .child(drop_btn),
        );
    }
    // The anchored overlay sizes to its first rows and clips the rest (measured on the live
    // tree: a 106px menu over 178px of rows), so the menu carries its rows' height whole:
    // 6px padding top and bottom, a 2px gap between rows, 36px actions, 44px entries
    // (two text lines in 5px padding), 30px for the empty and more rows.
    let entry_rows = all.len().min(SHOWN);
    let mut rows_h = 36.0 + 36.0 + 44.0 * entry_rows as f32;
    let mut row_count = 2 + entry_rows;
    if all.is_empty() {
        rows_h += 30.0;
        row_count += 1;
    }
    if all.len() > SHOWN {
        rows_h += 30.0;
        row_count += 1;
    }
    m = m.h(12.0 + rows_h + 2.0 * (row_count - 1) as f32);
    if all.len() > SHOWN {
        m = m.child(
            row()
                .key("stash-more")
                .w_full()
                .h(30.0)
                .px(10.0)
                .center_y()
                .child(text(format!("{} more stashed", all.len() - SHOWN)).font(theme::small()).color(t.muted)),
        );
    }
    layer.push(m);
}

/// The "Stashed" note under the field, while it is fresh (the web's `.composer-note` for the stash).
pub fn note_line(s: &State) -> Option<El> {
    let (note, at) = s.composer.stash_note.as_ref()?;
    if s.now - at >= NOTE_SECS {
        return None;
    }
    Some(text(note.clone()).key("stash-note").font(theme::label()).color(s.theme.muted).wrap())
}

/// A still of the open menu over a draft, for the parity pictures.
pub fn scene(s: &mut State) {
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
    s.draft = rune::TextEdit::new("Half-written review of the rail alignment");
    s.draft.focused = true;
    seed(s);
    s.composer.stash_open = true;
}

/// A still of the note the web shows just after stashing.
pub fn scene_note(s: &mut State) {
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
    seed(s);
    s.composer.stash_note = Some(("Stashed".to_string(), 0.0));
}

fn seed(s: &mut State) {
    // A still must not write the device's own prefs file.
    s.prefs = crate::prefs::Prefs::memory();
    s.prefs.set_stashed(&[
        StashEntry {
            id: "s1".into(),
            text: "Ask about the flaky token test\nit failed twice on CI".into(),
            images: vec![StashedImage { mime_type: "image/png".into(), data: "AAAA".into(), width: Some(640), height: Some(480) }],
            dropped: 0,
            from: "live".into(),
            at: 1_700_000_000_000,
        },
        StashEntry {
            id: "s2".into(),
            text: "Release notes draft for the next tag".into(),
            images: Vec::new(),
            dropped: 0,
            from: "New chat".into(),
            at: 1_699_000_000_000,
        },
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use awui_view::images::ImageMimeType;

    fn state_with_session() -> State {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "chat-1", serde_json::json!({
            "chatId": "chat-1", "harnessId": "fake", "status": "idle", "title": "live",
            "items": [], "pending": [], "capabilities": {}, "config": {},
            "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
        })));
        s
    }

    fn image(data: &str) -> PendingImage {
        PendingImage { id: 3.0, mime_type: ImageMimeType::Png, data: data.into(), width: Some(10.0), height: Some(20.0) }
    }

    #[test]
    fn stashing_parks_the_draft_with_its_images_and_clears_the_composer() {
        let mut s = state_with_session();
        s.draft = rune::TextEdit::new("half-written");
        s.composer.images = vec![image("AAAA")];
        stash_now(&mut s);
        let parked = s.prefs.stashed();
        assert_eq!(parked.len(), 1);
        assert_eq!(parked[0].text, "half-written");
        assert_eq!(parked[0].from, "live");
        assert_eq!(parked[0].images[0].width, Some(10));
        assert!(s.draft.text.is_empty() && s.composer.images.is_empty(), "the composer empties once parked");
        assert_eq!(s.composer.stash_note.as_ref().map(|(note, _)| note.as_str()), Some("Stashed"));
    }

    #[test]
    fn stashing_an_empty_draft_is_a_no_op() {
        let mut s = state_with_session();
        stash_now(&mut s);
        assert!(s.prefs.stashed().is_empty());
        assert!(s.composer.stash_note.is_none());
    }

    #[test]
    fn taking_an_entry_swaps_the_current_draft_into_the_stash() {
        let mut s = state_with_session();
        seed(&mut s);
        s.draft = rune::TextEdit::new("[Image #1] look at this");
        s.draft.focused = true;
        take(&mut s, "s1");
        assert_eq!(s.draft.text, "Ask about the flaky token test\nit failed twice on CI");
        assert_eq!(s.composer.images.len(), 1);
        assert_eq!(s.composer.images[0].data, "AAAA");
        let left = s.prefs.stashed();
        assert_eq!(left.len(), 2, "the taken entry leaves and the swapped draft takes its place: {left:?}");
        assert_eq!(left[0].text, "[Image #1] look at this");
        assert_eq!(left[1].id, "s2");
        assert!(!s.composer.stash_open);
    }

    #[test]
    fn taking_restores_image_token_refs_against_the_new_images() {
        let mut s = state_with_session();
        s.prefs.set_stashed(&[StashEntry {
            id: "s9".into(),
            text: "before [Image #1] after".into(),
            images: vec![StashedImage { mime_type: "image/png".into(), data: "BBBB".into(), width: None, height: None }],
            dropped: 0,
            from: "live".into(),
            at: 1,
        }]);
        take(&mut s, "s9");
        assert_eq!(s.composer.refs.len(), 1);
        assert_eq!(s.composer.refs[0].id as i64, s.composer.images[0].id as i64);
        assert_eq!(crate::composer_send::image_only_text(&s.draft.text, &s.composer.refs), "before  after");
    }

    #[test]
    fn dropping_removes_only_that_entry() {
        let mut s = state_with_session();
        seed(&mut s);
        drop_entry(&mut s, "s1");
        assert_eq!(s.prefs.stashed().iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["s2"]);
    }

    #[test]
    fn save_as_prompt_opens_the_manager_holding_the_draft() {
        let mut s = state_with_session();
        s.draft = rune::TextEdit::new("Review {{file}}");
        s.composer.stash_open = true;
        save_as_prompt(&mut s);
        assert!(s.prompts.open);
        assert_eq!(s.prompts.editor.text, "Review {{file}}");
        assert!(!s.composer.stash_open);
    }

    #[test]
    fn the_menu_lists_entries_and_their_actions_through_the_runtime() {
        let mut s = state_with_session();
        s.player.no_stream = true;
        seed(&mut s);
        s.draft = rune::TextEdit::new("current work");
        s.composer.stash_open = true;
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        let labels: Vec<String> = rt.elements().iter().filter_map(|e| e.label.clone()).collect();
        assert!(labels.iter().any(|l| l == "Stash this draft"), "first row: {labels:?}");
        assert!(labels.iter().any(|l| l == "Save the draft as a prompt\u{2026}"));
        assert!(labels.iter().any(|l| l.starts_with("Ask about the flaky token test")), "entry take row: {labels:?}");
        assert!(labels.iter().any(|l| l.starts_with("Drop stashed \u{201c}Ask about")), "entry drop row");
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("stash-menu")));
        // Drop the first entry through its own button; the menu stays up and the other entry remains.
        rt.click("stash-drop-s1");
        rt.frame(0.0);
        assert_eq!(rt.state.prefs.stashed().len(), 1);
        assert_eq!(rt.state.prefs.stashed()[0].id, "s2");
        // Take the remaining entry: its text lands in the composer and the old draft is swapped in.
        rt.click("stash-take-s2");
        rt.frame(0.0);
        assert_eq!(rt.state.draft.text, "Release notes draft for the next tag");
        assert_eq!(rt.state.prefs.stashed()[0].text, "current work");
    }

    #[test]
    fn alt_s_parks_the_draft_from_the_keyboard() {
        let mut s = state_with_session();
        s.player.no_stream = true;
        s.draft = rune::TextEdit::new("park me");
        s.draft.focused = true;
        s.draft.set_caret(s.draft.text.len());
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        rt.key(rune::KeyEvent { key: rune::Key::Text("s".into()), mods: rune::Mods { alt: true, ..Default::default() } });
        rt.frame(0.0);
        assert!(rt.state.draft.text.is_empty(), "Alt+S stashed the draft: {:?}", rt.state.draft.text);
        assert_eq!(rt.state.prefs.stashed().len(), 1);
        assert_eq!(rt.state.prefs.stashed()[0].text, "park me");
    }

    #[test]
    fn the_button_names_the_kept_count() {
        let mut s = state_with_session();
        s.player.no_stream = true;
        seed(&mut s);
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("stash-btn") && e.label.as_deref() == Some("Stash (2 kept)")));
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("stash-count")), "the count badge draws");
    }
}
