// Images the transcript shows under a prompt (`src/server/image-store.ts`).
//
// An item carries only an id — a hash of the bytes — and the browser fetches
// `/api/images/<id>`, so a snapshot stays small however many screenshots a chat holds.
// The bytes live in memory, least recently used out first past a budget: a reload
// re-reads the session file and puts them back, so holding them for ever would be
// holding a session's whole history of screenshots.
//
// Raster only. An SVG served from this origin could run script, so it is refused here
// rather than trusted to the browser.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// Bytes kept across every chat; past this the least recently used image goes.
const BUDGET_BYTES: usize = 192 * 1024 * 1024;

/// The formats this server will serve back: pictures, never a document that can run.
fn allowed(mime: &str) -> bool {
    matches!(mime, "image/png" | "image/jpeg" | "image/gif" | "image/webp")
}

/// One stored picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredImage {
    pub mime_type: String,
    pub bytes: Vec<u8>,
}

/// The store: bytes by id, and the ids in the order they were last used.
struct Store {
    /// Ids in least-recently-used order, oldest first.
    order: Vec<String>,
    images: HashMap<String, StoredImage>,
    used: usize,
}

impl Store {
    fn new() -> Self {
        Self {
            order: Vec::new(),
            images: HashMap::new(),
            used: 0,
        }
    }

    /// Mark an id as just used: it goes to the end, where eviction cannot reach it.
    fn touch(&mut self, id: &str) {
        if let Some(at) = self.order.iter().position(|held| held == id) {
            let id = self.order.remove(at);
            self.order.push(id);
        }
    }

    fn insert(&mut self, id: String, image: StoredImage) {
        self.used += image.bytes.len();
        self.order.push(id.clone());
        self.images.insert(id.clone(), image);
        // Evict from the front until the budget holds, never the image just stored.
        while self.used > BUDGET_BYTES && self.order.len() > 1 {
            let victim = self.order.remove(0);
            if let Some(gone) = self.images.remove(&victim) {
                self.used -= gone.bytes.len();
            }
        }
    }
}

fn store() -> &'static Mutex<Store> {
    static STORE: OnceLock<Mutex<Store>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(Store::new()))
}

/// Keep an image (base64), returning the reference an item carries, or `None` when it
/// is not a picture this server will serve.
pub fn remember_image(mime_type: &str, base64: &str) -> Option<Value> {
    if base64.is_empty() || !allowed(mime_type) {
        return None;
    }
    // A transcript read re-asks for the same pictures a live turn already stored. The
    // memo key is the SHA-256 of the exact base64 text, so a hit returns the same id
    // (still the digest of the decoded bytes) without decoding megabytes again; a miss
    // falls through to the decode below, and an evicted id is decoded and stored again.
    let text_key = text_memo_key(base64);
    if let Some(id) = text_memo_get(&text_key)
        && still_stored(std::slice::from_ref(&id))
    {
        return Some(json!({ "id": id, "mimeType": mime_type }));
    }
    let reference = remember_bytes(mime_type, decode_base64(base64)?)?;
    if let Some(id) = reference.get("id").and_then(Value::as_str) { text_memo_put(text_key, id.to_string()); }
    Some(reference)
}

/// Keep a picture already read as bytes (omp stores a session's pictures as files beside it).
pub fn remember_bytes(mime_type: &str, bytes: Vec<u8>) -> Option<Value> {
    if bytes.is_empty() || !allowed(mime_type) {
        return None;
    }
    let digest = Sha256::digest(&bytes);
    let id: String = digest.iter().take(16).map(|b| format!("{b:02x}")).collect();
    {
        let mut held = store().lock().ok()?;
        if held.images.contains_key(&id) {
            held.touch(&id);
        } else {
            held.insert(
                id.clone(),
                StoredImage {
                    mime_type: mime_type.to_string(),
                    bytes,
                },
            );
        }
    }
    Some(json!({ "id": id, "mimeType": mime_type }))
}

/// Whether every one of these pictures can still be served, marking them all as just used. A
/// kept transcript asks before it is shown again: one evicted picture means reading the file anew.
pub fn still_stored(ids: &[String]) -> bool {
    let Ok(mut held) = store().lock() else { return false };
    if !ids.iter().all(|id| held.images.contains_key(id)) { return false; }
    for id in ids { held.touch(id); }
    true
}

/// text_memo bounds: distinct pictures a server remembers, cleared whole past the cap
/// (a cleared memo only costs a decode again, never a wrong answer).
const TEXT_MEMO_MAX: usize = 1024;

fn text_memo() -> &'static Mutex<std::collections::HashMap<(usize, [u8; 32]), String>> {
    static MEMO: OnceLock<Mutex<std::collections::HashMap<(usize, [u8; 32]), String>>> = OnceLock::new();
    MEMO.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
}

fn text_memo_key(base64: &str) -> (usize, [u8; 32]) {
    let mut key = [0u8; 32];
    key.copy_from_slice(&Sha256::digest(base64.as_bytes()));
    (base64.len(), key)
}

fn text_memo_get(key: &(usize, [u8; 32])) -> Option<String> {
    text_memo().lock().ok()?.get(key).cloned()
}

fn text_memo_put(key: (usize, [u8; 32]), id: String) {
    if let Ok(mut memo) = text_memo().lock() {
        if memo.len() >= TEXT_MEMO_MAX { memo.clear(); }
        memo.insert(key, id);
    }
}

/// The bytes one id names, marking it as just used. `None` when it is gone.
pub fn stored_image(id: &str) -> Option<StoredImage> {
    if id.len() != 32 || !id.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()) {
        return None;
    }
    let mut held = store().lock().ok()?;
    let image = held.images.get(id).cloned()?;
    held.touch(id);
    Some(image)
}

/// Picture blocks in a harness's content (`{type:"image", data, mimeType}`) as references.
pub fn image_refs(content: Option<&Value>) -> Vec<Value> {
    let Some(Value::Array(blocks)) = content else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for block in blocks {
        if block.get("type").and_then(Value::as_str) != Some("image") {
            continue;
        }
        let (Some(data), Some(mime)) = (
            block.get("data").and_then(Value::as_str),
            block.get("mimeType").and_then(Value::as_str),
        ) else {
            continue;
        };
        if let Some(reference) = remember_image(mime, data) {
            out.push(reference);
        }
    }
    out
}

/// Base64 as the harnesses send it. A malformed body is no image rather than an error:
/// the transcript simply shows nothing where a picture would have been.
fn decode_base64(text: &str) -> Option<Vec<u8>> {
    fn value(c: u8) -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => u32::from(c - b'A'),
            b'a'..=b'z' => u32::from(c - b'a') + 26,
            b'0'..=b'9' => u32::from(c - b'0') + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        })
    }
    fn flush(quad: &[u8; 4], count: usize, out: &mut Vec<u8>) -> Option<()> {
        let mut acc = 0u32;
        for (at, byte) in quad[..count].iter().enumerate() {
            acc |= value(*byte)? << (18 - 6 * at);
        }
        let emitted = [(acc >> 16) as u8, (acc >> 8) as u8, acc as u8];
        out.extend_from_slice(&emitted[..count.saturating_sub(1)]);
        Some(())
    }
    // One pass: whitespace is skipped, the first padding byte ends the body (what follows
    // it is ignored), and complete quads flush as they fill. A trailing partial quad emits
    // one byte per extra character, as the chunked reader did.
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut quad = [0u8; 4];
    let mut count = 0usize;
    for byte in text.bytes() {
        match byte {
            b'\n' | b'\r' | b' ' | b'\t' => continue,
            b'=' => break,
            _ => {
                quad[count] = byte;
                count += 1;
                if count == 4 {
                    flush(&quad, 4, &mut out)?;
                    count = 0;
                }
            }
        }
    }
    if count > 0 { flush(&quad, count, &mut out)?; }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-pixel PNG, as a harness sends it.
    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

    #[test]
    fn a_picture_is_kept_under_the_hash_of_its_bytes() {
        let reference = remember_image("image/png", PNG).expect("a picture");
        let id = reference["id"].as_str().expect("an id");
        assert_eq!(id.len(), 32, "the id is the first 32 hex digits of the digest");
        assert!(id.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        assert_eq!(reference["mimeType"], "image/png");
        // The same bytes under the same type give the same id: a chat cannot hoard copies.
        let again = remember_image("image/png", PNG).expect("a picture");
        assert_eq!(again["id"], id);
        let stored = stored_image(id).expect("the bytes");
        assert_eq!(stored.mime_type, "image/png");
        assert!(stored.bytes.starts_with(&[0x89, b'P', b'N', b'G']));
    }

    #[test]
    fn a_document_that_could_run_is_not_a_picture() {
        assert!(remember_image("image/svg+xml", PNG).is_none(), "SVG could run script");
        assert!(remember_image("text/html", PNG).is_none());
        assert!(remember_image("image/png", "").is_none());
    }

    #[test]
    fn an_id_this_store_never_issued_is_not_found() {
        assert!(stored_image("00000000000000000000000000000000").is_none());
        assert!(stored_image("short").is_none());
        assert!(stored_image("ZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZ").is_none());
    }

    #[test]
    fn a_picture_block_becomes_a_reference_and_anything_else_is_ignored() {
        let content = json!([
            { "type": "image", "data": PNG, "mimeType": "image/png" },
            { "type": "text", "text": "not a picture" },
            { "type": "image", "data": "not base64!", "mimeType": "image/png" },
        ]);
        let refs = image_refs(Some(&content));
        assert_eq!(refs.len(), 1, "only the readable picture");
        assert_eq!(refs[0]["mimeType"], "image/png");
        assert!(image_refs(None).is_empty());
        assert!(image_refs(Some(&json!({ "not": "an array" }))).is_empty());
    }

    #[test]
    fn base64_round_trips_including_padding() {
        for (text, want) in [
            ("aGVsbG8=", b"hello".to_vec()),
            ("aGVsbG8h", b"hello!".to_vec()),
            ("YQ==", b"a".to_vec()),
            ("YWI=", b"ab".to_vec()),
            ("YWJj", b"abc".to_vec()),
        ] {
            assert_eq!(decode_base64(text).as_deref(), Some(want.as_slice()), "{text}");
        }
        assert!(decode_base64("!!!!").is_none(), "a malformed body is no image");
    }

    #[test]
    fn eviction_goes_oldest_first_and_never_the_newest() {
        // Exercised on a store of its own, so the shared one is untouched.
        let mut store = Store::new();
        store.insert(
            "old".to_string(),
            StoredImage {
                mime_type: "image/png".into(),
                bytes: vec![0; BUDGET_BYTES],
            },
        );
        store.insert(
            "new".to_string(),
            StoredImage {
                mime_type: "image/png".into(),
                bytes: vec![0; 1],
            },
        );
        // Over budget by one byte: the oldest goes and the newest stays.
        assert!(store.images.contains_key("new"), "the newest is never evicted");
        assert!(!store.images.contains_key("old"));
        assert!(store.used <= BUDGET_BYTES);
    }

    #[test]
    fn reading_a_picture_makes_it_the_last_to_go() {
        let mut store = Store::new();
        store.insert(
            "a".to_string(),
            StoredImage { mime_type: "image/png".into(), bytes: vec![0; 1] },
        );
        store.insert(
            "b".to_string(),
            StoredImage { mime_type: "image/png".into(), bytes: vec![0; 1] },
        );
        store.touch("a");
        assert_eq!(store.order, vec!["b".to_string(), "a".to_string()]);
    }
}
