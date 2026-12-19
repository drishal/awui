//! The notice stack from `src/web/toast-stack.ts`: ordering, the cap, merging, timeouts, and its clearance from the dock.
//! Every clock value is an argument. An action's data stays serializable; the view or a host separately supplies its callback.

use serde::{Deserialize, Serialize};

/// How many cards are drawn; the rest are only counted ("+2").
pub const MAX_VISIBLE: usize = 3;
/// How far sideways a notice card must travel (px) for letting go to dismiss it (`gestures.ts`).
pub const TOAST_SWIPE_PX: f64 = 90.0;

/// What letting go of a notice card does (`gestures.ts`'s `toastSwipe`): a long enough, mostly
/// sideways swipe dismisses it; anything else springs back.
pub fn toast_swipe(dx: f64, dy: f64) -> bool {
    dx.abs() > TOAST_SWIPE_PX && dx.abs() > dy.abs()
}
/// How long a dismissed card sinks before it is gone (matches styles/toasts.css).
pub const LEAVE_MS: f64 = 180.0;
/// The air a notice keeps over the dock it sits above, and off the rail beside it.
pub const DOCK_GAP: f64 = 12.0;
/// The lowest the stack may sit (px from the bottom): a tall dock must not push it off the screen.
pub const MIN_FROM_BOTTOM: f64 = 30.0;

/// A toast's meaning, for its colour rule and icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToastKind { Ok, Warn, Danger, Undo }

/// A toast's dismissal position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Leaving { pub slot: usize }


/// Only the label crosses the serializable boundary; JavaScript's `run` callback cannot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToastAction { pub label: String }
/// A notice or repeated notices on one card.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Toast {
    pub id: String,
    /// Notices with the same key merge and replace one another.
    pub key: String,
    pub text: String,
    pub count: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<ToastAction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<ToastKind>,
    /// When it goes (ms clock); `None` while it is held.
    pub deadline: Option<f64>,
    /// The time left, kept while it is held.
    pub left: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leaving: Option<Leaving>,
}

/// The serializable part of a new notice. The host binds an action's label to its callback.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToastInput {
    pub key: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<ToastAction>,
    pub ms: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<ToastKind>,
}

/// Add a notice in front. `counter` starts at zero and stores the most recently allocated id.
pub fn push_toast(stack: &[Toast], input: &ToastInput, now_ms: f64, held: bool, counter: &mut u64) -> Vec<Toast> {
    *counter += 1;
    // JavaScript increments before selecting a repeated id; an existing card keeps that older id.
    let same = stack.iter().position(|toast| toast.key == input.key && toast.leaving.is_none());
    let id = match same {
        Some(index) => stack[index].id.clone(),
        None => {
            format!("toast-{counter}")
        }
    };
    let toast = Toast {
        id,
        key: input.key.clone(),
        text: input.text.clone(),
        count: same.map_or(1.0, |index| stack[index].count + 1.0),
        session_id: input.session_id.as_ref().filter(|id| !id.is_empty()).cloned(),
        action: input.action.clone(),
        kind: input.kind,
        deadline: if held { None } else { Some(now_ms + input.ms) },
        left: input.ms,
        leaving: None,
    };
    let mut out = vec![toast];
    out.extend(stack.iter().enumerate().filter(|(index, _)| Some(*index) != same).map(|(_, toast)| toast.clone()));
    out
}

/// Dismiss one by id: it starts to sink from its visible slot.
pub fn dismiss_toast(stack: &[Toast], id: &str, now_ms: f64) -> Vec<Toast> {
    let slot = stack.iter().filter(|toast| toast.leaving.is_none()).position(|toast| toast.id == id);
    let Some(slot) = slot else { return stack.to_vec(); };
    stack.iter().map(|toast| {
        if toast.id != id { toast.clone() }
        else { Toast { deadline: Some(now_ms + LEAVE_MS), left: LEAVE_MS, leaving: Some(Leaving { slot }), ..toast.clone() } }
    }).collect()
}

/// Freeze every live timer; a sinking card still goes.
pub fn hold_toasts(stack: &[Toast], now_ms: f64) -> Vec<Toast> {
    stack.iter().map(|toast| match (toast.leaving, toast.deadline) {
        (None, Some(deadline)) => Toast { left: (deadline - now_ms).max(0.0), deadline: None, ..toast.clone() },
        _ => toast.clone(),
    }).collect()
}

/// Restart each held timer from its remaining duration.
pub fn release_toasts(stack: &[Toast], now_ms: f64) -> Vec<Toast> {
    stack.iter().map(|toast| if toast.deadline.is_none() { Toast { deadline: Some(now_ms + toast.left), ..toast.clone() } } else { toast.clone() }).collect()
}

/// Drop what has run out, including a dismissed card that has sunk.
pub fn sweep_toasts(stack: &[Toast], now_ms: f64) -> Vec<Toast> { stack.iter().filter(|toast| toast.deadline.is_none_or(|deadline| deadline > now_ms)).cloned().collect() }

/// When the next running timer ends, or `None` when all are held.
pub fn next_deadline(stack: &[Toast]) -> Option<f64> {
    let mut next = None;
    for deadline in stack.iter().filter_map(|toast| toast.deadline) {
        if next.is_none_or(|current| deadline < current) { next = Some(deadline); }
    }
    next
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Card { pub toast: Toast, pub slot: usize }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    pub cards: Vec<Card>,
    /// Notices past the cap, for the "+N".
    pub hidden: usize,
}

/// Up to three live cards, plus any sinking cards in their previous visible slots.
pub fn layout_toasts(stack: &[Toast]) -> Layout {
    let live = stack.iter().filter(|toast| toast.leaving.is_none()).collect::<Vec<_>>();
    let mut cards = live.iter().take(MAX_VISIBLE).enumerate().map(|(slot, toast)| Card { toast: (*toast).clone(), slot }).collect::<Vec<_>>();
    cards.extend(stack.iter().filter(|toast| toast.leaving.is_some_and(|leaving| leaving.slot < MAX_VISIBLE)).map(|toast| Card { toast: toast.clone(), slot: toast.leaving.unwrap().slot }));
    Layout { cards, hidden: live.len().saturating_sub(MAX_VISIBLE) }
}

/// The stack's bottom edge from the viewport's bottom, clearing the dock and its fan.
pub fn stack_offset(viewport_h: f64, dock_top: f64, fan: f64) -> f64 { (viewport_h - dock_top + fan + DOCK_GAP).max(MIN_FROM_BOTTOM + fan) }

/// The stack's right edge outside the context rail.
pub fn stack_inset(rail_width: f64) -> f64 { DOCK_GAP + 4.0 + rail_width.max(0.0) }

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json};

    fn input(key: &str, ms: f64) -> ToastInput { ToastInput { key: key.into(), text: key.into(), session_id: None, action: None, ms, kind: None } }
    fn add(stack: &[Toast], key: &str, now: f64, ms: f64) -> Vec<Toast> {
        let mut next = 0;
        for toast in stack {
            if let Some(id) = toast.id.strip_prefix("toast-") { next = next.max(id.parse().unwrap_or(0)); }
        }
        push_toast(stack, &input(key, ms), now, false, &mut next)
    }

    #[test]
    fn puts_the_newest_in_front_and_draws_three_counting_the_rest() {
        let mut stack = Vec::new();
        for key in ["a", "b", "c", "d", "e"] { stack = add(&stack, key, 0.0, 1000.0); }
        let layout = layout_toasts(&stack);
        assert_eq!(layout.cards.iter().map(|card| (card.toast.key.as_str(), card.slot)).collect::<Vec<_>>(), [("e", 0), ("d", 1), ("c", 2)]);
        assert_eq!(layout.hidden, 2);
    }

    #[test]
    fn merges_a_repeat_for_the_same_key_into_one_card_in_front() {
        let mut stack = add(&[], "chat:1", 0.0, 1000.0);
        stack = add(&stack, "chat:2", 10.0, 1000.0);
        stack = add(&stack, "chat:1", 500.0, 1000.0);
        assert_eq!(stack.iter().map(|toast| (toast.key.as_str(), toast.count)).collect::<Vec<_>>(), [("chat:1", 2.0), ("chat:2", 1.0)]);
        assert_eq!(stack[0].deadline, Some(1500.0));
        assert_eq!(stack[0].id, "toast-1");
    }

    #[test]
    fn freezes_timers_while_held_and_resumes_with_the_time_left() {
        let mut stack = add(&[], "a", 0.0, 1000.0);
        stack = hold_toasts(&stack, 400.0);
        assert_eq!((stack[0].deadline, stack[0].left), (None, 600.0));
        assert_eq!(sweep_toasts(&stack, 99_999.0).len(), 1);
        stack = release_toasts(&stack, 5000.0);
        assert_eq!(stack[0].deadline, Some(5600.0));
        assert_eq!(next_deadline(&stack), Some(5600.0));
        assert_eq!(sweep_toasts(&stack, 5599.0).len(), 1);
        assert_eq!(sweep_toasts(&stack, 5600.0).len(), 0);
    }

    #[test]
    fn sinks_a_dismissed_card_in_its_slot_then_removes_it() {
        let mut stack = Vec::new();
        for key in ["a", "b", "c"] { stack = add(&stack, key, 0.0, 1000.0); }
        let id = stack.iter().find(|toast| toast.key == "b").unwrap().id.clone();
        stack = dismiss_toast(&stack, &id, 100.0);
        let cards = layout_toasts(&stack).cards;
        assert_eq!(cards.iter().filter(|card| card.toast.leaving.is_none()).map(|card| (card.toast.key.as_str(), card.slot)).collect::<Vec<_>>(), [("c", 0), ("a", 1)]);
        assert_eq!(cards.iter().find(|card| card.toast.leaving.is_some()).unwrap().slot, 1);
        assert_eq!(sweep_toasts(&stack, 100.0 + LEAVE_MS).iter().map(|toast| toast.key.as_str()).collect::<Vec<_>>(), ["c", "a"]);
    }

    #[test]
    fn clears_the_dock_but_never_the_screen() {
        assert_eq!(stack_offset(844.0, 594.0, 0.0), 844.0 - 594.0 + DOCK_GAP);
        assert_eq!(stack_offset(844.0, 594.0, 14.0), 844.0 - 594.0 + 14.0 + DOCK_GAP);
        assert_eq!(stack_offset(844.0, 830.0, 0.0), MIN_FROM_BOTTOM);
        assert_eq!(stack_inset(0.0), DOCK_GAP + 4.0);
        assert_eq!(stack_inset(40.0), DOCK_GAP + 4.0 + 40.0);
        assert_eq!(stack_inset(272.0), DOCK_GAP + 4.0 + 272.0);
    }

    #[test]
    fn does_not_hold_a_sinking_card_and_repeated_key_starts_fresh() {
        let mut stack = add(&[], "a", 0.0, 1000.0);
        let id = stack[0].id.clone();
        stack = dismiss_toast(&stack, &id, 0.0);
        assert_eq!(hold_toasts(&stack, 10.0)[0].deadline, Some(LEAVE_MS));
        stack = add(&stack, "a", 20.0, 1000.0);
        assert_eq!(stack.len(), 2);
        assert_eq!(stack[0].count, 1.0);
    }

    #[test]
    fn a_swipe_must_be_long_and_mostly_sideways() {
        assert!(toast_swipe(91.0, 0.0));
        assert!(!toast_swipe(-90.0, 20.0));
        assert!(!toast_swipe(63.0, 0.0), "short of the threshold springs back");
        assert!(!toast_swipe(64.0, 64.0), "as much down as across is a scroll, not a swipe");
        assert!(!toast_swipe(10.0, 90.0));
    }

    #[test]
    fn action_labels_survive_the_serializable_shape() {
        let toast: Toast = serde_json::from_value(json!({"id": "t", "key": "undo", "text": "Marked", "count": 1, "action": {"label": "Undo"}, "deadline": 1000, "left": 1000})).unwrap();
        assert_eq!(toast.action, Some(ToastAction { label: "Undo".into() }));
        assert_eq!(serde_json::to_value(toast).unwrap()["action"], json!({"label": "Undo"}));
    }
}
