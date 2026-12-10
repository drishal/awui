//! Process-free command tests: every mutation stays in a temporary folder.
//! Doctor probes fake harnesses only, and install uses a recording systemctl,
//! so these tests cannot inspect or alter the real home or running service.

use std::path::{Path, PathBuf};

use awui_cli::{CliContext, CliOptions, run_with_io};
use awui_core::config::Env;

fn temporary(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("awui-cli-{name}-{}", rand::random::<u64>()));
    for child in ["config/awui", "state", "project", "units", "bin", "home"] {
        std::fs::create_dir_all(dir.join(child)).unwrap();
    }
    dir
}

fn env(dir: &Path, fake: &Path) -> Env {
    let state = dir.join("state");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    std::fs::write(dir.join("config/awui/config.yml"), format!("workspace_roots: ['{}']\n", dir.join("project").display())).unwrap();
    std::fs::write(fake, "#!/bin/sh\necho fake-cli-1.0\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    Env::from_pairs(&[
        ("HOME", dir.join("home").to_str().unwrap()),
        ("AWUI_CONFIG_DIR", dir.join("config/awui").to_str().unwrap()),
        ("AWUI_STATE_DIR", state.to_str().unwrap()),
        ("AWUI_HARNESSES", "fake,pi"),
        ("PI_BIN", fake.to_str().unwrap()),
        ("PORT", "49999"),
    ])
}

fn fixture() -> (PathBuf, CliOptions, PathBuf, PathBuf) {
    let dir = temporary("dispatch");
    let fake = dir.join("bin/fake-version");
    let env_dir = dir.clone();
    let options = CliOptions { unit_dir: Some(dir.join("units")), systemctl: Some(dir.join("bin/systemctl")) };
    (env_dir.clone(), options, fake, env_dir.join("project"))
}

#[test]
fn doctor_reads_the_real_config_pipeline_and_probes_only_a_fake_cli() {
    let (dir, options, fake, cwd) = fixture();
    let env = env(&dir, &fake);
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_with_io(&["doctor".into(), "--json".into()], &env, CliContext { options: &options, current_exe: Path::new("/tmp/awui-serve"), working_dir: &cwd }, &mut out, &mut err);
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
    let checks: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(checks[0]["ok"], true);
    assert!(checks.as_array().unwrap().iter().any(|check| check["name"] == "Harness pi" && check["detail"] == "fake-cli-1.0"));
    assert!(checks.as_array().unwrap().iter().any(|check| check["name"] == "State folder" && check["ok"] == true));
    assert!(!dir.join("home/.config").exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_usage_error_does_not_try_a_server_or_start_the_web_service() {
    let (dir, options, fake, cwd) = fixture();
    let env = env(&dir, &fake);
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_with_io(&["run".into(), "--bad".into()], &env, CliContext { options: &options, current_exe: Path::new("/tmp/awui-serve"), working_dir: &cwd }, &mut out, &mut err);
    assert_eq!(code, 2);
    assert!(out.is_empty());
    assert!(String::from_utf8_lossy(&err).contains("unknown option --bad"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn doctor_reports_link_identity_mode_and_retired_mesh_without_contacting_a_server() {
    let (dir, options, fake, cwd) = fixture();
    let mut env = env(&dir, &fake);
    env.set("AWUI_HARNESSES", "fake");
    env.set("PI_BIN", "/nonexistent");
    std::fs::write(dir.join("config/awui/config.yml"), format!("workspace_roots: ['{}']\nlink:\n  enabled: true\n  reachable_on: '127.0.0.1:4784'\n  port: 4784\nmesh:\n  enabled: false\n", dir.join("project").display())).unwrap();
    std::fs::create_dir_all(dir.join("project").join(".git")).unwrap();
    let identity = dir.join("state/link/identity.json");
    std::fs::create_dir_all(identity.parent().unwrap()).unwrap();
    std::fs::write(&identity, "{}").unwrap();
    #[cfg(unix)] {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&identity, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_with_io(&["doctor".into(), "--json".into()], &env, CliContext { options: &options, current_exe: &fake, working_dir: &cwd }, &mut out, &mut err);
    assert_eq!(code, 0, "stderr={} stdout={}", String::from_utf8_lossy(&err), String::from_utf8_lossy(&out));
    let checks: serde_json::Value = serde_json::from_slice(&out).unwrap();
    let identity_check = checks.as_array().unwrap().iter().find(|check| check["name"] == "Link identity").unwrap();
    assert!(identity_check["detail"].as_str().unwrap().contains("mode 600"));
    assert!(checks.as_array().unwrap().iter().any(|check| check["name"] == "Mesh" && check["ok"] == "warn" && check["detail"].as_str().unwrap().contains("retired")));
    assert!(!dir.join("home/.config").exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn setup_is_read_only_and_native_is_honest_about_missing_rune() {
    let (dir, options, fake, cwd) = fixture();
    let mut env = env(&dir, &fake);
    env.set("AWUI_HARNESSES", "fake,pi");
    env.set("PATH", "/nonexistent");
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_with_io(&["setup".into(), "mcp".into(), "--json".into()], &env, CliContext { options: &options, current_exe: Path::new("/tmp/awui-serve"), working_dir: &cwd }, &mut out, &mut err);
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
    let report: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert!(report["entries"].as_array().unwrap().iter().all(|row| row["kind"] != "one-time" || !row["installed"].as_bool().unwrap_or(false)));
    assert_eq!(report["note"], serde_json::Value::Null);
    let _ = std::fs::remove_dir_all(dir);
}
