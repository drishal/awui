//! Prompt links (`src/web/prompt-link.ts`): a URL whose `?prompt=` opens a new chat with text ready to read and send;
//! it never sends. Zero-width, bidirectional-control, and Unicode tag characters are removed and counted. All URL
//! encoding is local and matches `encodeURIComponent`, including the surrogate rule.

use crate::strings::utf16_slice;
use serde::{Deserialize, Serialize};

/// The longest prompt a link may carry, in UTF-16 code units.
pub const MAX_LINKED_PROMPT: usize = 8000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkedPrompt { pub text: String, pub hidden: usize }

fn hidden(unit: u16, next: Option<u16>) -> usize {
    match unit {
        0x200b..=0x200f | 0x202a..=0x202e | 0x2060..=0x2064 | 0x2066..=0x2069 | 0xfeff => 1,
        0xdb40 if next.is_some_and(|next| (0xdc00..=0xdc7f).contains(&next)) => 1,
        _ => 0,
    }
}

/// The cleaned prompt a link carries, truncated before sanitizing, and its count of hidden UTF-16 characters.
pub fn linked_prompt(raw: &str) -> LinkedPrompt {
    let units: Vec<u16> = raw.encode_utf16().take(MAX_LINKED_PROMPT).collect();
    let mut out = Vec::new();
    let mut hidden_count = 0;
    let mut i = 0;
    while i < units.len() {
        let count = hidden(units[i], units.get(i + 1).copied());
        if count > 0 {
            hidden_count += count;
            if units[i] == 0xdb40 { i += 1; }
        } else { out.push(units[i]); }
        i += 1;
    }
    let text = String::from_utf16_lossy(&out).replace("\r\n", "\n").replace('\r', "\n");
    LinkedPrompt { text, hidden: hidden_count }
}

/// A link that opens a new chat with `text` ready to send on this server.
pub fn prompt_link(origin: &str, text: &str) -> String {
    let text = utf16_slice(text, 0, MAX_LINKED_PROMPT);
    format!("{origin}/?prompt={}", encode_uri_component(&text))
}

fn unescaped(b: u8) -> bool { b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')') }

/// Encode exactly the characters JavaScript's `encodeURIComponent` leaves. `String` is already well-formed Unicode;
/// the browser's lone-surrogate exception occurs before this boundary and is represented as replacement text.
pub fn encode_uri_component(text: &str) -> String {
    let mut out = String::new();
    for &b in text.as_bytes() {
        if unescaped(b) { out.push(b as char); }
        else { out.push_str(&format!("%{b:02X}")); }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn carries_text_and_removes_hidden_characters() {
        assert_eq!(prompt_link("https://awui.local", "fix the bug & add tests"), "https://awui.local/?prompt=fix%20the%20bug%20%26%20add%20tests");
        assert_eq!(linked_prompt("read me\u{200b}\u{202e}evil\u{2066}"), LinkedPrompt { text: "read meevil".into(), hidden: 3 });
        assert_eq!(linked_prompt("tag\u{e0041}\u{e0042}").hidden, 2);
        assert_eq!(linked_prompt("a\r\nb").text, "a\nb");
        assert_eq!(linked_prompt("a\rb").text, "a\nb");
        assert_eq!(linked_prompt(&"x".repeat(10000)).text.len(), 8000);
        assert_eq!(linked_prompt("\u{2065}\u{206a}\u{e0080}\u{200a}").hidden, 0);
    }
    #[test]
    fn encodes_reserved_non_ascii_and_surrogate_text() {
        assert_eq!(encode_uri_component("a b&é/😀!~*'()"), "a%20b%26%C3%A9%2F%F0%9F%98%80!~*'()");
        assert_eq!(encode_uri_component("!*'(),/:?@&=+$#[]"), "!*'()%2C%2F%3A%3F%40%26%3D%2B%24%23%5B%5D");
    }
}
