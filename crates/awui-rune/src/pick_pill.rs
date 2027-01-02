//! An agent, a model and a level in one joined pill, for a form (the web's `AgentModelPicker`): the start composer's own
//! segments on whatever pick the form keeps. The side chat's form has one; the Compare dialog has one per run. The menus
//! stay the form's, since each hangs on a chip inside its own dialog.
use rune::{El, row};

use crate::theme;
use crate::State;

/// Which segment was pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part { Agent, Model, Effort }

pub(crate) struct Pill<'a> {
    /// The agent's, the model's and the level's chip keys, which their menus are anchored to.
    pub keys: [&'static str; 3],
    pub harness: &'a str,
    pub name: &'a str,
    /// The agent chip's accessible name.
    pub label: String,
    pub catalog: &'a awui_client::ModelCatalog,
    /// None: the agent's own default.
    pub model: Option<&'a str>,
    /// "" is the model's own default.
    pub level: &'a str,
    pub loading: bool,
    pub models: bool,
    pub levels: bool,
    /// Which of the three has its menu open.
    pub open: [bool; 3],
    /// One row of a list: the three stand in columns shared by every row, and the list is their surface, so there is no pill.
    pub table: bool,
}

pub(crate) fn pill(s: &State, p: Pill, press: impl Fn(&mut State, Part) + Clone + 'static) -> El {
    use crate::start_ui::{segment, segment_chevron, segment_words};
    let t = &s.theme;
    let phone = crate::ui::narrow();
    let radius = if phone { 22.0 } else { crate::composer_ui::CAPSULE_R };
    let ink = |accent: &str| theme::srgb_mix(crate::harness_mark::accent(t, accent), t.text, 0.20);
    let mark = match s.harnesses.iter().find(|h| h.id == p.harness) {
        Some(h) => crate::start_extras_ui::harness_mark_el(h, 16.0, ink(&h.accent), &format!("{}-mark", p.keys[0])),
        None => crate::start_extras_ui::fallback_mark_el(16.0, t.muted, &format!("{}-mark", p.keys[0])),
    };
    let on = |part| { let press = press.clone(); move |s: &mut State| press(s, part) };
    let [agent_open, model_open, effort_open] = p.open;
    if p.table { return columns(s, &p, mark, on); }
    let agent = segment(t, p.keys[0], p.label.clone(), agent_open).pl(12.0).pr(8.0).shrink().min_w(0.0).max_w(180.0)
        .on_press(on(Part::Agent))
        .child(mark)
        // A phone has no room for three names: beside a model the agent is its mark alone (its name stays the chip's label).
        .children((!(phone && p.models)).then(|| segment_words(t, p.name, agent_open).truncate().min_w(0.0)))
        .child(segment_chevron(t, agent_open));
    let mut pill = row().key(format!("{}-pill", p.keys[0])).h(if phone { 44.0 } else { 32.0 }).min_w(0.0).max_w(440.0).shrink().radius(radius).clip_rounded(radius).fill(t.hover())
        .child(crate::ripple::on(agent, p.keys[0], 0.0, t.text, 0.14));
    if p.models {
        let words = model_words(&p);
        let model = segment(t, p.keys[1], words.clone(), model_open).px(8.0).shrink_by(20.0).min_w(0.0)
            .on_press(on(Part::Model))
            .child(crate::composer_ui::segment_rule(t, phone)).child(segment_words(t, words, model_open).truncate().min_w(0.0)).child(segment_chevron(t, model_open));
        pill = pill.child(crate::ripple::on(model, p.keys[1], 0.0, t.text, 0.14));
    }
    if p.levels {
        let effort = segment(t, p.keys[2], "Effort", effort_open).pl(8.0).pr(12.0)
            .on_press(on(Part::Effort))
            .child(crate::composer_ui::segment_rule(t, phone)).child(segment_words(t, level_words(&p), effort_open)).child(segment_chevron(t, effort_open));
        pill = pill.child(crate::ripple::on(effort, p.keys[2], 0.0, t.text, 0.14));
    }
    row().min_w(0.0).grow(1.0).child(pill)
}

fn model_words(p: &Pill) -> String {
    let default = p.catalog.default_model.clone().map(|d| awui_client::DefaultModel { thinking_level: None, ..d });
    crate::picker_ui::chip_label(&crate::picker_ui::chip_words(&p.catalog.models, p.model, default, None, "Default model"), p.loading)
}

fn level_words(p: &Pill) -> String {
    let inherited = if p.model.is_none() { p.catalog.default_model.as_ref().and_then(|d| d.thinking_level.as_deref()) } else { None };
    awui_view::model_label::level_title(if p.level.is_empty() { inherited.unwrap_or("default") } else { p.level }).to_string()
}

/// The pill's segments as a list row's columns (the web's `.compare-run .composer-pill`): the agent 168 px, the level
/// 120 px, the model what is left, each cell's chevron at its end. The 8 px a cell insets its words hangs outside the row.
fn columns<F: Fn(&mut State) + 'static>(s: &State, p: &Pill, mark: El, on: impl Fn(Part) -> F) -> El {
    use crate::start_ui::{segment, segment_chevron, segment_words};
    let t = &s.theme;
    let phone = crate::ui::narrow();
    let [agent_open, model_open, effort_open] = p.open;
    let level_w = if phone { 96.0 } else { 120.0 };
    let cell = |at: usize, label: String, open: bool, part: Part, lead: Option<El>, words: Option<String>| {
        let words = match words {
            Some(words) => segment_words(t, words, open).truncate().grow(1.0).min_w(0.0),
            None => rune::el().grow(1.0),
        };
        let cell = segment(t, p.keys[at], label, open).px(8.0).radius(8.0).on_press(on(part)).children(lead).child(words).child(segment_chevron(t, open));
        crate::ripple::on(cell, p.keys[at], 8.0, t.text, 0.14)
    };
    let fixed = |cell: El, w: f32| cell.w(w).shrink_by(0.0);
    let wide = |cell: El| cell.grow(1.0).flex_basis(0.0).min_w(0.0);
    let agent = cell(0, p.label.clone(), agent_open, Part::Agent, Some(mark), (!(phone && p.models)).then(|| p.name.to_string()));
    let mut line = row().key(format!("{}-pill", p.keys[0])).h(if phone { 44.0 } else { 32.0 }).ml(-8.0).grow(1.0).min_w(0.0)
        .child(if p.models { fixed(agent, if phone { 52.0 } else { 168.0 }) } else { wide(agent) });
    if p.models {
        let words = model_words(p);
        line = line.child(wide(cell(1, words.clone(), model_open, Part::Model, None, Some(words))));
        // An agent without levels keeps the column, so the models stay in line.
        line = line.child(if p.levels { fixed(cell(2, "Effort".into(), effort_open, Part::Effort, None, Some(level_words(p))), level_w) } else { rune::el().w(level_w).shrink_by(0.0) });
    }
    line
}
