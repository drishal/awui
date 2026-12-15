//! Plan limits (`LimitsMeter.tsx`, `limits.ts`, `forecast.ts`): a card per account at the top of the Usage dialog,
//! a bar per window with its level, percent and reset words, the pace line, and the errors under them. Every figure
//! comes from `GET /api/limits` through `awui_view`'s ports (`limit_words`, `forecast`); nothing is summed or inferred.

use rune::{Align, Color, El, col, el, row, text};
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

/// One account's card: its name (and plan, and the limited flag), then a row per window.
fn account_card(t: &Theme, account: &awui_view::forecast::LimitDetailAccount, raw: &awui_view::usage::LimitAccount, now: f64) -> El {
    let mut head = row()
        .key(format!("limits-name-{}", account.id))
        .w_full()
        .gap(8.0)
        .center_y()
        .child(text(account.name.clone()).font(theme::body_medium_13()).color(t.text).truncate().grow(1.0));
    if let Some(plan) = &raw.plan {
        head = head.child(
            el()
                .key("plan")
                .px(8.0)
                .h(20.0)
                .radius(10.0)
                .center()
                .fill(t.hover())
                .child(text(plan.clone()).font(theme::label()).color(t.muted)),
        );
    }
    if account.limited {
        head = head.child(
            el()
                .key("limited")
                .px(8.0)
                .h(20.0)
                .radius(10.0)
                .center()
                .fill(t.danger.alpha(0.16))
                .child(text("limited".to_string()).font(theme::label()).color(t.danger)),
        );
    }
    let mut card = col()
        .key(format!("limits-account-{}", account.id))
        .grow(1.0)
        .min_w(0.0)
        .padding(14.0)
        .gap(10.0)
        .radius(12.0)
        .fill(crate::context_ui::face(t))
        .border(1.0, if account.limited { t.danger.alpha(0.5) } else { t.hairline() })
        .child(head);
    for (i, window) in account.windows.iter().enumerate() {
        let raw_window = raw.windows.get(i);
        let used = raw_window.and_then(|w| w.used);
        let resets = raw_window.and_then(|w| w.resets_at);
        let pct = awui_view::limit_words::percent(used);
        let mut line = row()
            .key(format!("limits-window-{}-{i}", account.id))
            .w_full()
            .gap(10.0)
            .center_y()
            .flex_wrap()
            .child(text(window.label.clone()).font(theme::label()).color(t.muted).w(64.0).truncate())
            .child(
                el()
                    .key("bar")
                    .role("meter")
                    .label(format!("{} {}", account.name, window.label))
                    .grow(1.0)
                    .h(8.0)
                    .radius(4.0)
                    .fill(t.hover())
                    .child(el().h(8.0).w_frac(used.unwrap_or(0.0).clamp(0.0, 1.0) as f32).radius(4.0).fill(level_fill(t, &window.level))),
            )
            .child(text(pct).font(theme::mono_small()).color(t.text).w(40.0).align(Align::End));
        if let Some(at) = resets {
            let words = awui_view::limit_words::resets_in(Some(at), now).unwrap_or_default();
            let exact = window.reset.clone().unwrap_or_default();
            line = line.child(
                text(format!("resets {words}"))
                    .font(theme::label())
                    .color(t.muted)
                    .label(format!("resets {exact}")),
            );
        }
        card = card.child(line);
        if let Some(pace) = &window.pace {
            card = card.child(
                text(pace.text.clone())
                    .key("pace")
                    .font(theme::label())
                    .color(t.muted)
                    .label(format!("{}. Calculated only from this window's reported usage and resetsAt; never converted from session tokens.", pace.text))
                    .wrap(),
            );
        }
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
    let mut grid = row().key("limits-grid").w_full().gap(12.0).flex_wrap();
    for (account, raw) in detail.iter().zip(parsed.accounts.iter()) {
        grid = grid.child(account_card(t, account, raw, now));
    }
    let mut section = col()
        .key("usage-limits")
        .w_full()
        .gap(12.0)
        .child(text("Plan limits".to_string()).font(theme::heading()).color(t.text_2))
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
