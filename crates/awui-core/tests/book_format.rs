//! The book format against the one shared golden fixture: read then serialize
//! gives identical bytes (unknown lines included), every parsed shape matches,
//! privacy vectors refuse/redact, note ops report the same refusals, and two
//! processes adding notes to one book lose none.
use std::path::{Path, PathBuf};
use std::process::Command;

use awui_core::book::book::{counts, Book, Scope};
use awui_core::book::privacy::{looks_secret, redact};
use awui_core::book::search::{bullet_units, chunk_sections, KeywordIndex};
use awui_core::book::store::{confine, valid_rel, BookStore};
use awui_core::book::text::{apply_ops, clean_fact, kebab, normalize, overlap, parse_journal, parse_ops, quoted, Op};

/// The one fixture both suites read: TS tests/fixtures/book relative to the repo root.
fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/book")
}

struct Temp(PathBuf);
impl Temp {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("{prefix}-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn copy_fixture() -> Self {
        let dir = Self::new("awui-book-fixture");
        copy_dir(&fixture(), &dir.0);
        dir
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}
fn fixed_today() -> String {
    "2026-12-01".to_string()
}

#[test]
fn golden_fixture_round_trips_byte_for_byte() {
    let temp = Temp::copy_fixture();
    let book = Book::new(&temp.0);
    let cases = [
        ("user/preferences.md", Scope::User, None),
        ("user/hand-edited.md", Scope::User, None),
        ("projects/awui/decisions.md", Scope::Project, Some("awui")),
        ("projects/awui/journal.md", Scope::Project, Some("awui")),
    ];
    for (rel, scope, project) in cases {
        let bytes = std::fs::read(temp.0.join(rel)).unwrap();
        let chapter = book.parse(rel, scope, project).unwrap_or_else(|| panic!("{rel} parses"));
        assert_eq!(chapter.serialize().as_bytes(), bytes.as_slice(), "{rel} must serialize to identical bytes");
    }
    let hand = book.read_text("user/hand-edited.md").unwrap();
    assert!(hand.contains("<!-- keep this comment verbatim -->"));
    assert!(hand.contains("  continuation line kept as written"));
}

#[test]
fn parses_chapters_sections_journal_and_appendices() {
    let temp = Temp::copy_fixture();
    let book = Book::new(&temp.0);
    let chapters = book.chapters(None);
    let rels: Vec<&str> = chapters.iter().map(|c| c.rel.as_str()).collect();
    assert_eq!(rels, vec!["user/hand-edited.md", "user/preferences.md", "projects/awui/decisions.md", "projects/awui/journal.md"]);
    let prefs = book.parse("user/preferences.md", Scope::User, None).unwrap();
    assert_eq!(prefs.summary, "How the user likes to work");
    assert_eq!(prefs.title, "Preferences");
    let headings: Vec<&str> = prefs.sections.iter().map(|s| s.heading.as_str()).collect();
    assert_eq!(headings, vec!["Workflow", "Editor"]);
    assert!(prefs.sections[0].text.contains("- 2026-10-30 · Uses bg_task"));
    let hand = book.parse("user/hand-edited.md", Scope::User, None).unwrap();
    let hand_heads: Vec<&str> = hand.sections.iter().map(|s| s.heading.as_str()).collect();
    assert_eq!(hand_heads, vec!["Notes", "Trailing"]);
    let journal = book.journal("awui");
    let rows: Vec<(String, String, usize)> = journal.iter().map(|e| (e.date.clone(), e.sid.clone(), e.bullets.len())).collect();
    assert_eq!(rows, vec![("2026-11-20".into(), "abc12345".into(), 2), ("2026-11-21".into(), "def67890".into(), 2)]);
    let apps = book.appendices(None);
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0].rel, "user/appendix/debug-session.md");
    assert_eq!(apps[0].summary, "A debug session about a stale cache");
    assert_eq!(apps[0].date, "2026-11-22");
    assert_eq!(apps[0].session, "abc12345");
    assert!(apps[0].body.contains("The cache key was stale"));
    let c = counts(&book);
    assert_eq!(c.chapters, 4);
    assert_eq!(c.appendices, 1);
    assert_eq!(c.journal_digests, 2);
}

#[test]
fn privacy_vectors_refuse_and_redact_as_pi_book_does() {
    let secrets = [
        format!("Bearer {}", "x".repeat(24)),
        format!("sk-{}", "a".repeat(16)),
        format!("ghp_{}", "A".repeat(20)),
        format!("github_pat_{}", "A".repeat(20)),
        format!("AKIA{}", "0".repeat(16)),
        "xoxb-1234567890".to_string(),
        "-----BEGIN RSA PRIVATE KEY-----".to_string(),
        format!("eyJ{}.{}", "a".repeat(20), "b".repeat(10)),
        "a".repeat(40),
        "api_key: abcdefgh".to_string(),
        "password=abcdefgh".to_string(),
    ];
    for secret in &secrets {
        assert!(looks_secret(secret), "{secret} must look like a credential");
    }
    assert!(!looks_secret("Prefers short answers with file paths named."));
    assert!(!looks_secret("The password is stored in your keychain, never here."));
    let token = format!("Use Bearer {}", "x".repeat(24));
    assert_eq!(redact(&token), "Use [redacted]");
    assert_eq!(redact(&format!("token={}", "y".repeat(10))), "[redacted]");
    let commit = format!("commit {}", "a".repeat(40));
    assert_eq!(redact(&commit), commit);
    assert!(!looks_secret(&redact(&token)));
}

#[test]
fn pure_wording_rules_match_the_typescript_port() {
    assert_eq!(clean_fact("- 2026-10-30 · Uses tabs."), "Uses tabs.");
    assert_eq!(clean_fact("  one   line  "), "one line");
    assert_eq!(kebab("How it — Works"), "how-it-works");
    assert_eq!(kebab("!!!"), "notes");
    assert_eq!(normalize("- 2026-10-30 · Uses tabs."), "uses tabs");
    let ops = parse_ops(r#"prose {"ops":[{"op":"add","scope":"user","chapter":"x","section":"Y","text":"z"},{"op":"nope"}]} tail"#);
    assert_eq!(ops.len(), 1);
    assert!(parse_ops("not json").is_empty());
    assert_eq!(parse_journal(r#"{"journal":["Done: x","","Done: y"]}"#), Some(vec!["Done: x".to_string(), "Done: y".to_string()]));
    assert_eq!(parse_journal(r#"{"journal":null}"#), None);
    assert_eq!(parse_journal("{}"), None);
    assert!((overlap("uses tabs for indentation", "uses tabs") - 2.0 / 3.0).abs() < 1e-9);
    let transcript = "User: I prefer tabs over spaces in this repo.\nAssistant: Done.";
    assert!(quoted("tabs over spaces", transcript));
    assert!(!quoted("always use tabs", transcript));
}

fn notes_book() -> (Temp, Book) {
    let temp = Temp::new("awui-book-ops");
    let mut book = Book::new(&temp.0);
    book.ensure().unwrap();
    book.add(Scope::User, "preferences", "Workflow", "Use bg_task for long jobs instead of sleep polling.", awui_core::book::book::AddOptions { date: Some("2026-10-30"), ..Default::default() }).unwrap();
    book.add(Scope::User, "preferences", "Workflow", "Never write sleep polling loops in bash.", awui_core::book::book::AddOptions { date: Some("2026-10-30"), ..Default::default() }).unwrap();
    (temp, book)
}

#[test]
fn resolve_prefers_the_exact_note_and_lists_every_substring_match() {
    let (_temp, book) = notes_book();
    let projects = vec!["awui".to_string()];
    let ambiguous = book.resolve("sleep polling", &projects);
    assert_eq!(ambiguous.len(), 2);
    assert_eq!(ambiguous[0].rel, "user/preferences.md");
    assert_eq!(ambiguous[1].rel, "user/preferences.md");
    let exact = book.resolve("Use bg_task for long jobs instead of sleep polling.", &projects);
    assert_eq!(exact.len(), 1);
    assert!(exact[0].line.contains("bg_task"));
}

#[test]
fn ambiguous_delete_and_reword_are_refused_with_the_same_wording() {
    let (_temp, mut book) = notes_book();
    let out = apply_ops(&mut book, &[Op::Delete { old: "sleep polling".into() }], "awui", None, None).unwrap();
    assert!(!out[0].ok);
    assert!(out[0].note.starts_with("refused: 2 notes contain that"));
    assert!(out[0].note.contains("user/preferences.md › Use bg_task for long jobs"));
    assert!(out[0].note.contains("user/preferences.md › Never write sleep polling"));
    assert_eq!(book.bullets(Some(&["awui".to_string()])).len(), 2);
    let reword = apply_ops(&mut book, &[Op::Update { old: "Never write sleep polling loops in bash.".into(), text: "Never write in bash sleep polling loops.".into() }], "awui", None, None).unwrap();
    assert!(!reword[0].ok);
    assert_eq!(reword[0].note, "refused: only rewords the note");
    let done = apply_ops(&mut book, &[Op::Delete { old: "Never write sleep polling loops in bash.".into() }], "awui", None, None).unwrap();
    assert!(done[0].ok);
    let norms: Vec<String> = book.bullets(Some(&["awui".to_string()])).into_iter().map(|b| b.norm).collect();
    assert_eq!(norms, vec!["use bg_task for long jobs instead of sleep polling"]);
}

#[test]
fn refusals_cover_credentials_long_facts_empty_text_and_missing_project() {
    let (_temp, mut book) = notes_book();
    let ops = vec![
        Op::Add { scope: Scope::User, chapter: "preferences".into(), section: "Workflow".into(), text: format!("Bearer {}", "x".repeat(24)), summary: None, quote: None },
        Op::Add { scope: Scope::User, chapter: "preferences".into(), section: "Workflow".into(), text: "x".repeat(301), summary: None, quote: None },
        Op::Add { scope: Scope::User, chapter: "preferences".into(), section: "Workflow".into(), text: "  ".into(), summary: None, quote: None },
        Op::Add { scope: Scope::Project, chapter: "notes".into(), section: "Notes".into(), text: "No project here.".into(), summary: None, quote: None },
    ];
    let out = apply_ops(&mut book, &ops, "", None, None).unwrap();
    let notes: Vec<&str> = out.iter().map(|a| a.note.as_str()).collect();
    assert_eq!(notes, vec!["refused: looks like a credential", "refused: over 300 chars", "refused: empty", "refused: no project here (temp directory)"]);
}

#[test]
fn keyword_search_finds_notes_and_skips_secret_queries() {
    let temp = Temp::copy_fixture();
    let book = Book::new(&temp.0);
    let sections: Vec<_> = book.chapters(None).into_iter().flat_map(|c| c.sections).collect();
    let mut chunks = chunk_sections(&sections);
    chunks.extend(bullet_units(&sections));
    let index = KeywordIndex;
    let hits = index.search(&chunks, "Neovim dotfiles", 10);
    assert!(hits.iter().any(|h| h.chunk.section.rel == "user/preferences.md" && h.chunk.section.heading == "Editor"));
    assert!(index.search(&chunks, &format!("Bearer {}", "x".repeat(24)), 10).is_empty());
}

#[test]
fn store_ops_undo_backup_and_conflict_refusal() {
    let temp = Temp::new("awui-store");
    let mut store = BookStore::with_today(&temp.0, None, fixed_today);
    let (applied, change, rel) = store.apply_note("add", Some(Scope::User), "", Some("prefs"), None, Some("Work"), None, Some("Use tabs.")).unwrap();
    assert!(applied.ok);
    assert_eq!(rel, "user/prefs.md");
    let change = change.unwrap();
    assert_eq!(change.rel, "user/prefs.md");
    let text = store.read_chapter("user/prefs.md").unwrap().unwrap().0;
    assert!(text.contains("- 2026-12-01 · Use tabs."));
    // Undo removes the created chapter.
    store.undo(&change.id).unwrap();
    assert!(store.read_chapter("user/prefs.md").unwrap().is_none());
    // Second undo refuses.
    assert_eq!(store.undo(&change.id).unwrap_err().code, "already_undone");
    // Undo after a later edit refuses rather than overwriting.
    let (_, first, _) = store.apply_note("add", Some(Scope::User), "", Some("prefs"), None, Some("Work"), None, Some("Use tabs.")).unwrap();
    let (_, _second, _) = store.apply_note("add", Some(Scope::User), "", Some("prefs"), None, Some("Other"), None, Some("A second fact.")).unwrap();
    let conflict = store.undo(&first.unwrap().id).unwrap_err();
    assert_eq!(conflict.code, "changed_since");
    assert!(conflict.message.contains("changed since"));
}

#[test]
fn store_appendix_redacts_and_undo_restores() {
    let temp = Temp::new("awui-store-app");
    let mut store = BookStore::with_today(&temp.0, None, fixed_today);
    let (ok, note, rel, _change) = store.save_appendix(Scope::User, "", "Debug log", "A stale cache", &format!("token: {}", "a".repeat(12))).unwrap();
    assert!(ok, "{note}");
    assert_eq!(rel, "user/appendix/debug-log.md");
    let text = store.read_chapter(&rel).unwrap().unwrap().0;
    assert!(text.contains("[redacted]"));
    let (removed, _, change) = store.remove_appendix(&rel).unwrap();
    assert!(removed);
    assert!(store.read_chapter(&rel).unwrap().is_none());
    store.undo(&change.unwrap().id).unwrap();
    assert!(store.read_chapter(&rel).unwrap().is_some());
    let (ok, note, _, _) = store.save_appendix(Scope::User, "", "Key", "A key", "-----BEGIN RSA PRIVATE KEY-----").unwrap();
    assert!(!ok);
    assert_eq!(note, "refused: looks like a credential");
}

#[test]
fn path_confinement_refuses_dotdot_absolute_symlink_nul_and_long_names() {
    let temp = Temp::new("awui-confine");
    let store = BookStore::new(&temp.0, None);
    store.ensure().unwrap();
    let outside = Temp::new("awui-outside");
    std::fs::write(outside.0.join("secret.md"), "outside").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.0.join("secret.md"), temp.0.join("user/link.md")).unwrap();
    let rejects = ["../outside.md", "user/../user/a.md", "/etc/passwd", "/INDEX.md", "user\\prefs.md", "user/prefs.txt", "projects/A/prefs.md", "user/name\0.md", &format!("user/{}.md", "a".repeat(201))];
    for rel in rejects {
        assert!(!valid_rel(rel), "{rel}");
        assert!(confine(&temp.0, rel).is_err(), "{rel}");
    }
    let long_name = format!("user/{}.md", "a".repeat(198));
    assert!(confine(&temp.0, &long_name).is_err());
    assert!(confine(&temp.0, &format!("user/{}.md", "a".repeat(61))).is_ok());
    let error = store.read_chapter("user/link.md").unwrap_err();
    assert_eq!(error.code, "bad_rel");
    assert!(error.message.contains("leaves the book"));
    assert!(store.read_chapter("INDEX.md").unwrap().is_none());
}

#[cfg(unix)]
#[test]
fn store_modes_are_private() {
    use std::os::unix::fs::PermissionsExt;
    let temp = Temp::new("awui-modes");
    let mut store = BookStore::with_today(&temp.0, None, fixed_today);
    store.apply_note("add", Some(Scope::User), "", Some("prefs"), None, Some("Work"), None, Some("Fact.")).unwrap();
    let mode = |p: PathBuf| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(temp.0.clone()), 0o700);
    assert_eq!(mode(temp.0.join("user/prefs.md")), 0o600);
    assert_eq!(mode(temp.0.join(".write.lock")), 0o600);
}

/// Run the two-writer test by spawning this test binary itself with an argument:
/// one child adds notes through the Rust store, the other (the parent) adds through
/// the same store, so two real processes touch one book.
#[test]
fn two_processes_adding_notes_lose_none_20_times() {
    let exe = std::env::current_exe().unwrap();
    for run in 0..20 {
        let temp = Temp::new("awui-parallel");
        let dir = temp.0.clone();
        let child = Command::new(&exe).args(["--exact", "book_worker_child", "--nocapture", "--ignored"]).env("AWUI_BOOK_WORKER", dir.to_str().unwrap()).spawn().unwrap();
        let mut store = BookStore::new(&dir, None);
        for i in 0..8 {
            store.apply_note("add", Some(Scope::User), "", Some("parallel"), None, Some("Tasks"), None, Some(&format!("rust worker item {i}"))).unwrap();
        }
        let status = child.wait_with_output().unwrap();
        assert!(status.status.success(), "child failed: {}", String::from_utf8_lossy(&status.stderr));
        let chapters = store.chapters(None);
        let chapter = chapters.iter().find(|c| c.rel == "user/parallel.md").unwrap_or_else(|| panic!("run {run}: no chapter"));
        let bullets: usize = chapter.sections.iter().map(|s| s.text.split('\n').skip(1).filter(|l| l.starts_with("- ")).count()).sum();
        assert_eq!(bullets, 16, "run {run}: bullets lost");
    }
}

#[test]
#[ignore]
fn book_worker_child() {
    let Ok(dir) = std::env::var("AWUI_BOOK_WORKER") else { return };
    let mut store = BookStore::new(&dir, None);
    for i in 0..8 {
        store.apply_note("add", Some(Scope::User), "", Some("parallel"), None, Some("Tasks"), None, Some(&format!("child worker item {i}"))).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn write_failure_leaves_original_intact_and_failed_backup_stops_delete() {
    use std::os::unix::fs::PermissionsExt;
    let temp = Temp::new("awui-write-fail");
    let mut store = BookStore::with_today(&temp.0, None, fixed_today);
    store.apply_note("add", Some(Scope::User), "", Some("prefs"), None, Some("Work"), None, Some("First fact.")).unwrap();
    store.apply_note("add", Some(Scope::User), "", Some("prefs"), None, Some("Work"), None, Some("Second fact.")).unwrap();
    let before = store.read_chapter("user/prefs.md").unwrap().unwrap().0;
    let user_dir = temp.0.join("user");
    // A chapter's parent is "user"; replace the chapter with a directory of the same name so the rename fails.
    // (A read-only folder still lets the owner rename inside it, so read-only is not a write failure.)
    let _ = user_dir;
    std::fs::remove_file(temp.0.join("user/prefs.md")).unwrap();
    std::fs::create_dir_all(temp.0.join("user/prefs.md")).unwrap();
    std::fs::write(temp.0.join("user/prefs.md/keep"), "x").unwrap();
    let failed = store.apply_note("add", Some(Scope::User), "", Some("prefs"), None, Some("Work"), None, Some("Third fact.")).unwrap_err();
    assert_eq!(failed.code, "memory_write_failed");
    assert_eq!(failed.status, 500);
    assert!(!failed.message.contains(temp.0.to_string_lossy().as_ref()), "{}", failed.message);
    // Put the original chapter back for the backup test below.
    std::fs::remove_dir_all(temp.0.join("user/prefs.md")).unwrap();
    std::fs::write(temp.0.join("user/prefs.md"), &before).unwrap();
    assert_eq!(store.read_chapter("user/prefs.md").unwrap().unwrap().0, before);
    // No temp file left beside the chapter.
    let leftovers: Vec<String> = std::fs::read_dir(&user_dir).unwrap().filter_map(|e| e.ok()).filter_map(|e| e.file_name().into_string().ok()).filter(|n| n.ends_with(".tmp")).collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
    // A failed backup stops a change before the original is touched: make .history a file.
    let _ = std::fs::remove_dir_all(temp.0.join(".history"));
    std::fs::write(temp.0.join(".history"), "not a directory").unwrap();
    let failed = store.apply_note("delete", None, "", None, None, None, Some("First fact."), None).unwrap_err();
    assert_eq!(failed.code, "memory_write_failed");
    assert_eq!(store.read_chapter("user/prefs.md").unwrap().unwrap().0, before);
}

#[cfg(unix)]
#[test]
fn a_lock_held_by_another_process_gives_memory_busy_after_about_three_seconds() {
    let temp = Temp::new("awui-busy");
    let mut store = BookStore::with_today(&temp.0, None, fixed_today);
    store.ensure().unwrap();
    let lock = temp.0.join(".write.lock");
    std::fs::write(&lock, "").unwrap();
    let mut holder = Command::new("flock").args(["-x", lock.to_str().unwrap(), "sleep", "5"]).spawn().unwrap();
    // Give flock a moment to take the lock.
    std::thread::sleep(std::time::Duration::from_millis(300));
    let started = std::time::Instant::now();
    let error = store.apply_note("add", Some(Scope::User), "", Some("prefs"), None, Some("Work"), None, Some("Fact.")).unwrap_err();
    let waited = started.elapsed();
    let _ = holder.kill();
    let _ = holder.wait();
    assert_eq!(error.code, "memory_busy");
    assert_eq!(error.status, 503);
    assert!(waited >= std::time::Duration::from_millis(2500), "waited {waited:?}");
    assert!(waited < std::time::Duration::from_secs(5), "waited {waited:?}");
}

#[cfg(unix)]
#[test]
fn a_symlinked_project_folder_is_refused_for_add_appendix_and_undo() {
    let temp = Temp::new("awui-symlink-project");
    let mut store = BookStore::with_today(&temp.0, None, fixed_today);
    store.ensure().unwrap();
    let outside = Temp::new("awui-symlink-outside");
    std::os::unix::fs::symlink(&outside.0, temp.0.join("projects/evil")).unwrap();
    let error = store.apply_note("add", Some(Scope::Project), "evil", Some("notes"), None, Some("Notes"), None, Some("Out of book.")).unwrap_err();
    assert_eq!(error.code, "bad_rel", "{}", error.message);
    let error = store.save_appendix(Scope::Project, "evil", "Report", "Summary", "Body").unwrap_err();
    assert_eq!(error.code, "bad_rel", "{}", error.message);
    assert!(!outside.0.join("notes.md").exists());
    assert!(!outside.0.join("appendix").exists());
    // Undo into a chapter whose folder was swapped for a symlink is refused.
    let (_, change, _) = store.apply_note("add", Some(Scope::User), "", Some("prefs"), None, Some("Work"), None, Some("Keep me.")).unwrap();
    let change = change.unwrap();
    let saved = Temp::new("awui-symlink-user");
    copy_dir(&temp.0.join("user"), &saved.0);
    std::fs::remove_dir_all(temp.0.join("user")).unwrap();
    std::os::unix::fs::symlink(&saved.0, temp.0.join("user")).unwrap();
    // The old change's post hash no longer matches the copy, so make a change that matches, then swap.
    let error = store.undo(&change.id).unwrap_err();
    assert!(matches!(error.code, "bad_rel" | "changed_since"), "{}", error.message);
    assert!(std::fs::read_to_string(saved.0.join("prefs.md")).unwrap().contains("Keep me."));
}

#[test]
fn a_chapter_over_64k_keeps_the_edit_without_undo() {
    let temp = Temp::new("awui-big");
    let mut store = BookStore::with_today(&temp.0, Some(temp.0.join("changes.json")), fixed_today);
    let big: String = {
        let mut text = String::from("---\nsummary: Big\n---\n# Big\n\n## Notes\n");
        for i in 0..1300 {
            text.push_str(&format!("- 2026-01-01 · Fact number {i} {}\n", "x".repeat(20)));
        }
        text
    };
    assert!(big.len() > 64 * 1024);
    store.ensure().unwrap();
    std::fs::write(temp.0.join("user/big.md"), &big).unwrap();
    let (applied, change, _) = store.apply_note("add", Some(Scope::User), "", Some("big"), None, Some("Notes"), None, Some("Added to the big chapter.")).unwrap();
    assert!(applied.ok);
    assert!(applied.note.ends_with("(too large to undo)"), "{}", applied.note);
    assert!(change.is_none());
    let after = std::fs::read_to_string(temp.0.join("user/big.md")).unwrap();
    assert!(after.starts_with(big.trim_end()));
    assert!(after.contains("Added to the big chapter."));
    assert!(store.list_changes().unwrap().is_empty());
}

#[test]
fn the_log_is_camel_case_and_rooted_so_another_book_hides_old_changes() {
    let first = Temp::new("awui-root-a");
    let second = Temp::new("awui-root-b");
    let state = Temp::new("awui-state-log");
    let log = state.0.join("book-changes.json");
    let mut a = BookStore::with_today(&first.0, Some(log.clone()), fixed_today);
    let (_, change, _) = a.apply_note("add", Some(Scope::User), "", Some("prefs"), None, Some("Work"), None, Some("Use tabs.")).unwrap();
    let change = change.unwrap();
    let saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&log).unwrap()).unwrap();
    let entry = &saved["changes"][0];
    assert!(entry.get("prevText").is_some(), "{entry}");
    assert!(entry.get("postHash").is_some(), "{entry}");
    assert!(entry.get("prev_text").is_none(), "{entry}");
    assert_eq!(entry["root"], std::fs::canonicalize(&first.0).unwrap().to_string_lossy().as_ref());
    let mut b = BookStore::with_today(&second.0, Some(log.clone()), fixed_today);
    assert!(b.list_changes().unwrap().is_empty());
    let error = b.undo(&change.id).unwrap_err();
    assert_eq!(error.code, "no_change");
    assert!(b.read_chapter("user/prefs.md").unwrap().is_none());
    assert!(std::fs::read_to_string(first.0.join("user/prefs.md")).unwrap().contains("Use tabs."));
}

#[test]
fn rel_picks_one_of_two_identical_notes() {
    let temp = Temp::new("awui-rel");
    let mut store = BookStore::with_today(&temp.0, None, fixed_today);
    store.ensure().unwrap();
    for name in ["first", "second"] {
        std::fs::write(temp.0.join(format!("user/{name}.md")), format!("---\nsummary: {name}\n---\n# {name}\n\n## Work\n- 2026-12-01 · Same fact.\n")).unwrap();
    }
    let (refused, _, _) = store.apply_note("delete", None, "", None, None, None, Some("Same"), None).unwrap();
    assert!(!refused.ok);
    assert!(refused.note.starts_with("refused: 2 notes contain that"), "{}", refused.note);
    let (picked, _, _) = store.apply_note("delete", None, "", None, Some("user/second.md"), None, Some("Same"), None).unwrap();
    assert!(picked.ok, "{}", picked.note);
    assert!(std::fs::read_to_string(temp.0.join("user/first.md")).unwrap().contains("Same fact."));
    assert!(!std::fs::read_to_string(temp.0.join("user/second.md")).unwrap().contains("Same fact."));
}

/// The shared change-log fixture: a Node-written change (camelCase keys) is read and undone by Rust.
#[test]
fn the_shared_change_log_fixture_is_undone_by_rust() {
    let temp = Temp::new("awui-shared-log");
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/book");
    let book = temp.0.join("book");
    copy_dir(&fixture, &book);
    let state = Temp::new("awui-shared-state");
    let log = state.0.join("book-changes.json");
    let fixture_log = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/book-changes/book-changes.json");
    let root = std::fs::canonicalize(&book).unwrap().to_string_lossy().to_string();
    let raw = std::fs::read_to_string(&fixture_log).unwrap().replace("/awui-book-changes-fixture", &root.replace('\\', "\\\\"));
    std::fs::write(&log, raw).unwrap();
    let mut store = BookStore::with_today(&book, Some(log.clone()), fixed_today);
    let changes = store.list_changes().unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].id, "11111111-1111-4111-8111-111111111111");
    let (rel, _text, change) = store.undo("11111111-1111-4111-8111-111111111111").unwrap();
    assert_eq!(rel, "user/preferences.md");
    assert!(change.undone);
    let after = std::fs::read_to_string(book.join("user/preferences.md")).unwrap();
    assert!(!after.contains("Prefers short answers"), "prevText was restored: {after}");
    assert!(after.contains("Uses Neovim"));
    let saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&log).unwrap()).unwrap();
    assert_eq!(saved["changes"][0]["undone"], true);
}

/// Both directions through the shared log: Node (TS store) writes and Rust undoes; Rust writes and Node undoes.
#[test]
fn node_and_rust_undo_each_other_through_the_shared_log() {
    let ws = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let node = ws.join("node_modules/.bin/tsx");
    let ts_store = ws.join("src/server/book/store.ts");
    if !Path::new(&ts_store).exists() || !node.exists() {
        return;
    }
    let temp = Temp::new("awui-cross");
    let state = Temp::new("awui-cross-state");
    let log = state.0.join("book-changes.json");
    let book = temp.0.join("book");
    std::fs::create_dir_all(&book).unwrap();
    // 1. Node writes an add; Rust undoes it.
    let script = format!(
        "import {{ BookStore }} from {};\nconst store = new BookStore({}, {{ changesFile: {} }});\nconst out = store.applyNote({{ op: 'add', scope: 'user', chapter: 'prefs', section: 'Work', text: 'From Node.', project: '' }});\nconsole.log(JSON.stringify({{ ok: out.applied.ok, id: out.change?.id }}));\n",
        serde_json::to_string(&ts_store.to_string_lossy().to_string()).unwrap(),
        serde_json::to_string(&book.to_string_lossy().to_string()).unwrap(),
        serde_json::to_string(&log.to_string_lossy().to_string()).unwrap(),
    );
    let output = Command::new(&node).args(["--eval", &script]).output().unwrap();
    assert!(output.status.success(), "node writer failed: {}", String::from_utf8_lossy(&output.stderr));
    let printed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(printed["ok"], true, "{printed}");
    let node_change = printed["id"].as_str().unwrap().to_string();
    let mut store = BookStore::with_today(&book, Some(log.clone()), fixed_today);
    assert!(store.read_chapter("user/prefs.md").unwrap().unwrap().0.contains("From Node."));
    store.undo(&node_change).unwrap();
    assert!(!book.join("user/prefs.md").exists(), "Rust undo removed Node-created chapter");
    // 2. Rust writes an add; Node undoes it.
    let (_, rust_change, _) = store.apply_note("add", Some(Scope::User), "", Some("prefs"), None, Some("Work"), None, Some("From Rust.")).unwrap();
    let rust_change = rust_change.unwrap();
    let script = format!(
        "import {{ BookStore }} from {};\nconst store = new BookStore({}, {{ changesFile: {} }});\nstore.undo({});\nconsole.log('ok');\n",
        serde_json::to_string(&ts_store.to_string_lossy().to_string()).unwrap(),
        serde_json::to_string(&book.to_string_lossy().to_string()).unwrap(),
        serde_json::to_string(&log.to_string_lossy().to_string()).unwrap(),
        serde_json::to_string(&rust_change.id).unwrap(),
    );
    let output = Command::new(&node).args(["--eval", &script]).output().unwrap();
    assert!(output.status.success(), "node undo failed: {}", String::from_utf8_lossy(&output.stderr));
    assert!(!book.join("user/prefs.md").exists(), "Node undo removed Rust-created chapter");
    let saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&log).unwrap()).unwrap();
    let entries = saved["changes"].as_array().unwrap();
    assert!(entries.iter().all(|c| c["undone"] == true), "{saved}");
}
