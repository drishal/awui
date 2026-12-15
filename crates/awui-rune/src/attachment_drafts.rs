//! A chat's staged attachments belong to that chat, not to whichever tab is mounted
//! (`draft-images.ts` and the web composer's `draftPastes` map): images ride `awui-view`'s
//! in-memory `DraftImages`, and this module keeps the inline image refs and server-parked
//! paste handles beside them under the same four-chat bound. Nothing here touches disk or
//! deletes a parked paste: leaving a tab only remembers its handles, so a view recompute or
//! switch can never lose an accepted paste; a reload drops all of it, as the web's maps do.

use std::collections::BTreeMap;

use awui_view::draft_chips::ImageRefRange;
use awui_view::draft_images::{CHATS, DraftImages};
use awui_view::images::PendingImage;

use crate::composer_send::ParkedPaste;

#[derive(Debug, Default)]
pub struct AttachmentDrafts {
    images: DraftImages,
    rest: BTreeMap<String, (Vec<ImageRefRange>, Vec<ParkedPaste>)>,
    order: Vec<String>,
}

impl AttachmentDrafts {
    /// Remember a chat's unsent attachments as they were left; an empty set forgets the chat,
    /// as a sent prompt's cleared composer does on the web.
    pub fn capture(&mut self, id: &str, images: &[PendingImage], refs: &[ImageRefRange], pastes: &[ParkedPaste]) {
        if id.is_empty() { return; }
        self.images.save_draft_images(id, images.to_vec());
        if refs.is_empty() && pastes.is_empty() {
            self.rest.remove(id);
            self.order.retain(|chat| chat != id);
            return;
        }
        self.rest.insert(id.to_string(), (refs.to_vec(), pastes.to_vec()));
        self.order.retain(|chat| chat != id);
        self.order.push(id.to_string());
        while self.order.len() > CHATS {
            let oldest = self.order.remove(0);
            self.rest.remove(&oldest);
        }
    }

    /// The chat's attachments as they were left, touching its images as most recently used.
    pub fn restore(&mut self, id: &str) -> (Vec<PendingImage>, Vec<ImageRefRange>, Vec<ParkedPaste>) {
        let (refs, pastes) = self.rest.get(id).cloned().unwrap_or_default();
        (self.images.draft_images(id), refs, pastes)
    }

    /// Forget a chat closed for good. Parked pastes stay on the server; only the local handles go.
    pub fn forget(&mut self, id: &str) {
        self.images.save_draft_images(id, Vec::new());
        self.rest.remove(id);
        self.order.retain(|chat| chat != id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use awui_view::images::ImageMimeType;

    fn image(id: f64) -> PendingImage {
        PendingImage { id, mime_type: ImageMimeType::Png, data: "AAAA".into(), width: None, height: None }
    }
    fn paste(id: &str) -> ParkedPaste {
        ParkedPaste { id: id.into(), path: format!("/tmp/{id}"), bytes: 1024, lines: 12 }
    }
    fn range(id: i64) -> ImageRefRange {
        ImageRefRange { id, start: 0, length: 10 }
    }

    #[test]
    fn each_chat_keeps_its_own_attachments_and_empty_forgets() {
        let mut drafts = AttachmentDrafts::default();
        drafts.capture("a", &[image(1.0)], &[range(1)], &[paste("paste-a")]);
        drafts.capture("b", &[image(2.0)], &[], &[paste("paste-b")]);
        let (images, refs, pastes) = drafts.restore("a");
        assert_eq!(images[0].id, 1.0);
        assert_eq!(refs.len(), 1);
        assert_eq!(pastes[0].id, "paste-a");
        assert_eq!(drafts.restore("b").2[0].id, "paste-b");
        drafts.capture("a", &[], &[], &[]);
        assert!(drafts.restore("a").0.is_empty() && drafts.restore("a").2.is_empty(), "a cleared composer forgets its chat");
        assert_eq!(drafts.restore("b").2[0].id, "paste-b", "forgetting one chat leaves the others");
        drafts.forget("b");
        assert!(drafts.restore("b").2.is_empty());
    }
}
