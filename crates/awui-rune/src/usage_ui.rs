//! The Usage dialog (`UsageDialog.tsx`, `usage.css`): what the chats spent over the last 7, 30 or 90 days, read from the
//! server's report. A header with the range and a close button, then one scrolling column: four summary cards (tokens, cost,
//! chats, cache), a bar a day split by harness in its colour, the harnesses and models as bar rows, and the chats that used the
//! most. Nothing here prices or sums anything: every figure is the report's, formatted the way `usage.ts` words it.

use rune::{Align, Color, El, ScrollSpec, TextStyle, Transition, col, el, row, text};
use serde_json::Value;

use crate::theme::{self, Theme};
use crate::ui::{icon_button, icons};
use crate::State;

pub const RANGES: [u32; 3] = [7, 30, 90];

/// What the dialog keeps: open, the chosen range (an index of `RANGES`), and the report once it has arrived.
#[derive(Default)]
pub struct UsageState {
    pub open: bool,
    pub range: usize,
    pub report: Option<Value>,
    /// The plan limits (`GET /api/limits`), read beside the report and again on Refresh.
    pub limits: Option<Value>,
    pub error: Option<String>,
    pub loading: bool,
    /// The heatmap's shade: tokens or cost.
    pub heat_cost: bool,
    /// The heatmap cell the arrows stand on (index into the report's days); none stands on the last day, as the web's.
    pub heat_active: Option<usize>,
    /// The day whose full tooltip is shown; always an index into this report.
    pub day_active: Option<usize>,
}

use awui_view::usage::{UsageTotals, cache_share as share_of, tokens_of};
pub use awui_view::usage::{dollars, short_tokens};

fn num(v: &Value, key: &str) -> f64 {
    v.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

/// A report's totals object as the ported module reads it; a field it lacks counts as zero.
fn totals_of(v: &Value) -> UsageTotals {
    serde_json::from_value(v.clone()).unwrap_or_default()
}

/// Every token a totals object counts (`tokensOf`).
fn tokens(totals: &Value) -> f64 {
    tokens_of(&totals_of(totals))
}

/// A sum is priced when some call in it was (`UsageDialog.tsx`'s `t.calls > t.unpriced`).
fn priced(totals: &Value) -> bool {
    num(totals, "calls") > num(totals, "unpriced")
}

/// The share of input served from the cache, as a percentage (`cacheShare`, which reads 0 to 1).
fn cache_share(totals: &Value) -> Option<f64> {
    share_of(&totals_of(totals)).map(|share| share * 100.0)
}

/// A harness's colour in the bars: the theme's own hues, picked by the harness id so a harness keeps its colour.
fn harness_hue(t: &Theme, id: &str) -> Color {
    let palette = [t.accent, t.ok, t.orange, t.info, t.thinking];
    let hash = id.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
    palette[(hash as usize) % palette.len()]
}

fn summary_card(t: &Theme, key: &str, label: &str, value: String, sub: String, tone: Color) -> El { col().key(format!("usage-card-{key}")).h(97.5).grow(1.0).min_w(150.0).pt(11.0).pb(12.0).px(14.0).gap(2.0).radius(10.0).fill(theme::srgb_mix(t.surface,tone,0.07)).border(1.0,theme::srgb_mix(t.hairline(),tone,0.18)).child(text(label.to_string()).font(TextStyle::new(11.5,600.0).lh(15.0)).color(t.muted)).child(text(value).font(TextStyle::new(24.0,700.0).lh(29.0)).color(theme::srgb_mix(t.text,tone,0.55))).child(text(sub).font(TextStyle::new(12.0,400.0).lh(17.0)).color(t.muted).truncate()) }

fn section_title(t: &Theme, name: &str) -> El {
    text(name.to_string()).font(theme::heading()).color(t.text_2)
}

/// The heatmap's five shades (`usage.css`'s `--heat-0..4`): the accent mixed into the card face.
fn heat_color(t: &Theme, level: u8) -> Color {
    let card = crate::context_ui::face(t);
    match level {
        0 => theme::srgb_mix(t.text, card, 0.92),
        1 => theme::srgb_mix(t.accent, card, 0.80),
        2 => theme::srgb_mix(t.accent, card, 0.60),
        3 => theme::srgb_mix(t.accent, card, 0.35),
        _ => t.accent,
    }
}

/// "Oct 12 · 1.2M tokens · $3.40" for one report day (`UsageDialog.tsx`'s `dayText`); the month is read off the day name.
fn day_text(day: &str, totals: &Value) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let mut parts = day.split('-');
    let month = parts.nth(1).and_then(|m| m.parse::<usize>().ok()).unwrap_or(1);
    let dom = day.rsplit('-').next().and_then(|d| d.parse::<u32>().ok()).unwrap_or(0);
    let date = format!("{} {dom}", MONTHS[(month - 1).clamp(0, 11)]);
    format!("{date} · {} tokens · {}", short_tokens(tokens(totals)), dollars(num(totals, "cost"), priced(totals)))
}

/// The key name `heat_step` steps by for a Rune key, if it is a heatmap step.
fn heat_key(key: &rune::Key) -> Option<&'static str> {
    use rune::Key;
    Some(match key {
        Key::Left => "ArrowLeft",
        Key::Right => "ArrowRight",
        Key::Up => "ArrowUp",
        Key::Down => "ArrowDown",
        Key::Home => "Home",
        Key::End => "End",
        _ => return None,
    })
}

/// The Activity heatmap (`UsageDialog.tsx`'s `Heatmap`): weeks as columns, one focusable cell a day, arrows step
/// between cells (a week sideways, a day vertically), the caption names the day stood on, and the Less/More scale
/// sits beside it. The last day is outlined, as the web outlines today.
fn heatmap(s: &State, by_day: &[Value]) -> Option<El> {
    let t = &s.theme;
    let days: Vec<awui_view::heatmap::HeatDay> = by_day
        .iter()
        .map(|d| awui_view::heatmap::HeatDay {
            day: d.get("day").and_then(Value::as_str).unwrap_or_default().to_string(),
            tokens: tokens(d.get("totals").unwrap_or(&Value::Null)),
            cost: num(d.get("totals").unwrap_or(&Value::Null), "cost"),
        })
        .collect();
    let metric = if s.usage.heat_cost { awui_view::heatmap::HeatMetric::Cost } else { awui_view::heatmap::HeatMetric::Tokens };
    let map = awui_view::heatmap::heatmap_cells(&days, metric);
    if map.cells.is_empty() {
        return None;
    }
    let active = s.usage.heat_active.map(|index| index.min(map.cells.len() - 1));
    let count = map.cells.len() as i64;
    // A sparse heatmap (under five weeks) stretches its cells to the dialog's width, as the web's does.
    let cell_w = if map.weeks < 5 && map.weeks > 0 {
        let root_w = rune::memo::layout_with("root", |r| r[2]).unwrap_or(900.0);
        let inner = (dialog_width(root_w) - 48.0).max(120.0);
        ((inner - (map.weeks as f32 - 1.0) * 3.0) / map.weeks as f32).clamp(14.0, 44.0)
    } else {
        14.0
    };
    let months = awui_view::heatmap::heat_months(&map.cells, 3);
    let head = row()
        .key("usage-heat-head")
        .w_full()
        .gap(12.0)
        .center_y()
        .child(section_title(t, "Activity"))
        .child(el().grow(1.0))
        .child(
            crate::settings_ui::segmented(t, "usage-heat-metric", &["Tokens", "Cost"], s.usage.heat_cost as usize, |s, i| {
                s.usage.heat_cost = i == 1;
            }),
        );
    let mut month_row = row().key("usage-heat-months").w_full().h(16.0).gap(3.0);
    let mut placed = 0f32;
    for m in &months {
        let at = m.col as f32 * (cell_w + 3.0);
        if at > placed {
            month_row = month_row.child(el().w(at - placed));
            placed = at;
        }
        month_row = month_row.child(text(m.label.clone()).font(theme::label()).color(t.muted).w(34.0).truncate());
        placed += 37.0;
    }
    let mut grid = col().key("usage-heat-grid").w_full().gap(3.0);
    for r in 0..7i64 {
        let mut row_els = row().key(format!("heat-row-{r}")).w_full().gap(3.0);
        for c in 0..map.weeks {
            let cell = map.cells.iter().find(|cell| cell.row == r && cell.col == c);
            match cell {
                Some(cell) => {
                    let index = map.cells.iter().position(|x| x.day == cell.day).unwrap_or(0);
                    let is_active = Some(index) == active;
                    let is_last = index == map.cells.len() - 1;
                    let label = day_text(&cell.day, by_day[index].get("totals").unwrap_or(&Value::Null));
                    let mut el = el()
                        .key(format!("heat-{}-{}", cell.day, metric_name(metric)))
                        .role("gridcell")
                        .label(label)
                        .focusable(true)
                        .size(cell_w, 14.0)
                        .radius(3.0)
                        .fill(heat_color(t, cell.level))
                        .on_press(move |s: &mut State| s.usage.heat_active = Some(index))
                        .on_key(move |s: &mut State, k: &rune::KeyEvent, _tx: &mut rune::Tx| {
                            let Some(name) = heat_key(&k.key) else { return false };
                            if let Some(to) = awui_view::heatmap::heat_step(index as i64, name, count) {
                                s.usage.heat_active = Some(to as usize);
                                return true;
                            }
                            false
                        });
                    if is_last {
                        el = el.border(1.5, t.text);
                    }
                    if is_active {
                        el = el.border(1.5, t.accent);
                    }
                    row_els = row_els.child(el);
                }
                None => {
                    row_els = row_els.child(el().key(format!("heat-empty-{r}-{c}")).size(cell_w, 14.0));
                }
            }
        }
        grid = grid.child(row_els);
    }
    let caption_text = active
        .and_then(|index| by_day.get(index))
        .map(|d| day_text(d.get("day").and_then(Value::as_str).unwrap_or_default(), d.get("totals").unwrap_or(&Value::Null)))
        .unwrap_or_else(|| "Hover or arrow to a day".to_string());
    let mut scale = row().key("usage-heat-scale").gap(3.0).center_y().child(text("Less".to_string()).font(theme::label()).color(t.muted));
    for level in 0..=4u8 {
        scale = scale.child(el().size(14.0, 14.0).radius(3.0).fill(heat_color(t, level)));
    }
    scale = scale.child(text("More".to_string()).font(theme::label()).color(t.muted));
    let caption = row()
        .key("usage-heat-caption")
        .w_full()
        .gap(12.0)
        .center_y()
        .child(text(caption_text).font(theme::label()).color(t.muted).truncate().grow(1.0))
        .child(scale);
    Some(
        col()
            .key("usage-heat")
            .w_full()
            .px(14.0)
            .pt(12.0)
            .pb(10.0)
            .gap(10.0)
            .radius(10.0)
            .fill(t.surface)
            .border(1.0, t.hairline())
            .child(head)
            .child(month_row)
            .child(grid)
            .child(caption),
    )
}

fn metric_name(metric: awui_view::heatmap::HeatMetric) -> &'static str {
    match metric {
        awui_view::heatmap::HeatMetric::Tokens => "tokens",
        awui_view::heatmap::HeatMetric::Cost => "cost",
    }
}

/// The Runway section (`UsageDialog.tsx`): the projection from recent active days, or why there is none, then each
/// plan window's own pace line.
fn runway_section(s: &State, report: &Value) -> El {
    let t = &s.theme;
    let planned_days: Vec<awui_view::usage::UsageDay> = report
        .get("byDay")
        .and_then(Value::as_array)
        .map(|days| {
            days.iter()
                .filter_map(|d| serde_json::from_value::<awui_view::usage::UsageDay>(d.clone()).ok())
                .collect()
        })
        .unwrap_or_default();
    let now = crate::wall_ms();
    let forecast = awui_view::forecast::runway(&planned_days, &awui_view::forecast::RunwayOptions { now: Some(now), ..Default::default() });
    let mut section = col().key("usage-runway").w_full().gap(6.0).child(section_title(t, "Runway"));
    match &forecast {
        Some(f) => {
            section = section
                .child(text(f.text.clone()).font(theme::body_medium_13()).color(t.text).wrap())
                .child(
                    text(format!(
                        "Projection from {} recent active days; not a provider quota or a promise. {} {} with no recorded usage were not treated as a zero-dollar allowance.",
                        f.days as u64,
                        f.quiet_days as u64,
                        if f.quiet_days == 1.0 { "day" } else { "days" }
                    ))
                    .font(theme::label())
                    .color(t.muted)
                    .wrap(),
                );
        }
        None => {
            section = section.child(
                text(format!(
                    "At least {} recent active days are needed for a projection. No costs or limits are inferred from model names.",
                    awui_view::forecast::RUNWAY_MIN_DAYS as u64
                ))
                .font(theme::label())
                .color(t.muted)
                .wrap(),
            );
        }
    }
    if let Some(pace) = crate::limits_ui::pace_lines(t, s.usage.limits.as_ref(), now) {
        section = section.child(pace);
    }
    section
}

/// A row with a bar: the label, the share of the largest in its list as a rounded bar, the figure and a quiet detail.
fn bar_row(t: &Theme, key: String, label: String, share: f32, ink: Color, value: String, detail: String) -> El { row().key(key).w_full().min_h(30.0).py(5.0).gap(10.0).center_y().child(text(label).font(theme::body_medium_13()).color(t.text).truncate().w(140.0)).child(el().grow(1.0).h(7.0).radius(999.0).fill(t.hover()).child(el().h(7.0).w_frac(share.clamp(0.0,1.0)).radius(999.0).fill(ink.alpha(0.75)))).child(text(value).font(TextStyle::new(13.0,600.0).lh(17.0)).color(t.text).align(Align::End)).child(text(detail).font(theme::label()).color(t.muted).w(60.0).align(Align::End)) }

/// One bar a day, stacked by harness in its colour, tallest scaled to the chart's height.
fn day_chart(s: &State, report: &Value, harnesses: &[Value]) -> El { let t = &s.theme; const H: f32 = 170.0; let report: awui_view::usage::UsageReport = serde_json::from_value(report.clone()).unwrap_or(awui_view::usage::UsageReport { by_day: Vec::new(), by_harness: Vec::new() }); let days = awui_view::usage::day_bars(&report); let every = if days.len() <= 7 { 1.0 } else if days.len() <= 30 { 5.0 } else { 15.0 }; let names: Vec<String> = days.iter().map(|day| day.day.clone()).collect(); let labels = awui_view::usage::day_labels(&names, every); let last = days.len().saturating_sub(1); let put = |bar: El, segment: Color, height: f32| { if height > 0.0 { bar.child(el().w_full().h(height.max(2.0)).fill(segment.alpha(0.8))) } else { bar } }; let bar_h = H - 21.0;
    let mut bars = row().key("usage-days").w_full().h(H).gap(3.0); for (i, day) in days.into_iter().enumerate() { let mut stack = col().key(format!("day-{i}-stack")).max_w(56.0).grow(1.0).min_w(0.0).h(bar_h).justify_end().radius(4.0).clip_rounded(4.0).hover(t.hover()); if day.segments.is_empty() { stack = stack.child(el().w_full().h(2.0).fill(t.hover())); } else { for segment in &day.segments { stack = put(stack, harness_hue(t,&segment.harness_id), segment.share as f32 * bar_h); } } let detail = format!("{}: {} tokens{}", day.day, short_tokens(day.total), if day.segments.len() > 1 { format!(" ({})", day.segments.iter().map(|segment| format!("{} {}", crate::inbox::harness_name(&segment.harness_id),short_tokens(segment.tokens))).collect::<Vec<_>>().join(", ")) } else { String::new() }); let mut column = col().key(format!("day-{i}")).grow(1.0).min_w(0.0).gap(5.0).role("button").label(detail).focusable(true).on_press(move |s: &mut State| s.usage.day_active = Some(i)).on_hover(move |s: &mut State| s.usage.day_active = Some(i)).child(stack); column = column.child(text(labels.get(i).and_then(|name| name.clone()).unwrap_or_default()).font(TextStyle::new(11.0,400.0).lh(16.0)).color(t.muted).truncate().align(if i == 0 { Align::Start } else if i == last { Align::End } else { Align::Center }).grow(1.0).min_w(0.0)); bars = bars.child(column); } let mut legend = row().key("usage-legend").w_full().gap(12.0).flex_wrap().mt(6.0); for h in harnesses { let id = h.get("harnessId").and_then(Value::as_str).unwrap_or("?"); legend = legend.child(row().key(format!("legend-{id}")).gap(6.0).center_y().child(el().size(9.0,9.0).radius(4.0).fill(harness_hue(t,id))).child(text(crate::inbox::harness_name(id).to_string()).font(TextStyle::new(12.0,400.0).lh(16.0)).color(t.text_2))); } let mut chart = col().key("usage-chart").w_full().pl(14.0).pr(14.0).pt(14.0).pb(10.0).radius(10.0).fill(t.surface).border(1.0,t.hairline()).child(bars).child(legend); if let Some(i) = s.usage.day_active { if let Some(day) = report.by_day.get(i) { let label = format!("{}: {} tokens{}", day.day, short_tokens(tokens_of(&day.totals)), if day.tokens_by_harness.len() > 1 { format!(" ({})", day.tokens_by_harness.iter().map(|(id,n)| format!("{} {}", crate::inbox::harness_name(id),short_tokens(*n))).collect::<Vec<_>>().join(", ")) } else { String::new() }); chart = chart.child(text(label).key("usage-day-detail").font(theme::label()).color(t.text_2).pt(8.0)); } } chart }

/// The report comparisons: two open columns on desktop, full-width rows on a phone.
fn split_rows(s: &State, report: &Value) -> Vec<El> {
    let t = &s.theme;
    let mut out = Vec::new();
    let harnesses = report.get("byHarness").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    if report.get("byDay").and_then(Value::as_array).is_some() {
        out.push(day_chart(s, report, harnesses));
    }
    let phone = crate::ui::window_width() <= 640.0;
        let mut split = if phone { col().key("usage-split").w_full().gap(26.0).items_start() } else { row().key("usage-split").w_full().gap(26.0).items_start() };
    for (title, key, values) in [("By harness", "usage-harnesses", harnesses), ("By model", "usage-models", report.get("byModel").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]))] {
        let mut list = col().key(key).grow(1.0).min_w(0.0).gap(8.0).child(section_title(t,title));
        if values.is_empty() { list = list.child(text("No calls in this range").font(theme::small()).color(t.muted)); }
        let top = values.iter().map(|row| tokens(row.get("totals").unwrap_or(&Value::Null))).fold(1.0f64,f64::max);
        for (i, row) in values.iter().enumerate() {
            let is_harness = key == "usage-harnesses";
            let id = row.get(if is_harness { "harnessId" } else { "model" }).and_then(Value::as_str).unwrap_or("?");
            let name = if is_harness { crate::inbox::harness_name(id).to_string() } else { id.to_string() };
            let tt = row.get("totals").unwrap_or(&Value::Null);
            let hue = if is_harness { harness_hue(t,id) } else { row.get("harnesses").and_then(Value::as_array).and_then(|v| v[0].as_str()).map_or(t.accent,|id| harness_hue(t,id)) };
            list = list.child(bar_row(t,format!("{}{}",if is_harness { "harness-" } else { "model-" },i),name,(tokens(tt)/top) as f32,hue,short_tokens(tokens(tt)),dollars(num(tt,"cost"),priced(tt))));
        }
        split = split.child(list);
    }
    out.push(split);
    out
}

/// CSS grid in `usage-cards`: two equal columns on a narrow body, one per figure on a wide one.
fn summary_row(t: &Theme, totals: &Value, range: usize) -> El {
    let share = cache_share(totals);
    let cache = share.map(|c| format!("{c:.0}%")).unwrap_or_else(|| "—".into());
    let calls = num(totals, "calls") as u64;
    let unpriced = num(totals, "unpriced") as u64;
    let cards = [
        summary_card(t, "tokens", "Tokens", short_tokens(tokens(totals)), format!("{calls} model {}", if calls == 1 { "call" } else { "calls" }), t.accent),
        summary_card(t, "output", "Output", short_tokens(num(totals, "output")), format!("{} fresh input", short_tokens(num(totals, "input"))), t.muted),
        summary_card(t, "cache", "From cache", cache, format!("{} input tokens", short_tokens(num(totals, "cachedInput"))), if share.is_some_and(|v| v >= 50.0) { t.ok } else { t.muted }),
        summary_card(t, "cost", "Cost", dollars(num(totals, "cost"), priced(totals)), if unpriced > 0 { format!("{unpriced} {} not priced", if unpriced == 1 { "call" } else { "calls" }) } else { "every call priced".to_string() }, t.muted),
        summary_card(t, "chats", "Chats", num(totals, "sessions").to_string(), format!("with calls in {range} days"), t.muted),
    ];
    let cols = if crate::ui::window_width() <= 640.0 { 2 } else { 5 };
    let mut grid = col().key("usage-cards").w_full().gap(10.0);
    for (row_index, chunk) in cards.chunks(cols).enumerate() {
        let mut line = row().w_full().gap(10.0);
        for card in chunk { line = line.child(card.clone()); }
        if chunk.len() < cols { line = line.child(el().grow(1.0)); }
        grid = grid.child(line);
        let _ = row_index;
    }
    grid
}

fn body(s: &State) -> El {
    let t = &s.theme;
    let mut column = col().key("usage-report").w_full().gap(16.0);
    if let Some(panel) = crate::limits_ui::panel(t, s.usage.limits.as_ref(), crate::wall_ms()) {
        column = column.child(panel);
    }
    if let Some(error) = &s.usage.error {
        return column.child(text(format!("Usage could not be read: {error}")).font(theme::small()).color(t.danger).wrap());
    }
    let Some(report) = &s.usage.report else {
        return column.child(text(if s.usage.loading { "Reading the sessions…" } else { "Nothing to show yet." }).font(theme::small()).color(t.muted));
    };
    let totals = report.get("totals").unwrap_or(&Value::Null);
    column = column.child(summary_row(t, totals, RANGES[s.usage.range.min(2)] as usize));
    if let Some(days) = report.get("byDay").and_then(Value::as_array) {
        if let Some(heat) = heatmap(s, days) {
            column = column.child(heat);
        }
    }
    column = column.child(runway_section(s, report));
    for row in split_rows(s, report) { column = column.child(row); }
    if let Some(list) = report.get("top").and_then(Value::as_array).filter(|l| !l.is_empty()) {
        let mut card = col().key("usage-top").w_full().radius(12.0).clip_rounded(12.0).fill(crate::context_ui::face(t)).border(1.0, t.hairline());
        let shown = list.len().min(6);
        for (i, entry) in list.iter().take(6).enumerate() {
            let session = entry.get("session").cloned().unwrap_or(Value::Null);
            let title = session.get("title").and_then(Value::as_str).unwrap_or("Untitled").to_string();
            let tt = entry.get("totals").unwrap_or(&Value::Null);
            let open_id = session.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            let mut line = row()
                .key(format!("top-{i}"))
                .role("button")
                .label(format!("Open {title}"))
                .focusable(true)
                .w_full()
                .h(44.0)
                .px(14.0)
                .gap(12.0)
                .center_y()
                .hover(t.hover())
                .on_press(move |s: &mut State| {
                    s.usage.open = false;
                    if !open_id.is_empty() {
                        s.open_session_row(&open_id);
                    }
                })
                .child(text(title.clone()).font(theme::body_medium_13()).color(t.text).truncate().grow(1.0))
                .child(text(short_tokens(tokens(tt))).font(theme::mono_small()).color(t.text_2))
                .child(text(dollars(num(tt, "cost"), priced(tt))).font(theme::label()).color(t.muted).w(64.0).align(Align::End));
            if i + 1 < shown {
                line = line.child(el().w_full().absolute(0.0, 43.0).h(1.0).fill(t.hairline()));
            }
            card = card.child(line);
        }
        column = column.child(section_title(t, "Chats that used the most")).child(card);
    }
    let mut foot = "Read from the harnesses' own session files, never by starting one.".to_string();
    if let Some(unreadable) = report.get("unreadable").and_then(Value::as_array).filter(|l| !l.is_empty()) {
        let names: Vec<_> = unreadable.iter().filter_map(Value::as_str).map(crate::inbox::harness_name).collect();
        foot.push_str(&format!(" {} {} sessions in a database of its own, so {} calls are not counted.", names.join(", "), if names.len() == 1 { "keeps" } else { "keep" }, if names.len() == 1 { "its" } else { "their" }));
    }
    if report.get("truncated").and_then(Value::as_bool).unwrap_or(false) {
        let scanned = report.get("scanned").and_then(Value::as_u64).unwrap_or(0);
        let total = report.get("total").and_then(Value::as_u64).unwrap_or(0);
        foot.push_str(&format!(" Stopped after {scanned} of {total} chats to stay quick."));
    }
    column = column.child(text(foot).key("usage-foot").font(theme::label()).color(t.muted).wrap());
    column
}

/// The dialog's width at a window width: capped at 900, and never wider than the window it sits in.
fn dialog_width(window_w: f32) -> f32 {
    if window_w < 560.0 {
        (window_w - 24.0).max(280.0)
    } else {
        (window_w - 64.0).clamp(520.0, 900.0)
    }
}

/// The overlay: the dim, and the room over it.
pub fn dialog(s: &State, window: (f32, f32)) -> El {
    let t = &s.theme;
    let w = dialog_width(window.0);
    let h = (window.1 - 64.0).clamp(320.0, 760.0);
    let refresh = icon_button("usage-refresh", icons::REFRESH, "Refresh usage", t.muted, t)
        .label("Refresh usage · Refresh plan limits and usage")
        .on_press(|s: &mut State| s.refresh_usage());
    let close = icon_button("usage-close", icons::X, "Close usage", t.muted, t).on_press(|s: &mut State| s.usage.open = false);
    let range = crate::settings_ui::segmented(t, "usage-range", &["7 days", "30 days", "90 days"], s.usage.range.min(2), |s, i| s.set_usage_range(i));
    // At phone widths the range takes its own row under the title row, so Refresh and Close stay
    // right-aligned beside the title instead of wrapping down the left edge.
    let head = if w < 560.0 {
        col()
            .key("usage-head")
            .w_full()
            .child(
                row()
                    .key("usage-title-row")
                    .w_full()
                    .h(52.0)
                    .px(20.0)
                    .gap(12.0)
                    .center_y()
                    .child(text("Usage").font(theme::title()).color(t.text))
                    .child(el().grow(1.0))
                    .child(refresh)
                    .child(close),
            )
            .child(row().key("usage-range-row").w_full().px(20.0).pb(12.0).justify_end().child(range))
    } else {
        row()
            .key("usage-head")
            .w_full()
            .h(56.0)
            .px(20.0)
            .gap(12.0)
            .center_y()
            .child(text("Usage").font(theme::title()).color(t.text))
            .child(el().grow(1.0))
            .child(range)
            .child(refresh)
            .child(close)
    };
    let room = col()
        .key("usage-room")
        .w(w)
        .h(h)
        .radius(14.0)
        .clip_rounded(14.0)
        .fill(t.card())
        .border(1.0, t.hairline())
        .shadow(2.0, 6.0, t.shadow_near()).shadow(16.0, 40.0, t.shadow_far())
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
        .fill(Color::p3(0.0, 0.0, 0.0).alpha(0.40))
        .backdrop_blur(6.0)
        .on_press(|s: &mut State| s.usage.open = false)
        .child(room)
}

/// A report the stills draw when no server is behind the window: two weeks of use by three harnesses.
pub fn sample() -> Value {
    let day = |i: u32, a: f64, b: f64, c: f64| {
        let total = a + b + c;
        // Thirty days ending 2026-12-14, so the heatmap draws its five weeks at cell size.
        let (month, dom) = if 15 + i <= 30 { (11, 15 + i) } else { (12, 15 + i - 30) };
        serde_json::json!({
            "day": format!("2026-{month:02}-{dom:02}"),
            "totals": { "input": total * 0.55, "cachedInput": total * 0.35, "cacheWrite": 0.0, "output": total * 0.10, "cost": total / 1e6 * 3.0, "calls": 12, "unpriced": 0 },
            "tokensByHarness": { "claude": a, "pi": b, "opencode": c },
        })
    };
    let days: Vec<Value> = (0..30).map(|i| day(i, 400_000.0 * f64::from(1 + i % 4), 150_000.0 * f64::from(1 + (i * 3) % 5), 90_000.0 * f64::from(i % 3))).collect();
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
            { "session": { "id": "session-sample-1", "harnessId": "claude", "workspaceId": "ws-sample", "title": "Port the Settings dialog to Rune", "updatedAt": "2026-12-13T10:00:00.000Z" }, "totals": { "input": 1_900_000.0, "cachedInput": 1_000_000.0, "cacheWrite": 0.0, "output": 200_000.0, "cost": 8.2, "calls": 60, "unpriced": 0 } },
            { "session": { "id": "session-sample-2", "harnessId": "pi", "workspaceId": "ws-sample", "title": "Split the sans-IO client crate", "updatedAt": "2026-12-12T10:00:00.000Z" }, "totals": { "input": 900_000.0, "cachedInput": 500_000.0, "cacheWrite": 0.0, "output": 90_000.0, "cost": 3.1, "calls": 40, "unpriced": 0 } },
        ],
        "truncated": true, "scanned": 42, "total": 57,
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
        assert_eq!(short_tokens(12_400.0), "12k", "past ten thousand the web drops the tenth");
        assert_eq!(dollars(1_204.4, true), "$1,204");
    }

    #[test]
    fn the_cache_share_counts_cached_input_over_all_input() {
        // A cache write is not a read from the cache, so it stays out of the share, as the web counts it.
        let totals = serde_json::json!({ "input": 50.0, "cachedInput": 50.0, "cacheWrite": 100.0 });
        assert_eq!(cache_share(&totals), Some(50.0));
        assert_eq!(cache_share(&serde_json::json!({})), None);
    }
}
