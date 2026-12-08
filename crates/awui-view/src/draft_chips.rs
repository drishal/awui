//! The composer's draft as the editor draws it (`src/web/draft-chips.ts`): text, file references, quotes, long pastes,
//! and prepared images. Every piece retains its raw text, so joining the pieces returns the draft exactly. Paste and
//! image ranges are editor metadata; their contents never become references by inference. All offsets are UTF-16 units.

use crate::paste_ranges::{paste_label, usable_ranges, PasteRange};
use crate::strings::{is_js_whitespace, utf16_len, utf16_slice};
use serde::{Deserialize, Serialize};

/// One visible run of the draft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum DraftPiece {
    Text { start: usize, raw: String },
    File { start: usize, raw: String, path: String, #[serde(default, skip_serializing_if = "Option::is_none")] line: Option<u64>, #[serde(default, skip_serializing_if = "Option::is_none")] end: Option<u64> },
    Quote { start: usize, raw: String, text: String },
    Paste { start: usize, raw: String, id: i64 },
    Image { start: usize, raw: String, #[serde(rename = "imageId")] image_id: i64, index: usize },
}

impl DraftPiece {
    pub fn start(&self) -> usize { match self { Self::Text { start, .. } | Self::File { start, .. } | Self::Quote { start, .. } | Self::Paste { start, .. } | Self::Image { start, .. } => *start } }
    pub fn raw(&self) -> &str { match self { Self::Text { raw, .. } | Self::File { raw, .. } | Self::Quote { raw, .. } | Self::Paste { raw, .. } | Self::Image { raw, .. } => raw } }
    fn text(start: usize, raw: String) -> Self { Self::Text { start, raw } }
}

/// Raw text for a visible numbered image reference; the id itself stays in metadata.
pub fn image_ref(index: usize) -> String { format!("[Image #{index}]") }

/// Where a prepared image's numbered chip lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageRefRange { pub id: i64, pub start: i64, pub length: i64 }
impl From<ImageRefRange> for PasteRange { fn from(r: ImageRefRange) -> Self { Self { id: r.id, start: r.start, length: r.length } } }
impl From<&ImageRefRange> for PasteRange { fn from(r: &ImageRefRange) -> Self { (*r).into() } }

/// The chip's label, optional line range, tooltip, and whether an already named file shows only its lines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChipLabel { pub label: String, pub lines: String, pub title: String, pub lines_only: bool }

fn unit_at(units: &[u16], at: usize) -> Option<char> { char::decode_utf16(units.get(at).copied()).next().map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER)) }
fn whitespace_at(units: &[u16], at: usize) -> bool { unit_at(units, at).is_some_and(is_js_whitespace) }
fn follows_reference(units: &[u16], at: usize) -> bool {
    if at == units.len() { return true; }
    match unit_at(units, at) {
        Some(c) if is_js_whitespace(c) || ",;!?)]".contains(c) => true,
        Some('.') => at + 1 == units.len() || whitespace_at(units, at + 1),
        _ => false,
    }
}
fn before_reference(units: &[u16], at: usize) -> bool { at == 0 || unit_at(units, at - 1) == Some('(') || whitespace_at(units, at - 1) }

fn numeric(units: &[u16], start: usize, end: usize) -> Option<u64> {
    if start == end { return None; }
    let text = String::from_utf16_lossy(&units[start..end]);
    if !text.bytes().all(|b| b.is_ascii_digit()) { return None; }
    text.parse().ok()
}

/// Find the grammar's first reference at or after `from`, or no match. It recognizes the full match boundaries before
/// applying the path's slash-or-dot rule, as the global TypeScript expression does.
fn next_file(units: &[u16], from: usize) -> Option<(usize, usize, String, Option<u64>, Option<u64>)> {
    for at in from..units.len() {
        if unit_at(units, at) != Some('@') || !before_reference(units, at) { continue; }
        let mut stop = at + 1;
        while stop < units.len() && !unit_at(units, stop).is_none_or(|c| is_js_whitespace(c) || c == '@' || c == ':') { stop += 1; }
        // The lazy path grows one code unit at a time. At each end, try the optional line suffix first,
        // then the same path without it. Both alternatives must satisfy the following delimiter.
        for path_end in at + 2..=stop {
            if unit_at(units, path_end) == Some(':') {
                let first = path_end + 1;
                let mut line_end = first;
                while unit_at(units, line_end).is_some_and(|c| c.is_ascii_digit()) { line_end += 1; }
                if let Some(line) = numeric(units, first, line_end) {
                    let (end, raw_end) = if matches!(unit_at(units, line_end), Some('-' | '–')) {
                        let first_end = line_end + 1;
                        let mut range_end = first_end;
                        while unit_at(units, range_end).is_some_and(|c| c.is_ascii_digit()) { range_end += 1; }
                        (numeric(units, first_end, range_end), range_end)
                    } else { (None, line_end) };
                    let valid_range = end.is_some() || !matches!(unit_at(units, line_end), Some('-' | '–'));
                    if valid_range && follows_reference(units, raw_end) {
                        let path = String::from_utf16_lossy(&units[at + 1..path_end]);
                        if path.chars().take(path.chars().count().saturating_sub(1)).any(|c| matches!(c, '/' | '.')) {
                            return Some((at, raw_end, path, Some(line), end));
                        }
                        break;
                    }
                }
            }
            if follows_reference(units, path_end) {
                let path = String::from_utf16_lossy(&units[at + 1..path_end]);
                if path.chars().take(path.chars().count().saturating_sub(1)).any(|c| matches!(c, '/' | '.')) {
                    return Some((at, path_end, path, None, None));
                }
                break;
            }
        }
    }
    None
}

fn file_pieces(text: &str, at: usize, out: &mut Vec<DraftPiece>) {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut last = 0;
    let mut from = 0;
    while let Some((start, end, path, line, end_line)) = next_file(&units, from) {
        if start > last { out.push(DraftPiece::text(at + last, utf16_slice(text, last, start))); }
        out.push(DraftPiece::File { start: at + start, raw: utf16_slice(text, start, end), path, line, end: end_line.filter(|end| Some(*end) != line) });
        last = end;
        from = end;
    }
    if last < units.len() { out.push(DraftPiece::text(at + last, utf16_slice(text, last, units.len()))); }
}

fn quote_line(line: &str) -> Option<String> {
    if !line.starts_with('>') || line.contains(['\r', '\n']) { return None; }
    let rest = &line[1..];
    Some(rest.strip_prefix(' ').or_else(|| rest.strip_prefix('\t')).unwrap_or(rest).to_string())
}

fn image_tag(text: &str, range: ImageRefRange) -> Option<usize> {
    let target = utf16_slice(text, range.start.max(0) as usize, (range.start.max(0) + range.length).max(0) as usize);
    let rest = target.strip_prefix("[Image #")?.strip_suffix(']')?;
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) { return None; }
    rest.parse().ok()
}

fn image_pieces(text: &str, pieces: &[DraftPiece], images: &[ImageRefRange]) -> Vec<DraftPiece> {
    let ranges = usable_ranges(text, &images.iter().map(PasteRange::from).collect::<Vec<_>>()).into_iter().filter(|range| {
        image_tag(text, ImageRefRange { id: range.id, start: range.start, length: range.length }).is_some()
    }).collect::<Vec<_>>();
    if ranges.is_empty() { return pieces.to_vec(); }
    let wholly_text = |range: &PasteRange| pieces.iter().any(|piece| matches!(piece, DraftPiece::Text { start, raw, .. } if *start <= range.start as usize && *start + utf16_len(raw) >= (range.start + range.length) as usize));
    if !ranges.iter().all(wholly_text) { return pieces.to_vec(); }
    let mut out = Vec::new();
    for piece in pieces {
        let DraftPiece::Text { start, raw } = piece else { out.push(piece.clone()); continue };
        let mut at = *start;
        for range in ranges.iter().filter(|range| *start <= range.start as usize && *start + utf16_len(raw) >= (range.start + range.length) as usize) {
            let start_ref = range.start as usize;
            if start_ref > at { out.push(DraftPiece::text(at, utf16_slice(text, at, start_ref))); }
            let end_ref = (range.start + range.length) as usize;
            let target = utf16_slice(text, start_ref, end_ref);
            let index = image_tag(text, ImageRefRange { id: range.id, start: range.start, length: range.length }).unwrap_or(0);
            out.push(DraftPiece::Image { start: start_ref, raw: target, image_id: range.id, index });
            at = end_ref;
        }
        if at < *start + utf16_len(raw) { out.push(DraftPiece::text(at, utf16_slice(text, at, *start + utf16_len(raw)))); }
    }
    out
}

fn text_pieces(text: &str, typing: Option<usize>, images: &[ImageRefRange]) -> Vec<DraftPiece> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = Vec::new();
    let mut offset = 0;
    let mut plain_from = 0;
    let mut i = 0;
    while i < lines.len() {
        let Some(_) = quote_line(lines[i]) else {
            offset += utf16_len(lines[i]) + 1;
            i += 1;
            continue;
        };
        let block_start = offset;
        let mut quoted = Vec::new();
        while i < lines.len() {
            let Some(content) = quote_line(lines[i]) else { break };
            quoted.push(content);
            offset += utf16_len(lines[i]) + 1;
            i += 1;
        }
        let mut from = block_start;
        for _ in 0..2 {
            if from > plain_from && utf16_slice(text, from - 1, from) == "\n" { from -= 1; }
        }
        let mut to = offset.min(utf16_len(text));
        if to < utf16_len(text) && utf16_slice(text, to, to + 1) == "\n" && i < lines.len() && lines[i].is_empty() && i + 1 < lines.len() {
            to += 1;
            offset += 1;
            i += 1;
        }
        if from > plain_from { file_pieces(&utf16_slice(text, plain_from, from), plain_from, &mut out); }
        out.push(DraftPiece::Quote { start: from, raw: utf16_slice(text, from, to), text: quoted.join("\n") });
        plain_from = to;
    }
    if plain_from < utf16_len(text) { file_pieces(&utf16_slice(text, plain_from, utf16_len(text)), plain_from, &mut out); }
    let Some(typing) = typing else { return image_pieces(text, &out, images) };
    let mut merged: Vec<DraftPiece> = Vec::new();
    for piece in out {
        let open = matches!(piece, DraftPiece::File { start, ref raw, .. } if start + utf16_len(raw) == typing);
        let open_end = piece.start() + utf16_len(piece.raw());
        let previous_open = matches!(merged.last(), Some(DraftPiece::File { start, raw, .. }) if *start + utf16_len(raw) == typing);
        if let Some(last) = merged.last_mut() {
            let prev_text = matches!(last, DraftPiece::Text { .. });
            if prev_text && (open || matches!(piece, DraftPiece::Text { .. }) || previous_open) {
                let raw = format!("{}{}", last.raw(), piece.raw());
                let start = last.start();
                *last = DraftPiece::text(start, raw);
                if open_end > typing { continue; }
                continue;
            }
        }
        if open || previous_open { merged.push(DraftPiece::text(piece.start(), piece.raw().to_string())); }
        else { merged.push(piece); }
    }
    image_pieces(text, &merged, images)
}

/// The draft's pieces, in order. `typing` keeps a file reference ending at the caret as plain text.
pub fn draft_pieces(text: &str, typing: Option<usize>, pastes: &[PasteRange], images: &[ImageRefRange]) -> Vec<DraftPiece> {
    let ranges = usable_ranges(text, pastes);
    if ranges.is_empty() { return text_pieces(text, typing, images); }
    let mut out = Vec::new();
    fn gap(out: &mut Vec<DraftPiece>, text: &str, typing: Option<usize>, images: &[ImageRefRange], from: usize, to: usize) {
        if to <= from { return; }
        let local_typing = typing.filter(|typing| *typing >= from && *typing <= to).map(|typing| typing - from);
        let local_images = images.iter().filter(|r| r.start >= from as i64 && r.start + r.length <= to as i64).map(|r| ImageRefRange { start: r.start - from as i64, ..*r }).collect::<Vec<_>>();
        out.extend(text_pieces(&utf16_slice(text, from, to), local_typing, &local_images).into_iter().map(|piece| {
            match piece {
                DraftPiece::Text { start, raw } => DraftPiece::Text { start: start + from, raw },
                DraftPiece::File { start, raw, path, line, end } => DraftPiece::File { start: start + from, raw, path, line, end },
                DraftPiece::Quote { start, raw, text } => DraftPiece::Quote { start: start + from, raw, text },
                DraftPiece::Paste { start, raw, id } => DraftPiece::Paste { start: start + from, raw, id },
                DraftPiece::Image { start, raw, image_id, index } => DraftPiece::Image { start: start + from, raw, image_id, index },
            }
        }));
    }
    let mut at = 0;
    for range in ranges {
        gap(&mut out, text, typing, images, at,range.start as usize);
        out.push(DraftPiece::Paste { start: range.start as usize, raw: utf16_slice(text, range.start as usize, (range.start + range.length) as usize), id: range.id });
        at = (range.start + range.length) as usize;
    }
    gap(&mut out, text, typing, images, at,utf16_len(text));
    image_pieces(text, &out, images)
}

/// "44–58", "12", or nothing: a reference's lines as the chip shows them.
pub fn lines_label(line: Option<u64>, end: Option<u64>) -> String { line.map_or_else(String::new, |line| end.map_or_else(|| line.to_string(), |end| format!("{line}–{end}"))) }

/// What a chip says, including a later range's lines-only shorthand for an already named file.
pub fn chip_label(piece: &DraftPiece, before: &[DraftPiece]) -> ChipLabel {
    match piece {
        DraftPiece::Quote { text, .. } => {
            let mut flat = String::new();
            let mut space = false;
            for c in text.chars() {
                if is_js_whitespace(c) { space = true; }
                else { if space && !flat.is_empty() { flat.push(' '); } flat.push(c); space = false; }
            }
            let label = if utf16_len(&flat) > 72 { format!("{}…", utf16_slice(&flat, 0, 70)) } else { flat };
            ChipLabel { label, lines: String::new(), title: text.clone(), lines_only: false }
        }
        DraftPiece::Text { raw, .. } => ChipLabel { label: raw.clone(), lines: String::new(), title: String::new(), lines_only: false },
        DraftPiece::Image { index, .. } => ChipLabel { label: image_ref(*index), lines: String::new(), title: format!("Image #{index}"), lines_only: false },
        DraftPiece::Paste { raw, .. } => ChipLabel { label: paste_label(raw), lines: String::new(), title: if utf16_len(raw) > 300 { format!("{}…", utf16_slice(raw, 0, 300)) } else { raw.clone() }, lines_only: false },
        DraftPiece::File { raw, path, line, end, .. } => {
            let lines = lines_label(*line, *end);
            let named = before.iter().any(|p| matches!(p, DraftPiece::File { path: other, line: None, .. } if other == path));
            ChipLabel { label: path.clone(), lines: lines.clone(), title: raw.clone(), lines_only: !lines.is_empty() && named }
        }
    }
}

/// The draft without one piece, collapsing only the separator the chip's own removal leaves redundant.
pub fn without_piece(text: &str, piece: &DraftPiece) -> String {
    let start = piece.start();
    let end = start + utf16_len(piece.raw());
    if utf16_slice(text, start, end) != piece.raw() { return text.to_string(); }
    let before = utf16_slice(text, 0, start);
    let after = utf16_slice(text, end, utf16_len(text));
    if matches!(piece, DraftPiece::File { .. } | DraftPiece::Image { .. }) && before.ends_with(' ') && after.starts_with(' ') {
        return before + &utf16_slice(&after, 1, utf16_len(&after));
    }
    if matches!(piece, DraftPiece::Quote { .. }) && before.chars().last().is_some_and(|c| !is_js_whitespace(c)) && after.chars().next().is_some_and(|c| !is_js_whitespace(c)) {
        return format!("{before} {after}");
    }
    before + &after
}

#[cfg(test)]
mod tests {
    use super::*;
    fn kinds(pieces: &[DraftPiece]) -> Vec<String> { pieces.iter().map(|p| if matches!(p, DraftPiece::Text { .. }) { p.raw().to_string() } else { format!("[{}:{}]", match p { DraftPiece::File { .. } => "file", DraftPiece::Quote { .. } => "quote", DraftPiece::Paste { .. } => "paste", DraftPiece::Image { .. } => "image", DraftPiece::Text { .. } => "text" }, p.raw()) }).collect() }

    #[test]
    fn finds_references_but_not_words_and_addresses() {
        let text = "In @src/web/find.ts at @src/web/find.ts:44-58 and @a.ts:3, not @someone or me@x.org.";
        let pieces = draft_pieces(text, None, &[], &[]);
        assert_eq!(kinds(&pieces), ["In ", "[file:@src/web/find.ts]", " at ", "[file:@src/web/find.ts:44-58]", " and ", "[file:@a.ts:3]", ", not @someone or me@x.org."]);
        assert!(matches!(pieces[3], DraftPiece::File { line: Some(44), end: Some(58), .. }));
        assert_eq!(pieces.iter().map(DraftPiece::raw).collect::<String>(), text);
    }

    #[test]
    fn quotes_take_their_blank_lines() {
        let text = "the comment says\n\n> a fold opens\n> when a match lands\n\n— make it do that";
        let pieces = draft_pieces(text, None, &[], &[]);
        assert_eq!(kinds(&pieces), ["the comment says", "[quote:\n\n> a fold opens\n> when a match lands\n\n]", "— make it do that"]);
        assert_eq!(draft_pieces("> hi\n\n", None, &[], &[])[0].raw(), "> hi\n\n");
        assert_eq!(draft_pieces("> hi\n", None, &[], &[])[0].raw(), "> hi\n");
    }

    #[test]
    fn caret_keeps_an_unfinished_reference_as_text() {
        assert_eq!(kinds(&draft_pieces("see @src/a.ts", Some(13), &[], &[])), ["see @src/a.ts"]);
        assert_eq!(kinds(&draft_pieces("see @src/a.ts more", Some(13), &[], &[])), ["see @src/a.ts more"]);
        assert_eq!(kinds(&draft_pieces("see @src/a.ts ", Some(14), &[], &[])), ["see ", "[file:@src/a.ts]", " "]);
    }

    #[test]
    fn only_metadata_bound_images_become_chips() {
        let text = "Look at [Image #1] here, and [Image #2]";
        let refs = [ImageRefRange { id: 7, start: 8, length: 10 }, ImageRefRange { id: 11, start: 29, length: 10 }];
        let pieces = draft_pieces(text, None, &[], &refs);
        assert_eq!(pieces.iter().map(DraftPiece::raw).collect::<String>(), text);
        assert!(matches!(pieces[1], DraftPiece::Image { image_id: 7, index: 1, .. }));
        assert!(matches!(pieces[3], DraftPiece::Image { image_id: 11, index: 2, .. }));
    }

    #[test]
    fn names_ranges_by_lines_and_removes_only_the_piece() {
        let pieces = draft_pieces("@src/f.ts at @src/f.ts:44-58 and @src/g.ts:3", None, &[], &[]);
        let chips: Vec<_> = pieces.iter().filter(|p| !matches!(p, DraftPiece::Text { .. })).collect();
        assert_eq!(chip_label(chips[1], &pieces[..2]).lines_only, true);
        assert_eq!(chip_label(chips[2], &pieces[..4]).lines, "3");
        let pieces = draft_pieces("fix @src/a.ts now", None, &[], &[]);
        assert_eq!(without_piece("fix @src/a.ts now", &pieces[1]), "fix now");
        let pieces = draft_pieces("says\n\n> q\n\n— go", None, &[], &[]);
        assert_eq!(without_piece("says\n\n> q\n\n— go", &pieces[1]), "says — go");
    }

    #[test]
    fn a_paste_is_one_piece_and_never_scanned_inside() {
        let paste = (1..=12).map(|i| format!("row {i}")).collect::<Vec<_>>().join("\n");
        let text = format!("look at\n{paste}\nand then @src/a.ts now");
        let pieces = draft_pieces(&text, None, &[PasteRange { id: 7, start: 8, length: paste.len() as i64 }], &[]);
        assert_eq!(pieces.iter().map(|p| match p { DraftPiece::Text { .. } => "text", DraftPiece::Paste { .. } => "paste", DraftPiece::File { .. } => "file", _ => "other" }).collect::<Vec<_>>(), ["text", "paste", "text", "file", "text"]);
        let inner = format!("> quoted\n{} @src/b.ts ", (1..=10).map(|i| format!("row {i}")).collect::<Vec<_>>().join("\n"));
        let text = format!("a {inner} b");
        assert_eq!(draft_pieces(&text, None, &[PasteRange { id: 1, start: 2, length: inner.len() as i64 + 1 }], &[]).iter().map(|p| match p { DraftPiece::Text { .. } => "text", DraftPiece::Paste { .. } => "paste", _ => "other" }).collect::<Vec<_>>(), ["text", "paste", "text"]);
    }
}
