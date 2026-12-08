//! Pure chat deep-link keys and URLs (`src/web/chat-link.ts`). The session id is the stable half once the harness has
//! assigned one; before that, the live chat id identifies the link. Network resolution and session opening stay with a
//! host client and are intentionally not represented here.

use crate::prompt_link::encode_uri_component;
use serde::{Deserialize, Serialize};

/// The two ids a live chat may carry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatLinkIds { pub chat_id: String, pub session_id: Option<String> }

/// The stable key: the session id once assigned, else the chat id.
pub fn chat_link_key(chat: &ChatLinkIds) -> &str { chat.session_id.as_deref().unwrap_or(&chat.chat_id) }

/// The URL a copied link opens: the web app's chat hash grammar.
pub fn chat_link(origin: &str, key: &str) -> String { format!("{origin}/#chat={}", encode_uri_component(key)) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prefers_the_session_and_preserves_the_live_id_before_it_exists() {
        assert_eq!(chat_link_key(&ChatLinkIds { chat_id: "live-1".into(), session_id: Some("omp/abc".into()) }), "omp/abc");
        assert_eq!(chat_link_key(&ChatLinkIds { chat_id: "live-1".into(), session_id: None }), "live-1");
        assert_eq!(chat_link("http://127.0.0.1:4783", "omp/abc #1"), "http://127.0.0.1:4783/#chat=omp%2Fabc%20%231");
    }
}
