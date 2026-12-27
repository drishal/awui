//! What approving an approval card does, in one plain sentence. A harness names its request in its own
//! words, so this reads the title for the action and says nothing when it cannot tell.

/// The action a title names, without its frame: "Allow tool: read" → "read".
fn action_of(title: &str) -> String {
    let mut action = title;
    if action.as_bytes().first_chunk::<5>().is_some_and(|prefix| std::str::from_utf8(prefix).is_ok_and(|prefix| prefix.eq_ignore_ascii_case("allow"))) && action.as_bytes().get(5).is_some_and(u8::is_ascii_whitespace) {
        action = &action[5..];
    }
    if let Some((prefix, rest)) = action.split_once(':') {
        if prefix.trim_matches(crate::strings::is_js_whitespace).eq_ignore_ascii_case("tool") { action = rest; }
    }
    let trimmed = action.trim_matches(crate::strings::is_js_whitespace);
    trimmed.trim_end_matches(|c| matches!(c, '?' | '.' | '!')).trim_matches(crate::strings::is_js_whitespace).into()
}

/// The action's first word, lower-cased, cut where a separator or a camel case name turns over.
fn head(action: &str) -> String {
    let letters = action.bytes().take_while(u8::is_ascii_alphabetic).count();
    let letters = &action[..letters];
    // First `/^[A-Z]*[a-z]*/`: include an uppercase only while a lower-case letter follows.
    let mut head_end = 0;
    let mut upper_end = 0;
    for (index, c) in letters.char_indices() {
        if !c.is_ascii_uppercase() { break; }
        upper_end = index + c.len_utf8();
        if letters[upper_end..].chars().next().is_some_and(|next| next.is_ascii_lowercase()) { head_end = upper_end; }
    }
    while head_end < letters.len() && letters.as_bytes()[head_end].is_ascii_lowercase() { head_end += 1; }
    if head_end == 0 { head_end = upper_end; }
    let matched = &letters[..head_end];
    matched.to_ascii_lowercase()
}

/// The consequence line's words, or null when the title does not name a known action. An agent's own
/// wording stays unlabelled rather than guessed at.
pub fn approval_consequence(title: &str) -> Option<&'static str> {
    const KINDS: &[(&[&str], &str)] = &[
        (&["read", "view", "list", "ls", "glob", "grep", "search", "find", "cat", "open", "inspect"], "Reads files in this project"),
        (&["write", "edit", "patch", "apply", "create", "mkdir", "insert", "replace", "save", "notebook"], "Changes files in this project"),
        (&["bash", "shell", "pwsh", "run", "exec", "execute", "terminal", "command", "process", "test"], "Runs a command in this project"),
        (&["web", "fetch", "http", "browse", "curl", "download", "url", "request"], "Reaches the network from this machine"),
        (&["task", "agent", "delegate", "subagent", "spawn"], "Starts another agent to do work"),
        (&["delete", "remove", "rm", "unlink", "trash"], "Deletes files in this project"),
    ];
    let action = head(&action_of(title));
    if action.is_empty() { return None; }
    KINDS.iter().find(|(verbs, _)| verbs.contains(&action.as_str())).map(|(_, sentence)| *sentence)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_tool_a_harness_names() {
        for (title, sentence) in [
            ("Allow tool: read", "Reads files in this project"),
            ("Allow tool: bash", "Runs a command in this project"),
            ("Allow Bash?", "Runs a command in this project"),
            ("Allow pwsh?", "Runs a command in this project"),
            ("Allow Edit?", "Changes files in this project"),
            ("Allow WebFetch?", "Reaches the network from this machine"),
            ("Allow Open?", "Reads files in this project"),
            ("Run this command?", "Runs a command in this project"),
            ("Apply these file changes?", "Changes files in this project"),
        ] { assert_eq!(approval_consequence(title), Some(sentence)); }
    }

    #[test]
    fn reads_a_compound_tool_name_by_its_first_word() {
        assert_eq!(approval_consequence("Allow web_fetch?"), Some("Reaches the network from this machine"));
        assert_eq!(approval_consequence("Allow read_file?"), Some("Reads files in this project"));
        assert_eq!(approval_consequence("Allow write_file?"), Some("Changes files in this project"));
    }

    #[test]
    fn says_nothing_instead_of_guessing() {
        for title in ["Allow this?", "", "Check the deploy status", "Allow Tracker?", "Allow Ready?", "Allow rmdir?"] { assert_eq!(approval_consequence(title), None); }
    }
}
