//! Keyboard decisions with no terminal or HTTP dependency. The drawing layer
//! supplies focus and state; executing an action stays in `app`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Focus { Sessions, Processes, #[default] Composer }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status { pub working: bool, pub choices: usize, pub approval: bool }

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    None, Quit, New, Open(usize), Previous(usize), Next(usize), FocusNext, FocusBack,
    Enter, Space, Character(char), Backspace, Delete, Left, Right, Home, Paste(String),
    Scroll(i32), Bottom, Stop, Approve, Deny, Choice(usize), ProcessPrevious, ProcessNext,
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
