//! The start screen's leftovers that the web drew and the Rune start screen still lacked
//! (`HarnessMark.tsx`, `StartScreen.tsx`'s attach button, the model menu's Favorites order):
//! the harness mark's no-mark glyph and base-harness resolution, the attach button's disabled
//! and phone faces, and drag-to-reorder for favourite models. The drag reuses the header/tab
//! drag geometry language (`header_tools.rs`): a 5 px lift, the lifted row following the
//! pointer at once, passed rows stepping aside on the spring, and the drop committing through
//! the same `modelPrefs` settings save the web's favourite star uses. Reduced motion turns
//! the glide off through the same curves (`theme::SPRING_CURVE` is still under reduced motion).

use std::sync::Arc;

use rune::{Anim, Color, Drag, El, Phase, Shape, el};
use crate::{State, theme, ui::{icon_button, icons}};
use crate::theme::Theme;

/// The web's fallback glyph for a harness with no mark (`HarnessMark.tsx`'s SVG, viewBox 24x18):
/// the built-in glyph a custom/ACP agent wears, in the harness's own ink.
const FALLBACK_PATH: &str = "m7.7 15.2-5-8.7A1.6 1.6 0 0 1 4.1 4h2.7a1.6 1.6 0 0 1 1.4.8l2.1 3.5 2.1-3.5a1.6 1.6 0 0 1 1.4-.8h2.7a1.6 1.6 0 0 1 1.4 2.5l-5 8.7a1.6 1.6 0 0 1-2.8 0L8.8 12 7.7 13.8a1.6 1.6 0 0 1 0 1.4Z";

/// A harness's mark as the web draws it (`HarnessMark`): the built-in's PNG mask tinted with the
/// harness hue, an instance wearing its base harness's mark (`base_id`, else the `claude-work`
/// prefix rule), and a harness with no mark wearing the web's fallback glyph in the same ink
/// rather than an initial letter. The tile is `size` square (16 on the chip, 17 in the menu).
pub fn harness_mark_el(harness: &awui_client::HarnessStatus, size: f32, ink: Color, key: &str) -> El {
    let base = harness.base_id.as_deref().unwrap_or(&harness.id);
    match crate::harness_mark::mark(base) {
        Some(pixels) => el().key(key.to_string()).size(size, size).pixels_fit(&pixels, rune::SurfaceFit::Fit).pixels_tint(ink),
        None => fallback_mark_el(size, ink, key),
    }
}

/// The fallback glyph alone, for a surface with no harness record to read a mark from.
pub fn fallback_mark_el(size: f32, ink: Color, key: &str) -> El {
    let glyph = Shape::new().view_box(24.0, 18.0).fill_svg(FALLBACK_PATH, ink);
    el().key(format!("{key}-fallback")).size(size, size).center()
        .child(el().key(format!("{key}-glyph")).size(size, size * 18.0 / 24.0).shape(glyph))
}

/// The start bar's Attach-images button (`StartScreen.tsx`'s `composer-attach`): the same file
/// picker the chat composer opens, disabled while a first send is in flight or the per-message
/// image cap is reached (the web disables it; a dimmed-but-live button only errors after the
/// fact). At phone width (the web's 600 px rule) it is the "+" glyph at a 44 px touch target.
pub fn attach_button(s: &State) -> El {
    let t = &s.theme;
    let card_w = rune::memo::layout_with("composer-card", |r| r[2]).unwrap_or(960.0);
    let phone = card_w <= 600.0;
    let at_cap = s.composer.images.len() >= crate::composer_send::MAX_IMAGES;
    let disabled = at_cap || s.start.busy;
    let glyph = if phone { icons::PLUS } else { icons::IMAGE };
    let button = icon_button("start-attach", glyph, "Attach images", t.muted, t)
        .opacity(if disabled { 0.45 } else { 1.0 })
        .disabled(disabled)
        .on_press(|_s: &mut State, tx: &mut rune::Tx| crate::composer_images::pick_images(tx));
    // The web's phone bar pulls the attach button 4px into its card gutter (6px on desktop) so
    // targets keep the chips' common 6px pitch (composer.css margin-left: -6px / -4px).
    if phone { button.size(44.0, 44.0).ml(-4.0) } else { button.size(32.0, 32.0).ml(-6.0) }
}

// ------------------------------------------------------------------ favourite-model reorder

/// How far the pointer travels before a favourite row lifts (the header/tab drags' 5 px).
const LIFT_PX: f32 = 5.0;

/// A favourite-row drag in the model menu (`picker_ui::model_row`'s Favorites section): the
/// favourites key order when the drag began, the dragged row's index in it, the clamped travel,
/// the slot it would drop into, and each favourite row's (top, height) box at build time.
#[derive(Clone, Debug)]
pub struct FavDrag {
    pub favorites: Vec<String>,
    pub from: usize,
    pub dy: f32,
    pub to: usize,
    pub active: bool,
    pub rects: Vec<(f32, f32)>,
}

/// Move the favourite at `from` to `to` in the saved order. Out-of-range moves change nothing.
pub fn moved_favorites(favorites: &[String], from: usize, to: usize) -> Vec<String> {
    let mut next = favorites.to_vec();
    if from >= next.len() || to >= next.len() || from == to { return next; }
    let key = next.remove(from);
    next.insert(to, key);
    next
}

/// The slot a dragged favourite would drop into: the row whose centre the dragged row's centre
/// is nearest (the travel clamp already keeps the dragged centre inside the first/last centres,
/// so at either end the nearest slot is that end slot).
fn slot_for(rects: &[(f32, f32)], from: usize, dy: f32) -> usize {
    let (top, height) = rects[from];
    let dragged = top + dy + height / 2.0;
    let mut best = from;
    let mut best_dist = f32::INFINITY;
    for (i, (t, h)) in rects.iter().enumerate() {
        let dist = (t + h / 2.0 - dragged).abs();
        if dist < best_dist { best = i; best_dist = dist; }
    }
    best
}

/// The vertical shift for favourite row `i` while a drag is live: the lifted row follows the
/// pointer, the rows it has passed step aside by its height into the vacated slot.
fn shift_for(drag: &FavDrag, index: usize) -> f32 {
    if index == drag.from { return drag.dy; }
    let height = drag.rects.get(drag.from).map_or(0.0, |r| r.1);
    if drag.from < drag.to && index > drag.from && index <= drag.to { -height }
    else if drag.to < drag.from && index >= drag.to && index < drag.from { height }
    else { 0.0 }
}

/// The favourite rows' layout boxes, read while the menu builds (the header drag's reads): each
/// row's `(top, height)` from its flat-list element key. A row not yet laid out reads 0x38.
pub fn fav_rects(flat_indices: &[usize]) -> Vec<(f32, f32)> {
    flat_indices.iter().map(|index| {
        rune::memo::layout_with(&format!("model-opt-{index}"), |r| (r[1], r[3]))
            .unwrap_or((0.0, 38.0))
    }).collect()
}

/// The saved favourites order for the open picker's harness, tail keys included.
fn saved_favorites(s: &State) -> Vec<String> {
    let Some(picker) = &s.picker else { return vec![] };
    let source = match picker.host {
        crate::picker_ui::PickerHost::Chat => crate::picker_ui::chat_source(s),
        crate::picker_ui::PickerHost::Start => crate::picker_ui::start_source(s),
    };
    source.prefs.map_or_else(Vec::new, |p| p.favorites)
}

/// The full order a shown-favourites move saves: the moved shown keys first, then any saved
/// favourite the harness no longer lists, in its saved order, so a reorder never drops one.
fn full_order(s: &State, shown_moved: Vec<String>, shown: &[String]) -> Vec<String> {
    let tail: Vec<String> = saved_favorites(s).into_iter().filter(|k| !shown.contains(k) && !shown_moved.contains(k)).collect();
    shown_moved.into_iter().chain(tail).collect()
}

/// Commit a favourite-order move through the model picker's own prefs save (the web's
/// `saveModelPrefs` route): the new order replaces `favorites`, nothing else changes.
pub fn commit_favorite_order(s: &mut State, favorites: &[String], from: usize, to: usize) {
    if from == to { return; }
    let moved = moved_favorites(favorites, from, to);
    if moved == favorites { return; }
    let order = full_order(s, moved, favorites);
    // A pointer drop makes the keyboard cursor stale; the next Alt+Up/Down falls back to the
    // hovered/active row.
    if let Some(picker) = &mut s.picker { picker.fav_cursor = None; }
    crate::picker_ui::save_pref(s, crate::picker_ui::PrefEdit::Favorites(order), "");
}

/// Alt+Up/Down on the model menu's active favourite row moves it one slot (the keyboard path
/// for the drag, like the header tools' Alt+Shift+arrows): commits through the same save and
/// keeps the active row on the moved favourite. Refuses while comparing or searching, where
/// the flat order is not the saved favourites order.
pub fn fav_keyboard(s: &mut State, ev: &rune::KeyEvent) -> bool {
    if !ev.mods.alt || ev.mods.ctrl || ev.mods.cmd { return false; }
    let step: i32 = match ev.key {
        rune::Key::Up => -1,
        rune::Key::Down => 1,
        _ => return false,
    };
    let Some(picker) = &s.picker else { return false };
    if picker.comparing || !picker.query.text.trim().is_empty() || !matches!(picker.filter.as_str(), "all" | "favorites") { return false; }
    // The editor may have reset `active` on the caret move this key also caused; the cursor
    // the keyboard/hover last placed (fav_cursor) is the row the person means.
    let active = picker.fav_cursor.unwrap_or(picker.active);
    let source = match picker.host {
        crate::picker_ui::PickerHost::Chat => crate::picker_ui::chat_source(s),
        crate::picker_ui::PickerHost::Start => crate::picker_ui::start_source(s),
    };
    let (sections, _, _) = crate::picker_ui::sections(&source, "", false);
    let Some(fav_section) = sections.iter().find(|sec| sec.provider == "Favorites") else { return false };
    // With no query the Favorites section is first, so the flat active index is the favourite's.
    if active >= fav_section.models.len() { return false; }
    let favorites = fav_section.models.iter().map(|m| m.key.clone()).collect::<Vec<_>>();
    let to = active as i32 + step;
    if to < 0 || to as usize >= favorites.len() { return false; }
    // The saved order may name keys the harness no longer lists; the move carries that tail
    // unchanged so it never drops a saved favourite.
    let order = full_order(s, moved_favorites(&favorites, active, to as usize), &favorites);
    crate::picker_ui::save_pref(s, crate::picker_ui::PrefEdit::Favorites(order.clone()), "");
    if let Some(picker) = &mut s.picker { picker.active = to as usize; picker.fav_cursor = Some(to as usize); }
    true
}

/// Attach the favourite drag to one Favorites row: press-and-hold past 5 px lifts it (following
/// the pointer, card face and float shadow), passed rows step aside on the spring, and the drop
/// commits the new order. A short press is the row's own click (choosing the model), untouched.
pub fn attach_fav_drag(row: El, _t: &Theme, fav_index: usize, favorites: Arc<[String]>, rects: Arc<[(f32, f32)]>) -> El {
    let items = favorites.clone();
    let start_rects = rects.clone();
    row.on_drag(move |s: &mut State, d: &mut Drag, tx: &mut rune::Tx| match d.phase {
        Phase::Down => {
            if let Some(picker) = &mut s.picker {
                picker.fav_drag = Some(FavDrag { favorites: items.to_vec(), from: fav_index, dy: 0.0, to: fav_index, active: false, rects: start_rects.to_vec() });
            }
        }
        Phase::Move => {
            let Some(drag) = s.picker.as_mut().and_then(|p| p.fav_drag.as_mut()) else { return };
            if drag.from != fav_index || drag.favorites.as_slice() != items.as_ref() { return; }
            let (first_top, _) = drag.rects.first().copied().unwrap_or((0.0, 0.0));
            let (last_top, last_h) = drag.rects.last().copied().unwrap_or((0.0, 0.0));
            let (own_top, own_h) = drag.rects.get(fav_index).copied().unwrap_or((0.0, 0.0));
            let lo = first_top - own_top;
            let hi = (last_top + last_h) - (own_top + own_h);
            drag.dy = d.dy.clamp(lo, hi);
            if d.dy.abs() >= LIFT_PX { drag.active = true; }
            drag.to = slot_for(&drag.rects, drag.from, drag.dy);
            tx.animated();
        }
        Phase::Up => {
            let picker = s.picker.as_mut();
            let drag = picker.and_then(|p| p.fav_drag.take());
            let Some(drag) = drag else { return };
            if !drag.active { return; }
            if d.cancelled() || drag.from != fav_index || drag.favorites.as_slice() != items.as_ref() {
                tx.instant();
                return;
            }
            tx.animated();
            commit_favorite_order(s, &drag.favorites, drag.from, drag.to);
        }
    })
}

/// A favourite row's drag presentation while a drag is live: `Some((offset_y, lifted))` for row
/// `fav_index`, so `model_row` can lift/offset it and spring the step-aside on the same curve.
pub fn fav_row_pose(s: &State, fav_index: usize) -> Option<(f32, bool, Arc<[String]>)> {
    let drag = s.picker.as_ref().and_then(|p| p.fav_drag.as_ref())?;
    if !drag.active { return None; }
    // The pose applies only while the drag's own order is still the shown one.
    Some((shift_for(drag, fav_index), fav_index == drag.from, Arc::from(drag.favorites.clone())))
}

/// Proof scene (`start-extras-menu`): the start screen with the harness menu open, the current
/// harness a custom agent with no built-in mark, so the chip and its row wear the fallback glyph.
pub fn scene_harness_menu(s: &mut State) {
    crate::start_ui::scene(s);
    let mut custom = crate::start_ui::fixture_harness();
    custom.id = "acp-thing".into();
    custom.display_name = "Thing".into();
    s.start.harnesses.push(custom);
    s.start.harness = "acp-thing".into();
    s.start.menu = Some("agent".into());
}

/// Proof scene (`start-extras-favourites`): the start model picker with three favourites, the
/// rows the drag reorders.
pub fn scene_favourites(s: &mut State) {
    crate::picker_ui::scene_model_picker(s);
    s.start.model_prefs.insert("pi".into(), awui_view::model_prefs::ModelPrefs {
        favorites: vec!["pi/deepseek-v4.1-flash".into(), "anthropic/claude-opus-4.6".into(), "opencode-go/gpt-5.5".into()],
        hidden: vec![], custom: vec![],
    });
    crate::picker_ui::close(s);
    s.start.model = Some("pi/deepseek-v4.1-flash".into());
    s.open_model_picker("");
}

/// Row styling helpers shared with `model_row`: the lifted row's offset motion follows the
/// pointer at once; every other order change glides on the spring (still under reduced motion).
pub fn offset_motion(lifted: bool) -> Anim { if lifted { Anim::INSTANT } else { theme::SPRING_CURVE.into() } }
