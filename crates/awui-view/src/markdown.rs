//! Assistant Markdown policy shared with the web renderer (`src/web/components/Markdown.tsx`):
//! which link destinations may be links (`safeUrl`), and how a lone tilde stays literal
//! (`remark-gfm`'s `singleTilde: false`).
//!
//! The tilde rule is exposed as byte ranges to rewrite because the parser is pre-parse: a `~`
//! that is not part of a `~~` run becomes `\~`, so the GFM strikethrough extension sees no
//! single-tilde delimiter. The scan skips inline code, link destinations, HTML tags and bare
//! URLs, where a backslash is either content or breaks the token.

use std::ops::Range;

const SAFE_SCHEMES: [&str; 3] = ["http", "https", "mailto"];

/// Whether `url` may be drawn as a link: only http, https and mailto, the web's `safeUrl`.
/// A relative or scheme-less URL resolves against a base the web treats as invalid and is refused.
pub fn safe_url(url: &str) -> bool {
    let trimmed = url.trim_matches(|c: char| c <= ' ');
    if trimmed.is_empty() {
        return false;
    }
    // A protocol-relative URL (`//host/path`) resolves to https and is allowed by the web.
    if let Some(rest) = trimmed.strip_prefix("//") {
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let host = &rest[..end];
        return !host.is_empty() && !host.chars().any(char::is_whitespace);
    }
    let Some(colon) = trimmed.find(':') else {
        return false;
    };
    let scheme = &trimmed[..colon];
    if !valid_scheme(scheme) {
        return false;
    }
    let lower = scheme.to_ascii_lowercase();
    if lower == "mailto" {
        return true;
    }
    if !SAFE_SCHEMES[..2].contains(&lower.as_str()) {
        return false;
    }
    let Some(after) = trimmed[colon + 1..].strip_prefix("//") else {
        return false;
    };
    let end = after.find(['/', '?', '#']).unwrap_or(after.len());
    let host = &after[..end];
    !host.is_empty() && !host.chars().any(|c| c.is_whitespace() || c == '\\')
}

fn valid_scheme(scheme: &str) -> bool {
    let mut chars = scheme.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// The byte ranges of lone tildes that must be escaped for GFM's single-tilde strikethrough to
/// stay off. A run of exactly two tildes is a strikethrough marker and stays as written; every
/// other run is escaped one tilde at a time.
pub fn single_tilde_escapes(src: &str) -> Vec<Range<usize>> {
    let mut edits = Vec::new();
    let bytes = src.as_bytes();
    let mut i = 0usize;
    let mut line_start = true;
    while i < src.len() {
        if line_start {
            let spaces = bytes[i..].iter().take_while(|b| **b == b' ').count();
            if spaces <= 3 && bytes.get(i + spaces) == Some(&b'[') {
                if let Some(close) = src[i + spaces + 1..].find(']') {
                    let after = i + spaces + 1 + close + 1;
                    if bytes.get(after) == Some(&b':') {
                        i = src[after..].find('\n').map_or(src.len(), |nl| after + nl + 1);
                        continue;
                    }
                }
            }
        }
        let b = bytes[i];
        if b == b'\n' {
            line_start = true;
            i += 1;
            continue;
        }
        if b == b' ' || b == b'\t' {
            i += 1;
            continue;
        }
        line_start = false;
        if b == b'\\' {
            i += 1;
            if i < src.len() {
                i += src[i..].chars().next().map_or(1, char::len_utf8);
            }
            continue;
        }
        if b == b'`' {
            let run = byte_run(bytes, i, b'`');
            if let Some(end) = closing_backticks(src, i + run, run) {
                i = end;
                continue;
            }
            i += run;
            continue;
        }
        if b == b'<' {
            if let Some(end) = tag_or_autolink_end(src, i) {
                i = end;
                continue;
            }
        }
        if b == b']' && bytes.get(i + 1) == Some(&b'(') {
            if let Some(end) = link_destination_end(src, i + 2) {
                i = end;
                continue;
            }
        }
        if b == b'~' {
            let run = byte_run(bytes, i, b'~');
            if run != 2 {
                for at in i..i + run {
                    edits.push(at..at + 1);
                }
            }
            i += run;
            continue;
        }
        if let Some(end) = bare_url_end(src, i) {
            i = end;
            continue;
        }
        i += src[i..].chars().next().map_or(1, char::len_utf8);
    }
    edits
}

/// `src` with every lone tilde escaped (`\~`), the pre-parse form the Markdown builder uses.
pub fn single_tilde_safe(src: &str) -> String {
    let edits = single_tilde_escapes(src);
    if edits.is_empty() {
        return src.to_string();
    }
    let mut out = String::with_capacity(src.len() + edits.len());
    let mut at = 0usize;
    for range in edits {
        out.push_str(&src[at..range.start]);
        out.push_str("\\~");
        at = range.end;
    }
    out.push_str(&src[at..]);
    out
}

fn byte_run(bytes: &[u8], at: usize, byte: u8) -> usize {
    bytes[at..].iter().take_while(|b| **b == byte).count()
}

fn closing_backticks(src: &str, from: usize, run: usize) -> Option<usize> {
    let bytes = src.as_bytes();
    let mut i = from;
    while i < src.len() {
        if bytes[i] == b'`' {
            let length = byte_run(bytes, i, b'`');
            if length == run {
                return Some(i + length);
            }
            i += length;
            continue;
        }
        i += src[i..].chars().next().map_or(1, char::len_utf8);
    }
    None
}

/// The end of a `<...>` HTML tag or autolink, when the inner text looks like one.
fn tag_or_autolink_end(src: &str, at: usize) -> Option<usize> {
    let close = src[at + 1..].find('>')?;
    let inner = &src[at + 1..at + 1 + close];
    if inner.is_empty() {
        return None;
    }
    let looks_like = inner.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?'))
        || inner.contains('@')
        || inner.contains("://");
    looks_like.then_some(at + 1 + close + 1)
}

/// The end of an inline link's `(destination "title")`, balancing parentheses and skips.
fn link_destination_end(src: &str, from: usize) -> Option<usize> {
    let bytes = src.as_bytes();
    let mut i = from;
    let mut depth = 1usize;
    let mut angle = false;
    let mut quote: Option<u8> = None;
    while i < src.len() {
        let b = bytes[i];
        if b == b'\\' {
            i += 1;
            if i < src.len() {
                i += src[i..].chars().next().map_or(1, char::len_utf8);
            }
            continue;
        }
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if angle {
            if b == b'>' {
                angle = false;
            }
            i += 1;
            continue;
        }
        match b {
            b'<' if depth == 1 => angle = true,
            b'"' | b'\'' if depth == 1 => quote = Some(b),
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
        i += src[i..].chars().next().map_or(1, char::len_utf8);
    }
    None
}

fn bare_url_end(src: &str, at: usize) -> Option<usize> {
    let rest = &src[at..];
    let (prefix, www) = if rest.get(..8).is_some_and(|s| s.eq_ignore_ascii_case("https://")) {
        (8, false)
    } else if rest.get(..7).is_some_and(|s| s.eq_ignore_ascii_case("http://")) {
        (7, false)
    } else if rest.starts_with("www.") {
        (4, true)
    } else {
        return None;
    };
    if let Some(prev) = src[..at].chars().next_back() {
        if prev.is_ascii_alphanumeric() {
            return None;
        }
        if www && matches!(prev, '_' | '.' | '@' | '/') {
            return None;
        }
    }
    let end = rest.find(|c: char| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '"')).unwrap_or(rest.len());
    (end > prefix).then_some(at + end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_url_allows_only_http_https_and_mailto_like_the_web() {
        for url in [
            "https://example.com/a?b=1#c", "http://example.com", "HTTPS://Example.com/x",
            "mailto:a@b.co", "mailto:?subject=hi", "//example.com/x", "https://ex.com/~user", "http://localhost:4783/a",
        ] {
            assert!(safe_url(url), "{url} should be safe");
        }
        for url in [
            "javascript:alert(1)", "data:text/html,x", "file:///etc/passwd", "ftp://x.com", "/relative/path",
            "relative", "#frag", "./a", "https:foo", "http:", "http://", "www.example.com", "tel:+123", "", "  ",
        ] {
            assert!(!safe_url(url), "{url:?} should be refused");
        }
    }

    #[test]
    fn escapes_lone_tildes_and_leaves_double_tildes_alone() {
        let recorded = "growth of ~5% to ~10%, and ~~this part is gone~~";
        assert_eq!(single_tilde_safe(recorded), "growth of \\~5% to \\~10%, and ~~this part is gone~~");
        assert_eq!(single_tilde_safe("~a~ and ~~b~~"), "\\~a\\~ and ~~b~~");
        assert_eq!(single_tilde_safe("a ~~~b~~~ c"), "a \\~\\~\\~b\\~\\~\\~ c");
        assert_eq!(single_tilde_safe("x ~~a~ y~~ z"), "x ~~a\\~ y~~ z");
        assert_eq!(single_tilde_safe("a ~ b ~ c"), "a \\~ b \\~ c");
    }

    #[test]
    fn skips_code_link_destinations_html_and_urls() {
        assert_eq!(single_tilde_safe("`~a~` and ~b~"), "`~a~` and \\~b\\~");
        assert_eq!(single_tilde_safe("a \\~b\\~ c"), "a \\~b\\~ c");
        assert_eq!(single_tilde_safe("[~label~](https://ex.com/~d) and [~~gone~~](https://ex.com/~~d)"), "[\\~label\\~](https://ex.com/~d) and [~~gone~~](https://ex.com/~~d)");
        assert_eq!(single_tilde_safe("<span title=\"~t~\">x</span>"), "<span title=\"~t~\">x</span>");
        assert_eq!(single_tilde_safe("https://ex.com/~user and ~ok~"), "https://ex.com/~user and \\~ok\\~");
        assert_eq!(single_tilde_safe("[ref]: https://ex.com/~title\n~body~"), "[ref]: https://ex.com/~title\n\\~body\\~");
        assert_eq!(single_tilde_escapes("~~kept~~"), Vec::<Range<usize>>::new());
    }
}
