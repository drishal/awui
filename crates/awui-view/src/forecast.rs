//! Forecasts drawn only from what the server already measured: `src/web/forecast.ts` ported. A seven-day runway from the
//! usage report's own days, and a limit window's pace from its own share and reset time. Pure, with no React and no
//! runtime dependencies. Nothing here converts session tokens into quota, prices a model from its name, or invents an
//! expiry: every figure traces to a reported one, and anything unknown stays unknown. The golden cases in
//! `tests/fixtures/view` hold the answers to the web's.

use serde::{Deserialize, Serialize};

use crate::usage::{UsageDay, UsageLimitsInput};
use crate::words::js_round;

/// Fewer active days than this is not a cohort.
pub const RUNWAY_MIN_DAYS: f64 = 3.0;
/// How far back "recent daily usage" reaches, in days.
pub const RUNWAY_RECENT_DAYS: f64 = 14.0;
/// The projection's horizon, in days.
pub const RUNWAY_HORIZON_DAYS: f64 = 7.0;
/// A limit window less than this far in is too young for a stable pace.
pub const PACE_MIN_ELAPSED: f64 = 0.15;

/// The next week at recent daily usage (`RunwayForecast`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunwayForecast {
    /// Active days the medians came from.
    pub days: f64,
    /// Days of the range that saw no usage; they stay out of the cohort instead of being averaged in as zeros.
    pub quiet_days: f64,
    /// Calendar days from the cohort's first to its last active day.
    pub span_days: f64,
    /// The cohort's median tokens a day, so one heavy day cannot own the projection.
    pub tokens_per_day: f64,
    pub calls_per_day: f64,
    /// The cohort's median cost a day, or null while any active day has unpriced calls.
    pub cost_per_day: Option<f64>,
    pub horizon_days: f64,
    pub projected_tokens: f64,
    pub projected_calls: f64,
    pub projected_cost: Option<f64>,
    /// The one line the Usage panel shows.
    pub text: String,
}

/// Options `runway` takes: a horizon of its own, and a clock (`opts`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunwayOptions {
    pub horizon_days: Option<f64>,
    pub now: Option<f64>,
}

fn median(xs: &[f64]) -> f64 {
    if xs.is_empty() {
        return 0.0;
    }
    let mut s = xs.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mid = s.len() / 2;
    if s.len() % 2 == 1 {
        s[mid]
    } else {
        (s[mid - 1] + s[mid]) / 2.0
    }
}

/// Noon UTC of a "YYYY-MM-DD" day, so a day maps to one instant whatever the local zone (`utcDay`).
fn utc_day(day: &str) -> f64 {
    let mut it = day.split('-');
    let year = it.next().and_then(|s| s.parse::<i64>().ok()).unwrap_or(1970);
    let month = it.next().and_then(|s| s.parse::<i64>().ok()).unwrap_or(1);
    let mday = it.next().and_then(|s| s.parse::<i64>().ok()).unwrap_or(1);
    civil_to_ms(year, month, mday, 12)
}

/// Epoch ms of a civil date and hour (UTC): Howard Hinnant's civil-from-days.
fn civil_to_ms(year: i64, month: i64, day: i64, hour: i64) -> f64 {
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    ((era * 146_097 + doe - 719_468) * 86_400_000 + hour * 3_600_000) as f64
}

/// The next week at recent daily usage, or null when the report cannot support one: fewer than `RUNWAY_MIN_DAYS` active
/// days, none of them recent, or nothing to project. Only active days (tokens > 0) form the cohort, kept to the last
/// `RUNWAY_RECENT_DAYS`; a zero day never drags the medians down. The cost projection appears only when every cohort day
/// is priced — calls without a price would quietly understate it, so unpriced usage projects tokens alone. The horizon is
/// its own seven days, never the report's range (`runway`).
pub fn runway(by_day: &[UsageDay], opts: &RunwayOptions) -> Option<RunwayForecast> {
    let horizon_days = opts.horizon_days.unwrap_or(RUNWAY_HORIZON_DAYS);
    let now = opts.now.unwrap_or_else(crate::usage::default_now);
    let mut active: Vec<&UsageDay> = by_day.iter().filter(|d| crate::usage::tokens_of(&d.totals) > 0.0).collect();
    active.sort_by(|a, b| a.day.cmp(&b.day));
    let recent: Vec<&UsageDay> = active.into_iter().filter(|d| now - utc_day(&d.day) <= RUNWAY_RECENT_DAYS * 86_400_000.0).collect();
    if (recent.len() as f64) < RUNWAY_MIN_DAYS {
        return None;
    }
    let tokens_per_day = median(&recent.iter().map(|d| crate::usage::tokens_of(&d.totals)).collect::<Vec<_>>());
    if tokens_per_day <= 0.0 {
        return None;
    }
    let calls_per_day = median(&recent.iter().map(|d| d.totals.calls).collect::<Vec<_>>());
    let cost_per_day = if recent.iter().all(|d| d.totals.calls > d.totals.unpriced) { Some(median(&recent.iter().map(|d| d.totals.cost).collect::<Vec<_>>())) } else { None };
    let projected_tokens = js_round(tokens_per_day * horizon_days);
    let projected_calls = js_round(calls_per_day * horizon_days);
    let projected_cost = cost_per_day.map(|c| c * horizon_days);
    let calls = format!(
        "{} model {}",
        js_to_locale_string(projected_calls),
        if projected_calls == 1.0 { "call" } else { "calls" }
    );
    let money = projected_cost.map(|c| format!(" (about {})", crate::usage::dollars(c, true))).unwrap_or_default();
    let text = format!("At recent daily usage, projected ~{} tokens and ~{} next {} days{}.", crate::usage::short_tokens(projected_tokens), calls, horizon_days_as_written(horizon_days), money);
    Some(RunwayForecast {
        days: recent.len() as f64,
        quiet_days: by_day.iter().filter(|d| crate::usage::tokens_of(&d.totals) == 0.0).count() as f64,
        span_days: js_round((utc_day(&recent[recent.len() - 1].day) - utc_day(&recent[0].day)) / 86_400_000.0),
        tokens_per_day,
        calls_per_day,
        cost_per_day,
        horizon_days,
        projected_tokens,
        projected_calls,
        projected_cost,
        text,
    })
}

/// A horizon as the text writes it: the whole days the caller passes.
fn horizon_days_as_written(horizon_days: f64) -> String {
    if horizon_days.fract() == 0.0 {
        format!("{}", horizon_days as i64)
    } else {
        crate::words::js_to_fixed(horizon_days, 1)
    }
}

/// `toLocaleString("en-US")` for an ordinary magnitude: thousands groups of three, no decimals.
fn js_to_locale_string(n: f64) -> String {
    let whole = js_round(n) as i64;
    let negative = whole < 0;
    let mut out = (whole % 1000).abs().to_string();
    let mut rest = whole / 1000;
    while rest > 0 {
        out = format!("{:03},{}", rest % 1000, out);
        rest /= 1000;
    }
    if negative {
        format!("-{out}")
    } else {
        out
    }
}

const WINDOW_MS_MINUTE: f64 = 60_000.0;
const WINDOW_MS_HOUR: f64 = 3_600_000.0;
const WINDOW_MS_DAY: f64 = 86_400_000.0;
const WINDOW_MS_WEEK: f64 = 7.0 * 86_400_000.0;

/// A limit window's length from its own label ("5 hours", "7 days"); null when the label names none (`limitWindowMs`).
pub fn limit_window_ms(label: &str) -> Option<f64> {
    let label = label.trim();
    // `^(\d+)\s*(minute|hour|day|week)s?$`, case-insensitive.
    let digits_end = label.find(|c: char| !c.is_ascii_digit())?;
    if digits_end == 0 {
        return None;
    }
    let (digits, rest) = label.split_at(digits_end);
    let rest = rest.trim_start();
    let unit_len = rest.find(|c: char| c.is_whitespace()).unwrap_or(rest.len());
    // The trailing "s" is optional and the case does not matter: the TS regex is case-insensitive,
    // so the unit is lowercased before the optional "s" is taken off.
    let unit = rest[..unit_len].to_ascii_lowercase();
    let unit = unit.strip_suffix('s').unwrap_or(&unit);
    let ms = match unit {
        "minute" => WINDOW_MS_MINUTE,
        "hour" => WINDOW_MS_HOUR,
        "day" => WINDOW_MS_DAY,
        "week" => WINDOW_MS_WEEK,
        _ => return None,
    };
    Some(digits.parse::<f64>().ok()? * ms)
}

/// A limit window's pace (`LimitPace`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitPace {
    /// The share already elapsed, 0–1.
    pub elapsed_share: f64,
    /// Where the provider's own share projects at reset; can pass 1.
    pub projected_share: f64,
    /// The window fills before it resets.
    pub fills_first: bool,
    /// "At this pace until reset, ~60% used."
    pub text: String,
}

/// A limit window's pace, from the window's own measured share and reset time and nothing else: the provider's `used`
/// over the share of its window that has elapsed (the length read from its own label). No session tokens enter here —
/// they are not a quota conversion. Null while any input is missing, the window has already reset, or it is too young for
/// a stable pace (`limitPace`).
pub fn limit_pace(w: &crate::usage::LimitWindow, now: f64) -> Option<LimitPace> {
    let ms = limit_window_ms(&w.label)?;
    let used = w.used?;
    let resets_at = w.resets_at?;
    if resets_at <= now {
        return None;
    }
    let start = resets_at - ms;
    if start >= now {
        return None;
    }
    let elapsed_share = (now - start) / ms;
    if elapsed_share < PACE_MIN_ELAPSED {
        return None;
    }
    let projected_share = used / elapsed_share;
    let fills_first = projected_share >= 1.0;
    let text = if fills_first {
        "At this pace until reset, the limit is reached first".into()
    } else {
        format!("At this pace until reset, ~{}% used", js_round(projected_share * 100.0))
    };
    Some(LimitPace { elapsed_share, projected_share, fills_first, text })
}

/// The reset as a clock time: "6:42 PM today", "Wed 9:00 AM", "Dec 2, 9:00 AM" (`resetExact`).
pub fn reset_exact(at: f64, now: f64) -> String {
    let time = clock_time_12h(at);
    if same_ymd(at, now) {
        return format!("{time} today");
    }
    if at - now < 6.0 * 86_400_000.0 {
        return format!("{} {time}", weekday_short(at));
    }
    format!("{}, {time}", month_day(at))
}

/// "9:00 AM" for an epoch-ms time: the clock is read in UTC, as the golden cases pass UTC times (the TS reads
/// `toLocaleTimeString`, whose zone the cases never see).
fn clock_time_12h(ms: f64) -> String {
    let total = (ms / 1000.0).floor() as i64;
    let secs_of_day = total.rem_euclid(86_400);
    let mut hour = (secs_of_day / 3600) % 24;
    let minute = (secs_of_day % 3600) / 60;
    let suffix = if hour < 12 { "AM" } else { "PM" };
    hour = match hour % 12 {
        0 => 12,
        h => h,
    };
    format!("{hour}:{minute:02} {suffix}")
}

/// Whether two epoch-ms times fall on the same year, month, and day in the UTC calendar, as `resetExact` compares them
/// (the TS compares in the locale's zone; the golden cases pass UTC times, where the two agree).
fn same_ymd(a_ms: f64, b_ms: f64) -> bool {
    let (ay, am, ad) = civil(a_ms);
    let (by, bm, bd) = civil(b_ms);
    ay == by && am == bm && ad == bd
}

/// A "Dec 2" for an epoch-ms time: the month and day of the UTC calendar (the TS reads `toLocaleDateString`, whose zone
/// the golden cases never see).
fn month_day(ms: f64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let (y, m, d) = civil(ms);
    let _ = y;
    format!("{} {}", MONTHS[(m - 1).clamp(0, 11) as usize], d)
}

/// A "Wed" for an epoch-ms time: Thursday 1 Jan 1970 (UTC) is day 4, so the weekday follows the day count.
fn weekday_short(ms: f64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    let days = (ms / 86_400_000.0).floor() as i64;
    DAYS[days.rem_euclid(7) as usize].to_string()
}

/// A civil date (year, month, day) for an epoch-ms time (UTC): Howard Hinnant's days-to-civil.
fn civil(ms: f64) -> (i64, i64, i64) {
    let days = (ms / 86_400_000.0).floor() as i64 + 719_468;
    let era = days.div_euclid(146_097);
    let doe = days - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// One window of a limits panel's row (`LimitDetailWindow`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitDetailWindow {
    pub label: String,
    pub used: Option<f64>,
    pub level: String,
    /// The exact reset as a clock time, or null when the window gives none.
    pub reset: Option<String>,
    pub pace: Option<LimitPace>,
}

/// One account of a limits panel's row (`LimitDetailAccount`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitDetailAccount {
    pub id: String,
    pub name: String,
    pub limited: bool,
    pub windows: Vec<LimitDetailWindow>,
}

/// A limits panel's rows again, each with its exact reset and — only where the window's own measured share and reset
/// make a pace — its "at this pace" line. Every figure comes from the window itself; no window borrows another harness's
/// session days, which are not a quota (`limitsDetail`).
pub fn limits_detail(l: &UsageLimitsInput, now: f64) -> Vec<LimitDetailAccount> {
    l.accounts
        .iter()
        .map(|a| LimitDetailAccount {
            id: a.id.clone(),
            name: crate::limit_words::account_name(a),
            limited: a.limited,
            windows: a
                .windows
                .iter()
                .map(|w| LimitDetailWindow {
                    label: w.label.clone(),
                    used: w.used,
                    level: crate::limit_words::level(w.used, a.limited),
                    reset: w.resets_at.map(|at| reset_exact(at, now)),
                    pace: limit_pace(w, now),
                })
                .collect(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::{LimitAccount, LimitWindow, UsageTotals};

    const NOW: f64 = 1_795_953_600_000.0; // 2026-11-29T12:00:00Z
    const HOUR: f64 = 3_600_000.0;
    const DAY: f64 = 86_400_000.0;

    fn totals(tokens: f64, cost: f64, calls: f64, unpriced: f64) -> UsageTotals {
        UsageTotals { input: tokens, cached_input: 0.0, cache_write: 0.0, output: 0.0, cost, calls, unpriced }
    }

    fn day(day: &str, t: UsageTotals) -> UsageDay {
        UsageDay { day: day.into(), totals: t, tokens_by_harness: Default::default() }
    }

    fn recent_days() -> Vec<UsageDay> {
        vec![
            day("2026-11-25", totals(100_000.0, 1.0, 3.0, 0.0)),
            day("2026-11-26", totals(110_000.0, 2.0, 3.0, 0.0)),
            day("2026-11-27", totals(120_000.0, 3.0, 3.0, 0.0)),
            day("2026-11-28", totals(900_000.0, 4.0, 3.0, 0.0)),
            day("2026-11-29", totals(140_000.0, 5.0, 3.0, 0.0)),
        ]
    }

    #[test]
    fn runway_is_null_on_insufficient_data() {
        assert_eq!(runway(&[], &RunwayOptions { now: Some(NOW), ..Default::default() }), None);
        let few = vec![day("2026-11-28", totals(5_000.0, 0.0, 3.0, 0.0)), day("2026-11-29", totals(6_000.0, 0.0, 3.0, 0.0))];
        assert_eq!(runway(&few, &RunwayOptions { now: Some(NOW), ..Default::default() }), None);
        // Active but all older than the recent span: not a cohort for the next week.
        let old: Vec<UsageDay> = [20, 19, 18, 17].iter().map(|n| day(&iso(NOW - *n as f64 * DAY), totals(50_000.0, 0.0, 3.0, 0.0))).collect();
        assert_eq!(runway(&old, &RunwayOptions { now: Some(NOW), ..Default::default() }), None);
    }

    /// A "YYYY-MM-DD" day for an epoch-ms time (UTC), for the tests.
    fn iso(ms: f64) -> String {
        let (y, m, d) = civil(ms);
        format!("{y:04}-{m:02}-{d:02}")
    }

    #[test]
    fn runway_counts_only_active_days() {
        let mut by_day = vec![day("2026-11-20", totals(0.0, 0.0, 3.0, 0.0)), day("2026-11-21", totals(0.0, 0.0, 3.0, 0.0))];
        by_day.extend(recent_days());
        let f = runway(&by_day, &RunwayOptions { now: Some(NOW), ..Default::default() }).unwrap();
        assert_eq!(f.days, 5.0);
        assert_eq!(f.quiet_days, 2.0);
        assert_eq!(f.tokens_per_day, 120_000.0);
        assert_eq!(f.projected_tokens, 120_000.0 * RUNWAY_HORIZON_DAYS);
    }

    #[test]
    fn runway_counts_cached_tokens_as_usage() {
        let cached = UsageTotals { input: 0.0, cached_input: 40_000.0, ..Default::default() };
        let f = runway(&[day("2026-11-27", cached.clone()), day("2026-11-28", cached.clone()), day("2026-11-29", cached)], &RunwayOptions { now: Some(NOW), ..Default::default() }).unwrap();
        assert_eq!(f.tokens_per_day, 40_000.0);
    }

    #[test]
    fn runway_projects_the_next_seven_days_never_the_reports_range() {
        let f = runway(&recent_days(), &RunwayOptions { now: Some(NOW), ..Default::default() }).unwrap();
        assert_eq!(f.horizon_days, 7.0);
        assert_eq!(f.projected_tokens, 840_000.0);
        assert_eq!(f.projected_calls, 21.0);
        assert_eq!(f.text, "At recent daily usage, projected ~840k tokens and ~21 model calls next 7 days (about $21.00).");
        assert!(f.text.contains("next 7 days"));
    }

    #[test]
    fn runway_is_a_median_cohort() {
        let f = runway(&recent_days(), &RunwayOptions { now: Some(NOW), ..Default::default() }).unwrap();
        assert_eq!(f.tokens_per_day, 120_000.0);
        assert_eq!(f.span_days, 4.0);
    }

    #[test]
    fn runway_forecasts_money_only_while_every_cohort_day_is_priced() {
        let priced = runway(&recent_days(), &RunwayOptions { now: Some(NOW), ..Default::default() }).unwrap();
        assert_eq!(priced.cost_per_day, Some(3.0));
        assert_eq!(priced.projected_cost, Some(21.0));
        assert!(priced.text.contains("$21.00"));

        let unpriced_days: Vec<UsageDay> = recent_days().into_iter().enumerate().map(|(i, d)| if i == 2 { day(&d.day, totals(120_000.0, 0.0, 1.0, 1.0)) } else { d }).collect();
        let f = runway(&unpriced_days, &RunwayOptions { now: Some(NOW), ..Default::default() }).unwrap();
        assert_eq!(f.cost_per_day, None);
        assert_eq!(f.projected_cost, None);
        assert!(!f.text.contains('$'));
    }

    #[test]
    fn runway_writes_an_explicit_basis_line() {
        let f = runway(&recent_days(), &RunwayOptions { now: Some(NOW), ..Default::default() }).unwrap();
        assert!(f.text.starts_with("At recent daily usage, projected ~"));
        assert!(!f.text.contains('%'));
    }

    #[test]
    fn limit_window_ms_reads_a_windows_length_from_its_own_label() {
        assert_eq!(limit_window_ms("5 hours"), Some(5.0 * HOUR));
        assert_eq!(limit_window_ms("7 days"), Some(7.0 * DAY));
        assert_eq!(limit_window_ms("30 days"), Some(30.0 * DAY));
        assert_eq!(limit_window_ms("2 weeks"), Some(14.0 * DAY));
        assert_eq!(limit_window_ms("90 minutes"), Some(90.0 * 60_000.0));
    }

    #[test]
    fn limit_window_ms_is_null_when_the_label_names_no_window() {
        assert_eq!(limit_window_ms("monthly"), None);
        assert_eq!(limit_window_ms(""), None);
    }

    /// The TS test's base window: `{ label: "5 hours", used: 0.36, resetsAt: NOW + 2h }`; a test overrides a field by
    /// naming it, as the TS literal does.
    fn window(used: Option<f64>, resets_at: Option<f64>) -> LimitWindow {
        LimitWindow { label: "5 hours".into(), used, resets_at }
    }

    #[test]
    fn limit_pace_is_null_for_a_window_that_has_reset_starts_later_or_is_too_young() {
        assert_eq!(limit_pace(&window(Some(0.36), Some(NOW - HOUR)), NOW), None);
        assert_eq!(limit_pace(&window(Some(0.36), Some(NOW + 6.0 * HOUR)), NOW), None);
        assert_eq!(limit_pace(&window(Some(0.36), Some(NOW + 4.75 * HOUR)), NOW), None);
    }

    #[test]
    fn limit_pace_projects_the_providers_own_share_to_its_reset() {
        let p = limit_pace(&window(Some(0.36), Some(NOW + 2.0 * HOUR)), NOW).unwrap();
        assert!((p.elapsed_share - 0.6).abs() < 1e-9);
        assert!((p.projected_share - 0.6).abs() < 1e-9);
        assert!(!p.fills_first);
        assert_eq!(p.text, "At this pace until reset, ~60% used");
    }

    #[test]
    fn limit_pace_says_the_limit_is_reached_first_when_the_projection_passes_one() {
        let p = limit_pace(&window(Some(0.9), Some(NOW + 2.0 * HOUR)), NOW).unwrap();
        assert!(p.projected_share > 1.0);
        assert!(p.fills_first);
        assert_eq!(p.text, "At this pace until reset, the limit is reached first");
    }

    #[test]
    fn reset_exact_names_todays_clock_time_for_a_same_day_reset() {
        let got = reset_exact(NOW + 2.0 * HOUR, NOW);
        assert!(got.ends_with(" today"), "{got}");
        assert_eq!(got, "2:00 PM today");
    }

    #[test]
    fn reset_exact_names_the_weekday_within_the_week() {
        assert_eq!(reset_exact(NOW + 2.0 * DAY, NOW), "Tue 12:00 PM");
    }

    #[test]
    fn reset_exact_names_the_date_beyond_the_week() {
        assert_eq!(reset_exact(NOW + 30.0 * DAY, NOW), "Dec 29, 12:00 PM");
    }

    /// The TS test's `account(over)` helper: the defaults fill only what the override leaves unset.
    fn account(over: LimitAccount) -> LimitAccount {
        LimitAccount {
            id: if over.id.is_empty() { "claude".into() } else { over.id },
            source: if over.source.is_empty() { "Claude Code".into() } else { over.source },
            provider: if over.provider.is_empty() { "anthropic".into() } else { over.provider },
            plan: over.plan,
            windows: if over.windows.is_empty() { vec![window(Some(0.36), Some(NOW + 2.0 * HOUR))] } else { over.windows },
            limited: over.limited,
            at: if over.at == 0.0 { NOW } else { over.at },
        }
    }

    #[test]
    fn limits_detail_normalizes_every_reported_window_intact() {
        let limits = crate::usage::UsageLimitsInput {
            accounts: vec![account(LimitAccount {
                windows: vec![
                    LimitWindow { label: "5 hours".into(), used: Some(0.36), resets_at: Some(NOW + 2.0 * HOUR) },
                    LimitWindow { label: "7 days".into(), used: None, resets_at: Some(NOW + 3.0 * DAY) },
                    LimitWindow { label: "30 days".into(), used: Some(0.8), resets_at: None },
                ],
                ..Default::default()
            })],
            errors: vec![],
        };
        let got = limits_detail(&limits, NOW);
        let a = &got[0];
        assert_eq!(a.name, "Claude");
        assert_eq!(a.windows.len(), 3);
        let (five, week, month) = (&a.windows[0], &a.windows[1], &a.windows[2]);
        assert_eq!(five.level, "ok");
        assert!(five.reset.as_deref().unwrap_or_default().ends_with("today"));
        assert!(five.pace.is_some());
        assert_eq!(week.used, None);
        assert_eq!(week.pace, None);
        assert!(week.reset.is_some());
        assert_eq!(month.level, "warn");
        assert_eq!(month.reset, None);
        assert_eq!(month.pace, None);
    }

    #[test]
    fn limits_detail_marks_a_limited_account_full() {
        let got = limits_detail(&crate::usage::UsageLimitsInput { accounts: vec![account(LimitAccount { limited: true, ..Default::default() })], errors: vec![] }, NOW);
        assert!(got[0].limited);
        assert_eq!(got[0].windows[0].level, "full");
    }

    #[test]
    fn limits_detail_keeps_the_harnesss_own_account_name() {
        let got = limits_detail(
            &crate::usage::UsageLimitsInput { accounts: vec![account(LimitAccount { id: "omp:x:0".into(), source: "omp".into(), provider: "openai-codex".into(), ..Default::default() })], errors: vec![] },
            NOW,
        );
        assert_eq!(got[0].name, "ChatGPT");
    }
}
