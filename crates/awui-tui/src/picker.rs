//! Model, permission and effort choices as one bounded, pure selection model.
//! Terminal drawing reads the same state; app applies a choice with `patch_config`.

use awui_client::ChatConfig;
use std::ops::Range;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickerKind { Model, Permission, Effort }

impl PickerKind {
    pub fn title(self) -> &'static str {
        match self { Self::Model => "Model", Self::Permission => "Permission mode", Self::Effort => "Effort" }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub id: String,
    pub label: String,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picker {
    pub kind: PickerKind,
    pub choices: Vec<Choice>,
    pub selected: usize,
    /// The value in force now, marked apart from the one the arrows are on.
    pub applied: String,
    /// `/` narrows the list; `None` while j and k still move.
    pub filter: Option<String>,
    all: Vec<Choice>,
}

impl Picker {
    pub fn from_config(config: &ChatConfig, kind: PickerKind) -> Option<Self> {
        // Mirrors Rune's bounded model and mode lists. An absent effort list is
        // not a list of invented names: only the harness can say which levels exist.
        let (choices, current) = match kind {
            PickerKind::Model => (
                config.models.iter().take(200).map(|model| Choice {
                    id: model.key.clone(),
                    label: model.name.clone(),
                    detail: model.provider_name.clone().unwrap_or_else(|| model.provider.clone()),
                }).collect::<Vec<Choice>>(),
                config.model.clone().unwrap_or_default(),
            ),
            PickerKind::Permission => (
                config.permission_modes.iter().take(16).map(|mode| Choice { id: mode.id.clone(), label: mode.label.clone(), detail: mode.description.clone() }).collect(),
                config.permission_mode.clone().unwrap_or_default(),
            ),
            PickerKind::Effort => (
                config.thinking_levels.iter().take(16).map(|level| Choice { id: level.clone(), label: level.clone(), detail: String::new() }).collect(),
                config.thinking_level.clone().unwrap_or_default(),
            ),
        };
        if choices.is_empty() { return None; }
        let selected = choices.iter().position(|choice| choice.id == current).unwrap_or(0);
        Some(Self { kind, all: choices.clone(), choices, selected, applied: current, filter: None })
    }

    pub fn filter_push(&mut self, ch: char) { self.filter.get_or_insert_default().push(ch); self.refine(); }
    pub fn filter_pop(&mut self) { if let Some(filter) = &mut self.filter { filter.pop(); } self.refine(); }
    /// Leaving the filter keeps the choice it found.
    pub fn clear_filter(&mut self) {
        let kept = self.selected().map(|choice| choice.id.clone());
        self.filter = None;
        self.choices = self.all.clone();
        self.selected = kept.and_then(|id| self.choices.iter().position(|choice| choice.id == id)).unwrap_or(0);
    }
    fn refine(&mut self) {
        let words = self.filter.as_deref().unwrap_or("").to_lowercase();
        self.choices = self.all.iter().filter(|choice| { let text = format!("{} {} {}", choice.label, choice.detail, choice.id).to_lowercase(); words.split_whitespace().all(|word| text.contains(word)) }).cloned().collect();
        self.selected = 0;
    }

    pub fn previous(&mut self) { self.selected = self.selected.saturating_sub(1); }
    pub fn next(&mut self) { self.selected = (self.selected + 1).min(self.choices.len().saturating_sub(1)); }
    pub fn selected(&self) -> Option<&Choice> { self.choices.get(self.selected) }

    pub fn patch(&self) -> Option<Value> {
        let choice = self.selected()?;
        Some(match self.kind {
            PickerKind::Model => json!({ "model": choice.id }),
            PickerKind::Permission => json!({ "permissionMode": choice.id }),
            PickerKind::Effort => json!({ "thinkingLevel": choice.id }),
        })
    }

    /// One page at a time; the cursor remains in view without wrapping to the other end.
    pub fn page(&self, height: usize) -> (Range<usize>, usize) {
        let height = height.max(1);
        let start = self.selected.saturating_sub(height.saturating_sub(1));
        let end = (start + height).min(self.choices.len());
        (start..end, start)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(levels: &[&str]) -> ChatConfig {
        serde_json::from_value(json!({
            "model": "fake/second",
            "permissionMode": "edit",
            "thinkingLevel": "high",
            "models": [
                {"key":"fake/first", "id":"first", "provider":"fake", "name":"First", "providerName":"Local fake"},
                {"key":"fake/second", "id":"second", "provider":"fake", "name":"Second"}
            ],
            "permissionModes": [{"id":"edit", "label":"Accept edits", "description":"The agent can change project files."}],
            "thinkingLevels": levels
        })).expect("valid configuration")
    }

    #[test]
    fn choices_start_at_current_values_and_move_only_inside_the_list() {
        let source = config(&["low", "high", "max"]);
        let mut models = Picker::from_config(&source, PickerKind::Model).expect("models");
        assert_eq!(models.selected, 1);
        assert_eq!(models.patch(), Some(json!({"model":"fake/second"})));
        models.next();
        models.next();
        assert_eq!(models.selected(), Some(&models.choices[1]));
        models.previous();
        models.previous();
        assert_eq!(models.selected, 0);
        assert_eq!(models.page(0), (0..1, 0));
        models.next();
        models.filter = Some(String::new());
        for ch in "local fir".chars() { models.filter_push(ch); }
        assert_eq!(models.selected().map(|choice| choice.id.as_str()), Some("fake/first"));
        models.clear_filter();
        assert_eq!((models.choices.len(), models.selected, models.applied.as_str()), (2, 0, "fake/second"));
        let permission = Picker::from_config(&source, PickerKind::Permission).expect("permission");
        assert_eq!(permission.selected().map(|choice| choice.label.as_str()), Some("Accept edits"));
        assert_eq!(permission.patch(), Some(json!({"permissionMode":"edit"})));
        let effort = Picker::from_config(&source, PickerKind::Effort).expect("effort");
        assert_eq!(effort.selected, 1);
        assert_eq!(effort.patch(), Some(json!({"thinkingLevel":"high"})));
        assert!(Picker::from_config(&config(&[]), PickerKind::Effort).is_none());
    }

    #[test]
    fn a_page_keeps_a_scrolled_choice_on_the_screen() {
        let mut picker = Picker { kind: PickerKind::Model, choices: (0..10).map(|index| Choice { id: index.to_string(), label: index.to_string(), detail: String::new() }).collect(), selected: 7, applied: String::new(), filter: None, all: Vec::new() };
        assert_eq!(picker.page(3), (5..8, 5));
        picker.selected = 9;
        let page = picker.page(4);
        assert_eq!(page, (6..10, 6));
        picker.next();
        assert_eq!(picker.selected, 9);
    }
}
