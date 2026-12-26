//! The terminal's usage-limit offer, drawn in the request's place above the input. `y` continues with the offered target; `n` waits while the known reset is in the future.
//! The blocking call follows the terminal's existing approval transport; a refusal stays in place.

use awui_view::model::Notice;
use crate::text::{Cell, bold, span, wrap};
use crate::theme::Role;

/// Render the offer against the current wall clock, never as a normal pending-request approval.
pub fn rows(notice: &Notice, width: usize, now: i64) -> Vec<Vec<Cell>> {
    let Some(model) = awui_view::fallback::card(notice, now as f64) else { return Vec::new() };
    let mut out = vec![vec![bold("Usage limit reached", Role::Warn)]];
    out.extend(wrap(&[span(&model.message, Role::Text)], width));
    out.push(Vec::new());
    // Beside each other where they fit; a key never parts from its words.
    let (go, wait) = (format!("y continue with {}", model.target), "n wait for the reset");
    let keys = if !model.can_wait { vec![go] } else if crate::text::width(&go) + 3 + wait.len() <= width { vec![format!("{go}   {wait}")] } else { vec![go, wait.into()] };
    for line in keys { out.extend(wrap(&crate::sheet::hints(&line), width)); }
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
    fn the_offer_names_its_keys_and_drops_waiting_once_the_reset_has_passed() {
        for width in [40, 120] {
            let frame = rows(&notice(Some(3_601_000)), width, 1000);
            assert!(frame.iter().all(|row| crate::text::width(&visible(std::slice::from_ref(row))) <= width));
            let frame = visible(&frame);
            assert!(frame.starts_with("Usage limit reached\n") && frame.contains("The limit resets in 1h 0m."), "{width}: {frame}");
            assert!(frame.contains("y continue with Claude") && frame.contains("n wait"), "{width}: {frame}");
        }
        let expired = visible(&rows(&notice(Some(1000)), 60, 1000));
        assert!(expired.contains("No upcoming reset time is known.") && !expired.contains("n wait"), "{expired}");
    }
}
