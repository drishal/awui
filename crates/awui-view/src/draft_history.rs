//! Undo and redo for the composer's plain-text draft (`src/web/draft-history.ts`). Redrawing chips clears the browser's
//! undo stack, so the editor keeps bounded snapshots, selection, and paste ranges. Adjacent plain typing or erasing joins
//! one burst until a pause, whitespace, or caret jump. The caller supplies every clock value.

use crate::paste_ranges::PasteRange;
use crate::strings::{is_js_whitespace};
use serde::{Deserialize, Serialize};

/// The draft, the selection it had, and where its long pastes were. Offsets are UTF-16 code units.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftSnap {
    pub value: String,
    pub selection: [usize; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pastes: Option<Vec<PasteRange>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeKind { Type, Erase, Edit }

/// How many snapshots are kept in each direction.
pub const HISTORY_LIMIT: usize = 200;
/// A pause this long (ms) ends a typing burst.
pub const BURST_MS: f64 = 1000.0;

#[derive(Debug, Clone)]
struct Classified { kind: ChangeKind, at: usize }

fn classify(before: &str, after: &str) -> Classified {
    let a: Vec<u16> = before.encode_utf16().collect();
    let b: Vec<u16> = after.encode_utf16().collect();
    let mut prefix = 0;
    while prefix < a.len().min(b.len()) && a[prefix] == b[prefix] { prefix += 1; }
    if b.len() == a.len() + 1 && b[prefix + 1..] == a[prefix..] {
        let whitespace = char::decode_utf16(std::iter::once(b[prefix])).next().is_some_and(|c| c.is_ok_and(is_js_whitespace));
        if !whitespace { return Classified { kind: ChangeKind::Type, at: prefix }; }
    }
    if a.len() == b.len() + 1 && a[prefix + 1..] == b[prefix..] { return Classified { kind: ChangeKind::Erase, at: prefix }; }
    Classified { kind: ChangeKind::Edit, at: prefix }
}

/// The editor's bounded, independent undo and redo stacks.
#[derive(Debug, Default)]
pub struct DraftHistory {
    undos: Vec<DraftSnap>,
    redos: Vec<DraftSnap>,
    last: Option<(ChangeKind, String, usize, f64)>,
}

impl DraftHistory {
    pub fn new() -> Self { Self::default() }

    /// Note a change. `forced_edit` keeps it separate rather than joining the previous burst.
    pub fn record(&mut self, before: &DraftSnap, after: &str, now: f64, forced_edit: bool) {
        if before.value == after { return; }
        let classified = classify(&before.value, after);
        let kind = if forced_edit { ChangeKind::Edit } else { classified.kind };
        let joins = kind != ChangeKind::Edit && self.last.as_ref().is_some_and(|(last_kind, value, at, time)| {
            *last_kind == kind && value == &before.value && now - time < BURST_MS && match kind {
                ChangeKind::Type => classified.at == at + 1,
                ChangeKind::Erase => classified.at == *at || classified.at + 1 == *at,
                ChangeKind::Edit => false,
            }
        });
        if !joins {
            self.undos.push(before.clone());
            if self.undos.len() > HISTORY_LIMIT { self.undos.remove(0); }
        }
        self.redos.clear();
        self.last = Some((kind, after.to_string(), classified.at, now));
    }

    /// Forget everything, as when the draft was sent or cleared.
    pub fn reset(&mut self) { self.undos.clear(); self.redos.clear(); self.last = None; }

    /// The snapshot to go back to; `None` when no different snapshot exists.
    pub fn undo(&mut self, now: &DraftSnap) -> Option<DraftSnap> {
        self.last = None;
        let mut redos = std::mem::take(&mut self.redos);
        let answer = Self::step(&mut self.undos, &mut redos, now);
        self.redos = redos;
        answer
    }

    /// The snapshot to go forward to; `None` when no different snapshot exists.
    pub fn redo(&mut self, now: &DraftSnap) -> Option<DraftSnap> {
        self.last = None;
        let mut undos = std::mem::take(&mut self.undos);
        let answer = Self::step(&mut self.redos, &mut undos, now);
        self.undos = undos;
        answer
    }

    fn step(from: &mut Vec<DraftSnap>, to: &mut Vec<DraftSnap>, now: &DraftSnap) -> Option<DraftSnap> {
        while let Some(snapshot) = from.pop() {
            if snapshot.value == now.value { continue; }
            to.push(now.clone());
            if to.len() > HISTORY_LIMIT { to.remove(0); }
            return Some(snapshot);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn snap(value: &str) -> DraftSnap { DraftSnap { value: value.into(), selection: [value.encode_utf16().count(); 2], pastes: None } }
    fn paste_snap(value: &str, pastes: Vec<PasteRange>) -> DraftSnap { DraftSnap { pastes: Some(pastes), ..snap(value) } }
    fn type_into(history: &mut DraftHistory, from: &str, text: &str, mut now: f64) -> (String, f64) {
        let mut value = from.to_string();
        for c in text.chars() {
            let mut next = value.clone();
            next.push(c);
            history.record(&snap(&value), &next, now, false);
            value = next;
            now += 50.0;
        }
        (value, now)
    }

    #[test]
    fn undoes_a_burst_as_one_step_and_redoes_it() {
        let mut history = DraftHistory::new();
        let (value, _) = type_into(&mut history, "", "hello", 0.0);
        assert_eq!(history.undo(&snap(&value)), Some(snap("")));
        assert_eq!(history.redo(&snap("")), Some(snap("hello")));
    }

    #[test]
    fn separates_space_pause_and_caret_jump() {
        let mut history = DraftHistory::new();
        let (value, _) = type_into(&mut history, "", "ab cd", 0.0);
        assert_eq!(history.undo(&snap(&value)).unwrap().value, "ab ");
        let mut history = DraftHistory::new();
        let (value, now) = type_into(&mut history, "", "ab", 0.0);
        let (value, _) = type_into(&mut history, &value, "cd", now + 5000.0);
        assert_eq!(history.undo(&snap(&value)).unwrap().value, "ab");
        let mut history = DraftHistory::new();
        let (_, now) = type_into(&mut history, "", "ab", 0.0);
        history.record(&DraftSnap { selection: [0, 0], ..snap("ab") }, "xab", now, false);
        assert_eq!(history.undo(&snap("xab")).unwrap().value, "ab");
    }

    #[test]
    fn a_new_change_drops_redo_and_forced_edits_keep_their_steps() {
        let mut history = DraftHistory::new();
        history.record(&snap("a"), "a\n", 0.0, true);
        history.record(&snap("a\n"), "a\nb", 10.0, false);
        assert_eq!(history.undo(&snap("a\nb")).unwrap(), snap("a\n"));
        assert_eq!(history.undo(&snap("a\n")).unwrap(), snap("a"));
        assert_eq!(history.undo(&snap("a")), None);
        history.redo(&snap("a"));
        history.record(&snap("a\n"), "a\nz", 20.0, false);
        assert_eq!(history.redo(&snap("a\nz")), None);
    }

    #[test]
    fn is_bounded_and_can_be_reset() {
        let mut history = DraftHistory::new();
        for i in 0..HISTORY_LIMIT + 50 { history.record(&snap(&format!("v{i}")), &format!("v{}", i + 1), 0.0, true); }
        let mut now = format!("v{}", HISTORY_LIMIT + 50);
        let mut count = 0;
        while let Some(snapshot) = history.undo(&snap(&now)) { now = snapshot.value; count += 1; }
        assert_eq!(count, HISTORY_LIMIT);
        history.reset();
        assert_eq!(history.undo(&snap("x")), None);
    }

    #[test]
    fn restores_independent_paste_ranges_in_both_directions() {
        let mut history = DraftHistory::new();
        let range = PasteRange { id: 1, start: 2, length: 12 };
        let mut ranges = vec![range];
        history.record(&paste_snap("x pasted text", ranges.clone()), "y", 0.0, true);
        ranges[0].id = 9;
        let back = history.undo(&snap("y")).unwrap();
        assert_eq!(back.pastes.clone().unwrap(), vec![range]);
        history.redo(&back);
        let chip = paste_snap("a pasted text", vec![range]);
        history.record(&chip, "a", 0.0, true);
        assert_eq!(history.undo(&snap("a")), Some(chip));

    }
}
