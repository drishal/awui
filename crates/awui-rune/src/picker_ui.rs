//! The model and agent pickers as one core (`ModelPicker.tsx`, `AgentPicker.tsx`, `AgentOptions.tsx`):
//! a type-to-search model list with provider groups, favorites/recents/hidden/custom entries and a refresh,
//! and the primary-role listbox. The start screen and an open chat share this drawing and differ only in
//! what choosing commits: a pending start choice versus a `session.patch_config`.
//!
//! Pure shaping lives in `sections` (one tested function: prefs over the list, search ranking, the
//! Favorites/Recent/Hidden groups and the Add-a-model row); the elements here only draw that answer.
//! Geometry follows `model-picker.css`: a 440 px popover above the chip, 34 px rows with an 8 px radius,
//! a 12 px inset on the search and current lines, the agent list 420 px with its name over a description.

use awui_client::{AgentInfo, ModelInfo};
use awui_view::model_capabilities::capability_lines;
use awui_view::model_label::{level_title, ChipInput, ChipWords};
use awui_view::model_prefs::{self, CustomModel, ModelPrefs};
use awui_view::model_search::{compare_models, group_models};
use rune::{Align, Color, El, Side, TextEdit, TextStyle, col, el, row, text};
use rune_kit::TextInput;

use crate::icons::Glyph;

use crate::State;
use crate::theme::{self, Theme};
use crate::ui::{icon, icon_button, icons};

/// The web keeps eight recents per harness and shows five when nothing is typed.
pub const RECENT_SAVE: usize = 8;
const RECENT_SHOWN: usize = 5;

/// One group of rows: a provider, "Favorites", "Recent", the Hidden list, or the typed Add row.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub provider: String,
    pub label: String,
    pub models: Vec<ModelInfo>,
    pub hidden: bool,
    /// Recent groups print the full `provider/id` rather than the bare id.
    pub recent: bool,
}

/// Everything the model list needs from the open screen. The chat fills the default from its own config;
/// the start screen from the catalog it last read.
#[derive(Debug, Clone)]
pub struct ModelSource {
    pub harness: String,
    pub models: Vec<ModelInfo>,
    pub current: Option<String>,
    pub default_model: Option<String>,
    pub prefs: Option<ModelPrefs>,
    pub recents: Vec<String>,
}

/// The rows the popover draws, in their displayed order: Add (when the typed key is new), then with a
/// query the ranked provider groups, else Favorites, Recent, and the groups; Hidden last when asked for.
/// Returns the sections, the flat row order, and the hidden count the toggle names.
pub fn sections(source: &ModelSource, query: &str, show_hidden: bool) -> (Vec<Section>, Vec<ModelInfo>, usize) {
    let shaped = model_prefs::apply_model_prefs(&source.models, source.prefs.as_ref(), &[source.current.clone(), source.default_model.clone()]);
    let all = shaped.shown;
    let typed = query.trim();
    let add_key = (model_prefs::is_model_key(typed) && !source.models.iter().any(|m| m.key == typed) && !source.prefs.as_ref().is_some_and(|p| p.custom.iter().any(|c| c.key == typed))).then(|| typed.to_string());
    if let Some(key) = &add_key {
        let mut out = vec![Section { provider: "Add".into(), label: "Add a model".into(), models: vec![model_prefs::custom_model_info(&CustomModel { key: key.clone(), name: None })], hidden: false, recent: false }];
        let mut rest = groups(source, &all, query, show_hidden, &shaped.hidden);
        out.append(&mut rest);
        let flat = out.iter().flat_map(|s| s.models.iter().cloned()).collect();
        return (out, flat, shaped.hidden.len());
    }
    let out = groups(source, &all, query, show_hidden, &shaped.hidden);
    let flat = out.iter().flat_map(|s| s.models.iter().cloned()).collect();
    (out, flat, shaped.hidden.len())
}

/// The Favorites/Recent/provider/Hidden order (no Add row). Shared by both `sections` arms.
fn groups(source: &ModelSource, all: &[ModelInfo], query: &str, show_hidden: bool, hidden_models: &[ModelInfo]) -> Vec<Section> {
    let favorites = source.prefs.as_ref().map(|p| p.favorites.clone()).unwrap_or_default();
    let mut out: Vec<Section> = Vec::new();
    if query.trim().is_empty() {
        let favored: Vec<ModelInfo> = all.iter().filter(|m| m.favorite == Some(true)).cloned().collect();
        if !favored.is_empty() { out.push(Section { provider: "Favorites".into(), label: "Favorites".into(), models: favored, hidden: false, recent: true }); }
        let recent: Vec<ModelInfo> = source.recents.iter()
            .filter(|key| Some(key.as_str()) != source.current.as_deref() && !favorites.contains(*key))
            .filter_map(|key| all.iter().find(|m| &m.key == key).cloned())
            .take(RECENT_SHOWN)
            .collect();
        if !recent.is_empty() { out.push(Section { provider: "Recent".into(), label: "Recent".into(), models: recent, hidden: false, recent: true }); }
    }
    for group in group_models(all, query, source.current.as_deref()) {
        let label = group.models.first().and_then(|m| m.provider_name.clone()).unwrap_or_else(|| group.provider.clone());
        out.push(Section { provider: group.provider, label, models: group.models, hidden: false, recent: false });
    }
    if show_hidden {
        let hidden: Vec<ModelInfo> = group_models(hidden_models, query, None).into_iter().flat_map(|g| g.models).collect();
        if !hidden.is_empty() { out.push(Section { provider: "Hidden".into(), label: "Hidden".into(), models: hidden, hidden: true, recent: false }); }
    }
    out
}

/// The chip's label capped to one line, as the web's `shortName` caps 28 characters.
pub fn chip_label(words: &ChipWords, loading: bool) -> String {
    let label = if words.model.is_none() && loading { "Loading…".to_string() } else { words.label.clone() };
    if label.chars().count() > 28 { format!("{}…", label.chars().take(27).collect::<String>()) } else { label }
}

/// The model chip's words from a chat/start source pair, through the shared chip wording.
pub fn chip_words(models: &[ModelInfo], current: Option<&str>, default: Option<awui_client::DefaultModel>, thinking: Option<&str>, fallback: &str) -> ChipWords {
    awui_view::model_label::chip_words(&ChipInput {
        models: models.to_vec(),
        model: current.map(str::to_string),
        default_model: default.map(|d| awui_view::model_label::DefaultModel { model: d.model, thinking_level: d.thinking_level }),
        thinking_level: thinking.map(str::to_string),
        fallback: Some(fallback.into()),
        ..Default::default()
    })
}

/// One picker is open at a time on the composer: the model list or the primary-role list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickKind { Model, Agent }

/// Which surface open the picker: choosing commits a pending start choice or a chat's config patch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerHost { Chat, Start }

/// The open picker. The row a key moves to is `active` in the flat list; a pointer picks the same rows.
#[derive(Debug)]
pub struct PickerState {
    pub kind: PickKind,
    pub query: TextEdit,
    pub active: usize,
    pub comparing: bool,
    pub show_hidden: bool,
    pub refreshing: bool,
    pub prefs_error: Option<String>,
    pub host: PickerHost,
    /// Bumped on each refresh so a late reply never clears a newer refresh's spinner.
    pub refresh_seq: u64,
    /// A favourite-row drag in progress (start_extras_ui.rs), while the pointer travels.
    pub fav_drag: Option<crate::start_extras_ui::FavDrag>,
    /// The favourite row keyboard/hover last put the cursor on (start_extras_ui.rs): the search
    /// editor resets `active` on caret moves, so Alt+Up/Down reads this instead.
    pub fav_cursor: Option<usize>,
    /// The query text the last real text edit saw: a caret-only move (Alt+Up in the editor)
    /// fires `on_edit` with the same text and must not reset the active row.
    pub query_seen: String,
}

/// A background chat refresh's answer, joined with the seq it was started under.
#[derive(Debug)]
pub struct RefreshReply {
    pub seq: u64,
    pub result: Result<(), String>,
}

impl PickerState {
    pub fn new(kind: PickKind, host: PickerHost) -> PickerState {
        PickerState { kind, query: TextEdit::new(""), active: 0, comparing: false, show_hidden: false, refreshing: false, prefs_error: None, host, refresh_seq: 0, fav_drag: None, fav_cursor: None, query_seen: String::new() }
    }

    /// Arrow/Page keys inside the model search; Up/Down never move the one-line caret. Whether the key was used.
    pub fn key(&mut self, key: &rune::Key, rows: usize) -> bool {
        if rows == 0 { return false; }
        self.active = match key {
            rune::Key::Down => (self.active + 1).min(rows - 1),
            rune::Key::Up => self.active.saturating_sub(1),
            rune::Key::PageDown => (self.active + 8).min(rows - 1),
            rune::Key::PageUp => self.active.saturating_sub(8),
            _ => return false,
        };
        self.fav_cursor = Some(self.active);
        true
    }

    /// The agent list wraps and takes Home/End, exactly as `AgentOptions` does. `has_default` adds row 0.
    pub fn agent_key(&mut self, key: &rune::Key, agents: usize, has_default: bool) -> bool {
        let total = agents + usize::from(has_default);
        if total == 0 { return false; }
        self.active = match key {
            rune::Key::Down => (self.active + 1) % total,
            rune::Key::Up => (self.active + total - 1) % total,
            rune::Key::Home => 0,
            rune::Key::End => total - 1,
            _ => return false,
        };
        true
    }
}

// ------------------------------------------------------------------ model popover

/// The model popover: search row (count, compare, refresh), the current line, the grouped list, the
/// hidden toggle and a prefs refusal. The caller supplies `popup` already anchored to the chip.
pub fn model_menu(s: &State, source: &ModelSource, popup: El) -> El {
    let t = &s.theme;
    let Some(picker) = &s.picker else { return popup };
    let comparing = picker.comparing;
    let (sections, flat, hidden_total) = sections(source, &picker.query.text, picker.show_hidden);
    let favorites = source.prefs.as_ref().map(|p| p.favorites.clone()).unwrap_or_default();
    let compare = if comparing { compare_models(&shaped_models(source), &picker.query.text, &favorites) } else { vec![] };
    let rows = if comparing { compare.len() } else { flat.len() };
    let active = picker.active.min(rows.saturating_sub(1));
    let current_key = source.current.clone().or_else(|| source.default_model.clone());
    let current_model = source.models.iter().find(|m| Some(m.key.as_str()) == current_key.as_deref());

    let field = TextInput::new(&picker.query)
        .label("Search models")
        .plain()
        .width(None)
        .placeholder("Search models")
        .on_edit(|s: &mut State| {
            if let Some(picker) = &mut s.picker {
                // Only a real text change re-searches from the first row; a caret-only move
                // (Alt+Up/Down in the editor) keeps the row the person is on.
                if picker.query.text != picker.query_seen {
                    picker.query_seen = picker.query.text.clone();
                    picker.active = 0;
                    picker.fav_cursor = Some(0);
                }
            }
            s.picker_query()
        })
        .on_key(|s: &mut State, k: &rune::KeyEvent, tx: &mut rune::Tx| {
            if matches!(k.key, rune::Key::Tab) {
                if !k.mods.shift {
                    tx.focus("model-compare", true);
                } else {
                    close(s);
                }
                return true;
            }
            search_key(s, &k.key)
        })
        .on_submit(|s: &mut State, _tx: &mut rune::Tx| choose_active(s))
        .build(&s.kit)
        .key("model-search-input")
        // Alt+Up/Down reorders the active favourite; preview runs before the editor's own key
        // handling, which would otherwise reset the active row (start_extras_ui.rs).
        .on_key_preview(|s: &mut State, k: &rune::KeyEvent, _tx: &mut rune::Tx| crate::start_extras_ui::fav_keyboard(s, k));

    let search_focused = picker.query.focused;
    let mut search = row()
        .key("model-search")
        .w_full()
        .min_h(46.0)
        .px(12.0)
        .py(10.0)
        .gap(8.0)
        .center_y()
        .border_sides([0.0, 0.0, if search_focused { 2.0 } else { 1.0 }, 0.0], if search_focused { t.accent } else { t.hairline() })
        .child(icon("model-search-mark", icons::SEARCH, 14.0, t.muted))
        .child(el().grow(1.0).min_w(0.0).child(field))
        .child(text(format!("{rows} {}", if rows == 1 { "model" } else { "models" })).font(TextStyle::new(12.0, 400.0).lh(16.0)).color(t.muted));
    let compare_button = row()
        .key("model-compare")
        .role("button")
        .label("Compare models")
        .focusable(true)
        .h(26.0)
        .px(8.0)
        .gap(5.0)
        .radius(13.0)
        .center_y()
        .fill(if comparing { t.active() } else { Color::TRANSPARENT })
        .hover(t.hover())
        .press_scale(theme::PILL_PRESS)
        .press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
        .on_press(|s: &mut State| {
            if let Some(picker) = &mut s.picker { picker.comparing = !picker.comparing; picker.active = 0; }
            refocus_search(s);
        })
        .on_key(|s: &mut State, k: &rune::KeyEvent, tx: &mut rune::Tx| {
            if matches!(k.key, rune::Key::Tab) {
                if k.mods.shift { tx.focus("model-search-input", true); } else { tx.focus("model-refresh", true); }
                return true;
            }
            if matches!(k.key, rune::Key::Escape) { close(s); return true; }
            false
        })
        .child(icon("compare-mark", icons::SPARK, 12.0, if comparing { t.accent } else { t.muted }))
        .child(text("Compare").font(TextStyle::new(12.0, 400.0).lh(16.0)).color(if comparing { t.text } else { t.muted }));
    search = search.child(crate::ripple::on(compare_button, "model-compare", 13.0, t.text, 0.14));
    search = search.child(
        icon_button("model-refresh", if picker.refreshing { icons::RAYS } else { icons::REFRESH }, "Refresh models", t.muted, t)
            .size(26.0, 26.0)
            .opacity(if picker.refreshing { 0.55 } else { 1.0 })
            .on_press(|s: &mut State| refresh(s))
            .on_key(|s: &mut State, k: &rune::KeyEvent, tx: &mut rune::Tx| {
                if matches!(k.key, rune::Key::Tab) {
                    if k.mods.shift { tx.focus("model-search-input", true); } else { close(s); }
                    return true;
                }
                if matches!(k.key, rune::Key::Escape) { close(s); return true; }
                false
            }),
    );
    let mut menu = popup.child(search);
    if let Some(current) = current_model {
        menu = menu.child(
            row()
                .key("model-current")
                .w_full()
                .py(7.0)
                .px(14.0)
                .gap(6.0)
                .border_sides([0.0, 0.0, 1.0, 0.0], t.hairline())
                // `.model-current`: one 12px line, the word quiet and the model 600, not two sizes.
                .child(text("Current").font(TextStyle::new(12.0, 400.0).lh(18.0)).color(t.muted))
                .child(text(current.name.clone()).font(TextStyle::new(12.0, 600.0).lh(18.0)).color(t.text_2).truncate().grow(1.0).min_w(0.0)),
        );
    }

    let mut list = col().key("model-list").w_full().px(6.0).pb(6.0).max_h(340.0).scroll(rune::ScrollSpec { stick_bottom: false });
    if rows == 0 {
        list = list.child(el().px(10.0).py(18.0).child(text(format!("No models match “{}”", picker.query.text.trim())).font(theme::small()).color(t.muted).wrap_anywhere()));
    } else if comparing {
        for (i, model) in compare.iter().enumerate() {
            list = list.child(model_row(s, model, i, active, None, true, false, None));
        }
    } else {
        let mut counts = std::collections::HashMap::new();
        for model in &flat { *counts.entry(&model.key).or_insert(0) += 1; }
        let mut index = 0usize;
        for section in &sections {
            list = list.child(group_head(&section.label, section.models.len(), t, index == 0));
            // Favourite rows drag to reorder (start_extras_ui.rs): the shown favourites in their
            // section order, with the rows' layout boxes for the drag geometry.
            let fav: Option<(std::sync::Arc<[String]>, std::sync::Arc<[(f32, f32)]>, usize)> =
                (section.provider == "Favorites" && section.models.len() > 1).then(|| {
                    let flat: Vec<usize> = (index..index + section.models.len()).collect();
                    (section.models.iter().map(|m| m.key.clone()).collect(), crate::start_extras_ui::fav_rects(&flat).into(), index)
                });
            for (fav_pos, model) in section.models.iter().enumerate() {
                let drag = fav.as_ref().map(|(keys, rects, _)| (fav_pos, keys.clone(), rects.clone()));
                list = list.child(model_row(s, model, index, active, Some(section), false, counts.get(&model.key) == Some(&1), drag));
                index += 1;
            }
        }
    }
    menu = menu.child(list);

    if hidden_total > 0 && !comparing {
        let showing = picker.show_hidden;
        let words = format!("{} {hidden_total} hidden {}", if showing { "Leave out" } else { "Show" }, if hidden_total == 1 { "model" } else { "models" });
        let hidden = row()
            .key("model-hidden-toggle")
            .role("button")
            .label(words.clone())
            .focusable(true)
            .expanded(showing)
            .h(26.0)
            .px(8.0)
            .gap(6.0)
            .center_y()
            .radius(13.0)
            .hover(t.hover())
            .on_press(|s: &mut State| {
                if let Some(picker) = &mut s.picker { picker.show_hidden = !picker.show_hidden; }
                refocus_search(s);
            })
            .child(icon("hidden-mark", if showing { icons::EYE_OFF } else { icons::EYE }, 13.0, t.muted))
            .child(text(words).font(TextStyle::new(12.0, 400.0).lh(16.0)).color(t.muted));
        menu = menu.child(row().w_full().px(8.0).pt(2.0).pb(6.0).child(crate::ripple::on(hidden, "model-hidden-toggle", 13.0, t.text, 0.14)));
    }
    if let Some(error) = &picker.prefs_error {
        menu = menu.child(el().key("model-prefs-error").px(12.0).pb(8.0).child(text(error.clone()).font(TextStyle::new(12.0, 400.0).lh(16.0)).color(t.danger).wrap()));
    }
    // The level a new chat starts on, in this picker's own footer (ModelPicker.tsx's `.model-thinking`): the chosen
    // model's own levels, not only the harness's list. Its first stop is the model's own default.
    if picker.host == PickerHost::Start {
        let stops = start_stops(s);
        if stops.len() > 1 {
            let stop = crate::ui::stop_for_level(Some(&s.start.thinking), &stops);
            let label = start_level_title(&s.start.thinking);
            menu = menu.child(
                col()
                    .key("start-model-thinking")
                    .role("group")
                    .label("Thinking level")
                    .w_full()
                    // `.model-thinking`: 12 px over, 14 px at the sides and under, the slider's own words inside.
                    .px(14.0)
                    .pt(12.0)
                    .pb(14.0)
                    .border_sides([1.0, 0.0, 0.0, 0.0], t.hairline())
                    .child(crate::ui::effort_body(s, stop, stops.len(), START_TRACK_W, &label, set_start_thinking)),
            );
        }
    }
    menu
}

/// The levels the start screen's picker footer offers: the chosen model's own when it lists them (omp's
/// per-model efforts), else the harness's (`ModelPicker.tsx`'s `footerLevels`).
pub(crate) fn start_footer_levels(s: &State) -> Vec<String> {
    let key = s.start.model.clone().or_else(|| s.start.catalog.default_model.as_ref().map(|d| d.model.clone()));
    let own = key.and_then(|key| s.start.catalog.models.iter().find(|m| m.key == key).map(|m| m.levels.clone())).filter(|levels| !levels.is_empty());
    own.unwrap_or_else(|| s.start.catalog.thinking_levels.clone())
}

/// The footer's stops: no level at all (the model's own default) first, then its levels weakest first.
pub(crate) fn start_stops(s: &State) -> Vec<String> {
    std::iter::once(String::new()).chain(start_footer_levels(s)).collect()
}

/// The start screen's model popover width (`start_ui`'s `start-model-menu`).
pub(crate) const START_MENU_W: f32 = 440.0;
/// The footer's track fills the popover less the footer's 14 px sides, as the web's `.model-thinking` slider does.
pub(crate) const START_TRACK_W: f32 = START_MENU_W - 28.0;

/// A footer stop's words: no level at all is the model's own default (`startLevelTitle`).
pub(crate) fn start_level_title(level: &str) -> String {
    if level.is_empty() { "Model default".into() } else { level_title(level) }
}

/// Commit a footer stop as the start screen's own thinking level, on the shared slider's geometry.
pub(crate) fn set_start_thinking(s: &mut State, stop: usize) {
    let stops = start_stops(s);
    s.start.effort_stop = stop.min(stops.len().max(2) - 1);
    s.effort_last_stop = s.start.effort_stop;
    s.start.thinking = crate::ui::level_at(s.start.effort_stop, &stops);
}

/// Seat the shared slider's bead at rest on the start screen's level when its picker opens, as the web's slider
/// mounts on its value (the composer's popover may have left it on another track).
pub(crate) fn sync_start_footer_effort(s: &mut State) {
    let stops = start_stops(s);
    let stop = crate::ui::stop_for_level(Some(&s.start.thinking), &stops);
    s.start.effort_stop = stop;
    let xs = crate::effort_stops(stops.len(), START_TRACK_W);
    s.effort = crate::effort::initial_state(xs[stop.min(xs.len() - 1)], &xs);
    s.effort.from = stop;
}

/// The prefs-shaped list the compare order ranks (favorites marked, hidden apart, custom added).
fn shaped_models(source: &ModelSource) -> Vec<ModelInfo> {
    model_prefs::apply_model_prefs(&source.models, source.prefs.as_ref(), &[source.current.clone(), source.default_model.clone()]).shown
}

/// A provider heading: uppercase quiet label with its count on the same row.
fn group_head(label: &str, count: usize, t: &Theme, _first: bool) -> El {
    let style = TextStyle::new(11.0, 600.0).lh(16.0);
    row()
        .key(format!("model-group-{label}"))
        .w_full()
        .px(8.0)
        .pt(9.0)
        .pb(4.0)
        .fill(t.card())
        .center_y()
        .child(text(label.to_uppercase()).font(style).color(t.muted).truncate().grow(1.0).min_w(0.0))
        .child(text(count.to_string()).font(style).color(t.muted))
}

/// One model row: name, the bare id (full key on Recent/Favorites), the reasoning ceiling, the star and
/// hide/remove controls, then the current check. 34 px, an 8 px radius, hover wash, current washed stronger.
fn model_row(s: &State, model: &ModelInfo, index: usize, active: usize, section: Option<&Section>, compare: bool, unique: bool, fav: Option<(usize, std::sync::Arc<[String]>, std::sync::Arc<[(f32, f32)]>)>) -> El {
    let t = &s.theme;
    let key = model.key.clone();
    let name = model.name.clone();
    let is_active = index == active;
    let current = section.is_some() && s.picker_current_model().as_deref() == Some(model.key.as_str());
    let favorite = model.favorite == Some(true);
    let hidden = section.is_some_and(|s| s.hidden);
    let add = section.is_some_and(|s| s.provider == "Add");
    let custom = model.custom == Some(true);
    let name_style = TextStyle::new(14.0, if current { 600.0 } else { 400.0 }).lh(20.0);
    let name_ink = if hidden { t.muted } else { t.text };
    let label = text(name.clone()).font(name_style).color(name_ink).truncate().max_w(256.0);
    let label = if unique && !current && !compare && !hidden && !add && s.session.is_some() {
        label.key(format!("option-label-{index}")).matched(format!("choice-model-{key}")).matched_motion(theme::SPRING_ANIM)
    } else { label };
    let mut r = row()
        .key(format!("model-opt-{index}"))
        .role("option")
        .label(name.clone())
        .focusable(false)
        .checked(current)
        .w_full()
        .min_h(34.0)
        .pl(8.0)
        .pr(if compare { 4.0 } else { 8.0 })
        .py(4.0)
        .gap(8.0)
        .radius(8.0)
        .center_y()
        .fill(if current { t.active() } else if is_active { t.hover() } else { Color::TRANSPARENT })
        .hover(t.hover())
        .on_press({
            let key = key.clone();
            move |s: &mut State| choose(s, &key)
        })
        .child(label);
    if is_active && !current {
        r = r.child(el().key(format!("model-active-bar-{index}")).pin(Some(0.0), Some(5.0), None, Some(5.0)).w(2.0).fill(t.muted));
    }
    // The bare id only when it says something the name does not (model-picker.css's model-id rule).
    let bare = name.to_lowercase().replace(' ', "-") != model.id && section.map_or(true, |s| s.label.to_lowercase() != model.id.to_lowercase());
    if compare {
        let mut caps = row().grow(1.0).min_w(0.0).gap(10.0).justify_end().center_y();
        for line in capability_lines(model) {
            caps = caps.child(text(line).font(TextStyle::new(12.0, 400.0).lh(16.0)).color(t.muted).truncate());
        }
        r = r.child(caps);
    } else if bare {
        let id = if section.is_some_and(|s| s.recent) { model.key.clone() } else { model.id.clone() };
        r = r.child(text(id).font(theme::mono_small_plain()).color(t.muted).truncate().min_w(0.0).grow(1.0));
    } else {
        r = r.child(el().grow(1.0));
    }
    if add {
        r = r.child(text("Not listed by the harness: it is sent as typed").font(TextStyle::new(12.0, 400.0).lh(16.0)).color(t.muted).truncate());
    } else if !model.levels.is_empty() && !compare {
        let ceiling = model.levels.last().map(|l| level_title(l)).unwrap_or_default();
        r = r.child(text(format!("Reasoning up to {ceiling}")).font(TextStyle::new(12.0, 400.0).lh(16.0)).color(t.muted).truncate().shrink());
    }
    if compare {
        r = r.child(row_action(
            &format!("model-fav-{index}"),
            icons::SPARK,
            &format!("{} {}", if favorite { "Unfavorite" } else { "Favorite" }, name),
            if favorite { t.accent } else { t.muted },
            26.0,
            true,
            {
                let key = key.clone();
                move |s: &mut State| save_pref(s, PrefEdit::Favorite, &key)
            },
        ));
    } else if !add {
        let show_actions = is_active || hidden;
        if !hidden {
            r = r.child(row_action(
                &format!("model-fav-{index}"),
                icons::SPARK,
                &format!("{} {}", if favorite { "Unfavorite" } else { "Favorite" }, name),
                if favorite { t.accent } else { t.muted },
                24.0,
                favorite || show_actions,
                {
                    let key = key.clone();
                    move |s: &mut State| save_pref(s, PrefEdit::Favorite, &key)
                },
            ));
        }
        r = r.child(row_action(
            &format!("model-hide-{index}"),
            if custom { icons::X } else if hidden { icons::EYE } else { icons::EYE_OFF },
            &format!("{} {}", if custom { "Remove" } else if hidden { "Show" } else { "Hide" }, name),
            t.muted,
            24.0,
            show_actions,
            {
                let key = key.clone();
                move |s: &mut State| save_pref(s, if custom { PrefEdit::Remove } else { PrefEdit::Hide }, &key)
            },
        ));
    }
    if !compare {
        r = r.child(if current { icon("model-check", icons::CHECK, 13.0, t.accent) } else { el().w(13.0) });
    }
    // A favourite row drags to reorder: lifted it follows the pointer with a card face and float
    // shadow, passed rows step aside on the spring, and the drop commits the saved order.
    if let Some((fav_index, fav_keys, fav_rects)) = fav {
        r = crate::start_extras_ui::attach_fav_drag(r, t, fav_index, fav_keys, fav_rects);
        // The frame glide is always on the spring (still under reduced motion), so the drop
        // glides to its slot instead of cutting; the lifted row follows the pointer at once.
        let (dy, lifted) = crate::start_extras_ui::fav_row_pose(s, fav_index).map_or((0.0, false), |(dy, lifted, _)| (dy, lifted));
        r = r.offset(0.0, dy)
            .offset_motion(crate::start_extras_ui::offset_motion(lifted))
            .frame_motion(theme::SPRING_CURVE)
            .motion(theme::SPRING);
        if lifted {
            r = r.fill(t.card()).scale(1.02).shadow(6.0, 16.0, t.bg.alpha(0.55)).paint_order(2);
        }
    }
    r.on_hover(move |s: &mut State| {
        if let Some(picker) = &mut s.picker { picker.active = index; picker.fav_cursor = Some(index); }
    })
}

/// A row's own star/hide control: acts on the prefs and never picks the row (ModelRowActions).
fn row_action(key: &str, glyph: Glyph, label: &str, ink: Color, size: f32, visible: bool, act: impl Fn(&mut State) + 'static) -> El {
    let radius = size / 2.0;
    let r = el()
        .key(key.to_string())
        .role("button")
        .label(label.to_string())
        .focusable(false)
        .size(size, size)
        .radius(radius)
        .center()
        .opacity(if visible { 1.0 } else { 0.0 })
        .hover(Color::p3(0.5, 0.5, 0.5).alpha(0.14))
        .press_scale(theme::PILL_PRESS)
        .press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
        .on_press(act)
        .child(icon("glyph", glyph, 13.0, ink));
    crate::ripple::on(r, key, radius, ink, 0.14)
}

// ------------------------------------------------------------------ agent listbox

/// `AgentOptions`: the "Primary agent" head, the optional Harness default row with its description, then
/// each agent's label over its description, with a check on the current role. Rows wrap with Up/Down.
pub fn agent_menu(s: &State, agents: &[AgentInfo], current: Option<&str>, has_default: bool, popup: El) -> El {
    let t = &s.theme;
    let total = agents.len() + usize::from(has_default);
    let active = s.picker.as_ref().map_or(0, |p| p.active).min(total.saturating_sub(1));
    let popup = popup.on_key(|s: &mut State, k: &rune::KeyEvent, _tx: &mut rune::Tx| agent_pop_key(s, &k.key));
    let mut list = popup.child(
        row().key("agent-head").w_full().px(8.0).pt(6.0).pb(4.0).child(text("Primary agent").font(theme::label()).color(t.muted)),
    );
    let mut index = 0usize;
    if has_default {
        list = list.child(agent_row(s, index, active, "Harness default", "The harness decides. After a role is set, this starts a new chat on its default.", current.is_none(), true, String::new()));
        index += 1;
    }
    for agent in agents {
        list = list.child(agent_row(s, index, active, &agent.label, &agent.description, current == Some(agent.id.as_str()), false, agent.id.clone()));
        index += 1;
    }
    list
}

fn agent_row(s: &State, index: usize, active: usize, label: &str, desc: &str, current: bool, default: bool, id: String) -> El {
    let t = &s.theme;
    let is_active = index == active;
    let blocked = default && current;
    let mut r = row()
        .key(format!("agent-opt-{index}"))
        .role("option")
        .label(label.to_string())
        .focusable(false)
        .checked(current)
        .disabled(blocked)
        .w_full()
        .px(8.0)
        .py(7.0)
        .gap(9.0)
        .radius(10.0)
        .clip_rounded(10.0)
        .center_y()
        .fill(if current { t.active() } else if is_active { t.hover() } else { Color::TRANSPARENT })
        .hover(if blocked { Color::TRANSPARENT } else { t.hover() })
        .on_press(move |s: &mut State| {
            if blocked { return; }
            if default { agent_default(s); } else { agent_choose(s, &id); }
        })
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(text(label.to_string()).font(theme::body_medium_13()).color(t.text).truncate().shrink())
                .child(if desc.is_empty() { el() } else { text(desc.to_string()).font(TextStyle::new(12.0, 400.0).lh(16.2)).color(t.muted).wrap() }),
        );
    if current {
        r = r.child(el().key(format!("agent-selected-bar-{index}")).pin(Some(0.0), Some(0.0), None, Some(0.0)).w(2.0).fill(t.accent));
        r = r.child(icon("agent-check", icons::CHECK, 13.0, t.accent));
    } else if is_active {
        r = r.child(el().key(format!("agent-active-bar-{index}")).pin(Some(10.0), None, Some(8.0), Some(3.0)).h(2.0).radius(1.0).fill(t.muted));
    }
    r.on_hover(move |s: &mut State| {
        if let Some(picker) = &mut s.picker { picker.active = index; }
    })
}

// ------------------------------------------------------------------ shared face

/// The popover face both pickers share with the other composer menus (menus_ui's `popup`, widened to the
/// model-picker.css width): anchored above the chip, raised, hairlined, gliding in from 8 px toward the chip and
/// back out (`theme::picker`, the web's `usePopupMorph`).
pub fn popup(t: &Theme, key: &str, chip: &str, width: f32) -> El {
    let pop = col()
        .key(key.to_string())
        .role("dialog")
        .label(if key.starts_with("agent") || key.starts_with("start-role") { "Primary agent".to_string() } else { "Choose a model".to_string() })
        .anchored(chip.to_string(), Side::Top, Align::Start, 8.0)
        .w(width)
        .radius(12.0)
        .clip_rounded(12.0)
        .fill(t.raised())
        .border(1.0, if key.contains("model") { t.hairline_strong() } else { t.hairline() })
        .on_escape(|s: &mut State, _tx: &mut rune::Tx| close(s))
        .transition(theme::picker(8.0))
        .transition_motion(theme::PICK_IN, theme::PICK_OUT);
    crate::ui::float_shadow(pop, t)
}

// ------------------------------------------------------------------ sources and actions

/// The composer chip's accessible name: "Agent: <label>" like AgentPicker's trigger.
pub(crate) fn agent_chip_label(s: &State) -> String {
    format!("Agent: {}", agent_chip_text(s))
}

/// The chip's visible role: the config's own agent, else the harness default (never a hardcoded name).
pub(crate) fn agent_chip_text(s: &State) -> String {
    let (agents, current) = s.agents_and_current();
    agents.iter().find(|a| Some(a.id.as_str()) == current.as_deref()).map(|a| a.label.clone()).or(current).unwrap_or_else(|| "Harness default".into())
}

/// The model source for an open chat: the session's own config, the device's recents, the server's prefs.
pub(crate) fn chat_source(s: &State) -> ModelSource {
    let config = s.session.as_ref().and_then(|session| session.value.get("config"));
    let models = config.and_then(|c| c.get("models")).and_then(|m| serde_json::from_value::<Vec<ModelInfo>>(m.clone()).ok()).unwrap_or_default();
    let current = config.and_then(|c| c.get("model")).and_then(|m| m.as_str()).map(str::to_string);
    let harness = s.session.as_ref().and_then(|session| session.value.get("harnessId")).and_then(|h| h.as_str()).unwrap_or("").to_string();
    let prefs = s.model_prefs.get(&harness).cloned();
    let recents = s.prefs.strings(&format!("recentModels.{harness}"));
    ModelSource { harness, models, current, default_model: None, prefs, recents }
}

/// The start screen's model source: its last-read catalog and default.
pub(crate) fn start_source(s: &State) -> ModelSource {
    let default = s.start.catalog.default_model.as_ref().map(|d| d.model.clone());
    ModelSource {
        harness: s.start.harness.clone(),
        models: s.start.catalog.models.clone(),
        current: s.start.model.clone(),
        default_model: default,
        prefs: s.start.model_prefs.get(&s.start.harness).cloned(),
        recents: s.prefs.strings(&format!("recentModels.{}", s.start.harness)),
    }
}

/// The sources the open picker actually reads (chat or start), for key handling and choices.
fn current_source(s: &State) -> Option<ModelSource> {
    match s.picker.as_ref()?.host {
        PickerHost::Chat => Some(chat_source(s)),
        PickerHost::Start => Some(start_source(s)),
    }
}

/// The flat rows the open picker navigates: the compare list when comparing, else the sections.
fn open_rows(s: &State) -> Vec<ModelInfo> {
    let Some(picker) = &s.picker else { return vec![] };
    let Some(source) = current_source(s) else { return vec![] };
    if picker.comparing {
        return compare_models(&shaped_models(&source), &picker.query.text, &source.prefs.as_ref().map(|p| p.favorites.clone()).unwrap_or_default());
    }
    sections(&source, &picker.query.text, picker.show_hidden).1
}

impl State {
    /// The search field's edit buffer, when a picker is open.
    pub(crate) fn picker_query(&mut self) -> &mut TextEdit {
        // Safe: `on_edit` is only wired while the picker exists.
        &mut self.picker.as_mut().expect("the open picker's query").query
    }

    /// The key of the model the open surface is on, for the row's current mark.
    pub(crate) fn picker_current_model(&self) -> Option<String> {
        match self.picker.as_ref()?.host {
            PickerHost::Chat => self.session.as_ref().and_then(|session| session.value.get("config")).and_then(|c| c.get("model")).and_then(|m| m.as_str()).map(str::to_string),
            PickerHost::Start => Some(self.start.model.clone().or_else(|| self.start.catalog.default_model.as_ref().map(|d| d.model.clone()))?),
        }
    }

    /// Open the composer's model picker, with `typed` already searched (a letter on the focused chip).
    pub(crate) fn open_model_picker(&mut self, typed: &str) {
        self.close_pops();
        let start = self.session.is_none();
        let host = if start { PickerHost::Start } else { PickerHost::Chat };
        let mut picker = PickerState::new(PickKind::Model, host);
        picker.query = TextEdit::new(typed);
        picker.query_seen = typed.to_string();
        // Type-ahead takes the first match; opened plain, the current model is the active row.
        let source = if start { start_source(self) } else { chat_source(self) };
        let current = source.current.clone().or_else(|| source.default_model.clone());
        let flat = sections(&source, typed, false).1;
        picker.active = if typed.is_empty() { flat.iter().position(|m| Some(m.key.as_str()) == current.as_deref()).unwrap_or(0) } else { 0 };
        picker.query.focused = true;
        self.draft.focused = false;
        if start { self.start.menu = None; }
        self.picker = Some(picker);
        if start { sync_start_footer_effort(self); }
    }

    /// Open the agent listbox: no search field, the list takes the keys and the current role starts active.
    pub(crate) fn open_agent_picker(&mut self) {
        let (agents, current) = self.agents_and_current();
        if agents.is_empty() { return; }
        self.close_pops();
        let host = if self.session.is_none() { PickerHost::Start } else { PickerHost::Chat };
        let mut picker = PickerState::new(PickKind::Agent, host);
        picker.active = agents.iter().position(|a| Some(a.id.as_str()) == current.as_deref()).map_or(0, |i| i + 1);
        self.draft.focused = false;
        if host == PickerHost::Start { self.start.menu = None; }
        self.picker = Some(picker);
    }

    /// The agent catalogue and current role of the open surface (empty when the harness lists no roles).
    pub(crate) fn agents_and_current(&self) -> (Vec<AgentInfo>, Option<String>) {
        match self.session.as_ref() {
            Some(session) => {
                let config = session.value.get("config");
                let agents = config.and_then(|c| c.get("agents")).and_then(|a| serde_json::from_value::<Vec<AgentInfo>>(a.clone()).ok()).unwrap_or_default();
                let current = config.and_then(|c| c.get("agent")).and_then(|a| a.as_str()).map(str::to_string);
                (agents, current)
            }
            None => (self.start.catalog.agents.clone(), self.start.agent.clone()),
        }
    }
}

/// Up/Down/Page keys in the model search; the list keeps the caret out of the walking rows.
pub(crate) fn search_key(s: &mut State, key: &rune::Key) -> bool {
    let rows = open_rows(s).len();
    match s.picker.as_mut() {
        Some(picker) => picker.key(key, rows),
        None => false,
    }
}

/// Enter in the search chooses the active row.
pub(crate) fn choose_active(s: &mut State) {
    let rows = open_rows(s);
    let Some(picker) = &s.picker else { return };
    let Some(model) = rows.get(picker.active.min(rows.len().saturating_sub(1))) else { return };
    let key = model.key.clone();
    choose(s, &key);
}

/// Choosing a model: save it as a custom entry when it is the Add row, remember it in the device's
/// recents, then commit the start choice or patch the chat. The list closes; the chip refocuses.
pub(crate) fn choose(s: &mut State, key: &str) {
    let Some(picker) = &s.picker else { return };
    let host = picker.host;
    let source = match host { PickerHost::Chat => chat_source(s), PickerHost::Start => start_source(s) };
    let is_add = !source.models.iter().any(|m| m.key == key) && model_prefs::is_model_key(key);
    if is_add {
        save_pref(s, PrefEdit::Add, key);
    }
    // The device's eight recents, newest first (browser storage's `recentModels.<harness>`).
    let recent_key = format!("recentModels.{}", source.harness);
    let mut recent = vec![key.to_string()];
    recent.extend(s.prefs.strings(&recent_key).into_iter().filter(|k| k != key));
    recent.truncate(RECENT_SAVE);
    s.prefs.set_strings(&recent_key, recent);
    match host {
        PickerHost::Start => {
            let name = source.models.iter().chain(model_prefs::apply_model_prefs(&source.models, source.prefs.as_ref(), &[]).shown.iter()).find(|m| m.key == key).map(|m| m.name.clone()).unwrap_or_else(|| key.split_once('/').map(|(_, id)| id.to_string()).unwrap_or_else(|| key.to_string()));
            s.start.model = Some(key.to_string());
            s.start.model_name = name;
            // A level the new model does not take would be refused when the chat starts (web's choose).
            let next: Vec<String> = source.models.iter().find(|m| m.key == key).map(|m| m.levels.clone()).filter(|l| !l.is_empty()).unwrap_or_else(|| s.start.catalog.thinking_levels.clone());
            if !s.start.thinking.is_empty() && !next.contains(&s.start.thinking) { s.start.thinking.clear(); }
        }
        PickerHost::Chat => {
            if source.current.as_deref() != Some(key) { s.patch_config(serde_json::json!({ "model": key })); }
        }
    }
    close(s);
}

/// Which prefs edit a row asked for (its star, its hide/show, a custom entry's remove, the Add row).
#[derive(Debug, Clone)]
pub(crate) enum PrefEdit { Favorite, Hide, Remove, Add, Favorites(Vec<String>) }

/// Save a model-prefs edit for the open surface's harness through `PUT /api/settings` (`modelPrefs`),
/// exactly as the web's `saveModelPrefs` does; the server's answer replaces the local map. A refusal
/// surfaces on the popover and the previous prefs stay.
pub(crate) fn save_pref(s: &mut State, edit: PrefEdit, key: &str) {
    let Some(picker) = &s.picker else { return };
    let harness = match picker.host { PickerHost::Chat => chat_source(s).harness, PickerHost::Start => start_source(s).harness };
    let prefs = s.model_prefs.get(&harness).cloned().unwrap_or_else(model_prefs::no_model_prefs);
    let next = match edit {
        PrefEdit::Favorite => model_prefs::toggle_favorite_model(&prefs, key),
        PrefEdit::Hide => model_prefs::toggle_hidden_model(&prefs, key),
        PrefEdit::Remove => model_prefs::remove_custom_model(&prefs, key),
        PrefEdit::Add => model_prefs::add_custom_model(&prefs, &CustomModel { key: key.to_string(), name: None }),
        // A favourite reorder replaces the saved order whole (start_extras_ui.rs built it from
        // the shown order plus any unshown tail, so nothing saved is dropped).
        PrefEdit::Favorites(order) => ModelPrefs { favorites: order, hidden: prefs.hidden.clone(), custom: prefs.custom.clone() },
    };
    // The chat's own session client answers first (its base is the server this chat lives on);
    // the start screen reads the live base, else the base this window opened against.
    let client = match picker.host {
        PickerHost::Chat => s.session.as_ref().map(|session| session.chat_client()).or_else(|| s.start_client()),
        PickerHost::Start => s.start_client().or_else(|| s.base.clone().and_then(|base| awui_client::Client::new(&base).ok())),
    };
    let Some(client) = client else {
        // Offline fixtures keep the choice for this run only (never a fake server write).
        match picker.host {
            PickerHost::Chat => { s.model_prefs.insert(harness, next); }
            PickerHost::Start => { s.start.model_prefs.insert(harness, next); }
        }
        refocus_search(s);
        return;
    };
    let Some(picker) = &mut s.picker else { return };
    picker.prefs_error = None;
    let (tx, rx) = std::sync::mpsc::channel();
    s.prefs_rx = Some(rx);
    std::thread::spawn(move || {
        let result = client.save_settings(&serde_json::json!({ "modelPrefs": { "harness": harness, "favorites": next.favorites, "hidden": next.hidden, "custom": next.custom } }))
            .map_err(|e| e.to_string())
            .and_then(|saved| {
                // The reply's modelPrefs is the typed `values.modelPrefs` map; an older server
                // that only carries it in the extra bag still answers through the fallback.
                let value = if !saved.values.model_prefs.is_empty() {
                    serde_json::to_value(&saved.values.model_prefs).map_err(|e| e.to_string())?
                } else {
                    saved.values.extra.get("modelPrefs").cloned().unwrap_or_default()
                };
                let map = serde_json::from_value::<std::collections::BTreeMap<String, ModelPrefs>>(value).map_err(|e| e.to_string())?;
                Ok(map)
            });
        let _ = tx.send(result);
    });
    refocus_search(s);
}

/// The refresh button: re-read the harness's models. A chat's new list arrives as a config event; the
/// start screen reloads its catalog with `refresh=1`. The spinner outlives stale replies through `seq`.
pub(crate) fn refresh(s: &mut State) {
    let Some(picker) = &s.picker else { return };
    if picker.refreshing { return; }
    let host = picker.host;
    match host {
        PickerHost::Start => {
            if let Some(picker) = &mut s.picker { picker.refresh_seq += 1; picker.refreshing = true; }
            // The catalog reply clears the spinner through the start receive arm; stale seqs are refused there.
            s.load_start_config(true);
        }
        PickerHost::Chat => {
            let Some(session) = &s.session else { return };
            let client = session.chat_client();
            let chat = session.chat_id.clone();
            let Some(picker) = &mut s.picker else { return };
            picker.refreshing = true;
            picker.refresh_seq += 1;
            let seq = picker.refresh_seq;
            let (tx, rx) = std::sync::mpsc::channel();
            s.refresh_rx = Some(rx);
            std::thread::spawn(move || {
                let _ = tx.send(RefreshReply { seq, result: client.refresh_chat_models(&chat).map_err(|e| e.to_string()) });
            });
        }
    }
    refocus_search(s);
}

/// A refresh reply from the chat's worker: only the newest seq may settle the spinner.
pub(crate) fn receive_refresh(s: &mut State, reply: RefreshReply) -> bool {
    let Some(picker) = &mut s.picker else { return false };
    if picker.kind != PickKind::Model || reply.seq != picker.refresh_seq { return false; }
    picker.refreshing = false;
    if let Err(error) = reply.result {
        let now = s.now;
        s.toasts.push("models-refresh", &format!("Could not refresh models: {error}"), crate::toasts::Kind::Danger, now);
    }
    true
}

/// A role choice commits the start's pending agent or the chat's `agent` config patch, then closes.
pub(crate) fn agent_choose(s: &mut State, id: &str) {
    let Some(picker) = &s.picker else { return };
    match picker.host {
        PickerHost::Start => { s.start.agent = Some(id.to_string()); }
        PickerHost::Chat => {
            let (_, current) = s.agents_and_current();
            if current.as_deref() != Some(id) { s.patch_config(serde_json::json!({ "agent": id })); }
        }
    }
    close(s);
}

/// "Harness default" clears the start's pending role. In a chat the web starts a fresh default-native
/// chat; that is the header's New chat, so this row is offered only on the start screen.
pub(crate) fn agent_default(s: &mut State) {
    let Some(picker) = &s.picker else { return };
    if picker.host == PickerHost::Start { s.start.agent = None; }
    close(s);
}

/// Enter/Space on the agent listbox chooses its active row (key repeats are not a second choice).
pub(crate) fn agent_activate(s: &mut State) {
    let Some(picker) = &s.picker else { return };
    let active = picker.active;
    let has_default = picker.host == PickerHost::Start;
    let (agents, _) = s.agents_and_current();
    if has_default && active == 0 { agent_default(s); return; }
    if let Some(agent) = agents.get(active - usize::from(has_default)) {
        let id = agent.id.clone();
        agent_choose(s, &id);
    }
}

/// Close the picker and return focus to the surface that opened it (the composer field or the start draft).
pub(crate) fn close(s: &mut State) {
    let was_start = s.picker.as_ref().is_some_and(|p| p.host == PickerHost::Start);
    s.picker = None;
    if was_start { s.start.menu = None; }
    s.draft.focused = true;
}

/// After a prefs/refresh/compare click, the search owns typing again.
pub(crate) fn refocus_search(s: &mut State) {
    if let Some(picker) = &mut s.picker {
        if picker.kind == PickKind::Model {
            picker.query.focused = true;
            s.draft.focused = false;
        }
    }
}

// The agent list's own key handler on the popover: arrows wrap, Enter/Space chooses, Tab closes.
pub(crate) fn agent_pop_key(s: &mut State, key: &rune::Key) -> bool {
    let has_default = s.picker.as_ref().is_some_and(|p| p.host == PickerHost::Start);
    let agents = s.agents_and_current().0.len();
    match key {
        rune::Key::Down | rune::Key::Up | rune::Key::Home | rune::Key::End => {
            let Some(picker) = &mut s.picker else { return false };
            picker.agent_key(key, agents, has_default)
        }
        rune::Key::Enter => { agent_activate(s); true }
        rune::Key::Text(text) if text == " " => { agent_activate(s); true }
        rune::Key::Tab => { close(s); true }
        _ => false,
    }
}

// ------------------------------------------------------------------ scenes

/// A richer catalog than the one-model start fixture: two providers with named groups, a reasoning
/// ceiling, and three primary roles, so the picker's group headings and agent rows have real content.
fn picker_catalog() -> awui_client::ModelCatalog {
    let m = |key: &str, name: &str, levels: &[&str]| {
        let (provider, id) = key.split_once('/').unwrap();
        ModelInfo { key: key.into(), provider: provider.into(), id: id.into(), name: name.into(), provider_name: None, reasoning: Some(!levels.is_empty()), vision: None, levels: levels.iter().map(|l| (*l).into()).collect(), favorite: None, custom: None }
    };
    awui_client::ModelCatalog {
        models: vec![
            m("pi/deepseek-v4.1-flash", "DeepSeek V4.1 Flash", &["low", "medium", "high"]),
            m("pi/deepseek-v4.1-pro", "DeepSeek V4.1 Pro", &["low", "medium", "high"]),
            m("anthropic/claude-opus-4.6", "Claude Opus 4.6", &["low", "high"]),
            m("anthropic/claude-sonnet-4.6", "Claude Sonnet 4.6", &[]),
            m("opencode-go/gpt-5.5", "GPT-5.5", &[]),
            m("opencode-go/glm-5.3-flash", "GLM-5.3-Flash", &[]),
        ],
        default_model: Some(awui_client::DefaultModel { model: "pi/deepseek-v4.1-flash".into(), thinking_level: Some("medium".into()) }),
        thinking_levels: vec!["low".into(), "medium".into(), "high".into()],
        agents: vec![
            AgentInfo { id: "build".into(), label: "Build".into(), description: "The ordinary coding role: reads, edits, and runs.".into() },
            AgentInfo { id: "plan".into(), label: "Plan".into(), description: "Reads and reasons only; it never writes a file.".into() },
            AgentInfo { id: "review".into(), label: "Review".into(), description: "Reads the diff and reports findings.".into() },
        ],
        permission_modes: vec![awui_client::PermissionMode { id: "auto-edit".into(), label: "Auto-edit".into(), description: "Edits, asks for commands".into(), caution: None, is_default: Some(true) }],
        default_permission_mode: Some("auto-edit".into()),
    }
}

/// `model-picker`: the start screen's searchable model list with provider groups and a favorite.
pub fn scene_model_picker(s: &mut State) {
    crate::start_ui::scene(s);
    s.start.catalog = picker_catalog();
    s.start.model = None;
    s.start.model_name = "Default model".into();
    s.start.model_prefs.insert("pi".into(), ModelPrefs { favorites: vec!["anthropic/claude-opus-4.6".into()], hidden: vec![], custom: vec![] });
    s.prefs = crate::prefs::Prefs::memory();
    s.prefs.set_strings("recentModels.pi", vec!["opencode-go/gpt-5.5".into()]);
    s.open_model_picker("");
}

/// `model-picker-search`: a typed query ranks across providers; the current line stays visible.
pub fn scene_model_search(s: &mut State) {
    scene_model_picker(s);
    if let Some(picker) = &mut s.picker {
        picker.query = TextEdit::new("deepseek");
        picker.active = 0;
    }
}

/// `agent-picker`: the primary-role listbox with its Harness default row and descriptions.
pub fn scene_agent_picker(s: &mut State) {
    scene_model_picker(s);
    crate::picker_ui::close(s);
    s.open_agent_picker();
}

/// `model-picker-empty`: nothing matches the query, and the hidden toggle still names its count.
pub fn scene_model_empty(s: &mut State) {
    scene_model_picker(s);
    if let Some(prefs) = s.start.model_prefs.get_mut("pi") {
        prefs.hidden = vec!["opencode-go/glm-5.3-flash".into()];
    }
    if let Some(picker) = &mut s.picker {
        picker.query = TextEdit::new("no such model");
        picker.active = 0;
    }
}

/// `model-picker-chat`: an open chat hosts the picker, its chip driven by the session's own config.
/// The recorded session has no live stream; its snapshot is exactly what a chat's GET answers.
pub fn scene_model_chat(s: &mut State) {
    crate::start_ui::scene(s);
    s.start.catalog = picker_catalog();
    let catalog = picker_catalog();
    let value = serde_json::json!({
        "chatId": "picker-chat",
        "harnessId": "pi",
        "title": "Picker chat",
        "workspace": {"id": "fixture-project", "name": "awui", "path": "/projects/awui"},
        "status": "idle",
        "items": [{"id": "u1", "kind": "user", "text": "Compare the picker with the web UI."}],
        "config": {
            "model": "anthropic/claude-opus-4.6",
            "thinkingLevel": "high",
            "models": catalog.models,
            "thinkingLevels": catalog.thinking_levels,
            "agents": catalog.agents,
            "agent": "build",
            "permissionModes": catalog.permission_modes,
        },
        "capabilities": {},
        "pending": [],
    });
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:9", "picker-chat", value));
    // Replay the accepted config event in this offline scene only.
    s.scene_config = Some(|s, patch| {
        let config = &mut s.session.as_mut().unwrap().value["config"];
        config.as_object_mut().unwrap().extend(patch.as_object().unwrap().clone());
        s.read_config();
    });
    s.model_prefs.insert("pi".into(), ModelPrefs { favorites: vec!["anthropic/claude-opus-4.6".into()], hidden: vec![], custom: vec![] });
    s.prefs = crate::prefs::Prefs::memory();
    s.set_scheme(false);
    s.tabs = vec!["Picker chat".into()];
    s.tab_ids = vec!["picker-chat".into()];
    s.active_tab = 0;
    s.apply_session();
    s.open_model_picker("");
}

// The prefs edit codes a row can make live on `PrefEdit` above.

#[cfg(test)]
mod tests {
    use super::*;
    use awui_view::model_search::match_rank;

    pub(crate) fn model(key: &str, name: &str) -> ModelInfo {
        let (provider, id) = key.split_once('/').unwrap();
        ModelInfo { key: key.into(), provider: provider.into(), id: id.into(), name: name.into(), provider_name: None, reasoning: None, vision: None, levels: vec![], favorite: None, custom: None }
    }

    fn source(models: Vec<ModelInfo>, prefs: ModelPrefs) -> ModelSource {
        ModelSource { harness: "fake".into(), models, current: None, default_model: None, prefs: Some(prefs), recents: vec![] }
    }

    #[test]
    fn favorites_recent_and_groups_come_before_the_hidden_section() {
        let models = vec![model("a/one", "One"), model("a/two", "Two"), model("b/three", "Three"), model("b/four", "Four")];
        let prefs = ModelPrefs { favorites: vec!["b/three".into()], hidden: vec!["b/four".into()], custom: vec![] };
        let mut src = source(models, prefs);
        src.recents = vec!["a/two".into(), "b/three".into(), "a/gone".into()];
        let (groups, flat, hidden) = sections(&src, "", false);
        let names: Vec<&str> = groups.iter().map(|s| s.provider.as_str()).collect();
        assert_eq!(names, ["Favorites", "Recent", "a", "b"]);
        // The favorite is not repeated in Recent, and a key the harness no longer lists is dropped.
        assert_eq!(groups[1].models.iter().map(|m| m.key.as_str()).collect::<Vec<_>>(), ["a/two"]);
        // The favorite and its own provider group are two entries for one model (the web renders both).
        assert_eq!(flat.len(), 5);
        let (groups, _, _) = sections(&src, "", true);
        assert_eq!(groups.last().map(|s| s.provider.as_str()), Some("Hidden"));
        assert_eq!(hidden, 1);
    }

    #[test]
    fn a_query_ranks_and_groups_and_a_new_provider_slash_id_becomes_the_add_row() {
        let models = vec![model("opencode-go/gpt-5.5", "GPT-5.5"), model("opencode-go/glm-5.3-flash", "GLM-5.3-Flash"), model("xai/grok-4.7", "Grok 4.7")];
        let src = source(models, model_prefs::no_model_prefs());
        let (groups, flat, _) = sections(&src, "gpt55", false);
        assert_eq!(groups.len(), 1);
        assert_eq!(flat[0].key, "opencode-go/gpt-5.5");
        let (groups, _, _) = sections(&src, "local/llama-90b", false);
        assert_eq!(groups[0].provider, "Add");
        assert_eq!(groups[0].models[0].key, "local/llama-90b");
        assert_eq!(groups[0].models[0].custom, Some(true));
        // An already-listed key is not offered as an Add row; a non-key query gets no Add either.
        let (groups, _, _) = sections(&src, "xai/grok-4.7", false);
        assert!(groups.iter().all(|s| s.provider != "Add"));
        let (groups, _, _) = sections(&src, "no slashes", false);
        assert!(groups.is_empty());
    }

    #[test]
    fn search_ranking_is_prefix_first_then_word_then_substring() {
        let flash = model("opencode-go/deepseek-v4.1-flash", "DeepSeek V4.1 Flash");
        let gpt = model("opencode-go/gpt-5.5", "GPT-5.5");
        assert_eq!(match_rank("gpt55", &gpt), Some(0));
        assert_eq!(match_rank("flash", &flash), Some(1));
        assert_eq!(match_rank("opencode", &flash), Some(3));
        assert_eq!(match_rank("nothing", &flash), None);
    }

    #[test]
    fn the_current_and_default_models_stay_selectable_when_hidden() {
        let models = vec![model("a/one", "One"), model("a/two", "Two")];
        let prefs = ModelPrefs { favorites: vec![], hidden: vec!["a/one".into()], custom: vec![] };
        let mut src = source(models, prefs);
        src.current = Some("a/one".into());
        let (_, flat, hidden) = sections(&src, "", false);
        assert_eq!(flat.iter().map(|m| m.key.as_str()).collect::<Vec<_>>(), ["a/one", "a/two"]);
        assert_eq!(hidden, 0);
    }

    #[test]
    fn the_compare_list_puts_favorites_first_and_uses_the_same_search() {
        let models = vec![model("a/one", "One"), model("b/two", "Two")];
        let ordered = compare_models(&models, "o", &["b/two".into()]);
        assert_eq!(ordered.iter().map(|m| m.key.as_str()).collect::<Vec<_>>(), ["b/two", "a/one"]);
        assert_eq!(capability_lines(&model("a/one", "One")), Vec::<String>::new());
    }

    #[test]
    fn a_stale_refresh_reply_cannot_settle_a_newer_refresh() {
        let mut s = State::new();
        s.picker = Some(PickerState::new(PickKind::Model, PickerHost::Chat));
        s.picker.as_mut().unwrap().refreshing = true;
        s.picker.as_mut().unwrap().refresh_seq = 2;
        assert!(!receive_refresh(&mut s, RefreshReply { seq: 1, result: Ok(()) }));
        assert!(s.picker.as_ref().unwrap().refreshing);
        assert!(receive_refresh(&mut s, RefreshReply { seq: 2, result: Ok(()) }));
        assert!(!s.picker.as_ref().unwrap().refreshing);
    }

    #[test]
    fn the_agent_list_wraps_and_enter_chooses_the_active_row() {
        let mut s = State::new();
        s.start.agent = None;
        s.start.catalog.agents = vec![AgentInfo { id: "build".into(), label: "Build".into(), description: "Writes code".into() }, AgentInfo { id: "plan".into(), label: "Plan".into(), description: "Reads only".into() }];
        s.open_agent_picker();
        assert_eq!(s.picker.as_ref().unwrap().active, 0);
        agent_pop_key(&mut s, &rune::Key::Down);
        assert_eq!(s.picker.as_ref().unwrap().active, 1);
        agent_pop_key(&mut s, &rune::Key::End);
        assert_eq!(s.picker.as_ref().unwrap().active, 2);
        agent_pop_key(&mut s, &rune::Key::Enter);
        assert_eq!(s.start.agent.as_deref(), Some("plan"));
        assert!(s.picker.is_none());
        assert!(s.draft.focused);
    }

    #[test]
    fn arrows_walk_the_model_rows_and_page_keys_jump_eight() {
        let mut picker = PickerState::new(PickKind::Model, PickerHost::Start);
        assert!(picker.key(&rune::Key::Down, 20));
        assert_eq!(picker.active, 1);
        assert!(picker.key(&rune::Key::PageDown, 20));
        assert_eq!(picker.active, 9);
        assert!(picker.key(&rune::Key::Up, 20));
        assert_eq!(picker.active, 8);
        assert!(picker.key(&rune::Key::PageUp, 20));
        assert_eq!(picker.active, 0);
        assert!(!picker.key(&rune::Key::Up, 0));
        assert!(!picker.key(&rune::Key::Text("a".into()), 20));
    }

    #[test]
    fn choosing_a_start_model_commits_the_pending_choice_and_saves_device_recents() {
        let mut s = State::new();
        scene_model_picker(&mut s);
        choose(&mut s, "anthropic/claude-sonnet-4.6");
        assert_eq!(s.start.model.as_deref(), Some("anthropic/claude-sonnet-4.6"));
        assert_eq!(s.start.model_name, "Claude Sonnet 4.6");
        assert!(s.picker.is_none());
        assert!(s.draft.focused);
        assert_eq!(s.prefs.strings("recentModels.pi").first().map(String::as_str), Some("anthropic/claude-sonnet-4.6"));
        // The favorite already in recents moves to the front, never a second entry.
        s.open_model_picker("");
        choose(&mut s, "opencode-go/gpt-5.5");
        let recent = s.prefs.strings("recentModels.pi");
        assert_eq!(recent[0], "opencode-go/gpt-5.5");
        assert_eq!(recent.iter().filter(|k| *k == "opencode-go/gpt-5.5").count(), 1);
        // A thinking level the new model does not take falls back to the model default.
        scene_model_picker(&mut s);
        s.start.catalog.models.iter_mut().filter(|m| m.key == "opencode-go/gpt-5.5").for_each(|m| m.levels = vec!["low".into(), "medium".into()]);
        s.start.thinking = "high".into();
        choose(&mut s, "opencode-go/gpt-5.5");
        assert!(s.start.thinking.is_empty());
    }

    #[test]
    fn the_add_row_becomes_a_custom_pref_and_the_chosen_model() {
        let mut s = State::new();
        scene_model_picker(&mut s);
        if let Some(picker) = &mut s.picker { picker.query = TextEdit::new("local/llama-90b"); }
        choose(&mut s, "local/llama-90b");
        assert_eq!(s.start.model.as_deref(), Some("local/llama-90b"));
        let prefs = s.start.model_prefs.get("pi").expect("the saved prefs");
        assert_eq!(prefs.custom.iter().map(|c| c.key.as_str()).collect::<Vec<_>>(), ["local/llama-90b"]);
    }

    #[test]
    fn escape_closes_and_the_composer_draft_takes_typing_back() {
        let mut s = State::new();
        scene_model_picker(&mut s);
        assert!(s.picker.is_some());
        assert!(!s.draft.focused);
        close(&mut s);
        assert!(s.picker.is_none());
        assert!(s.draft.focused);
        assert!(s.start.menu.is_none());
    }

    #[test]
    fn model_picker_pills_hidden_toggle_and_compare_rows_match_web() {
        let mut s = State::new();
        scene_model_picker(&mut s);
        s.start.model_prefs.get_mut("pi").unwrap().hidden = vec!["opencode-go/glm-5.3-flash".into()];
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        for _ in 0..4 { rt.frame(1.0 / 60.0); }
        let find = |rt: &rune::Runtime<State>, key: &str| rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("missing {key}"));
        let cmp = find(&rt, "model-compare");
        assert_eq!((cmp.rect[3], cmp.radius), (26.0, 13.0), "compare toggle is a 26px pill");
        let refresh = find(&rt, "model-refresh");
        assert_eq!((refresh.rect[2], refresh.rect[3]), (26.0, 26.0), "refresh is 26x26");
        let hidden = find(&rt, "model-hidden-toggle");
        assert!(hidden.rect[2] < 220.0 && hidden.rect[3] == 26.0 && hidden.radius == 13.0, "hidden toggle is a compact 26px pill: {:?}", hidden.rect);
        // Active favorite row shows both icons as 24px circles; inactive non-favorite row hides them.
        let fav0 = find(&rt, "model-fav-0");
        assert_eq!((fav0.rect[2], fav0.rect[3], fav0.radius), (24.0, 24.0, 12.0));
        let non_active_hide = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("model-hide-3")).expect("hide action");
        assert_eq!(non_active_hide.opacity, 0.0, "inactive row hides its action icons");

        // Compare mode: 26px favorite star only, no hide button or check mark.
        rt.click("model-compare");
        rt.settle_all();
        rt.frame(0.0);
        let cfav = find(&rt, "model-fav-0");
        assert!((cfav.rect[2] - 26.0).abs() <= 0.1 && (cfav.rect[3] - 26.0).abs() <= 0.1 && (cfav.radius - 13.0).abs() <= 0.1, "compare fav star: {:?}", cfav.rect);
        assert!(!rt.elements().iter().any(|e| e.key.as_deref().is_some_and(|k| k.starts_with("model-hide-"))));
    }

    #[test]
    fn start_role_menu_is_300_wide_and_marks_harness_default_selected() {
        let mut s = State::new();
        scene_agent_picker(&mut s);
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        for _ in 0..4 { rt.frame(1.0 / 60.0); }
        let menu = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("start-role-menu")).expect("role menu");
        assert!((menu.rect[2] - 300.0).abs() <= 1.0, "start role menu width {}", menu.rect[2]);
        let opt0 = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("agent-opt-0")).expect("default role");
        assert!(opt0.disabled && opt0.fill == rt.state.theme.active(), "Harness default is selected and disabled when active");
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("agent-selected-bar-0")));
    }

    #[test]
    fn the_agent_chip_names_the_chosen_role_never_a_hardcoded_harness() {
        let mut s = State::new();
        s.start.catalog.agents = vec![AgentInfo { id: "plan".into(), label: "Plan".into(), description: "Reads only".into() }];
        assert_eq!(agent_chip_text(&s), "Harness default");
        s.start.agent = Some("plan".into());
        assert_eq!(agent_chip_text(&s), "Plan");
        assert_eq!(agent_chip_label(&s), "Agent: Plan");
    }
}
