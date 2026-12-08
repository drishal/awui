//! `src/web/turn-time.ts`: a prompt's clock time, a turn's measured duration, and the answer row's quiet speed text.
//! Missing clocks and rates stay missing; nothing borrows session averages. Date functions take the effective UTC offset
//! and either an explicit English weekday/month label or a locale, so no hidden host clock, zone, or locale affects them.

use crate::{turns::Turn, words::{format_span as shared_format_span, js_round}};
use serde::{Deserialize, Serialize};


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DateParts { year: i64, month: u32, day: u32, hour: u32, minute: u32, second: u32, weekday: u32 }

/// Howard Hinnant's days-to-civil, extended with the local time from an offset supplied by the environment.
fn date_parts(at_ms: f64, offset_ms: f64) -> DateParts {
    let total_seconds = ((at_ms + offset_ms) / 1000.0).floor() as i64;
    let days = total_seconds.div_euclid(86_400);
    let seconds = total_seconds.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 + doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    DateParts { year, month, day, hour: (seconds / 3_600) as u32, minute: ((seconds % 3_600) / 60) as u32, second: (seconds % 60) as u32, weekday: (days + 4).rem_euclid(7) as u32 }
}

fn civil_days(year: i64, month: u32, day: u32) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = month as i64;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Calendar dates differ, rather than a fixed 24-hour interval. The offset belongs to the timestamp being converted.
fn calendar_days(from: f64, to: f64, from_offset: f64, now_offset: f64) -> i64 {
    let a = date_parts(from, from_offset);
    let b = date_parts(to, now_offset);
    civil_days(b.year, b.month, b.day) - civil_days(a.year, a.month, a.day)
}

/// The short clock shared by `en-US` and `de-DE`; the supplied locale selects 12- or 24-hour notation.
fn clock(at: f64, offset_ms: f64, locale: &str) -> String {
    let parts = date_parts(at, offset_ms);
    if locale.to_ascii_lowercase().starts_with("de") {
        format!("{}:{:02}", parts.hour, parts.minute)
    } else {
        let suffix = if parts.hour < 12 { "am" } else { "pm" };
        let hour = match parts.hour % 12 { 0 => 12, h => h };
        format!("{hour}:{:02} {suffix}", parts.minute)
    }
}

/// The browser's Sunday-first English weekday abbreviations.
fn weekday(day: u32) -> &'static str { ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][day as usize] }
/// The browser's English month abbreviations.
fn month(month: u32) -> &'static str { ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][(month - 1) as usize] }

/// Today is a time, the previous six calendar dates add a weekday, older dates add month and day, other years add the year.
pub fn format_when(at: f64, now: f64, offset_ms: f64, locale: &str) -> String {
    format_when_offsets(at, now, offset_ms, offset_ms, locale)
}

/// `format_when` with the actual offsets at both moments, for a timezone whose daylight-saving offset changes.
pub fn format_when_offsets(at: f64, now: f64, at_offset_ms: f64, now_offset_ms: f64, locale: &str) -> String {
    let days = calendar_days(at, now, at_offset_ms, now_offset_ms);
    let time = clock(at, at_offset_ms, locale);
    if days == 0 { return time; }
    let parts = date_parts(at, at_offset_ms);
    if days > 0 && days < 7 { return format!("{} {time}", weekday(parts.weekday)); }
    let date = if parts.year == date_parts(now, now_offset_ms).year {
        format!("{} {}", month(parts.month), parts.day)
    } else {
        format!("{} {}, {}", month(parts.month), parts.day, parts.year)
    };
    format!("{date}, {time}")
}

/// The full local timestamp in the same default `toLocaleString` form used by the web for these supported locales.
pub fn format_full_when(at: f64, offset_ms: f64, locale: &str, with_seconds: bool) -> String {
    let parts = date_parts(at, offset_ms);
    let clock = if locale.to_ascii_lowercase().starts_with("de") {
        format!("{:02}:{:02}:{:02}", parts.hour, parts.minute, parts.second)
    } else {
        let suffix = if parts.hour < 12 { "AM" } else { "PM" };
        let hour = match parts.hour % 12 { 0 => 12, h => h };
        format!("{hour}:{:02}:{:02} {suffix}", parts.minute, parts.second)
    };
    if with_seconds {
        if locale.to_ascii_lowercase().starts_with("de") {
            format!("{}.{}.{}, {}", parts.day, parts.month, parts.year, clock)
        } else {
            format!("{}/{}/{}, {}", parts.month, parts.day, parts.year, clock)
        }
    } else if locale.to_ascii_lowercase().starts_with("de") {
        format!("{}.{}.{}, {}:{:02}", parts.day, parts.month, parts.year, parts.hour, parts.minute)
    } else {
        format!("{}/{}/{}, {}:{:02} {}", parts.month, parts.day, parts.year, parts.hour, parts.minute, if parts.hour < 12 { "AM" } else { "PM" })
    }
}

/// Tenths under ten seconds, using the shared JavaScript-compatible fixed-decimal implementation.
pub fn format_span(ms: f64) -> String { shared_format_span(ms) }

/// The known duration, per-turn generation rate, and time to first model output.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnTiming {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens_per_second: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_token_ms: Option<f64>,
}

/// A turn's own output count and generation time; the session's rate has no place here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnTokens {
    pub output_tokens: f64,
    pub generation_ms: f64,
}

/// Measure only the inputs this turn reports. The first assistant item, including a thought, marks the first token.
pub fn turn_timing(turn: &Turn, tokens: Option<TurnTokens>) -> TurnTiming {
    let mut timing = TurnTiming::default();
    if let (Some(start), Some(end)) = (turn.started_at, turn.ended_at) {
        if end > start { timing.duration_ms = Some(end - start); }
    }
    if let Some(tokens) = tokens {
        if tokens.output_tokens > 0.0 && tokens.generation_ms > 0.0 { timing.tokens_per_second = Some(tokens.output_tokens / (tokens.generation_ms / 1000.0)); }
    }
    if let Some(prompt_at) = turn.prompt.as_ref().and_then(|prompt| prompt.at) {
        let mut first = turn.process.iter().chain(&turn.work_after).filter_map(|item| match item { crate::turns::ChatItem::Assistant(item) => item.at, _ => None }).min_by(|a, b| a.total_cmp(b));
        if let Some(answer_at) = turn.answer.as_ref().and_then(|answer| answer.at) {
            if first.is_none_or(|at| answer_at < at) { first = Some(answer_at); }
        }
        if let Some(first) = first.filter(|first| *first >= prompt_at) { timing.first_token_ms = Some(first - prompt_at); }
    }
    timing
}

/// The answer row's facts joined by a middle dot, or nothing if no input is known.
pub fn timing_label(timing: &TurnTiming) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(ms) = timing.duration_ms { parts.push(format_span(ms)); }
    if let Some(rate) = timing.tokens_per_second { parts.push(format!("{} tok/s", js_round(rate))); }
    if let Some(ms) = timing.first_token_ms { parts.push(format!("first token {}", format_span(ms))); }
    (!parts.is_empty()).then(|| parts.join(" · "))
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::turns::{build_turns, ChatItem, ChatStatus};
    use serde_json::{json, Value};

    // Fixed UTC timestamps; zones are explicit inputs, unlike the JS tests' host-local Date constructor.
    const NOW: f64 = 1_793_116_800_000.0;
    fn item(value: Value) -> ChatItem { serde_json::from_value(value).unwrap() }
    fn user(at: Option<f64>) -> ChatItem { item(json!({"kind": "user", "id": "u", "text": "go", "at": at})) }
    fn assistant(id: &str, text: &str, at: Option<f64>, ended: Option<f64>, thinking: &str) -> ChatItem { item(json!({"kind": "assistant", "id": id, "text": text, "thinking": thinking, "streaming": false, "at": at, "endedAt": ended})) }
    fn turn_of(items: Vec<ChatItem>) -> Turn { build_turns(items, ChatStatus::Idle, None).remove(0) }

    #[test]
    fn today_is_only_a_short_clock() {
        assert_eq!(format_when(1_793_115_660_000.0, NOW, 0.0, "en-US"), "3:41 pm");
        assert_eq!(format_when(1_793_059_500_000.0, NOW, 0.0, "en-US"), "12:05 am");
        assert_eq!(format_when(1_793_115_660_000.0, NOW, 0.0, "de-DE"), "15:41");
        assert_eq!(format_when_offsets(1_793_115_660_000.0, NOW, 0.0, 0.0, "de-DE"), "15:41");
    }

    #[test]
    fn last_week_uses_the_weekday_and_calendar_boundaries() {
        assert_eq!(format_when(1_793_029_260_000.0, NOW, 0.0, "en-US"), "Mon 3:41 pm");
        assert_eq!(format_when(1_792_573_380_000.0, NOW, 0.0, "en-US"), "Wed 9:03 am");
        assert_eq!(format_when(1_793_059_140_000.0, 1_793_059_260_000.0, 0.0, "en-US"), "Mon 11:59 pm");
        assert_eq!(format_when(1_793_178_000_000.0, NOW, 0.0, "en-US"), "Oct 28, 9:00 am");
    }

    #[test]
    fn older_dates_include_the_month_and_other_years_the_year() {
        assert_eq!(format_when(1_792_510_860_000.0, NOW, 0.0, "en-US"), "Oct 20, 3:41 pm");
        assert_eq!(format_when(1_791_819_660_000.0, NOW, 0.0, "en-US"), "Oct 12, 3:41 pm");
        assert_eq!(format_when(1_760_283_660_000.0, NOW, 0.0, "en-US"), "Oct 12, 2025, 3:41 pm");
        assert_eq!(format_full_when(NOW, 0.0, "en-US", true), "10/27/2026, 4:00:00 PM");
    }

    #[test]
    fn offsets_are_per_moment_so_a_zone_change_does_not_hide_a_date_change() {
        // America/New_York: March 8 is a daylight-saving transition. This remains two dates despite no full 24-hour span.
        assert_eq!(format_when_offsets(1_772_951_400_000.0, 1_773_034_200_000.0, -5.0 * 3_600_000.0, -4.0 * 3_600_000.0, "en-US"), "Sun 1:30 am");
        assert_eq!(format_full_when(1_793_116_800_000.0, 5.5 * 3_600_000.0, "en-US", true), "10/27/2026, 9:30:00 PM");
    }

    #[test]
    fn a_span_keeps_tenths_then_uses_duration_words() {
        assert_eq!(format_span(1200.0), "1.2s");
        assert_eq!(format_span(400.0), "0.4s");
        assert_eq!(format_span(24_000.0), "24s");
        assert_eq!(format_span(125_000.0), "2m 5s");
        assert_eq!(format_span(1250.0), "1.3s");
    }

    #[test]
    fn measures_turn_and_first_token_and_labels_them() {
        let timing = turn_timing(&turn_of(vec![user(Some(1000.0)), assistant("a", "done", Some(2200.0), Some(25_000.0), "")]), None);
        assert_eq!(timing, TurnTiming { duration_ms: Some(24_000.0), first_token_ms: Some(1200.0), ..Default::default() });
        assert_eq!(timing_label(&timing).as_deref(), Some("24s · first token 1.2s"));
        let timing = turn_timing(&turn_of(vec![user(Some(1000.0)), assistant("t", "", Some(1500.0), None, "hmm"), assistant("a", "done", Some(9000.0), Some(12_000.0), "")]), None);
        assert_eq!(timing.first_token_ms, Some(500.0));
    }

    #[test]
    fn only_turn_tokens_produce_a_rate() {
        let turn = turn_of(vec![user(Some(1000.0)), assistant("a", "done", Some(2200.0), Some(25_000.0), "")]);
        let rate = turn_timing(&turn, Some(TurnTokens { output_tokens: 1250.0, generation_ms: 24_000.0 }));
        assert!((rate.tokens_per_second.unwrap() - 52.083333333333336).abs() < f64::EPSILON);
        assert_eq!(timing_label(&rate).as_deref(), Some("24s · 52 tok/s · first token 1.2s"));
        assert_eq!(turn_timing(&turn, Some(TurnTokens { output_tokens: 0.0, generation_ms: 24_000.0 })).tokens_per_second, None);
        assert_eq!(turn_timing(&turn, Some(TurnTokens { output_tokens: 100.0, generation_ms: 0.0 })).tokens_per_second, None);
        assert_eq!(turn_timing(&turn, None).tokens_per_second, None);
    }

    #[test]
    fn missing_clocks_are_not_invented() {
        assert_eq!(turn_timing(&turn_of(vec![user(None), assistant("a", "done", None, None, "")]), None), TurnTiming::default());
        assert_eq!(timing_label(&turn_timing(&turn_of(vec![user(None), assistant("a", "done", None, None, "")]), None)), None);
        assert_eq!(turn_timing(&turn_of(vec![user(Some(1000.0)), assistant("a", "done", None, None, "")]), None), TurnTiming::default());
        assert_eq!(turn_timing(&turn_of(vec![user(None), assistant("a", "done", Some(3000.0), Some(8000.0), "")]), None), TurnTiming { duration_ms: Some(5000.0), ..Default::default() });
    }

    #[test]
    fn impossible_or_zero_durations_are_left_out() {
        assert_eq!(turn_timing(&turn_of(vec![user(Some(5000.0)), assistant("a", "done", Some(4000.0), Some(9000.0), "")]), None).first_token_ms, None);
        assert_eq!(turn_timing(&turn_of(vec![user(Some(1000.0)), assistant("a", "done", Some(1000.0), Some(1000.0), "")]), None).duration_ms, None);
    }
}
