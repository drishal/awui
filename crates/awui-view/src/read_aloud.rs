//! Read aloud: a reply's Markdown becomes speakable text and splits into endpoint-sized pieces
//! (`src/web/read-aloud.ts`'s pure half). The server bounds a piece in UTF-16 units, so `max` counts
//! the same units here; a small scanner stands in for the browser's regexes.
use awui_api::VOICE_SPEAK_MAX_CHARS;

const DEFAULT_MAX: usize = VOICE_SPEAK_MAX_CHARS;

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn is_word(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

fn is_space(ch: char) -> bool {
    ch.is_whitespace() || ch == '\u{FEFF}'
}

/// A reply's Markdown as the words a speech voice should read.
pub fn speech_text(markdown: &str) -> String {
    let normalized = markdown.replace("\r\n", "\n").replace('\r', "\n");
    let mut out: Vec<String> = Vec::new();
    let mut fenced = false;
    let mut table = false;
    let flush_table = |out: &mut Vec<String>, table: &mut bool| {
        if *table {
            out.push(String::new());
        }
        *table = false;
    };
    for line in normalized.split('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
            flush_table(&mut out, &mut table);
            if fenced {
                out.push("code block".to_string());
            }
            continue;
        }
        if fenced {
            continue;
        }
        if trimmed.starts_with('|') {
            // The separator row (| --- | :---: |) carries no words; each body cell stays a spoken phrase.
            if is_table_separator(line) {
                continue;
            }
            table = true;
            let body = trimmed.strip_prefix('|').unwrap_or(trimmed);
            let body = body.trim_end().strip_suffix('|').unwrap_or(body);
            let cells: Vec<&str> = body.split('|').map(str::trim).filter(|cell| !cell.is_empty()).collect();
            out.push(cells.join(", "));
            continue;
        }
        flush_table(&mut out, &mut table);
        out.push(line.to_string());
    }
    flush_table(&mut out, &mut table);
    let text = out.join("\n");
    let text = replace_images(&text);
    let text = replace_links(&text);
    let text = replace_ref_links(&text);
    let lines: Vec<String> = text
        .split('\n')
        .map(|line| {
            let mut line = strip_heading(line);
            line = strip_quote(&line);
            line = strip_list_marker(&line);
            if is_rule(&line) {
                line = String::new();
            }
            line = replace_inline_code(&line);
            line = replace_delimited(&line, "**", "**");
            line = replace_delimited(&line, "__", "__");
            line = replace_delimited(&line, "~~", "~~");
            line = replace_italic(&line, '*');
            line = replace_italic(&line, '_');
            strip_tags(&line)
        })
        .collect();
    let text = lines.join("\n");
    collapse_spaces(&text)
}

fn is_table_separator(line: &str) -> bool {
    let trimmed = line.trim();
    let trimmed = trimmed.strip_prefix('|').unwrap_or(trimmed);
    let trimmed = trimmed.strip_suffix('|').unwrap_or(trimmed);
    trimmed.chars().all(|ch| ch.is_whitespace() || ch == ':' || ch == '-' || ch == '|')
        && trimmed.chars().any(|ch| ch == '-' || ch == ':')
}

fn strip_heading(line: &str) -> String {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return line.to_string();
    }
    let rest = &line[indent..];
    let hashes = rest.chars().take_while(|ch| *ch == '#').count();
    if (1..=6).contains(&hashes) {
        let after = &rest[hashes..];
        if let Some(first) = after.chars().next() {
            if is_space(first) {
                return after.trim_start().to_string();
            }
        }
    }
    line.to_string()
}

fn strip_quote(line: &str) -> String {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return line.to_string();
    }
    let rest = &line[indent..];
    if let Some(after) = rest.strip_prefix('>') {
        let after = after.strip_prefix(' ').unwrap_or(after);
        return after.to_string();
    }
    line.to_string()
}

fn strip_list_marker(line: &str) -> String {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return line.to_string();
    }
    let rest = &line[indent..];
    let mut chars = rest.chars().peekable();
    let marker = match chars.next() {
        Some(ch) if ch == '-' || ch == '*' || ch == '+' => true,
        Some(ch) if ch.is_ascii_digit() => {
            while matches!(chars.peek(), Some(next) if next.is_ascii_digit()) {
                chars.next();
            }
            matches!(chars.next(), Some('.') | Some(')'))
        }
        _ => false,
    };
    if marker {
        let rest_text: String = chars.collect();
        if let Some(first) = rest_text.chars().next() {
            if is_space(first) {
                return rest_text.trim_start().to_string();
            }
        }
    }
    line.to_string()
}

/// `^ {0,3}(?:[-*_]\s*){3,}$`: three or more markers with optional trailing spaces.
fn is_rule(line: &str) -> bool {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return false;
    }
    let trimmed = line[indent..].trim_end();
    let mut markers = 0;
    for ch in trimmed.chars() {
        match ch {
            '-' | '*' | '_' => markers += 1,
            ch if ch.is_whitespace() => {}
            _ => return false,
        }
    }
    markers >= 3
}

/// `!\[([^\]]*)\]\([^)]*\)` → `$1`.
fn replace_images(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '!' && chars.get(i + 1) == Some(&'[') {
            if let Some((alt, end)) = bracket_paren(&chars, i + 1) {
                out.push_str(&alt);
                i = end;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Parses `[label](...)` starting at the `[`; returns the label and the index after `)`.
fn bracket_paren(chars: &[char], open: usize) -> Option<(String, usize)> {
    if chars.get(open) != Some(&'[') {
        return None;
    }
    let mut label = String::new();
    let mut j = open + 1;
    while j < chars.len() && chars[j] != ']' {
        label.push(chars[j]);
        j += 1;
    }
    if j >= chars.len() || chars.get(j + 1) != Some(&'(') {
        return None;
    }
    j += 2;
    while j < chars.len() && chars[j] != ')' {
        j += 1;
    }
    if j >= chars.len() {
        return None;
    }
    Some((label, j + 1))
}

/// `\[([^\]]+)\]\([^)]*\)` → `$1`; one-character labels are accepted too.
fn replace_links(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '[' {
            if let Some((label, end)) = bracket_paren(&chars, i) {
                if !label.is_empty() {
                    out.push_str(&label);
                    i = end;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// `\[([^\]]+)\]\[[^\]]*\]` → `$1`.
fn replace_ref_links(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '[' {
            let mut label = String::new();
            let mut j = i + 1;
            while j < chars.len() && chars[j] != ']' {
                label.push(chars[j]);
                j += 1;
            }
            if !label.is_empty() && chars.get(j + 1) == Some(&'[') {
                let mut k = j + 2;
                while k < chars.len() && chars[k] != ']' {
                    k += 1;
                }
                if k < chars.len() {
                    out.push_str(&label);
                    i = k + 1;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// `` `([^`]*)` `` → `$1`.
fn replace_inline_code(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(start) = rest.find('`') {
        let after = &rest[start + 1..];
        match after.find('`') {
            Some(end) => {
                out.push_str(&rest[..start]);
                out.push_str(&after[..end]);
                rest = &after[end + 1..];
            }
            None => break,
        }
    }
    out.push_str(rest);
    out
}

/// `(\*\*|__|~~)(.*?)\1` → the inner text; the delimiter pairs never cross a newline.
fn replace_delimited(line: &str, open: &str, close: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(start) = rest.find(open) {
        let after = &rest[start + open.len()..];
        match after.find(close) {
            Some(end) => {
                out.push_str(&rest[..start]);
                out.push_str(&after[..end]);
                rest = &after[end + close.len()..];
            }
            None => break,
        }
    }
    out.push_str(rest);
    out
}

/// `(?<![\w*])*(?!\s)([^*\n]+?)\*(?![\w*])` for `*`, and the same for `_` with `[\w_]`.
fn replace_italic(line: &str, mark: char) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != mark {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        let prev_ok = i == 0 || !(is_word(chars[i - 1]) || chars[i - 1] == mark);
        let next = chars.get(i + 1).copied();
        let can_open = prev_ok && next.is_some_and(|ch| !is_space(ch) && ch != mark && ch != '\n');
        if can_open {
            let mut j = i + 2;
            while j < chars.len() && chars[j] != mark && chars[j] != '\n' {
                j += 1;
            }
            let inner_nonempty = j > i + 1;

            let close_ok = chars.get(j) == Some(&mark)
                && (j + 1 >= chars.len() || !(is_word(chars[j + 1]) || chars[j + 1] == mark));
            if inner_nonempty && close_ok {
                for ch in &chars[i + 1..j] {
                    out.push(*ch);
                }
                i = j + 1;

                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// `<[^>\n]+>` → nothing.
fn strip_tags(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '<' {
            let mut j = i + 1;
            while j < chars.len() && chars[j] != '>' && chars[j] != '\n' {
                j += 1;
            }
            if j < chars.len() && chars[j] == '>' && j > i + 1 {
                i = j + 1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// `[ \t]+` → one space, `\n{3,}` → `\n\n`, then trim.
fn collapse_spaces(text: &str) -> String {
    let mut out = String::new();
    let mut spaces = false;
    let mut newlines = 0;
    for ch in text.chars() {
        if ch == ' ' || ch == '\t' {
            spaces = true;
            continue;
        }
        if spaces {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push(' ');
            }
            spaces = false;
        }
        if ch == '\n' {
            newlines += 1;
            if newlines <= 2 {
                out.push('\n');
            }
            continue;
        }
        newlines = 0;
        out.push(ch);
    }
    out.trim().to_string()
}

/// Splits text at paragraph and sentence ends into pieces of at most `max` UTF-16 units.
pub fn speech_chunks(text: &str, max: usize) -> Vec<String> {
    let mut chunks: Vec<String> = Vec::new();
    let max = max.max(1);
    let add_words = |paragraph: &str, chunks: &mut Vec<String>| {
        let mut current = String::new();
        let flush = |current: &mut String, chunks: &mut Vec<String>| {
            if !current.is_empty() {
                chunks.push(std::mem::take(current));
            }
        };
        for word in paragraph.split(is_space).filter(|word| !word.is_empty()) {
            // One word longer than the limit can only be cut inside it; a sentence rule cannot help there.
            if utf16_len(word) > max {
                flush(&mut current, chunks);
                for piece in split_utf16(word, max) {
                    chunks.push(piece);
                }
                continue;
            }
            let next = if current.is_empty() { word.to_string() } else { format!("{current} {word}") };
            if utf16_len(&next) > max {
                flush(&mut current, chunks);
                current.push_str(word);
            } else {
                current = next;
            }
        }
        flush(&mut current, chunks);
    };
    for paragraph in split_blank_lines(text) {
        // Line ends stay: a voice pauses there, so list items do not run into one sentence.
        let trimmed = paragraph.trim();
        if trimmed.is_empty() {
            continue;
        }
        if utf16_len(trimmed) <= max {
            chunks.push(trimmed.to_string());
            continue;
        }
        let sentences = sentences(trimmed);
        let mut piece = String::new();
        let flush = |piece: &mut String, chunks: &mut Vec<String>| {
            let trimmed_piece = piece.trim();
            if !trimmed_piece.is_empty() {
                add_words(trimmed_piece, chunks);
            }
            piece.clear();
        };
        for sentence in sentences {
            let s = sentence.trim();
            if s.is_empty() {
                continue;
            }
            if utf16_len(s) > max {
                flush(&mut piece, &mut chunks);
                add_words(s, &mut chunks);
            } else if piece.is_empty() {
                piece.push_str(s);
            } else if utf16_len(&piece) + 1 + utf16_len(s) > max {
                flush(&mut piece, &mut chunks);
                piece.push_str(s);
            } else {
                piece.push(' ');
                piece.push_str(s);
            }
        }
        flush(&mut piece, &mut chunks);
    }
    chunks
}

/// Splits on runs of two or more newlines, like `/\n{2,}/`.
fn split_blank_lines(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            let mut j = i;
            while j < bytes.len() && bytes[j] == b'\n' {
                j += 1;
            }
            if j - i >= 2 {
                out.push(&text[start..i]);
                start = j;
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out.push(&text[start..]);
    out
}

/// `/[^.!?…]+[.!?…]+(?:\s+|$)|[^.!?…]+$/g`: sentence endings keep their trailing whitespace.
fn sentences(text: &str) -> Vec<&str> {
    let is_end = |ch: char| matches!(ch, '.' | '!' | '?' | '…');
    let mut out = Vec::new();
    let mut i = 0;
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    while i < chars.len() {
        let start = chars[i].0;
        let mut j = i;
        while j < chars.len() && !is_end(chars[j].1) {
            j += 1;
        }
        if j == i {
            // A leading terminator cannot start `[^.!?…]+`; skip it as its own malformed run.
            i += 1;
            continue;
        }
        let mut k = j;
        while k < chars.len() && is_end(chars[k].1) {
            k += 1;
        }
        if k > j {
            while k < chars.len() && is_space(chars[k].1) {
                k += 1;
            }
        }
        let end = if k < chars.len() { chars[k].0 } else { text.len() };
        out.push(&text[start..end]);
        i = k;
    }
    if out.is_empty() {
        out.push(text);
    }
    out
}

/// Slices a string into pieces of at most `max` UTF-16 units on character boundaries.
fn split_utf16(word: &str, max: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut units = 0;
    for ch in word.chars() {
        let width = ch.len_utf16();
        if units + width > max && !current.is_empty() {
            out.push(std::mem::take(&mut current));
            units = 0;
        }
        current.push(ch);
        units += width;
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// The server's default piece length, so callers never spell the constant themselves.
pub fn speech_chunks_default(text: &str) -> Vec<String> {
    speech_chunks(text, DEFAULT_MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_fenced_code_to_the_words_code_block_and_keeps_the_prose_between_fences() {
        assert_eq!(speech_text("Before.\n\n```ts\nconst x = 1;\n```\n\nAfter."), "Before.\n\ncode block\n\nAfter.");
        assert_eq!(speech_text("~~~\nraw\n~~~"), "code block");
    }

    #[test]
    fn strips_headings_emphasis_inline_code_links_images_and_table_pipes() {
        let text = speech_text(&[
            "# Title",
            "",
            "Some **bold** and *italic* and _also_ and `inline` and ~~gone~~.",
            "",
            "See [the docs](https://example.com/a) and ![a diagram](pic.png).",
            "",
            "| Name | Value |",
            "| --- | :---: |",
            "| one | two |",
        ].join("\n"));
        assert!(text.contains("Title"));
        assert!(!text.contains('#'));
        assert!(text.contains("Some bold and italic and also and inline and gone."));
        assert!(text.contains("See the docs and a diagram."));
        assert!(!text.contains("https://example.com"));
        assert!(!text.contains("pic.png"));
        assert!(text.contains("Name, Value"));
        assert!(text.contains("one, two"));
        assert!(!text.contains("---"));
        assert!(!text.contains('|'));
    }

    #[test]
    fn keeps_list_words_without_markers_and_leaves_snake_case_intact() {
        assert_eq!(speech_text("- first\n- second\n1. third"), "first\nsecond\nthird");
        assert_eq!(speech_text("Call speak_model on voice.ts"), "Call speak_model on voice.ts");
        assert_eq!(speech_text("A 2 * 3 product"), "A 2 * 3 product");
    }

    #[test]
    fn returns_empty_text_for_only_a_fence_or_whitespace() {
        assert_eq!(speech_text("   \n\n"), "");
        assert_eq!(speech_text("```\n{}\n```"), "code block");
    }

    #[test]
    fn splits_on_paragraph_and_sentence_ends_without_dropping_words() {
        let text = "First sentence. Second sentence! Third one?\n\nAnother paragraph.";
        assert_eq!(speech_chunks(text, 45), vec!["First sentence. Second sentence! Third one?", "Another paragraph."]);
        assert_eq!(speech_chunks("first\nsecond", DEFAULT_MAX), vec!["first\nsecond"]);
        let long = "One short sentence. Two short sentence. Three short sentence.";
        let chunks = speech_chunks(long, 25);
        assert_eq!(chunks, vec!["One short sentence.", "Two short sentence.", "Three short sentence."]);
        assert_eq!(chunks.join(" "), long);
    }

    #[test]
    fn splits_a_long_run_without_sentence_ends_at_word_boundaries_only() {
        let text = (0..12).map(|i| format!("word{i}")).collect::<Vec<_>>().join(" ");
        let chunks = speech_chunks(&text, 20);
        assert!(chunks.iter().all(|chunk| utf16_len(chunk) <= 20));
        assert_eq!(chunks.join(" "), text);
        for chunk in &chunks {
            for word in chunk.split(' ') {
                assert!(word.starts_with("word") && word[4..].chars().all(|ch| ch.is_ascii_digit()), "{word}");
            }
        }
    }

    #[test]
    fn cuts_only_inside_one_word_longer_than_max_never_another_word() {
        let word = "x".repeat(25);
        let chunks = speech_chunks(&format!("before {word} after"), 10);
        assert!(chunks.iter().all(|chunk| utf16_len(chunk) <= 10));
        assert!(chunks.iter().any(|chunk| chunk == "before"));
        assert!(chunks.iter().any(|chunk| chunk == "after"));
        assert!(chunks.join("").contains(&word));
    }
}
