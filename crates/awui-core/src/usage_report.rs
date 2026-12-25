// Usage across sessions: the tokens and cost of the model calls made in a range of days, added up
// by day, harness, model and session, in the shape the unchanged browser client reads.
//
// This is the port of `src/server/usage-report.ts`'s `buildReport`: the adding up only. The route
// reads each session's calls through its adapter and says here how far it got (`Coverage`).
//
// The rules that are easy to get wrong, all taken from the reference:
//   - the range starts at a local midnight `days - 1` days back, and every day of the range gets a
//     row even when nothing happened in it (the chart draws an empty bar, not a missing one);
//   - a session with no calls in range is not a session: it adds no row, no harness count;
//   - one row per *model name*, not per harness+model, because the panel shows the name alone; the
//     name is the part after the provider prefix, and the row lists the harnesses that ran it,
//     most tokens first (the row is tinted with the first);
//   - `unpriced` counts the calls no harness priced, and a row with any unpriced call says so.

use serde_json::{json, Value};
use std::collections::BTreeMap;

const DAY_MS: i64 = 86_400_000;
/// The most model rows a report carries.
const TOP_MODELS: usize = 12;
/// The most sessions it lists.
const TOP_SESSIONS: usize = 8;

/// One model call's figures, as a harness reports them.
#[derive(Debug, Clone, Default)]
pub struct UsageEntry {
    /// When the call happened, epoch ms.
    pub at: i64,
    pub input: i64,
    pub cached_input: i64,
    pub cache_write: i64,
    pub output: i64,
    /// `None` when the harness did not price the call.
    pub cost: Option<f64>,
    /// The model, as the harness names it (`provider/name` or a bare name).
    pub model: Option<String>,
}

/// One session's calls, with what identifies it to the client.
#[derive(Debug, Clone, Default)]
pub struct SessionCalls {
    pub session_id: String,
    pub session: Value,
    pub harness_id: String,
    pub entries: Vec<UsageEntry>,
}

/// A day's label (`YYYY-MM-DD`) as the range's own clock sees it: `tz_minutes` is how far the zone
/// is behind UTC (`getTimezoneOffset`'s sign), as the reference's `dayOf` reads it.
fn day_of(at: i64, tz_minutes: i64) -> String {
    let shifted = at - tz_minutes * 60_000;
    let days = shifted.div_euclid(DAY_MS);
    // Civil date from days since the epoch (Howard Hinnant's algorithm, as JS's Date gives it).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}-{m:02}-{d:02}")
}

/// The range's first instant: midnight in the zone `tz_minutes` behind UTC (`getTimezoneOffset`'s
/// sign, so a zone two hours east of UTC is -120), `days - 1` days before today.
pub fn range_start(now: i64, days: u32, tz_minutes: i64) -> i64 {
    let local = now - tz_minutes * 60_000;
    let midnight = local - local.rem_euclid(DAY_MS);
    midnight - (days as i64 - 1) * DAY_MS + tz_minutes * 60_000
}

/// What some calls add up to. A month of work is tens of thousands of calls, so they are summed as
/// numbers and become JSON once.
#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Totals {
    input: i64,
    cached_input: i64,
    cache_write: i64,
    output: i64,
    cost: f64,
    calls: i64,
    unpriced: i64,
}

impl Totals {
    fn of(entry: &UsageEntry) -> Self {
        Self {
            input: entry.input,
            cached_input: entry.cached_input,
            cache_write: entry.cache_write,
            output: entry.output,
            cost: entry.cost.unwrap_or(0.0),
            calls: 1,
            unpriced: i64::from(entry.cost.is_none()),
        }
    }

    fn add(&mut self, other: &Totals) {
        self.input += other.input;
        self.cached_input += other.cached_input;
        self.cache_write += other.cache_write;
        self.output += other.output;
        self.cost += other.cost;
        self.calls += other.calls;
        self.unpriced += other.unpriced;
    }

    /// Every token moved, in and out.
    fn tokens(&self) -> i64 { self.input + self.cached_input + self.cache_write + self.output }
}

/// How much of the history a report read: `total` sessions were in range, `scanned` were read, and
/// `truncated` says the time budget ended it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Coverage {
    pub scanned: usize,
    pub total: usize,
    pub truncated: bool,
}

/// What a set of sessions adds up to, over `days` days ending now. Of `workspaces`, the report
/// carries only the ones its `top` sessions belong to.
pub fn build_report(calls: &[SessionCalls], days: u32, tz_minutes: i64, now: i64, workspaces: &[Value], coverage: Coverage) -> Value {
    let since = range_start(now, days, tz_minutes);
    let mut totals = Totals::default();
    // Every day of the range, oldest first, so the chart has a bar for a quiet day.
    let mut by_day: Vec<(Totals, BTreeMap<&str, i64>)> = vec![Default::default(); days as usize];
    let mut harnesses: BTreeMap<&str, (Totals, i64)> = BTreeMap::new();
    let mut models: BTreeMap<&str, (Totals, BTreeMap<&str, i64>)> = BTreeMap::new();
    let mut sessions: Vec<(Totals, &SessionCalls)> = Vec::new();
    for session in calls {
        let harness = session.harness_id.as_str();
        let mut mine = Totals::default();
        for entry in &session.entries {
            if entry.at < since || entry.at > now + DAY_MS {
                continue;
            }
            let call = Totals::of(entry);
            let moved = call.tokens();
            mine.add(&call);
            // The range's days are all of 24 hours: the zone is one offset, as the reference's is.
            if let Some((day, ran_by)) = by_day.get_mut(((entry.at - since) / DAY_MS) as usize) {
                day.add(&call);
                *ran_by.entry(harness).or_default() += moved;
            }
            // One row per model name: the provider prefix is dropped, or the same model would be
            // listed once per harness that ran it.
            let name = entry.model.as_deref().and_then(|model| model.rsplit('/').next()).filter(|name| !name.is_empty()).unwrap_or("unknown");
            let (model, ran_by) = models.entry(name).or_default();
            model.add(&call);
            *ran_by.entry(harness).or_default() += moved;
        }
        if mine.calls == 0 {
            continue;
        }
        totals.add(&mine);
        let (harness_totals, count) = harnesses.entry(harness).or_default();
        harness_totals.add(&mine);
        *count += 1;
        sessions.push((mine, session));
    }
    let mut totals_out = json!(totals);
    totals_out["sessions"] = json!(sessions.len());
    // The sessions that used the most, most first.
    sessions.sort_by_key(|(totals, _)| std::cmp::Reverse(totals.tokens()));
    let top: Vec<Value> = sessions
        .iter()
        .take(TOP_SESSIONS)
        .map(|(totals, session)| {
            let mut echoed = session.session.clone();
            if let Some(object) = echoed.as_object_mut() {
                object.insert("id".to_string(), json!(session.session_id));
            }
            json!({ "session": echoed, "totals": totals })
        })
        .collect();
    let workspaces: Vec<&Value> = workspaces
        .iter()
        .filter(|workspace| top.iter().any(|row| row["session"]["workspaceId"] == workspace["id"]))
        .collect();
    let mut harnesses: Vec<_> = harnesses.into_iter().collect();
    harnesses.sort_by_key(|(_, (totals, _))| std::cmp::Reverse(totals.tokens()));
    let mut models: Vec<_> = models.into_iter().collect();
    models.sort_by_key(|(_, (totals, _))| std::cmp::Reverse(totals.tokens()));
    models.truncate(TOP_MODELS);
    json!({
        "days": days,
        "since": since,
        "totals": totals_out,
        "byDay": by_day.iter().enumerate().map(|(i, (totals, ran_by))| {
            json!({ "day": day_of(since + i as i64 * DAY_MS, tz_minutes), "totals": totals, "tokensByHarness": ran_by })
        }).collect::<Vec<Value>>(),
        "byHarness": harnesses.iter().map(|(id, (totals, sessions))| json!({ "harnessId": id, "totals": totals, "sessions": sessions })).collect::<Vec<Value>>(),
        "byModel": models.iter().map(|(model, (totals, ran_by))| {
            // Who ran it, most tokens first: the row is tinted with the first.
            let mut who: Vec<_> = ran_by.iter().collect();
            who.sort_by_key(|(_, moved)| std::cmp::Reverse(**moved));
            json!({ "model": model, "harnesses": who.iter().map(|(harness, _)| harness).collect::<Vec<_>>(), "totals": totals })
        }).collect::<Vec<Value>>(),
        "top": top,
        "workspaces": workspaces,
        "unreadable": [],
        "scanned": coverage.scanned,
        "total": coverage.total,
        "truncated": coverage.truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day: i64, hour: i64) -> i64 {
        // 2024-03-01T00:00:00Z plus the offset, so the arithmetic is checkable by hand.
        1_709_251_200_000 + day * DAY_MS + hour * 3_600_000
    }

    fn entry(day: i64, input: i64, output: i64, cost: Option<f64>, model: Option<&str>) -> UsageEntry {
        UsageEntry { at: at(day, 12), input, cached_input: 0, cache_write: 0, output, cost, model: model.map(str::to_string) }
    }

    fn session(harness: &str, entries: Vec<UsageEntry>) -> SessionCalls {
        SessionCalls {
            session_id: format!("s-{harness}"),
            session: json!({ "harnessId": harness, "workspaceId": "w1", "title": "a chat" }),
            harness_id: harness.to_string(),
            entries,
        }
    }

    #[test]
    fn totals_add_up_and_unpriced_calls_are_counted() {
        let calls = vec![session("fake", vec![entry(2, 100, 10, Some(0.5), Some("fake/echo")), entry(2, 50, 5, None, Some("fake/echo"))])];
        let report = build_report(&calls, 7, 0, at(2, 18), &[], Coverage { scanned: 1, total: 1, truncated: false });
        assert_eq!(report["totals"]["input"], json!(150));
        assert_eq!(report["totals"]["output"], json!(15));
        assert_eq!(report["totals"]["calls"], json!(2));
        assert_eq!(report["totals"]["unpriced"], json!(1));
        assert_eq!(report["totals"]["cost"], json!(0.5));
        assert_eq!(report["totals"]["sessions"], json!(1));
    }

    #[test]
    fn every_day_of_the_range_gets_a_row_even_when_it_is_quiet() {
        let calls = vec![session("fake", vec![entry(2, 10, 1, Some(0.1), Some("m"))])];
        let report = build_report(&calls, 3, 0, at(2, 18), &[], Coverage { scanned: 1, total: 1, truncated: false });
        let days = report["byDay"].as_array().unwrap();
        assert_eq!(days.len(), 3);
        // Oldest first, and the quiet days carry zeros rather than being absent.
        assert_eq!(days[0]["totals"]["calls"], json!(0));
        assert_eq!(days[2]["totals"]["calls"], json!(1));
        assert_eq!(days[2]["tokensByHarness"]["fake"], json!(11));
    }

    #[test]
    fn a_session_with_no_calls_in_range_is_not_a_session() {
        let calls = vec![
            session("quiet", vec![]),
            session("old", vec![entry(-30, 10, 1, Some(0.1), Some("m"))]),
            session("live", vec![entry(1, 10, 1, Some(0.1), Some("m"))]),
        ];
        let report = build_report(&calls, 3, 0, at(2, 18), &[], Coverage { scanned: 3, total: 3, truncated: false });
        assert_eq!(report["totals"]["sessions"], json!(1));
        assert_eq!(report["byHarness"].as_array().unwrap().len(), 1);
        assert_eq!(report["byHarness"][0]["harnessId"], json!("live"));
    }

    #[test]
    fn one_model_row_per_name_with_the_harnesses_that_ran_it_most_tokens_first() {
        let calls = vec![
            session("fake", vec![entry(1, 100, 0, Some(0.1), Some("fake/echo"))]),
            session("other", vec![entry(1, 900, 0, Some(0.1), Some("acme/echo"))]),
        ];
        let report = build_report(&calls, 3, 0, at(2, 18), &[], Coverage { scanned: 2, total: 2, truncated: false });
        let models = report["byModel"].as_array().unwrap();
        assert_eq!(models.len(), 1, "one row per model name");
        assert_eq!(models[0]["model"], json!("echo"));
        assert_eq!(models[0]["harnesses"], json!(["other", "fake"]));
    }

    #[test]
    fn the_top_sessions_are_capped_and_sorted_by_tokens() {
        let calls: Vec<SessionCalls> = (0..12)
            .map(|i| session(&format!("h{i}"), vec![entry(1, 10 * (i as i64 + 1), 0, Some(0.1), Some("m"))]))
            .collect();
        let report = build_report(&calls, 3, 0, at(2, 18), &[], Coverage { scanned: 12, total: 12, truncated: false });
        let top = report["top"].as_array().unwrap();
        assert_eq!(top.len(), TOP_SESSIONS);
        assert_eq!(top[0]["totals"]["input"], json!(120));
    }

    #[test]
    fn the_model_list_is_capped_too() {
        let calls: Vec<SessionCalls> = (0..20)
            .map(|i| session("fake", vec![entry(1, i as i64 + 1, 0, Some(0.1), Some(&format!("p/m{i}")))])
            )
            .collect();
        let report = build_report(&calls, 3, 0, at(2, 18), &[], Coverage { scanned: 20, total: 20, truncated: false });
        assert_eq!(report["byModel"].as_array().unwrap().len(), TOP_MODELS);
    }

    #[test]
    fn the_range_starts_at_a_local_midnight_days_back() {
        // Noon UTC on 2024-03-03, two days back, is midnight UTC on 2024-03-02.
        assert_eq!(range_start(at(2, 12), 2, 0), at(1, 0));
        // Two hours east of UTC is -120 in `getTimezoneOffset`'s sign: midnight on the 2nd, local,
        // is 22:00 UTC on the 1st.
        assert_eq!(range_start(at(2, 12), 2, -120), at(1, 0) - 2 * 3_600_000);
    }

    #[test]
    fn a_day_label_is_the_calendar_day_in_the_ranges_zone() {
        assert_eq!(day_of(at(2, 12), 0), "2024-03-03");
        // 23:30 UTC on the 3rd is already the 4th two hours east of UTC.
        assert_eq!(day_of(at(2, 23) + 30 * 60_000, -120), "2024-03-04");
        // And 00:30 UTC on the 4th is still the 3rd two hours west of UTC.
        assert_eq!(day_of(at(3, 0) + 30 * 60_000, 120), "2024-03-03");
    }
}
