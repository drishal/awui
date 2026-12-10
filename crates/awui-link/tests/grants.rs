//! The level table and adversarial filesystem boundaries, through the public grant API.
use std::{path::{Path, PathBuf}, sync::OnceLock};

use awui_link::{grants::{Decision, Denial, Grant}, protocol::{Capability::*, Level::*}};

struct Fixture(PathBuf);
impl Fixture {
    fn root(&self) -> &Path { &self.0 }
}
impl Drop for Fixture {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

fn fixture() -> &'static Fixture {
    static FIXTURE: OnceLock<Fixture> = OnceLock::new();
    FIXTURE.get_or_init(|| {
        let root = std::env::temp_dir().join(format!("awui-link-grants-{}-{}", std::process::id(), rand::random::<u64>()));
        std::fs::create_dir_all(root.join("root/project/src")).unwrap();
        std::fs::create_dir_all(root.join("outside/new-dir")).unwrap();
        Fixture(root)
    })
}

#[test]
fn every_level_has_exactly_the_closed_capability_set() {
    let levels = [NotAllowed, SeeSessions, RunAgents, FullControl];
    let capabilities = [Discover, SessionsRead, SessionsWrite, TaskRun, FsRead, FsWrite, TermOpen];
    let allowed = [
        [true, false, false, false, false, false, false],
        [true, true, false, false, false, false, false],
        [true, true, true, true, true, false, false],
        [true, true, true, true, true, true, true],
    ];
    for (level_index, level) in levels.into_iter().enumerate() {
        let grant = Grant::new(level);
        for (capability_index, capability) in capabilities.into_iter().enumerate() {
            assert_eq!(grant.allows(capability), allowed[level_index][capability_index], "{level:?} × {capability:?}");
            assert_eq!(grant.check(capability, None, &[]) == Decision::Allow, allowed[level_index][capability_index], "path-free {level:?} × {capability:?}");
        }
    }
    assert_eq!(Grant::new(RunAgents).max_tasks, Some(4));
    assert!(Grant::new(FullControl).ask_first);
    assert!(!Grant::new(RunAgents).ask_first);
}

#[test]
fn paths_must_stay_in_the_intersection_of_grants_and_workspace_roots() {
    let fixture = fixture();
    let workspace = fixture.root().join("root");
    let project = workspace.join("project");
    let unauthorized_project = workspace.join("other");
    std::fs::create_dir_all(&unauthorized_project).unwrap();
    let mut grant = Grant::new(RunAgents);
    // A parent outside the workspace does not become allowed merely because it was persisted as a grant.
    grant.folders = vec![project.clone()];
    assert_allowed(&grant, &project, std::slice::from_ref(&workspace));
    assert_denied(&grant, &unauthorized_project, std::slice::from_ref(&workspace));
    assert_denied(&grant, &project, &[]);

    grant.folders = vec![fixture.root().to_path_buf()];
    // The persisted grant is outside the configured root, but its intersection still includes descendants of that root.
    assert_allowed(&grant, &project, std::slice::from_ref(&workspace));
    let sibling = std::env::temp_dir().join(format!("awui-link-grants-sibling-{}", rand::random::<u64>()));
    std::fs::create_dir_all(&sibling).unwrap();
    assert_denied(&grant, &sibling, std::slice::from_ref(&workspace));
    std::fs::remove_dir_all(&sibling).unwrap();
    assert_denied(&grant, &project.join("../../../outside/secret"), std::slice::from_ref(&workspace));
    grant.folders = vec![PathBuf::from("/")];
    assert_denied(&grant, Path::new("/"), &[fixture.root().to_path_buf()]);
    assert_allowed(&grant, &project, &[fixture.root().to_path_buf()]);
    // A sibling sharing a string prefix is not within the project-level subset.
    grant.folders = vec![project.clone()];
    assert_denied(&grant, &PathBuf::from(format!("{}-other/file", project.display())), std::slice::from_ref(&workspace));
    grant.folders = vec![PathBuf::from("/")];
    assert_denied(&grant, Path::new("/"), &[fixture.root().to_path_buf()]);
    assert_allowed(&grant, &project, &[fixture.root().to_path_buf()]);
}

#[test]
fn dotdot_and_symlinks_cannot_reach_outside_the_grant() {
    let fixture = fixture();
    let workspace = fixture.root().join("root");
    let project = workspace.join("project");
    let mut grant = Grant::new(RunAgents);
    grant.folders = vec![project.join("src")];
    assert_denied(&grant, &project.join("src/../../../outside/file"), std::slice::from_ref(&workspace));
    assert_denied(&grant, &project.join("../../../../../../etc/passwd"), std::slice::from_ref(&workspace));

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(fixture.root().join("outside"), project.join("escape")).unwrap();
        std::os::unix::fs::symlink(fixture.root().join("outside").join("new-dir"), project.join("broken-escape")).unwrap();
        std::os::unix::fs::symlink(project.join("src"), project.join("inside-link")).unwrap();
        assert_denied(&grant, &project.join("escape/hidden.txt"), std::slice::from_ref(&workspace));
        // The output file is nonexistent; its already-existing symlinked ancestor still escapes.
        assert_denied(&grant, &project.join("escape/new-file"), std::slice::from_ref(&workspace));
        assert_denied(&grant, &project.join("broken-escape/new-file"), std::slice::from_ref(&workspace));
        assert_allowed(&grant, &project.join("inside-link/new-file"), std::slice::from_ref(&workspace));
        assert_denied(&grant, &project.join("inside-link/../escape/file"), std::slice::from_ref(&workspace));
    }
}

#[test]
fn missing_suffixes_use_nearest_existing_ancestor_and_resolve_the_result() {
    let fixture = fixture();
    let workspace = fixture.root().join("root");
    let project = workspace.join("project");
    let mut grant = Grant::new(FullControl);
    grant.ask_first = false;
    grant.folders = vec![project.clone()];
    let requested = project.join("src/new/tree.txt");
    let resolved = grant.resolve_path(&requested, std::slice::from_ref(&workspace)).unwrap();
    assert!(resolved.ends_with("root/project/src/new/tree.txt"));
    assert_eq!(grant.check(FsWrite, Some(&requested), std::slice::from_ref(&workspace)), Decision::Allow);
    grant.ask_first = true;
    assert_eq!(grant.check(FsWrite, Some(&requested), std::slice::from_ref(&workspace)), Decision::Ask { path: resolved, capability: FsWrite });
    assert_eq!(grant.check(FsRead, Some(&requested), std::slice::from_ref(&workspace)), Decision::Allow);
    assert!(matches!(grant.check(TermOpen, Some(&requested), &[workspace]), Decision::Ask { capability: TermOpen, .. }));
}

#[test]
fn invalid_paths_and_unselected_folders_are_denied() {
    let fixture = fixture();
    let workspace = fixture.root().join("root");
    let project = workspace.join("project");
    let mut grant = Grant::new(FullControl);
    grant.folders = vec![project.clone()];
    for path in [Path::new("relative/file"), Path::new(""), Path::new("/definitely/not/inside/awui")] {
        assert!(matches!(grant.check(FsRead, Some(path), std::slice::from_ref(&workspace)), Decision::Deny(_)), "{path:?}");
    }
    assert_eq!(grant.check(SessionsWrite, Some(&project), std::slice::from_ref(&workspace)), Decision::Allow);
    assert_eq!(grant.check(TaskRun, Some(&project), std::slice::from_ref(&workspace)), Decision::Allow);
    assert!(matches!(grant.check(SessionsRead, Some(&project), &[workspace]), Decision::Deny(Denial::InvalidPath(_))));
}

fn assert_allowed(grant: &Grant, path: &Path, roots: &[PathBuf]) {
    assert_eq!(grant.check(FsRead, Some(path), roots), Decision::Allow, "expected {path:?} to be permitted");
}

fn assert_denied(grant: &Grant, path: &Path, roots: &[PathBuf]) {
    assert!(matches!(grant.check(FsRead, Some(path), roots), Decision::Deny(_)), "expected {path:?} to be refused");
}
