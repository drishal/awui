//! The todo list as a tree, the way omp's TUI draws it: phases in order, each with a numeral and done/total,
//! and the tasks hanging under it. A list with no phases stays one flat branch. The status stack draws it.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// One task as the harness states it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TodoItem {
    pub phase: Option<String>,
    pub text: String,
    pub status: String,
}

/// A consecutive run of tasks of one phase.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TodoPhase {
    /// The phase's name, or null for tasks that belong to none.
    pub name: Option<String>,
    /// "I.", "II.", …: only when the list has phases at all.
    pub numeral: Option<String>,
    pub items: Vec<TodoItem>,
    pub done: usize,
    /// A task in it is under way.
    pub active: bool,
}

/// Whether a harness's status word marks a task finished.
pub fn is_done(status: &str) -> bool { status.contains("done") || status.contains("complete") }
/// Whether a harness's status word marks a task under way.
pub fn is_active(status: &str) -> bool { status.contains("progress") || status.contains("active") || status.contains("doing") }

/// 1 → "I", 14 → "XIV" (a list of phases is never long).
pub fn roman(mut n: u32) -> String {
    let mut out = String::new();
    for (value, letters) in [(10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I")] {
        while n >= value { out.push_str(letters); n -= value; }
    }
    out
}

/// Consecutive tasks of one phase become that phase; the order is the harness's.
pub fn todo_tree(todos: &[TodoItem]) -> Vec<TodoPhase> {
    let mut phases: Vec<TodoPhase> = Vec::new();
    for todo in todos {
        let name = todo.phase.as_deref().map(crate::strings::trim_js).filter(|name| !name.is_empty()).map(Into::into);
        if phases.last().is_none_or(|phase| phase.name != name) {
            phases.push(TodoPhase { name, numeral: None, items: Vec::new(), done: 0, active: false });
        }
        let phase = phases.last_mut().expect("a phase was just inserted");
        phase.items.push(todo.clone());
        if is_done(&todo.status) { phase.done += 1; }
        if is_active(&todo.status) { phase.active = true; }
    }
    let named = phases.iter().any(|phase| phase.name.is_some());
    let mut number = 0;
    for phase in &mut phases {
        if named && phase.name.is_some() { number += 1; phase.numeral = Some(format!("{}.", roman(number))); }
    }
    phases
}

/// The job ids a task names ("run e2e as bg_19", "waiting on bg-2"), restricted to known jobs and first-use order.
pub fn job_ids_in(text: &str, known: &HashSet<String>) -> Vec<String> {
    let mut out = Vec::<String>::new();
    let bytes = text.as_bytes();
    for (index, _) in text.match_indices("bg") {
        if word_byte(bytes, index.checked_sub(1)) { continue; }
        let Some(kind) = bytes.get(index + 2).filter(|byte| **byte == b'_' || **byte == b'-') else { continue };
        let mut end = index + 3;
        while bytes.get(end).is_some_and(|byte| byte.is_ascii_digit()) { end += 1; }
        if end == index + 3 || word_byte(bytes, Some(end)) { continue; }
        let id = &text[index..end];
        if *kind == b'_' || *kind == b'-' {
            if known.contains(id) && !out.iter().any(|seen| seen == id) { out.push(id.into()); }
        }
    }
    out
}

/// JavaScript's ASCII `\\b` boundary applies at either end of the id.
fn word_byte(bytes: &[u8], at: Option<usize>) -> bool { at.and_then(|at| bytes.get(at)).is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_') }

#[cfg(test)]
mod tests {
    use super::*;

    fn todo(phase: Option<&str>, status: &str) -> TodoItem { TodoItem { phase: phase.map(Into::into), text: status.into(), status: status.into() } }

    #[test]
    fn groups_consecutive_tasks_by_phase_numbered_with_counts() {
        let tree = todo_tree(&[todo(Some("Gates"), "completed"), todo(Some("Gates"), "in_progress"), todo(Some("Smoke"), "pending")]);
        assert_eq!(tree.iter().map(|phase| (phase.numeral.as_deref(), phase.name.as_deref(), phase.done, phase.items.len(), phase.active)).collect::<Vec<_>>(), [(Some("I."), Some("Gates"), 1, 2, true), (Some("II."), Some("Smoke"), 0, 1, false)]);
        let mixed = todo_tree(&[todo(Some("A"), "pending"), todo(None, "pending"), todo(Some("A"), "done")]);
        assert_eq!(mixed.iter().map(|phase| phase.numeral.as_deref()).collect::<Vec<_>>(), [Some("I."), None, Some("II.")]);
    }

    #[test]
    fn keeps_a_list_without_phases_as_one_flat_branch() {
        let tree = todo_tree(&[todo(None, "completed"), todo(None, "pending")]);
        assert_eq!((tree.len(), tree[0].name.as_deref(), tree[0].numeral.as_deref(), tree[0].done), (1, None, None, 1));
    }

    #[test]
    fn writes_numerals() {
        assert_eq!([1, 2, 4, 9, 14].map(roman), ["I", "II", "IV", "IX", "XIV"]);
    }

    #[test]
    fn finds_known_jobs_and_not_larger_ids() {
        let known = HashSet::from(["bg_19".into(), "bg_2".into()]);
        assert_eq!(job_ids_in("test:e2e:fast (running as bg_19), then bg_2 and bg_19", &known), ["bg_19", "bg_2"]);
        assert!(job_ids_in("bg_7 is not one of ours", &HashSet::from(["bg_19".into()])).is_empty());
        assert_eq!(job_ids_in("bg-2", &HashSet::from(["bg-2".into()])), ["bg-2"]);
        assert!(job_ids_in("dbg_19 bg_190", &known).is_empty());
    }
}
