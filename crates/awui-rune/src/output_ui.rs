//! A call's complete retained output in the dialog the web's `OutputPanel.tsx` supplies.
//! The opened row shows head and tail; this shows every line of the same bounded record, with Copy.
use rune::{El, col, row, text};
use crate::State;
use crate::theme;

/// `Output · title`, output length and the no-output wording all match `OutputPanel.tsx`.
pub fn dialog(s: &State, window: (f32, f32)) -> Option<El> {
    let id = s.output_full.as_deref()?;
    let (title, output) = s.turns.iter().filter_map(|turn| turn.process.as_ref()).flat_map(|process| process.tools())
        .find(|call| call.id == id)
        .map(|call| (format!("{} {}", call.verb, call.target), call.output.clone()))?;
    let mut body = col().key("output-full-body").w_full().px(20.0).py(14.0).gap(10.0);
    body = body.child(row().w_full().center_y()
        .child(text(if output.is_empty() { "No output yet".into() } else { format!("{} lines", output.split('\n').count()) }).font(theme::small()).color(s.theme.muted).grow(1.0))
        .child(crate::chat_ui::copy_text_button(s, format!("full-output-copy-{id}"), "Copy", "Copied", output.clone())));
    body = body.child(text(if output.is_empty() { " ".into() } else { output }).key("full-output-text").font(theme::mono()).color(s.theme.text_2).wrap());
    let max = (window.0 - 24.0).max(0.0);
    let width = (window.0 * 0.78).clamp(max.min(640.0), max);
    let trigger = format!("output-open-{id}");
    Some(crate::dialog::shell(s, "output-full", &format!("Output · {title}"), width, window, |s| s.output_full = None, body).focus_return(trigger))
}
