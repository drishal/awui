//! direnv support for a project's agents (`src/server/direnv.ts`): a project's `.envrc`
//! applies to the children awui spawns in it, as it would in a terminal. POSIX-only
//! (direnv itself is); when direnv is absent every call is a no-op.
//!
//! The state probe is `direnv status --json`: it reads the allow files and never
//! evaluates the `.envrc`, where `direnv export` runs it (a devenv one takes a second or
//! more). `allowed` is 0 allowed, 1 not allowed yet, 2 denied; the latter two block an
//! export. The answer is cached briefly per directory, keyed on the `.envrc` and the
//! files it is built from, so an edit (and its re-allow) lands on the next look.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// `direnv status` never evaluates the `.envrc` (about 2 ms), so its answer can be kept
/// a good while.
const STATE_CACHE_MS: i64 = 30_000;
/// The status probe's own bound: a hung direnv must not hold the request.
const STATUS_TIMEOUT_MS: u64 = 5_000;
/// `direnv allow` writes the user's consent; it never evaluates either.
const ALLOW_TIMEOUT_MS: u64 = 10_000;
/// Files beside an `.envrc` that its environment is evaluated from (devenv and flake
/// projects).
const RC_INPUTS: [&str; 7] = ["devenv.nix", "devenv.yaml", "devenv.lock", "flake.nix", "flake.lock", "shell.nix", ".env"];

/// The project's direnv state, as `direnv status --json` reports it (the composer's
/// direnv row).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirenvState {
    /// A `.envrc` in the tree that direnv refuses to run until allowed.
    pub blocked: bool,
    /// The `.envrc` that matters (nearest up the tree), when one exists.
    pub rc_path: Option<String>,
    /// The `.envrc` is allowed and loads into every spawn here (direnv's own answer);
    /// None when direnv could not say (absent, or an older one without `status --json`).
    pub allowed: Option<bool>,
}

impl DirenvState {
    /// Nothing to say: no `.envrc` in the tree.
    pub fn none() -> Self {
        Self { blocked: false, rc_path: None, allowed: None }
    }

    /// Whether a state is worth sending: a project with no `.envrc` has none.
    pub fn is_empty(&self) -> bool {
        self.rc_path.is_none()
    }
}

/// The nearest `.envrc` at or above `dir`, if one exists (direnv walks the same tree
/// upward).
pub fn find_envrc(dir: &Path) -> Option<PathBuf> {
    for here in dir.ancestors() {
        let candidate = here.join(".envrc");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// stat's (mtime, size) of the `.envrc` and the files it is built from, as the change
/// stamp; a missing `.envrc` is "gone".
fn stamp_of(rc_path: &Path) -> String {
    let Ok(meta) = std::fs::metadata(rc_path) else {
        return "gone".to_string();
    };
    let mtime = meta.modified().ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis()).unwrap_or(0);
    let mut stamp = format!("{}:{mtime}:{}", rc_path.display(), meta.len());
    let Some(dir) = rc_path.parent() else {
        return stamp;
    };
    for name in RC_INPUTS {
        if let Ok(input) = std::fs::metadata(dir.join(name)) {
            let at = input.modified().ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis()).unwrap_or(0);
            stamp.push_str(&format!("|{name}:{at}:{}", input.len()));
        }
    }
    stamp
}

#[derive(Clone)]
struct Cached {
    at: i64,
    stamp: String,
    state: DirenvState,
}

fn cache() -> &'static Mutex<HashMap<String, Cached>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Cached>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The output of one bounded child: its exit success and stdout.
fn run(program: &str, args: &[&str], dir: &Path, timeout_ms: u64) -> Option<(bool, String)> {
    use std::process::Stdio;
    let mut child = crate::process::command(program, &[])
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut stdout = String::new();
                if let Some(mut pipe) = child.stdout.take() {
                    use std::io::Read;
                    let _ = pipe.read_to_string(&mut stdout);
                }
                return Some((status.success(), stdout));
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// `direnv status --json`'s shape, as far as it matters here: whether the found `.envrc`
/// is allowed (0 yes, 1 not yet, 2 denied).
fn allowed_of(stdout: &str) -> Option<bool> {
    let parsed: serde_json::Value = serde_json::from_str(stdout).ok()?;
    let allowed = parsed.get("state")?.get("foundRC")?.get("allowed")?.as_u64()?;
    Some(allowed == 0)
}

/// The project's direnv state, cached briefly per directory. Never fails: a missing or
/// older direnv leaves `allowed` unknown.
pub fn state_of(dir: &Path) -> DirenvState {
    let Some(rc_path) = find_envrc(dir) else {
        return DirenvState::none();
    };
    let key = dir.to_string_lossy().to_string();
    let stamped = stamp_of(&rc_path);
    if let Ok(held) = cache().lock()
        && let Some(hit) = held.get(&key)
        && hit.stamp == stamped
        && now_ms() - hit.at < STATE_CACHE_MS
    {
        return hit.state.clone();
    }
    let mut state = DirenvState { blocked: false, rc_path: Some(rc_path.to_string_lossy().to_string()), allowed: None };
    if let Some((true, stdout)) = run("direnv", &["status", "--json"], dir, STATUS_TIMEOUT_MS) {
        if let Some(allowed) = allowed_of(&stdout) {
            state.allowed = Some(allowed);
            state.blocked = !allowed;
        }
    }
    if let Ok(mut held) = cache().lock() {
        held.insert(key, Cached { at: now_ms(), stamp: stamped, state: state.clone() });
    }
    state
}

/// Allow the tree's `.envrc` (direnv allow), so the next spawn picks it up. True when
/// direnv took it.
pub fn allow(dir: &Path) -> bool {
    if find_envrc(dir).is_none() {
        return false;
    }
    let folder = dir.to_string_lossy().to_string();
    let ran = run("direnv", &["allow", &folder], dir, ALLOW_TIMEOUT_MS).is_some_and(|(ok, _)| ok);
    if ran {
        if let Ok(mut held) = cache().lock() {
            held.clear();
        }
    }
    ran
}

/// Test hook: forget every cached answer.
pub fn clear_cache() {
    if let Ok(mut held) = cache().lock() {
        held.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direnv_status_says_whether_the_found_rc_is_allowed() {
        // direnv 2.38's own shape, trimmed to the one field that matters.
        let blocked = r#"{"state":{"foundRC":{"allowed":1,"path":"/tmp/p/.envrc"},"loadedRC":null}}"#;
        let allowed = r#"{"state":{"foundRC":{"allowed":0}}}"#;
        assert_eq!(allowed_of(blocked), Some(false));
        assert_eq!(allowed_of(allowed), Some(true));
        assert_eq!(allowed_of(r#"{"state":{}}"#), None);
        assert_eq!(allowed_of("not json"), None);
    }

    #[test]
    fn the_envrc_is_the_nearest_one_up_the_tree() {
        let base = std::env::temp_dir().join(format!("awui-direnv-{}", std::process::id()));
        let nested = base.join("project").join("src").join("deep");
        std::fs::create_dir_all(&nested).unwrap();
        // No .envrc anywhere: no state, and nothing to allow.
        assert_eq!(find_envrc(&nested), None);
        assert!(state_of(&nested).is_empty());
        std::fs::write(base.join("project").join(".envrc"), "export A=1\n").unwrap();
        assert_eq!(find_envrc(&nested), Some(base.join("project").join(".envrc")));
        let state = state_of(&nested);
        assert_eq!(state.rc_path.as_deref(), Some(base.join("project").join(".envrc").to_string_lossy().as_ref()));
        let _ = std::fs::remove_dir_all(&base);
    }
}
