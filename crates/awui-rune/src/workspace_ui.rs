//! The project-folder dialog (`WorkspacePicker.tsx` + `project_path.ts`). Folder names and listings come
//! from the server's confined browser, never from a native directory walk. Recent places are a device choice,
//! while the live folder applies only after the server accepts `open_workspace`. A read sequence makes a late
//! answer harmless; the card follows the same spring and quick close as Rename, and Escape returns to Message.
use rune::{El, TextEdit, TextStyle, col, el, row, text};
use rune_kit::TextInput;
use crate::State;
use crate::theme::{self, Theme};
use crate::ui::{SmallTone, icon, icons};
use awui_client::{BrowseResult, Client, Workspace};

/// Data no server has read yet. A fixture keeps the same shape, not an invented local read.
#[derive(Clone, Debug, Default)]
pub struct FolderState {
    pub open: bool,
    pub listing: Option<BrowseResult>,
    pub recent: Vec<String>,
    pub typed: TextEdit,
    pub show_hidden: bool,
    pub loading: bool,
    pub error: Option<String>,
    pub seq: u64,
}

/// What either a worker or a fixture answers.
pub enum FolderReply {
    Listing { seq: u64, result: Result<BrowseResult, String> },
    Opened(Result<Workspace, String>),
}

/// Clear closed and error state before the root listing, and give its reply an identity.
pub fn open(s: &mut State) {
    s.folders.open = true;
    s.folders.error = None;
    s.folders.typed = TextEdit::new("");
    s.folders.typed.focused = true;
    browse(s, None);
}

/// A new read is the only one that may arrive. A parent that turns out to have none is a root listing.
pub fn browse(s: &mut State, path: Option<String>) {
    s.folders.seq = s.folders.seq.wrapping_add(1);
    let seq = s.folders.seq;
    s.folders.loading = true;
    s.folders.error = None;
    let Some(client) = s.start_client() else {
        s.folders.loading = false;
        // Offline stills name their fixture at the module's bottom, not a local filesystem scan.
        s.folders.listing = Some(fixture_browse(path.as_deref()));
        return;
    };
    let (tx, rx) = std::sync::mpsc::channel();
    s.folder_rx = Some(rx);
    std::thread::spawn(move || {
        let answer = client.browse_workspaces(path.as_deref()).map_err(|e| e.to_string());
        let _ = tx.send(FolderReply::Listing { seq, result: answer });
    });
}

/// Open a project, without listing its local contents and without starting a harness.
pub fn open_path(s: &mut State, path: String) {
    if s.folders.loading { return; }
    s.folders.loading = true;
    s.folders.error = None;
    if s.start_client().is_none() {
        let workspace = fixture_workspace(path);
        s.choose_workspace(workspace);
        return;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    s.folder_rx = Some(rx);
    std::thread::spawn(move || {
        let client = Client::new(&crate::live_base().unwrap_or_default()).map_err(|e| e.to_string());
        let answer = client.and_then(|client| client.open_workspace(&path).map_err(|e| e.to_string()));
        let _ = tx.send(FolderReply::Opened(answer));
    });
}

/// Keep the error in the dialog when a root or a typed path is refused.
pub fn receive(s: &mut State, reply: FolderReply) -> bool {
    match reply {
        FolderReply::Listing { seq, result } => {
            if seq != s.folders.seq { return false; }
            s.folders.loading = false;
            match result {
                Ok(listing) => s.folders.listing = Some(listing),
                Err(error) => s.folders.error = Some(error),
            }
        }
        FolderReply::Opened(result) => {
            // `loading` marks the open still wanted: a close clears it. The dialog need not be open, since the
            // start screen's recent-folder menu opens a project through here too.
            if !s.folders.loading { return false; }
            s.folders.loading = false;
            match result {
                Ok(workspace) => s.choose_workspace(workspace),
                Err(error) if s.folders.open => s.folders.error = Some(error),
                Err(error) => s.start.error = Some(error),
            }
        }
    }
    true
}

pub fn close(s: &mut State) {
    s.folders.open = false;
    s.folders.seq = s.folders.seq.wrapping_add(1);
    s.folders.loading = false;
    s.folder_rx = None;
    s.draft.focused = true;
}

/// The one folder in both lists: name, the place it sits under (mono), full path in the accessible label.
fn folder_row(t: &Theme, key: String, name: String, under: Option<String>, path: String, on_press: impl Fn(&mut State) + 'static) -> El {
    let mut row = col()
        .key(key)
        .role("button")
        .label(format!("{name}, {path}"))
        .focusable(true)
        .w_full()
        .min_h(if under.is_some() { 50.0 } else { 38.0 })
        .px(10.0)
        .py(6.0)
        .gap(1.0)
        .radius(8.0)
        .justify_center()
        .hover(t.hover())
        .on_press(on_press)
        .child(row().gap(8.0).center_y().child(icon("folder", icons::FOLDER, 14.0, t.muted)).child(text(name).font(theme::small()).color(t.text).truncate()));
    if let Some(under) = under {
        row = row.child(text(awui_view::project_path::short_path(&under, &s_home(), 64.0)).font(TextStyle::new(11.5, 400.0).lh(16.0).mono()).color(t.muted).pl(22.0).truncate());
    }
    row
}

fn s_home() -> String { std::env::var("HOME").unwrap_or_default() }

pub(crate) fn folder_name(path: &str) -> String { path.split(['/', '\\']).filter(|part| !part.is_empty()).last().unwrap_or(path).to_string() }

fn section(t: &Theme, title: &str) -> El {
    text(title.to_uppercase()).font(TextStyle::new(11.0, 600.0).lh(16.5)).color(t.muted).mt(4.0)
}

/// The web's 16x16 checkbox (`.checkbox` in controls.css) for Show hidden.
fn hidden_checkbox(s: &State) -> El {
    let t = &s.theme;
    let on = s.folders.show_hidden;
    let box_el = if on {
        el().size(16.0, 16.0).radius(5.0).fill(t.accent).border(1.0, t.accent).center().child(icon("tick", icons::CHECK, 11.0, t.accent_fg))
    } else {
        el().size(16.0, 16.0).radius(5.0).fill(t.bg).border(1.0, t.hairline_strong())
    };
    row()
        .key("workspace-hidden")
        .role("checkbox")
        .label("Show hidden folders")
        .checked(on)
        .focusable(true)
        .gap(6.0)
        .center_y()
        .radius(5.0)
        .hover(t.hover())
        .on_press(|st: &mut State| st.folders.show_hidden = !st.folders.show_hidden)
        .child(box_el)
        .child(text("Show hidden").font(theme::small()).color(t.text_2))
}

/// One quiet small action (`.btn.btn-small`): 28 px tall, bordered Neutral or filled Primary.
fn action(s: &State, key: &str, label: &str, primary: bool, on_press: impl Fn(&mut State) + 'static) -> El {
    crate::ui::small_action(&s.theme, key, label, if primary { SmallTone::Primary } else { SmallTone::Neutral }, true, None).on_press(on_press)
}

/// `min-height: 40dvh` browser list stays bounded and scrolls; the footer never leaves the screen.
fn listing(s: &State) -> El {
    let t = &s.theme;
    let mut list = col().key("workspace-list").w_full().gap(1.0).padding(4.0).border(1.0, t.hairline()).radius(10.0).max_h(280.0).scroll(rune::ScrollSpec { stick_bottom: false });
    if let Some(result) = &s.folders.listing {
        let mut count = 0;
        for entry in result.entries.iter().filter(|entry| s.folders.show_hidden || !entry.hidden) {
            count += 1;
            let path = entry.path.clone();
            let rooted = entry.name.contains(['/', '\\']);
            let name = if rooted { folder_name(&entry.name) } else { entry.name.clone() };
            list = list.child(folder_row(t, format!("folder-{}", entry.path), name, rooted.then(|| awui_view::project_path::home_path(&entry.name, &s_home())), path.clone(), move |s| browse(s, Some(path.clone()))));
        }
        if count == 0 {
            list = list.child(text("No folders here").key("workspace-empty").font(theme::small()).color(t.muted).px(10.0).py(8.0));
        }
    } else if s.folders.loading {
        list = list.child(row().key("workspace-loading").px(10.0).py(12.0).gap(8.0).child(crate::indicator::indicator(icon("loading", icons::RAYS, 14.0, t.accent), rune::LoopSpec::rotation(2.6))).child(text("Finding project folders…").font(theme::small()).color(t.muted)));
    }
    list
}

/// Picker over the entire app, in the shared web dialog shell (640 px wide, 18 px body insets).
pub fn dialog(s: &State, window: (f32, f32)) -> El {
    let t = &s.theme;
    let mut body = col().key("workspace-body").w_full().px(18.0).pb(18.0).gap(12.0);
    if let Some(error) = &s.folders.error {
        body = body.child(text(error.clone()).key("workspace-error").role("alert").font(theme::small()).color(t.danger).wrap());
    }
    // The web's "Worktrees" shortcut: a chosen project's isolated checkouts, created or reopened from here.
    if s.start.workspace.is_some() {
        body = body.child(row().key("workspace-worktrees").w_full().gap(8.0).center_y()
            .child(action(s, "workspace-worktrees-open", "Worktrees", false, |s| crate::worktree_ui::open(s)))
            .child(text("Create or reopen an isolated checkout.").font(theme::small()).color(t.muted)));
    }
    if !s.folders.recent.is_empty() {
        let mut recent = col().key("workspace-recent").w_full().gap(1.0).padding(4.0).border(1.0, t.hairline()).radius(10.0);
        for (at, path) in s.folders.recent.iter().take(8).enumerate() {
            let path = path.clone();
            let picked = path.clone();
            recent = recent.child(folder_row(t, format!("recent-{at}"), folder_name(&path), Some(awui_view::project_path::home_path(&path, &s_home())), path, move |s| open_path(s, picked.clone())));
        }
        body = body.child(col().w_full().gap(6.0).child(section(t, "Recent").key("workspace-recent-title")).child(recent));
    }
    let mut browse_sec = col().w_full().gap(6.0).child(row().key("workspace-browse-title").w_full().center_y().child(section(t, "Browse")).child(el().grow(1.0)).child(hidden_checkbox(s)));
    if let Some(result) = &s.folders.listing {
        if let Some(path) = &result.path {
            let up = result.parent.clone();
            let current_path = path.clone();
            let up_button = action(s, "workspace-up", "↑ Up", false, move |st| browse(st, up.clone()));
            let open_button = action(s, "workspace-open-current", "Open this folder", true, move |st| open_path(st, current_path.clone()));
            browse_sec = browse_sec.child(row().key("workspace-current").w_full().gap(8.0).center_y().child(up_button).child(text(awui_view::project_path::home_path(path, &s_home())).font(theme::mono()).color(t.text_2).truncate().grow(1.0).min_w(0.0)).child(open_button));
        }
    }
    browse_sec = browse_sec.child(listing(s));
    body = body.child(browse_sec);
    let input = TextInput::new(&s.folders.typed).label("Project folder path").placeholder("~/projects/app").width(None)
        .on_edit(|s: &mut State| &mut s.folders.typed).on_submit(|s: &mut State, _tx| {
            let path = s.folders.typed.text.trim().to_string();
            if !path.is_empty() { open_path(s, path); }
        // The dialog's own field kit: the web `.input`'s 34 px box and visible hairline edge.
        }).build(&crate::ui::dialog_kit(s)).key("workspace-path-input");
    let open_primary = !s.folders.typed.text.trim().is_empty();
    let open_btn = crate::ui::action(t, "workspace-open-typed", "Open", if open_primary { SmallTone::Primary } else { SmallTone::Neutral }, true, None).on_press(|s: &mut State| {
        let path = s.folders.typed.text.trim().to_string();
        if !path.is_empty() { open_path(s, path); }
    });
    body = body.child(col().w_full().gap(6.0).child(section(t, "Or type a path").key("workspace-typed-title")).child(row().key("workspace-typed-entry").w_full().gap(8.0).center_y().child(crate::ui::dialog_field(s, input).grow(1.0).min_w(0.0)).child(open_btn)));
    crate::dialog::web_shell(s, "workspace", "Choose a project folder", 640.0, window, close, body)
}

/// The stills' fictional local server has the same read-only listing shape as a confined root.
pub(crate) fn fixture_browse(path: Option<&str>) -> BrowseResult {
    let roots = [
        ("/projects".to_string(), "/projects".to_string(), false),
        ("/projects/awui".to_string(), "/projects/awui".to_string(), false),
        ("/work/clients/app".to_string(), "/work/clients/app".to_string(), false),
        (".scratch".to_string(), "/projects/.scratch".to_string(), true),
    ];

    match path {
        None => BrowseResult { path: None, parent: None, entries: roots.into_iter().map(|(name, path, hidden)| awui_client::DirEntry { name, path, hidden }).collect() },
        Some("/projects/awui") => BrowseResult { path: Some(path.unwrap().into()), parent: Some("/projects".into()), entries: vec![
            awui_client::DirEntry { name: ".awui".into(), path: "/projects/awui/.awui".into(), hidden: true },
            awui_client::DirEntry { name: "crates".into(), path: "/projects/awui/crates".into(), hidden: false },
            awui_client::DirEntry { name: "src".into(), path: "/projects/awui/src".into(), hidden: false },
        ] },
        Some(other) => BrowseResult { path: Some(other.into()), parent: Some("/projects".into()), entries: vec![] },
    }
}

fn fixture_workspace(path: String) -> Workspace {
    Workspace { id: "fixture-project".into(), name: folder_name(&path), path, direnv: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_hides_dot_folders_and_names_roots_as_people_read_them() {
        let roots = fixture_browse(None);
        assert!(roots.entries.iter().any(|entry| entry.hidden));
        assert!(!roots.entries.iter().any(|entry| entry.name.is_empty()));
        assert_eq!(folder_name("~/projects/awui"), "awui");
        assert_eq!(folder_name("/"), "/");
    }

    #[test]
    fn late_folder_answers_cannot_replace_a_newer_listing() {
        let mut s = State::new();
        s.folders.seq = 9;
        assert!(!receive(&mut s, FolderReply::Listing { seq: 8, result: Ok(fixture_browse(None)) }));
        assert!(!s.folders.loading);
    }
    #[test]
    fn a_close_discards_a_late_opened_workspace_and_the_pending_read() {
        let mut s = State::new();
        s.folders.open = true;
        s.folders.loading = true;
        close(&mut s);
        assert!(!receive(&mut s, FolderReply::Opened(Ok(fixture_workspace("/projects/awui".into())))));
        assert!(s.start.workspace.is_none());
        assert!(!s.folders.loading);
    }

    #[test]
    fn a_recent_folder_picked_from_the_menu_opens_without_the_dialog() {
        let mut s = State::new();
        s.start.menu = Some("folder".into());
        s.folders.loading = true;
        assert!(!s.folders.open);
        assert!(receive(&mut s, FolderReply::Opened(Ok(fixture_workspace("/projects/awui".into())))));
        assert_eq!(s.start.workspace.as_ref().map(|w| w.path.as_str()), Some("/projects/awui"));
        assert!(s.start.menu.is_none());
        assert!(!s.folders.loading);
    }

    #[test]
    fn workspace_picker_uses_web_shell_uppercase_heads_and_checkbox() {
        let mut s = State::new();
        crate::start_ui::scene(&mut s);
        open(&mut s);
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        for _ in 0..4 { rt.frame(1.0 / 60.0); }
        let room = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("workspace-room")).expect("room");
        assert!((room.rect[2] - 640.0).abs() <= 1.0, "workspace dialog width {}", room.rect[2]);
        assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("RECENT")));
        assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("BROWSE")));
        assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("OR TYPE A PATH")));
        let hidden = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("workspace-hidden")).expect("show hidden");
        assert_eq!(hidden.role, "checkbox");
        let open_btn = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("workspace-open-typed")).expect("open button");
        assert!((open_btn.rect[3] - 34.0).abs() <= 1.0);
    }

    #[test]
    fn a_typed_path_opens_the_project_and_retains_its_draft_and_recents() {
        let mut s = State::new();
        s.folders.open = true;
        s.draft = TextEdit::new("Keep this draft");
        open_path(&mut s, "/work/clients/app".into());
        let workspace = s.start.workspace.as_ref().expect("fixture path accepted");
        assert_eq!(workspace.name, "app");
        assert_eq!(workspace.path, "/work/clients/app");
        assert_eq!(s.draft.text, "Keep this draft");
        assert!(!s.folders.open);
        assert_eq!(s.folders.recent.first().map(String::as_str), Some("/work/clients/app"));
    }

}
