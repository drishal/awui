//! The composer's attached images, per chat, held in memory (`src/web/draft-images.ts`). The text draft
//! lives in storage and survives a tab switch; images do not, because they are megabytes of base64 and
//! do not belong in localStorage: a small map is enough, and it is dropped on reload.
//! The TS module's map is module-global; here the host owns a `DraftImages` value, so a native client
//! scopes it to its own lifetime (a window, a session) instead of a process-wide singleton.

use std::collections::HashMap;

use crate::images::PendingImage;

/// How many chats keep their draft images in memory.
pub const CHATS: usize = 4;

/// chatId → its images, with least-recently-used order tracked separately.
#[derive(Debug, Default)]
pub struct DraftImages {
    by_chat: HashMap<String, Vec<PendingImage>>,
    /// Chat ids, least recently used first. Every id in `by_chat` appears exactly once.
    order: Vec<String>,
}

impl DraftImages {
    /// An empty map, as on a fresh load.
    pub fn new() -> Self { Self::default() }

    /// The images the composer had for this chat, as they were left. Reading touches the chat,
    /// making it the most recently used.
    pub fn draft_images(&mut self, chat_id: &str) -> Vec<PendingImage> {
        let Some(images) = self.by_chat.get(chat_id) else { return Vec::new() };
        let images = images.clone();
        self.touch(chat_id);
        images
    }

    /// Keep this chat's images for when its composer comes back; empty forgets them.
    pub fn save_draft_images(&mut self, chat_id: &str, images: Vec<PendingImage>) {
        if images.is_empty() {
            self.by_chat.remove(chat_id);
            self.order.retain(|id| id != chat_id);
            return;
        }
        self.by_chat.insert(chat_id.to_string(), images);
        self.touch(chat_id);
        while self.order.len() > CHATS {
            let oldest = self.order.remove(0);
            self.by_chat.remove(&oldest);
        }
    }

    /// Drop everything (tests, and a chat that was closed for good).
    pub fn forget_draft_images(&mut self) {
        self.by_chat.clear();
        self.order.clear();
    }

    fn touch(&mut self, chat_id: &str) {
        self.order.retain(|id| id != chat_id);
        self.order.push(chat_id.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::images::ImageMimeType;

    fn image(id: f64) -> PendingImage {
        PendingImage { id, mime_type: ImageMimeType::Png, data: "AAAA".into(), width: Some(2.0), height: Some(2.0) }
    }
    fn ids(images: &[PendingImage]) -> Vec<f64> { images.iter().map(|image| image.id).collect() }

    #[test]
    fn keeps_each_chats_images_apart_so_a_tab_switch_brings_its_own_back() {
        let mut drafts = DraftImages::new();
        drafts.save_draft_images("a", vec![image(1.0), image(2.0)]);
        drafts.save_draft_images("b", vec![image(3.0)]);
        assert_eq!(ids(&drafts.draft_images("a")), [1.0, 2.0]);
        assert_eq!(ids(&drafts.draft_images("b")), [3.0]);
        assert!(drafts.draft_images("c").is_empty());
    }

    #[test]
    fn forgets_a_chats_images_when_they_are_cleared_as_a_sent_prompt_does() {
        let mut drafts = DraftImages::new();
        drafts.save_draft_images("a", vec![image(1.0)]);
        drafts.save_draft_images("a", vec![]);
        assert!(drafts.draft_images("a").is_empty());
    }

    #[test]
    fn keeps_four_chats_at_most_dropping_the_one_stored_longest_ago() {
        let mut drafts = DraftImages::new();
        for id in ["a", "b", "c", "d"] { drafts.save_draft_images(id, vec![image(1.0)]); }
        // Reading `a` makes it the newest, so `b` is the one to go.
        drafts.draft_images("a");
        drafts.save_draft_images("e", vec![image(1.0)]);
        assert!(drafts.draft_images("b").is_empty());
        assert_eq!(drafts.draft_images("a").len(), 1);
        assert_eq!(drafts.draft_images("e").len(), 1);
    }
}
