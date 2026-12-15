//! A question's options as the harnesses send them: "(Recommended)" and "Other (type your own)"
//! in the labels, and a "(1/2)" step in the title.

use crate::turns::InteractionRequest;
use serde::{Deserialize, Serialize};

/// A title's text and optional "(1/2)" step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SplitStep { pub text: String, pub step: Option<String> }

/// A question's "(1/2)" step, split off its text.
pub fn split_step(text: &str) -> SplitStep {
    let end = crate::strings::trim_js_end(text).len();
    let Some(open) = text[..end].rfind('(') else { return SplitStep { text: text.into(), step: None } };
    if !text[open..end].ends_with(')') { return SplitStep { text: text.into(), step: None }; }
    let inside = &text[open + 1..end - 1];
    let Some((left, right)) = inside.split_once('/') else { return SplitStep { text: text.into(), step: None } };
    // `/\s*\((\d+)\s*\/\s*(\d+)\)\s*$/`: digits start at each end; whitespace may surround the slash only.
    let (left_digits, right_digits) = (left.trim_end_matches(crate::strings::is_js_whitespace), right.trim_start_matches(crate::strings::is_js_whitespace));
    if left_digits.is_empty() || right_digits.is_empty() || !left_digits.bytes().all(|b| b.is_ascii_digit()) || !right_digits.bytes().all(|b| b.is_ascii_digit()) { return SplitStep { text: text.into(), step: None }; }
    // The closing parenthesis must be last, with only JavaScript whitespace before the opening one.
    let prefix = &text[..open];
    if !prefix.is_empty() && !prefix.chars().next_back().is_some_and(crate::strings::is_js_whitespace) { return SplitStep { text: text.into(), step: None }; }
    SplitStep { text: crate::strings::trim_js(prefix).into(), step: Some(format!("{left} of {right}")) }
}

/// One option, annotated for its recommended marker and its free-text "Other" choice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub value: String,
    pub label: String,
    pub recommended: bool,
    /// "Other (type your own)": the harness asks for text next.
    pub other: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// The choices of a request, preserving values and aligning details by index.
pub fn choices_of(request: &InteractionRequest) -> Vec<Choice> {
    let details = request.extra.get("optionDetails").and_then(serde_json::Value::as_array);
    request.options.as_deref().unwrap_or_default().iter().enumerate().map(|(index, value)| {
        let recommended = recommended_label(value);
        let label = recommended.as_ref().unwrap_or(value);
        let detail = details.and_then(|details| details.get(index)).and_then(serde_json::Value::as_str).map(crate::strings::trim_js).filter(|detail| !detail.is_empty()).map(Into::into);
        let other = label.get(..5).is_some_and(|prefix| prefix.eq_ignore_ascii_case("other")) && label.chars().nth(5).is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
        Choice { value: value.clone(), label: label.clone(), recommended: recommended.is_some(), other, detail }
    }).collect()
}

/// The choice a question focuses on arrival (`ChoiceList`'s `first`): the first recommended one, else
/// the first, so a list with no recommendation still opens on its first row.
pub fn first_choice(choices: &[Choice]) -> usize {
    choices.iter().position(|c| c.recommended).unwrap_or(0)
}

/// The choice an arrow key lands on (`ChoiceList`'s walk): one step in `dir` with wrap, so the ends of
/// the list join. With no row focused the walk starts as the web's index arithmetic does: Down to the
/// first row, Up to the second-to-last. An empty list walks nowhere.
pub fn choice_step(current: Option<usize>, dir: i32, count: usize) -> Option<usize> {
    if count == 0 { return None; }
    let at = current.map(|c| c as i64).unwrap_or(-1);
    let count = count as i64;
    Some((at + dir as i64 + count).rem_euclid(count) as usize)
}

/// The choice a digit key picks (`1`–`9` name the first nine rows, as the card's number tiles do):
/// the picked row's index, or none for any other key or a digit past the list.
pub fn digit_choice(key: &str, count: usize) -> Option<usize> {
    let mut chars = key.chars();
    let digit = chars.next()?;
    if chars.next().is_some() || !('1'..='9').contains(&digit) { return None; }
    let index = digit as usize - '1' as usize;
    (index < count).then_some(index)
}

/// The label without a trailing case-insensitive "(recommended)", allowing either side's JavaScript whitespace.
fn recommended_label(value: &str) -> Option<String> {
    let end = crate::strings::trim_js_end(value).len();
    if !value[..end].ends_with(')') { return None; }
    let open = value[..end - 1].rfind('(')?;
    if !value[open + 1..end - 1].eq_ignore_ascii_case("recommended") { return None; }
    let prefix = &value[..open];
    Some(crate::strings::trim_js(prefix).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Map};

    #[test]
    fn splits_a_question_step_off_its_text() {
        assert_eq!(split_step("Move both? (1/2)"), SplitStep { text: "Move both?".into(), step: Some("1 of 2".into()) });
        assert_eq!(split_step("Plain"), SplitStep { text: "Plain".into(), step: None });
        assert_eq!(split_step("Question ( 01 / 20 )  "), SplitStep { text: "Question ( 01 / 20 )  ".into(), step: None });
        assert_eq!(split_step("Not a step (a/b)"), SplitStep { text: "Not a step (a/b)".into(), step: None });
    }

    #[test]
    fn reads_recommended_other_and_aligned_details() {
        let request = InteractionRequest { id: "r".into(), kind: "select".into(), title: "".into(), options: Some(vec!["Both (Recommended)".into(), "Other (type your own)".into()]), extra: Map::from_iter([("optionDetails".into(), json!(["Shared", ""]))]) };
        assert_eq!(choices_of(&request), [
            Choice { value: "Both (Recommended)".into(), label: "Both".into(), recommended: true, other: false, detail: Some("Shared".into()) },
            Choice { value: "Other (type your own)".into(), label: "Other (type your own)".into(), recommended: false, other: true, detail: None },
        ]);
    }

    fn choice(value: &str, recommended: bool) -> Choice {
        Choice { value: value.into(), label: value.into(), recommended, other: false, detail: None }
    }

    #[test]
    fn arrival_focus_is_the_first_recommended_else_the_first() {
        assert_eq!(first_choice(&[choice("A", false), choice("B", true), choice("C", true)]), 1);
        assert_eq!(first_choice(&[choice("A", false), choice("B", false)]), 0);
        assert_eq!(first_choice(&[]), 0);
    }

    #[test]
    fn arrows_walk_the_choices_and_wrap_at_both_ends() {
        assert_eq!(choice_step(Some(0), 1, 3), Some(1));
        assert_eq!(choice_step(Some(2), 1, 3), Some(0));
        assert_eq!(choice_step(Some(0), -1, 3), Some(2));
        assert_eq!(choice_step(Some(1), -1, 3), Some(0));
        // No focus yet: Down takes the first row, Up the second-to-last, as the web's arithmetic does.
        assert_eq!(choice_step(None, 1, 3), Some(0));
        assert_eq!(choice_step(None, -1, 3), Some(1));
        assert_eq!(choice_step(None, -1, 1), Some(0));
        assert_eq!(choice_step(Some(0), 1, 0), None);
    }

    #[test]
    fn digits_one_to_nine_pick_their_row_and_nothing_else() {
        assert_eq!(digit_choice("1", 3), Some(0));
        assert_eq!(digit_choice("3", 3), Some(2));
        assert_eq!(digit_choice("4", 3), None);
        assert_eq!(digit_choice("0", 3), None);
        assert_eq!(digit_choice("9", 12), Some(8));
        assert_eq!(digit_choice("10", 12), None);
        assert_eq!(digit_choice("a", 3), None);
        assert_eq!(digit_choice("", 3), None);
    }

    #[test]
    fn absent_options_are_empty() {
        let request = InteractionRequest { id: "r".into(), kind: "confirm".into(), title: "".into(), options: None, extra: Map::new() };
        assert!(choices_of(&request).is_empty());
    }
}
