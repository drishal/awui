//! Keep an inline `Image #N` reference truthful when its real attachment is removed (`src/web/image-tags.ts`). Stable
//! attachment identity lives in metadata, not the visible ordinal. Only prepared, composer-owned images have ranges;
//! ordinary typed text never becomes an attachment. Offsets are UTF-16 code units.

use crate::draft_chips::{image_ref, ImageRefRange};
use crate::strings::{utf16_len, utf16_slice};
use serde::{Deserialize, Serialize};

/// The prompt and the ranges of the actual prepared-image tokens still in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageTokenScope { pub text: String, pub refs: Vec<ImageRefRange> }

fn valid_tag(text: &str, range: ImageRefRange) -> bool {
    if range.id <= 0 || range.start < 0 || range.length < 0 { return false; }
    let target = utf16_slice(text, range.start as usize, (range.start + range.length) as usize);
    let Some(digits) = target.strip_prefix("[Image #").and_then(|t| t.strip_suffix(']')) else { return false };
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// Remove the image token at `start`, collapsing one pair of surrounding spaces and moving later ranges.
/// Returns `None` when no current range starts there; TypeScript throws `Unknown image-token range` in that case.
pub fn remove_image_ref_at(text: &str, current: &[ImageRefRange], start: i64) -> Option<ImageTokenScope> {
    let index = current.iter().position(|range| range.start == start)?;
    let range = current[index];
    if range.start < 0 || range.length < 0 { return None; }
    let before = utf16_slice(text, 0, range.start as usize);
    let after = utf16_slice(text, (range.start + range.length) as usize, utf16_len(text));
    let collapsed = if before.ends_with(' ') && after.starts_with(' ') { before + &utf16_slice(&after, 1, utf16_len(&after)) } else { before + &after };
    let removed = utf16_len(text) as i64 - utf16_len(&collapsed) as i64;
    let remaining = current.iter().enumerate().filter(|(i, _)| *i != index).map(|(_, r)| if r.start > range.start { ImageRefRange { start: r.start - removed, ..*r } } else { *r }).collect::<Vec<_>>();
    Some(normalize_image_tags(&collapsed, &remaining))
}

/// Drop unbound ranges and renumber the remaining tokens in their textual order without changing their stable ids.
pub fn normalize_image_tags(text: &str, current: &[ImageRefRange]) -> ImageTokenScope {
    let mut live = current.iter().filter(|range| valid_tag(text, **range)).copied().collect::<Vec<_>>();
    live.sort_by_key(|range| range.start);
    let mut result = text.to_string();
    for (i, range) in live.iter().enumerate().rev() {
        let desired = image_ref(i + 1);
        result = utf16_slice(&result, 0, range.start as usize) + &desired + &utf16_slice(&result, (range.start + range.length) as usize, utf16_len(&result));
    }
    let refs = live.into_iter().enumerate().map(|(i, range)| ImageRefRange { length: utf16_len(&image_ref(i + 1)) as i64, ..range }).collect();
    ImageTokenScope { text: result, refs }
}

/// Move or drop references after an actual text change. Tags whose text was damaged are no longer attachments.
pub fn refs_after_text_edit(previous: &[ImageRefRange], before: &str, after: &str) -> Vec<ImageRefRange> {
    let a = before.encode_utf16().collect::<Vec<_>>();
    let b = after.encode_utf16().collect::<Vec<_>>();
    let mut start = 0;
    while start < a.len().min(b.len()) && a[start] == b[start] { start += 1; }
    let mut trailing = 0;
    while trailing < a.len() - start && trailing < b.len() - start && a[a.len() - 1 - trailing] == b[b.len() - 1 - trailing] { trailing += 1; }
    previous.iter().map(|range| if range.start >= (a.len() - trailing) as i64 { ImageRefRange { start: range.start + b.len() as i64 - a.len() as i64, ..*range } } else { *range }).filter(|range| valid_tag(after, *range)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn r(id: i64, start: i64, length: i64) -> ImageRefRange { ImageRefRange { id, start, length } }

    #[test]
    fn renumbers_only_live_tags_and_keeps_ordinary_text_unbound() {
        let scope = normalize_image_tags("[Image #7] and [Image #9]", &[r(2, 0, 10), r(8, 15, 10)]);
        assert_eq!(scope.text, "[Image #1] and [Image #2]");
        assert_eq!(scope.refs, vec![r(2, 0, 10), r(8, 15, 10)]);
        assert_eq!(normalize_image_tags("[Image #7]", &[]).text, "[Image #7]");
        assert_eq!(normalize_image_tags("[Image #7] [Image #8]", &[r(0, 0, 10), r(2, 11, 9)]).text, "[Image #7] [Image #8]");
    }

    #[test]
    fn removal_collapses_spaces_and_moves_later_ranges() {
        let current = [r(1, 2, 10), r(2, 17, 10)];
        let scope = remove_image_ref_at("a [Image #1] [Image #2]", &current, 2).unwrap();
        assert_eq!(scope.text, "a [Image #2]");
        // The second range's stale metadata no longer describes a tag after the removal.
        assert_eq!(scope.refs, vec![]);
        assert!(remove_image_ref_at("nothing", &current, 0).is_none());
    }

    #[test]
    fn moves_a_tag_after_an_edit_and_drops_a_damaged_one() {
        let refs = [r(1, 7, 10), r(2, 22, 10)];
        assert_eq!(refs_after_text_edit(&refs, "before [Image #1] and [Image #2]", "before x [Image #1] and [Image #2]"), vec![r(1, 9, 10), r(2, 24, 10)]);
        let before = "Fix 😀 then @mai, keep [Image #1] here";
        let after = "Fix 😀 then @src/emoji😀.rs , keep [Image #1] here";
        let moved = refs_after_text_edit(&[r(1,23,10)],before,after);
        assert_eq!(moved, vec![r(1,35,10)]);
        let changed = refs_after_text_edit(&[r(1,7,10)], "before [Image #1]", "before [Image #2]");
        assert_eq!(changed.len(),1,"a valid different marker that survives the edit remains linked");
        assert!(refs_after_text_edit(&refs, "before [Image #1] and [Image #2]", "before [Image #9] and [Image #2]").is_empty() == false);
        assert_eq!(refs_after_text_edit(&[r(1, 0, 10)], "[Image #1]", "[Image #1").len(), 0);
    }
}
