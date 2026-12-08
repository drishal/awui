//! A bounded pull-request reading guide (`src/server/pr-tour.ts`). gh supplies
//! metadata and a patch; no remote text becomes a local path or an approval. A
//! process-local cache keeps the read guide while navigation checks its head.

use crate::pr_shared::{Error, internal, prefix};
use crate::workspaces::WorkspaceInfo;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

const MAX_FILES: usize = 80;
const MAX_PATCH_BYTES: usize = 512 * 1024;
const MAX_TOTAL_BYTES: usize = 768 * 1024;
const MAX_FILE_BYTES: usize = 96 * 1024;
const OMITTED: &str = "[awui: large diff omitted; inspect the rest before approval]";
pub const MAX_TOURS: usize = 16;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TourFile {
    pub path: String,
    pub bucket: String,
    pub diff: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Tour {
    pub pr: u32,
    pub title: String,
    pub files: Vec<TourFile>,
    pub head: String,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Guide {
    pub tour: Tour,
    pub stale: bool,
}

/// Normalize separators and parent components for validation only. The original
/// display path stays untouched, as it does in the reference.
pub fn safe_tour_path(raw: &str) -> Option<String> {
    if raw.contains(['\0', '\n']) {
        return None;
    }
    let raw = raw.replace('\\', "/");
    if raw.starts_with('/') {
        return None;
    }
    let mut parts = Vec::new();
    for part in raw.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return None;
                }
            }
            other => parts.push(other),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn header_name(raw: &str) -> Option<String> {
    if !raw.starts_with('"') {
        return Some(raw.split('\t').next().unwrap_or("").to_string());
    }
    let inner = raw.strip_prefix('"')?.strip_suffix('"')?;
    let chars: Vec<char> = inner.chars().collect();
    let mut out = String::new();
    let mut at = 0usize;
    while at < chars.len() {
        if chars[at] != '\\' {
            out.push(chars[at]);
            at += 1;
            continue;
        }
        at += 1;
        if at + 2 < chars.len() && chars[at..at + 3].iter().all(|ch| matches!(ch, '0'..='7')) {
            let value = chars[at..at + 3].iter().collect::<String>();
            let byte = u32::from_str_radix(&value, 8).ok()?;
            out.push(char::from_u32(byte)?);
            at += 3;
            continue;
        }
        let ch = *chars.get(at)?;
        out.push(match ch {
            '\\' => '\\',
            '"' => '"',
            'a' => '\x07',
            'b' => '\x08',
            'f' => '\x0c',
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            'v' => '\x0b',
            _ => return None,
        });
        at += 1;
    }
    Some(out)
}

fn heading_name(line: &str) -> Option<String> {
    let rest = line.strip_prefix("diff --git a/")?;
    let (left, right) = rest.split_once(" b/")?;
    (!left.is_empty() && !right.is_empty()).then(|| right.to_string())
}

fn without_ab(path: &str) -> String {
    path.strip_prefix("a/").or_else(|| path.strip_prefix("b/")).unwrap_or(path).to_string()
}

fn chunk_path(chunk: &str) -> Option<String> {
    let mut next = None;
    let mut old = None;
    let mut rename = None;
    let mut fallback = None;
    for line in chunk.split('\n') {
        if line.starts_with("+++") && line[3..].starts_with(char::is_whitespace) {
            next = header_name(&line[4..]);
        } else if line.starts_with("---") && line[3..].starts_with(char::is_whitespace) {
            old = header_name(&line[4..]);
        } else if let Some(raw) = line.strip_prefix("rename to ") {
            rename = header_name(raw);
        } else if line.starts_with("diff --git ") {
            fallback = heading_name(line);
        }
    }
    for candidate in [next, old, rename, fallback].into_iter().flatten() {
        if candidate != "/dev/null" {
            return Some(without_ab(&candidate));
        }
    }
    None
}

/// Match the default source/tests/generated piles without treating a path as an
/// operation. Generated wins over tests, including generated test files.
fn bucket_of(path: &str) -> &'static str {
    let parts: Vec<&str> = path.split('/').collect();
    let name = parts.last().copied().unwrap_or("");
    let generated = name.contains(".min.") || name.contains(".gen.") || name.contains(".generated.")
        || parts.iter().any(|part| matches!(*part, "dist" | "build" | "out" | "vendor" | "node_modules"))
        || name.ends_with("-lock.json") || name.ends_with(".lock") || matches!(name, "package-lock.json" | "pnpm-lock.yaml" | "yarn.lock" | "Cargo.lock" | "go.sum");
    if generated {
        return "generated";
    }
    let tests = name.contains(".test.") || name.contains(".spec.") || name.ends_with(".snap")
        || name.rsplit_once("_test.").is_some();
    if tests { "tests" } else { "source" }
}

fn mechanical(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    if lower.contains("lock") || lower.contains("license") || lower.ends_with(".bundle.js") || lower.ends_with(".bundle.map") {
        return true;
    }
    lower.split('/').last().is_some_and(|name| name.split('.').any(|part| part == "min"))
}

fn configuration(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or("");
    name.starts_with("tsconfig")
        || ["vite.config.", "jest.config.", "eslint.config.", "prettier.config."].iter().any(|prefix| name.starts_with(prefix))
        || lower.split('/').any(|part| part == ".github")
}

pub fn ordered_tour_files(files: &[TourFile]) -> Vec<TourFile> {
    let mut files = files.to_vec();
    files.sort_by(|a, b| {
        let rank = |file: &TourFile| if mechanical(&file.path) || configuration(&file.path) {
            100
        } else {
            match file.bucket.as_str() { "tests" => 1, "generated" => 2, _ => 0 }
        };
        rank(a).cmp(&rank(b)).then_with(|| a.path.cmp(&b.path))
    });
    files
}


fn split_patch(patch: &str) -> Vec<&str> {
    let mut chunks = Vec::new();
    let mut start = 0usize;
    let mut from = 0usize;
    while let Some(relative) = patch[from..].find('\n') {
        let at = from + relative;
        let after = at + 1;
        if patch[after..].starts_with("diff --git ") {
            chunks.push(&patch[start..at]);
            start = after;
        }
        from = after;
    }
    chunks.push(&patch[start..]);
    chunks
}

/// Cut only at git file headers and bound every file and the whole guide.
pub fn patch_files_with_limits(patch: &str, file_cap: usize, total_cap: usize) -> Result<(Vec<TourFile>, bool), Error> {
    if patch.len() > MAX_PATCH_BYTES {
        return Err(Error::new(413, "tour_too_large", "This PR diff exceeds the 512 KiB review-tour bound; inspect the rest on GitHub before approving it"));
    }
    let mut files = Vec::new();
    let mut truncated = false;
    let mut bytes = 0usize;
    for chunk in split_patch(patch) {
        if chunk.trim().is_empty() {
            continue;
        }
        if files.len() >= file_cap {
            truncated = true;
            continue;
        }
        let Some(first) = chunk.split('\n').next() else { continue };
        if heading_name(first).is_none() {
            continue;
        }
        let Some(path) = chunk_path(chunk).filter(|path| safe_tour_path(path).is_some()) else { continue };
        let data = if chunk.encode_utf16().count() > MAX_FILE_BYTES {
            // ASCII patch bounds and UTF-16 compatibility: neither kind of length
            // may turn a large file into an unbounded response.
            format!("{}\n{OMITTED}\n", prefix(chunk, MAX_FILE_BYTES))
        } else {
            chunk.to_string()
        };
        if bytes + data.len() > total_cap {
            truncated = true;
            break;
        }
        let binary = chunk.split('\n').any(|line| (line.starts_with("Binary files ") && line.ends_with("differ")) || line == "GIT binary path");
        let diff = if binary { None } else { crate::unified_diff::parse_unified(&data) };
        let note = if binary {
            Some("Binary diff omitted; inspect it on GitHub".to_string())
        } else if diff.is_none() {
            Some("No line changes (metadata only); inspect this file on GitHub".to_string())
        } else {
            None
        };
        truncated |= data != chunk;
        bytes += data.len();
        files.push(TourFile { path: path.clone(), bucket: bucket_of(&path).to_string(), diff, note });
    }
    Ok((files, truncated))
}

pub fn patch_files(patch: &str) -> Result<(Vec<TourFile>, bool), Error> {
    patch_files_with_limits(patch, MAX_FILES, MAX_TOTAL_BYTES)
}

fn head_key(pr: u32, oid: &str) -> String {
    let digest = Sha256::digest(format!("{pr}:{oid}").as_bytes());
    digest[..8].iter().map(|byte| format!("{byte:02x}")).collect()
}

fn valid_oid(value: &str) -> bool {
    (7..=64).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}


#[derive(Clone)]
pub struct PrTours {
    tools: crate::github::Runner,
    saved: Arc<Mutex<HashMap<String, Guide>>>,
    insertion: Arc<Mutex<Vec<String>>>,
}

impl PrTours {
    pub fn new(tools: crate::github::Runner) -> Self {
        Self { tools, saved: Arc::new(Mutex::new(HashMap::new())), insertion: Arc::new(Mutex::new(Vec::new())) }
    }

    async fn head_of(&self, ws: &WorkspaceInfo, pr: u32) -> Result<String, Error> {
        let number = pr.to_string();
        let raw = self.tools.gh(Path::new(&ws.path), &["pr", "view", &number, "--json", "headRefOid"]).await.map_err(|_| internal())?;
        let doc: Value = serde_json::from_str(&raw).map_err(|_| internal())?;
        let Some(oid) = doc.get("headRefOid").and_then(Value::as_str).filter(|oid| valid_oid(oid)) else {
            return Err(Error::new(502, "github_failed", format!("GitHub did not return a readable head OID for pull request #{pr}")));
        };
        Ok(head_key(pr, oid))
    }

    pub async fn create(&self, ws: &WorkspaceInfo, pr: u32) -> Result<Tour, Error> {
        if !(1..=99_999).contains(&pr) {
            return Err(Error::new(400, "bad_pr", "Choose a PR number for this repository"));
        }
        let number = pr.to_string();
        let raw = self.tools.gh(Path::new(&ws.path), &["pr", "view", &number, "--json", "title,url,headRefOid"]).await.map_err(|_| internal())?;
        let doc: Value = serde_json::from_str(&raw).map_err(|_| internal())?;
        let valid = doc.get("title").and_then(Value::as_str).is_some()
            && doc.get("url").and_then(Value::as_str).is_some_and(|url| url.starts_with("https://"))
            && doc.get("headRefOid").and_then(Value::as_str).is_some_and(valid_oid);
        if !valid {
            return Err(Error::new(502, "github_failed", format!("GitHub did not return a readable pull request #{pr}")));
        }
        let title = prefix(doc["title"].as_str().unwrap_or(""), 200);
        let oid = doc["headRefOid"].as_str().unwrap_or("");
        let patch = self.tools.gh(Path::new(&ws.path), &["pr", "diff", &number]).await.map_err(|_| internal())?;
        let (files, truncated) = patch_files(&patch)?;
        Ok(Tour { pr, title, files: ordered_tour_files(&files), head: head_key(pr, oid), truncated })
    }

    /// Keep the old guide when only the head moved; replace it only on regenerate.
    pub async fn read(&self, ws: &WorkspaceInfo, pr: u32, regenerate: bool) -> Result<Guide, Error> {
        if ws.id.len() != 22 || !ws.id.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')) {
            return Err(internal());
        }
        if !(1..=99_999).contains(&pr) {
            return Err(Error::new(400, "bad_pr", "Choose a PR number for this repository"));
        }
        let key = format!("{}:{pr}", ws.id);
        let prior = self.saved.lock().map_err(|_| internal())?.get(&key).cloned();
        if let Some(prior) = prior.filter(|_| !regenerate) {
            let current = self.head_of(ws, pr).await?;
            if prior.stale {
                return Ok(prior);
            }
            return Ok(Guide { stale: prior.tour.head != current, ..prior });
        }
        let guide = Guide { tour: self.create(ws, pr).await?, stale: false };
        let mut saved = self.saved.lock().map_err(|_| internal())?;
        let mut insertion = self.insertion.lock().map_err(|_| internal())?;
        if !saved.contains_key(&key) {
            insertion.push(key.clone());
        }
        saved.insert(key, guide.clone());
        while saved.len() > MAX_TOURS {
            let Some(oldest) = insertion.first().cloned() else { break };
            insertion.remove(0);
            saved.remove(&oldest);
        }
        Ok(guide)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str) -> TourFile {
        let mut files = patch_files(&format!("diff --git a/{path} b/{path}\n+line\n")).unwrap().0;
        files.remove(0)
    }

    #[test]
    fn reads_source_before_tests_generated_and_mechanical_changes() {
        let files = ["dist/bundle.js", "src/main.ts", "test/check.js", "package-lock.json", "tsconfig.json"].map(file);
        let paths: Vec<String> = ordered_tour_files(&files).into_iter().map(|file| file.path).collect();
        assert_eq!(paths, ["src/main.ts", "test/check.js", "dist/bundle.js", "package-lock.json", "tsconfig.json"]);
    }

    #[test]
    fn pathological_or_fabricated_paths_are_not_tour_files() {
        for path in ["../outside/main.js", "/main.js", "src/../../evil.ts", "", "src/\0evil.ts"] {
            assert_eq!(safe_tour_path(path), None, "{path}");
        }
        assert_eq!(safe_tour_path("src/path/to.js").as_deref(), Some("src/path/to.js"));
        assert!(patch_files("remote message\ndiff --git a/src/main.js b/src/main.js\n@@ -0,0 +1 @@\n+checked;").unwrap().0[0].diff.is_some());
    }

    #[test]
    fn quoted_file_headers_and_boundary_file_headers_keep_real_paths() {
        let patch = "diff --git a/a b/b\n--- \"a/src/one\\tname.ts\"\n+++ /dev/null\n@@ -1 +0,0 @@\n-old\ndiff --git a/copy.txt b/copy.txt\n+diff --git a/not-a-header.ts b/not-a-header.ts\n";
        let (files, _) = patch_files(patch).unwrap();
        assert_eq!(files[0].path, "src/one\tname.ts");
        assert_eq!(files[1].path, "copy.txt");
        let (files, _) = patch_files("diff --git a/src/a.ts b/src/a.ts\nBinary files a/src/a.ts and b/src/a.ts differ\n").unwrap();
        assert_eq!(files[0].bucket, "source");
    }
    #[test]
    fn file_buckets_and_clipping_keep_the_reference_limits() {
        let (files, _) = patch_files("diff --git a/src/THING.TEST.ts b/src/THING.TEST.ts\n+checked;\n").unwrap();
        assert_eq!(files[0].path, "src/THING.TEST.ts");
        assert_eq!(files[0].bucket, "source");
        let chunk = format!("diff --git a/src/core.ts b/src/core.ts\n@@ -0,0 +1,{} @@\n+{}", MAX_FILE_BYTES + 1, "é".repeat(MAX_FILE_BYTES));
        let (files, truncated) = patch_files(&chunk).unwrap();
        assert!(truncated);
        let line = files[0].diff.as_ref().unwrap()["lines"][0]["text"].as_str().unwrap();
        assert!(line.encode_utf16().count() < MAX_FILE_BYTES);
        assert!(!files[0].diff.is_none());
    }


    #[test]
    fn additions_deletions_binary_metadata_and_file_bounds_are_explicit() {
        let (files, _) = patch_files("diff --git a/image.png b/image.png\nBinary files a/image.png and b/image.png differ\n").unwrap();
        assert_eq!(files[0].note.as_deref(), Some("Binary diff omitted; inspect it on GitHub"));
        let (files, _) = patch_files("diff --git a/src/legacy.ts b/src/legacy.ts\ndeleted file mode 100644\n--- a/src/legacy.ts\n+++ /dev/null\n@@ -1 +0,0 @@\n-removed;\n").unwrap();
        assert_eq!(files[0].diff.as_ref().unwrap()["removed"], 1);
        let patch = (0..81).map(|n| format!("diff --git a/src/{n}.js b/src/{n}.js\n+line;")).collect::<Vec<_>>().join("\n");
        assert!(patch_files(&patch).unwrap().1);
        assert_eq!(patch_files(&"x".repeat(MAX_PATCH_BYTES + 1)).unwrap_err().code, "tour_too_large");
    }
}
