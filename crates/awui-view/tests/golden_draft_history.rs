//! `src/web/draft-history.ts` against `awui_view::draft_history`.
mod common;
use awui_view::draft_history::{DraftHistory, DraftSnap};
use awui_view::paste_ranges::PasteRange;
use common::{check};
use serde_json::json;

fn snap(value: &str) -> DraftSnap { DraftSnap { value: value.into(), selection: [value.encode_utf16().count(); 2], pastes: None } }
fn paste_snap(value: &str) -> DraftSnap { DraftSnap { pastes: Some(vec![]), ..snap(value) } }
fn type_into(history: &mut DraftHistory, from: &str, text: &str, mut now: f64) -> String {
    let mut value = from.to_string();
    let units: Vec<u16> = text.encode_utf16().collect();
    for unit in units {
        let mut next = value.clone();
        next.push(char::decode_utf16(std::iter::once(unit)).next().unwrap().unwrap_or(char::REPLACEMENT_CHARACTER));
        history.record(&snap(&value), &next, now, false);
        value = next;
        now += 50.0;
    }
    value
}

#[test]
fn draft_history_answers_as_the_web_does() {
    check("draft-history", |fun, args| match fun {
        "undoRedoBurst" => {
            let mut history = DraftHistory::new();
            let value = type_into(&mut history, "", "hello", 0.0);
            Some(json!({ "undone": history.undo(&snap(&value)), "redone": history.redo(&snap("")) }))
        }
        "undoBoundary" => { let mut h = DraftHistory::new(); let value = type_into(&mut h, "", "ab cd", 0.0); Some(json!(h.undo(&snap(&value)))) }
        "undoPause" => { let mut h = DraftHistory::new(); let value = type_into(&mut h, "", "ab", 0.0); let value = type_into(&mut h, &value, "cd", 5100.0); Some(json!(h.undo(&snap(&value)))) }
        "undoEdits" => { let mut h = DraftHistory::new(); h.record(&snap("a"), "a\n", 0.0, true); h.record(&snap("a\n"), "a\nb", 10.0, false); Some(json!(h.undo(&snap("a\nb")))) }
        "undoPaste" => {
            let mut h = DraftHistory::new();
            h.record(&paste_snap("x "), "x paste", 0.0, true);
            let current = DraftSnap { pastes: Some(vec![PasteRange { id: 1, start: 2, length: 5 }]), ..snap("x paste") };
            Some(json!(h.undo(&current)))
        }
        "redoPaste" => {
            let mut h = DraftHistory::new();
            h.record(&paste_snap("x "), "x paste", 0.0, true);
            let current = DraftSnap { pastes: Some(vec![PasteRange { id: 1, start: 2, length: 5 }]), ..snap("x paste") };
            h.undo(&current);
            Some(json!(h.redo(&paste_snap("x "))))
        }
        "undoErase" => { let mut h = DraftHistory::new(); h.record(&snap("abc"), "ac", 0.0, false); h.record(&snap("ac"), "a", 50.0, false); Some(json!(h.undo(&snap("a")))) }
        "undoEmoji" => { let mut h = DraftHistory::new(); h.record(&snap("a"), "a😀", 0.0, false); h.record(&snap("a😀"), "a😀b", 50.0, false); Some(json!(h.undo(&snap("a😀b")))) }
        "undoNoHistory" => { let mut h = DraftHistory::new(); Some(json!(h.undo(&snap(common::str(args, 0))))) }
        "emptyRecord" => { let mut h = DraftHistory::new(); h.record(&snap("same"), "same", 0.0, false); Some(json!(h.undo(&snap("same")))) }
        "boundedPrefix" => {
            let mut h = DraftHistory::new();
            for i in 0..250 { h.record(&snap(&format!("v{i}")), &format!("v{}", i + 1), 0.0, true); }
            let mut answers = Vec::new();
            let mut now = "v250".to_string();
            for _ in 0..195 { let Some(snapshot) = h.undo(&snap(&now)) else { break }; now = snapshot.value.clone(); answers.push(snapshot); }
            Some(json!({ "count": answers.len(), "first": answers.first(), "last": answers.last() }))
        }
        "classify" => { let mut h = DraftHistory::new(); let before = common::str(args, 0); let after = common::str(args, 1); h.record(&snap(before), after, 0.0, false); Some(json!(h.undo(&snap(after)))) }
        "sequence" => { let mut h = DraftHistory::new(); let before = common::str(args, 0); let after = common::str(args, 1); h.record(&snap(before), after, 0.0, false); Some(json!(h.undo(&snap(after)))) }
        _ => None,
    });
}
