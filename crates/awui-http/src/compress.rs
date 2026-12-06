//! Compressed responses (`src/server/compress.ts`): the web bundle as brotli or
//! gzip, compressed once per asset and kept, and large `/api` JSON compressed per
//! request. Nothing is compressed below 1 KiB (static) or 2 KiB (JSON), and only
//! text types: an image or font is already small.
use std::collections::HashMap;
use std::io::Write;
use std::sync::{Arc, Mutex};

use bytes::Bytes;

/// What is kept compressed, so the cache cannot grow with a long-lived process.
const MAX_ENTRIES: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Br,
    Gzip,
}

impl Encoding {
    pub fn as_str(self) -> &'static str {
        match self {
            Encoding::Br => "br",
            Encoding::Gzip => "gzip",
        }
    }
}

/// Whether this content type is compressed at all: text, JavaScript, JSON, a
/// manifest, WebAssembly, or an SVG.
pub fn compressible(content_type: &str, byte_length: usize) -> bool {
    const MIN_BYTES: usize = 1024;
    if byte_length < MIN_BYTES {
        return false;
    }
    let kind = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    kind.starts_with("text/")
        || matches!(
            kind.as_str(),
            "application/javascript"
                | "application/json"
                | "application/manifest+json"
                | "application/wasm"
                | "image/svg+xml"
        )
}

/// The best encoding an `Accept-Encoding` header allows (brotli over gzip), or null.
/// A `;q=0` refuses that encoding.
pub fn negotiate(accept_encoding: Option<&str>) -> Option<Encoding> {
    let header = accept_encoding?;
    let mut br = false;
    let mut gzip = false;
    let mut star = false;
    for part in header.split(',') {
        let lower = part.trim().to_ascii_lowercase();
        let mut name_and_params = lower.split(';').map(str::trim);
        let name = name_and_params.next().unwrap_or("");
        let q = name_and_params.find(|p| p.starts_with("q="));
        if let Some(q) = q {
            let value: f64 = q[2..].trim().parse().unwrap_or(0.0);
            if value <= 0.0 || value.is_nan() {
                continue;
            }
        }
        match name {
            "br" => br = true,
            "gzip" => gzip = true,
            "*" => star = true,
            _ => {}
        }
    }
    if br {
        return Some(Encoding::Br);
    }
    if gzip || star {
        return Some(Encoding::Gzip);
    }
    None
}

/// The compressed bytes. Quality 9 for an asset (a one-time cost per file), 4/5 for
/// an API answer (cheap enough to do on every call).
pub fn compress_blocking(encoding: Encoding, body: &[u8], asset: bool) -> std::io::Result<Bytes> {
    match encoding {
        Encoding::Br => {
            let quality = if asset { 9 } else { 4 };
            let mut out = Vec::with_capacity(body.len() / 3 + 64);
            {
                let mut writer = brotli::CompressorWriter::new(&mut out, 4096, quality, 22);
                writer.write_all(body)?;
            }
            Ok(Bytes::from(out))
        }
        Encoding::Gzip => {
            let level = if asset { 9 } else { 5 };
            let mut encoder = flate2::write::GzEncoder::new(
                Vec::with_capacity(body.len() / 3 + 64),
                flate2::Compression::new(level),
            );
            encoder.write_all(body)?;
            Ok(Bytes::from(encoder.finish()?))
        }
    }
}

/// The body compressed once per key (a path and its version): concurrent first
/// requests share one run, and a failure is not kept.
#[derive(Debug, Default)]
pub struct CompressionCache {
    entries: Mutex<HashMap<String, Arc<Bytes>>>,
}

impl CompressionCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// A cached compressed body, or None when compression failed (the caller then
    /// falls back to the raw bytes).
    pub async fn get(
        &self,
        key: &str,
        encoding: Encoding,
        body: Arc<Vec<u8>>,
        asset: bool,
    ) -> Option<Arc<Bytes>> {
        let at = format!("{}:{key}", encoding.as_str());
        if let Some(held) = self
            .entries
            .lock()
            .ok()
            .and_then(|entries| entries.get(&at).cloned())
        {
            return Some(held);
        }
        let compressed =
            tokio::task::spawn_blocking(move || compress_blocking(encoding, &body, asset).ok())
                .await
                .ok()
                .flatten()?;
        let shared = Arc::new(compressed);
        if let Ok(mut entries) = self.entries.lock() {
            if entries.len() >= MAX_ENTRIES
                && let Some(oldest) = entries.keys().next().cloned()
            {
                entries.remove(&oldest);
            }
            entries.insert(at, shared.clone());
        }
        Some(shared)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negotiates_like_the_server() {
        assert_eq!(negotiate(None), None);
        assert_eq!(negotiate(Some("gzip, deflate, br")), Some(Encoding::Br));
        assert_eq!(negotiate(Some("gzip")), Some(Encoding::Gzip));
        assert_eq!(negotiate(Some("*")), Some(Encoding::Gzip));
        assert_eq!(negotiate(Some("br;q=0, gzip")), Some(Encoding::Gzip));
        assert_eq!(negotiate(Some("gzip;q=0, br;q=0")), None);
        assert_eq!(negotiate(Some("identity")), None);
    }

    #[test]
    fn only_text_is_compressed() {
        assert!(compressible("text/html; charset=utf-8", 2048));
        assert!(compressible("application/json", 2048));
        assert!(compressible("application/wasm", 2048));
        assert!(compressible("image/svg+xml", 2048));
        assert!(!compressible("image/png", 4096));
        assert!(!compressible("text/html; charset=utf-8", 100));
        assert!(!compressible("application/octet-stream", 4096));
    }

    #[test]
    fn round_trips_both_encodings() {
        let body = b"hello awui ".repeat(200);
        let br = compress_blocking(Encoding::Br, &body, true).unwrap();
        let gz = compress_blocking(Encoding::Gzip, &body, true).unwrap();
        assert!(br.len() < body.len());
        assert!(gz.len() < body.len());
        use flate2::read::GzDecoder;
        use std::io::Read;
        let mut out = Vec::new();
        GzDecoder::new(&gz[..]).read_to_end(&mut out).unwrap();
        assert_eq!(out, body);
    }
}
