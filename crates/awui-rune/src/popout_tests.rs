//! A chat's trip to a window of its own and back: nothing typed or open is lost on the way, whichever window ends first.
use super::*;
use crate::prefs::Prefs;
use serde_json::json;

fn tab(key: &str, session: &str) -> Tab {
    Tab { key: key.into(), chat_id: Some(format!("live-{session}")), session_id: Some(session.into()), harness_id: "pi".into(), workspace_path: "/work".into(), title: session.into(), ..Default::default() }
}

/// A state folder of this test's own, removed when it ends.
struct Home(PathBuf);
impl Home {
    fn new(name: &str) -> Home {
        let dir = std::env::temp_dir().join(format!("awui-popout-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Home(dir)
    }
    fn prefs(&self) -> Prefs { Prefs::at(self.0.join("prefs.json")) }
    fn popouts(&self) -> PathBuf { self.0.join("popouts") }
}
impl Drop for Home {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

fn open_ids(prefs: &Prefs) -> Vec<String> {
    tabs::load_tabs(prefs.value("tabs")).tabs.into_iter().map(|tab| tab.session_id.unwrap_or(tab.key)).collect()
}

/// A main window with "stay" open and "move" just handed to a pop-out.
fn window(home: &Home) -> (State, PathBuf) {
    let mut s = State::new();
    s.prefs = home.prefs();
    s.tab_lifecycle.state = TabState { tabs: vec![tab("t1", "stay")], active: 0 };
    let (dir, lock) = pack(&s.prefs, &home.popouts(), &tab("t2", "move"), "half a thought").unwrap();
    s.popouts.open.push(Window { dir: dir.clone(), _stdin: None, _lock: lock });
    (s, dir)
}

#[test]
fn a_popout_starts_with_its_one_chat_and_words() {
    let home = Home::new("pack");
    let mut prefs = home.prefs();
    prefs.keep_tabs(tabs::save_tabs(&TabState { tabs: vec![tab("t1", "stay"), tab("t2", "move")], active: 0 }), Some("stay"));
    prefs.set_tab_draft("stay", Some("not yours"));
    prefs.set_value("theme", json!("dark"));
    let (dir, _lock) = pack(&prefs, &home.popouts(), &tab("t2", "move"), "half a thought").unwrap();
    let child = Prefs::at(dir.join("prefs.json"));
    assert_eq!(open_ids(&child), ["move"]);
    assert_eq!(child.tab_draft("move").as_deref(), Some("half a thought"));
    assert_eq!(child.tab_draft("stay"), None, "another chat's words stay in the main window");
    assert_eq!(child.value("theme"), &json!("dark"));
    assert!(child.flag("sidebarCollapsed") && !prefs.flag("sidebarCollapsed"));
}

#[test]
fn a_closed_popout_gives_its_tabs_and_words_back_behind_the_shown_one() {
    let home = Home::new("back");
    let (mut s, dir) = window(&home);
    let mut child = Prefs::at(dir.join("prefs.json"));
    child.set_tab_draft("move", Some("a whole thought"));
    child.keep_tabs(tabs::save_tabs(&TabState { tabs: vec![tab("t2", "move"), tab("t9", "found there")], active: 1 }), None);
    child.flush();
    take_back(&mut s, &dir, false);
    assert_eq!(s.tab_ids, ["stay", "move", "found there"]);
    assert_eq!(s.active_tab, 0, "a window that closes does not take the screen");
    assert_eq!(s.tab_lifecycle.take_draft("move").as_deref(), Some("a whole thought"));
    assert!(!dir.exists());
}

#[test]
fn a_tab_closed_in_the_popout_stays_closed() {
    let home = Home::new("closed");
    let (mut s, dir) = window(&home);
    let mut child = Prefs::at(dir.join("prefs.json"));
    child.set_tab_draft("move", None);
    child.keep_tabs(tabs::save_tabs(&tabs::no_tabs()), None);
    child.flush();
    take_back(&mut s, &dir, false);
    assert_eq!(s.tab_ids, ["stay"]);
}

#[test]
fn return_shows_the_chat_and_keeps_words_from_both_windows() {
    let home = Home::new("return");
    let (mut s, dir) = window(&home);
    // The same chat was opened here again meanwhile, with other words.
    s.tab_lifecycle.state.tabs.push(tab("t7", "move"));
    s.prefs.set_tab_draft("move", Some("typed here"));
    let mut child = Prefs::at(dir.join("prefs.json"));
    child.set_value(SHOW, json!("t2"));
    take_back(&mut s, &dir, true);
    assert_eq!(s.tab_ids, ["stay", "move"], "one tab for one chat");
    assert_eq!(s.tab_lifecycle.take_draft("move").as_deref(), Some("typed here\n\nhalf a thought"));
    assert!(s.prefs.value(SHOW).is_null());
}

#[test]
fn settings_changed_there_come_back_unless_changed_here_too() {
    let home = Home::new("settings");
    let mut prefs = home.prefs();
    for key in ["a", "b", "gone"] { prefs.set_value(key, json!("old")); }
    prefs.set_value("stash", json!([1]));
    let (dir, _lock) = pack(&prefs, &home.popouts(), &tab("t2", "move"), "").unwrap();
    prefs.set_value("b", json!("mine"));
    prefs.set_value("stash", json!([1, 2]));
    let mut child = Prefs::at(dir.join("prefs.json"));
    child.set_value("a", json!("theirs"));
    child.set_value("b", json!("theirs"));
    child.set_value("stash", json!([3, 1]));
    child.remove("gone");
    child.remove("sidebarCollapsed");
    unpack(&mut prefs, &dir);
    assert_eq!((prefs.value("a"), prefs.value("b")), (&json!("theirs"), &json!("mine")));
    assert_eq!(prefs.value("stash"), &json!([1, 2, 3]));
    assert!(prefs.value("gone").is_null() && prefs.value("sidebarCollapsed").is_null());
}

#[test]
fn a_start_takes_back_what_a_crash_left_but_never_a_living_window() {
    let home = Home::new("adopt");
    let mut prefs = home.prefs();
    prefs.keep_tabs(tabs::save_tabs(&TabState { tabs: vec![tab("t1", "stay")], active: 0 }), Some("stay"));
    let (dead, lock) = pack(&prefs, &home.popouts(), &tab("t2", "move"), "half a thought").unwrap();
    drop(lock);
    // It went before its own file could be read again.
    std::fs::write(dead.join("prefs.json"), "{").unwrap();
    let (living, _lock) = pack(&prefs, &home.popouts(), &tab("t3", "busy"), "").unwrap();
    adopt(&mut prefs);
    assert_eq!(open_ids(&prefs), ["stay", "move"]);
    assert_eq!(prefs.saved_tab().as_deref(), Some("stay"));
    assert_eq!(prefs.tab_draft("move").as_deref(), Some("half a thought"));
    assert!(!dead.exists() && living.exists());
}

#[test]
fn a_chat_that_cannot_move_stays_and_says_why() {
    let home = Home::new("refused");
    let mut s = State::new();
    s.prefs = home.prefs();
    s.tab_lifecycle.state = TabState { tabs: vec![tab("t1", "stay")], active: 0 };
    s.sync_tab_projection();
    out(&mut s, 0);
    assert_eq!(s.tab_ids, ["stay"]);
    assert_eq!(s.toasts.toasts.len(), 1, "the reason is on screen");
    assert!(!home.popouts().exists());
}
