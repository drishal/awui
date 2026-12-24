//! `handoff_read`'s answer: a page of a source chat's items, as an agent reads it.
//! The page counts from the newest item backwards (`before` skips, `limit` caps) and stops when the
//! rendered text reaches its budget, so one read cannot flood a context; each item's text goes
//! through the same head-and-tail bound the reducer uses, never a second cutter.

use serde_json::{Value, json};

/// Items one read returns, and the most a caller may ask for.
pub const DEFAULT_READ_ITEMS: usize = 40;
pub const MAX_READ_ITEMS: usize = 200;
/// What the model reads in one call: the newest items that fit, with the way back spelled out.
pub const MAX_READ_TEXT_CHARS: usize = 24_000;
const MAX_ITEM_TEXT_CHARS: usize = 16_000;

/// What a caller asked of a page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReadArgs {
    pub before: Option<usize>,
    pub limit: Option<usize>,
}

/// The page, oldest first, and its rendered text.
#[derive(Debug, Clone, PartialEq)]
pub struct ReadPage {
    pub items: Vec<Value>,
    pub text: String,
    pub truncated: bool,
}

fn js_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn take_utf16(text: &str, max: usize) -> String {
    let mut units = 0;
    let mut cut = text.len();
    for (at, ch) in text.char_indices() {
        if units + ch.len_utf16() > max { cut = at; break; }
        units += ch.len_utf16();
    }
    text[..cut].to_string()
}

/// Keep the head and tail of oversized text; payloads stay bounded on the wire.
fn bound_text(text: &str, max: usize) -> (String, bool) {
    if js_len(text) <= max { return (text.to_string(), false); }
    let half = (max - 40) / 2;
    let head = take_utf16(text, half);
    let (mut units, mut at) = (0, text.len());
    for (start, ch) in text.char_indices().rev() {
        if units + ch.len_utf16() > half { break; }
        units += ch.len_utf16();
        at = start;
    }
    let tail = &text[at..];
    (format!("{head}\n…[{} chars omitted]…\n{tail}", js_len(text) - js_len(&head) - units), true)
}

/// One item's text fields cut to the server's bound, its image references dropped.
fn bounded_item(item: &Value) -> (Value, bool) {
    let kind = item.get("kind").and_then(Value::as_str).unwrap_or("");
    let mut cut = false;
    let mut bound = |text: &str| {
        let (bounded, truncated) = bound_text(text, MAX_ITEM_TEXT_CHARS);
        cut = cut || truncated;
        bounded
    };
    let mut copy = item.clone();
    match kind {
        "user" => {
            if let Some(object) = copy.as_object_mut() {
                object.insert("text".into(), json!(bound(object.get("text").and_then(Value::as_str).unwrap_or(""))));
                object.remove("images");
            }
        }
        "assistant" => {
            if let Some(object) = copy.as_object_mut() {
                object.insert("text".into(), json!(bound(object.get("text").and_then(Value::as_str).unwrap_or(""))));
            }
        }
        "tool" => {
            let args = item.get("args").and_then(Value::as_str).unwrap_or("").to_string();
            let output = item.get("output").and_then(Value::as_str).unwrap_or("").to_string();
            let args = bound(&args);
            let output = bound(&output);
            if let Some(object) = copy.as_object_mut() {
                object.insert("args".into(), json!(args));
                object.insert("output".into(), json!(output));
                object.remove("images");
            }
        }
        "notice" => {
            if let Some(object) = copy.as_object_mut() {
                let text = bound(object.get("text").and_then(Value::as_str).unwrap_or(""));
                object.insert("text".into(), json!(text));
                if let Some(detail) = object.get("detail").and_then(Value::as_str).map(str::to_string) {
                    object.insert("detail".into(), json!(bound(&detail)));
                }
            }
        }
        _ => {}
    }
    (copy, cut)
}

/// One item as a block of the transcript text: who said it, or which call ran.
fn render_item(item: &Value) -> String {
    let text = |key: &str| item.get(key).and_then(Value::as_str).unwrap_or("");
    match text("kind") {
        "user" => {
            let count = item.get("imageCount").and_then(Value::as_u64).unwrap_or(0);
            let images = if count > 0 { format!("\n[{count} image{}, not shown]", if count == 1 { "" } else { "s" }) } else { String::new() };
            format!("User: {}{images}", text("text"))
        }
        "assistant" => {
            let body = text("text");
            let body = if body.trim().is_empty() { "(no text)" } else { body };
            let error = item.get("error").and_then(Value::as_str).filter(|error| !error.is_empty()).map(|error| format!("\n[its model call failed: {error}]")).unwrap_or_default();
            format!("Assistant: {body}{error}")
        }
        "tool" => {
            let summary = text("summary");
            let head = format!("Tool {}{}{}", text("name"), if summary.is_empty() { String::new() } else { format!(" — {summary}") }, if text("status") == "error" { " (failed)" } else { "" });
            let output = text("output").trim();
            if output.is_empty() { head } else { format!("{head}\n{}", output.lines().map(|line| format!("  {line}")).collect::<Vec<_>>().join("\n")) }
        }
        "notice" => format!("Notice ({}): {}", text("level"), text("text")),
        "request" => {
            let title = item.get("request").and_then(|request| request.get("title")).and_then(Value::as_str).unwrap_or("");
            let outcome = item.get("outcome").and_then(Value::as_str).filter(|outcome| !outcome.is_empty()).map(|outcome| format!(" — {outcome}")).unwrap_or_default();
            format!("Question: {title}{outcome}")
        }
        _ => String::new(),
    }
}

/// The newest page of `all` that a caller asked for. An item too large for what is left of the
/// budget ends the page (nothing older is shown), so the returned count is always the count to
/// skip next time: `before + items.len()` reads the page before this one.
pub fn read_page(all: &[Value], args: ReadArgs) -> ReadPage {
    let limit = args.limit.unwrap_or(DEFAULT_READ_ITEMS).clamp(1, MAX_READ_ITEMS);
    let skipped = args.before.unwrap_or(0);
    let end = all.len().saturating_sub(skipped);
    let mut items: Vec<Value> = Vec::new();
    let mut blocks: Vec<String> = Vec::new();
    let mut budget = MAX_READ_TEXT_CHARS as isize;
    let mut cut = false;
    for index in (0..end).rev() {
        if items.len() >= limit { break; }
        let (bounded, bounded_cut) = bounded_item(&all[index]);
        let block = render_item(&bounded);
        let block_len = js_len(&block) as isize;
        if block_len > budget && !items.is_empty() { break; }
        let shown = if block_len > budget {
            let room = (budget - 20).max(0) as usize;
            format!("{}\n[… cut to fit]", take_utf16(&block, room).trim_end())
        } else { block.clone() };
        cut = cut || bounded_cut || shown != block;
        items.push(bounded);
        blocks.push(shown.clone());
        budget -= js_len(&shown) as isize + 2;
        if budget <= 0 { break; }
    }
    items.reverse();
    blocks.reverse();
    let older = end.saturating_sub(items.len());
    let head = if items.is_empty() {
        "This chat has no items on that page.".to_string()
    } else {
        format!("{} item{}{}.", items.len(), if items.len() == 1 { "" } else { "s" }, if older > 0 { format!(", {older} older left out (read again with before={})", skipped + items.len()) } else { String::new() })
    };
    let mut text = head;
    for block in blocks { text.push_str("\n\n"); text.push_str(&block); }
    ReadPage { items, text, truncated: older > 0 || cut }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_newest_items_first_oldest_in_the_list_and_says_how_many_are_left() {
        let all: Vec<Value> = (0..5).map(|index| json!({"kind":"user","id":format!("u{index}"),"text":format!("q{index}")})).collect();
        let page = read_page(&all, ReadArgs { before: None, limit: Some(2) });
        assert_eq!(page.items.iter().map(|item| item["id"].as_str().unwrap()).collect::<Vec<_>>(), ["u3", "u4"]);
        assert!(page.text.starts_with("2 items, 3 older left out (read again with before=2)."));
        assert!(page.truncated);
        let older = read_page(&all, ReadArgs { before: Some(2), limit: Some(2) });
        assert_eq!(older.items.iter().map(|item| item["id"].as_str().unwrap()).collect::<Vec<_>>(), ["u1", "u2"]);
    }

    #[test]
    fn oversized_items_bound_their_text_and_drop_image_references() {
        let all = vec![json!({"kind":"user","id":"u","text":"x".repeat(20_000),"images":[{"id":"a"}]})];
        let page = read_page(&all, ReadArgs::default());
        assert!(page.truncated);
        assert!(page.items[0].get("images").is_none());
        assert!(page.items[0]["text"].as_str().unwrap().contains("chars omitted"));
    }
}
