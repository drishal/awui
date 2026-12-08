//! Rune's logical keys become PTY bytes through the same Ghostty engine as the web terminal.
//! The legacy map remains for text chunks and for a logical key without an exact physical-key equivalent.
use libghostty_vt::key::{Action, Encoder, Event, Key as GhosttyKey, Mods as GhosttyMods};
use crate::term::screen::Screen;
use rune::{Key, KeyEvent};
#[cfg(test)]
use rune::Mods;

/// Encode a key whose Rune identity maps to one physical key. A screen supplies cursor-key and Kitty modes;
/// without one, the legacy protocol applies. Text chunks stay on the fallback because they have no physical-key identity.
pub fn encode(key: &KeyEvent, screen: Option<&Screen>) -> Option<Vec<u8>> {
    let (physical, command) = match &key.key {
        Key::Enter => (GhosttyKey::Enter, false),
        Key::Backspace => (GhosttyKey::Backspace, false),
        Key::Tab => (GhosttyKey::Tab, false),
        Key::Escape => (GhosttyKey::Escape, false),
        Key::Up => (GhosttyKey::ArrowUp, false),
        Key::Down => (GhosttyKey::ArrowDown, false),
        Key::Right => (GhosttyKey::ArrowRight, false),
        Key::Left => (GhosttyKey::ArrowLeft, false),
        Key::Home => (GhosttyKey::Home, false),
        Key::End => (GhosttyKey::End, false),
        Key::Delete => (GhosttyKey::Delete, false),
        Key::Insert => (GhosttyKey::Insert, false),
        Key::PageUp => (GhosttyKey::PageUp, false),
        Key::PageDown => (GhosttyKey::PageDown, false),
        Key::Command(c) => (command_key(*c)?, true),
        _ => return None,
    };
    let mods = &key.mods;
    let mut ghostty_mods = GhosttyMods::empty();
    ghostty_mods.set(GhosttyMods::SHIFT, mods.shift);
    ghostty_mods.set(GhosttyMods::ALT, mods.alt);
    // `Command` carries the primary modifier in its key identity, even when a synthetic event has empty mods.
    ghostty_mods.set(GhosttyMods::CTRL, mods.ctrl || (!cfg!(target_os = "macos") && mods.cmd) || (command && !cfg!(target_os = "macos")));
    ghostty_mods.set(GhosttyMods::SUPER, mods.logo || (cfg!(target_os = "macos") && (mods.cmd || command)));

    let mut encoder = Encoder::new().ok()?;
    let mut event = Event::new().ok()?;
    event.set_action(Action::Press).set_key(physical).set_mods(ghostty_mods);
    // No layout text: Ghostty derives commands from the physical key and modifiers below.
    if let Key::Command(c) = &key.key {
        event.set_unshifted_codepoint(c.to_ascii_lowercase());
    }
    event.set_utf8(None::<String>);
    let mut bytes = Vec::with_capacity(16);
    // Sync on each key: a program can change keyboard modes in any output chunk.
    if let Some(screen) = screen { encoder.set_options_from_terminal(screen.terminal()); }
    encoder.encode_to_vec(&event, &mut bytes).ok()?;
    Some(bytes)
}

/// The old mapping accepts multi-character text events and recognizes Cmd's control-byte conventions directly.
pub fn fallback(key: &KeyEvent) -> Option<Vec<u8>> {
    let seq = |s: &str| Some(s.as_bytes().to_vec());
    match &key.key {
        Key::Text(t) if !key.mods.cmd => Some(t.as_bytes().to_vec()),
        Key::Command(c) if c.is_ascii_alphabetic() => Some(vec![(c.to_ascii_lowercase() as u8) & 0x1f]),
        Key::Command('[') => Some(vec![0x1b]),
        Key::Command('\\') => Some(vec![0x1c]),
        Key::Command(']') => Some(vec![0x1d]),
        Key::Command(' ') => Some(vec![0]),
        Key::Enter => seq("\r"),
        Key::Backspace => Some(vec![0x7f]),
        Key::Tab if key.mods.shift => seq("\x1b[Z"),
        Key::Tab => seq("\t"),
        Key::Escape => seq("\x1b"),
        Key::Up => seq("\x1b[A"),
        Key::Down => seq("\x1b[B"),
        Key::Right => seq("\x1b[C"),
        Key::Left => seq("\x1b[D"),
        Key::Home => seq("\x1b[H"),
        Key::End => seq("\x1b[F"),
        Key::Delete => seq("\x1b[3~"),
        Key::Insert => seq("\x1b[2~"),
        Key::PageUp => seq("\x1b[5~"),
        Key::PageDown => seq("\x1b[6~"),
        _ => None,
    }
}

fn command_key(c: char) -> Option<GhosttyKey> {
    Some(match c.to_ascii_lowercase() {
        'a' => GhosttyKey::A, 'b' => GhosttyKey::B, 'c' => GhosttyKey::C, 'd' => GhosttyKey::D, 'e' => GhosttyKey::E,
        'f' => GhosttyKey::F, 'g' => GhosttyKey::G, 'h' => GhosttyKey::H, 'i' => GhosttyKey::I, 'j' => GhosttyKey::J,
        'k' => GhosttyKey::K, 'l' => GhosttyKey::L, 'm' => GhosttyKey::M, 'n' => GhosttyKey::N, 'o' => GhosttyKey::O,
        'p' => GhosttyKey::P, 'q' => GhosttyKey::Q, 'r' => GhosttyKey::R, 's' => GhosttyKey::S, 't' => GhosttyKey::T,
        'u' => GhosttyKey::U, 'v' => GhosttyKey::V, 'w' => GhosttyKey::W, 'x' => GhosttyKey::X, 'y' => GhosttyKey::Y,
        'z' => GhosttyKey::Z, '[' => GhosttyKey::BracketLeft, '\\' => GhosttyKey::Backslash, ']' => GhosttyKey::BracketRight,
        ' ' => GhosttyKey::Space, _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(key: Key, mods: Mods) -> KeyEvent { KeyEvent { key, mods } }

    #[test]
    fn ghostty_encodes_control_arrows_enter_and_backspace() {
        assert_eq!(encode(&press(Key::Command('c'), Mods { cmd: true, ..Mods::default() }), None), Some(vec![3]));
        assert_eq!(encode(&press(Key::Up, Mods::default()), None), Some(b"\x1b[A".to_vec()));
        assert_eq!(encode(&press(Key::Down, Mods::default()), None), Some(b"\x1b[B".to_vec()));
        assert_eq!(encode(&press(Key::Right, Mods::default()), None), Some(b"\x1b[C".to_vec()));
        assert_eq!(encode(&press(Key::Left, Mods::default()), None), Some(b"\x1b[D".to_vec()));
        assert_eq!(encode(&press(Key::Enter, Mods::default()), None), Some(b"\r".to_vec()));
        assert_eq!(encode(&press(Key::Backspace, Mods::default()), None), Some(vec![0x7f]));
    }

    #[test]
    fn text_stays_literal_and_unknown_chords_keep_their_fallback() {
        assert_eq!(encode(&press(Key::Text("ls".into()), Mods::default()), None), None);
        assert_eq!(fallback(&press(Key::Text("ls".into()), Mods::default())), Some(b"ls".to_vec()));
        assert_eq!(encode(&press(Key::Command(','), Mods { cmd: true, ..Mods::default() }), None), None);
        assert_eq!(fallback(&press(Key::Command(','), Mods { cmd: true, ..Mods::default() })), None);
    }

    #[test]
    fn an_application_cursor_mode_changes_arrows() {
        let mut screen = Screen::new(40, 8).unwrap();
        screen.feed(b"\x1b[?1h");
        assert_eq!(encode(&press(Key::Up, Mods::default()), Some(&screen)), Some(b"\x1bOA".to_vec()));
    }
}
