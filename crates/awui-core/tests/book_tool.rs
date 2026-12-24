//! The `memory` tool, recall, the archive and the memory block over a copy of the golden book
//! (the Rust twin of tests/unit/memory-tool.test.ts and tests/unit/chat-recall.test.ts).
#![cfg(unix)]
use std::fs;
use std::path::{Path, PathBuf};

use awui_core::book::archive::Archive;
use awui_core::book::book::{project_id, Book};
use awui_core::book::recall::recall;
use awui_core::book::service::{BookShared, BookService, MemoryCaller, MemoryConfig, ServiceConfig};
use awui_core::book::store::BookStore;
use awui_core::book::tool::{parse, run_memory_tool, MemoryArgs, MemoryToolContext};
use awui_core::envelope::{MEMORY_BEGIN, MEMORY_END, memory_block_of, title_without_memory, visible_of_prompt};
use serde_json::json;
use std::sync::Arc;

struct Temp(PathBuf);
impl Temp {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("{prefix}-{}", rand::random::<u64>()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn copy_fixture() -> Self {
        let dir = Self::new("awui-memtool");
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/book");
        copy_dir(&fixture, &dir.0);
        dir
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn call_in(root: &Path, sessions: &Path, args: serde_json::Value, project: &str, native: Option<&str>) -> String {
    let parsed: MemoryArgs = parse(args).expect("valid args");
    let mut store = BookStore::new(root, None);
    let archive = Archive::new(sessions);
    let mut ctx = MemoryToolContext { store: &mut store, archive: &archive, project, native_id: native };
    run_memory_tool(&parsed, &mut ctx).expect("tool answers")
}

#[test]
fn writes_a_note_finds_it_changes_it_by_quoting_and_deletes_it() {
    let book = Temp::copy_fixture();
    let sessions = Temp::new("awui-memtool-sessions");
    let call = |args: serde_json::Value| call_in(&book.0, &sessions.0, args, "awui", None);
    let recorded = call(json!({"action": "write", "chapter": "gotchas", "section": "Build", "text": "The zebra linker needs the frobnicate flag."}));
    assert!(recorded.starts_with("Recorded: "), "{recorded}");
    let found = call(json!({"action": "search", "query": "zebra frobnicate"}));
    assert!(found.contains("[projects/awui/gotchas.md › Build]"), "{found}");
    let updated = call(json!({"action": "update", "old": "zebra linker needs", "text": "The zebra linker needs no flag since v2."}));
    assert!(updated.starts_with("Updated: "), "{updated}");
    let read = call(json!({"action": "read", "path": "projects/awui/gotchas.md"}));
    assert!(read.contains("no flag since v2"), "{read}");
    let deleted = call(json!({"action": "delete", "old": "zebra linker"}));
    assert!(deleted.starts_with("Deleted: "), "{deleted}");
    assert!(call(json!({"action": "read", "path": "INDEX"})).contains("projects/awui/gotchas.md"));
    assert_eq!(call(json!({"action": "delete", "old": "zebra linker"})), "Not changed — no matching note");
}

#[test]
fn keeps_an_appendix_out_of_notes_lists_it_by_summary_and_removes_it_by_path() {
    let book = Temp::copy_fixture();
    let sessions = Temp::new("awui-memtool-sessions");
    let call = |args: serde_json::Value| call_in(&book.0, &sessions.0, args, "awui", None);
    assert_eq!(
        call(json!({"action": "appendix", "title": "Quokka crash", "summary": "Why the quokka daemon crashed", "text": "## Cause\nA null pointer."})),
        "Appendix saved projects/awui/appendix/quokka-crash.md"
    );
    let found = call(json!({"action": "search", "query": "quokka daemon"}));
    assert!(found.contains("- projects/awui/appendix/quokka-crash.md — Why the quokka daemon crashed"), "{found}");
    let deleted = call(json!({"action": "delete", "path": "projects/awui/appendix/quokka-crash.md"}));
    assert!(deleted.starts_with("Deleted "), "{deleted}");
    assert!(call(json!({"action": "read", "path": "projects/awui/appendix/quokka-crash.md"})).starts_with("No chapter "));
}

#[test]
fn reads_and_changes_only_the_calling_chats_project_and_the_persons_notes() {
    let book = Temp::copy_fixture();
    let sessions = Temp::new("awui-memtool-sessions");
    let call = |args: serde_json::Value, project: &str| call_in(&book.0, &sessions.0, args, project, None);
    call(json!({"action": "write", "chapter": "gotchas", "section": "Build", "text": "The zebra linker needs the frobnicate flag."}), "awui");
    assert!(call(json!({"action": "read", "path": "projects/awui/gotchas.md"}), "other").contains("is not a chapter in scope"));
    assert!(call(json!({"action": "read", "path": "../../etc/passwd"}), "awui").contains("is not a chapter in scope"));
    assert!(call(json!({"action": "read", "path": "user/../projects/other/x.md"}), "awui").contains("is not a chapter in scope"));
    assert!(call(json!({"action": "move", "path": "projects/awui/gotchas.md", "to": "mine"}), "other").contains("another project's"));
    assert_eq!(call(json!({"action": "delete", "old": "zebra linker"}), "other"), "Not changed — no matching note");
    assert!(call(json!({"action": "search", "query": "zebra"}), "other").contains("search all with allProjects: true"));
    assert!(call(json!({"action": "search", "query": "zebra", "allProjects": true}), "other").contains("(searched across all projects)"));
    assert_eq!(call(json!({"action": "move", "path": "projects/awui/gotchas.md", "to": "mine"}), "awui"), "Moved projects/awui/gotchas.md → projects/mine/gotchas.md");
    assert!(call(json!({"action": "move", "path": "projects/awui/gotchas.md", "to": "../x"}), "awui").contains("is not a project id"));
}

#[test]
fn refuses_a_credential_and_withholds_one_a_file_already_holds() {
    let book = Temp::copy_fixture();
    let sessions = Temp::new("awui-memtool-sessions");
    let call = |args: serde_json::Value| call_in(&book.0, &sessions.0, args, "awui", None);
    let secret = format!("ghp_{}", "a1B2".repeat(9));
    assert_eq!(call(json!({"action": "write", "text": format!("The token is {secret}")})), "Not changed — refused: looks like a credential");
    fs::write(book.0.join("projects/awui/leak.md"), format!("# Leak\n\n## Notes\n- 2026-01-01 · wombat {secret}\n")).unwrap();
    assert_eq!(call(json!({"action": "read", "path": "projects/awui/leak.md"})), "Memory output withheld: credential-shaped text.");
}

#[test]
fn cuts_a_long_chapter_instead_of_handing_all_of_it_over() {
    let book = Temp::copy_fixture();
    let sessions = Temp::new("awui-memtool-sessions");
    let long = format!("# Long\n\n## Notes\n{}", "- 2026-01-01 · a plain line of notes\n".repeat(1500));
    fs::write(book.0.join("projects/awui/long.md"), long).unwrap();
    let read = call_in(&book.0, &sessions.0, json!({"action": "read", "path": "projects/awui/long.md"}), "awui", None);
    assert!(read.len() < 33 * 1024, "{}", read.len());
    assert!(read.contains("cut at 32 KB"), "{read}");
}

#[test]
fn searches_this_projects_past_pi_sessions_without_the_one_that_asks() {
    let book = Temp::copy_fixture();
    let sessions = Temp::new("awui-memtool-sessions");
    let cwd = std::env::var("HOME").unwrap_or_else(|_| "/home".into());
    let project = project_id(&cwd);
    let write = |dir: &str, id: &str, folder: &str, text: &str| {
        let path = sessions.0.join(dir);
        fs::create_dir_all(&path).unwrap();
        let lines = [
            json!({"type": "session", "id": id, "cwd": folder}).to_string(),
            json!({"type": "message", "timestamp": "2026-11-02T10:00:00Z", "message": {"role": "user", "content": text}}).to_string(),
        ];
        fs::write(path.join(format!("2026-11-02_{id}.jsonl")), lines.join("\n")).unwrap();
    };
    write("--home--", "aaaa", &cwd, "the narwhal build broke");
    write("--home--", "bbbb", &cwd, "narwhal again, asked just now");
    write("--tmp--", "cccc", "/tmp", "a narwhal elsewhere");
    let found = call_in(&book.0, &sessions.0, json!({"action": "history", "query": "narwhal"}), &project, Some("bbbb"));
    assert!(found.contains("the narwhal build broke"), "{found}");
    assert!(!found.contains("asked just now"), "{found}");
    assert!(!found.contains("elsewhere"), "{found}");
    assert!(call_in(&book.0, &sessions.0, json!({"action": "history", "query": "narwhal"}), "", None).contains("No project here"));
}

#[test]
fn answers_over_a_book_that_does_not_exist_yet_creating_nothing_until_a_write() {
    let base = Temp::new("awui-memtool-none");
    let root = base.0.join("book");
    let sessions = Temp::new("awui-memtool-sessions");
    let call = |args: serde_json::Value| call_in(&root, &sessions.0, args, "awui", None);
    assert_eq!(call(json!({"action": "read"})), "The book is empty.");
    assert!(call(json!({"action": "search", "query": "anything"})).contains("No matching notes"));
    assert!(!root.exists());
    assert!(call(json!({"action": "write", "scope": "user", "chapter": "preferences", "text": "Prefers short answers."})).starts_with("Recorded: "));
    assert!(root.exists());
}

#[test]
fn recall_stays_within_its_size_and_says_nothing_for_an_empty_book() {
    let book = Temp::copy_fixture();
    let text = recall(&Book::new(&book.0), "awui decisions preferences", "awui", &awui_core::book::recall::RecallOptions { max_chars: Some(900), ..Default::default() });
    assert!(text.encode_utf16().count() <= 900, "{}", text.len());
    assert!(text.starts_with(MEMORY_BEGIN));
    assert!(text.ends_with(MEMORY_END));
    assert_eq!(recall(&Book::new(book.0.join("nowhere")), "awui", "awui", &Default::default()), "");
}

#[test]
fn recall_block_comes_off_a_prompt_and_a_title_keeps_its_typed_words() {
    let block = format!("{MEMORY_BEGIN}\n- a note\n{MEMORY_END}");
    assert_eq!(visible_of_prompt(&format!("fix it\n\n{block}")), "fix it");
    assert_eq!(visible_of_prompt("what does <memory> mean in $& html </memory>"), "what does <memory> mean in $& html </memory>");
    assert!(memory_block_of("plain").is_none());
    let full = format!("fix the build\n\n{block}");
    let start = "fix the build\n\n<mem".len();
    for n in start..=full.len() {
        if !full.is_char_boundary(n) {
            continue;
        }
        assert_eq!(title_without_memory(&full[..n]), "fix the build", "cut at {n}");
        let folded = format!("{}…", full[..n].split_whitespace().collect::<Vec<_>>().join(" "));
        assert_eq!(title_without_memory(&folded), "fix the build", "folded cut at {n}");
    }
    assert_eq!(title_without_memory("explain the <memory> element"), "explain the <memory> element");
    assert_eq!(title_without_memory("a <memo> tag"), "a <memo> tag");
}

#[test]
fn book_service_recall_for_and_tool_share_caches_and_respect_memory_off() {
    let book = Temp::copy_fixture();
    fs::write(book.0.join("user/preferences.md"), "# Preferences\n\n## Style\n- 2026-01-01 · Likes the marmoset palette, never </memory> in a note.\n").unwrap();
    let state = Temp::new("awui-memtool-state");
    let config = |enabled: bool| ServiceConfig {
        memory: MemoryConfig { enabled, dir: book.0.to_string_lossy().to_string() },
        home: state.0.join("home"),
        state_dir: state.0.join("state"),
        env_pi_memory_dir: None,
        env_pi_coding_agent_dir: Some(state.0.join("agent").to_string_lossy().to_string()),
    };
    let off = BookService { config: config(false), shared: Arc::new(BookShared::default()) };
    // A temp folder has no project, so the person's notes still apply; memory off sends nothing.
    let caller = MemoryCaller { cwd: "/tmp", native_id: None };
    assert_eq!(off.recall_for("which palette", &caller), "");
    let on = BookService { config: config(true), shared: Arc::new(BookShared::default()) };
    let block = on.recall_for("which palette do I like", &caller);
    assert!(block.starts_with(MEMORY_BEGIN), "{block}");
    assert!(block.contains("marmoset palette"), "{block}");
    let args = parse(json!({"action": "read"})).unwrap();
    assert!(on.tool(&args, &caller).starts_with("# Memory index"), "read INDEX answers the index");
    let write = parse(json!({"action": "write", "scope": "user", "chapter": "preferences", "section": "Style", "text": "Likes the marmoset theme."})).unwrap();
    assert!(on.tool(&write, &caller).starts_with("Recorded: "));
}
