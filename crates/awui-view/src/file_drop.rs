//! Pure decisions for non-image files dropped on the composer (`src/web/file-drop.ts`). The browser supplies file/type
//! descriptors, never filesystem paths. The host matches a dropped name to the project's own files, rejects an upload
//! before reading bytes, and inserts its `@path` into a UTF-16 selection without touching other draft text.

use crate::strings::{is_js_whitespace, utf16_len, utf16_slice};
use serde::{Deserialize, Serialize};

/// The upload route's body limit.
pub const MAX_UPLOAD_BYTES: u64 = 8 * 1024 * 1024;
/// How many candidates the "which one?" note lists.
pub const MAX_CHOICES: usize = 8;

fn is_zero(value: &u64) -> bool { *value == 0 }
/// Only the browser's file/type facts, or a picked file's name and size.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDescriptor { #[serde(default, skip_serializing_if = "Option::is_none")] pub kind: Option<String>, #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")] pub mime_type: Option<String>, #[serde(default, skip_serializing_if = "String::is_empty")] pub name: String, #[serde(default, skip_serializing_if = "is_zero")] pub size: u64 }

/// The picked or dropped files that go to the reference, not image, path.
pub fn other_files(files: Option<&[FileDescriptor]>) -> Vec<FileDescriptor> {
    files.unwrap_or(&[]).iter().filter(|file| !file.mime_type.as_deref().unwrap_or("").starts_with("image/")).cloned().collect()
}

/// Whether an in-flight drag carries a non-image file (the browser shows only types then).
pub fn has_other_files(items: &[FileDescriptor]) -> bool { items.iter().any(|item| item.kind.as_deref() == Some("file") && !item.mime_type.as_deref().unwrap_or("").starts_with("image/")) }

/// What the card says while files are dragged over it.
pub fn drop_hint(items: &[FileDescriptor]) -> &'static str { if has_other_files(items) { "Drop images to attach, or files to reference" } else { "Drop images to attach" } }

/// Exactly one project file with that basename, several choices, or none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum NameMatch { One { path: String }, Many { paths: Vec<String> }, None }

/// Match a basename exactly and case-sensitively among relative project paths.
pub fn match_project_file(name: &str, files: &[String]) -> NameMatch {
    let hits = files.iter().filter(|file| file.rsplit('/').next() == Some(name)).cloned().collect::<Vec<_>>();
    match hits.as_slice() { [] => NameMatch::None, [path] => NameMatch::One { path: path.clone() }, _ => NameMatch::Many { paths: hits } }
}

/// Why a file cannot be added to the project; `None` means it can.
pub fn upload_problem(file: &FileDescriptor) -> Option<String> {
    if file.size == 0 { return Some(format!("{} is empty, or a folder: only files can be added", file.name)); }
    if file.size > MAX_UPLOAD_BYTES {
        let mb = format!("{:.1}", file.size as f64 / (1024.0 * 1024.0));
        return Some(format!("{} is {mb} MB; a file added to the project can be at most {} MB", file.name, MAX_UPLOAD_BYTES / (1024 * 1024)));
    }
    None
}

/// The question for files the project does not have.
pub fn add_question(names: &[String]) -> String {
    match names { [name] => format!("{name} is not in the project — Add it to the project?"), _ => format!("{} files are not in the project — Add them to the project?", names.len()) }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InsertedReference { pub text: String, pub caret: usize }

/// Replace `from`–`to` with a reference, setting it off by whitespace and leaving the caret after it.
pub fn insert_reference(text: &str, from: usize, to: usize, reference: &str) -> InsertedReference {
    let before = utf16_slice(text, 0, from);
    let after = utf16_slice(text, to, utf16_len(text));
    let lead = if !before.is_empty() && !before.ends_with(is_js_whitespace) { " " } else { "" };
    let trail = if !after.is_empty() && after.starts_with(is_js_whitespace) { "" } else { " " };
    let inserted = format!("{lead}{reference}{trail}");
    InsertedReference { text: format!("{before}{inserted}{after}"), caret: utf16_len(&before) + utf16_len(&inserted) + usize::from(trail.is_empty()) }
}

/// The active `@token` immediately before the caret, counted in browser UTF-16 offsets.
/// A mention opens only at the draft's start or following whitespace; addresses stay plain text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MentionRange { pub start: usize, pub end: usize }

pub fn mention_range(text: &str, caret: usize) -> Option<MentionRange> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let end = caret.min(units.len());
    for start in (0..end).rev() {
        if units[start] == b'@' as u16 {
            if start > 0 && !char::from_u32(units[start - 1] as u32).is_some_and(is_js_whitespace) { return None; }
            let token = &units[start + 1..end];
            if token.iter().any(|unit| char::from_u32(*unit as u32).is_some_and(is_js_whitespace)) { return None; }
            return Some(MentionRange { start, end });
        }
        if char::from_u32(units[start] as u32).is_some_and(is_js_whitespace) { return None; }
    }
    None
}

/// Replace only the active token, preserving surrounding draft text and leaving the caret after its trailing space.
pub fn complete_mention(text: &str, range: MentionRange, path: &str) -> InsertedReference {
    insert_reference(text, range.start, range.end, &format!("@{path}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn file(kind: &str, mime: &str) -> FileDescriptor { FileDescriptor { kind: Some(kind.into()), mime_type: Some(mime.into()), name: "a.txt".into(), size: 12 } }
    #[test]
    fn matches_only_the_whole_basename() {
        let files = ["README.md", "src/web/find.ts", "src/server/find.ts", "docs/notes.json", "notes.json.bak", "src/find.tsx"].map(str::to_string).to_vec();
        assert_eq!(match_project_file("README.md", &files), NameMatch::One { path: "README.md".into() });
        assert_eq!(match_project_file("notes.json", &files), NameMatch::One { path: "docs/notes.json".into() });
        assert_eq!(match_project_file("find.ts", &files), NameMatch::Many { paths: vec!["src/web/find.ts".into(), "src/server/find.ts".into()] });
        for name in ["notes", "find", "src", "Readme.md", "a.txt"] { assert_eq!(match_project_file(name, &files), NameMatch::None); }
    }
    #[test]
    fn rejects_empty_and_oversize_but_accepts_the_boundary() {
        let empty = FileDescriptor { size: 0, ..file("file", "") };
        assert!(upload_problem(&empty).unwrap().contains("a.txt is empty"));
        let big = FileDescriptor { name: "big.bin".into(), size: MAX_UPLOAD_BYTES + 1, ..file("file", "") };
        assert_eq!(upload_problem(&big).unwrap(), "big.bin is 8.0 MB; a file added to the project can be at most 8 MB");
        assert!(upload_problem(&FileDescriptor { size: MAX_UPLOAD_BYTES, ..file("file", "") }).is_none());
        assert_eq!(add_question(&["notes.json".into()]), "notes.json is not in the project — Add it to the project?");
        assert_eq!(add_question(&["a.txt".into(), "b.txt".into()]), "2 files are not in the project — Add them to the project?");
    }
    #[test]
    fn hints_for_other_files_only() {
        let png = file("file", "image/png");
        let json = file("file", "application/json");
        assert_eq!(drop_hint(&[png.clone()]), "Drop images to attach");
        assert_eq!(drop_hint(&[png, json]), "Drop images to attach, or files to reference");
        assert!(has_other_files(&[file("file", "")]));
        assert!(!has_other_files(&[file("string", "text/plain")]));
        assert_eq!(other_files(None).len(), 0);
    }
    #[test]
    fn completes_only_the_active_utf16_mention_address() {
        let text = "Fix 😀 then @main, keep this";
        let caret = utf16_len(text) - ", keep this".len();
        let range = mention_range(text, caret).expect("a token at the caret");
        let completed = complete_mention(text, range, "src/é😀.rs");
        assert_eq!(completed.text, "Fix 😀 then @src/é😀.rs , keep this");
        assert!(completed.text.starts_with("Fix 😀 then @src/é😀.rs"), "the sentence's existing prefix is untouched");
        assert_eq!(utf16_slice(&completed.text, completed.caret, completed.caret + 1), ",");
        assert_eq!(complete_mention("hi @", mention_range("hi @", 4).unwrap(), "a.rs").text, "hi @a.rs ");
        assert_eq!(complete_mention("@re al", mention_range("@re al", 3).unwrap(), "a.rs").text, "@a.rs al");
        for text in ["me@example.com", "@done already", "word@file"] { assert_eq!(mention_range(text, utf16_len(text)), None); }
    }

    #[test]
    fn inserts_and_replaces_with_correct_caret() {
        assert_eq!(insert_reference("", 0, 0, "@a.ts"), InsertedReference { text: "@a.ts ".into(), caret: 6 });
        assert_eq!(insert_reference("see", 3, 3, "@a.ts"), InsertedReference { text: "see @a.ts ".into(), caret: 10 });
        assert_eq!(insert_reference("see this", 3, 3, "@a.ts"), InsertedReference { text: "see @a.ts this".into(), caret: 10 });
        assert_eq!(insert_reference("see  now", 4, 4, "@a.ts"), InsertedReference { text: "see @a.ts now".into(), caret: 10 });
        assert_eq!(insert_reference("fix THIS now", 4, 8, "@a.ts"), InsertedReference { text: "fix @a.ts now".into(), caret: 10 });
        let one = insert_reference("see", 3, 3, "@a/b.ts");
        assert_eq!(insert_reference(&one.text, one.caret, one.caret, "@c.ts").text, "see @a/b.ts @c.ts ");
    }
}
