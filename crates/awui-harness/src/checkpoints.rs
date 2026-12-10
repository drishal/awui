// One chat's file checkpoints: a snapshot taken before each prompt, tied to the user turn the chat
// then records (matched by the prompt's own words), kept per session in the state folder so a
// resumed session still has them.
//
// This is the port of `ChatCheckpoints` in `src/server/checkpoints.ts`, on top of the shadow
// repository service in `awui-core`. The rules that matter and are easy to get wrong:
//   - A snapshot is taken *before* the prompt goes to the harness, and it is held as *pending* until
//     the chat records the user turn; only then does it belong to turn N. A prompt the harness
//     never echoes must not hold its place for ever (ten minutes, eight pending at most).
//   - A command's own turn — a slash command the chat records but the harness never ran — takes no
//     checkpoint: there is no work for it to restore.
//   - A rewind forgets the checkpoints of the turns it replaced, so a later restore never puts back
//     files that belong to a conversation the session no longer has.
//   - A tree this chat may restore is one of its own checkpoints, or a "put back" point its own
//     restores produced; any other tree is refused, so a client cannot hand in a tree it chose.

/// Now, in milliseconds, as every timestamp on the wire is.
fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
use awui_core::checkpoints::Checkpoints;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;

/// Past this many turns the oldest checkpoint is forgotten.
const MAX_TURNS_KEPT: usize = 200;
/// How long a pending snapshot waits for its turn to be recorded.
const PENDING_TTL_MS: i64 = 10 * 60_000;
const MAX_PENDING: usize = 8;

/// TypeScript counts UTF-16 units, including the possible trailing unpaired low surrogate.
pub(crate) fn prompt_key_for_start(text: &str) -> String {
    let mut kept = Vec::new();
    for unit in text.trim().encode_utf16().take(80) { kept.push(unit); }
    String::from_utf16_lossy(&kept)
}

/// The prompt's own words, trimmed and cut, are the key that ties a snapshot to a turn.
fn prompt_key(text: &str) -> String {
    prompt_key_for_start(text)
}

fn is_tree(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.chars().all(|c| c.is_ascii_hexdigit())
}

#[derive(Debug, Clone)]
struct TurnCheckpoint {
    tree: String,
    text: String,
    at: i64,
}

#[derive(Debug, Clone)]
struct Pending {
    tree: String,
    text: String,
    at: i64,
}

#[derive(Default)]
struct Inner {
    repo: Option<PathBuf>,
    turns: BTreeMap<u32, TurnCheckpoint>,
    pending: Vec<Pending>,
    known: HashSet<String>,
    started: bool,
}

/// The server's checkpoint folder: shadow repositories under `dir`, per-session lists under
/// `dir/sessions`. One of these is shared by every chat, as the reference's service is.
#[derive(Debug, Clone)]
pub struct CheckpointRoot {
    dir: PathBuf,
    /// The app installs the state-backed service after this registry is constructed.
    service: std::sync::OnceLock<std::sync::Arc<Checkpoints>>,
}

impl CheckpointRoot {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into(), service: std::sync::OnceLock::new() }
    }

    /// All chats and all repositories share these per-repository snapshot queues.
    pub fn service(&self) -> std::sync::Arc<Checkpoints> {
        self.service.get_or_init(|| std::sync::Arc::new(Checkpoints::new(self.dir.clone()))).clone()
    }

    pub fn dir(&self) -> PathBuf {
        self.dir.clone()
    }

    /// Where a session's own list is kept.
    pub fn sessions_dir(&self) -> PathBuf {
        self.dir.join("sessions")
    }
}

/// One chat's checkpoints. Cheap to clone through an `Arc`; the chat owns one.
pub struct ChatCheckpoints {
    service: std::sync::Arc<Checkpoints>,
    /// Where a session's list is kept: `<state>/checkpoints/sessions`.
    sessions_dir: PathBuf,
    harness_id: String,
    native_id: std::sync::Arc<Mutex<Option<String>>>,
    workspace: PathBuf,
    inner: Mutex<Inner>,
    /// The host's genuine non-command user turns, supplied at each load and echo.
    about_texts: Mutex<Vec<String>>,
    start_lock: tokio::sync::Mutex<()>,
}

impl ChatCheckpoints {
    pub fn new(service: std::sync::Arc<Checkpoints>, sessions_dir: PathBuf, harness_id: &str, workspace: PathBuf, native_id: std::sync::Arc<Mutex<Option<String>>>) -> Self {
        Self {
            service,
            sessions_dir,
            harness_id: harness_id.to_string(),
            native_id,
            workspace,
            inner: Mutex::new(Inner::default()),
            about_texts: Mutex::new(Vec::new()),
            start_lock: tokio::sync::Mutex::new(()),
        }
    }

    fn user_texts(&self) -> Vec<String> {
        self.about_texts.lock().map(|texts| texts.clone()).unwrap_or_default()
    }

    /// The harness's session id is best-effort state, never a reason to discard a transcript.
    pub fn set_native_id(&self, native_id: &str) {
        if native_id.is_empty() { return; }
        if let Ok(mut held) = self.native_id.lock() { *held = Some(native_id.to_string()); }
        self.persist();
    }


    fn file(&self) -> Option<PathBuf> {
        let native = self.native_id.lock().ok()?.clone()?;
        let safe = |text: &str| text.chars().map(|c| if c.is_alphanumeric() || c == '_' || c == '.' || c == '-' { c } else { '_' }).collect::<String>();
        Some(self.sessions_dir.join(safe(&self.harness_id)).join(format!("{}.json", safe(&native))))
    }

    /// Empty history from the same fresh session must still start; facts are updated beforehand.
    pub fn update_turns(&self, texts: Vec<String>) { if let Ok(mut held) = self.about_texts.lock() { *held = texts; } }

    pub async fn start(&self) {
        let _once = self.start_lock.lock().await;
        if self.inner.lock().map(|inner| inner.started).unwrap_or(true) { return; }
        // A fresh chat may receive its id only after this prompt has been accepted. Loading
        // before then would permanently cache "no stored checkpoints" for the session.
        if !self.native_id.lock().map(|native| native.is_some()).unwrap_or(false) { return; }
        let repo = awui_core::checkpoints::repo_of(&self.workspace).await;
        let stored = match self.file() { Some(file) => tokio::fs::read_to_string(&file).await.ok(), None => None };
        let texts = self.user_texts();
        let Ok(mut inner) = self.inner.lock() else { return };
        if inner.started { return; }
        inner.repo = repo;
        inner.started = true;
        let Some(text) = stored else { return };
        let Ok(raw) = serde_json::from_str::<Value>(&text) else { return };
        if raw.get("repo").and_then(Value::as_str).map(str::to_string) != inner.repo.as_ref().map(|path| path.to_string_lossy().to_string()) { return; }
        let Some(turns) = raw.get("turns").and_then(Value::as_object) else { return };
        for (key, value) in turns {
            let Ok(ordinal) = key.parse::<u32>() else { continue };
            let (Some(tree), Some(text)) = (value.get("tree").and_then(Value::as_str), value.get("text").and_then(Value::as_str)) else { continue };
            if !is_tree(tree) || texts.get(ordinal as usize - 1).map(|text| prompt_key(text)).as_deref() != Some(text) { continue; }
            inner.turns.insert(ordinal, TurnCheckpoint { tree: tree.to_string(), text: text.to_string(), at: value.get("at").and_then(Value::as_i64).unwrap_or(0) });
            inner.known.insert(tree.to_string());
        }
    }

    /// Before a prompt goes to the harness: snapshot the work tree and hold it as pending.
    pub async fn before_prompt(&self, text: &str) {
        self.start().await;
        let repo = match self.inner.lock().ok().and_then(|inner| inner.repo.clone()) {
            Some(repo) => repo,
            None => return,
        };
        // A snapshot that takes too long is skipped: the prompt goes on without a checkpoint.
        let snapshot = tokio::time::timeout(std::time::Duration::from_millis(awui_core::checkpoints::SNAPSHOT_WAIT_MS), self.service.snapshot(&repo))
            .await
            .ok()
            .and_then(Result::ok);
        let Some(tree) = snapshot else { return };
        if let Ok(mut inner) = self.inner.lock() {
            inner.pending.push(Pending {
                tree,
                text: prompt_key(text),
                at: now_ms(),
            });
            let cutoff = now_ms() - PENDING_TTL_MS;
            inner.pending.retain(|p| p.at >= cutoff);
            if inner.pending.len() > MAX_PENDING {
                let drop = inner.pending.len() - MAX_PENDING;
                inner.pending.drain(..drop);
            }
        }
    }

    /// The chat recorded a user turn: the snapshot taken for that prompt belongs to it. A command's
    /// turn takes none — the harness never ran it, so there is no work to restore.
    pub fn on_user_turn(&self, text: &str, command: bool, ordinal: u32) {
        let key = prompt_key(text);
        let mut inner = match self.inner.lock() {
            Ok(inner) => inner,
            Err(_) => return,
        };
        let Some(at) = inner
            .pending
            .iter()
            .position(|p| p.text == key || key.starts_with(&p.text) || p.text.starts_with(&key))
        else {
            return;
        };
        let pending = inner.pending.remove(at);
        if command {
            return;
        }
        inner.turns.insert(
            ordinal,
            TurnCheckpoint {
                tree: pending.tree.clone(),
                text: key,
                at: pending.at,
            },
        );
        inner.known.insert(pending.tree);
        while inner.turns.len() > MAX_TURNS_KEPT {
            let Some(oldest) = inner.turns.keys().next().copied() else { break };
            inner.turns.remove(&oldest);
        }
        drop(inner);
        self.persist();
    }

    /// Turns from `turn` on were replaced (a rewind): their checkpoints no longer belong to them.
    pub fn forget_from(&self, turn: u32) {
        if let Ok(mut inner) = self.inner.lock() {
            let dropped: Vec<u32> = inner.turns.range(turn..).map(|(n, _)| *n).collect();
            for n in dropped {
                inner.turns.remove(&n);
            }
        }
        self.persist();
    }

    /// The timeline's points, oldest first: the turn, when its snapshot was taken, and its prompt.
    pub fn points(&self) -> Value {
        let inner = match self.inner.lock() {
            Ok(inner) => inner,
            Err(_) => return json!([]),
        };
        Value::Array(
            inner
                .turns
                .iter()
                .map(|(turn, cp)| json!({ "turn": turn, "at": cp.at, "prompt": cp.text }))
                .collect(),
        )
    }

    /// The trees this chat may restore: its own checkpoints' trees.
    fn known(&self) -> bool {
        self.inner.lock().map(|inner| inner.repo.is_some() && !inner.turns.is_empty()).unwrap_or(false)
    }

    fn repo(&self) -> Option<PathBuf> {
        self.inner.lock().ok().and_then(|inner| inner.repo.clone())
    }

    fn tree_of(&self, turn: u32) -> Option<String> {
        self.inner.lock().ok()?.turns.get(&turn).map(|cp| cp.tree.clone())
    }

    /// What restoring `turn` over the files as they are now would do, file by file.
    pub async fn preview(&self, turn: u32) -> Result<Value, awui_core::project::ProjectError> {
        let (Some(repo), Some(tree)) = (self.repo(), self.tree_of(turn)) else {
            return Err(awui_core::project::ProjectError::new(422, "checkpoint_failed", "This turn has no checkpoint"));
        };
        let (now, files) = self.service.preview(&repo, &tree).await?;
        Ok(json!({ "now": now, "files": files }))
    }

    /// Put `paths` back as they were before `turn` (or at `tree`, a point this chat produced).
    pub async fn restore(&self, turn: Option<u32>, paths: &[String], tree: Option<&str>) -> Result<Value, awui_core::project::ProjectError> {
        let repo = self
            .repo()
            .ok_or_else(|| awui_core::project::ProjectError::new(404, "no_checkpoints", "This chat keeps no file checkpoints"))?;
        let target = match turn {
            Some(turn) => self
                .tree_of(turn)
                .ok_or_else(|| awui_core::project::ProjectError::new(422, "checkpoint_failed", "This turn has no checkpoint"))?,
            None => {
                let tree = tree.unwrap_or_default();
                let known = self.inner.lock().map(|inner| inner.known.contains(tree)).unwrap_or(false);
                if !known {
                    return Err(awui_core::project::ProjectError::new(422, "checkpoint_failed", "Not a checkpoint of this chat"));
                }
                tree.to_string()
            }
        };
        let result = self.service.restore(&repo, &target, paths).await?;
        // The tree from just before is now a point this chat may put back.
        if let (Some(undo), Ok(mut inner)) = (result.get("undo").and_then(Value::as_str), self.inner.lock()) {
            inner.known.insert(undo.to_string());
        }
        Ok(result)
    }

    /// What changed between two points of the timeline: a turn's checkpoint, or "now".
    pub async fn compare(&self, from: Option<u32>, to: Option<u32>) -> Result<Value, awui_core::project::ProjectError> {
        let repo = self
            .repo()
            .ok_or_else(|| awui_core::project::ProjectError::new(404, "no_checkpoints", "This chat keeps no file checkpoints"))?;
        // Both ends are resolved before either is used: a turn's tree, or the work tree as it is.
        let mut ends: Vec<String> = Vec::with_capacity(2);
        for point in [from, to] {
            match point {
                Some(turn) => ends.push(
                    self.tree_of(turn)
                        .ok_or_else(|| awui_core::project::ProjectError::new(422, "checkpoint_failed", "This turn has no checkpoint"))?,
                ),
                None => ends.push(self.service.snapshot(&repo).await?),
            }
        }
        let from_tree = ends.first().cloned().unwrap_or_default();
        let to_tree = ends.get(1).cloned().unwrap_or_default();
        self.service.compare(&repo, &from_tree, &to_tree).await
    }

    /// The files a "put back" would touch.
    pub async fn preview_tree(&self, tree: &str) -> Result<Value, awui_core::project::ProjectError> {
        let repo = self
            .repo()
            .ok_or_else(|| awui_core::project::ProjectError::new(404, "no_checkpoints", "This chat keeps no file checkpoints"))?;
        let known = self.inner.lock().map(|inner| inner.known.contains(tree)).unwrap_or(false);
        if !known {
            return Err(awui_core::project::ProjectError::new(422, "checkpoint_failed", "Not a checkpoint of this chat"));
        }
        let (now, files) = self.service.preview(&repo, tree).await?;
        Ok(json!({ "now": now, "files": files }))
    }

    /// Whether this chat keeps checkpoints at all: a project that is a repository, with turns.
    pub fn keeps(&self) -> bool {
        self.known()
    }

    /// Save the session's list. A failed write is not an error the caller sees: a checkpoint is
    /// best effort, and the next turn rewrites the whole list.
    fn persist(&self) {
        let Some(file) = self.file() else { return };
        let Ok(inner) = self.inner.lock() else { return };
        let Some(repo) = inner.repo.clone() else { return };
        if inner.turns.is_empty() {
            return;
        }
        let turns: serde_json::Map<String, Value> = inner
            .turns
            .iter()
            .map(|(turn, cp)| {
                (
                    turn.to_string(),
                    json!({ "tree": cp.tree, "text": cp.text, "at": cp.at }),
                )
            })
            .collect();
        let body = json!({ "repo": repo.to_string_lossy(), "turns": turns });
        drop(inner);
        // One small file per native session. The state helper private-writes a temporary sibling
        // then renames it atomically, so a disposing client cannot read a half list.
        if let Err(error) = awui_core::state::write_json_sync(&file, &body) { eprintln!("awui: could not save checkpoints: {error}"); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prompt(text: &str) -> String {
        prompt_key(text)
    }

    #[test]
    fn a_prompt_key_is_trimmed_and_cut_to_eighty_characters() {
        assert_eq!(prompt("  Fix the parser  "), "Fix the parser");
        let long = "x".repeat(200);
        assert_eq!(prompt(&long).chars().count(), 80);
    }

    #[test]
    fn a_tree_is_hex_of_a_known_length() {
        assert!(is_tree(&"a".repeat(40)));
        assert!(is_tree(&"b".repeat(64)));
        assert!(!is_tree(&"g".repeat(40)));
        assert!(!is_tree(&"a".repeat(39)));
    }
}
