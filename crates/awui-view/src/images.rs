//! Pasted, dropped, or picked images as attachments the server accepts. This is the data-only half of
//! `src/web/images.ts`: its browser decoding, canvas resizing, and fetch operations belong to the native host.
//! Supported files under the cap can pass through untouched; a host redraws anything else at no more than 2048
//! pixels on its longest side, then applies the same type and size checks before constructing an attachment.

use serde::{Deserialize, Serialize};

/// The canvas redraw's maximum width or height.
pub const MAX_SIDE: u32 = 2000;
/// The per-image original file cap; inline preparation has a tighter base64 bound.
pub const MAX_IMAGE_BYTES: u64 = 20 * 1024 * 1024;
/// The types both harnesses and the major providers accept.
pub const IMAGE_MIME_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];


/// The metadata a native host supplies for each item in a paste or drop's image list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageFile {
    #[serde(rename = "type")]
    pub mime_type: String,
    pub name: String,
    pub size: u64,
}
/// One of the image types accepted by the protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImageMimeType {
    #[serde(rename = "image/png")]
    Png,
    #[serde(rename = "image/jpeg")]
    Jpeg,
    #[serde(rename = "image/gif")]
    Gif,
    #[serde(rename = "image/webp")]
    Webp,
}

impl ImageMimeType {
    pub fn as_str(self) -> &'static str {
        match self { Self::Png => "image/png", Self::Jpeg => "image/jpeg", Self::Gif => "image/gif", Self::Webp => "image/webp" }
    }
}

/// A pasted, dropped, or picked image, base64-encoded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageAttachment {
    pub mime_type: ImageMimeType,
    pub data: String,
}

/// An attachment waiting in the composer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingImage {
    /// A local key; the host supplies it rather than relying on browser crypto.
    pub id: f64,
    pub mime_type: ImageMimeType,
    pub data: String,
    /// Pixel size as sent, for the thumbnail's label; unknown when the host could not measure it.
    pub width: Option<f64>,
    pub height: Option<f64>,
}

/// The explicit counter local to a composer's prepared images.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PendingImageIds { next: f64 }

impl Default for PendingImageIds {
    fn default() -> Self { Self::new() }
}

impl PendingImageIds {
    /// Begin with the JavaScript module's first id of one.
    pub const fn new() -> Self { Self { next: 1.0 } }

    /// Resume from a counter the host saved, for example in a golden-state replay.
    pub const fn from_next(next: f64) -> Self { Self { next } }

    /// Allocate the next local key. This has JavaScript number semantics by design.
    pub fn take(&mut self) -> f64 {
        if self.next == 0.0 { self.next = 1.0; }
        let id = self.next;
        self.next += 1.0;
        id
    }
}

/// An image kept elsewhere (the prompt stash) back as one waiting in the composer.
pub fn pending_image(attachment: &ImageAttachment, width: Option<f64>, height: Option<f64>, ids: &mut PendingImageIds) -> PendingImage {
    PendingImage { id: ids.take(), mime_type: attachment.mime_type, data: attachment.data.clone(), width, height }
}

/// The browser's `data:` URL for an image attachment.
pub fn data_url(image: &ImageAttachment) -> String { format!("data:{};base64,{}", image.mime_type.as_str(), image.data) }

/// The image files in a paste or drop. Their descriptors carry no bytes or filesystem paths.
pub fn image_files(files: Option<&[ImageFile]>) -> Vec<ImageFile> {
    files.unwrap_or(&[]).iter().filter(|file| file.mime_type.starts_with("image/")).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(mime_type: &str) -> ImageFile { ImageFile { mime_type: mime_type.into(), name: "picture".into(), size: 12 } }

    #[test]
    fn selects_every_prefixed_image_type_without_case_folding() {
        assert_eq!(image_files(None), vec![]);
        let picked = image_files(Some(&[file("image/png"), file("IMAGE/png"), file("image/"), file("text/plain"), file(" image/png")]));
        assert_eq!(picked.iter().map(|file| file.mime_type.as_str()).collect::<Vec<_>>(), ["image/png", "image/"]);
    }

    #[test]
    fn restored_images_keep_their_attachment_and_dimensions() {
        let mut ids = PendingImageIds::new();
        let image = ImageAttachment { mime_type: ImageMimeType::Webp, data: "AQID".into() };
        let first = pending_image(&image, Some(20.0), None, &mut ids);
        let second = pending_image(&image, None, Some(40.0), &mut ids);
        assert_eq!((first.id, first.width, first.height), (1.0, Some(20.0), None));
        assert_eq!((second.id, second.width, second.height), (2.0, None, Some(40.0)));
        assert_eq!(first.data, image.data);
    }

    #[test]
    fn ids_follow_number_increment_even_after_safe_integers() {
        let mut at_max = PendingImageIds::from_next(f64::MAX);
        assert_eq!(at_max.take(), f64::MAX);
        assert_eq!(at_max.take(), f64::MAX);
        let mut at_zero = PendingImageIds::from_next(0.0);
        assert_eq!(at_zero.take(), 1.0);
        assert_eq!(PendingImageIds::default().take(), 1.0);
    }

    #[test]
    fn data_urls_name_the_exact_mime_type_and_payload() {
        for (mime_type, name) in [(ImageMimeType::Png, "image/png"), (ImageMimeType::Jpeg, "image/jpeg"), (ImageMimeType::Gif, "image/gif"), (ImageMimeType::Webp, "image/webp")] {
            assert_eq!(data_url(&ImageAttachment { mime_type, data: "a+b/=".into() }), format!("data:{name};base64,a+b/="));
        }
        assert_eq!(data_url(&ImageAttachment { mime_type: ImageMimeType::Png, data: String::new() }), "data:image/png;base64,");
    }
}
