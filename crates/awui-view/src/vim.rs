//! `src/atui/vim.ts`: NORMAL-mode keys, counts and prefixes, turn scrolling and the reading jumplist.
//! The terminal shell owns the resulting action; no editor, screen or transport state lives here.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VimKey {
    pub name: String,
    pub sequence: String,
    pub ctrl: bool,
    pub shift: bool,
    pub meta: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum VimAction {
    Scroll { lines: i64 },
    Half { dir: i8 },
    Page { dir: i8 },
    Top,
    Bottom,
    Turn { count: i64 },
    Folds { open: bool },
    View { #[serde(rename = "where")] where_: String },
    Insert { #[serde(skip_serializing_if = "Option::is_none")] open: Option<bool> },
    Sidebar,
    Leave,
    Tab { #[serde(skip_serializing_if = "Option::is_none")] to: Option<usize>, #[serde(skip_serializing_if = "Option::is_none")] step: Option<i8> },
    CloseTab,
    Quit,
    Leader,
    Jump { dir: i8 },
    Palette,
    History,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VimResult {
    pub action: Option<VimAction>,
    pub pending: String,
}

fn pending_count(pending: &str) -> i64 {
    let digits = pending.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 { return 1; }
    pending[..digits].parse::<i64>().unwrap_or(i64::MAX)
}

/// What NORMAL does with one key. A count or an incomplete `g`, `z`, or `Z` stays pending.
pub fn vim_key(key: &VimKey, pending: &str) -> VimResult {
    let none = |pending: &str| VimResult { action: None, pending: pending.into() };
    if key.meta { return none(""); }
    let count = pending_count(pending);
    let prefix = pending.trim_start_matches(|c: char| c.is_ascii_digit());
    let ch = (key.sequence.chars().count() == 1).then(|| key.sequence.as_str()).unwrap_or("");
    if key.ctrl {
        let action = match key.name.as_str() {
            "d" => Some(VimAction::Half { dir: 1 }),
            "u" => Some(VimAction::Half { dir: -1 }),
            "f" => Some(VimAction::Page { dir: 1 }),
            "b" => Some(VimAction::Page { dir: -1 }),
            "e" => Some(VimAction::Scroll { lines: count }),
            "y" => Some(VimAction::Scroll { lines: -count }),
            "o" => Some(VimAction::Jump { dir: -1 }),
            // A terminal's Ctrl+I is Tab, and in NORMAL it is the jumplist forward.
            "i" => Some(VimAction::Jump { dir: 1 }),
            _ => None,
        };
        return VimResult { action, pending: String::new() };
    }
    if prefix == "g" {
        let action = match ch {
            "g" => Some(VimAction::Top),
            "t" => Some(if count > 1 { VimAction::Tab { to: Some((count - 1) as usize), step: None } } else { VimAction::Tab { to: None, step: Some(1) } }),
            "T" => Some(if count > 1 { VimAction::Tab { to: Some((count - 1) as usize), step: None } } else { VimAction::Tab { to: None, step: Some(-1) } }),
            _ => None,
        };
        return VimResult { action, pending: String::new() };
    }
    if prefix == "z" {
        let action = match ch {
            "R" | "o" => Some(VimAction::Folds { open: true }),
            "M" | "c" => Some(VimAction::Folds { open: false }),
            "z" => Some(VimAction::View { where_: "middle".into() }),
            _ => None,
        };
        return VimResult { action, pending: String::new() };
    }
    // ZZ is vim's write-and-quit: the chat keeps running on the server either way.
    if prefix == "Z" { return VimResult { action: (ch == "Z").then_some(VimAction::Quit), pending: String::new() }; }
    if ch.bytes().next().is_some_and(|b| (b'1'..=b'9').contains(&b)) || (ch == "0" && !pending.is_empty() && pending.bytes().all(|b| b.is_ascii_digit())) {
        return none(&format!("{pending}{ch}"));
    }
    let action = match if ch.is_empty() { key.name.as_str() } else { ch } {
        "j" | "down" => Some(VimAction::Scroll { lines: count }),
        "k" | "up" => Some(VimAction::Scroll { lines: -count }),
        "g" => return none(&format!("{pending}g")),
        "z" => return none(&format!("{pending}z")),
        "Z" => return none(&format!("{pending}Z")),
        "G" => Some(VimAction::Bottom),
        "}" | "]" => Some(VimAction::Turn { count }),
        "{" | "[" => Some(VimAction::Turn { count: -count }),
        "i" | "I" | "a" | "A" | "return" => Some(VimAction::Insert { open: None }),
        // o is vim's "open below": a new chat, straight into INSERT.
        "o" => Some(VimAction::Insert { open: Some(true) }),
        "h" => Some(VimAction::Sidebar),
        "l" => Some(VimAction::Leave),
        "q" => Some(VimAction::CloseTab),
        "tab" | "\t" => Some(VimAction::Jump { dir: 1 }),
        " " | "space" | "?" => Some(VimAction::Leader),
        ":" => Some(VimAction::Palette),
        "/" => Some(VimAction::History),
        _ => None,
    };
    VimResult { action, pending: String::new() }
}

/// The scroll that brings the next or previous turn's top to the view's top, as in `turnOffset`.
pub fn turn_offset(tops: &[i64], view_top: i64, count: i64) -> Option<i64> {
    let mut sorted = tops.to_vec();
    sorted.sort_unstable();
    if count > 0 {
        let below = sorted.into_iter().filter(|top| *top > view_top).collect::<Vec<_>>();
        below.get((count as usize).min(below.len()).saturating_sub(1)).map(|top| top - view_top)
    } else {
        let above = sorted.into_iter().filter(|top| *top < view_top).collect::<Vec<_>>();
        let index = (above.len() as i64 + count).max(0) as usize;
        above.get(index).map(|top| top - view_top)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Jump { pub y: i64 }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JumpList { pub list: Vec<Jump>, pub at: i64 }

/// Remember where a jump left, discard its forward path, and keep only the last hundred places.
pub fn push_jump(list: &[Jump], at: i64, from: i64) -> JumpList {
    let end = if at == -1 { 0 } else if at < 0 { (list.len() as i64 + at + 1).max(0) as usize } else { ((at as usize) + 1).min(list.len()) };
    let kept = &list[..end];
    let mut kept = kept.iter().copied().chain([Jump { y: from }]).collect::<Vec<_>>();
    if kept.len() > 100 { kept.drain(..kept.len() - 100); }
    let at = kept.len().saturating_sub(1) as i64;
    JumpList { list: kept, at }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key(name: &str) -> VimKey { VimKey { name: name.into(), sequence: name.into(), ctrl: false, shift: false, meta: false } }

    #[test]
    fn counts_prefixes_and_modes_come_from_pending_keys() {
        assert_eq!(vim_key(&key("j"), "5").action, Some(VimAction::Scroll { lines: 5 }));
        assert_eq!(vim_key(&key("g"), "").pending, "g");
        assert_eq!(vim_key(&key("g"), "g").action, Some(VimAction::Top));
        assert_eq!(vim_key(&VimKey { ctrl: true, ..key("u") }, "").action, Some(VimAction::Half { dir: -1 }));
        assert_eq!(vim_key(&key("Z"), "").pending, "Z");
        assert_eq!(vim_key(&key("Z"), "Z").action, Some(VimAction::Quit));
    }

    #[test]
    fn jumplist_drops_the_forward_branch_at_a_new_jump() {
        let result = push_jump(&[Jump { y: 1 }, Jump { y: 2 }, Jump { y: 3 }], 1, 8);
        assert_eq!(result.list, [Jump { y: 1 }, Jump { y: 2 }, Jump { y: 8 }]);
        assert_eq!(result.at, 2);
    }
}
