//! The model and agent pickers as one core (`ModelPicker.tsx`, `AgentPicker.tsx`, `AgentOptions.tsx`):
//! a type-to-search model list with provider groups, favorites/recents/hidden/custom entries and a refresh,
//! and the primary-role listbox. The start screen and an open chat share this drawing and differ only in
//! what choosing commits: a pending start choice versus a `session.patch_config`.
//!
//! Pure shaping lives in `sections` (one tested function: prefs over the list, search ranking, the
//! Favorites/Recent/Hidden groups and the Add-a-model row); the elements here only draw that answer.
//! Geometry follows `model-panel.css`: a 440 px popover above the chip whose rows are columns (the family's mark, the
//! name with its check or star, the strongest level or Hide, vision or the star's button), 38 px each, under one highlight that glides between
//! them; the agent list is 420 px with its name over a description. The panel pours out of its chip (`picker_pour.rs`).

use awui_client::{AgentInfo, ModelInfo};
use awui_view::model_capabilities::capability_lines;
use awui_view::model_label::{level_title, ChipInput, ChipWords};
use awui_view::model_rows::{self, ModelFilter};
use awui_view::model_prefs::{self, CustomModel, ModelPrefs};
use awui_view::model_search::{compare_models, group_models};
use rune::{Align, Color, Edge, Effect, El, Reveal, Side, Span, TextEdit, TextStyle, Transition, Vec2, col, el, row, text};
use rune_kit::TextInput;

use crate::icons::Glyph;

use crate::State;
use crate::picker_pour::Pour;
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
    /// The chat's parsed catalogue (`model_catalogue.rs`): a shared slice, so reading the source
    /// on each picker rebuild never re-parses or re-clones the whole list.
    pub models: std::rc::Rc<[ModelInfo]>,
    pub current: Option<String>,
    pub default_model: Option<String>,
    pub prefs: Option<ModelPrefs>,
    pub recents: Vec<String>,
}

/// The rows the popover draws, in their displayed order: Add (when the typed key is new), then with a
/// query the ranked provider groups, else Favorites, Recent, and the groups; Hidden last when asked for.
/// Returns the sections, the flat row order, and the hidden count the toggle names.
pub fn sections(source: &ModelSource, query: &str, show_hidden: bool) -> (Vec<Section>, Vec<ModelInfo>, usize) {
    filtered(source, query, show_hidden, "all")
}

/// `sections` within one choice of the filter strip: `all`, `favorites`, `recent`, or `provider:<id>`.
pub fn filtered(source: &ModelSource, query: &str, show_hidden: bool, filter: &str) -> (Vec<Section>, Vec<ModelInfo>, usize) {
    let shaped = model_prefs::apply_model_prefs(&source.models, source.prefs.as_ref(), &[source.current.clone(), source.default_model.clone()]);
    let all = shaped.shown;
    let typed = query.trim();
    let add_key = (model_prefs::is_model_key(typed) && !source.models.iter().any(|m| m.key == typed) && !source.prefs.as_ref().is_some_and(|p| p.custom.iter().any(|c| c.key == typed))).then(|| typed.to_string());
    if let Some(key) = &add_key {
        let mut out = vec![Section { provider: "Add".into(), label: "Add a model".into(), models: vec![model_prefs::custom_model_info(&CustomModel { key: key.clone(), name: None })], hidden: false, recent: false }];
        let mut rest = groups(source, &all, query, show_hidden, &shaped.hidden, filter);
        out.append(&mut rest);
        let flat = out.iter().flat_map(|s| s.models.iter().cloned()).collect();
        return (out, flat, shaped.hidden.len());
    }
    let out = groups(source, &all, query, show_hidden, &shaped.hidden, filter);
    let flat = out.iter().flat_map(|s| s.models.iter().cloned()).collect();
    (out, flat, shaped.hidden.len())
}

/// The person's own two lists, in their order: the favorites, and the recents that are neither in use nor a favorite.
fn own_lists(source: &ModelSource, all: &[ModelInfo]) -> (Vec<ModelInfo>, Vec<ModelInfo>) {
    let favorites = source.prefs.as_ref().map(|p| p.favorites.as_slice()).unwrap_or_default();
    let favored = all.iter().filter(|m| m.favorite == Some(true)).cloned().collect();
    let recent = source.recents.iter()
        .filter(|key| Some(key.as_str()) != source.current.as_deref() && !favorites.contains(*key))
        .filter_map(|key| all.iter().find(|m| &m.key == key).cloned())
        .take(RECENT_SHOWN)
        .collect();
    (favored, recent)
}

/// The models one filter keeps, in the catalogue's order.
fn within(source: &ModelSource, all: &[ModelInfo], filter: &str) -> Vec<ModelInfo> {
    match filter {
        "favorites" => own_lists(source, all).0,
        "recent" => own_lists(source, all).1,
        _ => match filter.strip_prefix("provider:") {
            Some(provider) => all.iter().filter(|m| m.provider == provider).cloned().collect(),
            None => all.to_vec(),
        },
    }
}

/// The Favorites/Recent/provider/Hidden order (no Add row). Shared by both `sections` arms.
fn groups(source: &ModelSource, all: &[ModelInfo], query: &str, show_hidden: bool, hidden_models: &[ModelInfo], filter: &str) -> Vec<Section> {
    let mut out: Vec<Section> = Vec::new();
    let own = matches!(filter, "favorites" | "recent");
    if query.trim().is_empty() && (own || filter == "all") {
        let (favored, recent) = own_lists(source, all);
        if filter != "recent" && !favored.is_empty() { out.push(Section { provider: "Favorites".into(), label: "Favorites".into(), models: favored, hidden: false, recent: true }); }
        if filter != "favorites" && !recent.is_empty() { out.push(Section { provider: "Recent".into(), label: "Recent".into(), models: recent, hidden: false, recent: true }); }
        if own { return out; }
    }
    for group in group_models(&within(source, all, filter), query, source.current.as_deref()) {
        let label = group.models.first().and_then(|m| m.provider_name.clone()).unwrap_or_else(|| group.provider.clone());
        out.push(Section { provider: group.provider, label, models: group.models, hidden: false, recent: false });
    }
    if show_hidden && filter == "all" {
        let hidden: Vec<ModelInfo> = group_models(hidden_models, query, None).into_iter().flat_map(|g| g.models).collect();
        if !hidden.is_empty() { out.push(Section { provider: "Hidden".into(), label: "Hidden".into(), models: hidden, hidden: true, recent: false }); }
    }
    out
}

/// The filter strip's choices, and which of them is on: a filter whose list has gone is All again.
fn strip(source: &ModelSource, filter: &str) -> (Vec<ModelFilter>, usize) {
    let all = shaped_models(source);
    let (favored, recent) = own_lists(source, &all);
    let filters = model_rows::model_filters(&all, favored.len(), recent.len(), source.current.as_deref());
    let chosen = filters.iter().position(|f| f.id == filter).unwrap_or(0);
    (filters, chosen)
}

/// The filter in force, by id.
fn chosen_filter(source: &ModelSource, filter: &str) -> String {
    if filter == "all" { return filter.into(); }
    let (filters, chosen) = strip(source, filter);
    filters.into_iter().nth(chosen).map_or_else(|| "all".into(), |f| f.id)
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
pub enum PickerHost {
    Chat,
    Start,
    Side,
    Beside,
    /// A run of the Compare dialog, by its place.
    Compare(usize),
}

/// The open picker. The row a key moves to is `active` in the flat list; a pointer picks the same rows.
#[derive(Debug)]
pub struct PickerState {
    pub kind: PickKind,
    pub query: TextEdit,
    pub active: usize,
    pub comparing: bool,
    /// The pointer is on one of the Compare chart's dots (frontier_ui.rs).
    pub(crate) near: bool,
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
    /// The filter strip's choice; every visit starts on All, so yesterday's filter never hides a model today.
    pub filter: String,
    /// Bumped when the highlight has far to go or the list under it changed: it then arrives in place, and does not glide.
    pub jump: u32,
    /// The open's pour out of the chip (picker_pour.rs).
    pub(crate) pour: Pour,
    /// The next frame brings the active row to the list's middle (it has just opened).
    pub(crate) middle: bool,
    /// The highlight was last moved by a key: rows that scroll under a still pointer do not take it.
    pub(crate) keyed: bool,
    /// Whether the panel has been laid out: only a view can read a box, so the view tells the clocks (`tick`).
    pub(crate) laid: std::cell::Cell<bool>,
}

/// A background chat refresh's answer, joined with the seq it was started under.
#[derive(Debug)]
pub struct RefreshReply {
    pub seq: u64,
    pub result: Result<(), String>,
}

impl PickerState {
    pub fn new(kind: PickKind, host: PickerHost) -> PickerState {
        PickerState { kind, query: TextEdit::new(""), active: 0, comparing: false, near: false, show_hidden: false, refreshing: false, prefs_error: None, host, refresh_seq: 0, fav_drag: None, fav_cursor: None, query_seen: String::new(), filter: "all".into(), jump: 0, pour: Pour::Rest, middle: true, keyed: false, laid: std::cell::Cell::new(false) }
    }

    /// Arrow/Page keys inside the model search; Up/Down never move the one-line caret. Whether the key was used.
    pub fn key(&mut self, key: &rune::Key, rows: usize) -> bool {
        if rows == 0 { return false; }
        let to = match key {
            rune::Key::Down => (self.active + 1).min(rows - 1),
            rune::Key::Up => self.active.saturating_sub(1),
            rune::Key::PageDown => (self.active + 8).min(rows - 1),
            rune::Key::PageUp => self.active.saturating_sub(8),
            _ => return false,
        };
        self.point(to);
        self.keyed = true;
        true
    }

    /// Move the highlight to `row`.
    fn point(&mut self, row: usize) {
        if row.abs_diff(self.active) > 3 { self.jump += 1; }
        self.active = row;
        self.fav_cursor = Some(row);
    }

    /// The list is another one: its first row is the one Enter takes.
    fn relist(&mut self) {
        self.active = 0;
        self.fav_cursor = Some(0);
        self.jump += 1;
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

/// A row's height, a compare row's (its facts stand under its name), and a heading's (`model-panel.css`).
const ROW: f32 = 38.0;
const COMPARE_ROW: f32 = 54.0;
const HEAD: f32 = 28.0;
/// The list's own foot under its last row.
const LIST_PB: f32 = 6.0;
/// The tallest a panel gets (`--pop-max-h`), and with Compare's chart over its list.
const PANEL_MAX: f32 = 520.0;
const CHARTED_MAX: f32 = 660.0;
/// The least room beside the chip that a chart leaves a list in.
const CHART_ROOM: f32 = 380.0;
const RADIUS: f32 = 12.0;
/// Too faint for any screen to show, and still there.
const UNSEEN: f32 = 0.001;

/// The open model panel's element, and the chip it pours out of.
pub(crate) fn panel_key(host: PickerHost) -> &'static str {
    match host { PickerHost::Chat => "model-menu", PickerHost::Start => "start-model-menu", PickerHost::Side => "side-ask-model-menu", PickerHost::Beside => "beside-model-menu", PickerHost::Compare(_) => "compare-model-menu" }
}
fn chip_key(host: PickerHost) -> &'static str {
    match host { PickerHost::Chat => "model-chip", PickerHost::Start => "start-model", PickerHost::Side => "side-ask-model", PickerHost::Beside => "beside-model", PickerHost::Compare(at) => crate::compare_ui::model_chip(at) }
}

/// The open picker's clocks: its pour, and the first look at a list, which brings the active row to its middle.
pub(crate) fn tick(s: &mut State, now: f64, tx: &mut rune::Tx) -> bool {
    let mut changed = false;
    if let Some(picker) = s.picker.as_mut().filter(|p| p.middle && p.kind == PickKind::Model) {
        changed = true;
        if picker.laid.get() {
            picker.middle = false;
            if picker.active == 0 { tx.scroll_to_instant("model-list", 0.0, 0.0); }
            else { tx.scroll_center_in_instant("model-list", line_key(picker.active)); }
        } else { tx.wake_after(std::time::Duration::ZERO); }
    }
    changed | crate::picker_pour::tick(s, now, tx)
}

/// How tall the list stands: what the whole catalogue needs, within the room beside the chip. A search or a filter keeps
/// it, so the panel does not jump as rows come and go.
fn list_height(s: &State, natural: f32, chrome: f32, charted: bool) -> f32 {
    let (most, chart) = if charted { (CHARTED_MAX, crate::frontier_ui::height(room(s))) } else { (PANEL_MAX, 0.0) };
    natural.min(most.min(room(s)) - chrome - chart).max(120.0)
}

/// The room beside the chip.
fn room(s: &State) -> f32 {
    let host = s.picker.as_ref().map_or(PickerHost::Chat, |p| p.host);
    let window_h = crate::ui::window_height();
    rune::memo::layout_with(chip_key(host), move |r| r[1].max(window_h - r[1] - r[3])).unwrap_or(window_h) - 20.0
}

/// The model popover: the search row (count, compare, refresh), the current line with the hidden toggle, the filter strip,
/// the grouped list, the highlighted model in full, and a prefs refusal. The caller supplies `popup` anchored to the chip.
pub fn model_menu(s: &State, source: &ModelSource, popup: El) -> El {
    let t = &s.theme;
    let Some(picker) = &s.picker else { return popup };
    if rune::memo::layout_with("model-list", |r| r[3] > 0.0) == Some(true) { picker.laid.set(true); }
    let comparing = picker.comparing;
    let (filters, chosen) = strip(source, &picker.filter);
    let filter = filters.get(chosen).map_or("all", |f| f.id.as_str());
    let (sections, flat, hidden_total) = filtered(source, &picker.query.text, picker.show_hidden, filter);
    let compare = if comparing { compare_rows(source, &picker.query.text, filter) } else { vec![] };
    let rows = if comparing { &compare } else { &flat };
    let active = picker.active.min(rows.len().saturating_sub(1));
    let current_key = source.current.clone().or_else(|| source.default_model.clone());
    let current_model = source.models.iter().find(|m| Some(m.key.as_str()) == current_key.as_deref());
    let mut sheet = col().key("model-sheet").w_full().child(search_row(s, rows));

    // What is in use, and the hidden models' switch.
    let toggles = hidden_total > 0 && !comparing;
    if current_model.is_some() || toggles {
        let mut now = row().key("model-now").w_full().h(32.0).pl(16.0).pr(8.0).gap(12.0).center_y();
        now = now.child(match current_model {
            Some(current) => row().key("model-current").grow(1.0).min_w(0.0).gap(6.0).center_y()
                .child(text("Current").font(TextStyle::new(12.0, 400.0).lh(18.0)).color(t.muted))
                .child(text(current.name.clone()).font(TextStyle::new(13.0, 600.0).lh(18.0)).color(t.text).truncate().min_w(0.0).shrink()),
            None => el().grow(1.0),
        });
        if toggles { now = now.child(hidden_toggle(t, picker.show_hidden, hidden_total)); }
        sheet = sheet.child(now);
    }
    if !filters.is_empty() { sheet = sheet.child(filter_strip(t, &filters, chosen)); }

    let chrome = 49.0 + if current_model.is_some() || toggles { 32.0 } else { 0.0 } + if filters.is_empty() { 0.0 } else { 36.0 } + 36.0;
    // The whole catalogue's height, which a search or a filter does not change.
    let whole = |groups: &[Section], rows: usize| groups.len() as f32 * HEAD + rows as f32 * ROW + LIST_PB;
    let natural = if filter == "all" && picker.query.text.trim().is_empty() { whole(&sections, flat.len()) }
        else { let (groups, rows, _) = self::sections(source, "", picker.show_hidden); whole(&groups, rows.len()) };
    // Compare's chart, over the list that is its table.
    let points = if comparing && room(s) >= CHART_ROOM { crate::frontier_ui::points(s, rows) } else { vec![] };
    let charted = !points.is_empty();
    let scored = points.iter().flat_map(|p| p.models.iter().map(|key| (key.clone(), awui_view::model_frontier::score_words(&p.score)))).collect();
    let chart = crate::frontier_ui::fold(s, points, rows.get(active).map(|m| m.key.as_str()), current_key.as_deref(), picker.near, crate::frontier_ui::height(room(s)));
    let mut list = col().key("model-list").role("listbox").label("Models").w_full().h(list_height(s, natural, chrome, charted))
        // The headings' fill must stop at the panel's own border, and their hairline stands over the list, not under them.
        .px(1.0)
        .scroll(rune::ScrollSpec { stick_bottom: false });
    let mut body = col().key("model-rows").w_full().pb(LIST_PB);
    // Where each row stands is known without asking the layout: rows and headings have one height each.
    let row_height = if comparing { COMPARE_ROW } else { ROW };
    let lines = Lines::new(sections, comparing.then(|| compare.clone()), scored);
    if let Some(&top) = lines.tops.get(active) { body = body.child(highlight(t, picker.jump, top, row_height)); }
    if rows.is_empty() {
        let place = if filter == "all" { String::new() } else { format!(" in {}", filters[chosen].label) };
        let mut empty = col().key("model-empty").w_full().px(15.0).py(18.0).gap(10.0).items_start()
            .child(text(if picker.query.text.trim().is_empty() { format!("No models{place}") } else { format!("No models match “{}”{place}", picker.query.text.trim()) }).font(theme::small()).color(t.muted).wrap_anywhere());
        if filter != "all" {
            empty = empty.child(crate::ui::small_action(t, "model-search-all", "Search all models", crate::ui::SmallTone::Neutral, true, None)
                .on_press(|s: &mut State| pick_filter(s, "all")));
        }
        body = body.child(empty);
    } else {
        body = body.child(lines.draw(active, row_height));
    }
    list = list.child(body);
    sheet = sheet.child(el().w_full().h(1.0).fill(t.hairline())).child(chart).child(list);

    if let Some(model) = rows.get(active) { sheet = sheet.child(foot(t, model)); }
    if let Some(error) = &picker.prefs_error {
        sheet = sheet.child(el().key("model-prefs-error").w_full().px(16.0).pb(8.0).child(text(error.clone()).font(TextStyle::new(12.0, 400.0).lh(16.0)).color(t.danger).wrap()));
    }
    poured(s, popup, sheet)
}

/// One line of the open list: a section's heading, or a row and its place in its section.
enum Line { Head(usize), Row { section: usize, at: usize, index: usize } }

/// The open list, a line to a heading or a row. Only the lines in sight and a few beside them are built: a catalogue of
/// 150 models, built whole, cost every frame of the pour and every step of the highlight more than a frame has.
struct Lines {
    /// A compare list is one section with no heading.
    sections: Vec<Section>,
    comparing: bool,
    lines: Vec<Line>,
    /// Where each row stands.
    tops: Vec<f32>,
    /// What tells a row from another of its name, by section.
    from: Vec<std::collections::BTreeMap<String, String>>,
    /// How often each model is listed: a favorite is in its own group and in its provider's.
    counts: std::collections::HashMap<String, usize>,
    /// The favorites' keys and boxes, when there are enough to reorder (start_extras_ui.rs).
    favorites: Option<(std::sync::Arc<[String]>, std::sync::Arc<[(f32, f32)]>)>,
    /// What a compare row says of its model's score and list price, by key.
    scored: std::collections::HashMap<String, String>,
}

impl Lines {
    fn new(sections: Vec<Section>, compare: Option<Vec<ModelInfo>>, scored: std::collections::HashMap<String, String>) -> Lines {
        let comparing = compare.is_some();
        let sections = compare.map_or(sections, |models| vec![Section { provider: String::new(), label: String::new(), models, hidden: false, recent: false }]);
        let (mut lines, mut tops, mut y) = (Vec::new(), Vec::new(), 0.0);
        let mut counts = std::collections::HashMap::new();
        for (n, section) in sections.iter().enumerate() {
            if !comparing { lines.push(Line::Head(n)); y += HEAD; }
            for (at, model) in section.models.iter().enumerate() {
                lines.push(Line::Row { section: n, at, index: tops.len() });
                tops.push(y);
                y += if comparing { COMPARE_ROW } else { ROW };
                *counts.entry(model.key.clone()).or_insert(0) += 1;
            }
        }
        let from = sections.iter().map(|s| if s.recent || s.hidden { by_provider(&s.models) } else { model_rows::same_names(&s.models) }).collect();
        let favorites = sections.first().filter(|s| s.provider == "Favorites" && s.models.len() > 1)
            .map(|s| (s.models.iter().map(|m| m.key.clone()).collect(), tops[..s.models.len()].iter().map(|top| (*top, ROW)).collect()));
        Lines { sections, comparing, lines, tops, from, counts, favorites, scored }
    }

    fn draw(self, active: usize, height: f32) -> El {
        let all = std::rc::Rc::new(self);
        let (keys, heights) = (all.clone(), all.clone());
        let count = all.lines.len();
        let heads: Vec<usize> = all.lines.iter().enumerate().filter_map(|(i, line)| matches!(line, Line::Head(_)).then_some(i)).collect();
        col().key("model-lines").w_full().growth(rune::GrowthSpec { spring: rune::Spring::NONE, ..Default::default() })
            .virtual_rows(count, height,
                move |_: &State, i| match keys.lines[i] { Line::Head(n) => format!("model-group-{n}").into(), Line::Row { index, .. } => line_key(index).into() },
                move |s: &State, i| match all.lines[i] {
                    Line::Head(n) => group_head(&all.sections[n].label, all.sections[n].models.len(), &s.theme),
                    Line::Row { section: n, at, index } => {
                        let section = &all.sections[n];
                        let model = &section.models[at];
                        let drag = all.favorites.as_ref().filter(|_| n == 0).map(|(keys, rects)| (at, keys.clone(), rects.clone()));
                        el().w_full().px(5.0).child(model_row(s, model, index, active, (!all.comparing).then_some(section), all.from[n].get(&model.key).map(String::as_str), all.counts.get(&model.key) == Some(&1), drag, all.scored.get(&model.key).map(String::as_str)).position_in_set(index + 1, all.tops.len()))
                    }
                })
            .virtual_row_heights(move |_: &State, i| match heights.lines[i] { Line::Head(_) => HEAD, Line::Row { .. } => height })
            .virtual_sticky_headers(heads)
            .virtual_overscan(0.5, 0.25)
    }
}

/// The line that holds a row, which the list can be scrolled to before it is built.
fn line_key(index: usize) -> String { format!("model-line-{index}") }

/// The panel around its words: at rest one face, and while it pours a bare surface behind words cut to it (picker_pour.rs).
fn poured(s: &State, popup: El, sheet: El) -> El {
    let t = &s.theme;
    let host = s.picker.as_ref().map_or(PickerHost::Chat, |p| p.host);
    // The panel itself never fades: a face half see-through over the page reads as a glitch, not as a surface.
    let popup = popup.opacity_motion(rune::Anim::INSTANT);
    let still = |e: El| e.frame_motion(rune::Anim::INSTANT).opacity_motion(rune::Anim::INSTANT);
    let Some((at, w, h)) = crate::picker_pour::surface(s, panel_key(host), chip_key(host), RADIUS) else {
        let face = popup.clip_rounded(RADIUS).fill(t.raised()).border(1.0, t.hairline_strong());
        return crate::ui::float_shadow(face, t).child(still(el().key("model-body").w_full()).child(still(sheet)));
    };
    // Not laid out yet: the words take their place unseen for one frame. Never at nought: Rune refuses the keyboard to a
    // field that cannot be seen, and it would stay on the chip.
    if h == 0.0 { return popup.opacity(UNSEEN).child(el().key("model-body").w_full().child(sheet)); }
    let shell = el().key("model-shell").absolute(at.left, at.top).size(at.w, at.h).radius(at.radius).fill(t.raised()).border(1.0, t.hairline_strong())
        // It takes the chip's place and gives way to the panel's own face between two frames: neither may fade.
        .transition(Transition::none());
    popup.h(h)
        .child(still(crate::ui::float_shadow(shell, t)))
        .child(still(el().key("model-body")).absolute(at.left + 1.0, at.top + 1.0).size((at.w - 2.0).max(0.0), (at.h - 2.0).max(0.0)).clip_rounded((at.radius - 1.0).max(0.0)).opacity(at.ink.max(UNSEEN))
            .child(still(sheet).absolute(-at.left - 1.0, -at.top - 1.0).w(w)))
}

fn search_row(s: &State, rows: &[ModelInfo]) -> El {
    let t = &s.theme;
    let Some(picker) = &s.picker else { return row() };
    let comparing = picker.comparing;
    // Each model once: a favorite is listed in its own group and in its provider's.
    let count = rows.iter().map(|m| m.key.as_str()).collect::<std::collections::HashSet<_>>().len();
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
                    picker.relist();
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
            let used = search_key(s, &k.key);
            if used { follow(s, tx); }
            used
        })
        .on_submit(|s: &mut State, _tx: &mut rune::Tx| choose_active(s))
        .build(&s.kit)
        .key("model-search-input")
        // Alt+Up/Down reorders the active favourite; preview runs before the editor's own key
        // handling, which would otherwise reset the active row (start_extras_ui.rs).
        .on_key_preview(|s: &mut State, k: &rune::KeyEvent, _tx: &mut rune::Tx| crate::start_extras_ui::fav_keyboard(s, k));
    let compare_button = row()
        .key("model-compare")
        .role("button")
        .label("Compare models")
        .focusable(true)
        .checked(comparing)
        .h(30.0)
        .px(10.0)
        .radius(8.0)
        .center_y()
        .fill(if comparing { t.active() } else { Color::TRANSPARENT })
        .hover(if comparing { t.active() } else { t.hover() })
        .press_scale(theme::PILL_PRESS)
        .press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
        .on_press(|s: &mut State| {
            compare(s);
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
        .child(text("Compare").font(TextStyle::new(12.0, 500.0).lh(16.0)).color(if comparing { t.text } else { t.text_2 }));
    row()
        .key("model-search")
        .w_full()
        .h(48.0)
        .pl(14.0)
        .pr(8.0)
        .gap(8.0)
        .center_y()
        .child(icon("model-search-mark", icons::SEARCH, 16.0, t.muted))
        .child(el().grow(1.0).min_w(0.0).child(field))
        .child(text(format!("{count} {}", if count == 1 { "model" } else { "models" })).font(TextStyle::new(12.0, 400.0).lh(16.0)).color(t.muted).mr(4.0))
        .child(crate::ripple::on(compare_button, "model-compare", 8.0, t.text, 0.14))
        .child(
            icon_button("model-refresh", if picker.refreshing { icons::RAYS } else { icons::REFRESH }, "Refresh models", t.muted, t)
                .size(30.0, 30.0)
                .opacity(if picker.refreshing { 0.55 } else { 1.0 })
                .on_press(|s: &mut State| refresh(s))
                .on_key(|s: &mut State, k: &rune::KeyEvent, tx: &mut rune::Tx| {
                    if matches!(k.key, rune::Key::Tab) {
                        if k.mods.shift { tx.focus("model-compare", true); }
                        else if !focus_strip(s, tx) { close(s); }
                        return true;
                    }
                    if matches!(k.key, rune::Key::Escape) { close(s); return true; }
                    false
                }),
        )
}

/// How many models are hidden, and the switch that shows them.
fn hidden_toggle(t: &Theme, showing: bool, total: usize) -> El {
    let words = format!("{} {total} hidden {}", if showing { "Leave out" } else { "Show" }, if total == 1 { "model" } else { "models" });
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
        .radius(8.0)
        .hover(t.hover())
        .press_scale(theme::PILL_PRESS)
        .press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
        .on_press(|s: &mut State| {
            if let Some(picker) = &mut s.picker { picker.show_hidden = !picker.show_hidden; picker.filter = "all".into(); picker.jump += 1; }
            refocus_search(s);
        })
        .child(icon("hidden-mark", if showing { icons::EYE_OFF } else { icons::EYE }, 13.0, t.muted))
        .child(text(words).font(TextStyle::new(12.0, 400.0).lh(16.0)).color(t.muted));
    crate::ripple::on(hidden, "model-hidden-toggle", 8.0, t.text, 0.14)
}

thread_local! {
    /// Where the filters are scrolled to and how wide a page of them is, for the buttons that page them: a press reads
    /// it, so nothing is drawn again while they move.
    static FILTERS_AT: std::cell::Cell<(f32, f32)> = const { std::cell::Cell::new((0.0, 0.0)) };
    /// When one of those buttons was last pressed: it goes at its end, and one press too many must not pick the filter
    /// that was under it.
    static STEPPED: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

/// How far an end's button and the fade past it reach over the filters.
const STEP_W: f32 = 48.0;

/// The button over each end of the filters while there is more past it (`side-scroll.ts` on the web): on the panel's own
/// material, solid under the button and then fading. For a mouse: the arrow keys already walk the filters.
fn filter_steps(t: &Theme) -> [Option<El>; 2] {
    use rune::memo::window_layout_with;
    let ends = window_layout_with("model-filters", |r| (r[0], r[2]))
        .and_then(|(from, room)| window_layout_with("model-filter-row", move |r| (r[0] < from - 1.0, r[0] + r[2] > from + room + 1.0)));
    let (back, on) = ends.unwrap_or((false, false));
    let step = |key: &str, glyph: Glyph, label: &str, dir: f32| {
        let button = crate::ui::icon_button_sized(key, glyph, label, t.muted, t, 24.0, 12.0).focusable(false).wheel_passes_below()
            .on_press(move |_: &mut State, tx: &mut rune::Tx| {
                let (at, page) = FILTERS_AT.get();
                STEPPED.set(Some(std::time::Instant::now()));
                // Half of what shows, so what one end's button covers is whole on the next page.
                tx.scroll_to_glide("model-filters", (at + dir * page * 0.5).max(0.0), 0.0, rune::ScrollGlide::new());
            });
        let (left, right) = if dir < 0.0 { (Some(1.0), None) } else { (None, Some(1.0)) };
        let fade = 20.0 / STEP_W;
        let veil = row().key(format!("{key}-end")).pin(left, Some(0.0), right, None).size(STEP_W, 28.0).px(3.0).center_y().fill(t.raised())
            .wheel_passes_below()
            .transition(Transition::opacity()).transition_motion(theme::ENTER, theme::LEAVE);
        if dir < 0.0 { veil.mask_fade_x(0.0, fade).child(button) } else { veil.mask_fade_x(fade, 0.0).justify_end().child(button) }
    };
    [
        back.then(|| step("model-filters-back", icons::CHEVRON_LEFT, "Earlier filters", -1.0)),
        on.then(|| step("model-filters-on", icons::CHEVRON_RIGHT, "More filters", 1.0)),
    ]
}

/// One row of filters that scrolls sideways (a plain mouse turns its wheel over it, or presses the button over an end),
/// under the web's sliding face.
fn filter_strip(t: &Theme, filters: &[ModelFilter], chosen: usize) -> El {
    let mut strip = row().key("model-filter-row").px(11.0).gap(2.0).h(28.0).shrink_by(0.0);
    let at = |key: &str| rune::memo::layout_with(key, |r| (r[0], r[2]));
    if let (Some((row_x, _)), Some((x, w))) = (at("model-filter-row"), at(&format!("model-filter-{chosen}"))) {
        let (left, width, _) = crate::sliding_indicator::place("model-filter", x - row_x, w, false, false);
        strip = strip.child(el().key("model-filter-face").absolute(left, 0.0).size(width, 28.0).radius(8.0).fill(t.active()).frame_motion(rune::Anim::INSTANT));
    }
    for (i, filter) in filters.iter().enumerate() {
        let on = i == chosen;
        let id = filter.id.clone();
        let (last, count) = (filters.len() - 1, filter.count.to_string());
        strip = strip.child(row()
            .key(format!("model-filter-{i}"))
            .role("button")
            .label(format!("{} {count}", filter.label))
            .checked(on)
            .focusable(on)
            .h(28.0)
            .px(10.0)
            .gap(5.0)
            .radius(8.0)
            .shrink_by(0.0)
            .center_y()
            .press_scale(theme::PILL_PRESS)
            .press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                if STEPPED.get().is_some_and(|at| at.elapsed().as_millis() < 700) { return; }
                pick_filter(s, &id);
                tx.scroll_into_view_in("model-filters", format!("model-filter-{i}"));
            })
            .on_key(move |s: &mut State, k: &rune::KeyEvent, tx: &mut rune::Tx| {
                match k.key {
                    rune::Key::Left | rune::Key::Right => step_filter(s, if k.key == rune::Key::Left { i.saturating_sub(1) } else { (i + 1).min(last) }, tx),
                    rune::Key::Down => refocus_search(s),
                    rune::Key::Tab if k.mods.shift => tx.focus("model-refresh", true),
                    rune::Key::Tab | rune::Key::Escape => close(s),
                    _ => return false,
                }
                true
            })
            .child(text(filter.label.clone()).font(TextStyle::new(12.0, 500.0).lh(16.0)).color(if on { t.text } else { t.muted }))
            .child(text(count).font(TextStyle::new(12.0, 400.0).lh(16.0)).color(t.muted)));
    }
    let filters = el().key("model-filters").role("group").label("Show models from").w_full().h(36.0)
        .scroll_x().scroll_x_wheel(true).scroll_margin(STEP_W)
        .on_scroll_offset(|pos| FILTERS_AT.set((pos.offset[0], pos.viewport[0])))
        .child(strip);
    // The panel's 1 px border is drawn inside its box, and neither the filters nor an end's fade may lie over it.
    let bar = el().key("model-filter-bar").w_full().h(36.0).px(1.0).child(filters);
    filter_steps(t).into_iter().flatten().fold(bar, El::child)
}

/// Show one filter's models, from the first; typing goes on in the search.
fn pick_filter(s: &mut State, id: &str) {
    if let Some(picker) = &mut s.picker {
        if picker.filter != id { picker.filter = id.into(); picker.relist(); picker.middle = true; }
    }
    refocus_search(s);
}

/// Left and Right walk the strip and keep the keyboard on it.
fn step_filter(s: &mut State, to: usize, tx: &mut rune::Tx) {
    let Some(source) = current_source(s) else { return };
    let Some(picker) = &mut s.picker else { return };
    let Some(filter) = strip(&source, &picker.filter).0.into_iter().nth(to) else { return };
    if picker.filter != filter.id { picker.filter = filter.id; picker.relist(); picker.middle = true; }
    let key = format!("model-filter-{to}");
    tx.focus_when_shown(key.clone(), true);
    tx.scroll_into_view_in("model-filters", key);
}

/// Put the keyboard on the chosen filter; false when there is no strip.
fn focus_strip(s: &mut State, tx: &mut rune::Tx) -> bool {
    let (Some(source), Some(picker)) = (current_source(s), &s.picker) else { return false };
    let (filters, chosen) = strip(&source, &picker.filter);
    if !filters.is_empty() { tx.focus(format!("model-filter-{chosen}"), true); }
    !filters.is_empty()
}

/// A key moved the highlight: its row comes into view, and the first row brings its heading with it.
fn follow(s: &State, tx: &mut rune::Tx) {
    let Some(picker) = &s.picker else { return };
    if picker.active == 0 { tx.scroll_to_y("model-list", 0.0); }
    else { tx.scroll_into_view_in("model-list", line_key(picker.active)); }
}

/// The one highlight: it glides from row to row, and arrives in place when it has far to go (a new `jump` is a new face).
fn highlight(t: &Theme, jump: u32, top: f32, height: f32) -> El {
    el()
        .key(format!("model-face-{jump}"))
        .pin(Some(5.0), Some(top), Some(5.0), None)
        .h(height)
        .radius(8.0)
        .fill(t.active())
        
        .frame_motion(theme::ENTER)
        .transition(Transition::opacity())
        .transition_motion(theme::HOVER, rune::Anim::INSTANT)
        .child(el().pin(Some(0.0), Some(9.0), None, Some(9.0)).w(3.0).radius(1.5).fill(t.accent))
}

/// The strip under the list: the highlighted model's whole key, and what its harness declared about it. It picks nothing.
fn foot(t: &Theme, model: &ModelInfo) -> El {
    let style = TextStyle::new(12.0, 400.0).lh(16.0);
    let fact = |key: &str, glyph: Glyph, words: String| row().gap(5.0).shrink_by(0.0).center_y().child(icon(key.to_string(), glyph, 13.0, t.muted)).child(text(words).font(style).color(t.muted));
    let range = match (model.levels.first(), model.levels.last()) {
        (Some(low), Some(top)) if low != top => format!("{} to {}", level_title(low), level_title(top)),
        (Some(only), _) => level_title(only),
        _ if model.reasoning == Some(true) => "Reasoning".into(),
        _ => String::new(),
    };
    let mut words = row().key(format!("model-foot-{}", model.key.replace('/', "~"))).w_full().h(35.0).gap(12.0).center_y()
        .transition(Transition::offset(0.0, 4.0).combined(Transition::opacity()))
        .transition_motion(theme::ENTER, rune::Anim::INSTANT)
        .child(text(model.key.clone()).font(theme::mono_small_plain()).color(t.text_2).truncate().grow(1.0).min_w(0.0));
    if !range.is_empty() { words = words.child(fact("foot-levels", icons::GAUGE, range)); }
    if model.vision == Some(true) { words = words.child(fact("foot-sees", icons::IMAGE, "Reads images".into())); }
    el().key("model-foot").w_full().h(36.0).px(16.0).border_sides([1.0, 0.0, 0.0, 0.0], t.hairline()).child(words)
}

/// The levels the start screen's effort menu offers: the chosen model's own when it lists them (omp's
/// per-model efforts), else the harness's (`StartScreen.tsx`'s `levelsOf`).
pub(crate) fn start_levels(s: &State) -> Vec<String> { levels_of(&s.start.catalog, s.start.model.as_deref()) }

/// The levels a model takes (the harness's default when none is picked): its own list, else the harness's.
pub(crate) fn levels_of(catalog: &awui_client::ModelCatalog, model: Option<&str>) -> Vec<String> {
    let key = model.or_else(|| catalog.default_model.as_ref().map(|d| d.model.as_str()));
    let own = key.and_then(|key| catalog.models.iter().find(|m| m.key == key).map(|m| m.levels.clone())).filter(|levels| !levels.is_empty());
    own.unwrap_or_else(|| catalog.thinking_levels.clone())
}

/// That menu's stops: no level at all (the model's own default) first, then its levels weakest first.
pub(crate) fn start_stops(s: &State) -> Vec<String> {
    std::iter::once(String::new()).chain(start_levels(s)).collect()
}

/// A stop's words: no level at all is the model's own default.
pub(crate) fn start_level_title(level: &str) -> String {
    if level.is_empty() { "Model default".into() } else { level_title(level) }
}

/// Commit a stop as the start screen's own thinking level, on the shared slider's geometry.
pub(crate) fn set_start_thinking(s: &mut State, stop: usize) {
    let stops = start_stops(s);
    s.start.effort_stop = stop.min(stops.len().max(2) - 1);
    s.effort_last_stop = s.start.effort_stop;
    s.start.thinking = crate::ui::level_at(s.start.effort_stop, &stops);
}

/// Seat the shared slider's bead at rest on the start screen's level when its menu opens, as the web's slider
/// mounts on its value (the composer's popover may have left it on another track).
pub(crate) fn sync_start_effort(s: &mut State) {
    let stops = start_stops(s);
    s.start.effort_stop = seat_effort(s, &stops, &s.start.thinking.clone());
}

/// Put the shared slider's bead on a level's stop, still; the stop it stands on.
pub(crate) fn seat_effort(s: &mut State, stops: &[String], level: &str) -> usize {
    let stop = crate::ui::stop_for_level(Some(level), stops);
    let xs = crate::effort_stops(stops.len(), crate::ui::TRACK_W);
    s.effort = crate::effort::initial_state(xs[stop.min(xs.len() - 1)], &xs);
    s.effort.from = stop;
    stop
}

/// The prefs-shaped list the compare order ranks (favorites marked, hidden apart, custom added).
fn shaped_models(source: &ModelSource) -> Vec<ModelInfo> {
    model_prefs::apply_model_prefs(&source.models, source.prefs.as_ref(), &[source.current.clone(), source.default_model.clone()]).shown
}

/// The compare list: the filter's models by strength, favorites first.
fn compare_rows(source: &ModelSource, query: &str, filter: &str) -> Vec<ModelInfo> {
    let favorites = source.prefs.as_ref().map(|p| p.favorites.clone()).unwrap_or_default();
    compare_models(&within(source, &shaped_models(source), filter), query, &favorites)
}

/// In a list the person made, or the hidden one, rows come from every provider: each says which.
fn by_provider(models: &[ModelInfo]) -> std::collections::BTreeMap<String, String> {
    models.iter().map(|m| (m.key.clone(), m.provider_name.clone().unwrap_or_else(|| m.provider.clone()))).collect()
}

/// A provider's quiet heading with its count, in the panel's own material: it stays while its rows pass under it.
fn group_head(label: &str, count: usize, t: &Theme) -> El {
    let style = |weight: f32| TextStyle::new(12.0, weight).lh(16.0);
    row()
        .w_full()
        .h(HEAD)
        .px(15.0)
        .pt(4.0)
        .gap(8.0)
        .fill(t.raised())
        .center_y()
        .sticky_top(0.0)
        .child(text(label.to_string()).font(style(500.0)).color(t.muted).truncate().grow(1.0).min_w(0.0))
        .child(text(count.to_string()).font(style(400.0)).color(t.muted))
}

/// A model family's mark: the maker's own where awui ships it, else its initial, on a faint tile of its hue.
fn family_mark(t: &Theme, name: &str, index: usize) -> El {
    let mark = model_rows::model_mark(name);
    let hue = match mark.hue { "info" => t.info, "thinking" => t.thinking, "orange" => t.orange, "link" => t.link, _ => t.accent };
    let ink = theme::srgb_mix(hue, t.text, 0.18);
    let tile = el().key(format!("model-mark-{index}")).size(24.0, 24.0).radius(7.0).fill(hue.alpha(0.16)).center().shrink_by(0.0);
    match mark.art.and_then(crate::harness_mark::mark) {
        Some(pixels) => tile.child(el().size(15.0, 15.0).pixels_fit(&pixels, rune::SurfaceFit::Fit).pixels_tint(ink)),
        None => tile.child(text(mark.letter).font(TextStyle::new(12.0, 600.0).lh(16.0)).color(ink)),
    }
}

/// What a favorite row needs to be dragged: its place among the favorites, their keys, and their boxes.
type FavDragRow = (usize, std::sync::Arc<[String]>, std::sync::Arc<[(f32, f32)]>);

/// One model row, as columns so the same fact is at the same place all the way down: the family's mark, the name, the
/// strongest level, and whether it reads images. The check, or a favorite's star, follows the name; Hide and the star's
/// button take the last two places while the row is the active one. The id and the full level range are said once, in the strip at the foot.
fn model_row(s: &State, model: &ModelInfo, index: usize, active: usize, section: Option<&Section>, from: Option<&str>, unique: bool, fav: Option<FavDragRow>, score: Option<&str>) -> El {
    let t = &s.theme;
    let key = model.key.clone();
    let name = model.name.clone();
    let compare = section.is_none();
    let is_active = index == active;
    let current = s.picker_current_model().as_deref() == Some(model.key.as_str());
    let favorite = model.favorite == Some(true);
    let hidden = section.is_some_and(|s| s.hidden);
    let add = section.is_some_and(|s| s.provider == "Add");
    let custom = model.custom == Some(true);
    let quiet = TextStyle::new(12.0, 400.0).lh(16.0);
    let ink = if hidden { t.muted } else if is_active || current { t.text } else { t.text_2 };

    let query = s.picker.as_ref().map_or("", |p| p.query.text.as_str());
    let mut at = 0usize;
    let mut spans = Vec::new();
    for part in model_rows::name_parts(&name, query) {
        if part.hit { spans.push(Span::new(at, at + part.text.len()).color(t.accent)); }
        at += part.text.len();
    }
    let mut label = text(name.clone()).font(TextStyle::new(14.0, if current { 600.0 } else { 400.0 }).lh(20.0)).color(ink).truncate().min_w(0.0).shrink();
    if !spans.is_empty() { label = label.spans(spans); }
    // The name flies to the chip when its row is chosen, so it must be the only one of its key on screen.
    if unique && !current && !compare && !hidden && !add && s.session.is_some() {
        label = label.key(format!("option-label-{index}")).matched(format!("choice-model-{key}")).matched_motion(theme::SPRING_ANIM);
    }
    let mut title = row().min_w(0.0).gap(8.0).center_y().child(label);
    if let Some(from) = from { title = title.child(text(from.to_string()).font(quiet).color(t.muted).truncate().min_w(0.0).shrink_by(1000.0).pt(1.0)); }

    let mut r = row()
        .key(format!("model-opt-{index}"))
        .role("option")
        .label(name.clone())
        .focusable(false)
        .checked(current)
        .w_full()
        .h(if compare { COMPARE_ROW } else { ROW })
        .pl(10.0)
        .pr(8.0)
        .gap(8.0)
        .radius(8.0)
        .center_y()
        .on_press({
            let key = key.clone();
            move |s: &mut State| choose(s, &key)
        })
        .child(family_mark(t, &name, index).opacity(if hidden { 0.55 } else { 1.0 }));
    // A favorite's star is filled as well as tinted.
    let star_glyph = Glyph { fill: if favorite { icons::STAR.stroke } else { "" }, ..icons::STAR };
    let star = |shown: bool| {
        let key = key.clone();
        row_action(&format!("model-fav-{index}"), star_glyph, &format!("{} {name}", if favorite { "Unfavorite" } else { "Favorite" }), if favorite { t.accent } else { t.muted }, shown, move |s: &mut State| save_pref(s, PrefEdit::Favorite, &key))
    };
    let check = || icon("model-check", icons::CHECK, 14.0, t.accent);
    if compare {
        let mut caps = row().w_full().min_w(0.0).gap(12.0);
        for (i, line) in capability_lines(model).into_iter().enumerate() {
            let line = text(line).font(quiet).color(t.muted).truncate();
            caps = caps.child(if i == 0 { line.min_w(0.0).shrink() } else { line.shrink_by(0.0) });
        }
        if let Some(score) = score { caps = caps.child(text(score.to_string()).font(quiet).color(t.muted).shrink_by(0.0)); }
        r = r.child(col().grow(1.0).min_w(0.0).gap(1.0).child(title.w_full()).child(caps));
        r = r.child(slot().child(if current && !is_active { check() } else { star(favorite || is_active) }));
    } else if add {
        r = r.child(title.shrink())
            .child(text("Not listed by the harness: it is sent as typed").font(quiet).color(t.muted).truncate().grow(1.0).shrink_by(1000.0).min_w(0.0));
    } else {
        if current { title = title.child(check().shrink_by(0.0)); }
        else if favorite && !hidden {
            title = title.child(icon("model-starred", star_glyph, 12.0, t.accent).shrink_by(0.0).opacity(if is_active { 0.0 } else { 1.0 }).opacity_motion(theme::HOVER));
        }
        r = r.child(title.grow(1.0));
        // The ceiling, not the level in force (that one is on the chip), so assistive tech hears it in full.
        let mut third = row().min_w(24.0).h(24.0).shrink_by(0.0).center_y().justify_end();
        let word = model_rows::level_word(model);
        if !word.is_empty() {
            let full = model.levels.last().map(|l| level_title(l)).unwrap_or_default();
            third = third.child(text(word).font(quiet).color(t.muted).shrink_by(0.0).label(format!("Reasoning up to {full}"))
                .opacity(if is_active && !hidden { 0.0 } else { 1.0 }).opacity_motion(theme::HOVER));
        }
        let shown = is_active || hidden;
        let hide = {
            let key = key.clone();
            row_action(&format!("model-hide-{index}"), if custom { icons::X } else if hidden { icons::EYE } else { icons::EYE_OFF },
                &format!("{} {name}", if custom { "Remove" } else if hidden { "Show" } else { "Hide" }), t.muted, shown,
                move |s: &mut State| save_pref(s, if custom { PrefEdit::Remove } else { PrefEdit::Hide }, &key))
        };
        let mut fourth = slot();
        if model.vision == Some(true) && !shown { fourth = fourth.child(icon("model-sees", icons::IMAGE, 14.0, t.muted).opacity(0.75)); }
        // A hidden row has no star, and its Show is always there: it leaves the level in view.
        if hidden { fourth = fourth.child(hide.absolute(0.0, 0.0)); }
        else {
            third = third.child(hide.pin(None, Some(0.0), Some(0.0), None));
            fourth = fourth.child(star(is_active).absolute(0.0, 0.0));
        }
        r = r.child(third).child(fourth);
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
    // Rows that scroll under a still pointer must not take the highlight back from the keyboard: after a key, only a
    // pointer that moves does.
    if s.picker.as_ref().is_some_and(|p| p.keyed) {
        return r.on_pointer_move(move |s: &mut State, _| {
            if let Some(picker) = &mut s.picker { picker.keyed = false; picker.point(index); }
        });
    }
    r.on_hover(move |s: &mut State| {
        if let Some(picker) = &mut s.picker { if !picker.keyed { picker.point(index); } }
    })
}

/// One of a row's two 24 px places.
fn slot() -> El {
    el().size(24.0, 24.0).shrink_by(0.0).center()
}

/// A row's own star/hide control: acts on the prefs and never picks the row.
fn row_action(key: &str, glyph: Glyph, label: &str, ink: Color, visible: bool, act: impl Fn(&mut State) + 'static) -> El {
    let r = el()
        .key(key.to_string())
        .role("button")
        .label(label.to_string())
        .focusable(false)
        .size(24.0, 24.0)
        .radius(7.0)
        .center()
        .opacity(if visible { 1.0 } else { 0.0 })
        .opacity_motion(theme::HOVER)
        .hover(ink.alpha(0.10))
        .press_scale(theme::PILL_PRESS)
        .press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
        .on_press(act)
        .child(icon("glyph", glyph, 13.0, ink));
    crate::ripple::on(r, key, 7.0, ink, 0.14)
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

/// The agent list's popover, in the face the other composer menus share (menus_ui's `popup`, widened): anchored above
/// the chip, raised, hairlined, gliding in from 8 px toward the chip and back out (`theme::picker`).
pub fn popup(t: &Theme, key: &str, chip: &str, width: f32) -> El {
    let pop = shell(key, chip, width, "Primary agent")
        .clip_rounded(12.0)
        .fill(t.raised())
        .border(1.0, t.hairline())
        .transition(theme::picker(8.0))
        .transition_motion(theme::PICK_IN, theme::PICK_OUT);
    crate::ui::float_shadow(pop, t)
}

/// The model panel's place: `poured` gives it a face. It is there at once, since its surface pours out of the chip, and
/// it leaves drawn back toward the chip by a clip, which costs one small slide and no layout.
pub fn model_popup(host: PickerHost) -> El {
    let leave = Effect { reveal: Some(Reveal { edge: Edge::Bottom, feather: 0.0 }), offset: Vec2::new(0.0, 8.0), opacity: 0.0, ..Effect::IDENTITY };
    let chip = chip_key(host);
    shell(panel_key(host), chip, 440.0, "Choose a model")
        .transition(Transition { insertion: Effect::IDENTITY, removal: leave, ..Transition::opacity() })
        .transition_motion(theme::PICK_IN, theme::PICK_OUT)
}

fn shell(key: &str, chip: &str, width: f32, label: &str) -> El {
    col()
        .key(key.to_string())
        .role("dialog")
        .label(label.to_string())
        .anchored(chip.to_string(), Side::Top, Align::Start, 8.0)
        // A narrow window keeps the popover whole, 8 px inside each edge.
        .w(width.min(crate::ui::window_width() - 16.0))
        .radius(12.0)
        .on_escape(|s: &mut State, _tx: &mut rune::Tx| close(s))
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
    let models = s.catalogue.chat(s);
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
        models: s.start.catalog.models.clone().into(),
        current: s.start.model.clone(),
        default_model: default,
        prefs: s.start.model_prefs.get(&s.start.harness).cloned(),
        recents: s.prefs.strings(&format!("recentModels.{}", s.start.harness)),
    }
}

/// The new side chat form's model source: the catalogue of the harness picked there.
fn side_source(s: &State) -> ModelSource {
    let ask = &s.side_question;
    ModelSource {
        harness: ask.pick.harness.clone(),
        models: ask.catalog.models.clone().into(),
        current: ask.pick.model.clone(),
        default_model: ask.catalog.default_model.as_ref().map(|d| d.model.clone()),
        prefs: s.model_prefs.get(&ask.pick.harness).cloned(),
        recents: s.prefs.strings(&format!("recentModels.{}", ask.pick.harness)),
    }
}

/// The chat beside's own list and model.
fn beside_source(s: &State) -> ModelSource {
    let value = s.side.session.as_ref().map(|session| &session.value);
    let harness = value.and_then(|v| v["harnessId"].as_str()).unwrap_or_default().to_string();
    ModelSource {
        models: crate::side_ui::models(s).into(),
        current: value.and_then(|v| v["config"]["model"].as_str()).map(str::to_string),
        default_model: None,
        prefs: s.model_prefs.get(&harness).cloned(),
        recents: s.prefs.strings(&format!("recentModels.{harness}")),
        harness,
    }
}

/// What a picker on this surface reads.
pub(crate) fn source_of(s: &State, host: PickerHost) -> ModelSource {
    match host { PickerHost::Chat => chat_source(s), PickerHost::Start => start_source(s), PickerHost::Side => side_source(s), PickerHost::Beside => beside_source(s), PickerHost::Compare(at) => crate::compare_ui::source(s, at) }
}

/// The source the open picker actually reads, for key handling and choices.
fn current_source(s: &State) -> Option<ModelSource> { Some(source_of(s, s.picker.as_ref()?.host)) }

/// Switch between the list and Compare, each starting on the model in use as the panel itself does.
fn compare(s: &mut State) {
    let Some(picker) = &mut s.picker else { return };
    picker.comparing = !picker.comparing;
    picker.near = false;
    picker.relist();
    picker.middle = true;
    let (on, searching) = (picker.comparing, !picker.query.text.is_empty());
    if on { crate::frontier_ui::load(s); }
    let current = s.picker_current_model();
    let at = open_rows(s).iter().position(|m| Some(m.key.as_str()) == current.as_deref()).filter(|_| !searching);
    if let (Some(picker), Some(at)) = (&mut s.picker, at) { picker.active = at; }
}

/// The pointer is on a chart's dot, which stands for `models` (or on none): the first row that is one of them takes the
/// highlight and comes into view. Whether anything changed.
pub(crate) fn point_at(s: &mut State, models: Option<&[String]>, tx: &mut rune::Tx) -> bool {
    let row = models.and_then(|models| open_rows(s).iter().position(|m| models.contains(&m.key)));
    let Some(picker) = &mut s.picker else { return false };
    let mut changed = std::mem::replace(&mut picker.near, row.is_some()) != row.is_some();
    if let Some(row) = row.filter(|row| *row != picker.active) {
        picker.point(row);
        picker.keyed = false;
        follow(s, tx);
        changed = true;
    }
    changed
}

/// The flat rows the open picker navigates: the compare list when comparing, else the sections.
fn open_rows(s: &State) -> Vec<ModelInfo> {
    let Some(picker) = &s.picker else { return vec![] };
    let Some(source) = current_source(s) else { return vec![] };
    let filter = chosen_filter(&source, &picker.filter);
    if picker.comparing { return compare_rows(&source, &picker.query.text, &filter); }
    filtered(&source, &picker.query.text, picker.show_hidden, &filter).1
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
            PickerHost::Side => self.side_question.pick.model.clone().or_else(|| self.side_question.catalog.default_model.as_ref().map(|d| d.model.clone())),
            PickerHost::Beside => self.side.session.as_ref().and_then(|session| session.value["config"]["model"].as_str()).map(str::to_string),
            PickerHost::Compare(at) => { let source = crate::compare_ui::source(self, at); source.current.or(source.default_model) }
        }
    }

    /// Open the composer's model picker, with `typed` already searched (a letter on the focused chip).
    pub(crate) fn open_model_picker(&mut self, typed: &str) {
        self.open_model_picker_on(if self.session.is_none() { PickerHost::Start } else { PickerHost::Chat }, typed);
    }

    pub(crate) fn open_model_picker_on(&mut self, host: PickerHost, typed: &str) {
        self.close_pops();
        let mut picker = PickerState::new(PickKind::Model, host);
        picker.query = TextEdit::new(typed);
        picker.query_seen = typed.to_string();
        // Type-ahead takes the first match; opened plain, the current model is the active row.
        let source = source_of(self, host);
        let current = source.current.clone().or_else(|| source.default_model.clone());
        let flat = sections(&source, typed, false).1;
        picker.active = if typed.is_empty() { flat.iter().position(|m| Some(m.key.as_str()) == current.as_deref()).unwrap_or(0) } else { 0 };
        picker.query.focused = true;
        // A scene is built before the first frame: it stands open, and nothing pours.
        if self.now > 0.0 && !self.reduced_motion() && crate::appearance_ui::liquid(self) { picker.pour = Pour::New; }
        self.draft.focused = false;
        self.side_question.text.focused = false;
        self.compare.prompt.focused = false;
        if host == PickerHost::Start { self.start.menu = None; }
        self.picker = Some(picker);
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
    let source = source_of(s, host);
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
        PickerHost::Side => crate::side_ui::choose_model(s, key),
        PickerHost::Compare(at) => crate::compare_ui::choose_model(s, at, key),
        PickerHost::Beside => {
            if source.current.as_deref() != Some(key) { s.side_request(crate::r2::SideRequest::Config(serde_json::json!({ "model": key }))); }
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
    let harness = source_of(s, picker.host).harness;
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
        PickerHost::Chat | PickerHost::Side | PickerHost::Beside | PickerHost::Compare(_) => s.session.as_ref().map(|session| session.chat_client()).or_else(|| s.start_client()),
        PickerHost::Start => s.start_client().or_else(|| s.base.clone().and_then(|base| awui_client::Client::new(&base).ok())),
    };
    let Some(client) = client else {
        // Offline fixtures keep the choice for this run only (never a fake server write).
        match picker.host {
            PickerHost::Chat | PickerHost::Side | PickerHost::Beside | PickerHost::Compare(_) => { s.model_prefs.insert(harness, next); }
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
            // An empty map is an answer too: the last favorite was taken off and nothing else is set.
            .and_then(|saved| saved.values.model_prefs.into_iter()
                .map(|(id, prefs)| serde_json::from_value::<ModelPrefs>(prefs).map(|prefs| (id, prefs)).map_err(|e| e.to_string()))
                .collect());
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
        PickerHost::Side => {
            if let Some(picker) = &mut s.picker { picker.refreshing = true; }
            crate::side_ui::read_models(s, true);
        }
        PickerHost::Compare(at) => {
            let harness = source_of(s, PickerHost::Compare(at)).harness;
            if let Some(picker) = &mut s.picker { picker.refreshing = true; }
            crate::compare_ui::read_models(s, &harness, true);
        }
        PickerHost::Chat | PickerHost::Beside => {
            let Some(session) = (if host == PickerHost::Chat { &s.session } else { &s.side.session }) else { return };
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
        // Neither has a role choice of its own.
        PickerHost::Side | PickerHost::Beside | PickerHost::Compare(_) => {}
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
    let host = s.picker.as_ref().map(|p| p.host);
    s.picker = None;
    if host == Some(PickerHost::Start) { s.start.menu = None; }
    match host {
        Some(PickerHost::Side) => s.side_question.text.focused = true,
        Some(PickerHost::Compare(_)) => s.compare.prompt.focused = true,
        Some(PickerHost::Beside) => s.side.draft.focused = true,
        _ => s.draft.focused = true,
    }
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
        ModelInfo { key: key.into(), provider: provider.into(), id: id.into(), name: name.into(), provider_name: None, reasoning: Some(!levels.is_empty()), vision: key.starts_with("anthropic/").then_some(true), levels: levels.iter().map(|l| (*l).into()).collect(), favorite: None, custom: None }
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

/// `model-picker-chart`: Compare with the catalogue's scores on.
pub fn scene_model_chart(s: &mut State) {
    scene_model_picker(s);
    let score = |key: &str, name: &str, score: f64, price: f64| awui_client::ModelScore { key: key.into(), name: name.into(), score, price };
    s.scores.models = vec![
        score("claude-opus-4-6", "Claude Opus 4.6", 59.0, 10.0),
        score("gpt-5-5", "GPT-5.5", 60.0, 11.25),
        score("claude-sonnet-4-6", "Claude Sonnet 4.6", 47.0, 6.0),
        score("deepseek-v4-1-pro", "DeepSeek V4.1 Pro", 50.0, 1.2),
        score("glm-5-3-flash", "GLM-5.3-Flash", 38.0, 0.2),
        score("deepseek-v4-1-flash", "DeepSeek V4.1 Flash", 42.0, 0.18),
    ];
    if let Some(picker) = &mut s.picker { picker.active = 0; picker.comparing = true; }
}

/// `model-picker-many`: more providers than the strip of filters holds.
pub fn scene_model_many(s: &mut State) {
    scene_model_picker(s);
    let one = s.start.catalog.models[0].clone();
    for (provider, count) in [("commandcode", 7), ("local2", 1), ("openai", 4), ("openrouter", 9), ("google", 3), ("mistral", 2)] {
        s.start.catalog.models.extend((0..count).map(|n| ModelInfo { key: format!("{provider}/model-{n}"), provider: provider.into(), id: format!("model-{n}"), name: format!("Model {n}"), ..one.clone() }));
    }
    s.open_model_picker("");
}

/// 153 models, as a person with several providers has.
#[cfg(test)]
fn huge(one: &ModelInfo) -> Vec<ModelInfo> {
    [("opencode-go", 13), ("commandcode", 119), ("local2", 1), ("openai", 9), ("google", 7)].into_iter().flat_map(|(provider, count)| {
        (0..count).map(move |n| ModelInfo { key: format!("{provider}/model-{n}"), provider: provider.into(), id: format!("model-{n}"), name: format!("Model {n} {provider}"), ..one.clone() })
    }).collect()
}
#[cfg(test)]
fn scene_model_huge(s: &mut State) {
    scene_model_picker(s);
    let one = s.start.catalog.models[0].clone();
    s.start.catalog.models.extend(huge(&one));
}
#[cfg(test)]
fn scene_model_huge_chat(s: &mut State) {
    scene_model_chat(s);
    let one = s.start.catalog.models[0].clone();
    let more = huge(&one).into_iter().map(|m| serde_json::to_value(m).unwrap());
    s.session.as_mut().unwrap().value["config"]["models"].as_array_mut().unwrap().extend(more);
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
        ModelSource { harness: "fake".into(), models: models.into(), current: None, default_model: None, prefs: Some(prefs), recents: vec![] }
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

    /// Frame times with a big catalogue, headless: `cargo test --profile fast picker_frame_times -- --ignored --nocapture`.
    #[test]
    #[ignore = "timing, not a check"]
    fn picker_frame_times() {
        for (chip, scene) in [("start-model", scene_model_huge as fn(&mut State)), ("model-chip", scene_model_huge_chat)] {
            let mut rt = shut_picker(scene);
            for _ in 0..90 { rt.frame(1.0 / 60.0); }
            let time = |rt: &mut rune::Runtime<State>, what: &str, each: &mut dyn FnMut(&mut rune::Runtime<State>, usize)| {
                let mut ms: Vec<f64> = (0..36).map(|i| { let at = std::time::Instant::now(); each(rt, i); rt.frame(1.0 / 60.0); at.elapsed().as_secs_f64() * 1000.0 }).collect();
                let first = ms[0];
                ms.sort_by(f64::total_cmp);
                println!("{chip:>11} {what:<18} first {first:6.2}  p50 {:6.2}  max {:6.2} ms", ms[18], ms[35]);
            };
            time(&mut rt, "opening", &mut |rt, i| if i == 0 { rt.click(chip); });
            for _ in 0..60 { rt.frame(1.0 / 60.0); }
            time(&mut rt, "arrow up", &mut |rt, _| { rt.key(rune::Key::Up.into()); });
            let list = rt.presented("model-list").unwrap().0;
            time(&mut rt, "pointer over rows", &mut |rt, i| { rt.pointer_move(list[0] + 120.0, list[1] + 40.0 + (i as f32 * 41.0) % 300.0); });
            time(&mut rt, "typing", &mut |rt, i| if i < 8 { rt.key(rune::Key::Text("model 12"[i..=i].into()).into()); });
        }
    }

    /// The scene with its picker shut again, on its first frames.
    fn shut_picker(scene: fn(&mut State)) -> rune::Runtime<State> {
        let mut s = State::new();
        scene(&mut s);
        close(&mut s);
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        rt.poll = Some(crate::poll);
        for _ in 0..4 { rt.frame(1.0 / 60.0); }
        rt
    }

    #[test]
    fn a_big_catalogue_builds_only_the_rows_in_sight_and_reaches_all_of_them() {
        let mut rt = shut_picker(scene_model_huge);
        rt.click("start-model");
        let built = |rt: &rune::Runtime<State>| rt.elements().iter().filter(|e| e.role == "option").count();
        // While it pours too: that is when every frame builds the list again.
        for _ in 0..70 { rt.frame(1.0 / 60.0); assert!(built(&rt) < 40, "{} rows built", built(&rt)); }
        let rows = open_rows(&rt.state).len();
        assert!(rows > 150);
        let in_sight = |rt: &rune::Runtime<State>| {
            let active = rt.state.picker.as_ref().unwrap().active;
            let (list, row) = (rt.presented("model-list").unwrap().0, rt.presented(&format!("model-opt-{active}")).unwrap_or_else(|| panic!("row {active} is not built")).0);
            // Clear of the heading that stays at the top.
            assert!(row[1] >= list[1] + HEAD - 1.0 && row[1] + row[3] <= list[1] + list[3] + 1.0, "row {active} at {row:?} in {list:?}");
            let face = rt.elements().into_iter().find(|e| e.key.as_deref().is_some_and(|k| k.starts_with("model-face-")) && !e.exiting).unwrap().rect;
            assert!((face[1] - rt.elements().into_iter().find(|e| e.key.as_deref() == Some(&format!("model-opt-{active}"))).unwrap().rect[1]).abs() < 1.0, "the highlight is on row {active}");
        };
        let settle = |rt: &mut rune::Runtime<State>| { rt.settle_all(); rt.frame(0.0); };
        in_sight(&rt);
        for (key, end) in [(rune::Key::PageUp, 0), (rune::Key::PageDown, rows - 1)] {
            for _ in 0..rows / 8 + 1 { rt.key(key.clone().into()); rt.frame(1.0 / 60.0); }
            assert_eq!(rt.state.picker.as_ref().unwrap().active, end);
            settle(&mut rt);
            in_sight(&rt);
        }
    }

    #[test]
    fn the_search_takes_the_keyboard_from_the_chip_that_opened_it() {
        for (chip, scene) in [("start-model", scene_model_picker as fn(&mut State)), ("model-chip", scene_model_chat)] {
            let mut rt = shut_picker(scene);
            rt.click(chip);
            // Typed while it still pours, as a quick hand does.
            for letter in ["d", "e"] {
                for _ in 0..2 { rt.frame(1.0 / 60.0); }
                rt.key(rune::Key::Text(letter.into()).into());
                rt.frame(1.0 / 60.0);
            }
            assert_eq!(rt.state.picker.as_ref().unwrap().query.text, "de", "{chip}");
        }
    }

    #[test]
    fn a_plain_mouse_reaches_every_filter() {
        let runtime = |scene: fn(&mut State)| {
            let mut s = State::new();
            scene(&mut s);
            let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
            settle(&mut rt);
            rt
        };
        fn settle(rt: &mut rune::Runtime<State>) { for _ in 0..90 { rt.frame(1.0 / 60.0); } }
        let find = |rt: &rune::Runtime<State>, key: &str| rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key));
        let left = |rt: &rune::Runtime<State>| find(rt, "model-filter-0").expect("the first filter").rect[0];
        let there = |rt: &rune::Runtime<State>| ["model-filters-back", "model-filters-on"].map(|key| find(rt, key).is_some());

        let few = |s: &mut State| { scene_model_picker(s); s.start.catalog.models.retain(|m| m.provider == "pi"); s.open_model_picker(""); };
        assert_eq!(there(&runtime(few)), [false, false], "no buttons while every filter fits");

        let mut rt = runtime(scene_model_many);
        let bar = find(&rt, "model-filter-bar").expect("the bar").rect;
        assert_eq!(there(&rt), [false, true], "only the way on at the start");
        let start = left(&rt);
        // A notch of a plain wheel over the strip, then one over the button at its end.
        for (x, notches) in [(bar[0] + 60.0, 1.0), (bar[0] + bar[2] - 14.0, 2.0)] {
            rt.pointer_move(x, bar[1] + 14.0);
            let mut notch = rune::WheelEvent::default();
            (notch.x, notch.y, notch.dy, notch.notch) = (x, bar[1] + 14.0, -60.0, true);
            rt.wheel_event(notch);
            settle(&mut rt);
            assert!((left(&rt) - (start - 60.0 * notches)).abs() < 1.0, "the strip went sideways: {start} to {}", left(&rt));
        }
        assert_eq!(there(&rt), [true, true], "and now there is a way back");
        let [back, on, filter] = ["model-filters-back", "model-filters-on", "model-filter-0"].map(|key| find(&rt, key).expect("drawn").rect);
        assert_eq!(back[0] - bar[0], bar[0] + bar[2] - on[0] - on[2], "one at each end, inset alike");
        assert_eq!(back[1] + back[3] / 2.0, filter[1] + filter[3] / 2.0, "level with the filters");
        // The buttons reach the last filter, and the first again, and each goes at its end.
        let press = |rt: &mut rune::Runtime<State>, at: usize, key: &str| for _ in 0..12 { if there(rt)[at] { rt.click(key); settle(rt); } };
        press(&mut rt, 1, "model-filters-on");
        assert_eq!(there(&rt), [true, false], "nothing past the last");
        let last = (0..).map_while(|i| find(&rt, &format!("model-filter-{i}"))).last().expect("filters");
        assert!(last.rect[0] + last.rect[2] <= bar[0] + bar[2], "the last filter is whole: {:?} in {bar:?}", last.rect);
        // One press too many lands on the filter that was under the button, and does not pick it.
        // The guard reads the real clock, and on a busy machine the frames above outlast it, so the press is made recent.
        assert!(STEPPED.take().is_some(), "the buttons note their press");
        STEPPED.set(Some(std::time::Instant::now()));
        rt.click(last.key.as_deref().expect("a key"));
        settle(&mut rt);
        assert_eq!(rt.state.picker.as_ref().expect("open").filter, "all");
        press(&mut rt, 0, "model-filters-back");
        assert_eq!((there(&rt), left(&rt)), ([false, true], start));
        // Walked to by key, a filter stops clear of the buttons.
        rt.focus_by_role_in("model-filters", "button", &find(&rt, "model-filter-0").expect("the first").label.expect("a name"));
        for _ in 0..4 { rt.key(rune::Key::Right.into()); settle(&mut rt); }
        let (four, on) = (find(&rt, "model-filter-4").expect("the fifth").rect, find(&rt, "model-filters-on").expect("more").rect);
        assert!(four[0] + four[2] <= on[0], "{four:?} under {on:?}");

        // A phone-wide window keeps the panel, and so the button, inside it.
        rt.set_viewport((390.0, 800.0), 1.0);
        settle(&mut rt);
        let on = find(&rt, "model-filters-on").expect("still more than fit").rect;
        assert!(on[0] + on[2] <= 390.0, "{on:?}");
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
        assert_eq!((cmp.rect[3], cmp.radius), (30.0, 8.0), "the compare toggle stands as tall as refresh");
        let refresh = find(&rt, "model-refresh");
        assert_eq!((refresh.rect[2], refresh.rect[3]), (30.0, 30.0));
        let hidden = find(&rt, "model-hidden-toggle");
        assert!(hidden.rect[2] < 220.0 && hidden.rect[3] == 26.0 && hidden.radius == 8.0, "hidden toggle is a compact 26px control: {:?}", hidden.rect);
        // The star and Hide stand in the row's own two columns, seen on the active row only.
        let fav0 = find(&rt, "model-fav-0");
        assert_eq!((fav0.rect[2], fav0.rect[3], fav0.radius), (24.0, 24.0, 7.0));
        assert_eq!(find(&rt, "model-hide-3").opacity, 0.0, "inactive row hides its action icons");
        // Every row's mark and every row's star are in one column.
        let column = |rt: &rune::Runtime<State>, prefix: &str| rt.elements().into_iter().filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with(prefix))).map(|e| e.rect[0].round() as i32).collect::<std::collections::BTreeSet<_>>();
        assert_eq!((column(&rt, "model-mark-").len(), column(&rt, "model-fav-").len(), column(&rt, "model-hide-").len()), (1, 1, 1));

        // Compare mode: the star in the last column, and no Hide.
        rt.click("model-compare");
        rt.settle_all();
        rt.frame(0.0);
        assert_eq!(find(&rt, "model-opt-0").rect[3], COMPARE_ROW);
        assert_eq!((column(&rt, "model-fav-").len(), column(&rt, "model-hide-").len()), (1, 0));
    }

    #[test]
    fn a_pointer_on_a_chart_dot_moves_the_list_and_a_press_picks_it() {
        let mut s = State::new();
        scene_model_chart(&mut s);
        s.picker.as_mut().unwrap().comparing = false;
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
        for _ in 0..4 { rt.frame(1.0 / 60.0); }
        let find = |rt: &rune::Runtime<State>, key: &str| rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key));
        assert!(find(&rt, "model-frontier").is_none(), "the chart is Compare's");
        rt.click("model-compare");
        rt.settle_all();
        rt.frame(0.0);
        // Compare starts on the model in use, as the list does.
        assert_eq!(open_rows(&rt.state).get(rt.state.picker.as_ref().unwrap().active).map(|m| m.key.as_str()), Some("pi/deepseek-v4.1-flash"));
        let chart = find(&rt, "model-frontier").expect("two scored models are a chart");
        assert_eq!(chart.rect[3], crate::frontier_ui::HEIGHT);
        let dot = find(&rt, "model-dot-gpt-5-5").unwrap().rect;
        let (x, y) = (dot[0] + dot[2] / 2.0 + 5.0, dot[1] + dot[3] / 2.0 - 4.0);
        rt.pointer_move(x, y);
        rt.frame(1.0 / 60.0);
        let picker = rt.state.picker.as_ref().unwrap();
        assert!(picker.near);
        assert_eq!(open_rows(&rt.state)[picker.active].key, "opencode-go/gpt-5.5");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.start.model.as_deref(), Some("opencode-go/gpt-5.5"));
        assert!(rt.state.picker.is_none());
    }

    #[test]
    fn a_filter_keeps_its_own_models_and_a_gone_one_is_all_again() {
        let mut s = State::new();
        scene_model_picker(&mut s);
        let source = start_source(&s);
        let ids: Vec<String> = strip(&source, "all").0.into_iter().map(|f| f.id).collect();
        assert_eq!(ids[..3], ["all", "favorites", "recent"].map(String::from));
        let keys = |filter: &str| filtered(&source, "", false, filter).1.into_iter().map(|m| m.key).collect::<Vec<_>>();
        assert_eq!(keys("favorites"), ["anthropic/claude-opus-4.6"]);
        assert_eq!(keys("recent"), ["opencode-go/gpt-5.5"]);
        assert!(keys("provider:pi").iter().all(|k| k.starts_with("pi/")) && keys("provider:pi").len() == 2);
        assert_eq!(chosen_filter(&source, "provider:gone"), "all");
        // The strip, by pointer and by key: the arrows stay on it and the list follows.
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        rt.poll = Some(crate::poll);
        for _ in 0..4 { rt.frame(1.0 / 60.0); }
        rt.click("model-filter-1");
        assert_eq!((rt.state.picker.as_ref().unwrap().filter.as_str(), open_rows(&rt.state).len()), ("favorites", 1));
    }

    #[test]
    fn an_opened_picker_pours_brings_the_current_row_into_view_and_comes_to_rest() {
        let mut s = State::new();
        scene_model_picker(&mut s);
        close(&mut s);
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        rt.poll = Some(crate::poll);
        for _ in 0..4 { rt.frame(1.0 / 60.0); }
        rt.click("start-model");
        let chip = rt.presented("start-model").unwrap().0;
        let mut heights = vec![];
        for _ in 0..70 {
            rt.frame(1.0 / 60.0);
            if let Some((r, _)) = rt.presented("model-shell") { heights.push(r[3]); }
        }
        assert!(heights.len() > 20 && heights[0] < chip[3] * 2.0, "it leaves from the chip: {heights:?}");
        let panel = rt.presented("start-model-menu").unwrap().0;
        assert!((heights[heights.len() - 1] - panel[3]).abs() < 1.0, "it lands on the panel: {panel:?}");
        assert_eq!(rt.state.picker.as_ref().unwrap().pour, Pour::Rest);
        assert!(rt.presented("model-shell").is_none(), "the panel's own face is back");
        let list = rt.presented("model-list").unwrap().0;
        let row = rt.presented(&format!("model-opt-{}", rt.state.picker.as_ref().unwrap().active)).unwrap().0;
        assert!(row[1] >= list[1] && row[1] + row[3] <= list[1] + list[3], "the current model is on screen: {row:?} in {list:?}");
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
