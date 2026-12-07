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
    let bytes = decode_base64(base64)?;
    if bytes.is_empty() {
        return None;
    }
    let digest = Sha256::digest(&bytes);
    let id: String = digest.iter().take(16).map(|b| format!("{b:02x}")).collect();
    let mut held = store().lock().ok()?;
    if held.images.contains_key(&id) {
        held.touch(&id);
        return Some(json!({ "id": id, "mimeType": mime_type }));
    }
    held.insert(
        id.clone(),
        StoredImage {
            mime_type: mime_type.to_string(),
            bytes,
        },
    );
    Some(json!({ "id": id, "mimeType": mime_type }))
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
    let bytes: Vec<u8> = text
        .bytes()
        .filter(|c| !matches!(c, b'\n' | b'\r' | b' ' | b'\t'))
        .collect();
    let body = bytes.iter().position(|c| *c == b'=').unwrap_or(bytes.len());
    let mut out = Vec::with_capacity(body * 3 / 4);
    for chunk in bytes[..body].chunks(4) {
        let mut acc = 0u32;
        for (at, byte) in chunk.iter().enumerate() {
            acc |= value(*byte)? << (18 - 6 * at);
        }
        let width = chunk.len().saturating_sub(1);
        for at in 0..width {
            out.push((acc >> (16 - 8 * at)) as u8);
        }
    }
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
