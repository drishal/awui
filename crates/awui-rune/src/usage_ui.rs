//! The Usage dialog (`UsageDialog.tsx`, `usage.css`): what the chats spent over the last 7, 30 or 90 days, read from the
//! server's report. A header with the range and a close button, then one scrolling column: four summary cards (tokens, cost,
//! chats, cache), a bar a day split by harness in its colour, the harnesses and models as bar rows, and the chats that used the
//! most. Nothing here prices or sums anything: every figure is the report's, formatted the way `usage.ts` words it.

use rune::{Align, Color, El, ScrollSpec, TextStyle, Transition, col, el, row, text};
use serde_json::Value;

use crate::theme::{self, Theme};
use crate::ui::{hairline, icon_button, icons};
use crate::State;

pub const RANGES: [u32; 3] = [7, 30, 90];

/// What the dialog keeps: open, the chosen range (an index of `RANGES`), and the report once it has arrived.
#[derive(Default)]
pub struct UsageState {
    pub open: bool,
    pub range: usize,
    pub report: Option<Value>,
    pub error: Option<String>,
    pub loading: bool,
}

/// 1_234 -> "1.2k", 1_234_567 -> "1.2M": `shortTokens` of `usage.ts`.
pub fn short_tokens(n: f64) -> String {
    if n >= 1e9 {
        format!("{:.1}B", n / 1e9)
    } else if n >= 1e6 {
        format!("{:.1}M", n / 1e6)
    } else if n >= 1e3 {
        format!("{:.1}k", n / 1e3)
    } else {
        format!("{}", n as u64)
    }
}

/// Dollars as the web words them: nothing priced is a dash, under a cent "<$0.01".
pub fn dollars(cost: f64, priced: bool) -> String {
    if !priced {
        "—".into()
    } else if cost > 0.0 && cost < 0.01 {
        "<$0.01".into()
    } else {
        format!("${cost:.2}")
    }
}

/// "850ms", "12s", "3m 5s", "1h 2m": a job's span as the web's `duration` words it.
pub fn duration_words(ms: u64) -> String {
    let secs = ms / 1000;
    if ms < 1000 {
        format!("{ms}ms")
    } else if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m {}s", secs / 60, secs % 60)
    } else {
        format!("{}h {}m", secs / 3600, (secs % 3600) / 60)
    }
}

fn num(v: &Value, key: &str) -> f64 {
    v.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

/// Every token a totals object counts.
fn tokens(totals: &Value) -> f64 {
    num(totals, "input") + num(totals, "cachedInput") + num(totals, "cacheWrite") + num(totals, "output")
}

fn priced(totals: &Value) -> bool {
    num(totals, "calls") > num(totals, "unpriced")
}

/// The share of input served from the cache, as a percentage.
fn cache_share(totals: &Value) -> Option<f64> {
    let input = num(totals, "input") + num(totals, "cachedInput") + num(totals, "cacheWrite");
    (input > 0.0).then(|| num(totals, "cachedInput") / input * 100.0)
}

/// A harness's colour in the bars: the theme's own hues, picked by the harness id so a harness keeps its colour.
fn harness_hue(t: &Theme, id: &str) -> Color {
    let palette = [t.accent, t.ok, t.orange, t.info, t.thinking];
    let hash = id.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
    palette[(hash as usize) % palette.len()]
}

fn summary_card(t: &Theme, key: &str, label: &str, value: String, sub: String) -> El {
    col()
        .key(format!("usage-card-{key}"))
        .grow(1.0)
        
        .min_w(0.0)
        .padding(14.0)
        .gap(3.0)
        .radius(12.0)
        .fill(crate::context_ui::face(t))
        .border(1.0, t.hairline())
        .child(text(label.to_string()).font(theme::label()).color(t.muted))
        .child(text(value).font(TextStyle::new(22.0, 600.0).lh(28.0)).color(t.text))
        .child(text(sub).font(theme::label()).color(t.muted).truncate())
}

fn section_title(t: &Theme, name: &str) -> El {
    text(name.to_string()).font(theme::heading()).color(t.text_2)
}

/// A row with a bar: the label, the share of the largest in its list as a rounded bar, the figure and a quiet detail.
fn bar_row(t: &Theme, key: String, label: String, share: f32, ink: Color, value: String, detail: String) -> El {
    row()
        .key(key)
        .w_full()
        .h(30.0)
        .gap(12.0)
        .center_y()
        .child(text(label).font(theme::body_medium_13()).color(t.text).truncate().w(160.0))
        .child(
            el()
                .grow(1.0)
                .h(8.0)
                .radius(4.0)
                .fill(t.hover())
                .child(el().h(8.0).w_frac(share.clamp(0.02, 1.0)).radius(4.0).fill(ink)),
        )
        .child(text(value).font(theme::mono_small()).color(t.text).w(72.0).align(Align::End))
        .child(text(detail).font(theme::label()).color(t.muted).w(88.0).align(Align::End))
}

/// One bar a day, stacked by harness in its colour, tallest scaled to the chart's height.
fn day_chart(t: &Theme, by_day: &[Value]) -> El {
    const H: f32 = 120.0;
    let top = by_day.iter().map(|d| tokens(d.get("totals").unwrap_or(&Value::Null))).fold(0.0f64, f64::max).max(1.0);
    let mut bars = row().key("usage-days").w_full().h(H).gap(if by_day.len() > 40 { 2.0 } else { 4.0 }).items_end();
    for (i, d) in by_day.iter().enumerate() {
        let total = tokens(d.get("totals").unwrap_or(&Value::Null));
        let mut stack = col().key(format!("day-{i}")).grow(1.0).min_w(0.0).h(H).justify_end().radius(3.0).clip_rounded(3.0);
        if let Some(map) = d.get("tokensByHarness").and_then(Value::as_object) {
            let mut parts: Vec<_> = map.iter().filter_map(|(k, v)| v.as_f64().filter(|n| *n > 0.0).map(|n| (k.clone(), n))).collect();
            parts.sort_by(|a, b| a.0.cmp(&b.0));
            for (id, n) in parts {
                stack = stack.child(el().w_full().h((n / top) as f32 * H).fill(harness_hue(t, &id)));
            }
        } else if total > 0.0 {
            stack = stack.child(el().w_full().h((total / top) as f32 * H).fill(t.accent));
        }
        if total <= 0.0 {
            stack = stack.child(el().w_full().h(2.0).fill(t.hover()));
        }
        bars = bars.child(stack);
    }
    col()
        .key("usage-chart")
        .w_full()
        .padding(14.0)
        .gap(8.0)
        .radius(12.0)
        .fill(crate::context_ui::face(t))
        .border(1.0, t.hairline())
        .child(bars)
        .child(
            row()
                .w_full()
                .child(text(by_day.first().and_then(|d| d.get("day")).and_then(Value::as_str).unwrap_or("").to_string()).font(theme::label()).color(t.muted))
                .child(el().grow(1.0))
                .child(text(by_day.last().and_then(|d| d.get("day")).and_then(Value::as_str).unwrap_or("").to_string()).font(theme::label()).color(t.muted)),
        )
}

fn body(s: &State) -> El {
    let t = &s.theme;
    let mut column = col().key("usage-body").w_full().gap(16.0);
    if let Some(error) = &s.usage.error {
        return column.child(text(format!("Usage could not be read: {error}")).font(theme::small()).color(t.danger).wrap());
    }
    let Some(report) = &s.usage.report else {
        return column.child(text(if s.usage.loading { "Reading the sessions…" } else { "Nothing to show yet." }).font(theme::small()).color(t.muted));
    };
    let totals = report.get("totals").unwrap_or(&Value::Null);
    let sessions = num(totals, "sessions") as u64;
    let cache = cache_share(totals).map(|c| format!("{c:.0}%")).unwrap_or_else(|| "—".into());
    column = column.child(
        row()
            .key("usage-cards")
            .w_full()
            .gap(12.0)
            .child(summary_card(t, "tokens", "Tokens", short_tokens(tokens(totals)), format!("{} in · {} out", short_tokens(num(totals, "input") + num(totals, "cachedInput")), short_tokens(num(totals, "output")))))
            .child(summary_card(t, "cost", "Cost", dollars(num(totals, "cost"), priced(totals)), if num(totals, "unpriced") > 0.0 { format!("{} calls unpriced", num(totals, "unpriced") as u64) } else { format!("{} calls", num(totals, "calls") as u64) }))
            .child(summary_card(t, "chats", "Chats", sessions.to_string(), format!("last {} days", RANGES[s.usage.range.min(2)])))
            .child(summary_card(t, "cache", "Cache", cache, "of input from the cache".to_string())),
    );
    if let Some(days) = report.get("byDay").and_then(Value::as_array) {
        column = column.child(section_title(t, "Per day")).child(day_chart(t, days));
    }
    if let Some(list) = report.get("byHarness").and_then(Value::as_array).filter(|l| !l.is_empty()) {
        let top = list.iter().map(|h| tokens(h.get("totals").unwrap_or(&Value::Null))).fold(1.0f64, f64::max);
        let mut card = col().key("usage-harnesses").w_full().px(14.0).py(8.0).radius(12.0).fill(crate::context_ui::face(t)).border(1.0, t.hairline());
        for (i, h) in list.iter().enumerate() {
            let id = h.get("harnessId").and_then(Value::as_str).unwrap_or("?");
            let tt = h.get("totals").unwrap_or(&Value::Null);
            card = card.child(bar_row(t, format!("harness-{i}"), crate::inbox::harness_name(id).to_string(), (tokens(tt) / top) as f32, harness_hue(t, id), short_tokens(tokens(tt)), dollars(num(tt, "cost"), priced(tt))));
        }
        column = column.child(section_title(t, "Harnesses")).child(card);
    }
    if let Some(list) = report.get("byModel").and_then(Value::as_array).filter(|l| !l.is_empty()) {
        let top = list.iter().map(|m| tokens(m.get("totals").unwrap_or(&Value::Null))).fold(1.0f64, f64::max);
        let mut card = col().key("usage-models").w_full().px(14.0).py(8.0).radius(12.0).fill(crate::context_ui::face(t)).border(1.0, t.hairline());
        for (i, m) in list.iter().take(8).enumerate() {
            let name = m.get("model").and_then(Value::as_str).unwrap_or("?");
            let tt = m.get("totals").unwrap_or(&Value::Null);
            card = card.child(bar_row(t, format!("model-{i}"), name.to_string(), (tokens(tt) / top) as f32, t.accent, short_tokens(tokens(tt)), dollars(num(tt, "cost"), priced(tt))));
        }
        column = column.child(section_title(t, "Models")).child(card);
    }
    if let Some(list) = report.get("top").and_then(Value::as_array).filter(|l| !l.is_empty()) {
        let mut card = col().key("usage-top").w_full().radius(12.0).clip_rounded(12.0).fill(crate::context_ui::face(t)).border(1.0, t.hairline());
        let shown = list.len().min(6);
        for (i, entry) in list.iter().take(6).enumerate() {
            let title = entry.get("session").and_then(|v| v.get("title")).and_then(Value::as_str).unwrap_or("Untitled");
            let tt = entry.get("totals").unwrap_or(&Value::Null);
            let mut line = row()
                .key(format!("top-{i}"))
                .w_full()
                .h(44.0)
                .px(14.0)
                .gap(12.0)
                .center_y()
                .child(text(title.to_string()).font(theme::body_medium_13()).color(t.text).truncate().grow(1.0))
                .child(text(short_tokens(tokens(tt))).font(theme::mono_small()).color(t.text_2))
                .child(text(dollars(num(tt, "cost"), priced(tt))).font(theme::label()).color(t.muted).w(64.0).align(Align::End));
            if i + 1 < shown {
                line = line.child(el().w_full().absolute(0.0, 43.0).h(1.0).fill(t.hairline()));
            }
            card = card.child(line);
        }
        column = column.child(section_title(t, "Chats that used the most")).child(card);
    }
    if let Some(unreadable) = report.get("unreadable").and_then(Value::as_array).filter(|l| !l.is_empty()) {
        let names: Vec<_> = unreadable.iter().filter_map(Value::as_str).map(crate::inbox::harness_name).collect();
        column = column.child(text(format!("{} keep no session files, so their use is not counted.", names.join(", "))).font(theme::label()).color(t.muted).wrap());
    }
    column
}

/// The overlay: the dim, and the room over it.
pub fn dialog(s: &State, window: (f32, f32)) -> El {
    let t = &s.theme;
    let w = (window.0 - 64.0).clamp(520.0, 900.0);
    let h = (window.1 - 64.0).clamp(420.0, 760.0);
    let head = row()
        .key("usage-head")
        .w_full()
        .h(56.0)
        .px(20.0)
        .gap(12.0)
        .center_y()
        .child(text("Usage").font(theme::title()).color(t.text))
        .child(el().grow(1.0))
        .child(crate::settings_ui::segmented(t, "usage-range", &["7 days", "30 days", "90 days"], s.usage.range.min(2), |s, i| s.set_usage_range(i)))
        .child(icon_button("usage-close", icons::X, "Close usage", t.muted, t).on_press(|s: &mut State| s.usage.open = false));
    let room = col()
        .key("usage-room")
        .w(w)
        .h(h)
        .radius(16.0)
        .clip_rounded(16.0)
        .fill(t.card())
        .border(1.0, t.hairline_strong())
        .shadow(16.0, 48.0, Color::p3(0.0, 0.0, 0.0).alpha(0.45))
        .on_escape(|s: &mut State, _tx: &mut rune::Tx| s.usage.open = false)
        .transition(Transition::opacity())
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .child(head)
        .child(hairline(t))
        .child(
            col()
                .key("usage-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec { stick_bottom: false })
                .child(col().w_full().px(24.0).py(20.0).child(body(s))),
        );
    col()
        .key("usage-scrim")
        .absolute(0.0, 0.0)
        .w(window.0)
        .h(window.1)
        .center()
        .fill(Color::p3(0.0, 0.0, 0.0).alpha(0.30))
        .on_press(|s: &mut State| s.usage.open = false)
        .child(room)
}

/// A report the stills draw when no server is behind the window: two weeks of use by three harnesses.
pub fn sample() -> Value {
    let day = |i: u32, a: f64, b: f64, c: f64| {
        let total = a + b + c;
        serde_json::json!({
            "day": format!("2026-12-{:02}", i + 1),
            "totals": { "input": total * 0.55, "cachedInput": total * 0.35, "cacheWrite": 0.0, "output": total * 0.10, "cost": total / 1e6 * 3.0, "calls": 12, "unpriced": 0 },
            "tokensByHarness": { "claude": a, "pi": b, "opencode": c },
        })
    };
    let days: Vec<Value> = (0..14).map(|i| day(i, 400_000.0 * f64::from(1 + i % 4), 150_000.0 * f64::from(1 + (i * 3) % 5), 90_000.0 * f64::from(i % 3))).collect();
    serde_json::json!({
        "days": 30,
        "totals": { "input": 9_800_000.0, "cachedInput": 6_100_000.0, "cacheWrite": 0.0, "output": 1_200_000.0, "cost": 41.27, "calls": 612, "unpriced": 0, "sessions": 48 },
        "byDay": days,
        "byHarness": [
            { "harnessId": "claude", "totals": { "input": 6_000_000.0, "cachedInput": 4_000_000.0, "cacheWrite": 0.0, "output": 700_000.0, "cost": 29.1, "calls": 300, "unpriced": 0 }, "sessions": 20 },
            { "harnessId": "pi", "totals": { "input": 2_500_000.0, "cachedInput": 1_500_000.0, "cacheWrite": 0.0, "output": 350_000.0, "cost": 9.4, "calls": 200, "unpriced": 0 }, "sessions": 18 },
            { "harnessId": "opencode", "totals": { "input": 1_300_000.0, "cachedInput": 600_000.0, "cacheWrite": 0.0, "output": 150_000.0, "cost": 2.77, "calls": 112, "unpriced": 0 }, "sessions": 10 },
        ],
        "byModel": [
            { "model": "claude-sonnet-5-5", "harnesses": ["claude"], "totals": { "input": 6_000_000.0, "cachedInput": 4_000_000.0, "cacheWrite": 0.0, "output": 700_000.0, "cost": 29.1, "calls": 300, "unpriced": 0 } },
            { "model": "kimi-k3", "harnesses": ["pi"], "totals": { "input": 2_500_000.0, "cachedInput": 1_500_000.0, "cacheWrite": 0.0, "output": 350_000.0, "cost": 9.4, "calls": 200, "unpriced": 0 } },
        ],
        "top": [
            { "session": { "title": "Port the Settings dialog to Rune" }, "totals": { "input": 1_900_000.0, "cachedInput": 1_000_000.0, "cacheWrite": 0.0, "output": 200_000.0, "cost": 8.2, "calls": 60, "unpriced": 0 } },
            { "session": { "title": "Split the sans-IO client crate" }, "totals": { "input": 900_000.0, "cachedInput": 500_000.0, "cacheWrite": 0.0, "output": 90_000.0, "cost": 3.1, "calls": 40, "unpriced": 0 } },
        ],
        "unreadable": ["hermes"],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figures_read_like_the_web_panel() {
        assert_eq!(short_tokens(950.0), "950");
        assert_eq!(short_tokens(1_234.0), "1.2k");
        assert_eq!(short_tokens(1_234_567.0), "1.2M");
        assert_eq!(dollars(0.004, true), "<$0.01");
        assert_eq!(dollars(3.4, true), "$3.40");
        assert_eq!(dollars(3.4, false), "—");
    }

    #[test]
    fn spans_read_in_the_largest_unit_two_deep() {
        assert_eq!((duration_words(850), duration_words(12_000), duration_words(185_000), duration_words(3_720_000)), ("850ms".into(), "12s".into(), "3m 5s".into(), "1h 2m".into()));
    }

    #[test]
    fn the_cache_share_counts_cached_input_over_all_input() {
        let totals = serde_json::json!({ "input": 50.0, "cachedInput": 50.0, "cacheWrite": 0.0 });
        assert_eq!(cache_share(&totals), Some(50.0));
        assert_eq!(cache_share(&serde_json::json!({})), None);
    }
}
