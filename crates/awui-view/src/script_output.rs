//! A script's output (Pi's codemode) in the pieces its body draws. The server removed Pi's report header;
//! what remains is its console log, an optional failure, and one or several returned values.

use serde::{Deserialize, Serialize};

/// The log, failure, and returned values of one script.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptOutputParts {
    /// What the script printed with console.log, without the tags.
    pub console: String,
    /// Its failure message, without Pi's "Script error:" line and its list of earlier calls.
    pub error: Option<String>,
    /// What it returned, one entry per `==>` part.
    pub results: Vec<String>,
}

/// Split a script's bounded report into the pieces a card draws. An unclosed console tag is an output-bound cut,
/// so the rest of the text remains the log.
pub fn script_output_parts(text: &str) -> ScriptOutputParts {
    let mut logged = Vec::new();
    let mut rest = String::new();
    let mut at = 0;
    while let Some(found) = text[at..].find("<console_output>") {
        let start = at + found;
        let open_end = start + "<console_output>".len();
        let Some(close) = text[open_end..].find("</console_output>") else { break };
        let close = open_end + close;
        rest.push_str(&text[at..start]);
        let mut inner = &text[open_end..close];
        if inner.starts_with('\n') { inner = &inner[1..]; }
        if inner.ends_with('\n') { inner = &inner[..inner.len() - 1]; }
        logged.push(inner.to_string());
        at = close + "</console_output>".len();
        if text[at..].starts_with('\n') { at += 1; }
    }
    // `break` above means there was no closing tag. Otherwise the loop consumed every complete block.
    let unclosed = text[at..].find("<console_output>").map(|start| at + start);
    if let Some(open) = unclosed {
        rest.push_str(&text[at..open]);
        let inner = text[open + "<console_output>".len()..].strip_prefix('\n').unwrap_or(&text[open + "<console_output>".len()..]);
        logged.push(inner.into());
    } else {
        rest.push_str(&text[at..]);
    }

    let mut error = None;
    let mut results = rest;
    let trimmed_start = results.trim_start_matches(crate::strings::is_js_whitespace);
    if let Some(without_label) = trimmed_start.strip_prefix("Script error:") {
        let message = without_label.trim_start_matches([' ', '\t']).strip_prefix('\n').unwrap_or(without_label.trim_start_matches([' ', '\t']));
        // Pi's list after a failure is duplicate reporting; the calls list already says each one's status.
        let message = remove_earlier_calls(message);
        let message = message.trim_start_matches('\n');
        error = if message.is_empty() { None } else { Some(crate::strings::trim_js(message).into()) };
        results = String::new();
    }
    ScriptOutputParts {
        console: trim_newlines_end(&logged.join("\n")).into(),
        error,
        results: split_parts(&results),
    }
}

/// End of Pi's optional earlier-calls line, including its framing newlines.
/// Remove Pi's earlier-calls line and the newlines immediately before it, anywhere in the error text.
fn remove_earlier_calls(text: &str) -> String {
    let mut out = String::new();
    let mut at = 0;
    for (start, _) in text.match_indices("Tool calls made before the failure") {
        let line_start = text[..start].rfind('\n').map_or(0, |newline| newline + 1);
        let prefix = &text[at..line_start];
        out.push_str(prefix.trim_end_matches('\n'));
        let end = text[start..].find('\n').map_or(text.len(), |end| start + end + 1);
        at = end;
    }
    out.push_str(&text[at..]);
    out
}

/// Pi opens each returned value with `==> text 2/5 <==` on its own line.
fn split_parts(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut rest = text;
    loop {
        let Some((start, end)) = part_marker(rest) else {
            let part = trim_newlines_end(rest).trim_start_matches('\n');
            if !part.trim().is_empty() { parts.push(part.into()); }
            return parts;
        };
        let part = trim_newlines_end(&rest[..start]).trim_start_matches('\n');
        if !part.trim().is_empty() { parts.push(part.into()); }
        rest = &rest[end..];
    }
}

/// The byte range of one complete marker line.
fn part_marker(text: &str) -> Option<(usize, usize)> {
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let next = start + line.len();
        let bare = line.strip_suffix('\n').unwrap_or(line);
        if is_marker(bare) { return Some((start, next)); }
        start = next;
    }
    None
}

fn is_marker(line: &str) -> bool {
    let Some(rest) = line.strip_prefix("==> ") else { return false };
    let Some((kind, count)) = rest.split_once(' ') else { return false };
    if kind.is_empty() || !kind.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_') { return false; }
    let Some((left, right)) = count.split_once('/') else { return false };
    right.strip_suffix(" <==").is_some_and(|right| left.bytes().all(|byte| byte.is_ascii_digit()) && right.bytes().all(|byte| byte.is_ascii_digit()) && !left.is_empty() && !right.is_empty())
}

fn trim_newlines_end(text: &str) -> &str { text.trim_end_matches('\n') }

/// Calls shown before "Show all": the newest, which is where a running script is (`ScriptBody.tsx`).
pub const CALLS_SHOWN: usize = 8;
/// Source lines shown before "Show all"; a script a line or two longer is shown whole.
pub const SOURCE_SHOWN: usize = 10;

/// How many calls the fold hides: none when the list fits nearly all of it, else all but the newest
/// [`CALLS_SHOWN`]. Opening the fold (`all`) hides none.
pub fn hidden_calls(total: usize, all: bool) -> usize {
    if all || total <= CALLS_SHOWN + 2 { 0 } else { total - CALLS_SHOWN }
}

/// The fold button's words, exactly as the web draws them.
pub fn earlier_calls_label(hidden: usize) -> String {
    format!("Show {hidden} earlier {}", if hidden == 1 { "call" } else { "calls" })
}

/// The dropped-calls note, exactly as the web draws it.
pub fn dropped_note(dropped: usize) -> String {
    format!("{dropped} earlier {} not kept", if dropped == 1 { "call" } else { "calls" })
}

/// How many source lines are drawn: the first [`SOURCE_SHOWN`] while folded past a dozen.
pub fn source_shown(total: usize, all: bool) -> usize {
    if !all && total > SOURCE_SHOWN + 2 { SOURCE_SHOWN } else { total }
}

/// The source fold button's words, exactly as the web draws them.
pub fn source_all_label(total: usize) -> String {
    format!("Show all {total} lines")
}

/// A call's time: milliseconds where a script's quick reads live, else the span fold.
pub fn call_time(ms: f64) -> String {
    if ms < 1000.0 { format!("{}ms", ms.max(0.0).round()) } else { crate::turn_time::format_span(ms) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_the_log_returned_parts_and_failure() {
        assert_eq!(script_output_parts("<console_output>\nhi\n</console_output>\n==> text 1/2 <==\n{\"a\":1}\n==> text 2/2 <==\ndone"), ScriptOutputParts { console: "hi".into(), error: None, results: vec!["{\"a\":1}".into(), "done".into()] });
        assert_eq!(script_output_parts("just a value"), ScriptOutputParts { console: "".into(), error: None, results: vec!["just a value".into()] });
        assert_eq!(script_output_parts("Script error:\nError: boom\n\nTool calls made before the failure (they are not undone): find (error)"), ScriptOutputParts { console: "".into(), error: Some("Error: boom".into()), results: vec![] });
        assert_eq!(script_output_parts("<console_output>\nline 1\nline 2"), ScriptOutputParts { console: "line 1\nline 2".into(), error: None, results: vec![] });
    }

    #[test]
    fn preserves_result_boundaries_and_multiple_console_blocks() {
        let result = script_output_parts("before\n<console_output>\none\n</console_output>\nmiddle\n<console_output>two\n</console_output>\nafter\n");
        assert_eq!(result.console, "one\ntwo");
        assert_eq!(result.results, ["before\nmiddle\nafter"]);
        let spaced = script_output_parts(" \tScript error: \n\n Error: no\nTool calls made before the failure: read\nnext");
        assert_eq!(spaced.error.as_deref(), Some("Error: nonext"));
        assert!(spaced.results.is_empty());
    }

    #[test]
    fn folds_match_the_webs_words_and_counts() {
        // Calls: ten fit whole, eleven hide three behind the newest eight.
        assert_eq!(hidden_calls(10, false), 0);
        assert_eq!(hidden_calls(11, false), 3);
        assert_eq!(hidden_calls(11, true), 0);
        assert_eq!(earlier_calls_label(1), "Show 1 earlier call");
        assert_eq!(earlier_calls_label(3), "Show 3 earlier calls");
        assert_eq!(dropped_note(1), "1 earlier call not kept");
        assert_eq!(dropped_note(5), "5 earlier calls not kept");
        // Source: twelve show whole, thirteen fold to ten.
        assert_eq!(source_shown(12, false), 12);
        assert_eq!(source_shown(13, false), 10);
        assert_eq!(source_shown(13, true), 13);
        assert_eq!(source_all_label(13), "Show all 13 lines");
        assert_eq!(call_time(41.7), "42ms");
        assert_eq!(call_time(1204.0), crate::turn_time::format_span(1204.0));
    }
}
