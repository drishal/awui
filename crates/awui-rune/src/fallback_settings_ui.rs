//! Settings → Fallbacks (`FallbackSettings.tsx`): the maximum, transcript choice and ordered chain.
//! Voice's typed draft/select pattern and Agents' inset list rows carry the same 12 px row inset,
//! 26 px ghost controls and 32 px fields. Add/remove/reorder move the draft only; Save sends its diff.

use std::collections::BTreeMap;

use awui_client::{FallbackEntry, FallbackHow, FallbackOnLimit};
use rune::{El, TextEdit, Transition, col, el, row};
use rune_kit::{Select, SelectOption, SelectState, TextInput};

use crate::settings_ui::SettingRow;
use crate::theme::{self, Theme};
use crate::ui::{icon, icons};
use crate::State;

#[derive(Clone, Debug, Default)]
pub struct FallbackEditState {
    pub selects: BTreeMap<String, SelectState>,
    pub models: Vec<TextEdit>,
    pub thinking: Vec<TextEdit>,
}

/// One settings menu: its options, what is chosen, and its open state by key (every section's, not only this one's).
pub(crate) fn select_menu(s: &State, key: &str, options: Vec<SelectOption>, current: &str, label: String, editable: bool, change: impl Fn(&mut State, &str, &mut rune::Tx) + Clone + 'static) -> Select {
    let open = s.settings.fallback.selects.get(key).cloned().unwrap_or_default();
    let key_owned = key.to_string();
    let chosen = options.iter().find(|option| option.label() == current).map(|option| option.id().to_string());
    let mut pick = Select::options(key, &options)
        .current(chosen.as_deref())
        .current_label(Some(current.to_string()))
        .label(label)
        .menu_min_width(crate::settings_ui::wide_select())
        .open_state(&open, move |s: &mut State| s.settings.fallback.selects.entry(key_owned.clone()).or_default());
    if editable { pick = pick.on_choose(move |s: &mut State, value: &str, tx: &mut rune::Tx| change(s, value, tx)); }
    pick
}

fn select(s: &State, width: Option<f32>, key: &str, options: Vec<SelectOption>, current: &str, label: String, editable: bool, change: impl Fn(&mut State, &str, &mut rune::Tx) + Clone + 'static) -> El {
    crate::settings_ui::select_button(s, select_menu(s, key, options, current, label, editable, change), width)
}

fn model_menu(s: &State, index: usize, entry: &FallbackEntry, known: Vec<SelectOption>, editable: bool) -> Select {
    let model_current = entry.model.as_deref().unwrap_or("");
    let mut options = vec![SelectOption::new("", "Harness default")];
    options.extend(known);
    if !model_current.is_empty() && !options.iter().any(|choice| choice.id() == model_current) { options.push(SelectOption::new(model_current, model_current)); }
    let key = format!("fallback-model-{index}");
    let open = s.settings.fallback.selects.get(&key).cloned().unwrap_or_default();
    let key_owned = key.clone();
    let label = if model_current.is_empty() { "Harness default".to_string() } else { model_current.to_string() };
    let mut pick = Select::options(&key, &options)
        .current_label(Some(label))
        .label(format!("Fallback {} model", index + 1))
        .menu_min_width(entry_width())
        .open_state(&open, move |s: &mut State| s.settings.fallback.selects.entry(key_owned.clone()).or_default());
    if editable {
        pick = pick.on_choose(move |s: &mut State, value: &str, _: &mut rune::Tx| {
            crate::settings_ui::edit(s, |d| if let Some(entry) = d.values.fallbacks.chain.get_mut(index) { entry.model = (!value.is_empty()).then_some(value.to_string()); entry.thinking = None; });
            sync_fields(s);
        });
    }
    pick
}

fn ghost(t: &Theme, key: &str, glyph: crate::icons::Glyph, label: String, enabled: bool, on_press: impl Fn(&mut State) + 'static) -> El {
    let mut button = el().key(key.to_string()).role("button").label(label).focusable(enabled).disabled(!enabled)
        .size(26.0, 26.0).radius(8.0).center().hover(t.hover()).opacity(if enabled { 1.0 } else { 0.4 });
    if enabled { button = button.on_press(on_press); }
    button.child(icon("glyph", glyph, 14.0, t.muted))
}

/// One width for everything in a fallback's block, so its menus and fields share both edges.
fn entry_width() -> f32 {
    if crate::settings_ui::phone_rows() { crate::settings_ui::narrow_control_width() - 24.0 } else { 220.0 }
}

fn field(s: &State, index: usize, thinking: bool, value: &TextEdit, editable: bool) -> El {
    let label = if thinking { format!("Fallback {} thinking level", index + 1) } else { format!("Fallback {} model", index + 1) };
    let placeholder = if thinking { "Default thinking level" } else { "Harness default model" };
    let width = entry_width();
    TextInput::new(value)
        .label(label)
        .placeholder(placeholder)
        .width(Some(width))
        .read_only(!editable)
        .on_edit(move |s: &mut State| {
            let fields = &mut s.settings.fallback;
            if thinking { fields.thinking.get_mut(index).unwrap_or(&mut s.settings.spare) } else { fields.models.get_mut(index).unwrap_or(&mut s.settings.spare) }
        })
        .on_change(move |s: &mut State, _| {
            let text = if thinking {
                s.settings.fallback.thinking.get(index).map(|field| field.text.trim().to_string()).unwrap_or_default()
            } else {
                s.settings.fallback.models.get(index).map(|field| field.text.trim().to_string()).unwrap_or_default()
            };
            crate::settings_ui::edit(s, move |d| {
                let Some(entry) = d.values.fallbacks.chain.get_mut(index) else { return };
                let value = (!text.is_empty()).then_some(text);
                if thinking { entry.thinking = value; } else { entry.model = value; entry.thinking = None; }
            });
        })
        .build(&s.kit)
        .key(if thinking { format!("fallback-thinking-{index}") } else { format!("fallback-model-{index}") })
        .opacity(if editable { 1.0 } else { 0.55 })
}

fn entries(s: &State, values: &[FallbackEntry], harnesses: &[awui_client::HarnessStatus], editable: bool) -> El {
    let t = &s.theme;
    let mut list = col().w_full().gap(6.0);
    for (index, entry) in values.iter().enumerate() {
        let status = harnesses.iter().find(|harness| harness.id == entry.harness);
        let known = status.map_or_else(Vec::new, |_| {
            s.settings.role_models.get(&entry.harness).and_then(|models| models.as_ref().ok()).map(|models| models.iter().map(|model| SelectOption::new(model, model)).collect()).unwrap_or_default()
        });
        let model = if known.is_empty() {
            field(s, index, false, s.settings.fallback.models.get(index).unwrap_or(&s.settings.spare), editable && status.is_some_and(|harness| harness.capabilities.supports_model_selection))
        } else {
            crate::settings_ui::select_button(s, model_menu(s, index, entry, known, editable), Some(entry_width()))
        };
        let harness_label = status.map_or(entry.harness.as_str(), |harness| harness.display_name.as_str()).to_string();
        let harness = select(s, Some(entry_width()), &format!("fallback-harness-{index}"), harness_options(harnesses, entry), &harness_label, format!("Fallback {} harness", index + 1), editable, move |s: &mut State, value: &str, _tx: &mut rune::Tx| {
            crate::settings_ui::edit(s, |d| if let Some(entry) = d.values.fallbacks.chain.get_mut(index) { *entry = FallbackEntry { harness: value.to_string(), ..Default::default() }; });
            s.settings.role_models_pending.push_back(value.to_string());
            crate::settings_ui::read_pending_models(s);
            sync_fields(s);
        });
        let thought = if status.is_some_and(|harness| harness.capabilities.supports_thinking_level) || entry.thinking.is_some() {
            Some(field(s, index, true, s.settings.fallback.thinking.get(index).unwrap_or(&s.settings.spare), editable))
        } else { None };
        let fields = col().w_full().gap(6.0).child(harness).child(model).children(thought);
        let up = ghost(t, &format!("fallback-up-{index}"), icons::CHEVRON_UP, format!("Move fallback {} up", index + 1), editable && index > 0, move |s| {
            crate::settings_ui::edit(s, |d| { d.values.fallbacks.chain.swap(index, index - 1); });
            sync_fields(s);
        });
        let down = ghost(t, &format!("fallback-down-{index}"), icons::CHEVRON_DOWN, format!("Move fallback {} down", index + 1), editable && index + 1 < values.len(), move |s| {
            crate::settings_ui::edit(s, |d| { d.values.fallbacks.chain.swap(index, index + 1); });
            sync_fields(s);
        });
        let remove = ghost(t, &format!("fallback-remove-{index}"), icons::X, format!("Remove fallback {}", index + 1), editable, move |s| {
            crate::settings_ui::edit(s, |d| { d.values.fallbacks.chain.remove(index); });
            sync_fields(s);
        });
        let controls = row().gap(4.0).child(up).child(down).child(remove);
        // The web's row wraps on a phone: the fields take the card's width and the buttons their own line.
        let row = if crate::settings_ui::phone_rows() {
            col().w_full().gap(6.0).child(fields).child(controls.w_full().justify_end())
        } else {
            row().w_full().gap(10.0).center_y().child(el().grow(1.0).min_w(0.0).child(fields)).child(controls)
        }.px(12.0).py(6.0).radius(8.0).fill(t.bg).border(1.0, t.hairline());
        list = list.child(el().key(format!("fallback-row-{index}")).role("group").label(format!("Fallback {}", index + 1))
            .transition(if s.reduced_motion() { Transition::none() } else { Transition::offset(0.0, 8.0).combined(Transition::opacity()) })
            .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
            .transition_opacity_motion(theme::SPRING_ANIM, theme::LEAVE)
            .child(row));
    }
    list
}

fn harness_options(harnesses: &[awui_client::HarnessStatus], entry: &FallbackEntry) -> Vec<SelectOption> {
    let mut options: Vec<_> = harnesses.iter().map(|harness| SelectOption::new(&harness.id, &harness.display_name).disabled(!harness.available || harness.enabled == Some(false))).collect();
    if !options.iter().any(|choice| choice.id() == entry.harness) { options.push(SelectOption::new(&entry.harness, &entry.harness).disabled(true)); }
    options
}

/// Keep each row's fields beside its entry when a different row moves or leaves.
pub fn sync_fields(s: &mut State) {
    let chain = s.settings.draft.as_ref().map(|draft| draft.values.fallbacks.chain.clone()).unwrap_or_default();
    let same = |fields: &[TextEdit], value: fn(&FallbackEntry) -> Option<&str>| fields.iter().map(|field| field.text.trim()).eq(chain.iter().map(|entry| value(entry).unwrap_or("")));
    if same(&s.settings.fallback.models, |entry| entry.model.as_deref()) && same(&s.settings.fallback.thinking, |entry| entry.thinking.as_deref()) { return; }
    s.settings.fallback.models = chain.iter().map(|entry| TextEdit::new(entry.model.as_deref().unwrap_or(""))).collect();
    s.settings.fallback.thinking = chain.iter().map(|entry| TextEdit::new(entry.thinking.as_deref().unwrap_or(""))).collect();
}

/// The complete section, labels and hints word for word from the web.
pub fn settings_rows(s: &State) -> Vec<SettingRow> {
    let Some(draft) = s.settings.draft.as_ref() else { return Vec::new() };
    let t = &s.theme;
    let values = &draft.values.fallbacks;
    let view = draft.view();
    let editable = view.editable && view.writable;
    let harnesses = s.harnesses.clone();
    let selected = match values.on_limit { FallbackOnLimit::Ask => "Ask in chat", FallbackOnLimit::Handoff => "Continue automatically", FallbackOnLimit::Wait => "Wait until reset", FallbackOnLimit::Other(ref word) => word.as_str() };
    let mode = select(s, None, "fallback-on-limit", vec![SelectOption::new("ask", "Ask in chat"), SelectOption::new("handoff", "Continue automatically"), SelectOption::new("wait", "Wait until reset")], selected, "When a run reaches its usage limit".into(), editable, |s: &mut State, value: &str, _tx: &mut rune::Tx| {
        crate::settings_ui::edit(s, |d| d.values.fallbacks.on_limit = match value { "handoff" => FallbackOnLimit::Handoff, "wait" => FallbackOnLimit::Wait, _ => FallbackOnLimit::Ask });
    });
    let hops: Vec<_> = (0..=awui_client::MAX_FALLBACK_HOPS).map(|n| SelectOption::new(n.to_string(), n.to_string())).collect();
    let maximum = select(s, None, "fallback-max-hops", hops, &values.max_hops.to_string(), "Maximum handoffs".into(), editable, |s: &mut State, value: &str, _tx: &mut rune::Tx| {
        crate::settings_ui::edit(s, |d| d.values.fallbacks.max_hops = value.parse().unwrap_or(2));
    });
    let copy = crate::controls::switch_enabled(s, "fallback-copy".into(), values.how == FallbackHow::Copy, "Copy full transcript", editable, |s| {
        crate::settings_ui::edit(s, |d| d.values.fallbacks.how = if d.values.fallbacks.how == FallbackHow::Copy { FallbackHow::Summary } else { FallbackHow::Copy });
    });
    let add = harnesses.iter().find(|h| h.available && h.enabled != Some(false) && !values.chain.iter().any(|entry| entry.harness == h.id && entry.model.is_none()))
        .or_else(|| harnesses.iter().find(|h| h.available && h.enabled != Some(false))).map(|h| h.id.clone());
    let can_add = editable && add.is_some() && values.chain.len() < awui_client::MAX_FALLBACK_ENTRIES;
    let mut button = crate::ui::small_action(t, "fallback-add", "Add fallback", crate::ui::SmallTone::Neutral, can_add, None);
    if can_add { button = button.on_press(move |s: &mut State| {
        crate::settings_ui::edit(s, |d| d.values.fallbacks.chain.push(FallbackEntry { harness: add.clone().unwrap_or_default(), ..Default::default() }));
        sync_fields(s);
    }); }
    let chain = col().w_full().gap(10.0).child(entries(s, &values.chain, &harnesses, editable)).child(el().child(button));
    vec![
        crate::settings_ui::setting_row(t, "fallback-on-limit".into(), "When a run reaches its usage limit", "", mode, false),
        crate::settings_ui::toggle_row(t, "fallback-copy".into(), "Copy full transcript", "Turn off to carry over a compact briefing.", copy, false),
        crate::settings_ui::setting_row(t, "fallback-max-hops".into(), "Maximum handoffs", "Once this limit is reached, the chat waits for a known reset.", maximum, false),
        crate::settings_ui::stack_row(t, "fallback-chain".into(), "Fallback chain", "Agents are tried in order. Unavailable agents are skipped.", chain, true),
    ]
}

/// Publish open fallback pickers on the real window layer; a temporary layer would drop them.
pub fn overlay(s: &State, layer: &mut Vec<El>) {
    if !s.settings.open || s.settings.section != crate::settings_ui::section_at("fallbacks") { return; }
    let Some(draft) = s.settings.draft.as_ref() else { return };
    let values = &draft.values.fallbacks;
    let editable = draft.view().editable && draft.view().writable;
    let selected = match values.on_limit { FallbackOnLimit::Ask => "Ask in chat", FallbackOnLimit::Handoff => "Continue automatically", FallbackOnLimit::Wait => "Wait until reset", FallbackOnLimit::Other(ref word) => word.as_str() };
    select_menu(s, "fallback-on-limit", vec![SelectOption::new("ask", "Ask in chat"), SelectOption::new("handoff", "Continue automatically"), SelectOption::new("wait", "Wait until reset")], selected, "When a run reaches its usage limit".into(), editable, |s: &mut State, value: &str, _tx: &mut rune::Tx| {
        crate::settings_ui::edit(s, |d| d.values.fallbacks.on_limit = match value { "handoff" => FallbackOnLimit::Handoff, "wait" => FallbackOnLimit::Wait, _ => FallbackOnLimit::Ask });
    }).build_overlay(&s.kit, layer);
    let hops: Vec<_> = (0..=awui_client::MAX_FALLBACK_HOPS).map(|n| SelectOption::new(n.to_string(), n.to_string())).collect();
    select_menu(s, "fallback-max-hops", hops, &values.max_hops.to_string(), "Maximum handoffs".into(), editable, |s: &mut State, value: &str, _tx: &mut rune::Tx| {
        crate::settings_ui::edit(s, |d| d.values.fallbacks.max_hops = value.parse().unwrap_or(2));
    }).build_overlay(&s.kit, layer);
    for (index, entry) in values.chain.iter().enumerate() {
        let harnesses = &s.harnesses;
        let label = harnesses.iter().find(|harness| harness.id == entry.harness).map_or(entry.harness.as_str(), |harness| harness.display_name.as_str()).to_string();
        select_menu(s, &format!("fallback-harness-{index}"), harness_options(harnesses, entry), &label, format!("Fallback {} harness", index + 1), editable, move |s: &mut State, value: &str, _tx: &mut rune::Tx| {
            crate::settings_ui::edit(s, |d| if let Some(entry) = d.values.fallbacks.chain.get_mut(index) { *entry = FallbackEntry { harness: value.to_string(), ..Default::default() }; });
            s.settings.role_models_pending.push_back(value.to_string());
            crate::settings_ui::read_pending_models(s);
            sync_fields(s);
        }).menu_min_width(entry_width()).build_overlay(&s.kit, layer);
        let known: Vec<SelectOption> = s.settings.role_models.get(&entry.harness).and_then(|models| models.as_ref().ok()).map(|models| models.iter().map(|model| SelectOption::new(model, model)).collect()).unwrap_or_default();
        if !known.is_empty() { model_menu(s, index, entry, known, editable).build_overlay(&s.kit, layer); }
    }
}

/// Three examples in the registered scene: a default, a model, and a long saved model name.
pub fn scene(s: &mut State, light: bool) {
    crate::voice_ui::scene_settings(s, light);
    s.settings.section = crate::settings_ui::section_at("fallbacks");
    let sample = crate::settings_ui::sample_draft();
    let mut harnesses = sample.view().harness_statuses().to_vec();
    for harness in &mut harnesses { harness.capabilities.supports_model_selection = true; harness.capabilities.supports_thinking_level = true; }
    s.harnesses = harnesses.clone();
    let mut document = serde_json::to_value(sample.view().server).expect("the sample serializes");
    document["values"]["fallbacks"] = serde_json::json!({"chain":[{"harness":"pi"},{"harness":"claude","model":"acme/sonnet","thinking":"high"},{"harness":"opencode","model":"provider/an-extremely-long-model-name-with-a-version-and-region"}],"how":"summary","on_limit":"ask","max_hops":2});
    s.settings.draft = Some(awui_view::settings::SettingsDraft::from_value(document, &harnesses).expect("the fallback scene reads its sample"));
    s.settings.reseed();
    s.settings.fallback.models = s.settings.draft.as_ref().expect("draft").values.fallbacks.chain.iter().map(|entry| TextEdit::new(entry.model.as_deref().unwrap_or(""))).collect();
    s.settings.fallback.thinking = s.settings.draft.as_ref().expect("draft").values.fallbacks.chain.iter().map(|entry| TextEdit::new(entry.thinking.as_deref().unwrap_or(""))).collect();
    s.settings.role_models.insert("claude".into(), Ok(vec!["acme/sonnet".into(), "acme/opus".into()]));
    s.settings.role_models.insert("opencode".into(), Ok(vec!["provider/an-extremely-long-model-name-with-a-version-and-region".into(), "provider/short".into()]));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unmatched_models_stay_visible_instead_of_being_dropped() {
        let entry = FallbackEntry { harness: "unknown".into(), model: Some("acme/old".into()), ..Default::default() };
        let choices = harness_options(&[], &entry);
        assert_eq!(choices[0].id(), "unknown");
        assert!(choices[0].is_disabled());
    }
}
