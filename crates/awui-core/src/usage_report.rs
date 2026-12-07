// Usage across sessions: the tokens and cost of the model calls made in a range of days, added up
// by day, harness, model and session, in the shape the unchanged browser client reads.
//
// This is the port of `src/server/usage-report.ts`'s `buildReport` — the aggregation only, not the
// reader that walks a harness's own files (`UsageReader`, which needs each adapter's `readUsage`;
// the Rust adapters do not declare one). What feeds it here is what this server watched: each
// chat's own session usage. That is narrower than the reference and the route says so
// (`scanned`/`total` count this server's chats), so a figure is never presented as the whole
// history when it is not.
//
// The rules that are easy to get wrong, all taken from the reference:
//   - the range starts at a local midnight `days - 1` days back, and every day of the range gets a
//     row even when nothing happened in it (the chart draws an empty bar, not a missing one);
//   - a session with no calls in range is not a session: it adds no row, no harness count;
//   - one row per *model name*, not per harness+model, because the panel shows the name alone; the
//     name is the part after the provider prefix, and the row lists the harnesses that ran it,
//     most tokens first (the row is tinted with the first);
//   - `unpriced` counts the calls no harness priced, and a row with any unpriced call says so.

use serde_json::{json, Map, Value};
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

/// Every token a call moved, in and out.
pub fn tokens_of(t: &Value) -> i64 {
    let get = |key: &str| t.get(key).and_then(Value::as_i64).unwrap_or(0);
    get("input") + get("cachedInput") + get("cacheWrite") + get("output")
}

fn zero() -> Map<String, Value> {
    let mut totals = Map::new();
    for key in ["input", "cachedInput", "cacheWrite", "output"] {
        totals.insert(key.to_string(), json!(0));
    }
    totals.insert("cost".to_string(), json!(0.0));
    totals.insert("calls".to_string(), json!(0));
    totals.insert("unpriced".to_string(), json!(0));
    totals
}

fn add(into: &mut Map<String, Value>, entry: &UsageEntry) {
    let bump = |into: &mut Map<String, Value>, key: &str, by: i64| {
        let current = into.get(key).and_then(Value::as_i64).unwrap_or(0);
        into.insert(key.to_string(), json!(current + by));
    };
    bump(into, "input", entry.input);
    bump(into, "cachedInput", entry.cached_input);
    bump(into, "cacheWrite", entry.cache_write);
    bump(into, "output", entry.output);
    bump(into, "calls", 1);
    match entry.cost {
        Some(cost) => {
            let current = into.get("cost").and_then(Value::as_f64).unwrap_or(0.0);
            into.insert("cost".to_string(), json!(current + cost));
        }
        None => bump(into, "unpriced", 1),
    }
}

/// What a set of sessions adds up to, over `days` days ending now.
pub fn build_report(calls: &[SessionCalls], days: u32, tz_minutes: i64, now: i64, workspaces: Value, total: usize) -> Value {
    let since = range_start(now, days, tz_minutes);
    let mut totals = zero();
    totals.insert("sessions".to_string(), json!(0));
    // Every day of the range, oldest first, so the chart has a bar for a quiet day.
    let mut days_out: BTreeMap<String, (Map<String, Value>, Map<String, Value>)> = BTreeMap::new();
    for i in 0..days as i64 {
        days_out.insert(day_of(since + i * DAY_MS + 12 * 3_600_000, tz_minutes), (zero(), Map::new()));
    }
    let mut harnesses: BTreeMap<String, (Map<String, Value>, i64)> = BTreeMap::new();
    let mut models: BTreeMap<String, (Map<String, Value>, BTreeMap<String, i64>)> = BTreeMap::new();
    let mut sessions: Vec<(i64, Value, Map<String, Value>)> = Vec::new();
    for session in calls {
        let mut mine = zero();
        for entry in &session.entries {
            if entry.at < since || entry.at > now + DAY_MS {
                continue;
            }
            add(&mut mine, entry);
            add(&mut totals, entry);
            let label = day_of(entry.at, tz_minutes);
            if let Some((day_totals, by_harness)) = days_out.get_mut(&label) {
                add(day_totals, entry);
                let moved = entry.input + entry.cached_input + entry.cache_write + entry.output;
                let current = by_harness.get(&session.harness_id).and_then(Value::as_i64).unwrap_or(0);
                by_harness.insert(session.harness_id.clone(), json!(current + moved));
            }
            // One row per model name: the provider prefix is dropped, or the same model would be
            // listed once per harness that ran it.
            let name = entry
                .model
                .as_deref()
                .map(|model| model.rsplit('/').next().unwrap_or(model).to_string())
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| "unknown".to_string());
            let row = models.entry(name).or_insert_with(|| (zero(), BTreeMap::new()));
            add(&mut row.0, entry);
            let moved = entry.input + entry.cached_input + entry.cache_write + entry.output;
            let current = row.1.get(&session.harness_id).copied().unwrap_or(0);
            row.1.insert(session.harness_id.clone(), current + moved);
        }
        let mine_calls = mine.get("calls").and_then(Value::as_i64).unwrap_or(0);
        if mine_calls == 0 {
            continue;
        }
        let sessions_count = totals.get("sessions").and_then(Value::as_i64).unwrap_or(0);
        totals.insert("sessions".to_string(), json!(sessions_count + 1));
        let harness = harnesses.entry(session.harness_id.clone()).or_insert_with(|| (zero(), 0));
        for key in ["input", "cachedInput", "cacheWrite", "output", "cost", "calls", "unpriced"] {
            let from = mine.get(key).cloned().unwrap_or(json!(0));
            if key == "cost" {
                let sum = harness.0.get("cost").and_then(Value::as_f64).unwrap_or(0.0) + from.as_f64().unwrap_or(0.0);
                harness.0.insert("cost".to_string(), json!(sum));
            } else {
                let sum = harness.0.get(key).and_then(Value::as_i64).unwrap_or(0) + from.as_i64().unwrap_or(0);
                harness.0.insert(key.to_string(), json!(sum));
            }
        }
        harness.1 += 1;
        let moved = tokens_of(&Value::Object(mine.clone()));
        let mut echoed = session.session.clone();
        if let Some(object) = echoed.as_object_mut() {
            object.insert("id".to_string(), json!(session.session_id));
        }
        sessions.push((moved, echoed, mine));
    }
    // The sessions that used the most, most first.
    sessions.sort_by(|a, b| b.0.cmp(&a.0));
    let top: Vec<Value> = sessions
        .iter()
        .take(TOP_SESSIONS)
        .map(|(_, session, totals)| json!({ "session": session, "totals": Value::Object(totals.clone()) }))
        .collect();
    let mut by_day: Vec<Value> = days_out
        .into_iter()
        .map(|(day, (totals, by_harness))| json!({ "day": day, "totals": Value::Object(totals), "tokensByHarness": Value::Object(by_harness) }))
        .collect();
    by_day.truncate(days as usize);
    let mut by_harness: Vec<(i64, Value)> = harnesses
        .into_iter()
        .map(|(harness_id, (totals, sessions))| {
            let moved = tokens_of(&Value::Object(totals.clone()));
            (moved, json!({ "harnessId": harness_id, "totals": Value::Object(totals), "sessions": sessions }))
        })
        .collect();
    by_harness.sort_by(|a, b| b.0.cmp(&a.0));
    let mut by_model: Vec<(i64, Value)> = models
        .into_iter()
        .map(|(model, (totals, ran_by))| {
            let moved = tokens_of(&Value::Object(totals.clone()));
            // Who ran it, most tokens first: the row is tinted with the first.
            let mut who: Vec<(i64, String)> = ran_by
                .into_iter()
                .map(|(harness, moved)| (moved, harness))
                .collect();
            who.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            let harnesses: Vec<Value> = who.into_iter().map(|(_, harness)| json!(harness)).collect();
            (moved, json!({ "model": model, "harnesses": harnesses, "totals": Value::Object(totals) }))
        })
        .collect();
    by_model.sort_by(|a, b| b.0.cmp(&a.0));
    by_model.truncate(TOP_MODELS);
    json!({
        "days": days,
        "since": since,
        "totals": Value::Object(totals),
        "byDay": by_day,
        "byHarness": by_harness.into_iter().map(|(_, row)| row).collect::<Vec<Value>>(),
        "byModel": by_model.into_iter().map(|(_, row)| row).collect::<Vec<Value>>(),
        "top": top,
        "workspaces": workspaces,
        // What this report covers: this server's own chats, not every session a harness keeps.
        "unreadable": [],
        "scanned": total,
        "total": total,
        "truncated": false,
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
        let report = build_report(&calls, 7, 0, at(2, 18), json!([]), 1);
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
        let report = build_report(&calls, 3, 0, at(2, 18), json!([]), 1);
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
        let report = build_report(&calls, 3, 0, at(2, 18), json!([]), 3);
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
        let report = build_report(&calls, 3, 0, at(2, 18), json!([]), 2);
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
        let report = build_report(&calls, 3, 0, at(2, 18), json!([]), 12);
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
        let report = build_report(&calls, 3, 0, at(2, 18), json!([]), 20);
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
