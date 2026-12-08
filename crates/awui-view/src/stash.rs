//! The prompt stash's pure budgeting and ordering (`src/web/stash.ts`). A half-written prompt keeps its images only
//! while they fit the base64-character budget; the rest are dropped and counted. The newest twenty entries are kept.
//! Browser storage stays outside: loading receives its raw value, and saving receives the length read back by the host.

use crate::strings::trim_js;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A parked image, including dimensions the composer can draw.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StashedImage { pub mime_type: String, pub data: String, pub width: Option<i64>, pub height: Option<i64> }

/// A parked prompt and the chat it came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StashEntry {
    pub id: String,
    pub text: String,
    pub images: Vec<StashedImage>,
    /// Images left out to stay inside the budget.
    pub dropped: usize,
    pub from: String,
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StashDraft { pub text: String, pub images: Vec<StashedImage>, pub from: String }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TakenStash { pub entries: Vec<StashEntry>, pub entry: Option<StashEntry> }

/// The maximum number of parked prompts.
pub const MAX_STASH: usize = 20;
/// Base64 characters of images one entry may keep (about 1.1 MB of images).
pub const IMAGE_BUDGET: usize = 1_500_000;

/// Add a draft at the top, using the caller's clock and id counter. `None` when text and images are both empty.
pub fn stash_draft(entries: &[StashEntry], draft: &StashDraft, now: i64, counter: &mut u64) -> Option<Vec<StashEntry>> {
    if trim_js(&draft.text).is_empty() && draft.images.is_empty() { return None; }
    let mut used = 0;
    let mut images = Vec::new();
    for image in &draft.images {
        if used + image.data.encode_utf16().count() > IMAGE_BUDGET { continue; }
        used += image.data.encode_utf16().count();
        images.push(image.clone());
    }
    let id = format!("s{}{}", to_base36(now), { let n = *counter; *counter += 1; to_base36(n as i64) });
    let entry = StashEntry { id, text: draft.text.clone(), dropped: draft.images.len() - images.len(), images, from: draft.from.clone(), at: now };
    let mut out = vec![entry];
    out.extend_from_slice(entries);
    out.truncate(MAX_STASH);
    Some(out)
}

fn to_base36(n: i64) -> String {
    if n == 0 { return "0".into(); }
    let negative = n < 0;
    let mut n = n.unsigned_abs();
    let mut out = Vec::new();
    while n > 0 { out.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(n % 36) as usize] as char); n /= 36; }
    if negative { out.push('-'); }
    out.reverse();
    out.into_iter().collect()
}

/// Take an entry out of the list; no call happens when its id is absent.
pub fn take_from_stash(entries: &[StashEntry], id: &str) -> TakenStash {
    TakenStash { entries: entries.iter().filter(|entry| entry.id != id).cloned().collect(), entry: entries.iter().find(|entry| entry.id == id).cloned() }
}

/// Interpret a storage value already read by the host. Non-arrays and malformed entries are left out.
pub fn load_stash(raw: &Value) -> Vec<StashEntry> {
    raw.as_array().into_iter().flatten().filter(|entry| entry["id"].is_string() && entry["text"].is_string() && entry["images"].is_array()).filter_map(|entry| serde_json::from_value(entry.clone()).ok()).take(MAX_STASH).collect()
}

/// Whether the host's readback says a save stuck. Empty entries mean removal, which needs no positive readback length.
pub fn save_stash(entries: &[StashEntry], stored_len: Option<usize>) -> bool { entries.is_empty() || stored_len == Some(entries.len()) }

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn image(n: usize) -> StashedImage { StashedImage { mime_type: "image/png".into(), data: "x".repeat(n), width: Some(1), height: Some(1) } }
    #[test]
    fn keeps_the_newest_and_images_that_fit() {
        assert!(stash_draft(&[], &StashDraft { text: "  ".into(), images: vec![], from: "c".into() }, 0, &mut 0).is_none());
        let mut counter = 0;
        let mut entries = stash_draft(&[], &StashDraft { text: "later".into(), images: vec![image(10), image(IMAGE_BUDGET)], from: "chat".into() }, 1, &mut counter).unwrap();
        assert_eq!(entries[0].dropped, 1);
        assert_eq!(entries[0].images.len(), 1);
        for i in 0..MAX_STASH + 3 { entries = stash_draft(&entries, &StashDraft { text: format!("d{i}"), images: vec![], from: "c".into() }, i as i64, &mut counter).unwrap(); }
        assert_eq!(entries.len(), MAX_STASH);
        let id = entries[0].id.clone();
        let taken = take_from_stash(&entries, &id);
        assert_eq!(taken.entry.unwrap().text, format!("d{}", MAX_STASH + 2));
        assert!(take_from_stash(&taken.entries, &id).entry.is_none());
    }
    #[test]
    fn filters_storage_and_checks_readback() {
        let entries = load_stash(&json!([{"id":"one","text":"a","images":[],"dropped":0,"from":"c","at":1}, {"id":2}, null]));
        assert_eq!(entries.len(), 1);
        assert_eq!(load_stash(&json!(null)), vec![]);
        assert!(save_stash(&entries, Some(1)));
        assert!(!save_stash(&entries, Some(0)));
        assert!(save_stash(&[], None));
        assert_eq!(to_base36(35), "z");
    }
}
