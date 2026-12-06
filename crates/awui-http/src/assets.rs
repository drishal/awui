//! The web bundle: `dist/web` on disk when it is there, else the copy the binary
//! carries (`src/server/static-web.ts` and `src/server/embedded.ts`). Both share one
//! caching rule: `index.html` and the worker are never cached, Vite's hashed
//! `/assets/` files are immutable, anything else is an hour.
use std::path::{Component, Path, PathBuf};

use bytes::Bytes;

/// One file the binary carries, with the type it is served as.
#[derive(Debug, Clone, Copy)]
pub struct EmbeddedFile {
    /// The served path, always starting with `/`.
    pub path: &'static str,
    pub content_type: &'static str,
    pub bytes: &'static [u8],
}

/// The web bundle this process serves.
#[derive(Debug, Clone, Default)]
pub struct WebAssets {
    /// The built folder, when one exists; it wins over the embedded copy.
    pub disk_dir: Option<PathBuf>,
    pub embedded: Vec<EmbeddedFile>,
}

impl WebAssets {
    pub fn disk(dir: PathBuf) -> Self {
        Self {
            disk_dir: Some(dir),
            embedded: Vec::new(),
        }
    }

    pub fn embedded_only(files: Vec<EmbeddedFile>) -> Self {
        Self {
            disk_dir: None,
            embedded: files,
        }
    }

    /// The file the binary carries at a served path.
    pub fn embedded_file(&self, path: &str) -> Option<&EmbeddedFile> {
        self.embedded.iter().find(|file| file.path == path)
    }

    /// The shell's HTML (the built index, else the embedded one).
    pub async fn shell_html(&self) -> Option<String> {
        if let Some(dir) = &self.disk_dir
            && let Ok(text) = tokio::fs::read_to_string(dir.join("index.html")).await
        {
            return Some(text);
        }
        let file = self.embedded_file("/index.html")?;
        String::from_utf8(file.bytes.to_vec()).ok()
    }

    /// A file on disk, refusing any path that leaves the folder.
    pub async fn disk_file(&self, url_path: &str) -> Option<(PathBuf, std::fs::Metadata)> {
        let dir = self.disk_dir.as_ref()?;
        let relative = safe_relative(url_path)?;
        let file = dir.join(relative);
        let meta = tokio::fs::metadata(&file).await.ok()?;
        if meta.is_file() {
            Some((file, meta))
        } else {
            None
        }
    }
}

/// A URL path as a relative filesystem path, or None when it tries to leave the root.
pub fn safe_relative(url_path: &str) -> Option<PathBuf> {
    let relative = url_path.trim_start_matches('/');
    if relative.is_empty() {
        return None;
    }
    let path = Path::new(relative);
    if path
        .components()
        .any(|c| !matches!(c, Component::Normal(_)))
    {
        return None;
    }
    Some(path.to_path_buf())
}

/// index.html and the worker are how a deploy reaches a page; Vite's hashed
/// /assets files never change under their name.
pub fn cache_control_for(url_path: &str) -> &'static str {
    if url_path.ends_with(".html") || url_path.starts_with("/index.html") || url_path == "/sw.js" {
        return "no-store";
    }
    if url_path.starts_with("/assets/") {
        return "public, max-age=31536000, immutable";
    }
    "public, max-age=3600"
}

/// The content type express's `res.type(ext)` gives a built file. The embedded map
/// keeps its own types (scripts/build-binary.ts's table), which differ for JSON.
pub fn content_type_for_path(path: &str) -> &'static str {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    match ext.to_ascii_lowercase().as_str() {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "map" => "application/json; charset=utf-8",
        "webmanifest" => "application/manifest+json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/vnd.microsoft.icon",
        "wasm" => "application/wasm",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "txt" => "text/plain; charset=utf-8",
        "md" => "text/markdown; charset=utf-8",
        "xml" => "application/xml; charset=utf-8",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

/// The build id: a short hash of the served index.html, which names the
/// content-hashed bundle. "dev" when there is no shell.
pub fn build_id_of(html: Option<&str>) -> String {
    use sha2::{Digest, Sha256};
    match html {
        Some(html) => Sha256::digest(html.as_bytes())
            .iter()
            .take(5)
            .map(|b| format!("{b:02x}"))
            .collect(),
        None => "dev".to_string(),
    }
}

/// A body and type ready to send.
#[derive(Debug, Clone)]
pub struct AssetBody {
    pub bytes: Bytes,
    pub content_type: &'static str,
    pub cache_control: &'static str,
    /// The served path, which keys the compression cache.
    pub path: String,
    /// A version of the file, so an edited asset is recompressed.
    pub version: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_rules_match_the_server() {
        assert_eq!(cache_control_for("/index.html"), "no-store");
        assert_eq!(cache_control_for("/foo.html"), "no-store");
        assert_eq!(cache_control_for("/sw.js"), "no-store");
        assert_eq!(
            cache_control_for("/assets/x.js"),
            "public, max-age=31536000, immutable"
        );
        assert_eq!(
            cache_control_for("/manifest.webmanifest"),
            "public, max-age=3600"
        );
    }

    #[test]
    fn a_path_cannot_leave_the_root() {
        assert_eq!(
            safe_relative("/assets/x.js"),
            Some(PathBuf::from("assets/x.js"))
        );
        assert!(safe_relative("/../secret").is_none());
        assert!(safe_relative("/a/../../b").is_none());
        assert!(safe_relative("/").is_none());
    }
}
