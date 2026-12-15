//! The harnesses' own marks as Rune pixels: the web draws each as a CSS mask of its PNG (a harness hue behind an alpha
//! shape), so every PNG is decoded once into white-with-alpha and drawn with `pixels_tint`, which keeps one logo in
//! every hue and every scheme. The PNGs are the web's (`src/web/public/harness-marks`, with their licences beside them);
//! a harness with none (an ACP agent) has no mark, and its row draws a monogram in the same tile.
use std::cell::RefCell;
use std::collections::HashMap;

use rune::Pixels;

const MARKS: [(&str, &[u8]); 8] = [
    ("pi", include_bytes!("../assets/harness-marks/pi.png")),
    ("omp", include_bytes!("../assets/harness-marks/omp.png")),
    ("claude", include_bytes!("../assets/harness-marks/claude.png")),
    ("codex", include_bytes!("../assets/harness-marks/codex.png")),
    ("opencode", include_bytes!("../assets/harness-marks/opencode.png")),
    ("hermes", include_bytes!("../assets/harness-marks/hermes.png")),
    ("grok", include_bytes!("../assets/harness-marks/grok.png")),
    ("dsh", include_bytes!("../assets/harness-marks/dsh.png")),
];

thread_local! {
    static DECODED: RefCell<HashMap<String, Option<Pixels>>> = RefCell::new(HashMap::new());
}

/// The mark of a built-in harness (an instance named `claude-work` wears its base's), decoded on first use.
pub fn mark(harness_id: &str) -> Option<Pixels> {
    let base = MARKS.iter().map(|(id, _)| *id).find(|id| harness_id == *id || harness_id.strip_prefix(id).is_some_and(|rest| rest.starts_with('-')))?;
    DECODED.with(|cache| {
        cache.borrow_mut().entry(base.to_string()).or_insert_with(|| {
            let (_, bytes) = MARKS.iter().find(|(id, _)| *id == base)?;
            let (width, height, rgba) = decode_alpha_mask(bytes)?;
            Some(Pixels::from_rgba(width, height, rgba))
        }).clone()
    })
}

/// A harness's hue from the server's accent token (`HarnessStatus.accent`), as this theme has it. The web's
/// `--rare` and `--brown` have no Rune token, so they borrow the nearest hue the theme does have.
pub(crate) fn accent(t: &crate::theme::Theme, token: &str) -> rune::Color {
    match token {
        "link" => t.link,
        "thinking" => t.thinking,
        "orange" => t.orange,
        "info" => t.info,
        "ok" => t.ok,
        "rare" => crate::theme::srgb_mix(t.warn, t.text, 0.1),
        "brown" => crate::theme::srgb_mix(t.orange, t.text_2, 0.4),
        "accent" => t.accent,
        _ => t.muted,
    }
}

/// A PNG as white pixels with its own alpha, whatever colour type it was saved in.
fn decode_alpha_mask(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let data = &buf[..info.buffer_size()];
    let alphas: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => data.chunks_exact(4).map(|px| px[3]).collect(),
        png::ColorType::GrayscaleAlpha => data.chunks_exact(2).map(|px| px[1]).collect(),
        // No alpha channel: the mark is a dark shape on white, so a darker pixel is more of the mark.
        png::ColorType::Rgb => data.chunks_exact(3).map(|px| 255 - ((u16::from(px[0]) + u16::from(px[1]) + u16::from(px[2])) / 3) as u8).collect(),
        png::ColorType::Grayscale => data.iter().map(|g| 255 - g).collect(),
        png::ColorType::Indexed => return None,
    };
    let mut rgba = Vec::with_capacity(alphas.len() * 4);
    for a in alphas { rgba.extend_from_slice(&[255, 255, 255, a]); }
    Some((info.width, info.height, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_mark_decodes_to_a_non_empty_alpha_mask() {
        for (id, _) in MARKS {
            let mark = mark(id).unwrap_or_else(|| panic!("{id} did not decode"));
            let drawn = mark.with_rgba(|_, _, rgba| rgba.chunks_exact(4).filter(|px| px[3] > 8).count()).unwrap_or(0);
            assert!(drawn > 40, "{id} drew {drawn} pixels");
        }
        assert!(mark("claude-work").is_some(), "an instance wears its base's mark");
        assert!(mark("acp-agent").is_none());
    }
}
