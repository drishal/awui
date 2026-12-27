//! A project's files, one file's text, a search, and one new upload: bounded,
//! realpath-confined, and read through `git` where the project is a checkout
//! (`src/server/project-files.ts`, `file-view.ts`, `project-search.ts`,
//! `project-upload.ts`).
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, UNIX_EPOCH};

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

/// The TypeScript picker's short cache: repeated views and lookups share a scan.
const INDEX_TTL: Duration = Duration::from_secs(15);
/// A new untracked file must appear without waiting for the full listing TTL.
const MISS_TTL: Duration = Duration::from_millis(250);
const MAX_INDEX_ROOTS: usize = 64;
const MAX_MISSES_PER_ROOT: usize = 256;

/// A cached listing carries its identity. A replaced directory at the same path
/// cannot share entries with the older project, even when its path is the same.
type RootIdentity = crate::platform::FileIdentity;

type ControlStamp = ((bool, u64, u128), (bool, u64, u128));

struct IndexEntry {
    at: Instant,
    files: Arc<Vec<String>>,
    file_set: Arc<HashSet<String>>,
    misses: HashMap<String, Instant>,
    stamp: ControlStamp,
}

struct ProjectIndex {
    root: PathBuf,
    /// The load lock orders publication before this snapshot lock is acquired.
    entry: tokio::sync::Mutex<Option<IndexEntry>>,
    /// One blocking scan at a time per workspace; cancellation drops the guard.
    load: tokio::sync::Mutex<()>,
}

fn fresh_index(root: PathBuf) -> ProjectIndex {
    ProjectIndex { root, entry: tokio::sync::Mutex::new(None), load: tokio::sync::Mutex::new(()) }
}

async fn real_workspace(root: &Path) -> Result<(PathBuf, RootIdentity), ProjectError> {
    let root = root.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let real = dunce::canonicalize(&root)
            .map_err(|_| ProjectError::new(404, "missing_project", "That project folder is gone"))?;
        let meta = std::fs::metadata(&real)
            .map_err(|_| ProjectError::new(404, "missing_project", "That project folder is gone"))?;
        if !meta.is_dir() {
            return Err(ProjectError::new(400, "not_directory", "That path is not a folder"));
        }
        let identity = RootIdentity::of_path(&real)
            .map_err(|_| ProjectError::new(404, "missing_project", "That project folder is gone"))?;
        Ok((real, identity))
    })
    .await
    .unwrap_or_else(|_| Err(ProjectError::new(422, "read_failed", "That project folder could not be read")))
}

fn indexes() -> &'static Mutex<HashMap<String, (PathBuf, RootIdentity, Arc<ProjectIndex>)>> {
    static INDEXES: OnceLock<Mutex<HashMap<String, (PathBuf, RootIdentity, Arc<ProjectIndex>)>>> = OnceLock::new();
    INDEXES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn index_for(root: &Path, identity: RootIdentity) -> Arc<ProjectIndex> {
    let key = crate::workspaces::workspace_id(root);
    let mut entries = indexes().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if entries.len() >= MAX_INDEX_ROOTS && !entries.contains_key(&key) {
        if let Some(oldest) = entries.keys().next().cloned() {
            entries.remove(&oldest);
        }
    }
    if entries.get(&key).is_some_and(|(_, old, _)| old != &identity) {
        entries.remove(&key);
    }
    entries
        .entry(key)
        .or_insert_with(|| {
            (root.to_path_buf(), identity, Arc::new(fresh_index(root.to_path_buf())))
        })
        .2
        .clone()
}
async fn scan(root: &Path) -> Result<Vec<String>, ProjectError> {
    let root = root.to_path_buf();
    tokio::task::spawn_blocking(move || {
        if let Some(output) = git_blocking(
            &root,
            &["ls-files", "-z", "--cached", "--others", "--exclude-standard"],
        ) {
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
        let mut stack = vec![(root.clone(), 0usize)];
        while let Some((dir, depth)) = stack.pop() {
            if depth > WALK_DEPTH || out.len() >= MAX_FILES {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for entry in entries.flatten() {
                if out.len() >= MAX_FILES {
                    return Ok(out);
                }
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with('.') || SKIP.contains(&name.as_str()) {
                    continue;
                }
                let path = entry.path();
                // A link is not followed: it could list what is outside the project.
                let Ok(kind) = entry.file_type() else { continue };
                if kind.is_dir() {
                    stack.push((path, depth + 1));
                } else if kind.is_file()
                    && let Ok(relative) = path.strip_prefix(&root)
                {
                    let relative = relative.to_string_lossy();
                    // One spelling everywhere: git lists with forward slashes on Windows too.
                    out.push(if cfg!(windows) { relative.replace('\\', "/") } else { relative.into_owned() });
                }
            }
        }
        out.sort();
        Ok(out)
    })
    .await
    .unwrap_or_else(|_| Ok(Vec::new()))
}

fn file_stamp(root: &Path, relative: &str) -> (bool, u64, u128) {
    match std::fs::metadata(root.join(relative)) {
        Ok(meta) => {
            let mtime = meta.modified().ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok()).map(|age| age.as_nanos()).unwrap_or(0);
            (true, meta.len(), mtime)
        }
        Err(_) => (false, 0, 0),
    }
}


/// A linked worktree's git directory is recorded in `.git`, rather than in a
/// directory under the project. Watching only the literal root misses its HEAD.
fn head_index_stamp(root: &Path) -> ControlStamp {
    let directory = std::fs::read_to_string(root.join(".git")).ok().and_then(|link| {
        let relative = link.trim().strip_prefix("gitdir: ")?;
        let path = Path::new(relative);
        Some(if path.is_absolute() { path.to_path_buf() } else { root.join(path) })
    }).unwrap_or_else(|| root.join(".git"));
    (file_stamp(&directory, "HEAD"), file_stamp(&directory, "index"))
}
async fn control_stamp(root: &Path) -> ControlStamp {
    let root = root.to_path_buf();
    tokio::task::spawn_blocking(move || head_index_stamp(&root)).await.unwrap_or_else(|error| panic!("index metadata worker stopped: {error}"))
}

async fn index_files(shared: &ProjectIndex, force: bool) -> Result<Arc<Vec<String>>, ProjectError> {
    if let Some(files) = cached_files(shared, force).await {
        return Ok(files);
    }
    let _serial = shared.load.lock().await;
    if let Some(files) = cached_files(shared, force).await {
        return Ok(files);
    }
    index_files_with(shared, force, || async { scan(&shared.root).await }).await
}

async fn index_files_with<F, Fut>(shared: &ProjectIndex, force: bool, load: F) -> Result<Arc<Vec<String>>, ProjectError>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<Vec<String>, ProjectError>>,
{
    // Holding this load lock prevents a second caller from replacing the entry
    // while this caller is scanning; cancellation releases it without poison.
    if let Some(files) = cached_files(shared, force).await {
        return Ok(files);
    }
    let files = Arc::new(load().await?);
    let mut entry = shared.entry.lock().await;
    *entry = Some(IndexEntry {
        at: Instant::now(),
        file_set: Arc::new(files.iter().cloned().collect()),
        files: files.clone(),
        misses: HashMap::new(),
        stamp: control_stamp(&shared.root).await,
    });
    Ok(files)
}

async fn cached_files(shared: &ProjectIndex, force: bool) -> Option<Arc<Vec<String>>> {
    if force {
        return None;
    }
    let stamp = control_stamp(&shared.root).await;
    shared.entry.lock().await.as_ref().and_then(|entry| {
        (entry.at.elapsed() < INDEX_TTL && entry.stamp == stamp).then(|| entry.files.clone())
    })
}

async fn index_membership(index: &ProjectIndex, force: bool, rel: &str) -> bool {
    if index_files(index, force).await.is_err() { return false; }
    index.entry.lock().await.as_ref().is_some_and(|entry| entry.file_set.contains(rel))
}

async fn remembered_miss(index: &ProjectIndex, rel: &str) -> bool {
    let _serial = index.load.lock().await;
    index.entry.lock().await.as_ref().is_some_and(|entry| {
        entry.misses.get(rel).is_some_and(|missed| missed.elapsed() < MISS_TTL && missed >= &entry.at)
    })
}

async fn remember_miss(index: &ProjectIndex, rel: &str, known: bool) {
    let _serial = index.load.lock().await;
    if let Some(entry) = index.entry.lock().await.as_mut() {
        if entry.misses.len() >= MAX_MISSES_PER_ROOT && !entry.misses.contains_key(rel) {
            entry.misses.clear();
        }
        entry.misses.insert(rel.to_string(), Instant::now());
        if known {
            entry.misses.remove(rel);
        }
    }
}


/// The project's own files, relative to its top: what git tracks plus untracked
/// files it does not ignore, else a bounded walk. `awui`'s own records stay out.
pub async fn list_files(root: &Path) -> Result<Arc<Vec<String>>, ProjectError> {
    let (root, identity) = real_workspace(root).await?;
    let index = index_for(&root, identity);
    index_files(&index, false).await
}

/// Whether the project lists `rel`; a miss re-reads the listing instead of a
/// second scan, and only a recent miss is retained for a newly created file.
pub async fn known_file(root: &Path, rel: &str) -> bool {
    let Ok((root, identity)) = real_workspace(root).await else { return false };
    let index = index_for(&root, identity);
    if index_membership(&index, false, rel).await {
        return true;
    }
    if remembered_miss(&index, rel).await {
        return false;
    }
    let known = index_membership(&index, true, rel).await;
    remember_miss(&index, rel, known).await;
    known
}

/// Run git in a project with the server's hardened arguments.
fn git_blocking(root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let mut command = crate::process::command("git", &[]);
    command
        .current_dir(root)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("HOME", std::env::var("HOME").unwrap_or_default())
        // Windows programs do not start without the folder their system libraries are in.
        .envs(std::env::vars_os().filter(|(name, _)| cfg!(windows) && name.eq_ignore_ascii_case("SystemRoot")))
        .arg("--no-pager")
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "gc.auto=0",
        ])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let output = command.output().ok()?;
    if output.status.success() {
        Some(output.stdout)
    } else {
        None
    }
}

/// `git grep` keeps the existing search behavior, off the async runtime.
async fn git(root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let root = root.to_path_buf();
    let args = args.iter().map(|arg| (*arg).to_string()).collect::<Vec<_>>();
    tokio::task::spawn_blocking(move || git_blocking(&root, &args.iter().map(String::as_str).collect::<Vec<_>>()))
        .await
        .ok()
        .flatten()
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
) -> Result<(PathBuf, std::fs::Metadata, crate::platform::FileIdentity, String), ProjectError> {
    let shown = relative_path(input)?;
    let absolute = root.join(&shown);
    let (real_root, _) = real_workspace(root).await?;
    if !known_file(&real_root, &shown).await {
        return Err(ProjectError::new(
            404,
            "not_listed",
            "Only the project's own files open here: what git tracks, or does not ignore",
        ));
    }
    tokio::task::spawn_blocking(move || {
        let real = dunce::canonicalize(&absolute)
            .map_err(|_| ProjectError::new(404, "missing_file", "That file no longer exists"))?;
        if !crate::workspaces::is_within(&real_root, &real) {
            return Err(ProjectError::new(
                403,
                "outside_project",
                "That file links out of the project",
            ));
        }
        let meta = std::fs::metadata(&real)
            .map_err(|_| ProjectError::new(404, "missing_file", "That file no longer exists"))?;
        if !meta.is_file() {
            return Err(ProjectError::new(400, "not_file", "That is not a file"));
        }
        let identity = crate::platform::FileIdentity::of_path(&real)
            .map_err(|_| ProjectError::new(404, "missing_file", "That file no longer exists"))?;
        Ok((real, meta, identity, shown))
    })
    .await
    .unwrap_or_else(|_| Err(ProjectError::new(422, "read_failed", "That file could not be checked")))
}

/// Open the checked file and only that file: a link or a swap after the check is
/// refused by its device and inode.
fn open_checked(
    real: &Path,
    checked: crate::platform::FileIdentity,
) -> Result<std::fs::File, ProjectError> {
    let changed = || {
        ProjectError::new(
            409,
            "file_changed",
            "That file changed while it was opened; try again",
        )
    };
    let file = crate::platform::open_no_follow(real).map_err(|_| changed())?;
    let now = crate::platform::FileIdentity::of_file(&file).map_err(|_| changed())?;
    if now != checked {
        return Err(changed());
    }
    Ok(file)
}

/// One project file as the viewer draws it: its text (null for a binary file),
/// the first 512 KB, cut at a line, and its size on disk.
pub async fn view_file(root: &Path, input: &str) -> Result<serde_json::Value, ProjectError> {
    let (real, meta, identity, shown) = listed(root, input).await?;
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, ProjectError> {
        use std::io::Read;
        let mut file = open_checked(&real, identity)?;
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
    })
    .await
    .unwrap_or_else(|_| Err(ProjectError::new(422, "read_failed", "That file could not be read")))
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
    let (real, meta, identity, _shown) = listed(root, input).await?;
    if meta.len() > MEDIA_BYTES {
        return Err(ProjectError::new(413, "too_large", "That image is larger than 20 MB"));
    }
    tokio::task::spawn_blocking(move || {
        use std::io::Read;
        let mut file = open_checked(&real, identity)?;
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
    })
    .await
    .unwrap_or_else(|_| Err(ProjectError::new(422, "read_failed", "That file could not be read")))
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
    for file in list_files(root).await?.iter() {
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
    let real = crate::platform::real_path_async(root)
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

    struct Temporary(PathBuf);

    impl Temporary {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!("awui-project-{name}-{}-{}", std::process::id(), rand::random::<u64>()));
            std::fs::create_dir_all(&root).unwrap();
            Self(root)
        }

        fn path(&self, name: &str) -> PathBuf { self.0.join(name) }
    }

    impl Drop for Temporary {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    fn test_git(root: &Path, args: &[&str]) {
        let out = std::process::Command::new("git").current_dir(root).args(["-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null", "-c", "gc.auto=0"]).args(args).env("GIT_TERMINAL_PROMPT", "0").output().unwrap();
        assert!(out.status.success(), "git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_misses_share_one_scan() {
        let temporary = Temporary::new("single-flight");
        let index = std::sync::Arc::new(fresh_index(temporary.path("repo")));
        std::fs::create_dir(&index.root).unwrap();
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = tokio::sync::oneshot::channel();
        let loading_index = index.clone();
        let calls_in_scan = calls.clone();
        let loader = tokio::spawn(async move {
            let _serial = loading_index.load.lock().await;
            index_files_with(&loading_index, false, || async move {
                calls_in_scan.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                started_tx.send(()).unwrap();
                release_rx.await.unwrap();
                Ok(vec!["tracked.txt".to_string()])
            }).await.unwrap()
        });
        started_rx.await.unwrap();
        let waiting = (0..20).map(|_| {
            let index = index.clone();
            tokio::spawn(async move { index_files(&index, false).await.unwrap() })
        }).collect::<Vec<_>>();
        release_tx.send(()).unwrap();
        assert_eq!(&*loader.await.unwrap(), &["tracked.txt"]);
        for result in waiting {
            assert_eq!(&*result.await.unwrap(), &["tracked.txt"]);
        }
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_symlink_swapped_after_the_index_read_is_still_confined() {
        use std::os::unix::fs::symlink;
        let temporary = Temporary::new("symlink-swap");
        let root = temporary.path("repo");
        std::fs::create_dir(&root).unwrap();
        test_git(&root, &["init", "-q"]);
        std::fs::write(root.join("inside.txt"), "inside\n").unwrap();
        std::fs::write(temporary.path("secret.txt"), "outside\n").unwrap();
        symlink("inside.txt", root.join("tracked.txt")).unwrap();
        test_git(&root, &["add", "inside.txt", "tracked.txt"]);
        assert_eq!(view_file(&root, "tracked.txt").await.unwrap()["text"], "inside\n");
        std::fs::remove_file(root.join("tracked.txt")).unwrap();
        symlink(temporary.path("secret.txt"), root.join("tracked.txt")).unwrap();
        let error = view_file(&root, "tracked.txt").await.unwrap_err();
        assert_eq!(error.status, 403);
        assert_eq!(error.code, "outside_project");
    }

    #[tokio::test]
    async fn an_existing_file_makes_a_miss_visible_without_rescanning_a_hit() {
        let temporary = Temporary::new("miss");
        let root = temporary.path("repo");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("a.txt"), "a\n").unwrap();
        assert!(!known_file(&root, "missing.txt").await);
        assert!(!known_file(&root, "missing.txt").await);
        std::fs::write(root.join("created.txt"), "new\n").unwrap();
        assert!(known_file(&root, "created.txt").await);
        assert_eq!(view_file(&root, "created.txt").await.unwrap()["text"], "new\n");
    }

    #[tokio::test]
    async fn a_git_index_change_invalidates_the_listing() {
        let temporary = Temporary::new("index-change");
        let root = temporary.path("repo");
        std::fs::create_dir(&root).unwrap();
        test_git(&root, &["init", "-q"]);
        assert_eq!(list_files(&root).await.unwrap().len(), 0);
        std::fs::write(root.join("new.txt"), "new\n").unwrap();
        test_git(&root, &["add", "--", "new.txt"]);
        let listed = list_files(&root).await.unwrap();
        assert_eq!(&*listed, &["new.txt"]);
        assert_eq!(view_file(&root, "new.txt").await.unwrap()["text"], "new\n");
    }
}
