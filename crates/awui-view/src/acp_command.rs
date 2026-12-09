//! A custom ACP agent's command line, for the Settings form (`src/shared/acp-command.ts`).
//! Splitting is not a shell: quote and backslash grouping preserves literal arguments, without expanding
//! variables, paths or wildcards. Joining takes a verbatim round trip. Reserved ids live here so every
//! client and the config reader agree on which ids are free.

use crate::strings::{is_js_whitespace, utf16_slice};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Harness ids awui ships, and therefore cannot give to an ACP agent.
pub const BUILT_IN_HARNESS_IDS: [&str; 11] = ["pi", "omp", "hermes", "claude", "codex", "opencode", "grok", "dsh", "awui", "fake", "fake-b"];

/// A command and its literal arguments, or the form's explanation for refusing the line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandParts {
    pub command: String,
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

fn error(message: &str) -> CommandParts { CommandParts { command: String::new(), args: Vec::new(), error: Some(message.into()) } }

fn assignment(word: &str) -> bool {
    let bytes = word.as_bytes();
    let Some(equal) = bytes.iter().position(|b| *b == b'=') else { return false; };
    if equal == 0 || !(bytes[0].is_ascii_alphabetic() || bytes[0] == b'_') { return false; }
    bytes[1..equal].iter().all(|b| b.is_ascii_alphanumeric() || *b == b'_')
}

/// Posix-style quotes used as grouping only, never shell expansion.
pub fn split_command_line(text: &str) -> CommandParts {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut open = false;
    let mut quoted = false;
    let mut escape = false;
    let mut quote = None;
    let finish = |words: &mut Vec<String>, word: &mut String, open: &mut bool, quoted: &mut bool| {
        if words.is_empty() && assignment(word) { return Some(error("Put variables in the environment fields. Enter only the program and its arguments")); }
        if *open { words.push(std::mem::take(word)); }
        *open = false;
        *quoted = false;
        None
    };
    for c in text.chars() {
        if escape {
            word.push(c);
            escape = false;
            continue;
        }
        if c == '\\' && quote != Some('\'') {
            escape = true;
            continue;
        }
        if let Some(current) = quote {
            if c == current { quote = None; } else { word.push(c); }
            continue;
        }
        if c == '\'' || c == '"' {
            quote = Some(c);
            open = true;
            quoted = true;
            continue;
        }
        // Separators matter only at a real token boundary. Quoted and escaped punctuation is literal.
        if matches!(c, '|' | ';' | '&' | '`' | '<' | '>') && !quoted { return error("Use one program. Put pipes or chained commands in a terminal"); }
        if is_js_whitespace(c) {
            if let Some(problem) = finish(&mut words, &mut word, &mut open, &mut quoted) { return problem; }
            continue;
        }
        word.push(c);
        open = true;
        quoted = false;
    }
    if quote.is_some() { return error("An argument has an unclosed quote"); }
    if escape { return error("An argument has an unfinished escape"); }
    if let Some(problem) = finish(&mut words, &mut word, &mut open, &mut quoted) { return problem; }
    if words.is_empty() { return error("Enter one program and its arguments"); }
    let args = words.split_off(1);
    CommandParts { command: words.remove(0), args, error: None }
}

fn ordinary_part(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'@' | b'%' | b'+' | b'=' | b':' | b',' | b'.' | b'/' | b'~' | b'^' | b'-'))
}

fn command_part(text: &str) -> String {
    if ordinary_part(text) { return text.into(); }
    let escaped = text.chars().map(|c| if matches!(c, '\\' | '"' | '$' | '`') { format!("\\{c}") } else { c.to_string() }).collect::<String>();
    format!("\"{escaped}\"")
}

/// Join the same program and arguments that `split_command_line` returns.
pub fn join_command_line(command: &str, args: &[String]) -> String {
    if command.is_empty() { return String::new(); }
    std::iter::once(command).chain(args.iter().map(String::as_str)).map(command_part).collect::<Vec<_>>().join(" ")
}

/// `^[a-z0-9][a-z0-9-]{0,31}$` (`ACP_AGENT_ID`), as the config reader spells it.
pub fn is_acp_agent_id(id: &str) -> bool {
    let length = id.encode_utf16().count();
    let bytes = id.as_bytes();
    !id.is_empty() && length <= 32 && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes.iter().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

/// A unique config.yml id from the executable; the display name does not change its command.
/// Exhaustion is `None`, matching JavaScript's thrown error at the module's pure boundary.
pub fn slug_for(command: &str, name: &str, taken: &BTreeMap<String, bool>) -> Option<String> {
    let raw = command.split(['\\', '/']).last().unwrap_or(name);
    let folded: String = raw.to_lowercase().chars().map(|c| if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' { c } else { '-' }).collect();
    let base = utf16_slice(folded.trim_matches('-'), 0, 32).trim_end_matches('-').to_string();
    let base = if base.is_empty() { "agent".to_string() } else { base };
    let available = |id: &str| is_acp_agent_id(id) && !BUILT_IN_HARNESS_IDS.contains(&id) && !taken.contains_key(id);
    if available(&base) { return Some(base); }
    for suffix in 2..=1000 {
        let ending = format!("-{suffix}");
        let head = utf16_slice(&base, 0, 32 - ending.len());
        let id = format!("{}{ending}", head.trim_end_matches('-'));
        if available(&id) { return Some(id); }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn taken(ids: &[&str]) -> BTreeMap<String, bool> { ids.iter().map(|id| (id.to_string(), true)).collect() }
    fn parts(command: &str, args: &[&str]) -> CommandParts { CommandParts { command: command.into(), args: args.iter().map(|arg| arg.to_string()).collect(), error: None } }

    #[test]
    fn splits_arguments_without_expanding_the_shell() {
        assert_eq!(split_command_line("gemini --acp --name \"a name\" --literal '$HOME'"), parts("gemini", &["--acp", "--name", "a name", "--literal", "$HOME"]));
        assert_eq!(split_command_line("tool --path ~/scratch"), parts("tool", &["--path", "~/scratch"]));
        assert_eq!(split_command_line("~/bin/agent --acp"), parts("~/bin/agent", &["--acp"]));
        assert_eq!(split_command_line("tool \"a\\\"b\" 'c d' e\\ f \"\""), parts("tool", &["a\"b", "c d", "e f", ""]));
    }

    #[test]
    fn preserves_a_literal_assignment_argument_in_a_round_trip() {
        assert_eq!(split_command_line("tool NAME=value"), parts("tool", &["NAME=value"]));
        assert_eq!(split_command_line(&join_command_line("tool", &["NAME=value".into()])), parts("tool", &["NAME=value"]));
        assert_eq!(split_command_line("tool \\NAME\\=\\value"), parts("tool", &["NAME=value"]));
    }

    #[test]
    fn keeps_an_empty_quoted_argument_and_does_not_split_escaped_punctuation() {
        assert_eq!(split_command_line("tool --name= --description ''"), parts("tool", &["--name=", "--description", ""]));
        assert_eq!(split_command_line("tool foo\\;bar"), parts("tool", &["foo;bar"]));
    }

    #[test]
    fn reports_an_unfinished_quote_or_escape() {
        assert_eq!(split_command_line("tool 'unfinished").error.as_deref(), Some("An argument has an unclosed quote"));
        assert_eq!(split_command_line("tool \"unfinished").error.as_deref(), Some("An argument has an unclosed quote"));
        assert_eq!(split_command_line("tool trailing\\").error.as_deref(), Some("An argument has an unfinished escape"));
        assert_eq!(split_command_line("   ").error.as_deref(), Some("Enter one program and its arguments"));
    }

    #[test]
    fn refuses_shell_syntax_which_would_run_more_than_one_program() {
        for line in ["FOO=bar gemini --acp", "gemini --acp | next", "gemini --acp && next", "gemini --acp; next"] {
            let message = split_command_line(line).error.unwrap();
            assert!(message.contains("Use one program") || message.contains("environment fields"));
        }
    }

    #[test]
    fn joins_and_splits_the_same_arguments() {
        for (command, args) in [("gemini", vec!["--acp"]), ("~/bin/my agent", vec!["--acp", "a name", "$HOME", "a'b", "a\"b", "a\\b", ""]), ("kimi", vec!["acp", "--literal", "*", "x;y", "a&&b"])] {
            let args: Vec<String> = args.into_iter().map(str::to_string).collect();
            assert_eq!(split_command_line(&join_command_line(command, &args)), CommandParts { command: command.into(), args, error: None });
        }
        assert_eq!(join_command_line("gemini", &["--acp".into(), "$HOME".into(), "a name".into()]), "gemini --acp \"\\$HOME\" \"a name\"");
        assert_eq!(join_command_line("", &["--acp".into()]), "");
    }

    #[test]
    fn makes_an_unused_bounded_harness_slug() {
        assert_eq!(slug_for("gemini", "Gemini CLI", &taken(&[])).as_deref(), Some("gemini"));
        assert_eq!(slug_for("gemini", "Gemini CLI", &taken(&["gemini"])).as_deref(), Some("gemini-2"));
        assert_eq!(slug_for("codex", "Codex", &taken(&[])).as_deref(), Some("codex-2"));
        assert_eq!(slug_for("pi", "Pi", &taken(&["pi-2"])).as_deref(), Some("pi-3"));
        assert_eq!(slug_for("✨", "✨", &taken(&[])).as_deref(), Some("agent"));
        assert_eq!(slug_for("✨", "✨", &taken(&["agent"])).as_deref(), Some("agent-2"));
        assert_eq!(slug_for("./a-very-long-command-name-for-an-agent", "Name", &taken(&[])).as_deref(), Some("a-very-long-command-name-for-an"));
        assert_eq!(slug_for("a-very-long-command-name-for-an-agent", "Name", &taken(&["a-very-long-command-name-for-an"])).as_deref(), Some("a-very-long-command-name-for-a-2"));
        assert_eq!(slug_for("a-very-long-command-name-for-an-agent", "Name", &taken(&["a-very-long-command-name-for-an", "a-very-long-command-name-for-a-2"])).as_deref(), Some("a-very-long-command-name-for-a-3"));
        assert_eq!(slug_for("GEMINI", "Gemini", &taken(&["gemini"])).as_deref(), Some("gemini-2"));
        assert_eq!(slug_for("codex-acp", "Codex", &taken(&[])).as_deref(), Some("codex-acp"));
    }

    #[test]
    fn returns_none_only_after_every_numeric_suffix_is_exhausted() {
        assert_eq!(slug_for("tool", "Tool", &taken(&["tool-2"])).as_deref(), Some("tool"));
        let mut all = vec!["tool".to_string()];
        all.extend((2..=1000).map(|n| format!("tool-{n}")));
        assert_eq!(slug_for("tool", "Tool", &all.iter().map(|id| (id.clone(), true)).collect()), None);
    }
}
