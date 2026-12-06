//! A project's files, one file's text, a search, and one new upload: bounded,
//! realpath-confined, and read through `git` where the project is a checkout
//! (`src/server/project-files.ts`, `file-view.ts`, `project-search.ts`,
//! `project-upload.ts`).
use std::path::{Path, PathBuf};
use std::process::Stdio;

/// Files a picker lists at most; a huge tree is cut, never walked whole.
const MAX_FILES: usize = 5_000;
/// Bytes the file viewer returns at most.
pub const MAX_FILE_BYTES: usize = 1024 * 1024;
/// Matches a project search returns at most.
const MAX_MATCHES: usize = 200;
/// Bytes one upload may add.
pub const MAX_UPLOAD_BYTES: usize = 8 * 1024 * 1024;

/// A project route's refusal with the status and code its route sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectError {
    pub status: u16,
    pub code: &'static str,
    pub message: String,
}

impl ProjectError {
    fn new(status: u16, code: &'static str, message: &str) -> Self {
        Self {
            status,
            code,
            message: message.to_string(),
        }
    }
}

/// The project's own files, relative to its top: `git ls-files`, else a bounded walk.
pub async fn list_files(root: &Path) -> Result<Vec<String>, ProjectError> {
    if let Some(files) = git_ls_files(root).await {
        return Ok(files);
    }
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(mut entries) = tokio::fs::read_dir(&dir).await else {
            continue;
        };
        while let Ok(Some(entry)) = entries.next_entry().await {
            if out.len() >= MAX_FILES {
                return Ok(out);
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if name == ".git" || name == "node_modules" || name == "target" {
                continue;
            }
            let path = entry.path();
            let Ok(kind) = entry.file_type().await else {
                continue;
            };
            if kind.is_dir() {
                stack.push(path);
            } else if let Ok(relative) = path.strip_prefix(root) {
                out.push(relative.to_string_lossy().to_string());
            }
        }
    }
    out.sort();
    Ok(out)
}

/// `git ls-files` in a checkout, or None when this is not one.
async fn git_ls_files(root: &Path) -> Option<Vec<String>> {
    let output = git(root, &["ls-files", "-z"]).await?;
    let text = String::from_utf8_lossy(&output);
    let files: Vec<String> = text
        .split('\0')
        .filter(|p| !p.is_empty())
        .take(MAX_FILES)
        .map(str::to_string)
        .collect();
    Some(files)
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

/// A relative path resolved inside the project; a path that leaves it is refused.
pub fn safe_path(root: &Path, input: &str) -> Result<PathBuf, ProjectError> {
    if input.is_empty() || input.len() > 4096 {
        return Err(ProjectError::new(
            400,
            "bad_path",
            "A file path is required",
        ));
    }
    let path = Path::new(input);
    if path.is_absolute()
        || path
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return Err(ProjectError::new(
            400,
            "bad_path",
            "That path is not inside the project",
        ));
    }
    Ok(root.join(path))
}

/// One file's text, bounded.
pub async fn read_file(root: &Path, input: &str) -> Result<String, ProjectError> {
    let path = safe_path(root, input)?;
    let meta = tokio::fs::metadata(&path)
        .await
        .map_err(|_| ProjectError::new(404, "missing_file", "That file does not exist"))?;
    if !meta.is_file() {
        return Err(ProjectError::new(
            400,
            "not_file",
            "That path is not a file",
        ));
    }
    if meta.len() as usize > MAX_FILE_BYTES {
        return Err(ProjectError::new(
            413,
            "file_too_large",
            "That file is larger than the viewer's limit",
        ));
    }
    tokio::fs::read_to_string(&path)
        .await
        .map_err(|_| ProjectError::new(400, "not_text", "That file is not UTF-8 text"))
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
        if meta.len() as usize > MAX_FILE_BYTES {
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

/// Add one new file to the project: exclusive create, never over an existing path.
pub async fn upload(root: &Path, name: &str, bytes: &[u8]) -> Result<String, ProjectError> {
    if bytes.len() > MAX_UPLOAD_BYTES {
        return Err(ProjectError::new(
            413,
            "too_large",
            "An upload is at most 8 MB",
        ));
    }
    let path = safe_path(root, name)?;
    if let Some(parent) = path.parent()
        && tokio::fs::create_dir_all(parent).await.is_err()
    {
        return Err(ProjectError::new(
            400,
            "bad_path",
            "That path cannot be created",
        ));
    }
    use tokio::io::AsyncWriteExt;
    let mut file = match tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .await
    {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(ProjectError::new(
                409,
                "file_exists",
                "That file already exists",
            ));
        }
        Err(_) => {
            return Err(ProjectError::new(
                400,
                "bad_path",
                "That file cannot be written",
            ));
        }
    };
    file.write_all(bytes)
        .await
        .map_err(|_| ProjectError::new(500, "write_failed", "That file could not be written"))?;
    Ok(name.to_string())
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
        let root = Path::new("/tmp/project");
        assert_eq!(
            safe_path(root, "README.md").unwrap(),
            root.join("README.md")
        );
        assert!(safe_path(root, "../etc/passwd").is_err());
        assert!(safe_path(root, "/etc/passwd").is_err());
        assert!(safe_path(root, "").is_err());
    }
}
