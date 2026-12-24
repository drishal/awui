//! Keyboard decisions with no terminal or HTTP dependency. The drawing layer
//! supplies focus and state; executing an action stays in `app`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Focus { Sessions, Processes, #[default] Composer }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Overlay { #[default] None, Picker, Palette, Help }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status { pub working: bool, pub choices: usize, pub approval: bool }


#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Dictate,
    WorkPane(crate::app::WorkPaneKind),
    None, Quit, New, Open(usize), Previous(usize), Next(usize), FocusNext, FocusBack,
    LeaderStart, Leader(char), OpenPalette, SwitchTab(usize), StepTab(i32), CloseTab, MoveTab(i32),
    SidebarOpenTab,
    ShowHistory, ShowFailedCall, ToggleThoughts, RenameDraft, ToggleIcons, CyclePermission,
    FindOpen, FindNext, FindPrevious, StepMatch(i32), FindChar(char), FindBackspace, FindPaste(String), FindLand,
    PaletteInsert(char), PaletteBackspace, PalettePaste(String), ToggleWork,
    Pane(crate::app::PaneKey),
    Enter, Space, Character(char), Backspace, Delete, Left, Right, Home, Paste(String),
    Scroll(i32), Bottom, Stop, Approve, Deny, Choice(usize), RequestPrevious, RequestNext, ProcessPrevious, ProcessNext,
    OpenPicker(crate::picker::PickerKind), PickerPrevious, PickerNext, PickerAccept, CloseOverlay, Help, HelpScroll(i32),
    Composer(crate::composer::EditAction),
}
#[derive(Clone, Debug)]
pub struct KeyBinding {
    pub key: &'static str,
    pub help: &'static str,
    pub action: Action,
}

/// One table names the key, action and description, and help draws it, so a new key
/// cannot have an invented label.
pub fn bindings() -> Vec<KeyBinding> {
    let mut rows = vec![
        ("m", Action::OpenPicker(crate::picker::PickerKind::Model), "Model picker (vim NORMAL, process list)"),
        ("p", Action::OpenPicker(crate::picker::PickerKind::Permission), "Permission-mode picker (vim NORMAL, process list)"),
        ("e", Action::OpenPicker(crate::picker::PickerKind::Effort), "Effort picker (vim NORMAL, process list; when levels exist)"),
        ("?", Action::Help, "Open help"),
        ("tab", Action::FocusNext, "Next pane; in an empty prompt, take the suggested one"),
        ("backtab", Action::CyclePermission, "Cycle permission mode; Shift+Tab elsewhere returns to composer"),
        ("up", Action::Previous(0), "Previous session / scroll up"),
        ("down", Action::Next(0), "Next session / scroll down"),
        ("enter", Action::Enter, "Open session / send prompt; apply a picker option"),
        ("space", Action::Space, "Open or close process"),
        ("k", Action::ProcessPrevious, "Previous session or picker option"),
        ("j", Action::ProcessNext, "Next session or picker option"),
        ("n", Action::New, "New chat (sessions list, or before any chat is open)"),
        ("home", Action::Home, "Start of transcript"),
        ("end / G", Action::Bottom, "End of transcript; resume following output"),
        ("pageup", Action::Scroll(-10), "Scroll up a page"),
        ("pagedown", Action::Scroll(10), "Scroll down a page"),
        ("y", Action::Approve, "Approve a request"),
        ("N", Action::Deny, "Deny a request"),
        ("1–9", Action::Choice(1), "Answer a numbered question"),
        ("left", Action::Left, "← / move draft left / previous pane"),
        ("right", Action::Right, "→ / move draft right / next pane"),
        ("backspace", Action::Backspace, "Delete before the caret"),
        ("delete", Action::Delete, "Delete at the caret"),
        ("escape", Action::Stop, "Close overlay / stop a run / next pane"),
        ("ctrl+c", Action::Stop, "Stop a run; otherwise quit"),
        ("ctrl+x v / SPC v", Action::Composer(crate::composer::EditAction::ToggleStyle), "Toggle Emacs / vim mode (NORMAL, INSERT, counts, gg/G, turns, jumplist)"),
        ("ctrl+r", Action::ShowHistory, "Search all sessions"),
        ("ctrl+t / ctrl+x o", Action::ToggleThoughts, "Show or fold all reasoning"),
        ("ctrl+x v / SPC v", Action::Composer(crate::composer::EditAction::ToggleStyle), "Toggle Emacs / vim mode (NORMAL, INSERT, counts, gg/G, turns, jumplist)"),
        ("alt+d", Action::Dictate, "Dictate into the composer"),
        ("alt+h", Action::Leader('h'), "Hand off to another harness"),
        ("alt+m", Action::OpenPicker(crate::picker::PickerKind::Model), "Model"),
        ("alt+t", Action::OpenPicker(crate::picker::PickerKind::Effort), "Thinking"),
    ].into_iter().map(|(key, action, help)| KeyBinding { key, help, action }).collect::<Vec<_>>();
    rows.extend(crate::palette::leader_bindings());
    rows.extend([
        ("alt+k", Action::OpenPalette, "Command palette (Ctrl+K)"),
        ("ctrl+s", Action::FindOpen, "Find in chat"),
        ("alt+n", Action::StepMatch(1), "Next find match"),
        ("alt+p", Action::StepMatch(-1), "Previous find match"),
        ("alt+1–9", Action::SwitchTab(0), "Switch to tab 1–9"),
        ("alt+left", Action::MoveTab(-1), "Move tab left"),
        ("alt+right", Action::MoveTab(1), "Move tab right"),
        ("ctrl+k", Action::OpenPalette, "Command palette (Ctrl+P / Alt+K)"),
    ].into_iter().map(|(key, action, help)| KeyBinding { key, help, action }));
    rows
}

pub fn display_key(key: &str) -> &str {
    if !key.starts_with("ctrl+") && crate::palette::LEADER_KEYS.iter().any(|(leader, _)| leader == &key) { return Box::leak(format!("C-x {key}").into_boxed_str()); }
    match key {
        "tab" => "Tab", "backtab" => "Shift+Tab", "up" => "↑ / k", "down" => "↓ / j",
        "enter" => "Enter", "space" => "Space", "home" => "Home", "end / G" => "End / G",
        "pageup" => "PgUp", "pagedown" => "PgDn", "1–9" => "1–9", "left" => "←",
        "right" => "→", "k" => "k / ↑", "j" => "j / ↓", "backspace" => "Backspace", "delete" => "Delete",
        "escape" => "Esc",
        "ctrl+c" => "Ctrl+C", other => other,
    }
}
fn action_for(key: &str) -> Option<Action> {
    bindings().into_iter().find(|binding| binding.key == key).map(|binding| binding.action)
}
pub fn hint(has_effort: bool) -> String {
    format!("Alt+M model · Shift+Tab mode{} · ? help", if has_effort { " · Alt+T effort" } else { "" })
}
/// startup sequence can then be replayed as key/actions in a regression test.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyState {
    pub leader: bool,
    pub finding: bool,
    pub focus: Focus,
    /// The composer takes ordinary typing (Emacs style, or vim's INSERT); false only in vim's NORMAL.
    pub insert_mode: bool,
    pub has_chat: bool,
    pub draft_empty: bool,
    pub overlay: Overlay,
    pub has_models: bool,
    pub has_permission_modes: bool,
    pub has_effort: bool,
    /// The pending request's shape; numeric approvals count their options without becoming question choices.
    pub approval: bool,
    pub choices: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyDecision {
    pub action: Action,
    pub focus: Focus,
}

/// Apply deterministic local effects as well as translating a key. App confirms
/// new-chat readiness before this trusts the returned focus.
pub fn decide(state: KeyState, name: &str, ch: Option<char>, ctrl: bool, working: bool) -> KeyDecision {
    let status = Status { working, approval: state.approval, choices: state.choices };
    if state.finding {
        let action = match (name, ch) {
            ("escape", _) => Action::CloseOverlay, ("enter", _) => Action::FindLand,
            ("up", _) => Action::PickerPrevious, ("down", _) => Action::PickerNext,
            ("backspace", _) => Action::FindBackspace,
            (_, Some(ch)) if !ctrl => Action::FindChar(ch),
            _ => Action::None,
        };
        return KeyDecision { action, focus: state.focus };
    }
    if state.leader {
        let action = if matches!(name, "escape" | "ctrl+g" | "ctrl+x") { Action::CloseOverlay } else if let Some(ch) = ch { Action::Leader(ch) } else { Action::None };
        return KeyDecision { action, focus: state.focus };
    }
    if name == "ctrl+x" && state.overlay == Overlay::None { return KeyDecision { action: Action::LeaderStart, focus: state.focus }; }
    if (name == "ctrl+k" || name == "ctrl+p") && matches!(state.overlay, Overlay::None | Overlay::Palette) { return KeyDecision { action: Action::OpenPalette, focus: state.focus }; }
    if name == "ctrl+r" && matches!(state.overlay, Overlay::None | Overlay::Palette) { return KeyDecision { action: Action::ShowHistory, focus: state.focus }; }
    if name == "ctrl+t" && state.overlay == Overlay::None { return KeyDecision { action: Action::ToggleThoughts, focus: state.focus }; }
    if state.overlay == Overlay::None {
        match name { "alt+d" => return KeyDecision { action: Action::Dictate, focus: state.focus }, "alt+h" => return KeyDecision { action: Action::Leader('h'), focus: state.focus }, "alt+m" => return KeyDecision { action: Action::OpenPicker(crate::picker::PickerKind::Model), focus: state.focus }, "alt+t" => return KeyDecision { action: Action::OpenPicker(crate::picker::PickerKind::Effort), focus: state.focus }, _ => {} }
    }
    if name == "ctrl+s" && matches!(state.overlay, Overlay::None | Overlay::Palette) { return KeyDecision { action: Action::FindOpen, focus: state.focus }; }
    if state.overlay == Overlay::None && state.focus == Focus::Composer && state.choices >= 2 {
        match name {
            "enter" => return KeyDecision { action: Action::Choice(usize::MAX), focus: state.focus },
            "up" => return KeyDecision { action: Action::RequestPrevious, focus: state.focus },
            "down" => return KeyDecision { action: Action::RequestNext, focus: state.focus },
            _ => {}
        }
        if let Some(digit) = ch.and_then(|ch| ch.to_digit(10)).filter(|digit| (1..=9).contains(digit)) {
            return KeyDecision { action: Action::Choice(digit as usize), focus: state.focus };
        }
    }
    if state.overlay == Overlay::None && state.focus == Focus::Composer && state.approval {
        match name { "escape" => return KeyDecision { action: Action::Deny, focus: state.focus }, _ if ch == Some('y') || ch == Some('Y') => return KeyDecision { action: Action::Approve, focus: state.focus }, _ if ch == Some('n') || ch == Some('N') => return KeyDecision { action: Action::Deny, focus: state.focus }, "1" => return KeyDecision { action: Action::Approve, focus: state.focus }, "2" => return KeyDecision { action: Action::Deny, focus: state.focus }, _ => {} }
    }
    if state.overlay != Overlay::None {
        if name == "alt+n" { return KeyDecision { action: Action::StepMatch(1), focus: state.focus }; }
        if name == "alt+p" { return KeyDecision { action: Action::StepMatch(-1), focus: state.focus }; }
    } else if let Some(at) = name.strip_prefix("alt+").and_then(|key| key.parse::<usize>().ok()).filter(|at| *at >= 1 && *at <= 9) { return KeyDecision { action: Action::SwitchTab(at - 1), focus: state.focus }; }
    if state.overlay == Overlay::None {
        match name { "alt+n" => return KeyDecision { action: Action::StepMatch(1), focus: state.focus }, "alt+p" => return KeyDecision { action: Action::StepMatch(-1), focus: state.focus }, "alt+left" => return KeyDecision { action: Action::MoveTab(-1), focus: state.focus }, "alt+right" => return KeyDecision { action: Action::MoveTab(1), focus: state.focus }, _ => {} }
    }
    if state.overlay == Overlay::Palette {
        let action = match (name, ch) {
            ("escape", _) => Action::CloseOverlay, ("up", _) => Action::PickerPrevious, ("down", _) => Action::PickerNext,
            ("enter", _) => Action::PickerAccept, ("backspace", _) => Action::PaletteBackspace,
            (_, Some(ch)) if !ctrl => Action::PaletteInsert(ch),
            _ => Action::None,
        };
        return KeyDecision { action, focus: state.focus };
    }
    if state.overlay == Overlay::Picker {
        let action = match (name, ch) {
            ("escape", _) => Action::CloseOverlay,
            ("up", _) | ("k", _) => Action::PickerPrevious,
            ("down", _) | ("j", _) => Action::PickerNext,
            ("enter", _) => Action::PickerAccept,
            _ => Action::None,
        };
        return KeyDecision { action, focus: state.focus };
    }
    if state.overlay == Overlay::Help {
        let action = match (name, ch) {
            ("escape", _) | ("?", Some('?')) => Action::CloseOverlay,
            ("up", _) | ("k", Some('k')) => Action::HelpScroll(-1),
            ("down", _) | ("j", Some('j')) => Action::HelpScroll(1),
            ("pageup", _) => Action::HelpScroll(-10),
            ("pagedown", _) => Action::HelpScroll(10),
            ("home", _) => Action::HelpScroll(i32::MIN),
            ("end", _) => Action::HelpScroll(i32::MAX),
            _ => Action::None,
        };
        return KeyDecision { action, focus: state.focus };
    }
    // A letter shortcut never takes a letter from a prompt being typed: only `?` on an
    // empty draft, and `n` before any chat is open, still act from the composer.
    let typing = state.insert_mode && state.focus == Focus::Composer;
    if ch == Some('?') && !ctrl && (!typing || state.draft_empty) { return KeyDecision { action: action_for("?").unwrap_or(Action::None), focus: state.focus }; }
    if ch == Some('G') && !ctrl && !typing { return KeyDecision { action: action_for("end / G").unwrap_or(Action::None), focus: state.focus }; }
    if !typing && !ctrl && state.focus != Focus::Sessions {
        match ch {
            Some('m') if state.has_models => return KeyDecision { action: Action::OpenPicker(crate::picker::PickerKind::Model), focus: state.focus },
            Some('p') if state.has_permission_modes => return KeyDecision { action: Action::OpenPicker(crate::picker::PickerKind::Permission), focus: state.focus },
            Some('e') if state.has_effort => return KeyDecision { action: Action::OpenPicker(crate::picker::PickerKind::Effort), focus: state.focus },
            _ => {}
        }
    }
    // Creating a chat selects its row. Tab goes forward from that row into its
    // composer after a successful creation.
    if (!typing || !state.has_chat) && name == "n" && ch == Some('n') && state.draft_empty {
        return KeyDecision { action: Action::New, focus: state.focus };
    }
    let action = key(name, ch, ctrl, state.focus, &Status { working: working && !state.approval && state.choices == 0, ..status });
    let focus = match action {
        Action::FocusNext if state.has_chat => match state.focus {
            Focus::Composer => Focus::Sessions,
            Focus::Sessions => Focus::Composer,
            Focus::Processes => Focus::Composer,
        },
        Action::FocusBack if state.has_chat => Focus::Composer,
        _ => state.focus,
    };
    KeyDecision { action, focus }
}


pub fn key(name: &str, ch: Option<char>, ctrl: bool, focus: Focus, status: &Status) -> Action {
    match (name, ctrl) {
        ("alt+d", _) => return Action::Dictate,
        ("ctrl+c", true) => return if status.working { Action::Stop } else { Action::Quit },
        ("escape" | "enter", false) if status.approval && !status.working && focus == Focus::Composer => return Action::Deny,
        ("escape", false) => return match focus { Focus::Sessions | Focus::Processes => Action::FocusNext, _ if status.working => Action::Stop, _ => Action::None },
        ("enter", _) if status.choices >= 2 && focus != Focus::Sessions => return Action::Choice(usize::MAX),
        ("space", _) if focus == Focus::Composer && !status.approval => return Action::Character(' '),
        ("tab", _) | ("backtab", _) | ("pageup", _) | ("pagedown", _) | ("home", _) | ("end", _) | ("backspace", _) | ("delete", _) => return if name == "end" { action_for("end / G").unwrap_or(Action::None) } else { action_for(name).unwrap_or(Action::None) },
        ("enter", _) if focus != Focus::Composer || !status.approval => return action_for(name).unwrap_or(Action::None),
        ("space", _) => return action_for("space").unwrap_or(Action::None),
        ("end / G", _) => return action_for("end / G").unwrap_or(Action::None),
        ("alt+k", _) => return Action::OpenPalette,
        ("up", _) => return match focus { Focus::Composer if status.choices >= 2 => Action::RequestPrevious, Focus::Composer => Action::Scroll(-1), Focus::Processes => action_for("k").unwrap_or(Action::None), _ => action_for("up").unwrap_or(Action::None) },
        ("down", _) => return match focus { Focus::Composer if status.choices >= 2 => Action::RequestNext, Focus::Composer => Action::Scroll(1), Focus::Processes => action_for("j").unwrap_or(Action::None), _ => action_for("down").unwrap_or(Action::None) },
        ("left", _) => return if focus == Focus::Sessions { Action::Left } else { action_for("left").unwrap_or(Action::None) },
        ("right", _) => return if focus == Focus::Sessions { Action::FocusNext } else { action_for("right").unwrap_or(Action::None) },
        _ => {}
    }
    if status.approval && focus == Focus::Composer {
        return match ch {
            Some('y') | Some('Y') => Action::Approve,
            Some('n') | Some('N') => Action::Deny,
            Some(digit @ '1'..='9') => Action::Choice(digit.to_digit(10).unwrap_or(0) as usize),
            _ => Action::None,
        };
    }
    if focus != Focus::Composer {
        return match ch {
            Some('t') if focus == Focus::Sessions => Action::SidebarOpenTab,
            Some('n') => Action::New,
            Some('k') => action_for("k").unwrap_or(Action::None),
            Some('j') => action_for("j").unwrap_or(Action::None),
            Some(' ') => Action::Space,
            _ => Action::None,
        };
    }
    ch.map_or(Action::None, Action::Character)
}

#[cfg(test)]
mod tests {
    use super::*;


    #[test]
    fn help_and_bottom_follow_come_from_the_shared_bindings() {
        assert_eq!(action_for("?"), Some(Action::Help));
        assert_eq!(action_for("end / G"), Some(Action::Bottom));
        assert!(bindings().iter().any(|binding| binding.key == "?" && binding.help == "Open help"));
        let ordinary = KeyState { focus: Focus::Composer, ..KeyState::default() };
        assert_eq!(decide(ordinary, "?", Some('?'), false, false).action, Action::Help);
        assert_eq!(decide(ordinary, "G", Some('G'), false, false).action, Action::Bottom);
        let help = KeyState { overlay: Overlay::Help, ..ordinary };
        assert_eq!(decide(help, "?", Some('?'), false, false).action, Action::CloseOverlay);
        assert_eq!(decide(help, "down", None, false, false).action, Action::HelpScroll(1));
        assert_eq!(decide(help, "m", Some('m'), false, false).action, Action::None);
        assert!(hint(true).contains("Alt+T effort"));
        assert!(!hint(false).contains("effort"));
        assert!(hint(true).contains("? help"));
    }
    #[test]
    fn process_navigation_uses_process_steps() {
        let state = KeyState { focus: Focus::Processes, has_chat: true, ..KeyState::default() };
        assert_eq!(decide(state, "k", Some('k'), false, false).action, Action::ProcessPrevious);
        assert_eq!(decide(state, "j", Some('j'), false, false).action, Action::ProcessNext);
    }

    #[test]
    fn picker_shortcuts_and_modal_navigation_never_edit_the_draft() {
        let available = KeyState { focus: Focus::Composer, has_chat: true, has_models: true, has_permission_modes: true, has_effort: true, ..KeyState::default() };
        assert_eq!(decide(available, "m", Some('m'), false, false).action, Action::OpenPicker(crate::picker::PickerKind::Model));
        assert_eq!(decide(available, "p", Some('p'), false, false).action, Action::OpenPicker(crate::picker::PickerKind::Permission));
        assert_eq!(decide(available, "e", Some('e'), false, false).action, Action::OpenPicker(crate::picker::PickerKind::Effort));
        assert_eq!(decide(KeyState { has_effort: false, ..available }, "e", Some('e'), false, false).action, Action::Character('e'));
        let open = KeyState { overlay: Overlay::Picker, ..available };
        assert_eq!(decide(open, "up", None, false, false).action, Action::PickerPrevious);
        assert_eq!(decide(open, "down", None, false, false).action, Action::PickerNext);
        assert_eq!(decide(open, "k", Some('k'), false, false).action, Action::PickerPrevious);
        assert_eq!(decide(open, "j", Some('j'), false, false).action, Action::PickerNext);
        assert_eq!(decide(open, "enter", None, false, false).action, Action::PickerAccept);
        assert_eq!(decide(open, "escape", None, false, false).action, Action::CloseOverlay);
        assert_eq!(decide(open, "m", Some('m'), false, false).action, Action::None);
    }

    #[test]
    fn new_tab_prompt_keeps_typing_in_the_new_chat() {
        let mut state = KeyState { focus: Focus::Sessions, insert_mode: true, draft_empty: true, has_models: true, has_permission_modes: true, has_effort: true, ..KeyState::default() };
        let first = decide(state, "n", Some('n'), false, false);
        assert_eq!(first.action, Action::New, "n must not become composer text");
        state = KeyState { has_chat: true, focus: first.focus, ..state };
        let tab = decide(state, "tab", None, false, false);
        assert_eq!(tab.action, Action::FocusNext);
        assert_eq!(tab.focus, Focus::Composer);
        state.focus = tab.focus;
        for ch in "new models, Gemma? please".chars() {
            let decision = decide(state, &ch.to_string(), Some(ch), false, false);
            assert_eq!(decision.action, Action::Character(ch), "the first prompt must stay editable after Tab");
            state.focus = decision.focus;
            state.draft_empty = false;
        }
        let enter = decide(state, "enter", None, false, false);
        assert_eq!(enter.action, Action::Enter);
        assert_eq!(enter.focus, Focus::Composer, "sending must not depend on an accidental session-opening key");
    }
    #[test]
    fn typing_never_leaks_into_request_or_navigation_shortcuts() {
        let status = Status { working: true, approval: true, choices: 0 };
        assert_eq!(key("y", Some('y'), false, Focus::Composer, &status), Action::Approve);
        assert_eq!(key("n", Some('n'), false, Focus::Sessions, &status), Action::New);
        assert_eq!(key("n", Some('y'), false, Focus::Composer, &Status { approval: false, ..status.clone() }), Action::Character('y'));
        assert_eq!(key("n", Some('n'), false, Focus::Composer, &Status { approval: false, ..status.clone() }), Action::Character('n'));
        assert_eq!(key("escape", None, false, Focus::Composer, &status), Action::Stop);
        assert_eq!(key("ctrl+c", None, true, Focus::Composer, &status), Action::Stop);
        assert_eq!(key("3", Some('3'), false, Focus::Composer, &status), Action::Choice(3));
        assert_eq!(key("escape", None, false, Focus::Sessions, &status), Action::FocusNext);
    }
    #[test]
    fn space_and_printable_letters_stay_in_the_composer() {
        assert_eq!(key("space", Some(' '), false, Focus::Composer, &Status { working: false, approval: false, choices: 0 }), Action::Character(' '));
        assert_eq!(key("space", Some(' '), false, Focus::Sessions, &Status { working: false, approval: false, choices: 0 }), Action::Space);
        let state = KeyState { insert_mode: true, focus: Focus::Composer, ..KeyState::default() };
        assert_eq!(decide(state, "p", Some('p'), false, false).action, Action::Character('p'));
        assert_eq!(decide(state, "G", Some('G'), false, false).action, Action::Character('G'));
        assert_eq!(decide(KeyState { draft_empty: true, ..state }, "?", Some('?'), false, false).action, Action::Help);
        assert_eq!(decide(KeyState { focus: Focus::Sessions, ..state }, "?", Some('?'), false, false).action, Action::Help);
    }
}
