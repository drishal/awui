//! NORMAL/INSERT state and the shell-side implementation of `awui_view::vim`'s actions.
//! The `VIM_HELP` reminder is the original atui wording; navigation uses the same counts and prefixes.
use std::path::{Path, PathBuf};
use awui_view::vim::{Jump, JumpList, VimAction, VimKey, push_jump};
use crate::app::App;
use crate::input::{Action, Focus};

pub const VIM_HELP: &str = "j/k scroll · gg/G top/bottom · {/} turns · SPC actions · : commands · i type";
/// What NORMAL adds, for the key sheet: the words and the keys.
pub const NORMAL_KEYS: &[(&str, &str)] = &[
    ("Scroll a line", "j k"), ("Half a page", "C-d C-u"), ("A page", "C-f C-b"), ("Top, bottom", "gg G"),
    ("Previous, next turn", "{ }  [ ]"), ("Type", "i a"), ("New chat and type", "o"), ("Sidebar, back", "h l"),
    ("Next, previous tab", "gt gT"), ("Fold, unfold work", "za zM zR"), ("Copy the answer", "y"), ("Model, effort, permission", "m e p"),
    ("Search sessions", "/"), ("Commands", ":"), ("Actions", "Space"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeybindStyle { #[default] Emacs, Vim }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode { Normal, Insert }

#[derive(Debug)]
pub struct Vim {
    pub style: KeybindStyle,
    pub mode: Mode,
    pub pending: String,
    pub jumps: Vec<Jump>,
    pub jump_at: i64,
}

impl Vim {
    pub fn new(style: KeybindStyle) -> Self {
        Self { style, mode: if style == KeybindStyle::Vim { Mode::Normal } else { Mode::Insert }, pending: String::new(), jumps: Vec::new(), jump_at: -1 }
    }
    pub fn normal(&self) -> bool { self.style == KeybindStyle::Vim && self.mode == Mode::Normal }
    pub fn to_normal(&mut self) { self.mode = Mode::Normal; self.pending.clear(); }
    fn mark(&mut self, at: i64) {
        let JumpList { list, at } = push_jump(&self.jumps, self.jump_at, at);
        self.jumps = list;
        self.jump_at = at;
    }
}

pub fn vim_style(name: &str) -> Option<KeybindStyle> {
    match name { "vim" => Some(KeybindStyle::Vim), "emacs" => Some(KeybindStyle::Emacs), _ => None }
}

pub fn flag(name: &str) -> Option<KeybindStyle> {
    match name {
        "--vim" | "--keybinds=vim" => Some(KeybindStyle::Vim),
        "--no-vim" | "--keybinds=emacs" => Some(KeybindStyle::Emacs),
        _ => None,
    }
}

/// Both `--keybinds emacs` and `--keybinds=emacs` select their styles, never a guessed
/// Vim default on the bare flag. Repeated explicit selections use the last one.
pub fn parse_keybinds(raw: &[String]) -> Result<Option<KeybindStyle>, String> {
    let mut style = None;
    let mut index = 0;
    while let Some(argument) = raw.get(index) {
        if argument == "--keybinds" {
            let Some(value) = raw.get(index + 1) else { return Err("--keybinds expects vim or emacs".into()) };
            let selected = vim_style(value).ok_or_else(|| format!("unsupported --keybinds value: {value}"))?;
            style = Some(selected);
            index += 2;
        } else {
            if argument.starts_with("--keybinds=") && flag(argument).is_none() { return Err(format!("unsupported style: {argument}")); }
            if let Some(selected) = flag(argument) { style = Some(selected); }
            index += 1;
        }
    }
    Ok(style)
}

pub fn process_options(raw: &[String]) -> Vec<String> {
    let mut skip_value = false;
    raw.iter().filter(|argument| {
        if skip_value { skip_value = false; return false; }
        if *argument == "--keybinds" { skip_value = true; return false; }
        flag(argument).is_none()
    }).cloned().collect()
}

#[cfg(test)]
mod startup_tests {
    use super::*;
    #[test]
    fn both_style_forms_select_explicitly_and_preserve_server_arguments() {
        let raw = vec!["--keybinds".into(),"emacs".into(),"--url".into(),"http://127.0.0.1:4790".into()];
        assert_eq!(parse_keybinds(&raw),Ok(Some(KeybindStyle::Emacs)));
        assert_eq!(process_options(&raw),vec!["--url".to_string(),"http://127.0.0.1:4790".to_string()]);
        assert!((*raw).len() == 4);
    }
}

pub fn environment(value: Option<&str>, old: Option<&str>) -> KeybindStyle {
    match value.or(old).unwrap_or("").to_lowercase().as_str() {
        "vim" | "1" => KeybindStyle::Vim,
        _ => KeybindStyle::Emacs,
    }
}

fn prefs_file(get: &dyn Fn(&str) -> Option<String>, home: &Path) -> PathBuf {
    let base = get("XDG_CONFIG_HOME").filter(|value| !value.is_empty()).map_or_else(|| home.join(".config"), PathBuf::from);
    base.join("awui").join("atui.json")
}

/// Read only the shared keybind preference; other native prefs stay untouched on a save.
pub fn saved(get: &dyn Fn(&str) -> Option<String>, home: &Path) -> Option<KeybindStyle> {
    let text = std::fs::read_to_string(prefs_file(get, home)).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    match value.get("keybinds").and_then(serde_json::Value::as_str).or_else(|| value.get("vim").and_then(serde_json::Value::as_bool).map(|on| if on { "vim" } else { "emacs" }))? {
        "vim" => Some(KeybindStyle::Vim),
        "emacs" => Some(KeybindStyle::Emacs),
        _ => None,
    }
}

/// Whether the person turned the activity mark's blinking off here.
pub fn saved_motion(get: &dyn Fn(&str) -> Option<String>, home: &Path) -> bool {
    std::fs::read_to_string(prefs_file(get, home)).ok().and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok()).and_then(|value| value.get("reducedMotion").and_then(serde_json::Value::as_bool)).unwrap_or(false)
}

/// The sidebar's last chosen list.
pub fn saved_sidebar(get: &dyn Fn(&str) -> Option<String>, home: &Path) -> Option<crate::sidebar_nav::View> {
    let value: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(prefs_file(get, home)).ok()?).ok()?;
    crate::sidebar_nav::View::parse(value.get("sidebarView")?.as_str()?)
}

/// Remember a style switch without replacing the rest of atui's preference document.
pub fn save(app: &App, get: &dyn Fn(&str) -> Option<String>, home: &Path) {
    let file = prefs_file(get, home);
    let mut value = std::fs::read_to_string(&file).ok().and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok()).unwrap_or_else(|| serde_json::json!({}));
    if !value.is_object() { value = serde_json::json!({}); }
    value["keybinds"] = serde_json::Value::String(if app.vim.style == KeybindStyle::Vim { "vim" } else { "emacs" }.into());
    value["sidebarView"] = serde_json::Value::String(app.sidebar_view.id().into());
    // NO_MOTION is this shell's wish, not a preference to write down.
    if get("NO_MOTION").is_none() { value["reducedMotion"] = serde_json::Value::Bool(app.reduced_motion); }
    let Some(parent) = file.parent() else { return };
    if std::fs::create_dir_all(parent).is_err() { return; }
    if let Some(temp) = file.file_name().map(|name| parent.join(format!("{}.{}.tmp", name.to_string_lossy(), std::process::id()))) {
        if std::fs::write(&temp, format!("{}\n", serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".into()))).is_ok() { let _ = std::fs::rename(temp, file); }
    }
}

/// Apply one NORMAL key. `true` also means an unrecognised letter was consumed, never inserted as draft text.
/// crossterm to the same key shape the shared vim parser receives.
pub fn event_key(event: &crossterm::event::KeyEvent) -> VimKey {
    use crossterm::event::{KeyCode, KeyModifiers};
    let control = event.modifiers.contains(KeyModifiers::CONTROL);
    VimKey {
        name: if control && matches!(event.code, KeyCode::Char('j')) { "j".into() } else if control && !matches!(event.code, KeyCode::Char('c')) {
            if let KeyCode::Char(character) = event.code { character.to_string() } else { "control".into() }
        } else {
            match event.code {
                KeyCode::Char(' ') => " ".into(), KeyCode::Char(character) => character.to_string(), KeyCode::Enter => "enter".into(),
                KeyCode::Esc => "escape".into(), KeyCode::Tab => "tab".into(), KeyCode::BackTab => "backtab".into(), KeyCode::Up => "up".into(),
                KeyCode::Down => "down".into(), KeyCode::Left => "left".into(), KeyCode::Right => "right".into(), KeyCode::Home => "home".into(),
                KeyCode::End => "end".into(), KeyCode::Backspace => "backspace".into(), KeyCode::Delete => "delete".into(),
                KeyCode::PageUp => "pageup".into(), KeyCode::PageDown => "pagedown".into(), _ => String::new(),
            }
        },
        sequence: match event.code { KeyCode::Char(character) => character.to_string(), KeyCode::Enter => "return".into(), KeyCode::Tab | KeyCode::BackTab => "\t".into(), KeyCode::Up => "up".into(), KeyCode::Down => "down".into(), KeyCode::Esc => "escape".into(), _ => String::new() },
        ctrl: control, shift: event.modifiers.contains(KeyModifiers::SHIFT) || event.code == KeyCode::BackTab, meta: event.modifiers.contains(KeyModifiers::ALT),
    }
}

pub fn normal_key(app: &mut App, key: &VimKey, viewport: usize) -> bool {
    let result = awui_view::vim::vim_key(key, &app.vim.pending);
    app.vim.pending = result.pending;
    let Some(action) = result.action else { return true };
    match action {
        VimAction::Scroll { lines } => scroll(app, lines),
        VimAction::Half { dir } => scroll(app, i64::from(dir) * ((app.viewport.1 as i64 / 2).max(3))),
        VimAction::Page { dir } => scroll(app, i64::from(dir) * (app.viewport.1 as i64).max(3)),
        VimAction::Top => { app.vim.mark(app.visible_scroll(app.viewport.1 as usize, app.viewport.0) as i64); app.follow = false; app.scroll = 0; }
        VimAction::Bottom => { app.vim.mark(app.visible_scroll(app.viewport.1 as usize, app.viewport.0) as i64); app.action(Action::Bottom, viewport); }
        VimAction::Turn { count } => {
            // The drawn rows say where each turn starts; counting them again would drift from the screen.
            let lines = app.transcript(app.viewport.0);
            let count_of = app.folded.as_ref().map_or(0, |folded| folded.turns.len());
            let tops = (0..count_of).filter_map(|turn| lines.iter().position(|line| line.turn_index == Some(turn))).map(|at| at as i64).collect::<Vec<_>>();
            let top = app.visible_scroll(app.viewport.1 as usize, app.viewport.0) as i64;
            if let Some(delta) = awui_view::vim::turn_offset(&tops, top, count) {
                app.vim.mark(top);
                app.follow = false;
                app.scroll = top.saturating_add(delta).max(0) as usize;
            }
        }
        VimAction::Folds { open } => {
            let steps = app.folded.as_ref().into_iter().flat_map(|folded| &folded.turns).flat_map(|turn| turn.process.iter().chain(turn.work_after.iter())).flat_map(|process| &process.steps)
                .filter_map(crate::app::opens).map(str::to_string).collect::<Vec<_>>();
            app.forget_thoughts();
            if open { app.show_all_runs(); app.open.extend(steps); app.thoughts_open = true; } else {
                app.open.retain(|id| !id.starts_with("explored:") && !steps.contains(id));
                let heads = app.process_heads();
                app.open.extend(heads.iter().map(|id| crate::app::shut(id)));
            }
            app.work_expanded = open;
        }
        VimAction::View { .. } => {
            let lines = app.transcript(app.viewport.0);
            let top = app.visible_scroll(app.viewport.1 as usize, app.viewport.0) as usize;
            let at = crate::transcript::prompt_above(&lines, top).unwrap_or(top);
            app.follow = false;
            app.scroll = at.saturating_sub(app.viewport.1 as usize / 2);
        }
        VimAction::Insert { open } => {
            if open == Some(true) {
                app.notice.clear();
                app.action(Action::New, viewport);
                if app.session.is_none() { app.vim.to_normal(); return true; }
            }
            app.vim.mode = Mode::Insert;
            app.vim.pending.clear();
            app.focus = Focus::Composer;
        }
        VimAction::Sidebar => app.focus = Focus::Sessions,
        VimAction::Leave => { app.focus = Focus::Composer; app.vim.to_normal(); }
        // Navigation actions use the same tab and palette surfaces as the shared key table.
        VimAction::Tab { to: Some(index), .. } => app.switch_tab(index),
        VimAction::Tab { step: Some(step), .. } => app.step_tab(i32::from(step)),
        VimAction::Tab { .. } => app.step_tab(1),
        VimAction::CloseTab => app.close_tab(),
        VimAction::Quit => app.quit = true,
        VimAction::Leader => { app.action(Action::Help, viewport); app.notice = VIM_HELP.into(); }
        VimAction::Palette => app.action(Action::OpenPalette, viewport),
        VimAction::History => { app.vim.to_normal(); app.focus = Focus::Sessions; app.notice = "Choose a sent prompt in the composer with ↑/↓, or open a session here.".into(); }
        VimAction::Jump { dir } => {
            let at = app.vim.jump_at + i64::from(dir);
            if let Some(jump) = app.vim.jumps.get(at.max(0) as usize).copied().filter(|_| at >= 0) {
                app.vim.jump_at = at;
                app.follow = false;
                app.scroll = jump.y.max(0) as usize;
            } else {
                app.notice = if dir < 0 { "Already where the jumps began".into() } else { "Already the newest jump".into() };
            }
        }
    }
    true
}

fn scroll(app: &mut App, lines: i64) {
    // Keep the absolute target: converting a large negative jump to the legacy i16 delta would reverse it.
    let start = if app.follow { app.visible_scroll(app.viewport.1 as usize, app.viewport.0) } else { app.scroll };
    app.follow = false;
    app.scroll = (start as i64).saturating_add(lines).max(0) as usize;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{Action, KeyState, decide};
    use awui_view::vim::VimKey;

    fn key(name: &str) -> VimKey { VimKey { name: name.into(), sequence: name.into(), ctrl: false, shift: false, meta: false } }
    fn app() -> App {
        let showcase = include_str!("../../../tests/fixtures/chats/showcase.json");
        let mut items = serde_json::from_str::<serde_json::Value>(showcase).expect("showcase")["items"].as_array().expect("showcase items").clone();
        for index in 0..4 {
            items.push(serde_json::json!({"kind":"user","id":format!("u{index}"),"text":"a prompt with enough words to wrap onto the next rows in a narrow terminal"}));
            items.push(serde_json::json!({"kind":"assistant","id":format!("a{index}"),"text":"The answer has several words and a second section of text which remains visible when this turn is open.","thinking":"","streaming":false}));
        }
        let mut app = App::recorded(serde_json::json!({"items":items,"status":"idle"}));
        app.vim = Vim::new(KeybindStyle::Vim);
        app.viewport = (42, 12, 20);
        app
    }
    #[test]
    fn keybinds_round_trip_without_replacing_other_atui_preferences() {
        let folder = std::env::temp_dir().join(format!("awui-tui-vim-prefs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("awui")).expect("test preference directory");
        std::fs::write(folder.join("awui/atui.json"), "{\"showThoughts\":true,\"icons\":\"unicode\"}").expect("existing atui preferences");
        let app = app();
        save(&app, &|name| (name == "XDG_CONFIG_HOME").then(|| folder.to_string_lossy().into_owned()), Path::new("/not-home"));
        let text = std::fs::read_to_string(folder.join("awui/atui.json")).expect("round trip file");
        assert!(text.contains("\"showThoughts\": true"));
        assert!(text.contains("\"keybinds\": \"vim\""));
        assert_eq!(saved(&|name| (name == "XDG_CONFIG_HOME").then(|| folder.to_string_lossy().into_owned()), Path::new("/not-home")), Some(KeybindStyle::Vim));
        assert_eq!(environment(Some("vim"), None), KeybindStyle::Vim);
        assert_eq!(environment(None, Some("1")), KeybindStyle::Vim);
        let _ = std::fs::remove_dir_all(folder);
    }


    #[test]
    fn colon_opens_the_shared_palette_and_paired_style_options_win() {
        let mut app = app();
        normal_key(&mut app, &key(":"), 12);
        assert!(app.palette.is_some());
        assert!(!app.show_help);
        assert_eq!(parse_keybinds(&["--keybinds=vim".into(),"--keybinds".into(),"emacs".into()]),Ok(Some(KeybindStyle::Emacs)));
        assert!(parse_keybinds(&["--keybinds".into()]).is_err());
    }

    #[test]
    fn normal_keys_never_type_into_the_draft_and_insert_is_explicit() {
        let mut app = app();
        app.action(Action::Home, 12);
        normal_key(&mut app, &key("5"), 12);
        assert!(app.transcript(42).len() > 20, "vim test needs a scrollable chat");
        assert_eq!(app.vim.pending, "5");
        normal_key(&mut app, &key("j"), 12);
        assert_eq!(app.visible_scroll(12, 42), 5);
        assert!(app.draft().text.is_empty());
        normal_key(&mut app, &key("g"), 12);
        normal_key(&mut app, &key("g"), 12);
        assert_eq!(app.visible_scroll(12, 42), 0);
        normal_key(&mut app, &key("i"), 12);
        assert_eq!(app.vim.mode, Mode::Insert);
        for character in ['i', '?', 'p', 'm'] {
            app.action(Action::Character(character), 12);
        }
        assert_eq!(app.draft().text, "i?pm");
        let state = KeyState { focus: Focus::Composer, ..KeyState::default() };
        assert_eq!(decide(state, "i", Some('i'), false, false).action, Action::Character('i'));
    }

    #[test]
    fn fold_and_turn_motions_change_the_visible_transcript() {
        let mut app = app();
        for name in ["z", "R"] { normal_key(&mut app, &key(name), 12); }
        assert!(app.open.len() > 1 && !app.open.iter().any(|id| id.starts_with("shut:")));
        normal_key(&mut app, &VimKey { ctrl: true, ..key("b") }, 12);
        assert!(app.visible_scroll(12, 42) <= app.transcript(42).len().saturating_sub(12));
        for name in ["z", "M"] { normal_key(&mut app, &key(name), 12); }
        assert!(!app.open.is_empty() && app.open.iter().all(|id| id.starts_with("shut:")), "every run is folded and nothing inside stays open");
        let before_jump = app.visible_scroll(12, 42);
        normal_key(&mut app, &key("G"), 12);
        normal_key(&mut app, &VimKey { ctrl: true, ..key("o") }, 12);
        assert_eq!(app.visible_scroll(12, 42), before_jump);
    }

    #[test]
    fn counts_turns_centring_sidebar_and_insert_all_follow_their_motions() {
        let mut app = app();
        normal_key(&mut app, &VimKey { name: "return".into(), sequence: "return".into(), ctrl: false, shift: false, meta: false }, 12);
        assert_eq!(app.vim.mode, Mode::Insert);
        app.vim.to_normal();
        let middle = app.transcript(42).len() / 2;
        app.scroll = middle;
        app.follow = false;
        normal_key(&mut app, &key("}"), 12);
        assert!(app.visible_scroll(12, 42) > middle);
        let next = app.visible_scroll(12, 42);
        normal_key(&mut app, &key("{"), 12);
        assert!(app.visible_scroll(12, 42) < middle && app.visible_scroll(12, 42) > 0);
        app.scroll = next;
        for _ in 0..2 { normal_key(&mut app, &key("z"), 12); }
        assert_eq!(app.visible_scroll(12, 42), next.saturating_sub(6));
        normal_key(&mut app, &key("l"), 12);
        assert_eq!(app.focus, Focus::Composer);
        normal_key(&mut app, &key("h"), 12);
        assert_eq!(app.focus, Focus::Sessions);
        app.focus = Focus::Composer;
        normal_key(&mut app, &key("o"), 12);
        assert_eq!(app.focus, Focus::Composer);
        assert_eq!(app.vim.mode, Mode::Normal);
        assert!(app.notice.contains("no project") || app.notice.contains("Could not start a chat"));
        app.notice = "old notice".into();
        normal_key(&mut app, &key("q"), 12);
        assert!(app.tabs.tabs.is_empty() || app.notice.contains("No tab"));
        normal_key(&mut app, &VimKey { ctrl: true, ..key("u") }, 12);
        assert!(app.visible_scroll(12, 42) <= next.saturating_sub(6));
    }
}
