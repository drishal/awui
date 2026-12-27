//! Persisted recent-session listings for harnesses whose list comes from a child process
//! (OpenCode and Codex): the last successful answer is kept on disk so a restart can serve
//! the sidebar before any child starts. Versioned JSON, bounded rows and bytes.
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crate::types::SessionRow;

pub(crate) const LISTING_FILE: &str = "sessions.json";
/// The sidebar lists 200 per harness and the usage report 1000; a cap keeps a huge or hostile cache small.
pub(crate) const LISTING_ROWS: usize = 1000;
/// A cache past this is not ours and is ignored whole, never read into memory on a request.
pub(crate) const LISTING_BYTES: u64 = 2 * 1024 * 1024;
pub(crate) const NON_EMPTY_TTL: Duration = Duration::from_secs(30);
pub(crate) const EMPTY_TTL: Duration = Duration::from_secs(120);

#[derive(serde::Serialize, serde::Deserialize)]
struct SavedListing {
    version: u32,
    sessions: Vec<SavedSession>,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavedSession {
    native_id: String,
    title: String,
    cwd: Option<String>,
    updated_at: Option<i64>,
}

/// Read one adapter's saved listing, bounded before and during the read. A missing, oversized,
/// foreign-version or malformed file is ignored whole.
pub(crate) fn restore_listing(file: Option<&Path>) -> Option<Vec<SessionRow>> {
    let file = file?;
    let handle = std::fs::File::open(file).ok()?;
    let meta = handle.metadata().ok()?;
    if !meta.is_file() || meta.len() > LISTING_BYTES { return None; }
    let mut bytes = Vec::new();
    handle.take(LISTING_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > LISTING_BYTES { return None; }
    let saved: SavedListing = serde_json::from_slice(&bytes).ok()?;
    if saved.version != 1 { return None; }
    Some(saved.sessions.into_iter().take(LISTING_ROWS).map(|row| SessionRow {
        native_id: row.native_id,
        title: row.title,
        cwd: row.cwd,
        updated_at: row.updated_at,
    }).collect())
}

/// Save the successful listing through the state folder's atomic private write.
pub(crate) async fn persist_listing(file: Option<&Path>, rows: &[SessionRow]) {
    let Some(file) = file else { return };
    let sessions = rows.iter().take(LISTING_ROWS).map(|row| SavedSession {
        native_id: row.native_id.clone(),
        title: row.title.clone(),
        cwd: row.cwd.clone(),
        updated_at: row.updated_at,
    }).collect();
    let _ = awui_core::state::write_json(file, &SavedListing { version: 1, sessions }).await;
}

/// The state folder path for one harness's listing, once bound.
pub(crate) fn listing_file(state_dir: &std::sync::Mutex<Option<PathBuf>>, harness: &str) -> Option<PathBuf> {
    state_dir.lock().ok()?.as_ref().map(|dir| dir.join(harness).join(LISTING_FILE))
}

/// Resets a refresh guard even if the refresh panics, so one bad ask never blocks later ones.
pub(crate) struct RefreshGuard(Arc<AtomicBool>);
impl RefreshGuard {
    pub(crate) fn acquire(flag: &Arc<AtomicBool>) -> Option<Self> {
        if flag.swap(true, Ordering::SeqCst) { return None; }
        Some(Self(Arc::clone(flag)))
    }
}
impl Drop for RefreshGuard {
    fn drop(&mut self) { self.0.store(false, Ordering::SeqCst); }
}
