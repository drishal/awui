//! A file viewer's line and byte counts as one compact fact line and one spoken form.
//!
//! The compact form is read at a glance in a header (`10L · 137B`, `1.2kL · 48KB`); the spoken
//! form is the accessible name and tooltip (`10 lines, 137 bytes`). Line counts never put the
//! number after the unit: `L10` would read as line 10. Both forms share one set of thresholds so
//! the native clients word a file alike.

/// One file's facts in the two forms a viewer shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileFacts {
    /// For the drawn line: `10L · 137B`, never `L10`.
    pub compact: String,
    /// For the accessible name and tooltip: `10 lines, 137 bytes`.
    pub spoken: String,
}

/// `lines` and `bytes` as the compact and spoken facts.
pub fn file_facts(lines: u64, bytes: u64) -> FileFacts {
    FileFacts {
        compact: format!("{} · {}", compact_lines(lines), compact_bytes(bytes)),
        spoken: format!("{} {}, {} {}", count_words(lines), if lines == 1 { "line" } else { "lines" }, count_words(bytes), if bytes == 1 { "byte" } else { "bytes" }),
    }
}

/// A line count as `999L`, `1.0kL`, `1.2kL`, `10kL`, `1.0ML`.
pub fn compact_lines(lines: u64) -> String {
    if lines < 1_000 {
        format!("{lines}L")
    } else if lines < 10_000 {
        format!("{:.1}kL", lines as f64 / 1_000.0)
    } else if lines < 1_000_000 {
        format!("{:.0}kL", lines as f64 / 1_000.0)
    } else {
        format!("{:.1}ML", lines as f64 / 1_000_000.0)
    }
}

/// A byte count as `137B`, `1.0KB`, `48KB`, `1.2MB`.
pub fn compact_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes}B")
    } else if bytes < 10 * 1024 {
        format!("{:.1}KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 {
        format!("{:.0}KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1}MB", bytes as f64 / 1024.0 / 1024.0)
    }
}

/// The file viewer's truncated-file note: `48KB` in the same words as the facts line.
pub fn bytes_words(bytes: u64) -> String { compact_bytes(bytes) }

/// A count with thousands separators, for the spoken form.
fn count_words(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (at, ch) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_counts_keep_the_unit_after_the_number() {
        for (lines, compact) in [(0, "0L"), (1, "1L"), (999, "999L"), (1000, "1.0kL"), (1234, "1.2kL"), (10_000, "10kL"), (1_000_000, "1.0ML")] {
            let facts = file_facts(lines, 0);
            assert_eq!(facts.compact, format!("{compact} · 0B"), "{lines} lines");
            assert!(facts.compact.starts_with(|c: char| c.is_ascii_digit()), "a count starts with its figure, never L{lines}");
        }
    }

    #[test]
    fn byte_counts_scale_from_bytes_to_megabytes() {
        for (bytes, compact) in [(0, "0B"), (137, "137B"), (1024, "1.0KB"), (48 * 1024, "48KB"), (5 * 1024 * 1024, "5.0MB")] {
            assert_eq!(file_facts(0, bytes).compact, format!("0L · {compact}"), "{bytes} bytes");
        }
    }

    #[test]
    fn the_spoken_form_spells_out_and_pluralizes_both_counts() {
        assert_eq!(file_facts(0, 0).spoken, "0 lines, 0 bytes");
        assert_eq!(file_facts(1, 1).spoken, "1 line, 1 byte");
        assert_eq!(file_facts(10, 137).spoken, "10 lines, 137 bytes");
        assert_eq!(file_facts(1_000_000, 48 * 1024).spoken, "1,000,000 lines, 49,152 bytes");
    }
}
