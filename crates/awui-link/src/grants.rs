//! The closed capability table and per-request path confinement.
//! Capabilities never arrive as caller-controlled strings: an owner chooses a [`Level`], and its fixed capabilities are the only ones a caller gets.
use std::{fs, path::{Component, Path, PathBuf}};

use serde::{Deserialize, Serialize};

use crate::protocol::{Capability, Level, PermissionCeiling};

pub const DEFAULT_MAX_TASKS: usize = 4;

/// A target-side grant. The live connection should also carry a `revoked` check so a stored revocation applies on its next call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Grant {
    pub level: Level,
    pub folders: Vec<PathBuf>,
    pub harnesses: Vec<String>,
    pub ceiling: Option<PermissionCeiling>,
    pub max_tasks: Option<usize>,
    pub ask_first: bool,
}

impl Default for Grant {
    fn default() -> Self {
        Self::new(Level::NotAllowed)
    }
}

impl Grant {
    /// Owner knobs have level-safe defaults: agent permission is never full access, and full-control writes ask first.
    pub fn new(level: Level) -> Self {
        Self {
            level,
            folders: Vec::new(),
            harnesses: Vec::new(),
            ceiling: Some(match level { Level::RunAgents | Level::FullControl => PermissionCeiling::AutoEdit, Level::NotAllowed | Level::SeeSessions => PermissionCeiling::ReadOnly }),
            max_tasks: match level { Level::RunAgents | Level::FullControl => Some(DEFAULT_MAX_TASKS), Level::NotAllowed | Level::SeeSessions => None },
            ask_first: level == Level::FullControl,
        }
    }

    /// The capability set is cumulative by product level and deliberately has no arbitrary execution capability.
    pub fn capabilities(&self) -> &'static [Capability] {
        match self.level {
            Level::NotAllowed => &[Capability::Discover],
            Level::SeeSessions => &[Capability::Discover, Capability::SessionsRead],
            Level::RunAgents => &[Capability::Discover, Capability::SessionsRead, Capability::SessionsWrite, Capability::TaskRun, Capability::FsRead],
            Level::FullControl => &[Capability::Discover, Capability::SessionsRead, Capability::SessionsWrite, Capability::TaskRun, Capability::FsRead, Capability::FsWrite, Capability::TermOpen],
        }
    }

    pub fn allows(&self, capability: Capability) -> bool {
        self.capabilities().contains(&capability)
    }

    /// Path resolution is component-safe, not string-prefix based. Nonexistent output paths resolve their nearest existing ancestor.
    pub fn check(&self, capability: Capability, path: Option<&Path>, workspace_roots: &[PathBuf]) -> Decision {
        if !self.allows(capability) {
            return Decision::Deny(Denial::Capability { capability, level: self.level });
        }
        let Some(path) = path else {
            return Decision::Allow;
        };
        if !matches!(capability, Capability::FsRead | Capability::FsWrite | Capability::TermOpen | Capability::SessionsWrite | Capability::TaskRun) {
            // Only a project-selecting or filesystem operation can carry a path. Other capabilities are non-path by contract.
            return Decision::Deny(Denial::InvalidPath("this operation does not accept a filesystem folder".into()));
        }
        match self.confine(path, workspace_roots) {
            Ok(resolved) if self.ask_first && matches!(capability, Capability::FsWrite | Capability::TermOpen) => Decision::Ask { path: resolved, capability },
            Ok(_) => Decision::Allow,
            Err(denial) => Decision::Deny(denial),
        }
    }

    /// Returns the canonical target, including a nonexistent suffix after an existing ancestor.
    pub fn resolve_path(&self, path: &Path, workspace_roots: &[PathBuf]) -> Result<PathBuf, Denial> {
        self.confine(path, workspace_roots)
    }

    fn confine(&self, path: &Path, workspace_roots: &[PathBuf]) -> Result<PathBuf, Denial> {
        if !path.is_absolute() || path.as_os_str().is_empty() {
            return Err(Denial::InvalidPath("folder must be an absolute path".into()));
        }
        let candidate = normalize(path);
        let resolved = canonical_with_suffix(&candidate)?;
        let mut allowed_roots = Vec::<PathBuf>::new();
        for folder in &self.folders {
            let Ok(granted) = existing_canonical(folder) else { continue };
            for root in workspace_roots {
                let Ok(root) = existing_canonical(root) else { continue };
                // Parents are permitted on either side, but only the narrower half is the actual intersection.
                // The common /grant=/,/root=/tmp/awui/ case must therefore confine to /tmp/awui, not to no root at all.
                let intersection = if is_within(&root, &granted) { granted.clone() } else if is_within(&granted, &root) { root } else { continue };
                if !allowed_roots.contains(&intersection) { allowed_roots.push(intersection); }
            }
        }
        if !allowed_roots.iter().any(|granted| is_within(granted, &resolved)) {
            return Err(Denial::OutsideFolders { path: candidate });
        }
        Ok(resolved)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Ask { path: PathBuf, capability: Capability },
    Deny(Denial),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Denial {
    Capability { capability: Capability, level: Level },
    InvalidPath(String),
    OutsideFolders { path: PathBuf },
}

impl std::fmt::Display for Denial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Capability { capability, level } => write!(f, "level {level:?} does not include {capability:?}"),
            Self::InvalidPath(reason) => write!(f, "invalid folder: {reason}"),
            Self::OutsideFolders { path } => write!(f, "{} is outside this computer's granted folders", path.display()),
        }
    }
}

impl std::error::Error for Denial {}

fn is_within(root: &Path, target: &Path) -> bool {
    target.strip_prefix(root).is_ok()
}

/// Collapse dot components before I/O so an empty or parent-full suffix cannot escape below the canonical ancestor.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => { out.pop(); }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn existing_canonical(path: &Path) -> Result<PathBuf, Denial> {
    fs::canonicalize(path).map_err(|_| Denial::InvalidPath(format!("cannot resolve {}", path.display())))
}

/// Resolve every existing prefix. This catches an intermediate symlink even when the final file does not exist.
fn canonical_with_suffix(path: &Path) -> Result<PathBuf, Denial> {
    let mut missing = Vec::new();
    let mut ancestor = path;
    loop {
        match fs::canonicalize(ancestor) {
            Ok(mut real) => {
                for component in missing.iter().rev() {
                    real.push(component);
                }
                return Ok(real);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let Some(name) = ancestor.file_name() else { return Err(Denial::InvalidPath(format!("cannot resolve {}", path.display()))); };
                missing.push(name.to_os_string());
                let Some(parent) = ancestor.parent() else { return Err(Denial::InvalidPath(format!("cannot resolve {}", path.display()))); };
                ancestor = parent;
            }
            Err(_) => return Err(Denial::InvalidPath(format!("cannot resolve {}", path.display()))),
        }
    }
}

/// Useful to a target that persists folders as strings but does not want to bypass the canonical check in `Grant`.
pub fn canonical_root(path: &Path) -> Result<PathBuf, Denial> {
    existing_canonical(path)
}
