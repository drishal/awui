// The unified-diff reader the checkpoint comparison draws with: a `git diff` patch as the tool
// diff rows the browser already knows (`ToolDiff` in `protocol.ts`). Ported from
// `src/shared/unified-diff.ts`, including its bounds — past 800 lines or 40 000 characters the
// rest is counted in one gap row, a line is cut at 400 characters, and a patch that only moves
// bytes (a mode change, a binary) is `None` rather than an empty diff.
//
// It lives here rather than in a client: the comparison is built on the server, and the client
// only draws what it is given.

use serde_json::{json, Value};

const MAX_DIFF_LINES: usize = 800;
const MAX_DIFF_CHARS: usize = 40_000;
const MAX_LINE_CHARS: usize = 400;

/// One row of a diff, in the protocol's `DiffLine` vocabulary.
fn row(kind: &str, text: String, line: Option<u32>) -> Value {
    let mut row = json!({ "kind": kind, "text": text });
    if let Some(line) = line {
        row["line"] = json!(line);
    }
    row
}

/// Remove a binary patch's body: it is base64 that is never drawn.
fn patch_body(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut skipping = false;
    for line in text.lines() {
        if line == "GIT binary patch" || line.starts_with("literal ") || line.starts_with("delta ") {
            skipping = true;
            continue;
        }
        if skipping {
            let base64 = !line.is_empty() && line.chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '/' || c == '=');
            if base64 {
                continue;
            }
            skipping = false;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Bound the rows the way the reference does and state the counts.
fn finish(rows: Vec<Value>) -> Option<Value> {
    let added = rows.iter().filter(|r| r.get("kind").and_then(Value::as_str) == Some("add")).count();
    let removed = rows.iter().filter(|r| r.get("kind").and_then(Value::as_str) == Some("del")).count();
    if added + removed == 0 {
        return None;
    }
    let mut kept: Vec<Value> = Vec::new();
    let mut chars = 0usize;
    for row in &rows {
        if kept.len() >= MAX_DIFF_LINES || chars > MAX_DIFF_CHARS {
            break;
        }
        let text = row.get("text").and_then(Value::as_str).unwrap_or("");
        let cut: String = if text.chars().count() > MAX_LINE_CHARS {
            format!("{}…", text.chars().take(MAX_LINE_CHARS).collect::<String>())
        } else {
            text.to_string()
        };
        chars += cut.chars().count();
        let mut row = row.clone();
        row["text"] = json!(cut);
        kept.push(row);
    }
    let more = rows.len().saturating_sub(kept.len());
    if more > 0 {
        kept.push(row("gap", format!("{more} more line{}", if more == 1 { "" } else { "s" }), None));
    }
    Some(json!({ "lines": kept, "added": added, "removed": removed }))
}

/// A unified diff as the rows a tool card draws, or `None` when it changes no line.
pub fn parse_unified(text: &str) -> Option<Value> {
    let mut rows: Vec<Value> = Vec::new();
    let mut old_no: Option<u32> = None;
    let mut new_no: Option<u32> = None;
    for line in patch_body(text).lines() {
        if line.starts_with("--- ") || line.starts_with("+++ ") {
            continue;
        }
        if line.starts_with("diff --git") || line.starts_with("index ") || line.starts_with("new file mode") || line.starts_with("deleted file mode") {
            continue;
        }
        if let Some(rest) = line.strip_prefix("@@ ") {
            // `-12,3 +12,4 @@ heading`
            let mut numbers = rest.split("@@").next().unwrap_or("").split_whitespace();
            let old_start = numbers.next().and_then(|n| n.trim_start_matches('-').split(',').next().and_then(|v| v.parse().ok()));
            let new_start = numbers.next().and_then(|n| n.trim_start_matches('+').split(',').next().and_then(|v| v.parse().ok()));
            if !rows.is_empty() {
                rows.push(row("gap", String::new(), None));
            }
            old_no = old_start;
            new_no = new_start;
            let heading = line.splitn(3, "@@").nth(2).map(str::trim).unwrap_or("");
            if !heading.is_empty() {
                rows.push(row("hunk", heading.to_string(), None));
            }
            continue;
        }
        if line.starts_with("@@") {
            rows.push(row("hunk", line.trim_start_matches("@@").trim().to_string(), None));
            continue;
        }
        let sign = line.chars().next().unwrap_or(' ');
        let body: String = line.chars().skip(1).collect();
        match sign {
            '+' => {
                rows.push(row("add", body, new_no));
                if let Some(n) = new_no.as_mut() {
                    *n += 1;
                }
            }
            '-' => {
                rows.push(row("del", body, old_no));
                if let Some(n) = old_no.as_mut() {
                    *n += 1;
                }
            }
            ' ' => {
                rows.push(row("ctx", body, new_no));
                if let Some(n) = old_no.as_mut() {
                    *n += 1;
                }
                if let Some(n) = new_no.as_mut() {
                    *n += 1;
                }
            }
            _ => {
                if line == "\\ No newline at end of file" || line.is_empty() {
                    continue;
                }
                // A combined diff names its file in `*** Update File: path`.
                if let Some(file) = line.strip_prefix("*** Update File: ").or_else(|| line.strip_prefix("*** Add File: ")).or_else(|| line.strip_prefix("*** Delete File: ")) {
                    rows.push(row("hunk", file.to_string(), None));
                }
            }
        }
    }
    finish(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_patch_becomes_the_rows_a_card_draws() {
        let patch = "diff --git a/x.ts b/x.ts\nindex 1..2 100644\n--- a/x.ts\n+++ b/x.ts\n@@ -1,2 +1,3 @@ the heading\n const a = 1;\n-const b = 2;\n+const b = 3;\n+const c = 4;\n";
        let diff = parse_unified(patch).expect("a diff");
        assert_eq!(diff["added"], json!(2));
        assert_eq!(diff["removed"], json!(1));
        let lines = diff["lines"].as_array().unwrap();
        assert_eq!(lines[0], json!({ "kind": "hunk", "text": "the heading" }));
        assert_eq!(lines[1], json!({ "kind": "ctx", "text": "const a = 1;", "line": 1 }));
        assert_eq!(lines[2], json!({ "kind": "del", "text": "const b = 2;", "line": 2 }));
        assert_eq!(lines[3], json!({ "kind": "add", "text": "const b = 3;", "line": 2 }));
        assert_eq!(lines[4], json!({ "kind": "add", "text": "const c = 4;", "line": 3 }));
    }

    #[test]
    fn a_mode_change_or_a_binary_is_no_diff() {
        assert!(parse_unified("diff --git a/x b/x\nold mode 100644\nnew mode 100755\n").is_none());
        assert!(parse_unified("").is_none());
        assert!(parse_unified("Binary files a/logo.png and b/logo.png differ").is_none());
    }

    #[test]
    fn a_binary_patch_body_is_left_out() {
        let patch = "diff --git a/logo.png b/logo.png\nGIT binary patch\nliteral 12\nabcdEFGH+/=\n";
        // Only the base64 body is skipped; without a changed line it is still no diff.
        assert!(parse_unified(patch).is_none());
    }

    #[test]
    fn two_hunks_are_separated_by_a_gap() {
        let patch = "@@ -1 +1 @@\n-a\n+b\n@@ -9 +9 @@\n-c\n+d\n";
        let lines = parse_unified(patch).unwrap();
        let kinds: Vec<&str> = lines["lines"].as_array().unwrap().iter().filter_map(|l| l.get("kind").and_then(Value::as_str)).collect();
        assert_eq!(kinds, vec!["del", "add", "gap", "del", "add"]);
    }

    #[test]
    fn a_long_patch_is_cut_and_the_rest_counted() {
        let mut patch = String::from("@@ -1,900 +1,900 @@\n");
        for i in 0..900 {
            patch.push_str(&format!("-old {i}\n+new {i}\n"));
        }
        let diff = parse_unified(&patch).unwrap();
        assert_eq!(diff["added"], json!(900));
        let lines = diff["lines"].as_array().unwrap();
        assert!(lines.len() <= MAX_DIFF_LINES + 1);
        let last = lines.last().unwrap();
        assert_eq!(last["kind"], json!("gap"));
        assert!(last["text"].as_str().unwrap().contains("more lines"));
    }

    #[test]
    fn a_very_long_line_is_cut_with_an_ellipsis() {
        let long = "x".repeat(600);
        let diff = parse_unified(&format!("@@ -1 +1 @@\n-{long}\n+short\n")).unwrap();
        let lines = diff["lines"].as_array().unwrap();
        let cut = lines[0]["text"].as_str().unwrap();
        assert_eq!(cut.chars().count(), MAX_LINE_CHARS + 1);
        assert!(cut.ends_with('…'));
    }
}
