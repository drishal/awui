//! One turn as compact Markdown for an issue or PR, ported from `src/web/turn-markdown.ts`.
//! Thinking, tool output, and diffs never enter the copied text. Bounds use JavaScript's UTF-16 units.

use crate::session_groups::trim_js;
use crate::strings::utf16_slice;
use crate::turns::{AssistantItem, ChatItem, ToolItem, Turn, says_something, tool_label};
use crate::words::{js_number_to_string, relative_path};

pub const TURN_MARKDOWN_MAX: usize = 200_000;
const TARGET_MAX: usize = 200;

/// Inline code cannot be closed by a backtick in its content: choose a longer fence.
fn inline_code(text: &str) -> String {
    let mut longest = 0;
    let mut ticks = 0;
    for c in text.chars() {
        if c == '`' { ticks += 1; longest = longest.max(ticks); } else { ticks = 0; }
    }
    let fence = "`".repeat(longest + 1);
    if text.starts_with('`') || text.ends_with('`') { format!("{fence} {text} {fence}") } else { format!("{fence}{text}{fence}") }
}

/// One tool call as a list line, including its line totals and unfinished or failed state.
pub fn tool_line(tool: &ToolItem, workspace: &str) -> String {
    let label = match tool.category.as_str() {
        "read" => "Read".into(), "search" => "Search".into(), "edit" => "Edit".into(), "write" => "Write".into(),
        "command" => "Run".into(), "web" => "Web".into(), "agent" => "Agent".into(), _ => tool_label(&tool.name),
    };
    let target = tool.summary.split_whitespace().collect::<Vec<_>>().join(" ");
    let target = if tool.category != "command" { relative_path(&target, workspace).into_owned() } else { target };
    let target = if target.encode_utf16().count() > TARGET_MAX { format!("{}…", utf16_slice(&target, 0, TARGET_MAX - 1)) } else { target };
    let stat = matches!(tool.category.as_str(), "edit" | "write").then(|| tool.diff_stat.as_ref().or(tool.diff.as_ref())).flatten();
    let lines = stat.filter(|stat| stat.added + stat.removed > 0.0).map_or_else(String::new, |stat| format!(" (+{} −{})", js_number_to_string(stat.added), js_number_to_string(stat.removed)));
    let state = if tool.status == "error" { " (failed)" } else if tool.status == "running" { " (still running)" } else { "" };
    let target = if target.is_empty() { String::new() } else { format!(" {}", inline_code(&target)) };
    format!("- **{label}**{target}{lines}{state}")
}

/// Group adjacent calls into lists and keep spoken replies as paragraphs between them.
fn work_blocks(items: &[ChatItem], workspace: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut list = Vec::<String>::new();
    let flush = |blocks: &mut Vec<String>, list: &mut Vec<String>| {
        if !list.is_empty() { blocks.push(list.join("\n")); }
        list.clear();
    };
    for item in items {
        match item {
            ChatItem::Tool(tool) => list.push(tool_line(tool, workspace)),
            ChatItem::Assistant(AssistantItem { text, .. }) if says_something(text) => {
                flush(&mut blocks, &mut list);
                blocks.push(trim_js(text).into());
            }
            _ => {}
        }
    }
    flush(&mut blocks, &mut list);
    blocks
}

/// Write the prompt, work before the answer, answer, errors, and work after the answer in order.
pub fn turn_markdown(turn: &Turn, workspace: &str) -> String {
    let mut out = Vec::new();
    if let Some(prompt) = &turn.prompt {
        out.push("## Prompt".into());
        out.push(prompt.text.clone());
        let images = prompt.image_count.or_else(|| prompt.images.as_ref().map(|images| images.len() as f64)).unwrap_or(0.0);
        if images > 0.0 { out.push(format!("_{} {} attached_", js_number_to_string(images), if images == 1.0 { "image" } else { "images" })); }
    }
    let work = work_blocks(&turn.process, workspace);
    if !work.is_empty() { out.push("## Work".into()); out.extend(work); }
    for error in &turn.errors { out.push(format!("> **Error:** {}", error.text)); }
    if let Some(answer) = &turn.answer && !answer.text.is_empty() { out.push("## Answer".into()); out.push(answer.text.clone()); }
    let after = work_blocks(&turn.work_after, workspace);
    if !after.is_empty() { out.push("## Work after the answer".into()); out.extend(after); }
    let joined = out.join("\n\n");
    let mut text = format!("{}\n", joined.trim_end());
    if text.encode_utf16().count() > TURN_MARKDOWN_MAX {
        let units = text.encode_utf16().collect::<Vec<_>>();
        let mut end = TURN_MARKDOWN_MAX;
        if matches!(units[end - 1], 0xd800..=0xdbff) { end -= 1; }
        let head = String::from_utf16_lossy(&units[..end]);
        text = format!("{head}\n\n_(cut: this turn is longer than {} KB)_\n", TURN_MARKDOWN_MAX / 1000);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::turns::{ChatStatus, build_turns};
    use serde_json::{Value, json};

    fn item(value: Value) -> ChatItem { serde_json::from_value(value).unwrap() }
    fn user(text: &str) -> ChatItem { item(json!({"kind":"user","id":"u1","text":text})) }
    fn say(id: &str, text: &str, thinking: &str) -> ChatItem { item(json!({"kind":"assistant","id":id,"text":text,"thinking":thinking,"streaming":false})) }
    fn tool(category: &str, extra: Value) -> ChatItem {
        let mut value = json!({"kind":"tool","id":"t","name":"bash","args":"","status":"done","output":"SECRET OUTPUT","truncated":false,"category":category,"summary":"","paths":[]});
        value.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        item(value)
    }
    fn turn_of(items: Vec<ChatItem>) -> Turn { build_turns(items, ChatStatus::Idle, None).remove(0) }

    #[test]
    fn writes_prompt_work_replies_and_answer_without_private_material() {
        let markdown = turn_markdown(&turn_of(vec![
            user("Fix the `build`, see @src/app.ts"), say("a0", "Let me look at it first.", "private plan"),
            tool("read", json!({"id":"t1","name":"read","summary":"/home/u/proj/src/app.ts"})),
            tool("edit", json!({"id":"t2","name":"edit","summary":"/home/u/proj/src/app.ts","diffStat":{"added":12,"removed":3}})),
            say("a1", "Now the tests.\n\n- one\n- two", ""), tool("command", json!({"id":"t3","summary":"npm test"})),
            say("a2", "Done: **fixed**\n\n```ts\nok\n```", ""),
        ]), "/home/u/proj");
        assert_eq!(markdown, "## Prompt\n\nFix the `build`, see @src/app.ts\n\n## Work\n\nLet me look at it first.\n\n- **Read** `src/app.ts`\n- **Edit** `src/app.ts` (+12 −3)\n\nNow the tests.\n\n- one\n- two\n\n- **Run** `npm test`\n\n## Answer\n\nDone: **fixed**\n\n```ts\nok\n```\n");
        assert!(!markdown.contains("private plan"));
        assert!(!markdown.contains("SECRET OUTPUT"));
    }

    #[test]
    fn marks_failures_writes_images_and_errors() {
        let markdown = turn_markdown(&turn_of(vec![
            item(json!({"kind":"user","id":"u","text":"go","imageCount":2})),
            tool("command", json!({"id":"t1","summary":"make","status":"error"})),
            tool("write", json!({"id":"t2","name":"write","summary":"/p/new.ts","diff":{"added":4,"removed":0,"lines":[]}})),
            item(json!({"kind":"notice","id":"n","level":"error","text":"rate limited"})), say("a", "Could not finish.", ""),
        ]), "/p");
        assert!(markdown.contains("_2 images attached_"));
        assert!(markdown.contains("- **Run** `make` (failed)"));
        assert!(markdown.contains("- **Write** `new.ts` (+4 −0)"));
        assert!(markdown.contains("> **Error:** rate limited"));
    }

    #[test]
    fn omits_empty_work_and_keeps_afterword_below_answer() {
        assert!(!turn_markdown(&turn_of(vec![user("go"), say("a", "Just words that are enough to be the whole reply here.", "")]), "/p").contains("## Work"));
        let markdown = turn_markdown(&turn_of(vec![user("go"), say("a", "Here is the full answer.\n\nIt has two paragraphs.", ""), tool("other", json!({"name":"todo","summary":"update"}))]), "/p");
        assert!(markdown.find("## Answer") < markdown.find("## Work after the answer"));
        assert!(markdown.contains("- **todo** `update`"));
    }

    #[test]
    fn backticks_paths_and_long_targets_cannot_break_tool_lines() {
        let command = item(json!({"kind":"tool","id":"t","name":"bash","args":"","status":"done","output":"","truncated":false,"category":"command","summary":"echo `date`\nls","paths":[]}));
        let ChatItem::Tool(command) = command else { unreachable!() };
        assert_eq!(tool_line(&command, "/p"), "- **Run** ``echo `date` ls``");
        let command = ToolItem { summary: "`x`".into(), ..command };
        assert_eq!(tool_line(&command, "/p"), "- **Run** `` `x` ``");
        let mcp = ToolItem { name: "mcp__db__query".into(), category: "other".into(), summary: String::new(), ..command };
        assert_eq!(tool_line(&mcp, "/p"), "- **query · db**");
        let long = ToolItem { category: "command".into(), summary: "x".repeat(500), ..mcp };
        assert!(tool_line(&long, "/p").encode_utf16().count() < 230);
    }

    #[test]
    fn cuts_a_long_turn_and_avoids_a_split_surrogate() {
        let markdown = turn_markdown(&turn_of(vec![user("go"), say("a", &"word ".repeat(100_000), "")]), "/p");
        assert!(markdown.encode_utf16().count() < TURN_MARKDOWN_MAX + 100);
        assert!(markdown.ends_with("_(cut: this turn is longer than 200 KB)_\n"));
        assert!(markdown.starts_with("## Prompt"));
        let prefix = format!("{}{}", "x".repeat(TURN_MARKDOWN_MAX - 50), "😀".repeat(100));
        let markdown = turn_markdown(&turn_of(vec![user(&prefix)]), "/p");
        assert!(!markdown.starts_with('\u{fffd}'));
        assert!(markdown.ends_with("_(cut: this turn is longer than 200 KB)_\n"));
    }
}
