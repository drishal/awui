//! Composer-only key handling: ↑/↓ walk this chat's sent prompts through `awui-view::prompt_history`,
//! Enter/Shift+Enter and Tab/Shift+Tab continue and indent Markdown lists through `awui-view::list_continue`.
//! Mirrors the keyboard leg of `Composer.tsx` (its `onKeyDown` at 268-293 and the `list-continue`
//! branch in its submit handler).
//!
//! The composer TextInput takes the callback via `on_key`: returning `true` consumes the key,
//! `false` leaves the editor to do its usual work.

use rune::{Key, KeyEvent, TextEdit, Tx};

use awui_view::list_continue::{continue_list, indent_list};
use awui_view::prompt_history::{RecallStep, recall_step};

use crate::State;

/// Handle one key event on the composer. False lets the editor's own handling run.
pub fn composer_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    // The global tab chords (Ctrl+[/], Ctrl+W, Alt+Shift+T) answer from the composer too, as the
    // web's capture listener does; a focused editor would otherwise take them itself.
    if crate::tab_browser::global_tab_chord(s, ev) {
        return true;
    }
    // Mod+Shift+D starts or stops dictation from the composer too (the web's capture listener);
    // Escape discards a running recording before the editor sees it.
    if crate::voice_ui::key_down(s, ev) {
        return true;
    }
    if ev.key == Key::Escape && crate::voice_ui::escape(s) {
        return true;
    }
    // Alt+S parks the draft (`stash_ui`): the web matches the physical S key, so the base letter
    // counts beside the typed one (Option+S types ß on macOS, where the base letter is still s).
    if ev.mods.alt && !ev.mods.ctrl && !ev.mods.cmd {
        let base = tx.key_base().map_or(false, |c| c.eq_ignore_ascii_case(&'s'));
        let typed = matches!(&ev.key, Key::Text(t) if t.eq_ignore_ascii_case("s"));
        if base || typed {
            crate::stash_ui::stash_now(s);
            return true;
        }
        return false;
    }
    // Ctrl/Logo+Alt+Enter sends and opens a new chat (the web's submit-then-new-chat chord),
    // only while nothing runs; a refused or empty send stays in this chat.
    let primary = ev.mods.ctrl || ev.mods.cmd;
    // Mod+Z with an Undo toast standing is the mark undo, not a text undo (the web's global
    // shortcut outranks the textarea's while its card shows).
    if ev.is_command('z') && crate::toasts::run_front_undo(s) {
        return true;
    }
    if primary && ev.mods.alt && matches!(ev.key, Key::Enter) {
        // Consumed in every state: while a run goes the chord does nothing (the web's !busy
        // guard), and falling through would let the editor submit instead.
        if !s.working && !s.compacting {
            let before = s.draft.text.clone();
            s.send_mode(crate::composer_send::SendMode::Normal, tx);
            if s.session.is_some() && !before.trim().is_empty() && s.draft.text.trim().is_empty() {
                s.show_start();
            }
        }
        return true;
    }
    // Ctrl/Logo+Shift+Enter while a run goes: this draft becomes the chain's next step, sent
    // once the run is over (the web's addThen chord). Consumed whole, like the chord above.
    if primary && ev.mods.shift && !ev.mods.alt && matches!(ev.key, Key::Enter) && (s.working || s.compacting) {
        crate::chain_ui::add_then(s);
        return true;
    }
    // Ctrl/Logo+anything else is the harness/global budget, never a composer edit.
    if primary {
        return false;
    }
    if !ev.mods.shift && matches!(ev.key, Key::Tab | Key::Right) && crate::composer_ui::take_suggestion(s) {
        return true;
    }
    if ev.key == Key::Escape && crate::composer_ui::suggestion(s).is_some() {
        if let Some(session) = &s.session { s.declined_suggestions.put_away(&session.value); }
        return true;
    }
    match &ev.key {
        Key::Up => history_key(s, true),
        Key::Down => history_key(s, false),
        // Shift+Enter starts a new list item rather than the editor's plain newline, as the web
        // `continueList` does. A plain Enter is the editor's submit and is left to it.
        Key::Enter if ev.mods.shift => continue_key(s),
        // Tab goes to a saved prompt's next blank (Shift+Tab back) before it indents a list,
        // as the web's `nextBlank` leg does; otherwise the editor moves focus.
        Key::Tab => blank_key(s, ev.mods.shift) || indent_key(s, ev.mods.shift),
        // Typing a real character ends a walk through the history (the web clears `recall`).
        Key::Text(_) | Key::Backspace | Key::Delete => {
            s.recall = None;
            false
        }
        _ => false,
    }
}

/// The chat's user texts, newest first, repeated once on a same-text resend (mirrors `sentPrompts`).
///
/// `awui_view::prompt_history::sent_prompts` takes the wire-shaped `awui_client::ChatItem`; doing it
/// against the view-layer items here avoids a ser/de per keystroke while keeping the same ordering
/// and the same trim semantics (`trim_js`).
fn chat_prompts(items: &[awui_view::turns::ChatItem]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in items.iter().rev() {
        if let awui_view::turns::ChatItem::User(u) = item {
            let text = awui_view::strings::trim_js(&u.text).to_string();
            if !text.is_empty() && out.last() != Some(&text) {
                out.push(text);
            }
        }
    }
    out
}

/// Recall through this chat's sent prompts. `up` walks back, `down` walks forward and past the
/// newest returns the empty draft. Edits are reflected in State immediately so the caret lands
/// where the web puts it (end of the recalled prompt).
fn history_key(s: &mut State, up: bool) -> bool {
    let prompts = chat_prompts(&s.chat_items);
    let caret_bytes = s.draft.range().1;
    // Convert the byte offset into the UTF-16 code-unit caret the shared module expects.
    let caret_utf16 = utf16_caret(&s.draft.text, caret_bytes);
    let Some(RecallStep { recall, text }) = recall_step(&prompts, s.recall.as_ref(), up, &s.draft.text, caret_utf16) else {
        return false;
    };
    let mut draft = TextEdit::new(&text);
    draft.focused = true;
    draft.set_caret(text.len());
    s.draft = draft;
    s.recall = recall;
    true
}

/// Continue the current Markdown list on Shift+Enter. When the caret sits on a list item, the next
/// one starts pre-populated (a number increments, a task box comes back unchecked); an empty item
/// ends the list and removes the blank marker line.
fn continue_key(s: &mut State) -> bool {
    let caret_utf16 = utf16_caret(&s.draft.text, s.draft.range().1);
    let Some(step) = continue_list(&s.draft.text, caret_utf16) else { return false };
    apply_text(s, &step.text, step.caret);
    true
}

/// Select the next `{{blank}}` of a saved prompt (the web's Tab leg): forward from the
/// selection's end, back from its start, wrapping at both ends. When the only blank found is
/// the one already selected the key falls through to list indent, as the web's guard does.
fn blank_key(s: &mut State, back: bool) -> bool {
    let (from_b, to_b) = (s.draft.range().0, s.draft.range().1);
    let from = utf16_caret(&s.draft.text, from_b);
    let to = utf16_caret(&s.draft.text, to_b);
    let at = if back { from } else { to };
    let Some(blank) = awui_view::prompt_blanks::next_blank(&s.draft.text, at, back) else { return false };
    if blank.start == from && blank.end == to { return false; }
    let start = awui_view::strings::utf16_to_byte(&s.draft.text, blank.start);
    let end = awui_view::strings::utf16_to_byte(&s.draft.text, blank.end);
    s.draft.set_selection(start, end);
    true
}

/// Indent or outdent the list items the selection touches, exactly as `list-continue.ts` does.
/// Returns false when the selection has no list lines so Tab can fall through to focus movement.
fn indent_key(s: &mut State, outdent: bool) -> bool {
    let (from_b, to_b) = (s.draft.range().0, s.draft.range().1);
    let from = utf16_caret(&s.draft.text, from_b);
    let to = utf16_caret(&s.draft.text, to_b);
    let Some(step) = indent_list(&s.draft.text, from, to, outdent) else { return false };
    apply_text(s, &step.text, step.to);
    true
}

/// Write the produced text into State.draft, dropping the history walk and putting the caret at
/// `caret_utf16` (the shared modules all count in UTF-16 units, the runtime counts in bytes).
fn apply_text(s: &mut State, text: &str, caret_utf16: usize) {
    let bytes = byte_caret(text, caret_utf16);
    let mut draft = TextEdit::new(text);
    draft.focused = true;
    draft.set_caret(bytes);
    s.draft = draft;
    s.recall = None;
}

/// Byte index → UTF-16 code-unit index, bounded inside the text.
fn utf16_caret(text: &str, bytes: usize) -> usize {
    let end = bytes.min(text.len());
    awui_view::strings::utf16_len(&text[..end])
}

/// UTF-16 code-unit index → byte index, bounded to a char boundary.
fn byte_caret(text: &str, utf16: usize) -> usize {
    let mut units = 0;
    for (bytes, ch) in text.char_indices() {
        if units >= utf16 { return bytes; }
        units += ch.len_utf16();
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caret_conversions_round_trip_through_astral_text() {
        let text = "a\u{1f600}b";
        let utf = utf16_caret(text, "a".len()); // after the 'a'
        assert_eq!(utf, 1);
        // "😀" is two UTF-16 units but one char.
        let utf = utf16_caret(text, "a".len() + "\u{1f600}".len());
        assert_eq!(utf, 3);
        assert_eq!(byte_caret(text, 3), "a".len() + "\u{1f600}".len());
        // Past the end clamps to len.
        assert_eq!(byte_caret(text, 99), text.len());
    }

    #[test]
    fn list_continuation_is_what_the_web_produces() {
        // Sanity check on the wiring: the shared module's behaviour survives the conversion.
        let text = "- one";
        let step = continue_list(text, 5).expect("a list item continues");
        assert_eq!(step.text, "- one\n- ");
        assert_eq!(step.caret, 8);
        assert_eq!(byte_caret(&step.text, step.caret), step.text.len());
    }
}
