//! How big the draft is, in tokens, while it is typed: `src/web/token-estimate.ts` ported. The composer's figure beside
//! the context ring. A rough guess made in the browser: a tokenizer is model-specific and far too heavy to ship, and the
//! point is only "a small note" against "most of the window". Pure, so the rule and the thresholds are unit-tested; the
//! ring only draws the result. The golden cases in `tests/fixtures/view` hold the answers to the web's.

use serde::{Deserialize, Serialize};

use crate::usage::ContextUsage;
use crate::words::js_round;

/// Below this the figure stays hidden: a short sentence is not worth a number (images always show it).
pub const SHOW_FROM_TOKENS: f64 = 200.0;

/// Past this share of the window a send is "close to the limit": the figure turns to the warning colour.
pub const NEAR_LIMIT_PERCENT: f64 = 90.0;

/// What one attached image costs, a flat guess: providers price an image by its size (roughly 1,000 to 1,600 tokens for
/// a typical screenshot after resizing), and awui does not know which model will see it.
pub const TOKENS_PER_IMAGE: f64 = 1500.0;

/// Hiragana, katakana, CJK ideographs and Hangul: about a token a character, against about a quarter for English.
fn is_wide(code: u32) -> bool {
    (0x3040..=0x30ff).contains(&code) || (0x3400..=0x9fff).contains(&code) || (0xac00..=0xd7af).contains(&code) || (0xf900..=0xfaff).contains(&code)
}

/// The text as UTF-16 code units, which `charCodeAt` walks: a character outside the basic plane is a surrogate pair, so
/// its halves count separately, exactly as the web's guess does.
fn utf16_units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// Estimated tokens in a text: a quarter token per letter, digit, or space (the usual "4 characters a token"), half per
/// ASCII symbol (code and markup split into many short tokens) or other non-ASCII character (accents, emoji), a whole
/// one per CJK character. One linear pass with no allocation, since the draft can be a multi-megabyte paste
/// (`estimateTokens`).
pub fn estimate_tokens(text: &str) -> f64 {
    let mut quarters = 0.0f64;
    for unit in utf16_units(text) {
        let code = u32::from(unit);
        if code < 128 {
            let word = (48..=57).contains(&code) || (65..=90).contains(&code) || (97..=122).contains(&code) || code == 32 || code == 10 || code == 13 || code == 9;
            quarters += if word { 1.0 } else { 2.0 };
        } else {
            quarters += if is_wide(code) { 4.0 } else { 2.0 };
        }
    }
    (quarters / 4.0).ceil()
}

/// The draft's tokens: its text and its images (`draftTokens`).
pub fn draft_tokens(text: &str, images: f64) -> f64 {
    estimate_tokens(text) + images * TOKENS_PER_IMAGE
}

/// "500", "1.2k", "12k", "1.2M": the figure as the label says it (never more precision than the guess has)
/// (`formatDraftTokens`).
pub fn format_draft_tokens(n: f64) -> String {
    if n >= 1_000_000.0 {
        let digits = if n >= 10_000_000.0 { 0 } else { 1 };
        let fixed = crate::words::js_to_fixed(n / 1_000_000.0, digits);
        return format!("{}M", fixed.strip_suffix(".0").unwrap_or(&fixed));
    }
    if n >= 10_000.0 {
        return format!("{}k", js_round(n / 1000.0));
    }
    if n >= 1000.0 {
        let fixed = crate::words::js_to_fixed(n / 1000.0, 1);
        return format!("{}k", fixed.strip_suffix(".0").unwrap_or(&fixed));
    }
    if n >= 100.0 {
        (js_round(n / 10.0) * 10.0).to_string()
    } else {
        n.to_string()
    }
}

/// The draft's size against the context (`DraftSize`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftSize {
    pub tokens: f64,
    /// The label: "~1.2k tokens".
    pub label: String,
    /// The context's share before and after sending this, in percent; null while the window or its use is unknown.
    pub from: Option<f64>,
    pub to: Option<f64>,
    /// Sending would leave the context past NEAR_LIMIT_PERCENT of the window.
    pub near: bool,
}

/// The draft's size against the context, or null while it is too small to mention. The used tokens are the harness's
/// count when it gives one, else worked back from its percentage (`draftSize`).
pub fn draft_size(text: &str, images: f64, context: Option<&ContextUsage>) -> Option<DraftSize> {
    let tokens = draft_tokens(text, images);
    if images == 0.0 && tokens < SHOW_FROM_TOKENS {
        return None;
    }
    let label = format!("~{} tokens", format_draft_tokens(tokens));
    let used = match context {
        Some(c) if c.window > 0.0 => match c.tokens {
            Some(tokens) => Some(tokens),
            None => c.percent.map(|percent| (percent / 100.0) * c.window),
        },
        _ => None,
    };
    let Some(context) = context else {
        return Some(DraftSize { tokens, label, from: None, to: None, near: false });
    };
    let Some(used) = used else {
        return Some(DraftSize { tokens, label, from: None, to: None, near: false });
    };
    let from = (used / context.window) * 100.0;
    let to = ((used + tokens) / context.window) * 100.0;
    Some(DraftSize { tokens, label, from: Some(from), to: Some(to), near: to > NEAR_LIMIT_PERCENT })
}

/// The panel's row: "This message ≈ 1.2k tokens → context 17% → 19%" (no percentages while the window is unknown)
/// (`draftRow`).
pub fn draft_row(size: &DraftSize) -> String {
    let pct = |n: f64| {
        if n > 0.0 && n < 1.0 {
            "<1%".to_string()
        } else {
            format!("{}%", js_round(n))
        }
    };
    let move_through = match (size.from, size.to) {
        (Some(from), Some(to)) => format!(" → context {} → {}", pct(from), pct(to)),
        _ => String::new(),
    };
    format!("This message ≈ {} tokens{}", format_draft_tokens(size.tokens), move_through)
}

/// The warning under it when sending nears the limit; it suggests Compact only where the harness can (`draftWarning`).
pub fn draft_warning(size: &DraftSize, can_compact: bool) -> Option<String> {
    if !size.near {
        return None;
    }
    Some(if can_compact { "Close to the context limit — consider Compact".into() } else { "Close to the context limit".into() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(tokens: Option<f64>, window: f64, percent: Option<f64>) -> ContextUsage {
        ContextUsage { tokens, window, percent, categories: None }
    }

    #[test]
    fn counts_prose_at_about_four_characters_a_token() {
        assert_eq!(estimate_tokens(""), 0.0);
        assert_eq!(estimate_tokens(&"word ".repeat(400)), 500.0);
        assert_eq!(estimate_tokens("abcd"), 1.0);
        assert_eq!(estimate_tokens("abcde"), 2.0);
    }

    #[test]
    fn counts_symbols_and_non_ascii_denser_and_cjk_a_token_a_character() {
        let prose = estimate_tokens(&"a".repeat(400));
        assert!(estimate_tokens(&"{};()".repeat(80)) > prose);
        assert!(estimate_tokens(&"é".repeat(400)) > prose);
        assert_eq!(estimate_tokens("日本語のテキスト"), 8.0);
        assert_eq!(estimate_tokens("한국어"), 3.0);
    }

    #[test]
    fn handles_a_huge_paste_in_one_pass() {
        assert_eq!(estimate_tokens(&"x".repeat(4_000_000)), 1_000_000.0);
    }

    #[test]
    fn adds_a_flat_amount_per_image() {
        assert_eq!(draft_tokens("abcd", 2.0), 1.0 + 2.0 * TOKENS_PER_IMAGE);
    }

    #[test]
    fn rounds_to_what_a_guess_can_claim() {
        assert_eq!(format_draft_tokens(7.0), "7");
        assert_eq!(format_draft_tokens(204.0), "200");
        assert_eq!(format_draft_tokens(999.0), "1000");
        assert_eq!(format_draft_tokens(1000.0), "1k");
        assert_eq!(format_draft_tokens(1234.0), "1.2k");
        assert_eq!(format_draft_tokens(12_345.0), "12k");
        assert_eq!(format_draft_tokens(1_250_000.0), "1.3M");
    }

    #[test]
    fn stays_hidden_for_a_small_draft_and_shows_from_the_threshold_or_any_image() {
        assert_eq!(draft_size("", 0.0, Some(&ctx(Some(1000.0), 100_000.0, Some(1.0)))), None);
        assert_eq!(draft_size("hello there", 0.0, Some(&ctx(Some(1000.0), 100_000.0, Some(1.0)))), None);
        assert_eq!(draft_size(&"a".repeat((SHOW_FROM_TOKENS * 4.0 - 4.0) as usize), 0.0, None), None);
        assert_eq!(draft_size(&"a".repeat((SHOW_FROM_TOKENS * 4.0) as usize), 0.0, None).unwrap().tokens, SHOW_FROM_TOKENS);
        assert_eq!(draft_size("", 1.0, None).unwrap().tokens, TOKENS_PER_IMAGE);
        assert_eq!(draft_size("", 1.0, None).unwrap().label, "~1.5k tokens");
    }

    #[test]
    fn works_out_the_contexts_share_before_and_after() {
        let size = draft_size(&"word ".repeat(400), 0.0, Some(&ctx(Some(17_000.0), 100_000.0, Some(17.0)))).unwrap();
        assert_eq!(size.tokens, 500.0);
        assert_eq!(size.label, "~500 tokens");
        assert!(!size.near);
        assert!((size.from.unwrap() - 17.0).abs() < 1e-9);
        assert!((size.to.unwrap() - 17.5).abs() < 1e-9);
    }

    #[test]
    fn works_back_from_the_percentage_when_the_harness_gives_no_token_count() {
        let size = draft_size(&"word ".repeat(400), 0.0, Some(&ctx(None, 10_000.0, Some(40.0)))).unwrap();
        assert!((size.from.unwrap() - 40.0).abs() < 1e-9);
        assert!((size.to.unwrap() - 45.0).abs() < 1e-9);
    }

    #[test]
    fn says_only_the_figure_while_the_window_or_its_use_is_unknown() {
        assert_eq!(
            draft_size(&"word ".repeat(400), 0.0, None).unwrap(),
            DraftSize { tokens: 500.0, label: "~500 tokens".into(), from: None, to: None, near: false }
        );
        let size = draft_size(&"word ".repeat(400), 0.0, Some(&ctx(None, 100_000.0, None))).unwrap();
        assert_eq!(size.from, None);
        assert_eq!(size.to, None);
        assert!(!size.near);
        let size = draft_size(&"word ".repeat(400), 0.0, Some(&ctx(Some(5.0), 0.0, Some(0.0)))).unwrap();
        assert_eq!(size.from, None);
        assert_eq!(size.to, None);
        assert!(!size.near);
    }

    #[test]
    fn is_near_the_limit_only_when_sending_would_pass_90_percent_of_the_window() {
        assert!(!draft_size(&"word ".repeat(400), 0.0, Some(&ctx(Some(89_000.0), 100_000.0, Some(89.0)))).unwrap().near);
        assert!(draft_size(&"word ".repeat(400), 0.0, Some(&ctx(Some(89_600.0), 100_000.0, Some(89.6)))).unwrap().near);
        assert!(draft_size(&"word ".repeat(400), 0.0, Some(&ctx(Some(95_000.0), 100_000.0, Some(95.0)))).unwrap().near);
        // Images count: 1,500 tokens on a 10,000 window from 80% is 95%.
        assert!(draft_size("", 1.0, Some(&ctx(Some(8000.0), 10_000.0, Some(80.0)))).unwrap().near);
    }

    #[test]
    fn shows_the_move_through_the_context() {
        let size = draft_size(&"word ".repeat(1000), 0.0, Some(&ctx(Some(17_000.0), 100_000.0, Some(17.0)))).unwrap();
        assert_eq!(draft_row(&size), "This message ≈ 1.3k tokens → context 17% → 18%");
        assert_eq!(draft_warning(&size, true), None);
    }

    #[test]
    fn drops_the_percentages_when_the_window_is_unknown() {
        let size = draft_size(&"word ".repeat(400), 0.0, None).unwrap();
        assert_eq!(draft_row(&size), "This message ≈ 500 tokens");
    }

    #[test]
    fn suggests_compact_only_where_the_harness_has_it() {
        let size = draft_size(&"word ".repeat(400), 0.0, Some(&ctx(Some(95_000.0), 100_000.0, Some(95.0)))).unwrap();
        assert_eq!(draft_warning(&size, true).as_deref(), Some("Close to the context limit — consider Compact"));
        assert_eq!(draft_warning(&size, false).as_deref(), Some("Close to the context limit"));
    }
}
