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
    let mut body = col().key("output-full-body").w_full().px(18.0).pt(0.0).pb(18.0).gap(8.0);
    body = body.child(row().w_full().center_y()
        .child(text(if output.is_empty() { "No output yet".into() } else { format!("{} lines", output.split('\n').count()) }).font(theme::small()).color(s.theme.muted).grow(1.0))
        .child(crate::chat_ui::copy_text_button(s, format!("full-output-copy-{id}"), "Copy", "Copied", output.clone())));
    body = body.child(col().w_full().radius(8.0).fill(s.theme.code_bg()).px(12.0).py(10.0).child(text(if output.is_empty() { " ".into() } else { output }).key("full-output-text").font(rune::TextStyle::new(12.5, 400.0).lh(20.0).mono()).color(s.theme.text_2).wrap()));
    let width = crate::dialog::width(480.0, window);
    let trigger = format!("output-open-{id}");
    Some(crate::dialog::shell(s, "output-full", &format!("Output · {title}"), width, window, |s| s.output_full = None, body).focus_return(trigger))
}
