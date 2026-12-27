//! The recent-session listing of a harness whose list comes from a child process (OpenCode, Codex and the ACP
//! agents). The last whole answer is kept in memory and on disk, so a restart can draw the sidebar before any child
//! starts. Two kinds of caller read it: the sidebar takes the kept rows at once and is told when an ask behind them
//! changed something (`provisional`); everything that decides by the list asks the harness itself (`settle`).
//! Versioned JSON, bounded rows and bytes.
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::types::SessionRow;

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

/// Save a whole listing through the state folder's atomic private write.
fn persist_listing(file: &Path, rows: &[SessionRow]) {
    let sessions = rows.iter().take(LISTING_ROWS).map(|row| SavedSession {
        native_id: row.native_id.clone(),
        title: row.title.clone(),
        cwd: row.cwd.clone(),
        updated_at: row.updated_at,
    }).collect();
    let _ = awui_core::state::write_json_sync(file, &SavedListing { version: 1, sessions });
}

/// The saved list of one launch (`user_config::launch_identity`): two accounts of one harness, or an agent whose
/// command changed, never read each other's.
pub(crate) fn listing_name(command: &str, args: &[String], env: &[(String, String)]) -> String {
    format!("sessions-{}.json", awui_core::user_config::launch_identity(command, args, env, |name| std::env::var(name).ok()))
}

/// What one ask brought back. A list whose later page failed is not whole: it never replaces or is saved over one that was.
pub(crate) struct Listed { pub rows: Vec<SessionRow>, pub whole: bool }
impl Listed {
    pub(crate) fn whole(rows: Vec<SessionRow>) -> Self { Self { rows, whole: true } }
}

#[derive(Default)]
struct Kept {
    rows: Vec<SessionRow>,
    /// When the harness was last asked by this process; None for rows only read back from disk.
    asked: Option<Instant>,
    /// The rows are a complete answer, this process's or a saved one.
    whole: bool,
    /// The saved file was looked at already.
    restored: bool,
}
impl Kept {
    fn due(&self) -> bool {
        self.asked.is_none_or(|at| at.elapsed() >= if self.rows.is_empty() { EMPTY_TTL } else { NON_EMPTY_TTL })
    }
}

#[derive(Default)]
struct Inner {
    kept: Mutex<Kept>,
    refreshing: Arc<AtomicBool>,
    file: Mutex<Option<PathBuf>>,
    changed: Mutex<Option<ListingChanged>>,
}

/// Called when an ask brought back other rows than the ones kept.
pub type ListingChanged = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone, Default)]
pub(crate) struct Listing(Arc<Inner>);
impl Listing {
    /// Where the list is saved. A rebound file is read on the next provisional answer.
    pub(crate) fn bind_file(&self, file: PathBuf) {
        if let Ok(mut slot) = self.0.file.lock() { *slot = Some(file); }
        if let Ok(mut kept) = self.0.kept.lock() { kept.restored = false; }
    }
    pub(crate) fn bind_changed(&self, hook: ListingChanged) {
        if let Ok(mut slot) = self.0.changed.lock() { *slot = Some(hook); }
    }
    fn file(&self) -> Option<PathBuf> { self.0.file.lock().ok()?.clone() }

    /// Keep what an ask that began `at` brought back, and answer with the rows to use. A failed ask, or one cut short
    /// after a whole list, keeps the rows a person can still open; its fresh stamp backs the next ask off.
    pub(crate) fn settle(&self, at: Instant, listed: Option<Listed>) -> Vec<SessionRow> {
        let (rows, changed, save) = {
            let Ok(mut kept) = self.0.kept.lock() else { return listed.map(|listed| listed.rows).unwrap_or_default() };
            // A slow ask that finishes after a later one never takes the newer rows away.
            if kept.asked.is_some_and(|asked| asked > at) { return listed.map_or_else(|| kept.rows.clone(), |listed| listed.rows); }
            kept.asked = Some(at);
            match listed {
                Some(listed) if listed.whole || !kept.whole => {
                    let changed = kept.rows != listed.rows;
                    kept.rows = listed.rows;
                    kept.whole = listed.whole;
                    (kept.rows.clone(), changed, listed.whole)
                }
                _ => (kept.rows.clone(), false, false),
            }
        };
        if save && let Some(file) = self.file() { persist_listing(&file, &rows); }
        if changed && let Some(hook) = self.0.changed.lock().ok().and_then(|hook| hook.clone()) { hook(); }
        rows
    }

    /// The rows this process was given by the harness, and whether they are due to be asked for again. None before the
    /// first answer: rows read back from disk prove nothing about the store now.
    pub(crate) fn answered(&self) -> Option<(Vec<SessionRow>, bool)> {
        let kept = self.0.kept.lock().ok()?;
        kept.asked.is_some().then(|| (kept.rows.clone(), kept.due()))
    }

    /// The kept or saved rows, at once, and whether an ask should go behind them.
    pub(crate) fn provisional(&self) -> (Vec<SessionRow>, bool) {
        let Ok(mut kept) = self.0.kept.lock() else { return (Vec::new(), false) };
        if kept.asked.is_none() && !kept.restored {
            kept.restored = true;
            if let Some(rows) = restore_listing(self.file().as_deref()) { kept.rows = rows; kept.whole = true; }
        }
        (kept.rows.clone(), kept.due())
    }

    /// One ask behind the answer already given; a second while it runs is dropped.
    pub(crate) fn refresh_behind(&self, handle: &tokio::runtime::Handle, ask: impl Future<Output = Option<Listed>> + Send + 'static) {
        let Some(guard) = RefreshGuard::acquire(&self.0.refreshing) else { return };
        let listing = self.clone();
        handle.spawn(async move {
            let guard = guard;
            let at = Instant::now();
            let listed = ask.await;
            let _ = tokio::task::spawn_blocking(move || { let _guard = guard; listing.settle(at, listed) }).await;
        });
    }

    #[cfg(test)]
    pub(crate) fn saved_file(&self) -> PathBuf { self.file().expect("a state folder is bound") }
    #[cfg(test)]
    pub(crate) fn keep(&self, rows: Vec<SessionRow>, asked: Option<Instant>) { *self.0.kept.lock().unwrap() = Kept { rows, asked, whole: true, restored: true }; }
    #[cfg(test)]
    pub(crate) fn asked(&self) -> Option<Instant> { self.0.kept.lock().unwrap().asked }
    #[cfg(test)]
    pub(crate) async fn refreshed(&self) {
        let end = Instant::now() + Duration::from_secs(20);
        while self.0.refreshing.load(Ordering::SeqCst) {
            assert!(Instant::now() < end, "the ask behind the answer never finished");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

/// Resets a refresh guard even if the refresh panics, so one bad ask never blocks later ones.
struct RefreshGuard(Arc<AtomicBool>);
impl RefreshGuard {
    fn acquire(flag: &Arc<AtomicBool>) -> Option<Self> {
        if flag.swap(true, Ordering::SeqCst) { return None; }
        Some(Self(Arc::clone(flag)))
    }
}
impl Drop for RefreshGuard {
    fn drop(&mut self) { self.0.store(false, Ordering::SeqCst); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn row(id: &str) -> SessionRow { SessionRow { native_id: id.into(), title: id.into(), cwd: None, updated_at: None } }

    #[test]
    fn a_list_cut_short_never_replaces_or_is_saved_over_a_whole_one() {
        let scratch = crate::testing::Scratch::new("listing-partial");
        let file = scratch.path.join("sessions.json");
        let listing = Listing::default();
        listing.bind_file(file.clone());
        assert_eq!(listing.settle(Instant::now(), Some(Listed { rows: vec![row("a")], whole: false })), [row("a")], "better than nothing, before any whole list");
        assert!(!file.exists(), "a partial list is not saved");
        listing.settle(Instant::now(), Some(Listed::whole(vec![row("a"), row("b")])));
        assert_eq!(listing.settle(Instant::now(), Some(Listed { rows: vec![row("a")], whole: false })), [row("a"), row("b")]);
        assert_eq!(restore_listing(Some(&file)).unwrap(), [row("a"), row("b")]);
    }

    #[test]
    fn the_hook_hears_changed_rows_only() {
        let listing = Listing::default();
        let heard = Arc::new(AtomicUsize::new(0));
        let count = heard.clone();
        listing.bind_changed(Arc::new(move || { count.fetch_add(1, Ordering::SeqCst); }));
        listing.settle(Instant::now(), Some(Listed::whole(Vec::new())));
        listing.settle(Instant::now(), None);
        assert_eq!(heard.load(Ordering::SeqCst), 0, "nothing before and nothing after is no change");
        listing.settle(Instant::now(), Some(Listed::whole(vec![row("a")])));
        listing.settle(Instant::now(), Some(Listed::whole(vec![row("a")])));
        assert_eq!(heard.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_slow_ask_never_takes_newer_rows_away() {
        let listing = Listing::default();
        let early = Instant::now();
        listing.settle(early + Duration::from_millis(5), Some(Listed::whole(vec![row("new")])));
        listing.settle(early, Some(Listed::whole(vec![row("old")])));
        assert_eq!(listing.provisional().0, [row("new")]);
    }
}
