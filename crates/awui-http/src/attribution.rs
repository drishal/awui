// Attribution's server half: the lines a chat's own edits wrote are the transcript's
// business, but whether those lines are still in the file is the working tree's
// (`src/server/attribution.ts`).
//
// For each file the chat's edit and write calls touched, this reads the file as it is
// now — through the same confinement and bound as the file viewer — and returns the hash
// of each line. The review panel compares those hashes against the lines the agent wrote,
// so a line that is no longer there can say so instead of being marked as the agent's.
//
// The hash is the reference's: djb2 over a trimmed line's **UTF-16 code units**, because a
// JavaScript string is UTF-16 and a hash that disagreed would mark every non-ASCII line as
// changed. That is why the loop walks `encode_utf16` and not characters.

use serde_json::{Value, json};

use crate::app::AppState;

/// Files, and lines per file, whose hashes travel. Bounded like every other payload.
const MAX_ATTRIBUTION_FILES: usize = 12;
const MAX_ATTRIBUTION_LINES: usize = 4_000;

/// The reference's line hash: djb2 (33) over the trimmed line, as 8 hex digits.
pub fn hash_line(text: &str) -> String {
    let trimmed = text.trim();
    let mut hash: u32 = 5381;
    for unit in trimmed.encode_utf16() {
        hash = hash.wrapping_mul(33).wrapping_add(u32::from(unit));
    }
    format!("{hash:08x}")
}

/// The paths a chat's edits touched, in the order they were first touched, bounded and
/// project-relative. A call with no diff changed no file this server can point at, and a
/// path outside the project is kept as it was written.
pub fn edited_paths(items: &[Value], workspace: &str) -> Vec<String> {
    // Windows spells both with backslashes; the project's own list has forward ones.
    let workspace = if cfg!(windows) { workspace.replace('\\', "/") } else { workspace.to_string() };
    let base = if workspace.ends_with('/') {
        workspace.to_string()
    } else {
        format!("{workspace}/")
    };
    let mut paths: Vec<String> = Vec::new();
    for item in items {
        if item.get("kind").and_then(|kind| kind.as_str()) != Some("tool") {
            continue;
        }
        let category = item.get("category").and_then(|c| c.as_str()).unwrap_or("");
        // A null diff is no diff: the reference tests the value, not the key's presence.
        let changed = item.get("diff").is_some_and(|diff| !diff.is_null());
        if !matches!(category, "edit" | "write") || !changed {
            continue;
        }
        let Some(path) = item
            .get("paths")
            .and_then(|paths| paths.as_array())
            .and_then(|paths| paths.first())
            .and_then(|path| path.as_str())
        else {
            continue;
        };
        let path = if cfg!(windows) { path.replace('\\', "/") } else { path.to_string() };
        let relative = path.strip_prefix(&base).unwrap_or(&path).to_string();
        if !std::path::Path::new(&relative).is_absolute() && !relative.starts_with('/') && !paths.contains(&relative) {
            paths.push(relative);
        }
    }
    paths
}

/// `GET /api/chats/{id}/attribution`: each edited file's present lines as hashes, bounded
/// by count and by lines. A file the project does not list — a build output, one the agent
/// never created here — is counted as skipped rather than read.
pub async fn snapshot(state: &AppState, chat_id: &str) -> Option<Value> {
    let chat = state.chats().get(chat_id)?;
    let workspace = chat.workspace.path.clone();
    let paths = edited_paths(&chat.items(), &workspace);
    let mut out: Vec<Value> = Vec::new();
    let mut skipped = 0usize;
    for path in paths {
        if out.len() >= MAX_ATTRIBUTION_FILES {
            skipped += 1;
            continue;
        }
        let Ok(view) = awui_core::project::view_file(std::path::Path::new(&workspace), &path).await else {
            skipped += 1;
            continue;
        };
        let Some(text) = view.get("text").and_then(|text| text.as_str()) else {
            // A binary file has no lines to compare.
            skipped += 1;
            continue;
        };
        // A file's last newline ends its last line; it does not start an empty one.
        let mut lines: Vec<&str> = text.split('\n').collect();
        if lines.last() == Some(&"") {
            lines.pop();
        }
        let total = lines.len();
        let kept: Vec<&str> = lines.into_iter().take(MAX_ATTRIBUTION_LINES).collect();
        let truncated = view
            .get("truncated")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || kept.len() < total;
        out.push(json!({
            "path": view.get("path").and_then(Value::as_str).unwrap_or(&path),
            "hashes": kept.iter().map(|line| hash_line(line)).collect::<Vec<_>>(),
            "truncated": truncated,
        }));
    }
    Some(json!({ "paths": out, "skipped": skipped }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_hash_is_the_references_own() {
        // Values computed by the reference's JavaScript implementation.
        for (line, want) in [
            ("const port = 3000;", "7b90de6c"),
            ("const port = Number(process.env.PORT ?? 3000);", "a6c9754d"),
            ("# Todo", "5bf6983e"),
            ("h\u{e9}llo w\u{f6}rld", "4b0ea4ec"),
            ("emoji \u{1f389} here", "024e6262"),
        ] {
            assert_eq!(hash_line(line), want, "{line:?}");
        }
        // A trimmed-away leading and trailing space is the same line, and an empty line
        // still has the seed value: the reference's two behaviours a port could get wrong.
        assert_eq!(hash_line("  # Todo  "), hash_line("# Todo"));
        assert_eq!(hash_line("   "), "00001505");
        assert_eq!(hash_line(""), "00001505");
    }

    #[test]
    fn only_an_edit_with_a_diff_names_a_file() {
        let items = vec![
            json!({ "kind": "tool", "category": "read", "paths": ["/w/read.ts"], "diff": { "added": 1 } }),
            json!({ "kind": "tool", "category": "edit", "paths": ["/w/a.ts"] }),
            json!({ "kind": "tool", "category": "edit", "paths": ["/w/no-diff.ts"], "diff": null }),
            json!({ "kind": "tool", "category": "edit", "paths": ["/w/b.ts"], "diff": { "added": 1 } }),
            json!({ "kind": "tool", "category": "write", "paths": ["/w/c.ts"], "diff": { "added": 2 } }),
            json!({ "kind": "tool", "category": "edit", "paths": ["/w/b.ts"], "diff": { "added": 1 } }),
        ];
        assert_eq!(edited_paths(&items, "/w"), vec!["b.ts", "c.ts"]);
        // A path that is still absolute after the workspace is stripped names nothing this
        // project owns, so it is skipped — the reference's own rule, not an omission.
        let outside = vec![json!({ "kind": "tool", "category": "edit", "paths": ["/elsewhere/d.ts"], "diff": { "added": 1 } })];
        assert!(edited_paths(&outside, "/w").is_empty());
        // The trailing slash of the workspace is not part of a relative path.
        assert_eq!(edited_paths(&items, "/w/"), vec!["b.ts", "c.ts"]);
    }

    #[test]
    fn an_item_with_no_path_names_nothing() {
        let items = vec![json!({ "kind": "tool", "category": "edit", "paths": [], "diff": { "added": 1 } })];
        assert!(edited_paths(&items, "/w").is_empty());
    }
}
