//! A code block as a picture (`code-picture.ts` on the web): its code on a card in the app's theme, with room around it,
//! laid out off the window for the one frame Rune takes it from, then put on the clipboard as a PNG.

use std::sync::mpsc::{Receiver, TryRecvError, channel};

use rune::{ClipboardImage, El, SubtreeCaptureOptions, Tx, col, el, text};

use crate::{State, theme};

const KEY: &str = "code-picture";
/// The room around the card.
const MARGIN: f32 = 40.0;
/// The code's own width; a longer line wraps.
const WIDTH: [f32; 2] = [320.0, 960.0];
const SCALE: f32 = 2.0;
/// Beyond this many pixels a picture is taken less sharp, and below 1x it is refused.
const PIXELS: f32 = 40_000_000.0;

/// The block a picture is being taken of.
pub struct Shot {
    lang: String,
    lines: Vec<String>,
    /// The button that asked, and the PNG being made of the picture once Rune has taken it.
    key: String,
    png: Option<Receiver<Result<ClipboardImage, String>>>,
}

fn font() -> rune::TextStyle { theme::mono() }

fn code_width(lines: &[String]) -> f32 {
    let widest = lines.iter().map(|line| rune::text::measure(line, &[], font(), None).0).fold(0.0, f32::max);
    (widest.ceil() + 1.0).clamp(WIDTH[0], WIDTH[1])
}

/// How sharp a picture of these lines may be, or `None` when even 1x is past the bound.
fn scale(lines: &[String]) -> Option<f32> {
    let width = code_width(lines);
    let rows: f32 = lines.iter().map(|line| (rune::text::measure(line, &[], font(), None).0 / width).ceil().max(1.0)).sum();
    let size = (width + 28.0 + 2.0 * MARGIN) * (rows * font().line_height + 60.0 + 2.0 * MARGIN);
    let scale = (PIXELS / size).sqrt().min(SCALE);
    (scale >= 1.0).then_some(scale)
}

/// Take the picture and copy it; the button at `key` says how it went.
pub fn copy(s: &mut State, tx: &mut Tx, key: String, lang: &str, code: &str) {
    if s.code_picture.is_some() { return; }
    let lines: Vec<String> = code.trim_end_matches('\n').split('\n').map(str::to_string).collect();
    let Some(scale) = scale(&lines) else { return failed(s, key, "This code is too long for one picture") };
    s.code_picture = Some(Shot { lang: lang.to_string(), lines, key, png: None });
    // Taken from the next frame, the first that holds the card.
    tx.capture_subtree_with(KEY, SubtreeCaptureOptions::new().scale(scale), |s: &mut State, taken, _tx: &mut Tx| {
        let Some(shot) = s.code_picture.as_mut() else { return };
        let (done, png) = channel();
        shot.png = Some(png);
        // Packing a large picture takes long enough to drop frames.
        std::thread::spawn(move || {
            let _ = done.send(taken.and_then(|pixels| pixels.to_png().map_err(|error| error.to_string())).and_then(|png| ClipboardImage::from_png(png).ok_or_else(|| "it could not be made".to_string())));
        });
    });
}

/// Copy a finished picture. Rune hands one over on a frame and an idle window draws none, so this keeps it awake.
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let Some(shot) = s.code_picture.as_ref() else { return false };
    let image = match shot.png.as_ref().map(Receiver::try_recv) {
        None | Some(Err(TryRecvError::Empty)) => { tx.wake_after(std::time::Duration::from_millis(16)); return false; }
        Some(Ok(image)) => image,
        Some(Err(TryRecvError::Disconnected)) => Err("it could not be made".into()),
    };
    let Some(Shot { key, .. }) = s.code_picture.take() else { return false };
    match image {
        Ok(image) => tx.copy_rich_then(rune::ClipboardContent::default().with_image(image), move |s: &mut State, result, _tx| match result {
            Ok(()) => s.copy_feedback(key, true),
            Err(error) => failed(s, key, &error.to_string()),
        }),
        Err(why) => failed(s, key, &why),
    }
    true
}

fn failed(s: &mut State, key: String, why: &str) {
    s.copy_feedback(key, false);
    s.toasts.push("code-picture", &format!("Could not copy the picture: {why}"), crate::toasts::Kind::Danger, s.now);
}

/// The card, out of sight for as long as the picture takes.
pub fn offscreen(s: &State) -> Option<El> {
    s.code_picture.as_ref().map(|shot| el().key("code-picture-stage").absolute(-20_000.0, 0.0).a11y_hidden().child(card(s, shot)))
}

fn card(s: &State, shot: &Shot) -> El {
    let t = &s.theme;
    let label = awui_view::code_blocks::language_label(Some(shot.lang.as_str()).filter(|lang| !lang.is_empty()));
    let mut card = col().w(code_width(&shot.lines) + 28.0).radius(10.0).clip_rounded(10.0).fill(t.code_bg()).border(1.0, t.hairline());
    if let Some(label) = label { card = card.child(text(label).font(theme::mono_small()).color(t.muted).px(14.0).pt(12.0)); }
    let card = card.child(crate::ui::code_rows(s, "picture", &shot.lang, &shot.lines, false, true, false, font()));
    el().key(KEY).padding(MARGIN).fill(t.bg).child(card)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_block_is_less_sharp_and_an_endless_one_is_refused() {
        let lines = |n: usize| vec!["let x = 1;".to_string(); n];
        assert_eq!(scale(&lines(12)), Some(SCALE));
        assert!(scale(&lines(2_000)).is_some_and(|scale| scale < SCALE));
        assert_eq!(scale(&lines(20_000)), None);
        assert_eq!(code_width(&["x".repeat(5_000)]), WIDTH[1]);
    }
}
