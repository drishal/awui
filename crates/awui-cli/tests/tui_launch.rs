//! The native TUI launcher end to end: `awui tui` spawns a mock native
//! `awui-tui` executable (a shell script standing in for the compiled client),
//! never a TypeScript Bun wrapper or JS entry. The dispatcher's real
//! `ProcessSpawner` hands the child this terminal's streams and reports its exit
//! status; the mock records its argv and exits, so no PTY is needed and no real
//! server is talked to beyond the endpoint named on the command line. No
//! expensive real build here: packaging is scripts/package-serve.mjs's job, and
//! the real-binary sidecar lookup is proven in awui-serve's own tui_launch test.

use std::path::{Path, PathBuf};

use awui_cli::{CliContext, CliOptions, run_with_io};
use awui_core::config::Env;

fn temporary(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("awui-tui-{name}-{}", rand::random::<u64>()));
    for child in ["bin", "empty", "state"] {
        std::fs::create_dir_all(dir.join(child)).unwrap();
    }
    dir
}

/// A mock native client: records its argv0 and arguments, exits with a status the
/// launcher must report as its own. No Bun, no JS, no server connection.
fn mock_tui(dir: &Path, status: u32) -> PathBuf {
    let program = dir.join("awui-tui");
    let log = dir.join("calls.log");
    std::fs::write(&program, format!(
        "#!/bin/sh\nprintf '%s|%s\\n' \"$0\" \"$*\" >> '{}'\nexit {status}\n",
        log.display(),
    )).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    program
}

/// No AWUI_TUI_BIN, no PATH: the sidecar beside `current_exe` is the only candidate.
fn env(dir: &Path) -> Env {
    Env::from_pairs(&[
        ("PATH", "/nonexistent"),
        ("AWUI_STATE_DIR", dir.join("state").to_str().unwrap()),
    ])
}

#[test]
fn awui_tui_spawns_the_mock_native_sidecar_with_its_exact_arguments() {
    let dir = temporary("spawn");
    let _sidecar = mock_tui(&dir.join("bin"), 7);
    let env = env(&dir);
    let options = CliOptions::default();
    let mut out = Vec::new();
    let mut err = Vec::new();
    // The launcher looks beside this executable first, exactly as a packaged
    // awui-serve beside its staged awui-tui does.
    let code = run_with_io(
        &["tui".into(), "--url".into(), "http://127.0.0.1:1".into(), "--no-vim".into()],
        &env,
        CliContext { options: &options, current_exe: &dir.join("bin/awui-serve"), working_dir: &dir },
        &mut out,
        &mut err,
    );
    assert_eq!(code, 7, "the child's exit status is this process's: stderr {}", String::from_utf8_lossy(&err));
    let calls = std::fs::read_to_string(dir.join("bin/calls.log")).unwrap();
    // The child ran under the native name `awui-tui` (argv0's basename, not a bun
    // wrapper or JS entry), and every argument reached it in order.
    let (argv0, argv) = calls.trim_end().split_once('|').unwrap();
    assert!(argv0.ends_with("awui-tui"), "argv0: {argv0}");
    assert_eq!(argv, "--url http://127.0.0.1:1 --no-vim");
    assert!(out.is_empty(), "the mock's own stdout is inherited, not relayed: {}", String::from_utf8_lossy(&out));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_missing_sidecar_reports_the_build_hint_and_tern_without_a_runtime_spawns_nothing() {
    let dir = temporary("missing");
    let env = env(&dir);
    let options = CliOptions::default();
    let mut out = Vec::new();
    let mut err = Vec::new();
    // An empty dir beside the executable: nothing native anywhere.
    let code = run_with_io(&["tui".into()], &env, CliContext { options: &options, current_exe: &dir.join("empty/awui-serve"), working_dir: &dir }, &mut out, &mut err);
    assert_eq!(code, 1);
    assert!(String::from_utf8_lossy(&err).contains("cannot find awui-tui"), "{}", String::from_utf8_lossy(&err));
    // The embedded copy is empty in a dev build, so no state/bin copy is written either.
    assert!(!dir.join("state/bin").join("awui-tui").exists(), "an empty embed materializes nothing");

    // `tern` without a runtime on PATH (or in a build that carries no client) says so before anything spawns.
    err.clear();
    let code = run_with_io(&["tern".into()], &env, CliContext { options: &options, current_exe: &dir.join("empty/awui-serve"), working_dir: &dir }, &mut out, &mut err);
    assert_eq!(code, 1);
    assert!(String::from_utf8_lossy(&err).starts_with("awui tern: "), "{}", String::from_utf8_lossy(&err));
    assert!(!dir.join("bin/calls.log").exists(), "tern and a missing tui must not spawn a client");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_explicit_awui_tui_bin_is_honoured_over_the_sibling() {
    let dir = temporary("explicit");
    let sidecar = mock_tui(&dir.join("bin"), 0);
    let other = mock_tui(&dir.join("empty"), 0);
    let env = Env::from_pairs(&[
        ("PATH", "/nonexistent"),
        ("AWUI_STATE_DIR", dir.join("state").to_str().unwrap()),
        ("AWUI_TUI_BIN", other.to_str().unwrap()),
    ]);
    let options = CliOptions::default();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_with_io(&["tui".into()], &env, CliContext { options: &options, current_exe: &dir.join("bin/awui-serve"), working_dir: &dir }, &mut out, &mut err);
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
    // The explicit path won: its log exists, the sibling's does not.
    assert!(dir.join("empty/calls.log").exists());
    assert!(!dir.join("bin/calls.log").exists());
    let _ = std::fs::remove_dir_all(dir);
    let _ = sidecar;
}
