//! Keyboard decisions with no terminal or HTTP dependency. The drawing layer
//! supplies focus and state; executing an action stays in `app`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Focus { Sessions, Processes, #[default] Composer }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Overlay { #[default] None, Picker }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status { pub working: bool, pub choices: usize, pub approval: bool }

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    None, Quit, New, Open(usize), Previous(usize), Next(usize), FocusNext, FocusBack,
    Enter, Space, Character(char), Backspace, Delete, Left, Right, Home, Paste(String),
    Scroll(i32), Bottom, Stop, Approve, Deny, Choice(usize), ProcessPrevious, ProcessNext,
    OpenPicker(crate::picker::PickerKind), PickerPrevious, PickerNext, PickerAccept, CloseOverlay,
}
/// startup sequence can then be replayed as key/actions in a regression test.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyState {
    pub focus: Focus,
    pub has_chat: bool,
    pub draft_empty: bool,
    pub overlay: Overlay,
    pub has_models: bool,
    pub has_permission_modes: bool,
    pub has_effort: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyDecision {
    pub action: Action,
    pub focus: Focus,
}

/// Apply deterministic local effects as well as translating a key. App confirms
/// new-chat readiness before this trusts the returned focus.
pub fn decide(state: KeyState, name: &str, ch: Option<char>, ctrl: bool, working: bool) -> KeyDecision {
    let status = Status { working, approval: false, choices: 0 };
    if state.overlay == Overlay::Picker {
        let action = match (name, ch) {
            ("escape", _) => Action::CloseOverlay,
            ("up", _) | ("k", Some('k')) => Action::PickerPrevious,
            ("down", _) | ("j", Some('j')) => Action::PickerNext,
            ("enter", _) => Action::PickerAccept,
            _ => Action::None,
        };
        return KeyDecision { action, focus: state.focus };
    }
    if state.focus != Focus::Sessions {
        match ch {
            Some('m') if state.has_models => return KeyDecision { action: Action::OpenPicker(crate::picker::PickerKind::Model), focus: state.focus },
            Some('p') if state.has_permission_modes => return KeyDecision { action: Action::OpenPicker(crate::picker::PickerKind::Permission), focus: state.focus },
            Some('e') if state.has_effort => return KeyDecision { action: Action::OpenPicker(crate::picker::PickerKind::Effort), focus: state.focus },
            _ => {}
        }
    }
    // Creating a chat selects its row. Tab goes forward from that row into its
    // composer after a successful creation; an empty composer exposes n again.
    if name == "n" && ch == Some('n') && state.draft_empty {
        return KeyDecision { action: Action::New, focus: state.focus };
    }
    let action = key(name, ch, ctrl, state.focus, &status);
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
        ("ctrl+c", true) => return if status.working { Action::Stop } else { Action::Quit },
        ("escape", false) => return match focus { Focus::Sessions | Focus::Processes => Action::FocusNext, _ if status.working => Action::Stop, _ => Action::None },
        ("tab", _) => return Action::FocusNext,
        ("backtab", _) => return Action::FocusBack,
        ("pageup", _) => return Action::Scroll(-10),
        ("pagedown", _) => return Action::Scroll(10),
        ("home", _) => return Action::Home,
        ("end", _) => return Action::Bottom,
        ("up", _) => return match focus { Focus::Composer => Action::Scroll(-1), Focus::Processes => Action::ProcessPrevious, _ => Action::Previous(0) },
        ("down", _) => return match focus { Focus::Composer => Action::Scroll(1), Focus::Processes => Action::ProcessNext, _ => Action::Next(0) },
        ("enter", _) if status.choices >= 2 && focus != Focus::Sessions => return Action::Choice(0),
        ("enter", _) => return Action::Enter,
        ("backspace", _) => return Action::Backspace,
        ("delete", _) => return Action::Delete,
        ("left", _) => return if focus == Focus::Sessions { Action::FocusBack } else { Action::Left },
        ("right", _) => return if focus == Focus::Sessions { Action::FocusNext } else { Action::Right },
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
            Some('n') => Action::New,
            Some('k') => Action::Previous(0),
            Some('j') => Action::Next(0),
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
        let mut state = KeyState { focus: Focus::Sessions, draft_empty: true, ..KeyState::default() };
        let first = decide(state, "n", Some('n'), false, false);
        assert_eq!(first.action, Action::New, "n must not become composer text");
        state = KeyState { has_chat: true, focus: first.focus, ..state };
        let tab = decide(state, "tab", None, false, false);
        assert_eq!(tab.action, Action::FocusNext);
        assert_eq!(tab.focus, Focus::Composer);
        state.focus = tab.focus;
        for ch in "first prompt".chars() {
            let decision = decide(state, &ch.to_string(), Some(ch), false, false);
            assert_eq!(decision.action, Action::Character(ch), "the first prompt must stay editable after Tab");
            state.focus = decision.focus;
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
}
