//! Settings' harness order, start choice, switches, and status line, ported from `src/web/agent-order.ts`.
//! The server owns availability probing and config preferences; these are the pure client-side selection rules.

use serde::{Deserialize, Serialize};

/// The harness fields needed by ordering and start selection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentRow { pub id: String, pub available: bool }

use std::collections::HashMap;

/// Order harnesses by the stored id order first, then by input position. Unnamed ids and duplicate ranks keep the source's stable ties.
pub fn arrange_harnesses<T>(harnesses: &[T], order: &[String], id: impl Fn(&T) -> &str) -> Vec<T>
where
    T: Clone,
{
    let ranks: HashMap<&str, usize> = order.iter().enumerate().rev().map(|(i, id)| (id.as_str(), i)).collect();
    let mut ranked: Vec<(usize, &T)> = harnesses.iter().enumerate().map(|(i, harness)| (ranks.get(id(harness)).copied().unwrap_or(order.len() + i), harness)).collect();
    ranked.sort_by_key(|(at, _)| *at);
    ranked.into_iter().map(|(_, harness)| harness.clone()).collect()
}

/// Move an id with the destination clamped. `None` is the unchanged-array identity at the native boundary.
pub fn move_id(ids: &[String], from: f64, to: f64) -> Option<Vec<String>> {
    let target = 0.0f64.max((ids.len() as f64 - 1.0).min(to));
    if from < 0.0 || from >= ids.len() as f64 || target == from { return None; }
    let mut next = ids.to_vec();
    let id = next.remove(from as usize);
    next.insert(target as usize, id);
    if ids.is_empty() { return None; }
    Some(next)
}

/// Choose the first enabled and available id, otherwise the first enabled id.
pub fn start_harness_of<T>(harnesses: &[T], off: &[String], id: impl Fn(&T) -> &str, available: impl Fn(&T) -> bool) -> Option<String> {
    let on: Vec<&T> = harnesses.iter().filter(|harness| !off.iter().any(|x| x == id(harness))).collect();
    on.iter().copied().find(|harness| available(harness)).or_else(|| on.first().copied()).map(|harness| id(harness).to_string())
}

/// Enable or disable an id. The last enabled harness remains on, even after repeated or out-of-list ids.
pub fn set_harness_on(ids: &[String], off: &[String], id: &str, on: bool) -> Option<Vec<String>> {
    if on {
        if !off.iter().any(|x| x == id) { return None; }
        return Some(off.iter().filter(|x| x.as_str() != id).cloned().collect());
    }
    if off.iter().any(|x| x == id) { return None; }
    if !ids.iter().any(|x| x != id && !off.contains(x)) { return None; }
    let mut next = off.to_vec();
    next.push(id.into());
    Some(next)
}

/// The row's reason when unavailable, its off state, or its version.
pub fn harness_line(h: &HarnessLineInput, is_off: bool) -> String {
    if is_off { return h.version.as_ref().map_or_else(|| "Off".into(), |version| format!("Off · {version}")); }
    if !h.available { return h.reason.as_deref().unwrap_or("Not available").into(); }
    h.version.as_deref().unwrap_or("Ready").into()
}

/// Only these fields of a harness status concern its second line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessLineInput {
    pub available: bool,
    pub version: Option<String>,
    pub reason: Option<String>,
}

impl<'de> serde::Deserialize<'de> for HarnessLineInput {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        let available = value.get("available").and_then(serde_json::Value::as_bool).unwrap_or(false);
        let string = |name| value.get(name).and_then(serde_json::Value::as_str).map(Into::into);
        Ok(Self { available, version: string("version"), reason: string("reason") })
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use serde::{Deserialize, Serialize};

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    struct Row { id: String, available: bool }
    fn rows() -> Vec<Row> { [("pi", true), ("omp", true), ("grok", false), ("claude", true)].into_iter().map(|(id, available)| Row { id: id.into(), available }).collect() }
    fn ids(values: &[&str]) -> Vec<String> { values.iter().map(|id| (*id).into()).collect() }
    fn arranged(order: &[&str]) -> Vec<String> { arrange_harnesses(&rows(), &ids(order), |row| row.id.as_str()).into_iter().map(|row| row.id).collect() }

    #[test]
    fn draws_the_stored_order_first_then_the_rest_in_input_order() {
        assert_eq!(arranged(&[]), ["pi", "omp", "grok", "claude"]);
        assert_eq!(arranged(&["claude", "gone", "omp"]), ["claude", "omp", "pi", "grok"]);
    }

    #[test]
    fn moves_an_id_and_returns_none_without_a_move() {
        let input = ids(&["a", "b", "c"]);
        assert_eq!(move_id(&input, 2.0, 0.0).unwrap(), ids(&["c", "a", "b"]));
        assert_eq!(move_id(&input, 0.0, 9.0).unwrap(), ids(&["b", "c", "a"]));
        assert_eq!(move_id(&input, 1.0, 1.0), None);
    }

    #[test]
    fn chooses_available_before_enabled() {
        assert_eq!(start_harness_of(&rows(), &[], |row| row.id.as_str(), |row| row.available).as_deref(), Some("pi"));
        assert_eq!(start_harness_of(&arrange_harnesses(&rows(), &ids(&["grok", "claude"]), |row| row.id.as_str()), &[], |row| row.id.as_str(), |row| row.available).as_deref(), Some("claude"));
        assert_eq!(start_harness_of(&rows(), &ids(&["pi", "omp", "claude"]), |row| row.id.as_str(), |row| row.available).as_deref(), Some("grok"));
    }

    #[test]
    fn never_turns_off_the_last_enabled_harness() {
        let input = ids(&["a", "b"]);
        assert_eq!(set_harness_on(&input, &[], "a", false).unwrap(), ids(&["a"]));
        assert_eq!(set_harness_on(&input, &ids(&["a"]), "b", false), None);
        assert_eq!(set_harness_on(&input, &ids(&["a"]), "a", true).unwrap(), ids(&[]));
    }

    #[test]
    fn says_why_a_harness_is_off_or_not_ready() {
        assert_eq!(harness_line(&HarnessLineInput { available: true, version: Some("1.7.0".into()), reason: None }, false), "1.7.0");
        assert_eq!(harness_line(&HarnessLineInput { available: false, version: None, reason: Some("The grok CLI is not installed.".into()) }, false), "The grok CLI is not installed.");
        assert_eq!(harness_line(&HarnessLineInput { available: true, version: Some("1.7.0".into()), reason: None }, true), "Off · 1.7.0");
        assert_eq!(harness_line(&HarnessLineInput { available: true, version: None, reason: None }, false), "Ready");
    }
}
