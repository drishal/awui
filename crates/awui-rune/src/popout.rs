//! A chat in a window of its own: a second copy of this program on the same server, holding only that tab. A second window
//! inside one process would share the frame, the per-thread viewport and the one flat `State`; two programs cannot stall or
//! overwrite each other, and the server already lets several viewers watch one chat.
//!
//! The new window keeps its choices in a folder of its own (`<state>/popouts/<id>/prefs.json`), a copy of this window's with
//! one tab and its unsent words. The window that opened it holds that folder's lock and the new window's stdin: when either
//! ends, the pop-out closes, and what it still held (its tabs, their drafts, a changed setting) comes back here. A folder
//! left by a crash has a free lock, so the next start takes its tabs back the same way.

use std::collections::BTreeSet;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use awui_view::tabs::{self, Tab, TabState};
use serde_json::Value;

use crate::State;
use crate::prefs::Prefs;
use crate::toasts::Kind;

pub(crate) const OUT: &str = "Move to its own window";
pub(crate) const BACK: &str = "Return to the main window";
/// The tab a pop-out asks the main window to show, in the pop-out's own prefs.
const SHOW: &str = "popoutReturn";
/// What belongs to one window and never crosses between the two.
const OWN: [&str; 4] = ["tabs", "activeTab", "sidebarCollapsed", SHOW];
/// The start of every key that belongs to one tab.
const PER_TAB: [&str; 3] = ["draft.", "folds.", "scroll."];
/// How long a quitting window waits for its pop-outs to save and go.
const GOING: Duration = Duration::from_secs(3);

/// Whether this process is a pop-out (`--popout`).
pub(crate) static CHILD: AtomicBool = AtomicBool::new(false);
pub(crate) fn is_child() -> bool { CHILD.load(Ordering::Relaxed) }

struct Window {
    dir: PathBuf,
    /// Held open for as long as this window lives: the pop-out reads its end as "quit".
    _stdin: Option<ChildStdin>,
    _lock: File,
}

pub(crate) struct Popouts {
    /// Rings the window from the thread that waits for a pop-out to end.
    pub(crate) waker: Option<rune::Waker>,
    open: Vec<Window>,
    ended: (Sender<PathBuf>, Receiver<PathBuf>),
    /// A pop-out's own wish to close, done by the next poll.
    pub(crate) quit: bool,
    title: String,
}

impl Default for Popouts {
    fn default() -> Popouts { Popouts { waker: None, open: Vec::new(), ended: channel(), quit: false, title: String::new() } }
}

/// What a pop-out leaves behind once its settings are merged.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Left {
    tabs: Vec<Tab>,
    /// By the key the composer saves under: the session, or a start tab's own key.
    drafts: Vec<(String, String)>,
    /// The tab it asked to be shown here.
    show: Option<Tab>,
}

fn draft_key(tab: &Tab) -> &str { tab.session_id.as_deref().or(tab.chat_id.as_deref()).unwrap_or(&tab.key) }

fn same(a: &Tab, b: &Tab) -> bool {
    a.key == b.key || (a.session_id.is_some() && a.session_id == b.session_id) || (a.room_id.is_some() && a.room_id == b.room_id)
}

/// Both windows' unsent words for one chat: neither replaces the other.
fn joined(mine: &str, theirs: &str) -> String {
    if mine.trim().is_empty() || mine.trim() == theirs.trim() { return theirs.to_string(); }
    if theirs.trim().is_empty() { return mine.to_string(); }
    format!("{}\n\n{theirs}", mine.trim_end())
}

/// Move a tab's chat into a window of its own.
pub(crate) fn out(s: &mut State, index: usize) {
    if let Err(why) = try_out(s, index) { s.toasts.push("popout", &why, Kind::Danger, s.now); }
}

/// The chat on screen, from the header's menu and the palette.
pub(crate) fn out_shown(s: &mut State) { out(s, s.active_tab); }

fn try_out(s: &mut State, index: usize) -> Result<(), String> {
    let base = s.base.clone().ok_or("A chat needs a running awui server to have its own window.")?;
    let home = s.prefs.dir().ok_or("This window keeps nothing on disk, so it cannot hand a chat to another.")?.join("popouts");
    let tab = s.tab_lifecycle.state.tabs.get(index).cloned().ok_or("That chat is no longer open.")?;
    let native = tab.session_id.clone().ok_or("Send a first message, then this chat can have its own window.")?;
    crate::tab_state::NativeOpen::of(&tab, &s.sessions.sessions)?;
    let shown = s.session.as_ref().is_some_and(|session| crate::tab_state::canonical(session) == native);
    // Leaves the composer's words, the open cards and the reading place where a closing tab leaves them.
    if shown { s.capture_tab_session(); }
    let sent = attached(s, &native).and_then(|()| {
        let draft = s.tab_lifecycle.take_draft(&native).or_else(|| s.prefs.tab_draft(&native)).unwrap_or_default();
        let (dir, lock) = pack(&s.prefs, &home, &tab, &draft).map_err(|error| format!("Could not open another window: {error}"))?;
        launch(s, &base, dir, lock)
    });
    if let Err(why) = sent {
        if shown { s.foreground_current_tab(); }
        return Err(why);
    }
    // The pop-out has the pin; `close_tab` protects a pinned tab.
    if let Some(tab) = s.tab_lifecycle.state.tabs.get_mut(index) { tab.pinned = None; }
    s.put_tab_away(index);
    // Its words went with it: one copy, in the window that has the chat.
    s.prefs.set_tab_draft(&native, None);
    Ok(())
}

/// Pictures and long pastes not yet sent live only in this window's memory.
fn attached(s: &mut State, native: &str) -> Result<(), String> {
    let (images, _, pastes) = s.attachment_drafts.restore(native);
    if images.is_empty() && pastes.is_empty() { return Ok(()); }
    Err("Send or remove the attachments first: they cannot move to another window.".into())
}

/// Make the pop-out's folder: this window's settings with the one tab, beside an untouched copy to compare with later.
fn pack(prefs: &Prefs, home: &Path, tab: &Tab, draft: &str) -> std::io::Result<(PathBuf, File)> {
    std::fs::create_dir_all(home)?;
    let mut n = crate::wall_ms() as u64;
    let dir = loop {
        let dir = home.join(format!("{}-{n}", std::process::id()));
        match std::fs::create_dir(&dir) {
            Ok(()) => break dir,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
            Err(error) => return Err(error),
        }
    };
    let made = (|| {
        let lock = File::create(dir.join("lock"))?;
        lock.lock()?;
        let key = draft_key(tab);
        let mut values = prefs.entries().clone();
        values.retain(|name, _| !PER_TAB.iter().any(|start| name.strip_prefix(start).is_some_and(|id| id != key)));
        values.insert("tabs".into(), tabs::save_tabs(&TabState { tabs: vec![tab.clone()], active: 0 }));
        values.insert("activeTab".into(), key.into());
        values.insert("sidebarCollapsed".into(), true.into());
        if draft.trim().is_empty() { values.remove(&format!("draft.{key}")); } else { values.insert(format!("draft.{key}"), draft.into()); }
        Prefs::at(dir.join("was.json")).replace(values.clone())?;
        Prefs::at(dir.join("prefs.json")).replace(values)?;
        Ok(lock)
    })();
    match made {
        Ok(lock) => Ok((dir, lock)),
        Err(error) => { let _ = std::fs::remove_dir_all(&dir); Err(error) }
    }
}

fn launch(s: &mut State, base: &str, dir: PathBuf, lock: File) -> Result<(), String> {
    // An update replaces the file while the app runs; Linux can still start this very program through its link.
    let program = std::env::current_exe().ok().filter(|path| path.exists()).unwrap_or_else(|| PathBuf::from("/proc/self/exe"));
    let mut command = Command::new(program);
    command.args(["--live", base, "--popout"]).env("AWUI_RUNE_STATE", &dir).stdin(Stdio::piped());
    if s.reduced { command.arg("--reduced-motion"); }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(format!("Could not open another window: {error}"));
        }
    };
    s.popouts.open.push(Window { dir: dir.clone(), _stdin: child.stdin.take(), _lock: lock });
    let (ended, waker) = (s.popouts.ended.0.clone(), s.popouts.waker.clone());
    std::thread::spawn(move || {
        let _ = child.wait();
        let _ = ended.send(dir);
        if let Some(wake) = waker { wake(); }
    });
    Ok(())
}

/// Read what a pop-out left and merge its settings: a value it changed is taken, unless this window changed it too.
fn unpack(prefs: &mut Prefs, dir: &Path) -> Left {
    let was = Prefs::at(dir.join("was.json"));
    let mut now = Prefs::at(dir.join("prefs.json"));
    // Never written, or unreadable: the window went before it could save, so it still holds what it was given.
    if now.entries().is_empty() { now = Prefs::at(dir.join("was.json")); }
    let state = tabs::load_tabs(now.value("tabs"));
    let mut left = Left::default();
    for tab in state.tabs {
        let key = draft_key(&tab).to_string();
        let draft = now.tab_draft(&key);
        // An empty start tab is nothing to bring back.
        if tab.session_id.is_none() && tab.room_id.is_none() && draft.is_none() { continue; }
        if now.value(SHOW).as_str() == Some(tab.key.as_str()) { left.show = Some(tab.clone()); }
        for start in ["folds.", "scroll."] {
            let name = format!("{start}{key}");
            if prefs.value(&name).is_null() && !now.value(&name).is_null() { prefs.put(&name, Some(now.value(&name).clone())); }
        }
        if let Some(draft) = draft { left.drafts.push((key, draft)); }
        left.tabs.push(tab);
    }
    let names: BTreeSet<&String> = was.entries().keys().chain(now.entries().keys()).collect();
    for name in names {
        if OWN.contains(&name.as_str()) || PER_TAB.iter().any(|start| name.starts_with(start)) { continue; }
        let (before, theirs) = (was.value(name), now.value(name));
        if before == theirs { continue; }
        let mine = prefs.value(name);
        if mine == before {
            prefs.put(name, (!theirs.is_null()).then(|| theirs.clone()));
        } else if let (Some(mine), Some(theirs)) = (mine.as_array(), theirs.as_array()) {
            // Both windows added to one list (the prompt stash): keep both additions.
            let known = before.as_array().map_or(&[][..], Vec::as_slice);
            let mut all = mine.clone();
            all.extend(theirs.iter().filter(|item| !known.contains(item) && !mine.contains(item)).cloned());
            prefs.put(name, Some(Value::Array(all)));
        }
    }
    left
}

/// Add the tabs that are not open here already, pinned ones among the pinned.
fn add(state: &mut TabState, back: &[Tab]) {
    let shown = usize::try_from(state.active).ok().and_then(|at| state.tabs.get(at)).map(|tab| tab.key.clone());
    for tab in back {
        if !state.tabs.iter().any(|open| same(open, tab)) { state.tabs.push(tab.clone()); }
    }
    state.tabs = awui_view::tab_order::keep_groups(&state.tabs);
    if let Some(at) = shown.and_then(|key| state.tabs.iter().position(|tab| tab.key == key)) { state.active = at as i64; }
}

/// A pop-out has ended: everything it still held comes back to this window.
fn take_back(s: &mut State, dir: &Path, quitting: bool) {
    let Some(at) = s.popouts.open.iter().position(|window| window.dir == dir) else { return };
    let left = unpack(&mut s.prefs, dir);
    // An unnamed start screen becomes a tab first, so its words are not taken for the returning chat's.
    if s.tab_lifecycle.state.active < 0 && left.show.is_none() && !left.tabs.is_empty() {
        let workspace = s.start.workspace.as_ref().map(|workspace| workspace.path.clone()).unwrap_or_default();
        s.tab_lifecycle.new_draft(&s.nav.harness.clone(), &workspace);
    }
    add(&mut s.tab_lifecycle.state, &left.tabs);
    s.sync_tab_projection();
    let typing = crate::composer_ui::draft_key(s);
    for (key, draft) in &left.drafts {
        if typing.as_deref() == Some(key.as_str()) {
            let mut edit = rune::TextEdit::new(&joined(&s.draft.text, draft));
            edit.focused = s.draft.focused;
            s.draft = edit;
        } else {
            s.tab_lifecycle.edit_draft(key, &mut s.prefs, |mine| joined(mine, draft));
        }
    }
    s.tab_lifecycle.save(&mut s.prefs);
    s.prefs.flush();
    // Only now is nothing left that lives in the folder alone.
    s.popouts.open.remove(at);
    let _ = std::fs::remove_dir_all(dir);
    if quitting { return; }
    if let Some(index) = left.show.and_then(|tab| s.tab_lifecycle.state.tabs.iter().position(|open| same(open, &tab))) {
        s.activate_tab(index);
        crate::desktop::bring_forward();
    }
}

/// At the start, before the tabs are restored: take back what a crash left in the pop-outs' folders.
pub(crate) fn adopt(prefs: &mut Prefs) {
    let Some(home) = prefs.dir().map(|dir| dir.join("popouts")) else { return };
    let Ok(folders) = std::fs::read_dir(home) else { return };
    for dir in folders.flatten().map(|entry| entry.path()) {
        // Taken while its window lives, whichever copy of the app opened it.
        let Ok(lock) = File::open(dir.join("lock")) else { continue };
        if lock.try_lock().is_err() { continue; }
        let left = unpack(prefs, &dir);
        let mut state = tabs::load_tabs(prefs.value("tabs"));
        add(&mut state, &left.tabs);
        if state.active < 0 && !state.tabs.is_empty() { state.active = 0; }
        let shown = usize::try_from(state.active).ok().and_then(|at| state.tabs.get(at)).map(|tab| draft_key(tab).to_string());
        prefs.keep_tabs(tabs::save_tabs(&state), shown.as_deref());
        for (key, draft) in &left.drafts {
            let both = joined(&prefs.tab_draft(key).unwrap_or_default(), draft);
            prefs.type_tab_draft(key, Some(&both));
        }
        prefs.flush();
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Every poll: pop-outs that ended, and in a pop-out its title and its wish to close.
pub(crate) fn poll(s: &mut State, tx: &mut rune::Tx) -> bool {
    let mut changed = false;
    while let Ok(dir) = s.popouts.ended.1.try_recv() {
        take_back(s, &dir, false);
        changed = true;
    }
    if is_child() {
        if s.popouts.quit { tx.quit(); }
        if let Some(title) = s.tabs.get(s.active_tab).filter(|title| **title != s.popouts.title).cloned() {
            tx.set_title(title.clone());
            s.popouts.title = title;
        }
    }
    changed
}

/// The app is quitting: close the pop-outs and keep what they held, so the next start has every tab.
pub(crate) fn finish(s: &mut State) {
    for window in &mut s.popouts.open { window._stdin = None; }
    let until = Instant::now() + GOING;
    while !s.popouts.open.is_empty() {
        // One that will not go keeps its folder: the next start takes it back.
        let Ok(dir) = s.popouts.ended.1.recv_timeout(until.saturating_duration_since(Instant::now())) else { return };
        take_back(s, &dir, true);
    }
}

/// In a pop-out: hand every tab back and close, with this one shown there.
pub(crate) fn give_back(s: &mut State) {
    if let Some(tab) = s.tab_lifecycle.state.tabs.get(s.active_tab) { s.prefs.put(SHOW, Some(tab.key.clone().into())); }
    s.popouts.quit = true;
}

/// In a pop-out: quit once the window that opened it has gone.
pub(crate) fn follow(app: rune::AppHandle<State>) {
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        app.quit();
    });
}

#[cfg(test)]
#[path = "popout_tests.rs"]
mod tests;
