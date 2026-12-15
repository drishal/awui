//! `src/shared/approval.ts`: the exact requests a plain approval card can answer, and their Approve/Deny answers.
//! The wire types belong to `awui-api`; this module only applies the shared rule to them.

use awui_client::{InteractionAnswer, InteractionRequest};
use serde::{Deserialize, Serialize};

pub const DENIED_NO_ANSWER_PREFIX: &str = "denied: no answer in";

/// A confirmation, or a choice containing exactly Approve and Deny (case-insensitive).
pub fn is_approval(request: &InteractionRequest) -> bool {
    if request.kind == "confirm" { return true; }
    let options: Vec<String> = request.options.iter().map(|option| option.to_lowercase()).collect();
    request.kind == "select" && options.len() == 2 && options.iter().any(|option| option == "approve") && options.iter().any(|option| option == "deny")
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApprovalAnswers {
    pub approve: InteractionAnswer,
    pub deny: InteractionAnswer,
}

/// Preserve each select option's original spelling in its answer, not the normalized spelling used to recognize it.
pub fn approval_answers(request: &InteractionRequest) -> Option<ApprovalAnswers> {
    if !is_approval(request) { return None; }
    if request.kind == "confirm" {
        return Some(ApprovalAnswers { approve: InteractionAnswer::Confirm { confirmed: true }, deny: InteractionAnswer::Confirm { confirmed: false } });
    }
    let approve = request.options.iter().find(|option| option.to_lowercase() == "approve").cloned().unwrap_or_else(|| "Approve".into());
    let deny = request.options.iter().find(|option| option.to_lowercase() == "deny").cloned().unwrap_or_else(|| "Deny".into());
    Some(ApprovalAnswers { approve: InteractionAnswer::Select { value: approve }, deny: InteractionAnswer::Select { value: deny } })
}

/// The configured wait in whole minutes; sub-minute and expired timeouts still say one minute.
pub fn approval_timeout_reason(request: &InteractionRequest) -> Option<String> {
    if !is_approval(request) { return None; }
    let expires_at = request.expires_at?;
    let minutes = crate::words::js_round((expires_at - request.created_at) as f64 / 60_000.0).max(1.0);
    Some(format!("{DENIED_NO_ANSWER_PREFIX} {minutes} min"))
}

/// How many queued cards stand behind the front one (`ApprovalStack`'s `behind`): one sheet per waiting
/// request, capped at two, so three or more pending still draw two sheets.
pub fn queue_depth(pending: usize) -> usize {
    pending.saturating_sub(1).min(2)
}

/// The status line's queue count (`{pending.length - 1} more`), absent while one request waits.
pub fn more_label(pending: usize) -> Option<String> {
    (pending > 1).then(|| format!("{} more", pending - 1))
}

/// The decision an arrow key lands on (`moveDecision`): every arrow advances one step with wrap, so
/// the two decisions take turns under the finger; when neither holds focus the walk starts at the first
/// (Deny), and fewer than two decisions walk nowhere.
pub fn next_decision(current: Option<usize>, decisions: usize) -> Option<usize> {
    if decisions < 2 { return None; }
    Some(current.map_or(0, |at| (at + 1) % decisions))
}

/// Only the request's explicit Deny answer is a denial; cancellation and other answers are not.
pub fn is_denial(request: &InteractionRequest, answer: &InteractionAnswer) -> bool {
    let Some(answers) = approval_answers(request) else { return false; };
    match answer {
        InteractionAnswer::Confirm { confirmed } => matches!(answers.deny, InteractionAnswer::Confirm { .. }) && !confirmed,
        InteractionAnswer::Select { value } => matches!(answers.deny, InteractionAnswer::Select { value: ref deny } if value == deny),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn request(kind: &str, options: &[&str]) -> InteractionRequest {
        InteractionRequest {
            id: "r".into(), kind: kind.into(), title: "Allow?".into(), message: None, options: options.iter().map(|s| (*s).into()).collect(),
            option_details: vec![], placeholder: None, prefill: None, secret: None, expires_at: None, created_at: 0, extra: BTreeMap::new(),
        }
    }

    #[test]
    fn knows_an_approval_from_another_question() {
        assert_eq!(approval_answers(&request("select", &["Approve", "Deny"])).unwrap().approve, InteractionAnswer::Select { value: "Approve".into() });
        assert_eq!(approval_answers(&request("select", &["A", "B", "C"])), None);
        assert_eq!(approval_answers(&request("input", &[])), None);
        assert_eq!(approval_answers(&request("select", &["Approve", "Approve"])), None);
    }

    #[test]
    fn confirmation_sends_true_or_false_not_select_options() {
        let request = request("confirm", &[]);
        assert!(is_approval(&request));
        assert_eq!(approval_answers(&request), Some(ApprovalAnswers { approve: InteractionAnswer::Confirm { confirmed: true }, deny: InteractionAnswer::Confirm { confirmed: false } }));
        assert!(is_denial(&request, &InteractionAnswer::Confirm { confirmed: false }));
        assert!(!is_denial(&request, &InteractionAnswer::Confirm { confirmed: true }));
        assert!(!is_denial(&request, &InteractionAnswer::Cancel));
    }

    #[test]
    fn select_recognition_is_case_insensitive_but_answers_keep_original_options() {
        let request = request("select", &["DENY", "Approve"]);
        let answers = approval_answers(&request).unwrap();
        assert_eq!(answers.deny, InteractionAnswer::Select { value: "DENY".into() });
        assert!(is_denial(&request, &InteractionAnswer::Select { value: "DENY".into() }));
        assert!(!is_denial(&request, &InteractionAnswer::Select { value: "deny".into() }));
    }

    #[test]
    fn queued_cards_show_at_most_two_sheets_and_count_the_rest() {
        assert_eq!(queue_depth(0), 0);
        assert_eq!(queue_depth(1), 0);
        assert_eq!(queue_depth(2), 1);
        assert_eq!(queue_depth(3), 2);
        assert_eq!(queue_depth(9), 2);
        assert_eq!(more_label(1), None);
        assert_eq!(more_label(2).as_deref(), Some("1 more"));
        assert_eq!(more_label(4).as_deref(), Some("3 more"));
    }

    #[test]
    fn arrow_keys_walk_the_two_decisions_and_wrap() {
        // Deny (0) and Approve (1) take turns whichever arrow moves, as the web's walk does.
        assert_eq!(next_decision(Some(0), 2), Some(1));
        assert_eq!(next_decision(Some(1), 2), Some(0));
        // Focus elsewhere in the card starts the walk at the first decision.
        assert_eq!(next_decision(None, 2), Some(0));
        // One decision has nowhere to walk to.
        assert_eq!(next_decision(Some(0), 1), None);
        assert_eq!(next_decision(None, 0), None);
    }

    #[test]
    fn timeouts_round_whole_minutes_with_a_one_minute_floor() {
        let timed = InteractionRequest { expires_at: Some(30_000), ..request("confirm", &[]) };
        assert_eq!(approval_timeout_reason(&timed).as_deref(), Some("denied: no answer in 1 min"));
        let timed = InteractionRequest { expires_at: Some(600_000), ..timed };
        assert_eq!(approval_timeout_reason(&timed).as_deref(), Some("denied: no answer in 10 min"));
        assert_eq!(approval_timeout_reason(&request("confirm", &[])), None);
    }
}
