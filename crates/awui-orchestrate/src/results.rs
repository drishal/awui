//! Final-result assembly and paging. Only transcript items enter here: no harness SDK
//! type, HTTP response, or chat implementation crosses this boundary. Offsets count Unicode
//! scalar values, and every page boundary is a character boundary in the stored text.

use serde::{Deserialize, Serialize};

use crate::types::{MAX_RESULT_CHARS, MAX_STORED_RESULT_CHARS, ReportPreview, TaskId, TaskResult};

pub const DEFAULT_RESULT_PAGE_CHARS: usize = MAX_RESULT_CHARS;
pub const MAX_RESULT_PAGE_CHARS: usize = 24_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChildItemKind { User, Assistant, Tool, Notice, Request }

/// The transcript projection an HTTP adapter supplies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChildItem {
    pub kind: ChildItemKind,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub error: Option<String>,
}
impl ChildItem {
    pub fn user(text: impl Into<String>) -> Self { Self { kind: ChildItemKind::User, text: text.into(), error: None } }
    pub fn assistant(text: impl Into<String>) -> Self { Self { kind: ChildItemKind::Assistant, text: text.into(), error: None } }
    pub fn tool(text: impl Into<String>) -> Self { Self { kind: ChildItemKind::Tool, text: text.into(), error: None } }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AssembledReport {
    pub text: String,
    pub source_chars: usize,
    pub omitted_chars: usize,
}

/// Every assistant item after the last user item, including a thorough answer followed by a
/// short count. No tools or pre-user history enter the report; no last item replaces another.
pub fn assemble_report(items: &[ChildItem]) -> AssembledReport {
    let start = items.iter().rposition(|item| item.kind == ChildItemKind::User).map_or(0, |index| index + 1);
    let joined = items[start..].iter().filter(|item| item.kind == ChildItemKind::Assistant && !item.text.trim().is_empty()).map(|item| item.text.as_str()).collect::<Vec<_>>().join("\n\n");
    let source_chars = joined.chars().count();
    let (text, kept) = take_chars(&joined, MAX_STORED_RESULT_CHARS);
    AssembledReport { text: text.to_string(), source_chars, omitted_chars: source_chars.saturating_sub(kept) }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResultPage {
    pub task_id: TaskId,
    pub offset: usize,
    pub text: String,
    pub total_chars: usize,
    pub retained_chars: usize,
    pub next_offset: Option<usize>,
    pub omitted_chars: usize,
}
impl ResultPage {
    pub fn returned_final_result(&self) -> bool { self.next_offset.is_none() }
    pub fn continuation_hint(&self) -> Option<String> {
        self.next_offset.map(|offset| continuation_hint(&self.task_id, self.retained_chars.saturating_sub(offset), offset))
    }
    pub fn rendered_text(&self) -> String {
        match self.continuation_hint() {
            Some(hint) => format!("{}\n{hint}", self.text.trim_end()),
            None if self.omitted_chars > 0 => format!("{}\n[{} chars more exceeded the 20000-character stored-result limit.]", self.text.trim_end(), self.omitted_chars),
            None => self.text.clone(),
        }
    }
}

pub fn read_result(task_id: &TaskId, result: &TaskResult, offset: usize, limit: Option<usize>) -> ResultPage {
    let stored = &result.final_text;
    let retained_chars = stored.chars().count();
    let offset = offset.min(retained_chars);
    let limit = limit.unwrap_or(DEFAULT_RESULT_PAGE_CHARS).clamp(1, MAX_RESULT_PAGE_CHARS);
    let (text, kept) = take_chars(drop_chars(stored, offset), limit);
    let next_offset = (offset + kept < retained_chars).then_some(offset + kept);
    let total_chars = result.source_chars.unwrap_or(retained_chars).max(retained_chars);
    ResultPage { task_id: task_id.clone(), offset, text: text.to_string(), retained_chars, total_chars, next_offset, omitted_chars: result.omitted_chars.unwrap_or_else(|| total_chars.saturating_sub(retained_chars)) }
}

/// Cut at a line start before a table/fence when possible. A single indivisible line, table
/// or fence is returned whole rather than damaging Markdown. Wake composition separately
/// rejects a whole block that does not fit its share; it never claims to have delivered it.
pub fn preview_result(task_id: &TaskId, stored: &str, limit: usize, dropped: usize) -> ReportPreview {
    let total_chars = stored.chars().count();
    if total_chars <= limit { return ReportPreview { task_id: task_id.clone(), text: stored.to_string(), total_chars, next_offset: None, omitted_chars: Some(dropped) }; }
    let offset = safe_cut(stored, limit.max(1));
    let raw = take_chars(stored, offset).0;
    let next_offset = (offset < total_chars).then_some(offset);
    let text = match next_offset {
        Some(next) => format!("{}\n{}", raw.trim_end(), continuation_hint(task_id, total_chars - next, next)),
        None => raw.to_string(),
    };
    ReportPreview { task_id: task_id.clone(), text, total_chars, next_offset, omitted_chars: Some(dropped) }
}

pub fn continuation_hint(task_id: &TaskId, remaining: usize, offset: usize) -> String {
    format!("[{remaining} chars more: thread_read(\"{task_id}\", {{ offset: {offset} }})]")
}
fn take_chars(text: &str, count: usize) -> (&str, usize) { text.char_indices().nth(count).map_or((text, text.chars().count()), |(byte, _)| (&text[..byte], count)) }
fn drop_chars(text: &str, count: usize) -> &str { text.char_indices().nth(count).map_or("", |(byte, _)| &text[byte..]) }

fn safe_cut(text: &str, limit: usize) -> usize {
    let mut offset = 0;
    let mut table = false;
    let mut fence: Option<(char, usize)> = None;
    let mut safe = 0;
    let total = text.chars().count();
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with('|') { table = true; } else if !trimmed.trim().is_empty() { table = false; }
        // Boundary follows all the free text before an upcoming table/fence, but never its rows.
        if !table && fence.is_none() { safe = offset; }
        let marker = trimmed.chars().next().filter(|symbol| *symbol == '`' || *symbol == '~');
        let run = marker.map_or(0, |symbol| trimmed.chars().take_while(|candidate| *candidate == symbol).count());
        if run >= 3 {
            let symbol = marker.unwrap_or('`');
            match fence {
                None => fence = Some((symbol, run)),
                Some((open, size)) if open == symbol && run >= size && trimmed[run..].trim().is_empty() => fence = None,
                _ => {}
            }
        }
        offset += line.chars().count();
    }
    if safe > 0 && safe <= limit { safe } else {
        let mut offset = 0;
        let mut table = false;
        let mut fence: Option<(char, usize)> = None;
        for line in text.split_inclusive('\n') {
            let trimmed = line.trim_start();
            if trimmed.starts_with('|') { table = true; } else if !trimmed.trim().is_empty() { table = false; }
            let marker = trimmed.chars().next().filter(|symbol| *symbol == '`' || *symbol == '~');
            let run = marker.map_or(0, |symbol| trimmed.chars().take_while(|candidate| *candidate == symbol).count());
            if run >= 3 {
                let symbol = marker.unwrap_or('`');
                match fence {
                    None => fence = Some((symbol, run)),
                    Some((open, size)) if open == symbol && run >= size && trimmed[run..].trim().is_empty() => fence = None,
                    _ => {}
                }
            }
            offset += line.chars().count();
            if !table && fence.is_none() && offset < total && offset > limit { return offset; }
        }
        total
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(text: &str) -> TaskResult { TaskResult { final_text: text.into(), source_chars: Some(text.chars().count()), omitted_chars: Some(0), error: None, usage: None } }

    #[test]
    fn every_assistant_item_after_the_last_user_item_survives_a_final_numeric_message() {
        let report = assemble_report(&[ChildItem::assistant("old"), ChildItem::user("new work"), ChildItem::tool("search"), ChildItem::assistant("Detailed findings"), ChildItem::assistant("23617")]);
        assert_eq!(report.text, "Detailed findings\n\n23617");
        assert!(assemble_report(&[ChildItem::user("not done")]).text.is_empty());
    }

    #[test]
    fn storage_explicitly_accounts_for_the_tail_above_20000_chars() {
        let report = assemble_report(&[ChildItem::assistant("é".repeat(30_000))]);
        assert_eq!(report.source_chars, 30_000);
        assert_eq!(report.text.chars().count(), 20_000);
        assert_eq!(report.omitted_chars, 10_000);
        let full = include_str!("../tests/fixtures/long-report.txt");
        let full = format!("{}{}", full, "Repeatable test evidence.\n".repeat(1_500));
        let assembled = assemble_report(&[ChildItem::assistant(full.clone())]);
        assert!(assembled.source_chars > 30_000);
        let id = TaskId::parse("answer22").unwrap();
        let first = read_result(&id, &result_with_omission(&assembled), 0, Some(8_000));
        let second = read_result(&id, &result_with_omission(&assembled), first.next_offset.unwrap(), Some(8_000));
        let third = read_result(&id, &result_with_omission(&assembled), 16_000, Some(8_000));
        assert_eq!(format!("{}{}{}", first.text, second.text, third.text), full.chars().take(20_000).collect::<String>());
        assert_eq!(third.next_offset, None);
        assert!(third.rendered_text().contains("exceeded the 20000-character stored-result limit"));
    }
    fn result_with_omission(report: &AssembledReport) -> TaskResult {
        TaskResult { final_text: report.text.clone(), source_chars: Some(report.source_chars), omitted_chars: Some(report.omitted_chars), error: None, usage: None }
    }

    #[test]
    fn pages_round_trip_at_character_offsets_and_unify_a_truncated_preview() {
        let report = AssembledReport { text: "α".repeat(16_000) + "\nend", omitted_chars: 0, source_chars: 16_004 };
        let id = TaskId::parse("answer22").unwrap();
        let stored = result_with_omission(&report);
        let first = read_result(&id, &stored, 0, Some(8_000));
        assert_eq!(first.continuation_hint().unwrap(), "[8004 chars more: thread_read(\"answer22\", { offset: 8000 })]");
        let second = read_result(&id, &stored, 8_000, Some(8_000));
        assert!(second.text.starts_with(&"α".repeat(8_000)));
        assert_eq!(second.text.chars().count(), 8_000);
        let offset = second.next_offset.unwrap_or(report.text.chars().count());
        let pages = vec![first.text.clone(), second.text.clone(), read_result(&id, &stored, offset, Some(8_000)).text];
        assert_eq!(pages.concat(), report.text);
        assert!(second.text.ends_with(&"α".repeat(8_000)));
        assert_eq!(first.text.chars().next().map_or(0_usize, |value| value.len_utf8()), 2);
        let paragraph = "intro\n\n".repeat(20);
        let preview = preview_result(&id, &paragraph, 8, 0);
        let offset = preview.next_offset.expect("cut paragraph");
        assert_eq!(paragraph.chars().take(offset).collect::<String>(), "intro\n\nintro\n");
        assert!(preview.text.ends_with(&format!("\n{}", crate::results::continuation_hint(&id, paragraph.chars().count() - offset, offset))));
        let complete = preview_result(&id, &report.text, report.text.chars().count() + 100, 0);
        assert_eq!(complete.text, report.text);
        assert!(read_result(&id, &stored, usize::MAX, None).returned_final_result());
    }

    #[test]
    fn previews_never_split_a_table_or_fence_and_cut_before_not_after_a_paragraph() {
        let id = TaskId::parse("markdown").unwrap();
        let table = format!("Conclusion\n| column | value |\n|---|---|\n| a | {} |\nAfter table", "x".repeat(60));
        let preview = preview_result(&id, &table, table.chars().count() - 5, 0);
        let next = preview.next_offset.expect("cut table");
        assert!(preview.text.ends_with(&format!("[{} chars more: thread_read(\"markdown\", {{ offset: {next} }})]", table.chars().count() - next)));
        assert!(drop_chars(&table, next).starts_with("After table"));
        assert!(preview.text.contains("| a |"));
        let fenced = format!("Before\n```rust\n{}\n```\nAfter", "let value = 42;".repeat(10));
        let preview = preview_result(&id, &fenced, 80, 0);
        let cut = preview.next_offset.expect("fenced cut");
        assert_eq!(cut, 170);
        assert_eq!(preview.text, format!("Before\n```rust\n{}\n```\n[5 chars more: thread_read(\"markdown\", {{ offset: {cut} }})]", "let value = 42;".repeat(10)));
        assert!(preview.text.contains("let value ="));
        assert!(preview.text.ends_with(&continuation_hint(&id, fenced.chars().count() - cut, cut)));
        assert!(fenced.chars().take(cut).collect::<String>().ends_with("```\n"));
        let after_fence = preview_result(&id, &fenced, fenced.chars().count() - 10, 0);
        let closing = after_fence.next_offset.unwrap();
        assert!(drop_chars(&fenced, closing).starts_with(&fenced[fenced.rfind("\nAfter").unwrap() + 1..]));
        assert!(after_fence.text.contains("```\n[5 chars"));
        let tail = "Summary\n\n```rust\nlet answer = 1;\n```\nEnd";
        let separated = preview_result(&id, tail, tail.chars().count() - "\nEnd".chars().count() - 1, 0);
        assert_eq!(separated.next_offset, Some(tail.find("\nEnd").unwrap() + 1));
        assert_eq!(drop_chars(tail, separated.next_offset.unwrap()), "End");
        assert!(after_fence.text.contains("let value ="));

        let one_line = preview_result(&id, &"x".repeat(30), 10, 0);
        assert_eq!(one_line.text, "x".repeat(30));
        assert_eq!(one_line.next_offset, None);
    }
}
