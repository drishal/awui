//! Keyboard decisions with no terminal or HTTP dependency. The drawing layer
//! supplies focus and state; executing an action stays in `app`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Focus { Sessions, Processes, /// One whole turn, for its own actions (C-x R).
    Turns, #[default] Composer }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Overlay { #[default] None, Picker, Palette, Help }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status { pub working: bool }

/// What a waiting request lets the keyboard do. It exists only while the request owns the keys,
/// so nothing here can be reached from a draft being typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route { Approval, Question(usize), Typed, Fallback }

/// One request key, routed by the request's real kind. `None` leaves the press to the shared table.
pub fn request_key(route: Route, name: &str, ch: Option<char>) -> Option<Action> {
    let digit = ch.and_then(|ch| ch.to_digit(10)).map(|digit| digit as usize);
    Some(match (route, name, ch) {
        (_, _, Some('?')) => Action::Help,
        (Route::Approval | Route::Fallback, _, Some('y' | 'Y' | '1')) => Action::Approve,
        (Route::Approval | Route::Fallback, _, Some('n' | 'N' | '2')) | (Route::Approval | Route::Fallback, "enter" | "escape", _) => Action::Deny,
        (Route::Question(count), _, _) if digit.is_some_and(|digit| (1..=count).contains(&digit)) => Action::Choice(digit.unwrap_or(0)),
        (Route::Question(_), "up", _) => Action::RequestPrevious,
        (Route::Question(_), "down", _) => Action::RequestNext,
        (Route::Question(_), "enter", _) => Action::Choice(usize::MAX),
        (Route::Typed, "enter", _) => Action::Enter,
        (Route::Question(_) | Route::Typed, "escape", _) => Action::FocusTurns,
        // A letter that answers nothing is dropped: it must not start a draft under the question.
        (_, _, Some(_)) => Action::None,
        _ => return None,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Dictate,
    WorkPane(crate::app::WorkPaneKind),
    None, Quit, New, Open(usize), Previous(usize), Next(usize), FocusNext, FocusBack,
    /// Open one session by its id (a click on the start page).
    OpenSession(String),
    LeaderStart, Leader(char), OpenPalette, SwitchTab(usize), StepTab(i32), CloseTab, MoveTab(i32),
    SidebarOpenTab,
    /// One of the sidebar's lists, or the next one round.
    SidebarView(Option<crate::sidebar_nav::View>),
    ShowHistory, ShowFailedCall, ToggleThoughts, RenameDraft, ToggleIcons, CyclePermission,
    FindOpen, FindNext, FindPrevious, StepMatch(i32), FindChar(char), FindBackspace, FindPaste(String), FindLand,
    PaletteInsert(char), PaletteBackspace, PalettePaste(String), ToggleWork,
    Pane(crate::app::PaneKey),
    Enter, Space, Character(char), Backspace, Delete, Left, Right, Home, Paste(String),
    Scroll(i32), Bottom, Stop, Approve, Deny, Choice(usize), RequestPrevious, RequestNext, ProcessPrevious, ProcessNext,
    /// Turn selection: enter it, move by turns, its first or last, one of its letters, into its work, a click.
    FocusTurns, TurnMove(i32), TurnEdge(bool), TurnKey(char), TurnWork, SelectTurn(usize),
    /// Give the waiting request the keys, or open its optional denial note.
    FocusRequest, DenyNote,
    /// Open or fold one run, call or thought by its id (a click on its row).
    Toggle(String),
    /// A click in the draft puts the caret at this byte.
    Caret(usize), ToggleMotion,
    /// A page in a list, a click on one of its rows, the history's scope, open in a new tab, and a chooser's filter.
    PickerPage(i32), PickRow(usize), PaletteScope, PaletteAcceptTab, PickerFilter,
    OpenPicker(crate::picker::PickerKind), PickerPrevious, PickerNext, PickerAccept, CloseOverlay, Help, HelpScroll(i32),
    Composer(crate::composer::EditAction),
}
#[derive(Clone, Debug)]
pub struct KeyBinding {
    pub key: &'static str,
    pub help: &'static str,
    pub action: Action,
}
impl KeyBinding {
    /// The whole press as it is typed, the leader included.
    pub fn printed(&self) -> String { if matches!(self.action, Action::Leader(_)) { format!("C-x {}", self.key) } else { display_key(self.key) } }
}

/// One table names the key, action and description, and help draws it, so a new key
/// cannot have an invented label.
pub fn bindings() -> Vec<KeyBinding> {
    let mut rows = vec![
        ("?", Action::Help, "Open help (empty draft, or any list)"),
        ("ctrl+k", Action::OpenPalette, "Command palette (also C-p, M-k)"),
        ("ctrl+x", Action::LeaderStart, "Every C-x command; press again to cancel"),
        ("enter", Action::Enter, "Send the prompt; open or toggle the selected row"),
        ("ctrl+j", Action::Composer(crate::composer::EditAction::Newline), "New line in the draft (also Shift+Enter)"),
        ("ctrl+a / ctrl+e", Action::Composer(crate::composer::EditAction::LineEdge(false)), "Start or end of the draft's line"),
        ("ctrl+b / ctrl+f", Action::Left, "Move the caret back or forward"),
        ("tab", Action::FocusNext, "Next pane: composer, sessions, work"),
        ("backtab", Action::CyclePermission, "Cycle permission mode"),
        ("escape", Action::Stop, "Close, go back, or stop a run"),
        ("ctrl+c", Action::Stop, "Stop a run; otherwise quit"),
        ("up", Action::Previous(0), "Prompt history; in a list, the row above"),
        ("down", Action::Next(0), "Prompt history; in a list, the row below"),
        ("pageup", Action::Scroll(-10), "Scroll up ten rows"),
        ("pagedown", Action::Scroll(10), "Scroll down ten rows"),
        ("home", Action::Home, "Start of the chat"),
        ("end / G", Action::Bottom, "End of the chat; follow new output"),
        ("ctrl+r", Action::ShowHistory, "Search every session"),
        ("ctrl+s", Action::FindOpen, "Find in this chat"),
        ("alt+n", Action::StepMatch(1), "Next match"),
        ("alt+p", Action::StepMatch(-1), "Previous match"),
        ("ctrl+t", Action::ToggleThoughts, "Show or fold all reasoning"),
        ("alt+m", Action::OpenPicker(crate::picker::PickerKind::Model), "Choose the model"),
        ("alt+t", Action::OpenPicker(crate::picker::PickerKind::Effort), "Choose the thinking level"),
        ("alt+h", Action::Leader('h'), "Hand off to another harness"),
        ("alt+d", Action::Dictate, "Dictate into the draft"),
        ("alt+1–9", Action::SwitchTab(0), "Open tab 1 to 9"),
        ("alt+left", Action::MoveTab(-1), "Move the tab left"),
        ("alt+right", Action::MoveTab(1), "Move the tab right"),
        ("y", Action::Approve, "Approve a request (also 1)"),
        ("N", Action::Deny, "Deny a request (also 2, Enter, Esc)"),
        ("1–9", Action::Choice(1), "Answer a question with that option"),
        ("j", Action::ProcessNext, "Next row in a list"),
        ("k", Action::ProcessPrevious, "Previous row in a list"),
        ("space", Action::Space, "Open or fold the selected row"),
        ("t", Action::SidebarOpenTab, "Sessions: open in a new tab"),
        ("n", Action::New, "Sessions: new chat in that project"),
        ("m", Action::OpenPicker(crate::picker::PickerKind::Model), "NORMAL and work: model"),
        ("e", Action::OpenPicker(crate::picker::PickerKind::Effort), "NORMAL and work: thinking level"),
        ("p", Action::OpenPicker(crate::picker::PickerKind::Permission), "NORMAL and work: permission mode"),
    ].into_iter().map(|(key, action, help)| KeyBinding { key, help, action }).collect::<Vec<_>>();
    rows.extend(crate::palette::leader_bindings());
    rows
}

/// The key as it is printed everywhere: `C-` and `M-` chords, one name per key.
pub fn display_key(key: &str) -> String {
    match key {
        "tab" => "Tab".into(), "backtab" => "S-Tab".into(), "up" => "↑".into(), "down" => "↓".into(),
        "enter" => "Enter".into(), "space" => "Space".into(), "home" => "Home".into(), "end / G" => "End G".into(),
        "pageup" => "PgUp".into(), "pagedown" => "PgDn".into(), "escape" => "Esc".into(), "N" => "n".into(),
        "alt+left" => "M-←".into(), "alt+right" => "M-→".into(),
        other => other.replace("ctrl+", "C-").replace("alt+", "M-").replace(" / ", " "),
    }
}
fn action_for(key: &str) -> Option<Action> {
    bindings().into_iter().find(|binding| binding.key == key).map(|binding| binding.action)
}
/// startup sequence can then be replayed as key/actions in a regression test.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyState {
    pub leader: bool,
    pub finding: bool,
    /// A chooser's filter is taking letters, so j and k are text.
    pub filtering: bool,
    pub focus: Focus,
    /// The composer takes ordinary typing (Emacs style, or vim's INSERT); false only in vim's NORMAL.
    pub insert_mode: bool,
    pub has_chat: bool,
    pub draft_empty: bool,
    pub overlay: Overlay,
    pub has_models: bool,
    pub has_permission_modes: bool,
    pub has_effort: bool,
    /// The request that owns the keys, when one does.
    pub request: Option<Route>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyDecision {
    pub action: Action,
    pub focus: Focus,
}

/// Apply deterministic local effects as well as translating a key. App confirms
/// new-chat readiness before this trusts the returned focus.
pub fn decide(state: KeyState, name: &str, ch: Option<char>, ctrl: bool, working: bool) -> KeyDecision {
    let status = Status { working };
    if state.finding {
        let action = match (name, ch) {
            ("escape", _) => Action::CloseOverlay, ("enter", _) => Action::FindLand,
            ("up" | "ctrl+p", _) => Action::PickerPrevious, ("down" | "ctrl+n", _) => Action::PickerNext,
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
    if matches!(name, "ctrl+k" | "ctrl+p" | "alt+k") && state.overlay == Overlay::None || name == "ctrl+k" && state.overlay == Overlay::Palette { return KeyDecision { action: Action::OpenPalette, focus: state.focus }; }
    if name == "ctrl+r" && matches!(state.overlay, Overlay::None | Overlay::Palette) { return KeyDecision { action: Action::ShowHistory, focus: state.focus }; }
    if name == "ctrl+t" && state.overlay == Overlay::None { return KeyDecision { action: Action::ToggleThoughts, focus: state.focus }; }
    if state.overlay == Overlay::None {
        match name { "alt+d" => return KeyDecision { action: Action::Dictate, focus: state.focus }, "alt+h" => return KeyDecision { action: Action::Leader('h'), focus: state.focus }, "alt+m" => return KeyDecision { action: Action::OpenPicker(crate::picker::PickerKind::Model), focus: state.focus }, "alt+t" => return KeyDecision { action: Action::OpenPicker(crate::picker::PickerKind::Effort), focus: state.focus }, _ => {} }
    }
    if name == "ctrl+s" && matches!(state.overlay, Overlay::None | Overlay::Palette) { return KeyDecision { action: Action::FindOpen, focus: state.focus }; }
    if let Some(action) = state.request.filter(|_| state.overlay == Overlay::None && state.focus == Focus::Composer).and_then(|route| request_key(route, name, ch.filter(|_| !ctrl))) {
        return KeyDecision { action, focus: state.focus };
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
            ("escape", _) => Action::CloseOverlay, ("up" | "ctrl+p", _) => Action::PickerPrevious, ("down" | "ctrl+n", _) => Action::PickerNext,
            ("pageup", _) => Action::PickerPage(-1), ("pagedown", _) => Action::PickerPage(1),
            ("tab", _) => Action::PaletteScope, ("alt+enter", _) => Action::PaletteAcceptTab,
            ("enter", _) => Action::PickerAccept, ("backspace", _) => Action::PaletteBackspace,
            (_, Some(ch)) if !ctrl => Action::PaletteInsert(ch),
            _ => Action::None,
        };
        return KeyDecision { action, focus: state.focus };
    }
    if state.overlay == Overlay::Picker {
        let action = match (name, ch) {
            ("escape", _) => Action::CloseOverlay,
            ("up" | "ctrl+p", _) => Action::PickerPrevious, ("down" | "ctrl+n", _) => Action::PickerNext,
            ("pageup", _) => Action::PickerPage(-1), ("pagedown", _) => Action::PickerPage(1),
            ("enter", _) => Action::PickerAccept,
            ("backspace", _) if state.filtering => Action::PaletteBackspace,
            (_, Some(ch)) if state.filtering && !ctrl => Action::PaletteInsert(ch),
            ("k", _) => Action::PickerPrevious, ("j", _) => Action::PickerNext, ("/", _) => Action::PickerFilter,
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
    if state.focus == Focus::Turns && !ctrl {
        let action = match (name, ch) {
            ("up", _) | (_, Some('k')) => Action::TurnMove(-1), ("down", _) | (_, Some('j')) => Action::TurnMove(1),
            ("home", _) => Action::TurnEdge(false), ("end", _) | (_, Some('G')) => Action::TurnEdge(true),
            ("left", _) | (_, Some('h')) => Action::TurnWork, ("right", _) | (_, Some('l')) => Action::None,
            ("escape", _) => Action::FocusBack, ("enter" | "space", _) => Action::TurnKey('\n'),
            (_, Some(ch @ ('y' | 'f' | 'o' | 'r' | 'b' | 'u'))) => Action::TurnKey(ch),
            (_, Some('/')) => Action::ShowHistory,
            ("pageup" | "pagedown" | "tab" | "backtab", _) => key(name, ch, ctrl, state.focus, &status),
            _ => Action::None,
        };
        return KeyDecision { action, focus: state.focus };
    }
    let action = key(name, ch, ctrl, state.focus, &status);
    // The app moves the focus: it alone knows whether there is work to step through.
    let focus = state.focus;
    KeyDecision { action, focus }
}


pub fn key(name: &str, ch: Option<char>, ctrl: bool, focus: Focus, status: &Status) -> Action {
    match (name, ctrl) {
        ("alt+d", _) => return Action::Dictate,
        ("ctrl+c", true) => return if status.working { Action::Stop } else { Action::Quit },
        ("escape", false) => return match focus { Focus::Processes => Action::FocusTurns, Focus::Sessions | Focus::Turns => Action::FocusBack, _ if status.working => Action::Stop, _ => Action::None },
        ("space", _) if focus == Focus::Composer => return Action::Character(' '),
        ("tab", _) | ("backtab", _) | ("pageup", _) | ("pagedown", _) | ("home", _) | ("end", _) | ("backspace", _) | ("delete", _) => return if name == "end" { action_for("end / G").unwrap_or(Action::None) } else { match name { "backspace" => Action::Backspace, "delete" => Action::Delete, _ => action_for(name).unwrap_or(Action::None) } },
        ("enter", _) => return action_for(name).unwrap_or(Action::None),
        ("space", _) => return action_for("space").unwrap_or(Action::None),
        ("end / G", _) => return action_for("end / G").unwrap_or(Action::None),
        ("alt+k", _) => return Action::OpenPalette,
        ("up", _) => return match focus { Focus::Composer => Action::Scroll(-1), Focus::Processes => action_for("k").unwrap_or(Action::None), _ => action_for("up").unwrap_or(Action::None) },
        ("down", _) => return match focus { Focus::Composer => Action::Scroll(1), Focus::Processes => action_for("j").unwrap_or(Action::None), _ => action_for("down").unwrap_or(Action::None) },
        ("left", _) => return Action::Left,
        ("right", _) => return match focus { Focus::Sessions => Action::FocusBack, Focus::Processes => Action::FocusTurns, _ => Action::Right },
        _ => {}
    }
    if focus != Focus::Composer {
        return match ch {
            Some('t') if focus == Focus::Sessions => Action::SidebarOpenTab,
            Some('v') if focus == Focus::Sessions => Action::SidebarView(None),
            Some('/') if focus == Focus::Sessions => Action::ShowHistory,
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
        assert!(bindings().iter().any(|binding| binding.key == "?" && binding.help.starts_with("Open help")));
        let ordinary = KeyState { focus: Focus::Composer, ..KeyState::default() };
        assert_eq!(decide(ordinary, "?", Some('?'), false, false).action, Action::Help);
        assert_eq!(decide(ordinary, "G", Some('G'), false, false).action, Action::Bottom);
        let help = KeyState { overlay: Overlay::Help, ..ordinary };
        assert_eq!(decide(help, "?", Some('?'), false, false).action, Action::CloseOverlay);
        assert_eq!(decide(help, "down", None, false, false).action, Action::HelpScroll(1));
        assert_eq!(decide(help, "m", Some('m'), false, false).action, Action::None);
        assert_eq!(display_key("ctrl+x"), "C-x");
        assert_eq!(display_key("ctrl+a / ctrl+e"), "C-a C-e");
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
        assert_eq!(tab.focus, Focus::Sessions, "the app alone moves the focus, so Tab advances once");
        state.focus = Focus::Composer;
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
    fn a_request_is_answered_by_its_own_kind_and_never_from_a_draft() {
        let asking = |route| KeyState { insert_mode: true, has_chat: true, request: Some(route), ..KeyState::default() };
        let press = |route, name: &str| decide(asking(route), name, (name.chars().count() == 1).then(|| name.chars().next().unwrap()), false, true).action;
        for yes in ["y", "Y", "1"] { assert_eq!(press(Route::Approval, yes), Action::Approve); }
        for no in ["n", "N", "2", "enter", "escape"] { assert_eq!(press(Route::Approval, no), Action::Deny); }
        assert_eq!(press(Route::Question(3), "1"), Action::Choice(1), "a question's 1 is its first option, not an approval");
        assert_eq!(press(Route::Question(3), "2"), Action::Choice(2));
        assert_eq!(press(Route::Question(1), "1"), Action::Choice(1));
        assert_eq!(press(Route::Question(3), "4"), Action::None, "an option that is not offered answers nothing");
        assert_eq!(press(Route::Question(3), "y"), Action::None);
        assert_eq!(press(Route::Question(3), "enter"), Action::Choice(usize::MAX));
        assert_eq!(press(Route::Typed, "enter"), Action::Enter);
        assert_eq!(press(Route::Typed, "y"), Action::None);
        assert_eq!(press(Route::Approval, "pageup"), Action::Scroll(-10), "reading stays possible while it waits");
        let draft = KeyState { insert_mode: true, has_chat: true, ..KeyState::default() };
        for ch in ['y', 'n', '1', '2'] { assert_eq!(decide(draft, &ch.to_string(), Some(ch), false, true).action, Action::Character(ch)); }
        assert_eq!(decide(KeyState { focus: Focus::Sessions, ..asking(Route::Approval) }, "y", Some('y'), false, true).action, Action::None);
        let status = Status { working: true };
        assert_eq!(key("escape", None, false, Focus::Composer, &status), Action::Stop);
        assert_eq!(key("ctrl+c", None, true, Focus::Composer, &status), Action::Stop);
        assert_eq!(key("escape", None, false, Focus::Sessions, &status), Action::FocusBack);
    }
    #[test]
    fn space_and_printable_letters_stay_in_the_composer() {
        assert_eq!(key("space", Some(' '), false, Focus::Composer, &Status { working: false }), Action::Character(' '));
        assert_eq!(key("space", Some(' '), false, Focus::Sessions, &Status { working: false }), Action::Space);
        let state = KeyState { insert_mode: true, focus: Focus::Composer, ..KeyState::default() };
        assert_eq!(decide(state, "p", Some('p'), false, false).action, Action::Character('p'));
        assert_eq!(decide(state, "G", Some('G'), false, false).action, Action::Character('G'));
        assert_eq!(decide(KeyState { draft_empty: true, ..state }, "?", Some('?'), false, false).action, Action::Help);
        assert_eq!(decide(KeyState { focus: Focus::Sessions, ..state }, "?", Some('?'), false, false).action, Action::Help);
    }
}
