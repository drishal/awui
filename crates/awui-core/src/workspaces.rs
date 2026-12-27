//! Workspace selection confined to WORKSPACE_ROOTS using realpath and path
//! descendant checks, never string prefixes, so `..` and a symlink pointing outside
//! a root are both refused (`src/server/workspaces.ts`).
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::platform::expand_home;

const MAX_ENTRIES: usize = 2000;
/// Opened workspaces remembered by id; the cap only ever drops projects nobody looks at.
const MAX_OPENED: usize = 512;

/// A folder the server may work in, as every client names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceInfo {
    pub id: String,
    pub path: String,
    pub name: String,
    /// The project's direnv state rides along so the composer and the start screen can
    /// offer to allow a blocked `.envrc`; absent when there is none. Only the state is
    /// read (direnvState): evaluating the `.envrc` is a spawn's business.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direnv: Option<crate::direnv::DirenvState>,
}

/// One directory row of the folder picker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DirEntry {
    pub name: String,
    pub path: String,
    pub hidden: bool,
}

/// The folder picker's answer: the configured roots, or one folder's entries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BrowseResult {
    pub path: Option<String>,
    pub parent: Option<String>,
    pub entries: Vec<DirEntry>,
}

/// A workspace refusal with the status and code its route sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceError {
    pub status: u16,
    pub code: &'static str,
    pub message: String,
}

impl WorkspaceError {
    fn new(status: u16, code: &'static str, message: &str) -> Self {
        Self {
            status,
            code,
            message: message.to_string(),
        }
    }
}

/// Whether `target` is `root` or one of its descendants.
pub fn is_within(root: &Path, target: &Path) -> bool {
    target.strip_prefix(root).is_ok()
}

/// Every folder the server may open, and the ones it remembers.
#[derive(Debug)]
pub struct Workspaces {
    roots: Vec<PathBuf>,
    home: PathBuf,
    opened: Mutex<Vec<WorkspaceInfo>>,
}

/// A project as every client names it, with its `.envrc` state in the same answer.
async fn with_direnv(info: WorkspaceInfo) -> WorkspaceInfo {
    let path = info.path.clone();
    let state = tokio::task::spawn_blocking(move || crate::direnv::state_of(Path::new(&path))).await.unwrap_or_else(|_| crate::direnv::DirenvState::none());
    WorkspaceInfo { direnv: (!state.is_empty()).then_some(state), ..info }
}

impl Workspaces {
    /// Realpath each configured root and keep the ones that are folders.
    pub async fn create(roots: &[PathBuf], home: PathBuf) -> (Self, Vec<String>) {
        let mut real_roots = Vec::new();
        let mut warnings = Vec::new();
        for root in roots {
            match crate::platform::real_path_async(root).await {
                Ok(real) => match tokio::fs::metadata(&real).await {
                    Ok(meta) if meta.is_dir() => {
                        if !real_roots.contains(&real) {
                            real_roots.push(real);
                        }
                    }
                    Ok(_) => warnings.push(format!(
                        "Ignoring workspace root {}: not a directory",
                        root.display()
                    )),
                    Err(error) => warnings.push(format!(
                        "Ignoring workspace root {}: {error}",
                        root.display()
                    )),
                },
                Err(error) => warnings.push(format!(
                    "Ignoring workspace root {}: {error}",
                    root.display()
                )),
            }
        }
        (
            Self {
                roots: real_roots,
                home,
                opened: Mutex::new(Vec::new()),
            },
            warnings,
        )
    }

    pub fn root_list(&self) -> Vec<PathBuf> {
        self.roots.clone()
    }

    fn allowed(&self, real: &Path) -> bool {
        self.roots.iter().any(|root| is_within(root, real))
    }

    /// Resolve a person's input to a real folder inside a root.
    pub async fn resolve(&self, input: &str) -> Result<PathBuf, WorkspaceError> {
        if input.contains('\0') {
            return Err(WorkspaceError::new(400, "bad_path", "Invalid path"));
        }
        let trimmed = input.trim();
        let absolute = expand_home(trimmed, &self.home);
        let real = crate::platform::real_path_async(&absolute).await.map_err(|_| {
            WorkspaceError::new(404, "missing_project", "That folder does not exist")
        })?;
        if !self.allowed(&real) {
            return Err(WorkspaceError::new(
                403,
                "outside_roots",
                "That folder is outside the allowed workspace roots",
            ));
        }
        let meta = tokio::fs::metadata(&real).await.map_err(|_| {
            WorkspaceError::new(404, "missing_project", "That folder does not exist")
        })?;
        if !meta.is_dir() {
            return Err(WorkspaceError::new(
                400,
                "not_directory",
                "That path is not a folder",
            ));
        }
        Ok(real)
    }

    /// Open a folder as a project: the id is a short hash of its real path.
    pub async fn open(&self, input: &str) -> Result<WorkspaceInfo, WorkspaceError> {
        let real = self.resolve(input).await?;
        let id = workspace_id(&real);
        let name = real
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| real.to_string_lossy().to_string());
        Ok(self.remember(with_direnv(WorkspaceInfo {
            id,
            path: real.to_string_lossy().to_string(),
            name,
            direnv: None,
        }).await))
    }

    fn remember(&self, info: WorkspaceInfo) -> WorkspaceInfo {
        if let Ok(mut opened) = self.opened.lock() {
            opened.retain(|entry| entry.id != info.id);
            opened.push(info.clone());
            while opened.len() > MAX_OPENED {
                opened.remove(0);
            }
        }
        info
    }

    /// The projects opened in this process, least recently used first.
    pub fn opened(&self) -> Vec<WorkspaceInfo> {
        self.opened
            .lock()
            .map(|opened| opened.clone())
            .unwrap_or_default()
    }

    /// Look an opened project up and revalidate it: a folder replaced by a link must
    /// not escape the approved roots.
    pub async fn get(&self, id: &str) -> Result<WorkspaceInfo, WorkspaceError> {
        let info = self
            .opened()
            .into_iter()
            .find(|entry| entry.id == id)
            .ok_or_else(|| {
                WorkspaceError::new(404, "unknown_workspace", "Open the workspace again")
            })?;
        let real = self.resolve(&info.path).await?;
        if real.to_string_lossy() != info.path {
            return Err(WorkspaceError::new(
                403,
                "outside_roots",
                "The project folder changed; open its new location again",
            ));
        }
        Ok(self.remember(with_direnv(info).await))
    }

    /// One folder's entries, or the configured roots when no folder is named.
    pub async fn browse(&self, input: Option<&str>) -> Result<BrowseResult, WorkspaceError> {
        let Some(input) = input.filter(|p| !p.trim().is_empty()) else {
            return Ok(BrowseResult {
                path: None,
                parent: None,
                entries: self
                    .roots
                    .iter()
                    .map(|root| DirEntry {
                        name: root.to_string_lossy().to_string(),
                        path: root.to_string_lossy().to_string(),
                        hidden: false,
                    })
                    .collect(),
            });
        };
        let real = self.resolve(input).await?;
        let mut dir = tokio::fs::read_dir(&real).await.map_err(|error| {
            WorkspaceError::new(
                400,
                "bad_path",
                &format!("Cannot read that folder: {error}"),
            )
        })?;
        let mut entries = Vec::new();
        while let Ok(Some(entry)) = dir.next_entry().await {
            if entries.len() >= MAX_ENTRIES {
                break;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            let full = entry.path();
            let hidden = name.starts_with('.') || name == "node_modules";
            entries.push(DirEntry {
                path: full.to_string_lossy().to_string(),
                hidden,
                name,
            });
        }
        entries.sort_by_key(|entry| entry.name.to_lowercase());
        let parent = real
            .parent()
            .filter(|_| self.allowed(real.parent().unwrap_or(&real)))
            .map(|p| p.to_string_lossy().to_string());
        Ok(BrowseResult {
            path: Some(real.to_string_lossy().to_string()),
            parent,
            entries,
        })
    }
}

/// A project's id: a short, URL-safe hash of its real path.
pub fn workspace_id(real: &Path) -> String {
    use base64::Engine;
    let digest = Sha256::digest(real.to_string_lossy().as_bytes());
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest)[..22].to_string()
}

/// A path as a client sees it: absolute, with `.` and `..` resolved lexically.
pub fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_descendant_is_inside_its_root() {
        assert!(is_within(Path::new("/a/b"), Path::new("/a/b")));
        assert!(is_within(Path::new("/a/b"), Path::new("/a/b/c")));
        assert!(!is_within(Path::new("/a/b"), Path::new("/a/bc")));
        assert!(!is_within(Path::new("/a/b"), Path::new("/a")));
    }
}
