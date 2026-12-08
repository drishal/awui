//! What the picker may say about a model (`src/web/model-capabilities.ts`). Only harness-declared facts are worded:
//! reasoning levels when listed, else the bare reasoning flag, then vision. No name-derived capability, price, or
//! context-size claim, and no placeholder for an unreported field.

use awui_client::ModelInfo;
use crate::model_label::level_title;

/// The declared facts worded for a compare row, in their displayed order.
pub fn capability_lines(model: &ModelInfo) -> Vec<String> {
    let mut lines = Vec::new();
    if !model.levels.is_empty() { lines.push(format!("Reasoning levels: {}", model.levels.iter().map(|level| level_title(level)).collect::<Vec<_>>().join(" · "))); }
    else if model.reasoning == Some(true) { lines.push("Reasoning".into()); }
    if model.vision == Some(true) { lines.push("Vision".into()); }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    fn model(reasoning: Option<bool>, vision: Option<bool>, levels: &[&str]) -> ModelInfo { ModelInfo { key: "fake/echo".into(), provider: "fake".into(), id: "echo".into(), name: "Fake Echo".into(), provider_name: None, reasoning, vision, levels: levels.iter().map(|s| (*s).into()).collect(), favorite: None, custom: None } }
    #[test]
    fn says_only_declared_capabilities() {
        assert_eq!(capability_lines(&model(Some(true), Some(true), &["low", "xhigh"])), ["Reasoning levels: Low · Extra high", "Vision"]);
        assert_eq!(capability_lines(&model(Some(true), None, &[])), ["Reasoning"]);
        assert_eq!(capability_lines(&model(None, Some(true), &[])), ["Vision"]);
        assert!(capability_lines(&model(None, None, &[])).is_empty());
        assert_eq!(capability_lines(&model(Some(false), Some(false), &["max"])), ["Reasoning levels: Max"]);
    }
}
