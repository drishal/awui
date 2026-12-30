//! The last context figure an agent reported (Codex, Grok, DeepSeek Harness, ACP agents: they say it with an
//! answer, and cannot be asked), kept true across a model change. The tokens stay, since the conversation did; the
//! window is the new model's own: the one it reported earlier in this chat, else the one its catalog states, else
//! unknown until the agent answers again. The old model's window is never shown for the new one.
//! `context-reading.ts` is the same on the Node server. Also here: what a reading without its parts keeps of the
//! last one (`carry_parts`).

use serde_json::{Value, json};
use std::collections::HashMap;

/// A figure as JSON writes it: whole numbers without a fraction, so both servers send the same bytes.
pub(crate) fn number(value: f64) -> Value {
    if value.is_finite() && value >= 0.0 && value.fract() == 0.0 && value <= u64::MAX as f64 { json!(value as u64) } else { json!(value) }
}

#[derive(Default)]
pub(crate) struct ContextReading {
    used: Option<f64>,
    size: Option<f64>,
    model: Option<String>,
    known: HashMap<String, f64>,
    heard: bool,
    last_stored: Option<(f64, f64)>,
}

impl ContextReading {
    /// What the agent just said, under `model`.
    pub(crate) fn report(&mut self, used: f64, size: f64, model: Option<&str>) {
        self.heard = true;
        self.take(used, size, model);
    }

    /// The figure in the agent's own store, for one that has not reported. Taken only when it says something new:
    /// read again after a model change, it still names the old model's window.
    pub(crate) fn stored(&mut self, used: f64, size: f64, model: Option<&str>) {
        if self.heard || self.last_stored == Some((used, size)) { return }
        self.last_stored = Some((used, size));
        self.take(used, size, model);
    }

    fn take(&mut self, used: f64, size: f64, model: Option<&str>) {
        if self.model.is_none() { self.model = model.map(str::to_string); }
        self.used = Some(used);
        self.size = Some(size);
    }

    /// The chat runs on `model` from here on. Called before the agent is asked to switch, so a figure it sends with
    /// its answer counts for the new model.
    pub(crate) fn on(&mut self, model: Option<&str>, stated: Option<f64>) {
        let Some(model) = model.filter(|model| self.model.as_deref() != Some(model)) else { return };
        if let Some(old) = self.model.take() {
            if let Some(size) = self.size { self.known.insert(old, size); }
            self.size = self.known.get(model).copied().or(stated.filter(|size| *size > 0.0));
        }
        self.model = Some(model.to_string());
    }

    /// The agent itself has spoken, so its store need not be read.
    pub(crate) fn heard(&self) -> bool { self.heard }

    /// `None` before any figure, and JSON null once there is one whose window is unknown: a client must then stop
    /// drawing the old model's.
    pub(crate) fn usage(&self) -> Option<Value> {
        let used = self.used?;
        let Some(size) = self.size.filter(|size| *size > 0.0) else { return Some(Value::Null) };
        Some(json!({ "tokens": number(used), "window": number(size), "percent": number(100.0 * used / size) }))
    }

    /// The same figure in whole percents, as the ACP agents' own meters write it.
    pub(crate) fn whole(&self) -> Option<Value> {
        let mut usage = self.usage()?;
        if let Some(percent) = usage.get("percent").and_then(Value::as_f64) { usage["percent"] = number(percent.round()); }
        Some(usage)
    }
}

/// A reading without its parts (one from the middle of a run) keeps the last ones: what a run adds is messages,
/// until the harness counts again.
pub(crate) fn carry_parts(before: Option<&Value>, mut now: Value) -> Value {
    let tokens = |usage: &Value| usage.get("tokens").and_then(Value::as_f64).unwrap_or(0.0);
    let Some((before, parts)) = before.and_then(|before| Some((before, before.get("categories")?.as_array()?))) else { return now };
    if !now.is_object() || now.get("categories").is_some_and(|parts| !parts.is_null()) { return now }
    let grown = (tokens(&now) - tokens(before)).max(0.0);
    let mut parts = parts.clone();
    for part in parts.iter_mut().filter(|part| part["id"] == "messages") { part["tokens"] = number(tokens(part) + grown); }
    now["categories"] = Value::Array(parts);
    now
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_switched_model_has_its_own_window_or_none() {
        let mut reading = ContextReading::default();
        assert_eq!(reading.usage(), None);
        reading.report(1000.0, 100_000.0, Some("a"));
        assert_eq!(reading.usage(), Some(json!({ "tokens": 1000, "window": 100_000, "percent": 1 })));
        reading.on(Some("b"), None);
        assert_eq!(reading.usage(), Some(Value::Null), "the old window is not the new model's");
        reading.on(Some("c"), Some(50_000.0));
        assert_eq!(reading.usage(), Some(json!({ "tokens": 1000, "window": 50_000, "percent": 2 })));
        reading.on(Some("a"), None);
        assert_eq!(reading.usage().unwrap()["window"], 100_000, "its own report is remembered");
        reading.on(None, None);
        assert_eq!(reading.usage().unwrap()["window"], 100_000);
    }

    #[test]
    fn a_stored_figure_counts_until_the_agent_speaks() {
        let mut reading = ContextReading::default();
        reading.stored(2200.0, 500_000.0, Some("a"));
        assert_eq!(reading.whole(), Some(json!({ "tokens": 2200, "window": 500_000, "percent": 0 })));
        reading.on(Some("b"), Some(200_000.0));
        reading.stored(2200.0, 500_000.0, Some("b"));
        assert_eq!(reading.whole().unwrap()["window"], 200_000, "the store still names the old model's window");
        reading.report(3000.0, 210_000.0, Some("b"));
        reading.stored(9.0, 9.0, Some("b"));
        assert_eq!(reading.whole().unwrap()["window"], 210_000);
    }

    #[test]
    fn a_reading_without_parts_grows_the_messages() {
        let before = json!({ "tokens": 100, "categories": [{ "id": "system", "tokens": 40 }, { "id": "messages", "tokens": 60 }] });
        let now = carry_parts(Some(&before), json!({ "tokens": 130 }));
        assert_eq!(now["categories"], json!([{ "id": "system", "tokens": 40 }, { "id": "messages", "tokens": 90 }]));
        assert_eq!(carry_parts(Some(&before), Value::Null), Value::Null);
        assert_eq!(carry_parts(None, json!({ "tokens": 1 })), json!({ "tokens": 1 }));
    }
}
