//! Reading a project document beside chat (`src/web/document-reader.ts`, pure parts ported): source types,
//! matching indexed paths, and an outline derived from Markdown source. The server remains the path/listing gate;
//! the reader never opens a path or pretends a binary is prose. `scrollToHeading` is intentionally not ported:
//! it requires an HTMLElement and scrolling, not a native pure decision.

use crate::strings::{trim_js, utf16_slice};
use serde::{Deserialize, Serialize};

/// A source representation the document reader can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DocumentFormat { Markdown, Text, Json, Table }

/// The source type offered by the reader.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentKind {
    pub supported: bool,
    pub format: DocumentFormat,
    pub kind: String,
}

/// One plain heading's level, text without inline emphasis, and 1-based source line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentHeading { pub level: usize, pub text: String, pub line: usize }

fn ascii_lower(text: &str) -> String { text.chars().flat_map(char::to_lowercase).collect() }

/// Deterministic en-US ordering for ordinary document paths: compare letters and accents before case.
/// This is a bounded path collation, not ICU for every language or normalization form.
fn locale_path_less(a: &str, b: &str) -> std::cmp::Ordering {
    fn base(ch: char) -> (u32, usize, u32) {
        let (base, accent) = match ch {
            'á' | 'Á' => ('a', 1), 'à' | 'À' => ('a', 2), 'â' | 'Â' => ('a', 3), 'ä' | 'Ä' => ('a', 4),
            'é' | 'É' => ('e', 1), 'è' | 'È' => ('e', 2), 'ê' | 'Ê' => ('e', 3), 'ë' | 'Ë' => ('e', 4),
            'í' | 'Í' => ('i', 1), 'ì' | 'Ì' => ('i', 2), 'î' | 'Î' => ('i', 3), 'ï' | 'Ï' => ('i', 4),
            'ó' | 'Ó' => ('o', 1), 'ò' | 'Ò' => ('o', 2), 'ô' | 'Ô' => ('o', 3), 'ö' | 'Ö' => ('o', 4),
            'ú' | 'Ú' => ('u', 1), 'ù' | 'Ù' => ('u', 2), 'û' | 'Û' => ('u', 3), 'ü' | 'Ü' => ('u', 4),
            'ñ' | 'Ñ' => ('n', 1), 'ç' | 'Ç' => ('c', 1), _ => (ch, 0),
        };
        let lower = base.to_lowercase().next().unwrap_or(base) as u32;
        let family = if char::from_u32(lower).is_some_and(char::is_alphabetic) { 2 } else if lower as u8 as char >= '0' && lower as u8 as char <= '9' { 1 } else { 0 };
        (family, accent, lower)
    }
    let mut left = a.chars();
    let mut right = b.chars();
    loop {
        let (left_char, right_char) = (left.next(), right.next());
        let (Some(left_char), Some(right_char)) = (left_char, right_char) else { return a.chars().count().cmp(&b.chars().count()).then_with(|| a.cmp(b)); };
        let (af, am, al) = base(left_char);
        let (bf, bm, bl) = base(right_char);
        if af != bf { return af.cmp(&bf); }
        if al != bl { return al.cmp(&bl); }
        if am != bm { return am.cmp(&bm); }
    }
}

fn locale_path_case_less(a: &str, b: &str) -> std::cmp::Ordering {
    // Case is the tertiary comparison in the English collation: lowercase before uppercase.
    for (left, right) in a.chars().zip(b.chars()) {
        match (left.is_lowercase(), right.is_lowercase()) {
            (true, false) => return std::cmp::Ordering::Less,
            (false, true) => return std::cmp::Ordering::Greater,
            _ => if left != right { return left.cmp(&right); },
        }
    }
    a.cmp(b)
}
/// Identify the reader's deliberately bounded document types by filename (`documentKind`).
pub fn document_kind(path: &str) -> Option<DocumentKind> {
    let base = path.rsplit('/').next().unwrap_or(path);
    let dot = base.rfind('.');
    let extension = &base[dot.map_or(0, |index| index + 1)..];
    let (format, kind) = match ascii_lower(extension).as_str() {
        "md" | "markdown" => (DocumentFormat::Markdown, "Markdown"),
        "txt" | "text" => (DocumentFormat::Text, "Plain text"),
        "log" => (DocumentFormat::Text, "Log"),
        "rst" => (DocumentFormat::Text, "Plain text"),
        "json" => (DocumentFormat::Json, "JSON"),
        "jsonl" => (DocumentFormat::Text, "JSON Lines"),
        "csv" => (DocumentFormat::Table, "CSV"),
        "tsv" => (DocumentFormat::Table, "TSV"),
        _ => {
            return matches!(ascii_lower(base).as_str(), "readme" | "agents" | "contributing" | "changelog").then(|| DocumentKind { supported: true, format: DocumentFormat::Markdown, kind: "Markdown".into() });
        }
    };
    Some(DocumentKind { supported: true, format, kind: kind.into() })
}

/// Which outline row leads at the reader's measured scroll mark (`document-reader.ts`'s `activeHeading`).
/// Positions are on-line-number equivalents of rendered h1…h6 top offsets on the web,
/// and the native segmented document's top offsets. Neither is a button history.
pub fn active_heading<I: IntoIterator<Item = f32>>(count: usize, positions: I, scroll_mark: f32) -> usize {
    let first = positions.into_iter().position(|position| position > scroll_mark);
    match first {
        Some(index) => index.saturating_sub(1).min(count.saturating_sub(1)),
        None => count.saturating_sub(1),
    }
}

/// All paths already reported by the confined index that can be shown, filtered by terms (`documentMatches`).
pub fn document_matches(paths: &[String], query: &str) -> Vec<String> {
    let terms: Vec<String> = trim_js(query).split_whitespace().map(ascii_lower).filter(|term| !term.is_empty()).collect();
    let mut matches: Vec<&String> = paths.iter().filter(|path| document_kind(path).is_some() && terms.iter().all(|term| ascii_lower(path).contains(term))).collect();
    // The browser's en-US collation is explicit; no host locale enters the selector.
    matches.sort_by(|a, b| {
        let sa = usize::from(document_kind(a).is_some_and(|kind| kind.format != DocumentFormat::Markdown));
        let sb = usize::from(document_kind(b).is_some_and(|kind| kind.format != DocumentFormat::Markdown));
        sa.cmp(&sb).then_with(|| locale_path_less(a, b).then_with(|| locale_path_case_less(a, b)))
    });
    matches.into_iter().take(100).cloned().collect()
}

fn fence_mark(line: &str) -> Option<&str> {
    let text = line.strip_prefix("   ").or_else(|| line.strip_prefix("  ")).or_else(|| line.strip_prefix(' ')).unwrap_or(line);
    if let Some(fence) = text.strip_prefix("```") {
        let count = fence.chars().take_while(|ch| *ch == '`').count();
        return Some(&text[..count + 3]);
    }
    if let Some(fence) = text.strip_prefix("~~~") {
        let count = fence.chars().take_while(|ch| *ch == '~').count();
        return Some(&text[..count + 3]);
    }
    None
}

/// Plain headings only: fenced examples, bullets, blockquotes, and tables are not chapters (`documentHeadings`).
pub fn document_headings(text: &str) -> Vec<DocumentHeading> {
    let mut fence: Option<&str> = None;
    let mut found = Vec::new();
    for (i, line) in text.split('\n').enumerate() {
        if let Some(mark) = fence_mark(line) {
            match fence {
                None => fence = Some(mark),
                Some(open) if mark.starts_with(&open[..1]) && mark.len() >= open.len() => fence = None,
                Some(_) => {}
            }
            continue;
        }
        if fence.is_some() { continue; }
        let text = line.strip_prefix("   ").or_else(|| line.strip_prefix("  ")).or_else(|| line.strip_prefix(' ')).unwrap_or(line);
        let hashes = text.chars().take_while(|ch| *ch == '#').count();
        if !(1..=6).contains(&hashes) { continue; }
        let rest = &text[hashes..];
        if !rest.starts_with([' ', '\t']) { continue; }
        let rest = rest.trim_start_matches([' ', '\t']);
        let trailing = rest.trim_end_matches([' ', '\t']);
        let closing = trailing.trim_end_matches('#');
        let trimmed = if closing.len() != trailing.len() && closing.ends_with([' ', '\t']) { closing.trim_end_matches([' ', '\t']) } else { trailing };
        if trimmed.chars().any(|ch| !matches!(ch, ' ' | '\t' | '#')) {
            found.push(DocumentHeading { level: hashes, text: utf16_slice(&trimmed.replace(['*', '_', '`'], ""), 0, 180), line: i + 1 });
            if found.len() == 100 { break; }
        }
    }
    found
}

/// A bounded byte count for the reader's source header (`formatByteCount`).
pub fn format_byte_count(bytes: f64) -> String {
    if bytes >= 1024.0 { format!("{} KiB", crate::words::js_to_fixed(bytes / 1024.0, usize::from(bytes < 10240.0))) } else { format!("{} B", crate::words::js_number_to_string(bytes)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supports_bounded_documents_and_excludes_binary_or_arbitrary_code() {
        assert_eq!(document_kind("README.md").unwrap().format, DocumentFormat::Markdown);
        assert_eq!(document_kind("docs/api.tex"), None);
        assert_eq!(document_kind("secrets/photo.png"), None);
        assert_eq!(document_kind("package.json").unwrap().format, DocumentFormat::Json);
        assert!(document_kind("AGENTS.md").unwrap().supported);
        assert_eq!(document_kind("data/results.tsv").unwrap().kind, "TSV");
    }

    #[test]
    fn the_active_outline_row_follows_the_reading_position_not_the_last_button_press() {
        let positions: Vec<f32> = [0.0, 160.0, 400.0].repeat(2);
        assert_eq!(active_heading(3, positions.clone(), 0.0), 0);
        assert_eq!(active_heading(3, positions.clone(), 240.0), 1);
        assert_eq!(active_heading(3, positions.clone(), 640.0), 2);
        assert_eq!(active_heading(0, positions, 800.0), 0);
    }

    #[test]
    fn ignores_heading_like_lines_inside_fences_and_nested_blocks() {
        assert_eq!(document_headings("# Actual\n```\n# Example fence\n```\n\n## Another `code` title\n\n- # Not a heading\n#### Fourth level"), vec![
            DocumentHeading { level: 1, text: "Actual".into(), line: 1 },
            DocumentHeading { level: 2, text: "Another code title".into(), line: 6 },
            DocumentHeading { level: 4, text: "Fourth level".into(), line: 9 },
        ]);
    }

    #[test]
    fn extracts_headings_with_source_lines_and_multiline_fence_positions() {
        assert_eq!(document_headings("# Actual\n```js\n// code\n# Example\n```\n## Another *title*\n\n### Third"), vec![
            DocumentHeading { level: 1, text: "Actual".into(), line: 1 },
            DocumentHeading { level: 2, text: "Another title".into(), line: 6 },
            DocumentHeading { level: 3, text: "Third".into(), line: 8 },
        ]);
    }

    #[test]
    fn finds_known_indexed_paths_by_terms() {
        let paths = ["README.md", "docs/guide.md", "test.txt", "src/app.ts"].map(str::to_string).to_vec();
        assert_eq!(document_matches(&paths, "guide docs"), vec!["docs/guide.md"]);
        assert_eq!(document_matches(&["README.md".into(),"README.png".into(),"notes.md".into()], "readme"), vec!["README.md"]);
    }

    #[test]
    fn writes_byte_counts_in_kib() {
        assert_eq!(format_byte_count(10.0), "10 B");
        assert_eq!(format_byte_count(1024.0), "1.0 KiB");
        assert_eq!(format_byte_count(1536.0), "1.5 KiB");
        assert_eq!(format_byte_count(10240.0), "10 KiB");
    }
}
