//! The suggested next prompt as a native composer draws it: when the chat's snapshot has one to offer, and which one the person
//! put away. The box itself (empty, nothing attached, no menu, no dictation) is each client's to know. The web's twin is the
//! `suggested` rule in `Composer.tsx`.

use std::collections::HashMap;

use serde_json::Value;

/// The suggestions put away with Escape, by chat: the same words are not offered again there, the next ones are.
#[derive(Clone, Debug, Default)]
pub struct Declined(HashMap<String, String>);

impl Declined {
    pub fn put_away(&mut self, chat: &Value) {
        if let (Some(id), Some(text)) = (chat["chatId"].as_str(), chat["suggestion"].as_str()) { self.0.insert(id.into(), text.into()); }
    }

    /// What a resting chat offers in its empty composer: nothing while it runs, asks, or once put away.
    pub fn offered<'a>(&self, chat: &'a Value) -> Option<&'a str> {
        let text = chat["suggestion"].as_str().filter(|text| !text.is_empty())?;
        let resting = chat["status"] == "idle" && chat["pending"].as_array().is_none_or(Vec::is_empty);
        let declined = chat["chatId"].as_str().and_then(|id| self.0.get(id)).is_some_and(|declined| declined == text);
        (resting && !declined).then_some(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_resting_chat_offers_its_suggestion_until_it_is_put_away() {
        let mut declined = Declined::default();
        let chat = |status: &str, text: Value| json!({"chatId":"a","status":status,"pending":[],"suggestion":text});
        assert_eq!(declined.offered(&chat("idle", json!("run the tests"))), Some("run the tests"));
        assert_eq!(declined.offered(&chat("running", json!("run the tests"))), None);
        assert_eq!(declined.offered(&chat("idle", Value::Null)), None);
        assert_eq!(declined.offered(&json!({"chatId":"a","status":"idle","pending":[{"id":"q"}],"suggestion":"run the tests"})), None);
        declined.put_away(&chat("idle", json!("run the tests")));
        assert_eq!(declined.offered(&chat("idle", json!("run the tests"))), None);
        assert_eq!(declined.offered(&chat("idle", json!("commit this"))), Some("commit this"));
        assert_eq!(declined.offered(&json!({"chatId":"b","status":"idle","pending":[],"suggestion":"run the tests"})), Some("run the tests"));
    }
}
