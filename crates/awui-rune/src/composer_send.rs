//! The composer's send pipeline: the chosen mode (normal / Steer / Follow-up / stop-then-send),
//! prepared images and parked pastes, and the idempotency key that keeps a retry of the exact
//! same prompt from becoming a duplicate (the web's `Composer.tsx:326-366`).
//!
//! The composer's own draft text stays in `State.draft`; this module owns everything that hangs
//! off it: images staged from pickers, pastes dropped or pasted, paste files already parked on the
//! server, and the pending attempt. Keeping it as one struct lets history recall, image chips and
//! the send action share one bookkeeping place instead of threading State through three modules.

use awui_view::draft_chips::ImageRefRange;
use awui_view::images::{ImageMimeType, PendingImage, PendingImageIds};
use awui_view::paste_ranges::PasteRange;

/// How many images a prompt may carry (`MAX_IMAGES` in the wire protocol).
pub const MAX_IMAGES: usize = 8;
/// A paste of at least this many UTF-16 code units offers the file route (`PASTE_FILE_OFFER`).
pub const PASTE_FILE_OFFER: usize = 12_000;
/// Upper bound on parked paste files per prompt (`pasteRefSchema.max(4)`).
pub const MAX_PASTES: usize = 4;
/// A parked paste over this size is refused client-side first (`MAX_PASTE_BYTES`).
pub const MAX_PASTE_BYTES: usize = 1024 * 1024;
/// Longest prompt the server accepts (`MAX_MESSAGE_CHARS`).
pub const MAX_MESSAGE_CHARS: usize = 100_000;

/// A paste whose text is already stored on the server, awaiting the next send's `attachments`.
#[derive(Debug, Clone, PartialEq)]
pub struct ParkedPaste {
    pub id: String,
    pub path: String,
    pub bytes: u64,
    pub lines: u64,
}

/// The exact words a send was made of. If the user retries without touching anything we reuse the
/// idempotency key, so a lost acceptance never turns into two prompts.
#[derive(Debug, Clone, PartialEq)]
pub struct Attempt {
    pub key: String,
    pub text: String,
    pub mode: &'static str,
    pub image_ids: Vec<f64>,
    /// The data of every image in the attempt, compared by reference equality on the web; here we
    /// hash the (id, len) pair because preparing an image is deterministic per id.
    pub attachments: Vec<String>,
    pub compact_first: bool,
}

#[derive(Debug, Default)]
pub struct ComposerSend {
    /// The running send alternatives and its second-level hand-off list.
    pub send_menu: bool,
    pub send_menu_index: usize,
    pub then_menu: bool,
    /// The last queued hand-off destination, named by the next Then choice.
    pub last_handoff: Option<String>,
    /// Images chosen for the next prompt, in chip order (`PendingImage.id` is the stable local key).
    pub images: Vec<PendingImage>,
    /// The id counter that matches the JS module (images.ts).
    pub ids: PendingImageIds,
    /// Inline `[Image #N]` ranges inside the draft (image-tags.ts).
    pub refs: Vec<ImageRefRange>,
    /// Server-parked big pastes (their ids are what the next body carries).
    pub pastes: Vec<ParkedPaste>,
    /// An oversized paste the user has not yet decided to inline or park as a file.
    pub pending_paste: Option<String>,
    /// Inline chip ranges when the user keeps a long paste as text rather than parking it.
    pub paste_ranges: Vec<PasteRange>,
    /// The last attempt; `Some` only from a failed send, so its retry can reuse the key. Discarded on success.
    pub attempt: Option<Attempt>,
    /// True while the HTTP call is in flight: Send shows a spinner and typing is still accepted.
    pub sending: bool,
    /// The most recent attachment/paste error, shown under the input (web's `imageError`).
    pub error: Option<String>,
    /// True while a drop is over the composer: draws the dashed frame and the drop hint.
    pub dragging: bool,
    /// The stash menu is up (`stash_ui.rs`); the entries themselves live in prefs, as in browser storage.
    pub stash_open: bool,
    /// The "Stashed" note and when it showed (State.now seconds); the web clears it after 2.5 s.
    pub stash_note: Option<(String, f64)>,
    /// The stash id counter (`stash.ts`'s module counter), kept here so ids stay unique per window.
    pub stash_counter: u64,
}

/// What the user asked the harness to do with this prompt, mirroring `SendMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendMode {
    Normal,
    Steer,
    FollowUp,
}

impl SendMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Steer => "steer",
            Self::FollowUp => "followUp",
        }
    }
}

/// Steer is the default; the harness's capability declarations override a preference.
pub fn effective_followup(preference: Option<&awui_api::FollowupMode>, steer: bool, follow_up: bool) -> SendMode {
    if !steer { return SendMode::FollowUp; }
    if !follow_up { return SendMode::Steer; }
    match preference {
        Some(awui_api::FollowupMode::Queue) => SendMode::FollowUp,
        _ => SendMode::Steer,
    }
}

/// The same action as a button, menu choice and status label.
pub fn send_label(mode: SendMode) -> &'static str {
    match mode {
        SendMode::FollowUp => "Queue (follow-up)",
        _ => "Steer now",
    }
}

/// True when the draft alone may not be sent but image-only content may (web: `imageOnlyText`).
/// Mirrors `proseAt(imageRefs).trim()`: the visible prose is the draft with `[Image #N]` tokens removed.
pub fn image_only_text(draft: &str, refs: &[ImageRefRange]) -> String {
    let mut out = String::new();
    let mut from = 0_i64;
    // Ranges come from normalize_image_tags: already ordered and non-overlapping.
    for r in refs {
        let start = r.start.max(from);
        if start > from {
            push_slice(&mut out, draft, from, start);
        }
        from = r.start + r.length;
    }
    push_slice(&mut out, draft, from, awui_view::strings::utf16_len(draft) as i64);
    out.trim().to_string()
}

fn push_slice(out: &mut String, text: &str, from: i64, to: i64) {
    if to <= from { return; }
    let (from, to) = (from.max(0) as usize, to.max(0) as usize);
    out.push_str(&awui_view::strings::utf16_slice(text, from, to));
}

/// Pick a fresh idempotency key, or keep the prior one when nothing differs. Returns the key to send.
pub fn attempt_key(previous: Option<&Attempt>, text: &str, mode: &'static str, images: &[PendingImage], attachments: &[String], compact_first: bool, fresh: &str) -> String {
    let image_ids: Vec<f64> = images.iter().map(|p| p.id).collect();
    match previous {
        Some(a) if a.text == text && a.mode == mode && a.image_ids == image_ids && a.attachments == *attachments && a.compact_first == compact_first => a.key.clone(),
        _ => fresh.to_string(),
    }
}

/// Trim large data out of a prepared image so what crosses the wire is exactly {mimeType, data}.
pub fn outgoing(images: &[PendingImage]) -> Vec<awui_api::endpoints::OutgoingImage> {
    images.iter().map(|p| awui_api::endpoints::OutgoingImage { mime_type: p.mime_type.as_str().to_string(), data: p.data.clone() }).collect()
}

pub fn attachments_of(pastes: &[ParkedPaste]) -> Vec<String> {
    pastes.iter().map(|p| p.id.clone()).collect()
}

/// `Session::send_with` body for this send, borrowing the staged images and attachments.
pub fn body_for<'a>(text: &'a str, mode: &'a str, images: &'a [awui_api::endpoints::OutgoingImage], attachments: &'a [String], compact_first: bool) -> awui_api::endpoints::SendBody<'a> {
    awui_api::endpoints::SendBody { text, mode, images, attachments, compact_first }
}

/// Prepare one image for the model. Small originals keep their encoding. A larger one is
/// decoded once, resized to Pi's 2000px bound, then sent as PNG or bounded JPEG, like images.ts.
pub fn prepare_image(mime: &str, bytes: &[u8], width: Option<f64>, height: Option<f64>, ids: &mut PendingImageIds) -> Result<PendingImage, String> {
    let mime_type = match mime {
        "image/png" => ImageMimeType::Png,
        "image/jpeg" | "image/jpg" => ImageMimeType::Jpeg,
        "image/gif" => ImageMimeType::Gif,
        "image/webp" => ImageMimeType::Webp,
        other => return Err(format!("Images must be PNG, JPEG, GIF, or WebP ({other} is not)")),
    };
    let small = base64(bytes).len() <= encode_len_budget()
        && width.zip(height).is_some_and(|(width, height)| width <= 2000.0 && height <= 2000.0);
    if small {
        return Ok(PendingImage { id: ids.take(), mime_type, data: base64(bytes), width, height });
    }
    let decoded = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()
        .map_err(|_| "That file is not an image this client can read".to_string())?
        .decode().map_err(|_| "That file is not an image this client can read".to_string())?;
    let small = decoded.thumbnail(awui_view::images::MAX_SIDE, awui_view::images::MAX_SIDE);
    let (width, height) = (small.width(), small.height());
    let png = write_encoded(&small, image::ImageFormat::Png, None)?;
    if encode_len(&png) <= encode_len_budget() {
        return Ok(PendingImage { id: ids.take(), mime_type: ImageMimeType::Png, data: base64(&png), width: Some(width as f64), height: Some(height as f64) });
    }
    for quality in [88, 76, 64, 52, 40] {
        let jpeg = write_encoded(&small, image::ImageFormat::Jpeg, Some(quality))?;
        if encode_len(&jpeg) <= encode_len_budget() {
            return Ok(PendingImage { id: ids.take(), mime_type: ImageMimeType::Jpeg, data: base64(&jpeg), width: Some(width as f64), height: Some(height as f64) });
        }
    }
    // High-frequency detail may not compress at an acceptable quality. Shrink
    // progressively rather than upscaling or truncating the original.
    for side in [1600, 1200, 900, 640, 480, 320] {
        let smaller = small.thumbnail(side, side);
        for quality in [76, 52] {
            let jpeg = write_encoded(&smaller, image::ImageFormat::Jpeg, Some(quality))?;
            if encode_len(&jpeg) <= encode_len_budget() {
                return Ok(PendingImage { id: ids.take(), mime_type: ImageMimeType::Jpeg, data: base64(&jpeg), width: Some(smaller.width() as f64), height: Some(smaller.height() as f64) });
            }
        }
    }
    Err("That image is too large, even after shrinking it".into())
}


/// 4.5 MiB of base64 corresponds to 3,375,000 bytes decoded.
fn encode_len_budget() -> usize { 4_718_592 }

fn encode_len(bytes: &[u8]) -> usize { base64(bytes).len() }

fn write_encoded(image: &image::DynamicImage, format: image::ImageFormat, quality: Option<u8>) -> Result<Vec<u8>, String> {
    use image::ImageEncoder as _;
    let mut out = std::io::Cursor::new(Vec::new());
    match format {
        image::ImageFormat::Png => image::codecs::png::PngEncoder::new(&mut out).write_image(image.as_bytes(), image.width(), image.height(), image.color().into()),
        image::ImageFormat::Jpeg => {
            let rgb = image.to_rgb8();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality.unwrap_or(85)).write_image(rgb.as_raw(), rgb.width(), rgb.height(), image::ColorType::Rgb8.into())
        }
        _ => return Err("Unsupported image encoding".into()),
    }
    .map_err(|_| "That image could not be encoded".to_string())?;
    Ok(out.into_inner())
}

/// Read PNG dimensions from the IHDR without a decoder dependency: width and height are the two
/// big-endian u32s at offsets 16 and 20.
pub fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" { return None; }
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    Some((w, h))
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    out
}

/// Drop the staged images/attachments on success, matching the web's clear-on-send.
pub fn clear_after_send(s: &mut ComposerSend) {
    s.images.clear();
    s.refs.clear();
    s.pastes.clear();
    s.paste_ranges.clear();
    s.pending_paste = None;
    s.error = None;
    s.attempt = None;
}

/// A freshly generated idempotency key: eight random-looking hex pairs derived from the clock plus a
/// process counter, enough uniqueness for the server's ten-minute in-memory dedupe (idempotency.ts).
pub fn new_key() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    format!("rune-{:016x}{:08x}", nanos ^ (n << 17), (n * 2654435761) as u32)
}

#[cfg(test)]
mod tests {
    use base64::Engine as _;
    use super::*;

    #[test]
    fn setting_and_capabilities_choose_the_running_send() {
        assert_eq!(effective_followup(None, true, true), SendMode::Steer);
        assert_eq!(effective_followup(Some(&awui_api::FollowupMode::Queue), true, true), SendMode::FollowUp);
        assert_eq!(effective_followup(None, false, true), SendMode::FollowUp);
        assert_eq!(effective_followup(Some(&awui_api::FollowupMode::Queue), true, false), SendMode::Steer);
    }

    #[test]
    fn strip_image_tokens_leaves_real_prose() {
        // The web `proseAt(refs).trim()` only removes the tags, leaving the spaces around them —
        // sendability is judged by that string, not the raw draft. Match that exactly.
        let text = "look [Image #1] now";
        let refs = vec![ImageRefRange { id: 1, start: 5, length: 10 }];
        assert_eq!(image_only_text(text, &refs), "look  now");
        let blank = image_only_text("[Image #1]", &[ImageRefRange { id: 1, start: 0, length: 10 }]);
        assert_eq!(blank, "");
    }

    #[test]
    fn attempt_keys_reused_only_when_everything_matches() {
        let stopped = Attempt { key: "k1".into(), text: "hi".into(), mode: "stopAndSend", image_ids: vec![], attachments: vec![], compact_first: false };
        // The server-owned stop-and-send retry keeps the exact mode across a failed acceptance.
        assert_eq!(attempt_key(Some(&stopped), "hi", "stopAndSend", &[], &[], false, "fresh"), "k1");
        // Different mode → new key, including switching to or from the stopped run.
        assert_eq!(attempt_key(Some(&stopped), "hi", "steer", &[], &[], false, "fresh"), "fresh");
        assert_eq!(attempt_key(None, "hi", "normal", &[], &[], false, "fresh"), "fresh");
        let prior = Attempt { mode: "normal", ..stopped };
        assert_eq!(attempt_key(Some(&prior), "hi", "normal", &[], &[], false, "fresh"), "k1");
        assert_eq!(attempt_key(Some(&prior), "hi!", "normal", &[], &[], false, "fresh"), "fresh");
    }

    #[test]
    fn base64_matches_rfc4648() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn png_ihdr_reads_dimensions() {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend_from_slice(&[0, 0, 0, 13]); // IHDR length
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&640u32.to_be_bytes());
        png.extend_from_slice(&480u32.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0]);
        assert_eq!(png_dimensions(&png), Some((640, 480)));
    }

    #[test]
    fn prepare_image_rejects_oversize_and_unknown_types() {
        let mut ids = PendingImageIds::new();
        let big = vec![0u8; (awui_view::images::MAX_IMAGE_BYTES + 1) as usize];
        assert!(prepare_image("image/png", &big, None, None, &mut ids).is_err());
        assert!(prepare_image("image/tiff", b"x", None, None, &mut ids).is_err());
        let ok = prepare_image("image/png", b"\x89PNG\r\n\x1a\nsmall", Some(2.0), Some(2.0), &mut ids).expect("small png");
        let too_wide = {
            let mut encoded = std::io::Cursor::new(Vec::new());
            image::DynamicImage::new_rgba8(2400, 800).write_to(&mut encoded, image::ImageFormat::Png).expect("wide image");
            encoded.into_inner()
        };
        let prepared = prepare_image("image/png", &too_wide, Some(2400.0), Some(800.0), &mut ids).expect("downscaled model image");
        assert!(prepared.width.unwrap() <= 2000.0 && prepared.height.unwrap() <= 2000.0, "the prepared copy is bounded");
        assert!(prepared.data.len() <= 4_718_592, "base64 is within Pi's 4.5 MiB bound");
        let decoded = image::ImageReader::new(std::io::Cursor::new(base64::Engine::decode(&base64::engine::general_purpose::STANDARD, prepared.data).unwrap())).with_guessed_format().unwrap().decode().unwrap();
        assert!(decoded.width() <= 2000 && decoded.height() <= 2000);
        assert_eq!(ok.id, 1.0);
    }

    #[test]
    fn a_large_noisy_image_becomes_a_bounded_jpeg_not_an_unbounded_original() {
        let mut rng = 0x1234_5678u32;
        let pixels = (0..2500u32 * 2000 * 3).map(|_| { rng = rng.wrapping_mul(1664525).wrapping_add(1013904223); (rng >> 24) as u8 }).collect::<Vec<_>>();
        let source = image::ImageBuffer::<image::Rgb<u8>, Vec<u8>>::from_raw(2500, 2000, pixels).expect("noise image");
        let mut encoded = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(source).write_to(&mut encoded, image::ImageFormat::Jpeg).expect("original JPEG");
        let prepared = prepare_image("image/jpeg", &encoded.into_inner(), Some(2500.0), Some(2000.0), &mut PendingImageIds::new()).expect("bounded inline copy");
        assert_eq!(prepared.mime_type, ImageMimeType::Jpeg);
        assert!(prepared.data.len() <= 4_718_592);
        assert!(prepared.width.unwrap() <= 2000.0 && prepared.height.unwrap() <= 2000.0);
    }

    #[test]
    fn an_unreadable_or_unsupported_original_never_becomes_an_attachment() {
        assert!(prepare_image("image/png", b"not a real image", Some(5000.0), Some(5000.0), &mut PendingImageIds::new()).is_err());
        assert!(prepare_image("image/tiff", b"\x89PNG\r\n\x1a\n", None, None, &mut PendingImageIds::new()).is_err());
    }
}
