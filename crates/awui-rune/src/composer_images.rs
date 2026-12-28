//! The composer's attach surface: the image chips that sit above the bar, the Attach-images
//! button, clipboard paste routing (image vs big-text), file-drop routing, and parked-paste chips.
//! Mirrors `Composer.tsx:190-571` and `StartScreen.tsx:113-241`, sharing `awui-view::{images,
//! draft_images, image_tags, file_drop, paste_ranges}`.
//!
//! `composer_send::prepare_image` uses the existing `image` crate to enforce the same
//! 2000 px / 4.5 MiB base64 inline bounds as the web's canvas path.
use rune::{El, row, text};
use rune::{TextEdit, Tx};

use crate::composer_send::{self, MAX_IMAGES, PASTE_FILE_OFFER};
use crate::theme::{self, Theme};
use crate::ui::{self, icon, icons};
use crate::State;

/// Process a clipboard paste against the composer: an image lands as an attachment, a blob past
/// PASTE_FILE_OFFER asks whether to inline or park as a file (web: `onPaste`). Returns true when
/// the paste was consumed and the editor should not insert the text itself.
/// Start-screen paste: only image attachments and long-paste inline chips (StartScreen.tsx:113-241) —
/// there is no chat id yet to park a paste file against, so a big blob always lands in the draft,
/// tracked as a chip range so an edit through it drops the chip (paste-ranges.ts).
pub fn handle_start_paste(s: &mut State, content: &rune::ClipboardContent) -> bool {
    if content.text().is_empty()
        && let Some(image) = content.image() {
        let (w, h) = image.size();
        add_image_from_bytes(s, "image/png", image.png(), Some(w as f64), Some(h as f64));
        return true;
    }
    let blob = content.text();
    if awui_view::paste_ranges::is_long_paste(blob) {
        let start_utf16 = awui_view::strings::utf16_len(&s.draft.text) as i64;
        let next = format!("{}{}", s.draft.text, blob);
        let focused = s.draft.focused;
        let mut draft = TextEdit::new(&next);
        draft.focused = focused;
        draft.set_caret(next.len());
        s.draft = draft;
        let id = s.composer.ids.take() as i64;
        s.composer.paste_ranges = awui_view::paste_ranges::add_range(
            &s.composer.paste_ranges,
            awui_view::paste_ranges::PasteRange { id, start: start_utf16, length: awui_view::strings::utf16_len(blob) as i64 },
        );
        return true;
    }
    false
}

pub fn handle_paste(s: &mut State, content: &rune::ClipboardContent) -> bool {
    // Spreadsheets copy a rendering beside their text; then the text wins. An image with no text
    // beside it (a screenshot) is the only clipboard case we take as an image.
    if content.text().is_empty()
        && let Some(image) = content.image() {
        let (w, h) = image.size();
        add_image_from_bytes(s, "image/png", image.png(), Some(w as f64), Some(h as f64));
        return true;
    }
    let blob = content.text();
    if blob.len() > PASTE_FILE_OFFER {
        s.composer.pending_paste = Some(blob.to_string());
        return true;
    }
    false
}

/// Take ownership of bytes as a new pending image. At most MAX_IMAGES chips, with the same error
/// the web surfaces past that count.
pub fn add_image_from_bytes(s: &mut State, mime: &str, bytes: &[u8], width: Option<f64>, height: Option<f64>) {
    if s.composer.images.len() >= MAX_IMAGES {
        s.composer.error = Some(format!("Up to {MAX_IMAGES} images per message"));
        return;
    }
    match composer_send::prepare_image(mime, bytes, width, height, &mut s.composer.ids) {
        Ok(image) => {
            // The chip's own picture, decoded from the very bytes that go to the server: the
            // composer shows what was attached, before any image exists under a server id.
            let key = crate::image_store::pending_key(image.id);
            s.images.request(&key, crate::image_store::Source::Bytes(bytes.to_vec()));
            insert_image(s, image);
        }
        Err(error) => s.composer.error = Some(error),
    }
}

/// Insert the `[Image #N]` token at the caret so what the user sees names the attachment.
/// The token ranges then flow through `normalize_image_tags` so ordinals always match text order.
fn insert_image(s: &mut State, image: awui_view::images::PendingImage) {
    let id = image.id as i64;
    s.composer.images.push(image);
    let caret_bytes = s.draft.range().1;
    let text = s.draft.text.clone();
    let before = &text[..caret_bytes];
    let after = &text[caret_bytes..];
    let mut next = before.to_string();
    if !next.is_empty() && !next.ends_with(char::is_whitespace) { next.push(' '); }
    let token_start_utf16 = awui_view::strings::utf16_len(&next) as i64;
    // The ordinal is just the next free chip position; normalize_image_tags keeps it truthful.
    let ordinal = s.composer.refs.len() + 1;
    let token = awui_view::draft_chips::image_ref(ordinal);
    next.push_str(&token);
    next.push(' ');
    let caret_after = next.len();
    next.push_str(after);
    // Shift any ranges after the insertion point.
    let shift = (caret_after + after.len()) as i64 - text.len() as i64 + 0; // = delta of insertion
    let mut refs: Vec<_> = s.composer.refs.iter().map(|r| {
        if r.start >= awui_view::strings::utf16_len(before) as i64 {
            awui_view::draft_chips::ImageRefRange { start: r.start + (awui_view::strings::utf16_len(&next) as i64 - awui_view::strings::utf16_len(&text) as i64), ..*r }
        } else { *r }
    }).collect();
    refs.push(awui_view::draft_chips::ImageRefRange { id, start: token_start_utf16, length: awui_view::strings::utf16_len(&token) as i64 });
    refs.sort_by_key(|r| r.start);
    let _ = shift;
    let scope = awui_view::image_tags::normalize_image_tags(&next, &refs);
    let mut draft = TextEdit::new(&scope.text);
    draft.focused = true;
    draft.set_caret(caret_after.min(scope.text.len()));
    s.draft = draft;
    s.composer.refs = scope.refs;
    s.composer.error = None;
}

/// Route a picked file's bytes into an image attachment by extension. The protocol caps are shared
/// with the web (`composer_send::prepare_image`).
pub fn add_image_file(s: &mut State, name: &str, bytes: &[u8]) {
    let ext = std::path::Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let mime = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        _ => {
            s.composer.error = Some(format!("{name} is not an image (PNG, JPEG, GIF, WebP)"));
            return;
        }
    };
    let (w, h) = if mime == "image/png" {
        composer_send::png_dimensions(bytes).map(|(w, h)| (Some(w as f64), Some(h as f64))).unwrap_or((None, None))
    } else { (None, None) };
    add_image_from_bytes(s, mime, bytes, w, h);
}

/// Remove an image chip: drop the attachment and the `[Image #N]` token that names it.
pub fn remove_image(s: &mut State, id: i64) {
    s.composer.images.retain(|p| p.id as i64 != id);
    let Some(range) = s.composer.refs.iter().find(|r| r.id == id).copied() else { return };
    if let Some(scope) = awui_view::image_tags::remove_image_ref_at(&s.draft.text, &s.composer.refs, range.start) {
        let focused = s.draft.focused;
        s.draft = TextEdit::new(&scope.text);
        s.draft.focused = focused;
        s.composer.refs = scope.refs;
    }
}

/// Inline the pending oversize paste as plain text. Long pastes get a chip range so later edits
/// go through `paste_ranges::shift_ranges_diff` and drop the chip cleanly on damage.
pub fn inline_pending_paste(s: &mut State) {
    let Some(blob) = s.composer.pending_paste.take() else { return };
    let start_bytes = s.draft.text.len();
    let start_utf16 = awui_view::strings::utf16_len(&s.draft.text) as i64;
    let next = format!("{}{}", s.draft.text, blob);
    let mut draft = TextEdit::new(&next);
    draft.focused = true;
    draft.set_caret(next.len());
    s.draft = draft;
    if awui_view::paste_ranges::is_long_paste(&blob) {
        let id = s.composer.ids.take() as i64;
        s.composer.paste_ranges = awui_view::paste_ranges::add_range(
            &s.composer.paste_ranges,
            awui_view::paste_ranges::PasteRange { id, start: start_utf16, length: awui_view::strings::utf16_len(&blob) as i64 },
        );
    }
    let _ = start_bytes;
}

/// Park the pending oversize paste as a file on the server (web: `attachPaste`). On error the offer
/// stays up so the user can inline it instead.
pub fn attach_pending_paste(s: &mut State) {
    let Some(blob) = s.composer.pending_paste.clone() else { return };
    if blob.len() > composer_send::MAX_PASTE_BYTES {
        s.composer.error = Some("That paste is larger than the 1 MiB file limit".into());
        s.composer.pending_paste = None;
        return;
    }
    if s.composer.pastes.len() >= composer_send::MAX_PASTES {
        s.composer.error = Some("Up to 4 pastes per message".into());
        return;
    }
    let Some(session) = s.session.as_ref() else {
        // A fixture has no paste store; fall back to the inline path as the web does without a chat.
        inline_pending_paste(s);
        return;
    };
    match session.create_paste(&blob) {
        Ok(value) => {
            let paste = composer_send::ParkedPaste {
                id: value.get("id").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
                path: value.get("path").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
                bytes: value.get("bytes").and_then(|v| v.as_u64()).unwrap_or(0),
                lines: value.get("lines").and_then(|v| v.as_u64()).unwrap_or(0),
            };
            s.composer.pastes.push(paste);
            s.composer.pending_paste = None;
            s.composer.error = None;
        }
        Err(error) => s.composer.error = Some(error),
    }
}

/// Remove a parked paste's chip; the server forgets the file (delete-on-unsent).
pub fn drop_parked_paste(s: &mut State, id: &str) {
    s.composer.pastes.retain(|p| p.id != id);
    if let Some(session) = s.session.as_ref() {
        let _ = session.delete_paste(id);
    }
}

/// Open the platform file picker for images. `on_answer` runs back on the UI thread, so all the
/// mutation it does is against `State` directly.
pub fn pick_images(tx: &mut Tx) {
    let mut options = rune::file_dialog::FileDialogOptions::default();
    options.title = "Attach images".into();
    options.filters.push(("Images".into(), vec!["png".into(), "jpg".into(), "jpeg".into(), "gif".into(), "webp".into()]));
    tx.pick_files(options, |s: &mut State, answer, _tx| {
        let handles = match answer {
            Ok(Some(handles)) => handles,
            Ok(None) => return,
            Err(error) => {
                s.composer.error = Some(format!("Could not open the file picker: {error}"));
                return;
            }
        };
        for handle in handles {
            let name = handle.name().to_string();
            match handle.read_bytes() {
                Ok(bytes) => add_image_file(s, &name, &bytes),
                Err(error) => s.composer.error = Some(format!("Could not read {name}: {error}")),
            }
        }
    });
}

/// Drop a file path the compositor handed over. Images become chips; everything else is inserted
/// as an `@path` reference (file-drop.ts's happy case for one path inside the project).
pub fn drop_files(s: &mut State, paths: &[std::path::PathBuf]) {
    for path in paths {
        let is_image = path.extension().and_then(|e| e.to_str()).map(|e| matches!(e.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp")).unwrap_or(false);
        if is_image {
            match std::fs::read(path) {
                Ok(bytes) => {
                    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("image.png").to_string();
                    add_image_file(s, &name, &bytes);
                }
                Err(error) => s.composer.error = Some(format!("Could not read {}: {error}", path.display())),
            }
        } else {
            let reference = path.strip_prefix(&s.workspace_path).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| path.to_string_lossy().into_owned());
            insert_file_reference(s, &reference);
        }
    }
    s.composer.dragging = false;
}

/// Insert `@path ` at the caret (single trailing space, like the web's `insertReference`).
pub fn insert_file_reference(s: &mut State, path: &str) {
    let caret = s.draft.range().1;
    let text = s.draft.text.clone();
    let before = &text[..caret];
    let after = &text[caret..];
    let mut next = before.to_string();
    if !next.is_empty() && !next.ends_with(char::is_whitespace) { next.push(' '); }
    next.push('@');
    next.push_str(path);
    next.push(' ');
    let caret_after = next.len();
    next.push_str(after);
    let mut draft = TextEdit::new(&next);
    draft.focused = true;
    draft.set_caret(caret_after);
    s.draft = draft;
}

/// Whether anything above the bar needs a row: the image/paste chips or the drag hint strip.
pub fn has_chips(s: &State) -> bool { !s.composer.images.is_empty() || !s.composer.pastes.is_empty() }

const FILE_ONLY_HINT: &str = "Sent as a file: this model can't see images";

/// A false declaration means file-only. Missing or unknown vision means inline, as on the web.
/// Reads the chat's catalogue through its one parse (`model_catalogue.rs`), and the start
/// catalogue directly, so a composer rebuild with an image attached parses nothing.
fn file_only(s: &State) -> bool {
    let blind = |models: &[awui_client::ModelInfo], key: Option<&str>| {
        key.and_then(|key| models.iter().find(|model| model.key == key)).is_some_and(|model| model.vision == Some(false))
    };
    match &s.session {
        Some(session) => {
            let key = session.value.get("config").and_then(|config| config.get("model")).and_then(|model| model.as_str());
            let catalogue = s.catalogue.chat(s);
            blind(&catalogue, key)
        }
        None => {
            let key = s.start.model.as_deref().or_else(|| s.start.catalog.default_model.as_ref().map(|model| model.model.as_str()));
            blind(&s.start.catalog.models, key)
        }
    }
}
/// The web's `.composer-note` status line above the input: image errors take precedence over the
/// non-vision file-only hint (`imageError ?? imageHint`), drawn once instead of beside every tile.
pub fn note_line(s: &State) -> Option<El> {
    if let Some(error) = s.composer.error.as_ref() {
        return Some(
            text(error.clone())
                .key("composer-error")
                .role("status")
                .font(rune::TextStyle::new(12.0, 400.0).lh(18.0))
                .color(s.theme.danger)
                .pb(4.0)
                .wrap()
                .transition(rune::Transition::none()),
        );
    }
    if !s.composer.images.is_empty() && file_only(s) {
        return Some(
            text(FILE_ONLY_HINT)
                .key("image-file-only-note")
                .role("status")
                .font(rune::TextStyle::new(12.0, 400.0).lh(18.0))
                .color(s.theme.warn)
                .pb(4.0)
                .wrap()
                .transition(rune::Transition::none()),
        );
    }
    None
}

/// The strip of chips above the words they go with: images first, then parked pastes. Each chip carries
/// the same 26 px pill face as the queue chip (composer.css), with a hover × inside its own padding.
pub fn composer_chips(s: &State) -> Option<El> {
    if !has_chips(s) { return None; }
    // The strip has no motion of its own (`.composer-pastes`, `.composer-images`): each chip settles in by itself.
    let mut strip = row().key("composer-chips").w_full().mt(4.0).mb(8.0).gap(8.0).center_y().flex_wrap().transition(rune::Transition::none());
    let pending: Vec<String> = s.composer.images.iter().map(|image| crate::image_store::pending_key(image.id)).collect();
    let shown: Vec<(usize, String)> = pending.iter().enumerate().filter(|(_, key)| s.images.size(key).is_some()).map(|(at, key)| (at, key.clone())).collect();
    for (at, image) in s.composer.images.iter().enumerate() {
        strip = strip.child(settling(composer_image_tile(s, image, &shown, at)));
    }
    for paste in &s.composer.pastes {
        let id = paste.id.clone();
        let label = format!("Pasted {} lines", paste.lines);
        let remove_id = id.clone();
        strip = strip.child(settling(chip_pill(s, format!("paste-chip-{id}"), label, "Remove this pasted file".to_string(), move |st: &mut State| drop_parked_paste(st, &remove_id))));
    }
    Some(strip)
}

/// A chip's `settle-in` (`theme::settle_in`), and its removal at once.
fn settling(chip: El) -> El {
    chip.transition(theme::settle_in())
        .transition_motion(theme::SETTLE_IN, rune::Anim::INSTANT)
        .transition_opacity_motion(theme::SETTLE_IN, rune::Anim::INSTANT)
}

/// The web's `.composer-image`: a 112 px tile, its `#N · size` label on the lower edge, and the ×
/// in its top-right corner. Pressing the picture opens it full size over the composer, and a
/// picture whose bytes could not be decoded keeps its tile (and its ×) but no face.
fn composer_image_tile(s: &State, image: &awui_view::images::PendingImage, shown: &[(usize, String)], at: usize) -> El {
    let t = &s.theme;
    let id = image.id as i64;
    let ordinal = at + 1;
    let key = crate::image_store::pending_key(image.id);
    let picture = s.images.draw(&key);
    let blind = file_only(s);
    let mut face = rune::el().key(format!("image-chip-{id}-face")).role("button").label(if blind { format!("View image #{ordinal}. {FILE_ONLY_HINT}") } else { format!("View image #{ordinal}") }).focusable(true).w_full().h_full().cursor(rune::Cursor::ZoomIn);
    if let Some(picture) = picture {
        face = face.pixels_fit(&picture.pixels, rune::SurfaceFit::Fill).hover_brightness(0.90).hover_scale(1.04);
    }
    let keys: Vec<String> = shown.iter().map(|(_, key)| key.clone()).collect();
    let position = shown.iter().position(|(index, _)| *index == at).unwrap_or(0);
    face = face.on_press(move |s: &mut State| crate::image_store::open(s, keys.clone(), position));
    let size = s.images.size(&key).map(|(width, height)| format!("{width}×{height}"))
        .or_else(|| image.width.zip(image.height).map(|(w, h)| format!("{}×{}", awui_view::words::js_number_to_string(w), awui_view::words::js_number_to_string(h))));
    let mut label = rune::el().key("image-label").pin(Some(6.0), None, None, Some(6.0)).gap(5.0).px(7.0).py(2.0).radius(999.0).center_y().fill(rune::Color::BLACK.alpha(0.62))
        .child(text(format!("#{ordinal}")).font(theme::mono_small()).color(rune::Color::WHITE));
    if let Some(size) = size {
        label = label.child(text(size).font(theme::mono_small()).color(rune::Color::WHITE.alpha(0.75)));
    }
    row()
        .key(format!("image-chip-{id}"))
        .w(112.0)
        .h(112.0)
        .radius(12.0)
        .clip_rounded(12.0)
        .fill(t.bg)
        .border(1.0, t.hairline_strong())
        .child(face)
        .child(label)
        .child(
            rune::el()
                .key("remove")
                .role("button")
                .label(format!("Remove image #{ordinal}"))
                .focusable(true)
                .absolute(0.0, 0.0)
                .pin(None, Some(6.0), Some(6.0), None)
                .size(20.0, 20.0)
                .radius(10.0)
                .fill(rune::Color::BLACK.alpha(0.60))
                .hover(t.danger.alpha(0.75))
                .center()
                .on_press(move |st: &mut State| remove_image(st, id))
                .child(icon("x", icons::X, 11.0, rune::Color::WHITE)),
        )
}

/// One removable chip: the label and a small × on the right. The × never sits over the pill's edge,
/// and an 8 px vertical pad keeps the text off the border (the layout rule, same as every stack row).
fn chip_pill(s: &State, key: String, label: String, accessible_name: String, on_remove: impl Fn(&mut State) + 'static) -> El {
    let t: &Theme = &s.theme;
    row()
        .key(key)
        .min_h(30.0)
        .pl(10.0)
        .pr(4.0)
        .py(6.0)
        .gap(6.0)
        .radius(8.0)
        .center_y()
        .fill(t.hover())
        .border(1.0, t.hairline())
        .child(text(label).font(theme::label()).color(t.text_2))
        .child(
            rune::el()
                .key("remove")
                .role("button")
                .label(accessible_name)
                .focusable(true)
                .size(18.0, 18.0)
                .radius(6.0)
                .hover(t.active())
                .center()
                .on_press(on_remove)
                .child(icon("x", icons::X, 12.0, t.muted)),
        )
}

/// The offer row for an oversize paste: inline as plain text, or park as a file the agent can read.
/// Wording matches Composer.tsx's `pendingPaste` branch (line counts come from `paste_lines`).
pub fn pending_paste_offer(s: &State) -> Option<El> {
    let pending = s.composer.pending_paste.as_ref()?;
    let t = &s.theme;
    let lines = awui_view::paste_ranges::paste_lines(pending);
    Some(
        row()
            .key("paste-offer")
            .w_full()
            .max_w(ui::dock_col(s))
            .px(12.0)
            .py(8.0)
            .gap(8.0)
            .radius(12.0)
            .fill(t.card())
            .border(1.0, t.hairline())
            .center_y()
            .child(icon("paste-mark", icons::FILE, 14.0, t.muted))
            .child(text(format!("Pasted {lines} lines — keep it in the draft or send it as a file the agent can read?")).font(theme::small()).color(t.text_2).wrap().grow(1.0).min_w(0.0))
            .child(rune_kit::Button::new("Keep as text").variant(rune_kit::ButtonVariant::Ghost).control_size(rune_kit::ControlSize::Small).on_press(|s: &mut State| inline_pending_paste(s)).build(&s.kit).key("paste-inline"))
            .child(rune_kit::Button::new("Send as file").variant(rune_kit::ButtonVariant::Outline).control_size(rune_kit::ControlSize::Small).on_press(|s: &mut State| attach_pending_paste(s)).build(&s.kit).key("paste-park")),
    )
}

/// Screenshot capture is not wired on the native host yet (no portal integration); the button
/// stays hidden rather than inert so no Attach affordance promises what it cannot do.
#[allow(dead_code)]
pub const SCREENSHOT_SUPPORTED: bool = false;

#[cfg(test)]
mod file_only_tests {
    use super::*;

    /// The three catalogue readers — `file_only` (this module), `chat_source` (the picker) and
    /// `read_config` (the chat's model chip and menus) — share one parse of the chat's
    /// `config.models` JSON per value. The parse is counted by the allocation it makes: a cache
    /// hit hands back the same `Rc` slice, a re-parse allocates a new one. A new config value
    /// (snapshot, `config` event, in-place edit) invalidates the cache.
    #[test]
    fn the_model_readers_share_one_catalogue_parse_per_config_value() {
        let mut s = crate::State::new();
        s.prefs = crate::prefs::Prefs::memory();
        s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "blind", serde_json::json!({
            "chatId":"blind", "harnessId":"fake", "status":"idle", "items":[], "pending":[],
            "workspace":{"id":"ws","path":"/tmp/ws","name":"demo"},
            "config":{"model":"zeta/text","models":[{"key":"zeta/text","provider":"zeta","id":"text","name":"Text only","vision":false}]}
        })));
        let parsed = s.catalogue.chat(&s);
        assert!(file_only(&s), "a false vision declaration is file-only");
        s.read_config();
        let picker = crate::picker_ui::chat_source(&s);
        assert!(std::rc::Rc::ptr_eq(&parsed, &picker.models), "the picker reads the same parse");
        assert!(std::rc::Rc::ptr_eq(&parsed, &s.catalogue.chat(&s)), "read_config and a re-read reuse it: no re-parse per rebuild or stream chunk");
        assert_eq!(s.model, "Text only", "the chip label came from the cached catalogue");
        // A new config value (a snapshot, config event or in-place edit) parses again, and all readers follow it.
        s.session.as_mut().unwrap().value["config"] = serde_json::json!({"model":"zeta/unknown","models":[{"key":"zeta/unknown","provider":"zeta","id":"unknown","name":"Unknown"}]});
        s.apply_session();
        assert!(!std::rc::Rc::ptr_eq(&parsed, &s.catalogue.chat(&s)), "a changed catalogue parses again");
        assert!(!file_only(&s), "unknown vision is inline");
        assert_eq!(s.model, "Unknown", "the chip label follows the new catalogue");
        assert_eq!(crate::picker_ui::chat_source(&s).models[0].key, "zeta/unknown");
    }
}
