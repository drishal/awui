//! Usage-limit offer decisions shared by both native clients. The server owns the action and its
//! side effects; this module only decides what a card may offer against the current clock.

use crate::model::Notice;

/// What a usage-limit card shows. The wait action exists only before a known reset.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FallbackCard {
    pub id: String,
    pub target: String,
    pub can_wait: bool,
    /// When the limit resets, or that no reset is known.
    pub message: String,
}

/// The offer on a notice, or `None` when the server made it an ordinary notice again.
pub fn card(notice: &Notice, now: f64) -> Option<FallbackCard> {
    let offer = notice.fallback.as_ref()?;
    let can_wait = offer.resets_at.is_some_and(|reset| reset as f64 > now);
    Some(FallbackCard {
        id: notice.id.clone(),
        target: offer.target.clone(),
        can_wait,
        message: match crate::limit_words::resets_in(offer.resets_at.map(|at| at as f64), now) {
            Some(when) if can_wait => format!("The limit resets {when}."),
            _ => "No upcoming reset time is known.".into(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Notice;

    fn offer(resets_at: Option<i64>) -> Notice {
        Notice {
            id: "fallback:1".into(), level: "info".into(), text: "Usage limit reached".into(), title: None, detail: None, detail_markdown: false, chat_id: None,
            budget_bot: None, budget_room: None, bring_back: false, earlier: false,
            fallback: Some(awui_client::FallbackOffer { target: "Claude".into(), resets_at }),
        }
    }

    #[test]
    fn the_wait_choice_expires_with_its_known_reset() {
        assert_eq!(card(&offer(Some(2000)), 1999.0).unwrap().can_wait, true);
        assert_eq!(card(&offer(Some(2000)), 2000.0).unwrap().can_wait, false);
        assert_eq!(card(&offer(None), 0.0).unwrap().message, "No upcoming reset time is known.");
        assert_eq!(card(&offer(Some(7_500_000)), 0.0).unwrap().message, "The limit resets in 2h 5m.");
        assert!(card(&Notice { fallback: None, ..offer(Some(2000)) }, 0.0).is_none());
    }
}
