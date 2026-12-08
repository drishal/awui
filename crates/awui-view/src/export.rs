//! A whole chat as Markdown, ported from `src/web/export.ts`. Prompts, tool
//! names, edit diffs, errors, and answers survive; thoughts and tool output do
//! not. The timestamp is supplied already locale-formatted because native hosts
//! do not inherit the browser's Date locale. Blob/URL download remains a client effect.

use crate::strings::{trim_js_end, utf16_slice};
use crate::chat_state::ChatState;
use crate::turns::{build_turns, count_summary, work_counts, ChatItem, ChangeLines, ToolItem};
use crate::words::{js_number_to_string, relative_path};

/// A fence longer than every backtick run in the text, so embedded code cannot close it.
fn fence(text: &str, lang: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in text.chars() {
        if c == '`' { run += 1; longest = longest.max(run); }
        else { run = 0; }
    }
    longest = longest.max(2);
    let f = "`".repeat(longest + 1);
    format!("{f}{lang}\n{text}\n{f}")
}

fn diff_lines(diff: &ChangeLines) -> String {
    diff.extra.get("lines").and_then(serde_json::Value::as_array).map(Vec::as_slice).unwrap_or_default().iter().map(|line| match line["kind"].as_str().unwrap_or_default() {
        "hunk" | "gap" => format!("{} {}", if line["kind"].as_str() == Some("hunk") { "@@" } else { "…" }, line["text"].as_str().unwrap_or_default()).trim_end().to_string(),
        "add" => format!("+{}", line["text"].as_str().unwrap_or_default()),
        "del" => format!("-{}", line["text"].as_str().unwrap_or_default()),
        _ => format!(" {}", line["text"].as_str().unwrap_or_default()),
    }).collect::<Vec<_>>().join("\n")
}

/// One tool line plus its indented edit or write diff.
fn tool_lines(tool: &ToolItem, workspace: &str) -> Vec<String> {
    let target = if tool.summary.is_empty() { String::new() } else { format!(" {}", relative_path(&tool.summary, workspace)) };
    let failed = if tool.status == "error" { " (failed)" } else { "" };
    let mut out = vec![format!("- `{}`{target}{failed}", tool.name)];
    if matches!(tool.category.as_str(), "edit" | "write") && tool.diff.is_some() {
        let body = diff_lines(tool.diff.as_ref().expect("a diff is checked above"));
        let fenced = fence(&body, "diff").lines().map(|line| format!("  {line}")).collect::<Vec<_>>().join("\n");
        out.extend([String::new(), fenced, String::new()]);
    }
    out
}

/// Turn a snapshot into its Markdown report. `exported` is the caller's `toLocaleString()` text.
pub fn chat_markdown(chat: &ChatState, harness_name: &str, exported: &str) -> String {
    let title = chat["title"].as_str().unwrap_or_default();
    let workspace = chat["workspace"]["path"].as_str().unwrap_or_default();
    let model = chat["config"]["model"].as_str();
    let items = serde_json::from_value(chat["items"].clone()).expect("a snapshot has normalized chat items");
    let status = serde_json::from_value(chat["status"].clone()).expect("a snapshot has a known chat status");
    let turns = build_turns(items, status, chat["runStartedAt"].as_f64());
    let mut out = vec![format!("# {}", if title.is_empty() { "Chat" } else { title }), String::new()];
    out.push(format!("- Harness: {harness_name}{}", model.map_or_else(String::new, |model| format!(" · {model}"))));
    out.push(format!("- Project: `{workspace}`"));
    if let Some(session) = chat["sessionId"].as_str() { out.push(format!("- Session: `{session}`")); }
    out.extend([format!("- Exported: {exported}"), String::new()]);
    for turn in turns {
        let Some(prompt) = &turn.prompt else { continue; };
        out.extend(["---".into(), String::new(), "## You".into(), String::new(), prompt.text.clone()]);
        let images = prompt.image_count.or_else(|| prompt.images.as_ref().map(|images| images.len() as f64)).unwrap_or(0.0);
        if images > 0.0 { out.extend([String::new(), format!("_{} {} attached_", js_number_to_string(images), if images == 1.0 { "image" } else { "images" })]); }
        out.push(String::new());
        let write = |items: &[ChatItem], out: &mut Vec<String>| {
            let tools = items.iter().filter(|item| matches!(item, ChatItem::Tool(_))).collect::<Vec<_>>();
            if tools.is_empty() { return; }
            out.extend([format!("### Work · {}", count_summary(&work_counts(items))), String::new()]);
            for tool in tools {
                if let ChatItem::Tool(tool) = tool { out.extend(tool_lines(tool, workspace)); }
            }
            out.push(String::new());
        };
        write(&turn.process, &mut out);
        for error in turn.errors { out.extend([format!("> **Error:** {}", error.text), String::new()]); }
        if let Some(answer) = turn.answer && !answer.text.is_empty() { out.extend([format!("## {harness_name}"), String::new(), answer.text, String::new()]); }
        write(&turn.work_after, &mut out);
    }
    // The web coalesces three or more blank line separators into one empty line.
    let mut joined = out.join("\n");
    while joined.contains("\n\n\n") { joined = joined.replace("\n\n\n", "\n\n"); }
    format!("{}\n", trim_js_end(&joined))
}

/// A `.md` filename: lowercase Unicode letters/numbers joined by dashes, cut at 60 UTF-16 units.
pub fn export_file_name(title: &str) -> String {
    let lower = title.chars().flat_map(char::to_lowercase).collect::<String>();
    let mut slug = String::new();
    let mut separator = false;
    for c in lower.chars() {
        if c.is_alphabetic() || is_js_number(c) {
            if separator && !slug.is_empty() { slug.push('-'); }
            slug.push(c);
            separator = false;
        } else { separator = true; }
    }
    let slug = utf16_slice(&slug.trim_matches('-').to_string(), 0, 60);
    format!("{}.md", if slug.is_empty() { "chat" } else { &slug })
}

/// JavaScript's `\p{Number}`: decimal digits plus ordinal and other numbers, not only `Nd`.
fn is_js_number(c: char) -> bool { c.is_numeric() }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_file_after_the_title() {
        assert_eq!(export_file_name("Fix: the build (again)!"), "fix-the-build-again.md");
        assert_eq!(export_file_name("…"), "chat.md");
        assert_eq!(export_file_name("読む 123 🎉"), "読む-123.md");
        assert_eq!(export_file_name("Ⅻ"), "ⅻ.md");
        assert_eq!(export_file_name("x".repeat(61).as_str()), format!("{}.md", "x".repeat(60)));
    }

    #[test]
    fn an_edit_diff_uses_a_fence_longer_than_its_ticks() {
        assert!(fence("text\n``\n", "diff")== "```diff\ntext\n``\n\n```");
    }
}
