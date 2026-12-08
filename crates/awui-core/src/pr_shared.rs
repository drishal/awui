//! The GitHub pull-request features' shared refusal and UTF-16 bounds. The
//! TypeScript strings measure UTF-16 code units; Rust's byte and character
//! counts are not the same for non-ASCII input.

/// A refusal with the status and code the TypeScript route sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub status: u16,
    pub code: &'static str,
    pub message: String,
}

impl Error {
    pub fn new(status: u16, code: &'static str, message: impl Into<String>) -> Self {
        Self { status, code, message: message.into() }
    }
}

pub fn internal() -> Error {
    Error::new(500, "internal", "Internal error")
}

/// The prefix JavaScript's `slice(0, max)` keeps, without splitting scalar values.
pub fn prefix(text: &str, max: usize) -> String {
    let mut out = String::new();
    let mut units = 0usize;
    for ch in text.chars() {
        units += ch.len_utf16();
        if units > max {
            break;
        }
        out.push(ch);
    }
    out
}

/// The suffix JavaScript's `slice(-max)` keeps, without splitting scalar values.
pub fn suffix(text: &str, max: usize) -> String {
    let mut units = 0usize;
    let mut at = text.len();
    for (offset, ch) in text.char_indices().rev() {
        if units + ch.len_utf16() > max {
            break;
        }
        units += ch.len_utf16();
        at = offset;
    }
    text[at..].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_do_not_split_a_scalar() {
        assert_eq!(prefix("a😀b", 3), "a😀");
        assert_eq!(suffix("a😀b", 3), "😀b");
    }
}
