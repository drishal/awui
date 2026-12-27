//! Pin persistence failures and recovery are observable through the real filesystem, inside a per-test temp directory.
use std::{path::{Path, PathBuf}, sync::Mutex};

use awui_link::{grants::Grant, protocol::Level, store::{ComputerRecord, ComputerStore, MAX_COMPUTERS, NewComputer, StoreError}};

static FIXTURES: Mutex<()> = Mutex::new(());
struct Fixture { root: PathBuf, _guard: std::sync::MutexGuard<'static, ()> }
impl Fixture {
    fn new(name: &str) -> Self {
        let guard = FIXTURES.lock().unwrap_or_else(|poison| poison.into_inner());
        let root = std::env::temp_dir().join(format!("awui-link-store-{name}-{}", rand::random::<u64>()));
        std::fs::create_dir(&root).unwrap();
        Self { root, _guard: guard }
    }
    fn path(&self) -> &Path { &self.root }
}
impl Drop for Fixture {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.root); }
}

fn computer(index: usize) -> NewComputer {
    NewComputer::new(format!("computer-{index}"), format!("Computer {index}"), format!("{:064x}", index + 1), Level::SeeSessions, 100)
}

#[test]
fn insert_update_revoke_and_unlink_survive_reloads() {
    let fixture = Fixture::new("mutations");
    let file = fixture.path().join("link/computers.json");
    let mut store = ComputerStore::load(&file).unwrap();
    let mut grant = Grant::new(Level::RunAgents);
    grant.folders.push(fixture.path().to_path_buf());
    grant.harnesses.push("fake".into());
    let mut new = computer(0);
    new.grant = grant.clone();
    let inserted = store.insert(new).unwrap();
    assert_eq!(inserted.grant, grant);
    assert_eq!(inserted.created_at, 100);
    assert!(!inserted.revoked);
    store.mark_seen("computer-0", 200).unwrap();
    store.rename("computer-0", "Desk").unwrap();
    store.revoke("computer-0").unwrap();
    assert_eq!(store.get("computer-0").unwrap().last_seen, Some(200));
    let loaded = ComputerStore::load(&file).unwrap();
    assert_eq!(loaded.records(), store.records());
    store.unlink("computer-0").unwrap();
    assert!(ComputerStore::load(&file).unwrap().records().is_empty());
    assert!(matches!(store.unlink("computer-0"), Err(StoreError::UnknownComputer(_))));
}

#[test]
fn a_leftover_temp_file_from_a_torn_write_does_not_replace_the_last_good_document() {
    let fixture = Fixture::new("torn");
    let file = fixture.path().join("link/computers.json");
    let mut store = ComputerStore::load(&file).unwrap();
    store.insert(computer(0)).unwrap();
    let original = std::fs::read(&file).unwrap();
    let temporary = file.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&temporary, b"{not even json").unwrap();
    // Another temp spelling is ignored as well; no fallback parsing of an incomplete replacement is allowed.
    let completed = ComputerStore::load(&file).unwrap();
    assert_eq!(completed.records(), store.records());
    assert_eq!(std::fs::read(&file).unwrap(), original);

    store.rename("computer-0", "Still safe").unwrap();
    assert!(!temporary.exists());
    let loaded = ComputerStore::load(&file).unwrap();
    assert_eq!(loaded.get("computer-0").unwrap().name, "Still safe");
    assert!(!String::from_utf8(std::fs::read(&file).unwrap()).unwrap().contains("not even json"));
}

#[test]
fn the_sixty_four_computer_bound_and_duplicate_pin_rules_hold() {
    let fixture = Fixture::new("capacity");
    let file = fixture.path().join("link/computers.json");
    let mut store = ComputerStore::load(&file).unwrap();
    store.insert(computer(0)).unwrap();
    assert!(matches!(store.insert(computer(0)), Err(StoreError::DuplicateId(_))));
    let mut same_identity = computer(65);
    same_identity.id = "different-id".into();
    same_identity.fingerprint = computer(0).fingerprint;
    assert!(matches!(store.insert(same_identity), Err(StoreError::DuplicateFingerprint)));
    for index in 1..MAX_COMPUTERS {
        store.insert(computer(index)).unwrap();
    }
    assert_eq!(store.records().len(), MAX_COMPUTERS);
    assert!(matches!(store.insert(computer(64)), Err(StoreError::AtCapacity)));
    store.unlink("computer-0").unwrap();
    assert!(store.insert(computer(64)).is_ok());
    assert_eq!(ComputerStore::load(&file).unwrap().records().len(), MAX_COMPUTERS);
}

#[test]
fn a_failed_write_does_not_report_a_mutation_as_successful() {
    let fixture = Fixture::new("failed-write");
    let file = fixture.path().join("computers.json");
    let mut store = ComputerStore::load(&file).unwrap();
    store.insert(computer(0)).unwrap();
    let previous = store.records().to_vec();
    // A real directory in the temporary-file slot makes the writing phase fail even for privileged tests.
    let temporary = file.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::create_dir(&temporary).unwrap();
    assert!(matches!(store.rename("computer-0", "Bad"), Err(StoreError::Write { .. })));
    assert_eq!(store.records(), previous);
    assert!(store.insert(computer(1)).is_err());
    assert_eq!(store.records(), previous);
    assert!(store.unlink("computer-0").is_err());
    assert_eq!(store.records(), previous);
}

#[test]
fn a_learned_grant_is_kept_once_bounded_and_held_back_to_the_owners_limit() {
    let fixture = Fixture::new("learned");
    let file = fixture.path().join("computers.json");
    let mut store = ComputerStore::load(&file).unwrap();
    store.insert(computer(0)).unwrap();
    let mut allowed = Grant::new(Level::FullControl);
    // A Windows peer names its folders its own way: this computer only keeps them.
    allowed.folders = vec![r"C:\work".into()];
    assert!(store.learn_outbound("computer-0", allowed.clone()).unwrap());
    let written = std::fs::metadata(&file).unwrap().modified().unwrap();
    assert!(!store.learn_outbound("computer-0", allowed.clone()).unwrap(), "the same words are no news");
    assert_eq!(std::fs::metadata(&file).unwrap().modified().unwrap(), written, "and write nothing");
    assert_eq!(store.get("computer-0").unwrap().outbound(), Some(allowed.clone()));

    let own = store.get("computer-0").unwrap().clone();
    let limited = |store: &mut ComputerStore, limit| store.update("computer-0", own.name.clone(), own.grant.clone(), false, limit).unwrap().outbound().unwrap();
    let agents = limited(&mut store, Some(Level::RunAgents));
    assert_eq!((agents.level, agents.max_tasks, agents.ask_first), (Level::RunAgents, allowed.max_tasks, false));
    assert_eq!(limited(&mut store, Some(Level::SeeSessions)).level, Level::SeeSessions);
    let read = ComputerStore::load(&file).unwrap();
    assert_eq!(read.get("computer-0").unwrap().outbound().unwrap().level, Level::SeeSessions, "the limit survives a restart");
    assert_eq!(read.get("computer-0").unwrap().outbound_grant, Some(allowed.clone()), "beside what the other computer allows");
    assert_eq!(limited(&mut store, None), allowed);

    let mut endless = Grant::new(Level::SeeSessions);
    endless.folders = (0..1_000).map(|n| format!("/f{n}").into()).chain([format!("/{}", "x".repeat(5_000)).into()]).collect();
    endless.harnesses = vec!["y".repeat(5_000); 1_000];
    assert!(store.learn_outbound("computer-0", endless).unwrap());
    let kept = store.get("computer-0").unwrap().outbound().unwrap();
    assert_eq!((kept.folders.len(), kept.harnesses.len()), (64, 0));
}

#[test]
fn malformed_store_is_a_hard_error_not_a_silent_empty_store() {
    let fixture = Fixture::new("bad-json");
    let file = fixture.path().join("computers.json");
    std::fs::write(&file, b"{broken").unwrap();
    assert!(matches!(ComputerStore::load(&file), Err(StoreError::Parse { .. })));
    let record = ComputerRecord {
        id: "desk".into(), name: "Desk".into(), fingerprint: "ab".repeat(32), grant: Grant::default(),
        created_at: 10, last_seen: Some(9), revoked: false, paused: false, addresses: Vec::new(), outbound_grant: None, outbound_limit: None,
    };
    std::fs::write(&file, serde_json::to_vec(&vec![record]).unwrap()).unwrap();
    assert!(matches!(ComputerStore::load(&file), Err(StoreError::InvalidRecord(_))));
}

#[cfg(unix)]
#[test]
fn state_directory_is_private_and_documents_are_created_private() {
    use std::os::unix::fs::PermissionsExt;

    let fixture = Fixture::new("permissions");
    let file = fixture.path().join("link/computers.json");
    let mut store = ComputerStore::load(&file).unwrap();
    store.insert(computer(0)).unwrap();
    assert_eq!(std::fs::metadata(file.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    // A pre-existing public file is private again after a successful replacement as well.
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
    store.rename("computer-0", "Desk").unwrap();
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
}

#[test]
fn private_temp_file_creation_does_not_depend_on_a_later_directory_cleanup() {
    let fixture = Fixture::new("private-by-open");
    let file = fixture.path().join("link/computers.json");
    let mut store = ComputerStore::load(&file).unwrap();
    store.insert(computer(0)).unwrap();
    let temporary = file.with_extension(format!("{}.tmp", std::process::id()));
    let stored = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&temporary, &stored).unwrap();
    store.mark_seen("computer-0", 101).unwrap();
    assert!(!temporary.exists());
}

#[test]
fn stored_grant_wire_never_contains_an_open_capability_bitmask() {
    let json = serde_json::to_value(computer(0).grant).unwrap();
    assert_eq!(json["level"], "see_sessions");
    assert!(json.get("capabilities").is_none());
}
