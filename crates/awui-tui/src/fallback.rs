//! The terminal's usage-limit offer, drawn with the approval card's rounded border and one-cell
//! inset. `y` continues with the offered target; `n` waits while the known reset is in the future.
//! The blocking call follows the terminal's existing approval transport; a refusal stays in place.

use awui_view::model::Notice;
use crate::text::{Cell, span};
use crate::theme::Role;
use crate::turn_cards::card_row;

/// Render the offer against the current wall clock, never as a normal pending-request approval.
pub fn rows(notice: &Notice, width: usize, now: i64) -> Vec<Vec<Cell>> {
    let Some(model) = awui_view::fallback::card(notice, now as f64) else { return Vec::new() };
    let inner = width.saturating_sub(4);
    let mut out = vec![card_row(&[], width, Some(true))];
    for (text, role) in [("⚠ Usage limit reached", Role::Warn)] {
        for line in crate::text::wrap(&[span(text, role)], inner) {
            let mut content = vec![span("  ", Role::SurfaceMuted)];
            content.extend(line);
            out.push(card_row(&crate::turn_cards::fit(content, "", inner), width, None));
        }
    }
    for line in crate::text::wrap(&[span(&model.message, Role::SurfaceMuted)], inner) {
        let mut content = vec![span("  ", Role::SurfaceMuted)];
        content.extend(line);
        out.push(card_row(&crate::turn_cards::fit(content, "", inner), width, None));
    }
    let choices = if model.can_wait { format!("y Continue with {}   n Wait until reset", model.target) } else { format!("y Continue with {}", model.target) };
    let pieces = [Some(span(&format!("y Continue with {}", model.target), Role::SurfaceText)), model.can_wait.then(|| span("n Wait until reset", Role::SurfaceText))];
    for piece in pieces.into_iter().flatten() {
        let joined = crate::text::wrap(&[piece], inner.saturating_sub(1));
        for line in joined {
            let mut content = vec![span("  ", Role::SurfaceMuted)];
            content.extend(line);
            out.push(card_row(&crate::turn_cards::fit(content, "", inner), width, None));
        }
    }
    out.push(card_row(&[], width, Some(false)));
    out
}

/// The latest offer in the transcript, matching the ambient notice's place after its turn.
pub fn pending(folded: &awui_view::fold::Folded) -> Option<&Notice> {
    folded.turns.iter().rev().flat_map(|turn| turn.after.iter().chain(&turn.errors)).find(|notice| notice.fallback.is_some())
}

/// One decision through the same client as an approval, never through the request answer route.
pub fn answer(app: &mut crate::app::App, action: &str) {
    let Some(session) = app.session.as_ref() else { return };
    let Some(notice) = app.folded.as_ref().and_then(pending).cloned() else { return };
    match app.client.fallback(&session.chat_id, &notice.id, action) {
        Ok(answer) => {
            if let Some(chat_id) = answer.chat_id {
                match awui_view::session::Session::open(&app.base, &chat_id) {
                    Ok(session) => app.set_session(session),
                    Err(error) => app.notice = format!("Could not open the continued chat: {error}"),
                }
            }
        }
        Err(error) => app.notice = format!("Could not answer the usage-limit offer: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notice(resets_at: Option<i64>) -> Notice {
        Notice {
            id: "fallback:1".into(), level: "info".into(), text: "Usage limit reached".into(), title: None, detail: None, detail_markdown: false, chat_id: None,
            budget_bot: None, budget_room: None, bring_back: false, earlier: false,
            fallback: Some(awui_client::FallbackOffer { target: "Claude · acme/sonnet".into(), resets_at }),
        }
    }

    fn visible(rows: &[Vec<Cell>]) -> String { rows.iter().map(|row| row.iter().map(|cell| cell.text.as_str()).collect::<String>()).collect::<Vec<_>>().join("\n") }

    #[test]
    fn framed_at_sixty_and_one_twenty_columns_without_text_on_the_border() {
        for width in [60, 120] {
            let frame = visible(&rows(&notice(Some(3_601_000)), width, 1000));
            assert!(frame.contains("⚠ Usage limit reached"));
            assert!(frame.contains("y Continue with Claude · acme/sonnet") && frame.contains("n Wait until reset"));
            assert!(frame.contains("The limit resets in 1h 0m."), "{width}: {frame}");
            assert_eq!(frame.lines().count(), 6, "{width}: {frame}");
            assert!(frame.lines().all(|line| crate::text::width(line) == width), "{width}: {frame}");
            assert!(frame.lines().nth(1).unwrap().starts_with("│  ⚠"), "the header is one cell inside the border");
        }
        let expired = visible(&rows(&notice(Some(1000)), 60, 1000));
        assert!(expired.contains("No upcoming reset time is known."));
        assert!(!expired.contains("n Wait until reset"));
    }
}
