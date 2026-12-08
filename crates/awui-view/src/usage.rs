//! Usage across sessions, for drawing: `src/web/usage.ts` ported. Tokens and dollars written short, the cache's share of
//! the input and its plain expiry fact, the context window's capacity mix, the day labels under the chart, and each day's
//! bar split by harness. Pure; the numbers come from the server's report, and the golden cases in `tests/fixtures/view`
//! hold the answers to the web's.

use serde::{Deserialize, Serialize};


/// A slice of the context window (`src/shared/protocol.ts`'s `ContextCategory`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextCategory {
    pub id: String,
    pub label: String,
    pub tokens: f64,
}

/// The context window's measured inputs (`src/shared/protocol.ts`'s `ContextUsage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextUsage {
    #[serde(default)]
    pub tokens: Option<f64>,
    pub window: f64,
    #[serde(default)]
    pub percent: Option<f64>,
    /// What fills the window; estimates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub categories: Option<Vec<ContextCategory>>,
}

/// Every token a call moved, in and out (`src/shared/protocol.ts`'s `UsageTotals`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageTotals {
    #[serde(default)]
    pub input: f64,
    #[serde(default)]
    pub cached_input: f64,
    #[serde(default)]
    pub cache_write: f64,
    #[serde(default)]
    pub output: f64,
    #[serde(default)]
    pub cost: f64,
    #[serde(default)]
    pub calls: f64,
    #[serde(default)]
    pub unpriced: f64,
}

/// Tokens and cost over one day of a report (`UsageReport.byDay`'s row).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageDay {
    pub day: String,
    pub totals: UsageTotals,
    #[serde(default)]
    pub tokens_by_harness: std::collections::HashMap<String, f64>,
}

/// One harness's tokens and cost over a report's range (`UsageReport.byHarness`'s row).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageHarness {
    pub harness_id: String,
    #[serde(default)]
    pub totals: UsageTotals,
    #[serde(default)]
    pub sessions: f64,
}

/// The report a usage panel draws (`src/shared/protocol.ts`'s `UsageReport`), only the fields the drawing reads.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageReport {
    #[serde(default)]
    pub by_day: Vec<UsageDay>,
    pub by_harness: Vec<UsageHarness>,
}

/// The session-wide usage a composer's stats line carries (`src/shared/protocol.ts`'s `SessionUsage`), only the fields
/// the cache-expiry fact reads.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionUsage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_cache_ttl_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_cache_expires_at: Option<f64>,
}

/// A subscription's limits, as a harness reports them (`src/shared/protocol.ts`'s `LimitAccount`); `limit_words.rs` owns
/// the same wire shape and `forecast.rs` reads this one.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitAccount {
    /// Stable while the server runs: `claude`, `omp:openai-codex:0`.
    pub id: String,
    /// The harness that reported it.
    pub source: String,
    pub provider: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    #[serde(default)]
    pub windows: Vec<LimitWindow>,
    /// Requests are refused until a window resets.
    pub limited: bool,
    /// Epoch ms of the report.
    pub at: f64,
}

/// A rate-limit window of a subscription (`src/shared/protocol.ts`'s `LimitWindow`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitWindow {
    /// "5 hours", "7 days", "30 days".
    pub label: String,
    /// Share used, 0–1; null when the source gives only a status.
    #[serde(default)]
    pub used: Option<f64>,
    /// Epoch ms.
    #[serde(default)]
    pub resets_at: Option<f64>,
}

/// The accounts a limits panel lists (`src/shared/protocol.ts`'s `UsageLimits`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageLimitsInput {
    #[serde(default)]
    pub accounts: Vec<LimitAccount>,
    #[serde(default)]
    pub errors: Vec<String>,
}

/// The clock `Date.now()` gives when a caller passes none: the process's wall clock, in milliseconds. Pure modules take
/// `now` as an argument; this default exists only where the TS call does.
pub fn default_now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as f64).unwrap_or(0.0)
}

/// Every token a call moved, in and out (`tokensOf`).
pub fn tokens_of(t: &UsageTotals) -> f64 {
    t.input + t.cached_input + t.cache_write + t.output
}

/// 950, 12.4k, 3.1M, 2.0B (`shortTokens`).
pub fn short_tokens(n: f64) -> String {
    if n >= 1e9 {
        return format!("{}B", crate::words::js_to_fixed(n / 1e9, 1));
    }
    if n >= 1e6 {
        return format!("{}M", crate::words::js_to_fixed(n / 1e6, 1));
    }
    if n >= 1e4 {
        return format!("{}k", crate::words::js_round(n / 1e3));
    }
    if n >= 1e3 {
        return format!("{}k", crate::words::js_to_fixed(n / 1e3, 1));
    }
    crate::words::js_round(n).to_string()
}

/// $0.42, $12.30, $1,204; under a cent, "<$0.01"; nothing priced, "—" (`dollars`).
pub fn dollars(cost: f64, priced: bool) -> String {
    if !priced {
        return "—".into();
    }
    if cost > 0.0 && cost < 0.01 {
        return "<$0.01".into();
    }
    // `toLocaleString("en-US")` on a whole number: thousands groups of three, no decimals, the leading group unpadded.
    if cost >= 1000.0 {
        // `toLocaleString("en-US")` on a whole number: thousands groups of three, the leading one unpadded.
        let whole = crate::words::js_round(cost) as i64;
        let mut groups: Vec<String> = Vec::new();
        let mut rest = whole;
        while rest > 0 {
            groups.push(format!("{:03}", rest % 1000));
            rest /= 1000;
        }
        groups.reverse();
        return format!("${}", groups.join(",").trim_start_matches('0'));
    }
    format!("${}", crate::words::js_to_fixed(cost, 2))
}

/// How much of the input the provider served from its cache, 0 to 1 (null with no input) (`cacheShare`).
pub fn cache_share(t: &UsageTotals) -> Option<f64> {
    let all = t.input + t.cached_input;
    (all > 0.0).then(|| t.cached_input / all)
}

/// The cached prefix's one plain fact, from what the harness reported: "Expires in 22m" while the provider still serves
/// it, the lifetime it reported ("5m after a request") when only the window is known, and "No live expiry" otherwise —
/// never an expiry guessed from the clock (`cacheExpiry`).
pub fn cache_expiry(usage: &SessionUsage, now: f64) -> String {
    if let Some(at) = usage.prompt_cache_expires_at {
        if at.is_finite() {
            return if at > now { format!("Expires {}", crate::limit_words::resets_in(Some(at), now).unwrap_or_default()) } else { "No live expiry".into() };
        }
    }
    if let Some(ttl) = usage.prompt_cache_ttl_ms {
        if ttl.is_finite() && ttl > 0.0 {
            return format!("{} after a request", crate::fold::span(ttl));
        }
    }
    "No live expiry".into()
}

/// One slice of the window's capacity, as the mix draws it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapacityPart {
    pub id: String,
    pub label: String,
    pub tokens: f64,
    /// Share of the window, 0–100.
    pub share: f64,
}

/// The window split into filled, free, and the reported categories (`CapacityMix`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapacityMix {
    /// The harness's used figure: its token count, else worked back from its percentage, else the categories' sum.
    pub filled_tokens: f64,
    pub filled_share: f64,
    pub free_tokens: Option<f64>,
    pub free_share: f64,
    /// What the reported categories add up to — an estimate that may cover less (or more) than the harness's own figure.
    pub reported_tokens: f64,
    pub reported_share: f64,
    pub categories: Vec<CapacityPart>,
}

fn clamp_share(n: f64) -> f64 {
    n.max(0.0).min(100.0)
}

/// A slice's width in the bar, in tenths of a percent. Smaller changes are less than a pixel of a 320px bar, and a meter
/// that keeps restyling itself for them is work nobody can see (`visibleShare`).
pub fn visible_share(share: f64) -> f64 {
    crate::words::js_round(share * 10.0) / 10.0
}

/// The window split into filled, free, and the reported categories, from the measured inputs alone. The categories are a
/// per-window snapshot: their sum can sit below the harness's own used figure (parts it does not name) — both figures
/// are kept, never averaged into one, and neither is the session's cumulative token total, which counts every turn over
/// again (`capacityMix`).
pub fn capacity_mix(context: &ContextUsage) -> CapacityMix {
    let categories: Vec<ContextCategory> = context.categories.clone().unwrap_or_default().into_iter().filter(|x| x.tokens > 0.0).collect();
    let reported: f64 = categories.iter().map(|x| x.tokens).sum();
    let window = if context.window > 0.0 { context.window } else { 0.0 };
    let filled_tokens = match context.tokens {
        Some(tokens) => tokens,
        None => match context.percent {
            Some(percent) => (percent / 100.0) * window,
            None => reported,
        },
    };
    let filled_share = if window > 0.0 { clamp_share((filled_tokens / window) * 100.0) } else { 0.0 };
    CapacityMix {
        filled_tokens,
        filled_share,
        free_tokens: (window > 0.0).then(|| (window - filled_tokens).max(0.0)),
        free_share: 100.0 - filled_share,
        reported_tokens: reported,
        reported_share: if window > 0.0 { clamp_share((reported / window) * 100.0) } else { 0.0 },
        categories: categories
            .iter()
            .map(|x| CapacityPart { id: x.id.clone(), label: x.label.clone(), tokens: x.tokens, share: if window > 0.0 { clamp_share((x.tokens / window) * 100.0) } else { 0.0 } })
            .collect(),
    }
}

/// The days labelled under the chart ("Oct 14"): the last, each month's first, then every `every`th, each kept only where
/// it is far enough from the ones before it (most of `every` days), so two labels never run into each other
/// (`dayLabels`).
pub fn day_labels(days: &[String], every: f64) -> Vec<Option<String>> {
    let gap = crate::words::js_round(every * 0.7).max(1.0);
    let mut out: Vec<Option<String>> = days.iter().map(|_| None).collect();
    let mut taken: Vec<f64> = Vec::new();
    let put = |i: usize, out: &mut Vec<Option<String>>, taken: &mut Vec<f64>| {
        if out[i].is_some() || taken.iter().any(|j| (i as f64 - j).abs() < gap) {
            return;
        }
        taken.push(i as f64);
        out[i] = Some(day_label(&days[i]));
    };
    if !days.is_empty() {
        put(days.len() - 1, &mut out, &mut taken);
    }
    for (i, d) in days.iter().enumerate() {
        if d.ends_with("-01") {
            put(i, &mut out, &mut taken);
        }
    }
    let every = every.max(1.0) as usize;
    let mut i = 0;
    while i < days.len() {
        put(i, &mut out, &mut taken);
        i += every;
    }
    out
}

/// "Oct 14" for a "YYYY-MM-DD" day: Howard Hinnant's days-to-civil, and the same month names toLocaleDateString gives.
fn day_label(day: &str) -> String {
    let d = iso_day_parts(day);
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let month = MONTHS.get((m_index(d.1) - 1) as usize).copied().unwrap_or("");
    format!("{month} {}", d.2)
}

/// A "YYYY-MM-DD" day's month and day as numbers, taken from the string itself.
fn iso_day_parts(day: &str) -> (i64, i64, i64) {
    let mut it = day.split('-');
    let year = it.next().and_then(|s| s.parse::<i64>().ok()).unwrap_or(1970);
    let month = it.next().and_then(|s| s.parse::<i64>().ok()).unwrap_or(1);
    let mday = it.next().and_then(|s| s.parse::<i64>().ok()).unwrap_or(1);
    (year, month, mday)
}

/// A month's 1-based index as the label needs it: the callers pass the days the report holds, which are 1–12.
fn m_index(m: i64) -> i64 {
    m.clamp(1, 12)
}

/// Each day's bar as segments by harness (in the report's harness order), heights as shares of the tallest day
/// (`dayBars`).
pub fn day_bars(report: &UsageReport) -> Vec<DayBar> {
    let order: Vec<&str> = report.by_harness.iter().map(|h| h.harness_id.as_str()).collect();
    let tallest = report.by_day.iter().map(|d| tokens_of(&d.totals)).fold(0.0f64, |a, b| a.max(b));
    report
        .by_day
        .iter()
        .map(|d| {
            let total = tokens_of(&d.totals);
            let segments: Vec<DayBarSegment> = order
                .iter()
                .filter(|h| d.tokens_by_harness.get(**h).copied().unwrap_or(0.0) > 0.0)
                .map(|h| {
                    let tokens = d.tokens_by_harness.get(*h).copied().unwrap_or(0.0);
                    DayBarSegment { harness_id: (*h).to_string(), share: if tallest > 0.0 { tokens / tallest } else { 0.0 }, tokens }
                })
                .collect();
            DayBar { day: d.day.clone(), total, segments }
        })
        .collect()
}

/// One day's bar (`dayBars`' row).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DayBar {
    pub day: String,
    pub total: f64,
    pub segments: Vec<DayBarSegment>,
}

/// One harness's segment of a day's bar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DayBarSegment {
    pub harness_id: String,
    pub share: f64,
    pub tokens: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_tokens_and_dollars_short() {
        assert_eq!(short_tokens(950.0), "950");
        assert_eq!(short_tokens(1240.0), "1.2k");
        assert_eq!(short_tokens(12_400.0), "12k");
        assert_eq!(short_tokens(3_100_000.0), "3.1M");
        assert_eq!(short_tokens(2e9), "2.0B");
        assert_eq!(dollars(0.42, true), "$0.42");
        assert_eq!(dollars(0.004, true), "<$0.01");
        assert_eq!(dollars(1204.4, true), "$1,204");
        assert_eq!(dollars(0.0, true), "$0.00");
        assert_eq!(dollars(5.0, false), "—");
    }

    #[test]
    fn gives_the_cache_share_of_the_input() {
        assert_eq!(cache_share(&UsageTotals { input: 25.0, cached_input: 75.0, ..Default::default() }), Some(0.75));
        assert_eq!(cache_share(&UsageTotals::default()), None);
    }

    #[test]
    fn labels_the_last_day_each_months_first_and_every_few_days() {
        let days: Vec<String> = ["2026-09-29", "2026-09-30", "2026-10-01", "2026-10-02", "2026-10-03"].iter().map(|s| s.to_string()).collect();
        assert_eq!(day_labels(&days, 3.0), vec![Some("Sep 29".into()), None, Some("Oct 1".into()), None, Some("Oct 3".into())]);
        let days: Vec<String> = ["2026-10-01", "2026-10-02", "2026-10-03"].iter().map(|s| s.to_string()).collect();
        assert_eq!(day_labels(&days, 1.0), vec![Some("Oct 1".into()), Some("Oct 2".into()), Some("Oct 3".into())]);
        // 90 days from Jul 19: the 15-day steps that fall next to a month's first (Aug 3, Sep 2, Oct 2) give way to it.
        // Jul 19 2026 UTC is 1_784_419_200_000.
        let days: Vec<String> = (0..89).map(|i| day_string(1_784_419_200_000.0 + i as f64 * 86_400_000.0)).collect();
        assert_eq!(
            day_labels(&days, 15.0).into_iter().flatten().collect::<Vec<_>>(),
            vec!["Jul 19", "Aug 1", "Aug 18", "Sep 1", "Sep 17", "Oct 1", "Oct 15"]
        );
    }

    /// A "YYYY-MM-DD" day for an epoch-ms time (UTC), for the tests.
    fn day_string(ms: f64) -> String {
        let days = (ms / 86_400_000.0).floor() as i64 + 719_468;
        let era = days.div_euclid(146_097);
        let doe = days - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = yoe + era * 400 + i64::from(m <= 2);
        format!("{y:04}-{m:02}-{d:02}")
    }

    #[test]
    fn splits_each_days_bar_by_harness_scaled_to_the_tallest_day() {
        let report = UsageReport {
            by_day: vec![
                UsageDay { day: "a".into(), totals: UsageTotals { input: 100.0, ..Default::default() }, tokens_by_harness: [("pi".to_string(), 100.0)].into_iter().collect() },
                UsageDay {
                    day: "b".into(),
                    totals: UsageTotals { input: 400.0, ..Default::default() },
                    tokens_by_harness: [("claude".to_string(), 300.0), ("pi".to_string(), 100.0)].into_iter().collect(),
                },
                UsageDay { day: "c".into(), totals: UsageTotals::default(), tokens_by_harness: Default::default() },
            ],
            by_harness: vec![UsageHarness { harness_id: "pi".into(), totals: UsageTotals::default(), sessions: 0.0 }, UsageHarness { harness_id: "claude".into(), totals: UsageTotals::default(), sessions: 0.0 }],
        };
        assert_eq!(
            day_bars(&report),
            vec![
                DayBar { day: "a".into(), total: 100.0, segments: vec![DayBarSegment { harness_id: "pi".into(), share: 0.25, tokens: 100.0 }] },
                DayBar {
                    day: "b".into(),
                    total: 400.0,
                    segments: vec![DayBarSegment { harness_id: "pi".into(), share: 0.25, tokens: 100.0 }, DayBarSegment { harness_id: "claude".into(), share: 0.75, tokens: 300.0 }],
                },
                DayBar { day: "c".into(), total: 0.0, segments: vec![] },
            ]
        );
    }
}
