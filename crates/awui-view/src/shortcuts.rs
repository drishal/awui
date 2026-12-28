//! The web's whole shortcut table and pure keyboard rules, ported from `src/web/shortcuts.ts`.
//! The browser supplies platform and whether an event target is inside an editor/dialog;
//! no navigator or DOM access survives in this pure module.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Shortcut { pub id: &'static str, pub keys: &'static [&'static str], pub label: &'static str }
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShortcutGroup { pub title: &'static str, pub items: &'static [Shortcut] }

pub const SHORTCUTS: &[ShortcutGroup] = &[
    ShortcutGroup { title: "Anywhere", items: &[
        Shortcut { id: "palette", keys: &["Mod+K"], label: "Commands, sessions, models, and settings" },
        Shortcut { id: "new", keys: &["Mod+N"], label: "New chat" },
        Shortcut { id: "shortcuts", keys: &["?", "Mod+/"], label: "These shortcuts" },
        Shortcut { id: "history-search", keys: &["Mod+Shift+H"], label: "Browse sessions and search every chat" },
        Shortcut { id: "search", keys: &["Mod+Shift+F"], label: "Search in project" },
        Shortcut { id: "goto-file", keys: &["Mod+P"], label: "Go to file in the file viewer" },
        Shortcut { id: "find", keys: &["Mod+F"], label: "Find in this chat" },
        Shortcut { id: "back", keys: &["Mod+["], label: "Back to the previous chat" },
        Shortcut { id: "forward", keys: &["Mod+]"], label: "Forward to the next chat" },
        Shortcut { id: "close-tab", keys: &["Mod+W"], label: "Close the shown tab (in the desktop or installed app; a browser keeps its own)" },
        Shortcut { id: "reopen", keys: &["Alt+Shift+T"], label: "Reopen the last closed tab" },
        Shortcut { id: "undo-mark", keys: &["Mod+Z"], label: "Undo a pin, archive, or snooze (while its toast shows)" },
        Shortcut { id: "close", keys: &["Esc"], label: "Close a dialog, menu, or panel" },
    ] },
    ShortcutGroup { title: "Composer", items: &[
        Shortcut { id: "send", keys: &["Enter"], label: "Send (while the agent works: steer)" },
        Shortcut { id: "newline", keys: &["Shift+Enter"], label: "New line (in a list: the next item)" },
        Shortcut { id: "send-new", keys: &["Mod+Alt+Enter"], label: "Send, then start a new chat in a tab" },
        Shortcut { id: "then", keys: &["Mod+Shift+Enter"], label: "While a run goes: send this once it is over (the chain)" },
        Shortcut { id: "indent", keys: &["Tab", "Shift+Tab"], label: "Indent or outdent a list item" },
        Shortcut { id: "recall", keys: &["↑", "↓"], label: "Recall the prompts sent in this chat" },
        Shortcut { id: "dictate", keys: &["Mod+Shift+D"], label: "Dictate into the draft (Esc discards)" },
        Shortcut { id: "stash", keys: &["Alt+S"], label: "Stash the draft for later" },
        Shortcut { id: "commands", keys: &["/"], label: "The harness's commands (at the start)" },
        Shortcut { id: "skills", keys: &["$"], label: "The harness's skills (at the start)" },
        Shortcut { id: "mention", keys: &["@"], label: "Mention a project file" },
        Shortcut { id: "prompts", keys: &["#"], label: "Put in a saved prompt (at the start)" },
        Shortcut { id: "blank", keys: &["Tab", "Shift+Tab"], label: "Next or previous blank of a saved prompt" },
    ] },
    ShortcutGroup { title: "Conversation", items: &[
        Shortcut { id: "find-next", keys: &["Enter", "Shift+Enter"], label: "Next or previous match (in Find)" },
        Shortcut { id: "edit-save", keys: &["Mod+Enter"], label: "Save an edited message, or a review comment" },
        Shortcut { id: "answer", keys: &["1–9"], label: "Pick an answer to the agent's question" },
        Shortcut { id: "answer-move", keys: &["↑", "↓"], label: "Move between an approval's buttons" },
        Shortcut { id: "new-tab", keys: &["Mod+Click"], label: "Open a session in a new tab" },
    ] },
    ShortcutGroup { title: "Tabs and lists", items: &[
        Shortcut { id: "tab-move", keys: &["←", "→", "Home", "End"], label: "Move between tabs" },
        Shortcut { id: "tab-reorder", keys: &["Alt+Shift+←", "Alt+Shift+→"], label: "Move the focused tab left or right (inside its group, pinned or not)" },
        Shortcut { id: "tab-close", keys: &["Delete"], label: "Close the focused tab (a pinned one stays)" },
        Shortcut { id: "header-reorder", keys: &["Alt+Shift+←", "Alt+Shift+→"], label: "Move the focused header icon left or right (or drag it; the palette resets the order)" },
        Shortcut { id: "list-move", keys: &["↑", "↓"], label: "Move in a picker or search's results" },
        Shortcut { id: "list-pick", keys: &["Enter"], label: "Pick the highlighted result" },
        Shortcut { id: "search-open", keys: &["Alt+Enter"], label: "Open a project search result in the file viewer" },
        Shortcut { id: "session-move", keys: &["Alt+↑", "Alt+↓"], label: "Move a sidebar session up or down inside its date section" },
    ] },
];

/// An owned group suitable for native clients and filtered results.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutGroupView { pub title: String, pub items: Vec<ShortcutView> }
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutView { pub id: String, pub keys: Vec<String>, pub label: String }
impl From<&Shortcut> for ShortcutView {
    fn from(item: &Shortcut) -> Self {
        Self { id: item.id.into(), keys: item.keys.iter().map(|key| (*key).into()).collect(), label: item.label.into() }
    }
}
impl From<&ShortcutGroup> for ShortcutGroupView {
    fn from(group: &ShortcutGroup) -> Self {
        Self { title: group.title.into(), items: group.items.iter().map(Into::into).collect() }
    }
}
/// The table as an owned view, while its definition stays in static data.
pub fn shortcuts() -> Vec<ShortcutGroupView> { SHORTCUTS.iter().map(Into::into).collect() }

/// A navigator's platform string, supplied by the caller rather than read globally.
pub fn on_mac(platform: &str) -> bool { ["Mac", "iPhone", "iPad"].iter().any(|word| platform.contains(word)) }
/// Ctrl is always Mod; Meta joins it only on a Mac.
pub fn is_mod_key(ctrl_key: bool, meta_key: bool, mac: bool) -> bool { ctrl_key || (mac && meta_key) }

/// One key combination as the keycaps to draw on the caller's platform.
pub fn key_caps(combo: &str, mac: bool) -> Vec<String> {
    // A `+` after a joiner is the key itself ("Mod++"), as a lone `+` is.
    let parts = if combo == "+" { vec!["+"] } else if let Some(held) = combo.strip_suffix("++") { held.split('+').chain(["+"]).collect() } else { combo.split('+').collect() };
    parts.into_iter().map(|part| match (mac, part) {
        (true, "Mod") => "⌘", (true, "Alt") => "⌥", (true, "Shift") => "⇧", (true, "Enter") => "↩", (true, "Esc") => "esc",
        (false, "Mod") => "Ctrl", (_, part) => part,
    }.into()).collect()
}
pub fn key_hint(combo: &str, mac: bool) -> String { key_caps(combo, mac).join(if mac { "" } else { "+" }) }

/// The first key of an id's shortcut, for the command palette.
pub fn shortcut_hint(id: &str, mac: bool) -> String {
    SHORTCUTS.iter().flat_map(|group| group.items.iter()).find(|shortcut| shortcut.id == id).and_then(|shortcut| shortcut.keys.first()).map_or_else(String::new, |key| key_hint(key, mac))
}

fn matches(shortcut: &Shortcut, words: &[&str], mac: bool) -> bool {
    let haystack = format!("{} {}", shortcut.label, shortcut.keys.iter().map(|key| format!("{key} {}", key_hint(key, mac))).collect::<Vec<_>>().join(" ")).to_lowercase();
    words.iter().all(|word| haystack.contains(word))
}
/// Filter the table without losing group order. An empty query returns the whole table as owned views.
pub fn filter_shortcuts(query: &str, mac: bool) -> Vec<ShortcutGroupView> {
    filter_shortcut_groups(SHORTCUTS, query, mac)
}

/// Apply the shared filter to a client's own shortcut groups.
pub fn filter_shortcut_groups(groups: &[ShortcutGroup], query: &str, mac: bool) -> Vec<ShortcutGroupView> {
    let query = query.trim().to_lowercase();
    if query.is_empty() { return groups.iter().map(Into::into).collect(); }
    let words = query.split_whitespace().collect::<Vec<_>>();
    groups.iter().filter_map(|group| {
        let items = group.items.iter().filter(|shortcut| matches(shortcut, &words, mac)).copied().collect::<Vec<_>>();
        (!items.is_empty()).then_some(ShortcutGroupView { title: group.title.into(), items: items.iter().map(Into::into).collect() })
    }).collect()
}

/// Split whole groups into two near-equal-height stacks, keeping their order.
pub fn balance_columns(groups: &[ShortcutGroupView]) -> (Vec<ShortcutGroupView>, Vec<ShortcutGroupView>) {
    let size = |group: &ShortcutGroupView| group.items.len() + 2;
    let total = groups.iter().map(size).sum::<usize>();
    let mut left = Vec::new();
    let mut height = 0;
    for (index, group) in groups.iter().enumerate() {
        let fits = (total as f64 / 2.0 - (height + size(group)) as f64).abs() <= (total as f64 / 2.0 - height as f64).abs();
        if left.len() == index && fits { left.push(group.clone()); height += size(group); } else { break; }
    }
    if left.is_empty() && !groups.is_empty() { left.push(groups[0].clone()); }
    let right = groups[left.len()..].to_vec();
    (left, right)
}

/// The sheet opens on Mod+/ anywhere, or ? outside a text-editing/dialog target.
pub fn is_shortcuts_key(key: &str, ctrl_key: bool, meta_key: bool, alt_key: bool, in_shortcuts_excluded_target: bool, mac: bool) -> bool {
    if is_mod_key(ctrl_key, meta_key, mac) && !alt_key && key == "/" { return true; }
    if key != "?" || ctrl_key || meta_key || alt_key { return false; }
    !in_shortcuts_excluded_target
}
/// A new-chat chord: Mod+N outside a text box, never with Alt or Shift.
pub fn is_new_chat_key(code: &str, ctrl_key: bool, meta_key: bool, alt_key: bool, shift_key: bool, in_text_target: bool, mac: bool) -> bool {
    is_mod_key(ctrl_key, meta_key, mac) && !alt_key && !shift_key && code == "KeyN" && !in_text_target
}
/// Mod+[ goes back; Mod+] goes forward. Other keys do nothing.
pub fn tab_step(code: &str, ctrl_key: bool, meta_key: bool, alt_key: bool, shift_key: bool, mac: bool) -> i8 {
    if !is_mod_key(ctrl_key, meta_key, mac) || alt_key || shift_key { return 0; }
    match code { "BracketLeft" => -1, "BracketRight" => 1, _ => 0 }
}
/// Mod+Shift+D starts or stops dictation; Alt never joins and only the primary modifier counts.
pub fn is_dictate_key(code: &str, ctrl_key: bool, meta_key: bool, alt_key: bool, shift_key: bool, mac: bool) -> bool {
    is_mod_key(ctrl_key, meta_key, mac) && shift_key && !alt_key && code == "KeyD"
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn writes_keys_for_both_platforms() {
        assert_eq!(key_caps("Mod+Shift+F", false), ["Ctrl", "Shift", "F"]);
        assert_eq!(key_caps("Mod+Shift+F", true), ["⌘", "⇧", "F"]);
        assert_eq!(key_hint("Alt+Shift+T", false), "Alt+Shift+T");
        assert_eq!(key_hint("Alt+Shift+T", true), "⌥⇧T");
        assert_eq!(key_caps("+", false), ["+"]);
        assert_eq!(key_caps("Mod++", false), ["Ctrl", "+"]);
        assert_eq!(key_hint("Mod++", true), "⌘+");
    }

    #[test]
    fn hints_come_from_the_same_unique_id_table() {
        assert_eq!(shortcut_hint("search", false), "Ctrl+Shift+F");
        assert_eq!(shortcut_hint("palette", true), "⌘K");
        assert_eq!(shortcut_hint("nothing", false), "");
        let ids = SHORTCUTS.iter().flat_map(|group| group.items.iter().map(|item| item.id)).collect::<Vec<_>>();
        assert_eq!(ids.len(), ids.iter().collect::<HashSet<_>>().len());
    }

    #[test]
    fn filters_words_and_keys_then_balances_whole_groups() {
        assert_eq!(filter_shortcuts("stash", false).len(), 1);
        assert_eq!(filter_shortcuts("stash", false)[0].items[0].id, "stash");
        assert!(filter_shortcuts("ctrl+shift+f", false).iter().flat_map(|group| group.items.iter()).any(|item| item.id == "search"));
        assert!(filter_shortcuts("zzz", false).is_empty());
        assert_eq!(filter_shortcuts("", false), shortcuts());
        let (left, right) = balance_columns(&shortcuts());
        assert_eq!([left.clone(), right.clone()].concat(), shortcuts());
        let size = |groups: &[ShortcutGroupView]| groups.iter().map(|group| group.items.len() + 2).sum::<usize>();
        assert!((size(&left) as isize - size(&right) as isize).abs() as usize <= SHORTCUTS.iter().map(|group| group.items.len() + 2).max().unwrap());
        assert_eq!(balance_columns(&shortcuts()[..1]).1, []);
    }

    #[test]
    fn shortcuts_and_new_chat_respect_modifiers_and_editing_targets() {
        assert!(is_shortcuts_key("?", false, false, false, false, false));
        assert!(!is_shortcuts_key("?", false, false, false, true, false));
        assert!(is_shortcuts_key("/", true, false, false, true, false));
        assert!(!is_shortcuts_key("/", false, true, false, false, false));
        assert!(is_shortcuts_key("/", false, true, false, false, true));
        assert!(!is_shortcuts_key("?", true, false, false, false, false));
        assert!(!is_shortcuts_key("/", false, false, false, false, false));
        assert!(is_new_chat_key("KeyN", true, false, false, false, false, false));
        assert!(!is_new_chat_key("KeyN", false, true, false, false, false, false));
        assert!(is_new_chat_key("KeyN", false, true, false, false, false, true));
        assert!(!is_new_chat_key("KeyN", true, false, false, false, true, false));
        assert!(!is_new_chat_key("KeyN", true, false, false, true, false, false));
        assert!(!is_new_chat_key("KeyN", true, false, true, false, false, false));
    }

    #[test]
    fn mod_and_tab_chords_never_take_super_off_a_mac() {
        assert!(is_mod_key(true, false, false));
        assert!(!is_mod_key(false, true, false));
        assert!(is_mod_key(true, true, false));
        assert!(is_mod_key(false, true, true));
        assert!(is_mod_key(true, false, true));
        assert!(!is_mod_key(false, false, true));
        assert_eq!(tab_step("BracketLeft", true, false, false, false, false), -1);
        assert_eq!(tab_step("BracketRight", true, false, false, false, false), 1);
        assert_eq!(tab_step("BracketLeft", false, true, false, false, false), 0);
        assert_eq!(tab_step("BracketLeft", true, false, false, false, true), -1);
        assert_eq!(tab_step("KeyN", true, false, false, false, false), 0);
    }
}
