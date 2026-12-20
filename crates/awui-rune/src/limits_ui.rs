//! Plan limits (`LimitsMeter.tsx`, `limits.ts`, `forecast.ts`): a card per account at the top of the Usage dialog,
//! a bar per window with its level, percent and reset words, the pace line, and the errors under them. Every figure
//! comes from `GET /api/limits` through `awui_view`'s ports (`limit_words`, `forecast`); nothing is summed or inferred.

use rune::{Align, Color, El, TextStyle, col, el, row, text};
use serde_json::Value;

use crate::theme::{self, Theme};

/// The limits report as the ported modules read it; a malformed report is no panel.
fn input(limits: &Value) -> Option<awui_view::usage::UsageLimitsInput> {
    serde_json::from_value(limits.clone()).ok()
}

fn level_fill(t: &Theme, level: &str) -> Color {
    match level {
        "full" => t.danger,
        "warn" => t.warn,
        _ => t.ok,
    }
}
/// Reset copy sits on the web's 11px/1.5 line-height, unlike the usual 12px subline.
fn reset_font() -> TextStyle { TextStyle::new(11.0, 400.0).lh(16.5) }

/// One account's card: its name (and plan, and the limited flag), then a row per window.
fn account_card(t: &Theme, account: &awui_view::forecast::LimitDetailAccount, raw: &awui_view::usage::LimitAccount, now: f64) -> El {
    let mut head = row()
        .key(format!("limits-name-{}", account.id))
        .w_full()
        .gap(6.0)
        .center_y()
        .child(text(account.name.clone()).font(TextStyle::new(13.0,600.0).lh(18.0)).color(t.text_2).truncate().grow(1.0));
    if let Some(plan) = &raw.plan {
        head = head.child(
            el()
                .key("plan")
                .px(5.0)
                .radius(4.0)
                .fill(t.hover())
                .child(text(plan.clone()).font(theme::label()).color(t.muted)),
        );
    }
    if account.limited {
        head = head.child(
            el()
                .key("limited")
                .px(5.0)
                .radius(4.0)
                .center()
                .fill(t.hover())
                .child(text("limited".to_string()).font(theme::label()).color(t.danger)),
        );
    }
    let mut card = col()
        .key(format!("limits-account-{}", account.id))
        .grow(1.0)
        .min_w(210.0)
        .pt(10.0).px(12.0).pb(11.0)
        .gap(2.0)
        .radius(12.0)
        // .is-surface's quiet well, not a second bright dashboard card.
        .fill(theme::srgb_mix(t.bg, t.text, if t.raise_mix > 0.0 { 0.06 } else { 0.02 }))
        .border(1.0, if account.limited { theme::srgb_mix(t.hairline(), t.danger, 0.45) } else { t.hairline() })
        .child(head);
    card = crate::ui::glass_rim(card, t);
    for (i, window) in account.windows.iter().enumerate() {
        let raw_window = raw.windows.get(i);
        let used = raw_window.and_then(|w| w.used);
        let resets = raw_window.and_then(|w| w.resets_at);
        let pct = awui_view::limit_words::percent(used);
        let mut line = col()
            .key(format!("limits-window-{}-{i}", account.id))
            .w_full()
            .mt(8.0)
            .gap(4.0)
            .child(row().w_full().gap(8.0).center_y()
                .child(text(window.label.clone()).font(TextStyle::new(12.0, 400.0).lh(18.0)).color(t.text_2).truncate().grow(1.0).min_w(0.0))
                .child(text(pct).font(TextStyle::new(12.0,400.0).lh(18.0)).color(t.muted).align(Align::End)));
        line = line.child(
            el()
                .key(format!("limits-window-{}-{i}-bar", account.id))
                .role("meter")
                .label(format!("{} {}", account.name, window.label))
                .w_full()
                .h(5.0)
                .radius(4.0)
                .fill(t.hover())
                .child(el().h(5.0).w_frac(used.unwrap_or(0.0).clamp(0.0, 1.0) as f32).radius(4.0).fill(level_fill(t, &window.level))),
        );
        if let Some(at) = resets {
            let words = awui_view::limit_words::resets_in(Some(at), now).unwrap_or_default();
            let exact = window.reset.clone().unwrap_or_default();
            line = line.child(
                text(format!("resets {words}"))
                    .key(format!("limits-reset-{}-{i}", account.id))
                    .font(reset_font())
                    .color(t.muted)
                    .label(format!("resets {exact}")),
            );
        }
        if let Some(pace) = &window.pace {
            // A separate text row, rather than a wrapping sibling of the meter.
            line = line.child(
                text(pace.text.clone())
                    .key(format!("limits-pace-{}-{i}", account.id))
                    .font(TextStyle::new(12.0,400.0).lh(18.0))
                    .color(t.muted)
                    .label(format!("{}. Calculated only from this window's reported usage and resetsAt; never converted from session tokens.", pace.text))
                    .wrap(),
            );
        }
        card = card.child(line);
    }
    card
}

/// The Plan limits section, or nothing while there are no accounts and no errors (the web's empty rule).
pub fn panel(t: &Theme, limits: Option<&Value>, now: f64) -> Option<El> {
    let limits = limits?;
    let parsed = input(limits)?;
    if parsed.accounts.is_empty() && parsed.errors.is_empty() {
        return None;
    }
    let detail = awui_view::forecast::limits_detail(&parsed, now);
    let mut grid = row().key("limits-grid").w_full().gap(10.0).flex_wrap();
    for (account, raw) in detail.iter().zip(parsed.accounts.iter()) {
        grid = grid.child(account_card(t, account, raw, now));
    }
    let mut section = col()
        .key("usage-limits")
        .w_full()
        .gap(8.0)
        .child(text("PLAN LIMITS".to_string()).font(theme::label()).color(t.muted))
        .child(grid);
    for error in &parsed.errors {
        section = section.child(
            text(error.clone())
                .key(format!("limits-error-{error}"))
                .font(theme::label())
                .color(t.warn)
                .wrap(),
        );
    }
    Some(section)
}

/// The pace lines the web lists under the runway: each window that has a pace and a reset says so in one line.
pub fn pace_lines(t: &Theme, limits: Option<&Value>, now: f64) -> Option<El> {
    let parsed = input(limits?)?;
    let mut list = col().key("usage-pace-list").w_full().gap(4.0);
    let mut any = false;
    for account in &parsed.accounts {
        for window in &account.windows {
            let (Some(pace), Some(resets)) = (awui_view::forecast::limit_pace(window, now), window.resets_at) else { continue };
            any = true;
            list = list.child(
                row()
                    .key(format!("pace-{}-{}", account.id, window.label))
                    .w_full()
                    .gap(8.0)
                    .child(text(format!("{} · {}:", account.source, window.label)).font(theme::body_medium_13()).color(t.text))
                    .child(
                        text(format!("{}; resets {}.", pace.text, awui_view::forecast::reset_exact(resets, now)))
                            .font(theme::label())
                            .color(t.muted)
                            .label("Uses this provider window's own used percentage and reset time. Session tokens are not converted into quota.")
                            .wrap(),
                    ),
            );
        }
    }
    any.then_some(list)
}

/// A report the stills draw when no server is behind the window.
pub fn sample() -> Value {
    let now = crate::wall_ms();
    serde_json::json!({
        "accounts": [{
            "id": "claude", "source": "Claude Code", "provider": "anthropic", "plan": "Max",
            "limited": false, "at": now,
            "windows": [
                { "label": "5 hours", "used": 0.36, "resetsAt": now + 2.0 * 3_600_000.0 },
                { "label": "7 days", "used": 0.74, "resetsAt": now + 3.0 * 86_400_000.0 },
            ],
        }],
        "errors": [],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_report_draws_no_panel_and_errors_do() {
        let t = Theme::dark();
        let now = crate::wall_ms();
        assert!(panel(&t, None, now).is_none());
        assert!(panel(&t, Some(&serde_json::json!({"accounts": [], "errors": []})), now).is_none());
        assert!(panel(&t, Some(&serde_json::json!({"accounts": [], "errors": ["omp is signed out"]})), now).is_some());
        assert!(panel(&t, Some(&sample()), now).is_some());
    }
}
