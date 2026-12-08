//! JavaScript string primitives shared by the ported view models. Browser carets are UTF-16 code-unit offsets, not
//! UTF-8 bytes or Unicode scalar counts. Clamping follows `slice`; a slice boundary inside a surrogate pair retains
//! JavaScript's unpaired-surrogate behavior as the replacement character Rust can represent in a `String`.

/// The number of UTF-16 code units in a string.
pub fn utf16_len(text: &str) -> usize { text.encode_utf16().count() }

/// A nonnegative UTF-16 code-unit offset as a UTF-8 byte offset, clamped to the string. Both halves of one surrogate
/// pair map to its first byte; use `utf16_slice` when a JavaScript slice can divide that pair.
pub fn utf16_to_byte(text: &str, offset: usize) -> usize {
    let mut remaining = offset;
    for (byte, c) in text.char_indices() {
        if remaining < c.len_utf16() { return byte; }
        remaining -= c.len_utf16();
    }
    text.len()
}

/// JavaScript `text.slice(start, end)`, with the offsets already interpreted as nonnegative code units.
pub fn utf16_slice(text: &str, start: usize, end: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    let start = start.min(units.len());
    let end = end.max(start).min(units.len());
    String::from_utf16_lossy(&units[start..end])
}

/// ECMAScript's whitespace vocabulary, including the BOM that Rust's `trim` leaves.
pub(crate) fn is_js_whitespace(c: char) -> bool { c.is_whitespace() || c == '\u{feff}' }

/// JavaScript `String.prototype.trim`, including its own whitespace vocabulary.
pub fn trim_js(text: &str) -> &str { text.trim_matches(is_js_whitespace) }

/// JavaScript `String.prototype.trimStart`.
pub fn trim_js_start(text: &str) -> &str { text.trim_start_matches(is_js_whitespace) }

/// JavaScript `String.prototype.trimEnd`.
pub(crate) fn trim_js_end(text: &str) -> &str { text.trim_end_matches(is_js_whitespace) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_offsets_and_surrogate_slices_match_javascript() {
        assert_eq!(utf16_len("a😀漢"), 4);
        assert_eq!(utf16_to_byte("a😀漢", 0), 0);
        assert_eq!(utf16_to_byte("a😀漢", 1), 1);
        assert_eq!(utf16_to_byte("a😀漢", 2), 1);
        assert_eq!(utf16_to_byte("a😀漢", 3), 5);
        assert_eq!(utf16_to_byte("a😀漢", 4), 8);
        assert_eq!(utf16_to_byte("a😀漢", 99), 8);
        assert_eq!(utf16_slice("a😀漢", 1, 3), "😀");
        assert_eq!(utf16_slice("a😀漢", 2, 4), "\u{fffd}漢");
        assert_eq!(utf16_slice("a😀漢", 4, 2), "");
        assert_eq!(utf16_slice("a😀漢", 3, 99), "漢");
    }

    #[test]
    fn trim_uses_the_browsers_whitespace_vocabulary() {
        assert_eq!(trim_js("\u{feff}\u{a0} text \n"), "text");
        assert_eq!(trim_js_start("\t text \n"), "text \n");
        assert_eq!(trim_js_end("\t text \n"), "\t text");
    }
}
