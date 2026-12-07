//! A project's files, one file's text, a search, and one new upload: bounded,
//! realpath-confined, and read through `git` where the project is a checkout
//! (`src/server/project-files.ts`, `file-view.ts`, `project-search.ts`,
//! `project-upload.ts`).
use std::path::{Path, PathBuf};
use std::process::Stdio;

/// Files a picker lists at most: a mention picker needs to find, not to enumerate a monorepo.
const MAX_FILES: usize = 50_000;
/// How deep the fallback walk goes.
const WALK_DEPTH: usize = 8;
/// The file viewer's own bound: the first 512 KB, cut at a line.
pub const VIEW_BYTES: usize = 512 * 1024;
/// A NUL in the first stretch of bytes: a binary file.
const SNIFF_BYTES: usize = 8192;
/// Matches a project search returns at most.
const MAX_MATCHES: usize = 200;
/// Bytes one upload may add.
pub const MAX_UPLOAD_BYTES: usize = 8 * 1024 * 1024;
/// An upload's name is a plain file name, at most this long.
const UPLOAD_NAME_CHARS: usize = 120;
/// Folders and files the fallback walk skips (the same list the sidecar lists).
const SKIP: [&str; 12] = [
    "node_modules",
    "dist",
    "build",
    "target",
    ".git",
    ".direnv",
    ".devenv",
    ".venv",
    "__pycache__",
    ".next",
    ".cache",
    ".awui",
];

/// A project route's refusal with the status and code its route sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectError {
    pub status: u16,
    pub code: &'static str,
    pub message: String,
}

impl ProjectError {
    pub fn new(status: u16, code: &'static str, message: &str) -> Self {
        Self {
            status,
            code,
            message: message.to_string(),
        }
    }
}

/// The project's own files, relative to its top: what git tracks plus untracked
/// files it does not ignore, else a bounded walk. `awui`'s own records stay out.
pub async fn list_files(root: &Path) -> Result<Vec<String>, ProjectError> {
    if let Some(output) = git(
        root,
        &[
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ],
    )
    .await
    {
        let text = String::from_utf8_lossy(&output);
        let mut files: Vec<String> = text
            .split('\0')
            .filter(|path| !path.is_empty() && *path != ".awui" && !path.starts_with(".awui/"))
            .take(MAX_FILES)
            .map(str::to_string)
            .collect();
        files.dedup();
        return Ok(files);
    }
    let mut out = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        if depth > WALK_DEPTH || out.len() >= MAX_FILES {
            continue;
        }
        let Ok(mut entries) = tokio::fs::read_dir(&dir).await else {
            continue;
        };
        while let Ok(Some(entry)) = entries.next_entry().await {
            if out.len() >= MAX_FILES {
                return Ok(out);
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || SKIP.contains(&name.as_str()) {
                continue;
            }
            let path = entry.path();
            // A link is not followed: it could list what is outside the project.
            let Ok(kind) = entry.file_type().await else {
                continue;
            };
            if kind.is_dir() {
                stack.push((path, depth + 1));
            } else if kind.is_file()
                && let Ok(relative) = path.strip_prefix(root)
            {
                out.push(relative.to_string_lossy().to_string());
            }
        }
    }
    out.sort();
    Ok(out)
}

/// Whether the project lists `rel`; a miss re-reads the list once, since an agent
/// may have just made the file.
pub async fn known_file(root: &Path, rel: &str) -> bool {
    let listed = list_files(root).await.unwrap_or_default();
    if listed.iter().any(|file| file == rel) {
        return true;
    }
    // A second look after the first read: a file made between calls is found.
    list_files(root)
        .await
        .map(|files| files.iter().any(|file| file == rel))
        .unwrap_or(false)
}

/// Run git in a project with the server's hardened arguments.
async fn git(root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let mut command = tokio::process::Command::new("git");
    command
        .current_dir(root)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("HOME", std::env::var("HOME").unwrap_or_default())
        .arg("--no-pager")
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=",
            "-c",
            "gc.auto=0",
        ])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let output = command.output().await.ok()?;
    if output.status.success() {
        Some(output.stdout)
    } else {
        None
    }
}

/// A relative path inside the project, with forward slashes; a path that leaves it
/// (or was never listed) is refused by its reader.
fn relative_path(input: &str) -> Result<String, ProjectError> {
    if input.is_empty() || input.len() > 4096 || input.contains('\0') {
        return Err(ProjectError::new(400, "bad_path", "Invalid path"));
    }
    let path = Path::new(input);
    if path.is_absolute()
        || path
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return Err(ProjectError::new(
            403,
            "outside_project",
            "That file is outside the project",
        ));
    }
    Ok(input
        .split(std::path::MAIN_SEPARATOR)
        .collect::<Vec<_>>()
        .join("/"))
}

/// A project file, checked the way the file viewer checks it: listed by the
/// project, inside its real path, opened as the very file that was checked.
async fn listed(
    root: &Path,
    input: &str,
) -> Result<(PathBuf, std::fs::Metadata, String), ProjectError> {
    let shown = relative_path(input)?;
    let absolute = root.join(&shown);
    let real_root = tokio::fs::canonicalize(root)
        .await
        .map_err(|_| ProjectError::new(404, "missing_project", "That project folder is gone"))?;
    if !known_file(&real_root, &shown).await {
        return Err(ProjectError::new(
            404,
            "not_listed",
            "Only the project's own files open here: what git tracks, or does not ignore",
        ));
    }
    let real = tokio::fs::canonicalize(&absolute)
        .await
        .map_err(|_| ProjectError::new(404, "missing_file", "That file no longer exists"))?;
    if !crate::workspaces::is_within(&real_root, &real) {
        return Err(ProjectError::new(
            403,
            "outside_project",
            "That file links out of the project",
        ));
    }
    let meta = tokio::fs::metadata(&real)
        .await
        .map_err(|_| ProjectError::new(404, "missing_file", "That file no longer exists"))?;
    if !meta.is_file() {
        return Err(ProjectError::new(400, "not_file", "That is not a file"));
    }
    Ok((real, meta, shown))
}

/// Open the checked file and only that file: a link or a swap after the check is
/// refused by its device and inode.
async fn open_checked(
    real: &Path,
    meta: &std::fs::Metadata,
) -> Result<std::fs::File, ProjectError> {
    use std::os::unix::fs::MetadataExt;
    use std::os::unix::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(real)
        .map_err(|_| {
            ProjectError::new(
                409,
                "file_changed",
                "That file changed while it was opened; try again",
            )
        })?;
    let now = file.metadata().map_err(|_| {
        ProjectError::new(
            409,
            "file_changed",
            "That file changed while it was opened; try again",
        )
    })?;
    if now.dev() != meta.dev() || now.ino() != meta.ino() {
        return Err(ProjectError::new(
            409,
            "file_changed",
            "That file changed while it was opened; try again",
        ));
    }
    Ok(file)
}

/// One project file as the viewer draws it: its text (null for a binary file),
/// the first 512 KB, cut at a line, and its size on disk.
pub async fn view_file(root: &Path, input: &str) -> Result<serde_json::Value, ProjectError> {
    use std::io::Read;
    let (real, meta, shown) = listed(root, input).await?;
    let mut file = open_checked(&real, &meta).await?;
    let mut bytes = vec![0u8; (meta.len() as usize).min(VIEW_BYTES)];
    let read = file
        .read(&mut bytes)
        .map_err(|_| ProjectError::new(422, "read_failed", "That file could not be read"))?;
    bytes.truncate(read);
    let binary = bytes[..bytes.len().min(SNIFF_BYTES)].contains(&0);
    let truncated = meta.len() as usize > bytes.len();
    let text = if binary {
        None
    } else {
        Some(String::from_utf8_lossy(&bytes).to_string())
    };
    // A cut file ends at its last whole line, not in the middle of one (or of a character).
    let text = text.map(|text| {
        if truncated {
            match text.rfind('\n') {
                Some(at) => text[..=at].to_string(),
                None => String::new(),
            }
        } else {
            text
        }
    });
    let lines = text.as_ref().map(|text| {
        if text.is_empty() {
            0
        } else {
            text.lines().count()
        }
    });
    Ok(serde_json::json!({
        "path": shown,
        "size": meta.len(),
        "text": text,
        "binary": binary,
        "truncated": truncated,
        "lines": lines.unwrap_or(0),
    }))
}

/// How well a path answers a mention query: its own name first, then anywhere in the path, then
/// the query's letters in order. `None` when it does not answer at all (the reference's `score`).
fn score(file: &str, query: &str) -> Option<u8> {
    let lowered = file.to_lowercase();
    let base = lowered.rsplit('/').next().unwrap_or(&lowered);
    if base.starts_with(query) {
        return Some(0);
    }
    if base.contains(query) {
        return Some(1);
    }
    if lowered.contains(query) {
        return Some(2);
    }
    let mut at = 0usize;
    for ch in query.chars() {
        let found = lowered[at..].find(ch)?;
        at += found + ch.len_utf8();
    }
    Some(3)
}

/// The best `limit` files for a mention query, shortest first within a rank; with no query, the
/// shortest paths (the project's top level), as `searchFiles` answers.
pub fn search_files(files: &[String], query: &str, limit: usize) -> Vec<String> {
    let q = query.trim().to_lowercase();
    let mut ranked: Vec<(u8, usize, &String)> = Vec::new();
    for file in files {
        let rank = if q.is_empty() { Some(0) } else { score(file, &q) };
        if let Some(rank) = rank {
            ranked.push((rank, file.len(), file));
        }
    }
    ranked.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)).then_with(|| a.2.cmp(b.2)));
    ranked.into_iter().take(limit).map(|(_, _, file)| file.clone()).collect()
}

/// The largest image the viewer previews.
pub const MEDIA_BYTES: u64 = 20 * 1024 * 1024;

/// An image's bytes from a listed project file, typed by its magic bytes rather than its name, so
/// a `.png` that is really a page or a script is refused (the reference's `readMedia`).
pub async fn read_media(root: &Path, input: &str) -> Result<(Vec<u8>, &'static str), ProjectError> {
    use std::io::Read;
    let (real, meta, _shown) = listed(root, input).await?;
    if meta.len() > MEDIA_BYTES {
        return Err(ProjectError::new(413, "too_large", "That image is larger than 20 MB"));
    }
    let mut file = open_checked(&real, &meta).await?;
    let mut bytes = vec![0u8; meta.len().min(MEDIA_BYTES) as usize];
    let read = file
        .read(&mut bytes)
        .map_err(|_| ProjectError::new(422, "read_failed", "That file could not be read"))?;
    bytes.truncate(read);
    let head = &bytes[..bytes.len().min(16)];
    let mime = if head.starts_with(&[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]) {
        "image/png"
    } else if head.starts_with(&[0xff, 0xd8, 0xff]) {
        "image/jpeg"
    } else if head.starts_with(b"GIF8") {
        "image/gif"
    } else if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WEBP") {
        "image/webp"
    } else {
        return Err(ProjectError::new(
            415,
            "not_an_image",
            "Only PNG, JPEG, GIF, and WebP images preview here",
        ));
    };
    Ok((bytes, mime))
}

/// One file's text, bounded (the file viewer's own rule).
pub async fn read_file(root: &Path, input: &str) -> Result<String, ProjectError> {
    let view = view_file(root, input).await?;
    view.get("text")
        .and_then(|text| text.as_str())
        .map(str::to_string)
        .ok_or_else(|| ProjectError::new(415, "binary_file", "That file is binary"))
}

/// `git grep -F` where the project is a checkout, else a bounded walk.
pub async fn search(root: &Path, query: &str) -> Result<Vec<serde_json::Value>, ProjectError> {
    if query.is_empty() || query.chars().count() > 200 {
        return Err(ProjectError::new(
            400,
            "invalid_request",
            "q: must be 1-200 characters",
        ));
    }
    if let Some(output) = git(root, &["grep", "-I", "-n", "-F", "--no-color", "-e", query]).await {
        let text = String::from_utf8_lossy(&output);
        let matches = text
            .lines()
            .take(MAX_MATCHES)
            .filter_map(|line| {
                let mut parts = line.splitn(3, ':');
                let file = parts.next()?;
                let line_number = parts.next()?.parse::<u32>().ok()?;
                let text = parts
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take(400)
                    .collect::<String>();
                Some(serde_json::json!({ "path": file, "line": line_number, "text": text }))
            })
            .collect();
        return Ok(matches);
    }
    let mut matches = Vec::new();
    for file in list_files(root).await? {
        let path = root.join(&file);
        let Ok(meta) = tokio::fs::metadata(&path).await else {
            continue;
        };
        if meta.len() as usize > VIEW_BYTES {
            continue;
        }
        let Ok(text) = tokio::fs::read_to_string(&path).await else {
            continue;
        };
        for (index, line) in text.lines().enumerate() {
            if line.contains(query) {
                matches.push(serde_json::json!({ "path": file, "line": index + 1, "text": line.chars().take(400).collect::<String>() }));
                if matches.len() >= MAX_MATCHES {
                    return Ok(matches);
                }
            }
        }
    }
    Ok(matches)
}

/// Add one new file to the project: by its base name only, into the project's real
/// path, exclusive create so nothing is clobbered and there is no check-then-write.
pub async fn upload(
    root: &Path,
    name: &str,
    bytes: &[u8],
) -> Result<serde_json::Value, ProjectError> {
    if bytes.len() > MAX_UPLOAD_BYTES {
        return Err(ProjectError::new(
            413,
            "too_large",
            "An upload is at most 8 MB",
        ));
    }
    let base = Path::new(name)
        .file_name()
        .map(|name| name.to_string_lossy().trim().to_string())
        .unwrap_or_default();
    if base.is_empty()
        || base == "."
        || base == ".."
        || base.contains('\0')
        || base.chars().count() > UPLOAD_NAME_CHARS
    {
        return Err(ProjectError::new(
            400,
            "bad_name",
            "Name the file with a plain file name",
        ));
    }
    let real = tokio::fs::canonicalize(root)
        .await
        .map_err(|_| ProjectError::new(404, "missing_project", "That project folder is gone"))?;
    let dest = real.join(&base);
    if !crate::workspaces::is_within(&real, &dest) {
        return Err(ProjectError::new(
            403,
            "outside_project",
            "That name points out of the project",
        ));
    }
    use std::io::Write;
    let mut file = match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&dest)
    {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(ProjectError::new(
                409,
                "file_exists",
                &format!("{base} is already there"),
            ));
        }
        Err(error) => return Err(ProjectError::new(422, "write_failed", &error.to_string())),
    };
    if let Err(error) = file.write_all(bytes) {
        drop(file);
        let _ = std::fs::remove_file(&dest);
        return Err(ProjectError::new(422, "write_failed", &error.to_string()));
    }
    Ok(serde_json::json!({ "path": base, "bytes": bytes.len() }))
}

/// The project's git status: the branch and the changed paths.
pub async fn git_status(root: &Path) -> Result<serde_json::Value, ProjectError> {
    let branch = git(root, &["rev-parse", "--abbrev-ref", "HEAD"])
        .await
        .map(|out| String::from_utf8_lossy(&out).trim().to_string());
    let Some(branch) = branch.filter(|b| !b.is_empty()) else {
        return Err(ProjectError::new(
            400,
            "not_git",
            "That project is not a git checkout",
        ));
    };
    let porcelain = git(root, &["status", "--porcelain=v1", "-z"])
        .await
        .unwrap_or_default();
    let text = String::from_utf8_lossy(&porcelain);
    let mut files = Vec::new();
    let mut parts = text.split('\0').filter(|p| !p.is_empty());
    while let Some(entry) = parts.next() {
        let status = entry.get(..2).unwrap_or("??").trim().to_string();
        let path = entry.get(3..).unwrap_or("").to_string();
        if path.is_empty() {
            // A rename's source follows as its own record.
            let _ = parts.next();
            continue;
        }
        files.push(serde_json::json!({ "path": path, "status": status }));
    }
    let ahead = git(root, &["rev-list", "--count", "@{upstream}..HEAD"])
        .await
        .map(|out| {
            String::from_utf8_lossy(&out)
                .trim()
                .parse::<u32>()
                .unwrap_or(0)
        });
    Ok(serde_json::json!({
        "status": {
            "branch": branch,
            "files": files,
            "ahead": ahead,
            "dirty": !files.is_empty(),
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_cannot_leave_the_project() {
        assert_eq!(relative_path("README.md").unwrap(), "README.md");
        assert_eq!(relative_path("src/app.ts").unwrap(), "src/app.ts");
        assert!(relative_path("../etc/passwd").is_err());
        assert!(relative_path("/etc/passwd").is_err());
        assert!(relative_path("").is_err());
        assert!(relative_path("a\0b").is_err());
    }

    #[test]
    fn an_upload_name_is_a_base_name_only() {
        // The route's own check happens in upload; this is the rule it applies.
        assert_eq!(
            Path::new("../../etc/passwd")
                .file_name()
                .unwrap()
                .to_string_lossy(),
            "passwd"
        );
    }
}
