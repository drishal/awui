//! Install or remove a systemd user unit for the currently running executable.
//! The unit directory is injected so tests never touch ~/.config/systemd. Install
//! reloads and enables, never starts or restarts; uninstall disables without --now.
//! A managed marker prevents overwriting another installer's unit without --force.
use std::io::Write;
use std::path::{Path, PathBuf};

use awui_core::config::Env;

use crate::system::{ProcessSystemctl, SystemctlRunner};

const UNIT_NAME: &str = "awui.service";
const MANAGED: &str = "# Managed by awui-serve install service; edit the source install, not this file.\n";


pub use crate::system::SystemctlRunner as Systemctl;

/// Installation uses this executable and environment, not a copied binary or a guessed Node path.
pub struct InstallOptions<'a> {
    pub unit_dir: &'a Path,
    pub current_exe: &'a Path,
    pub env: &'a Env,
    pub print: bool,
    pub force: bool,
}

/// Removal is also reversible only by an explicit reinstall; no delete of another unit occurs by default.
pub struct UninstallOptions<'a> {
    pub unit_dir: &'a Path,
    pub print: bool,
    pub force: bool,
}

/// The normal per-user unit folder; XDG overrides only affect tests or a deliberate staging install.
pub fn default_unit_dir(env: &Env) -> PathBuf {
    let home = env.get("HOME").filter(|home| !home.is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    env.get("XDG_CONFIG_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"))
        .join("systemd")
        .join("user")
}

/// systemd reads "%" as a specifier and backslash/quote as escapes inside quoted values.
fn escape(value: &str) -> String {
    value.replace('%', "%%").replace('\\', "\\\\").replace('"', "\\\"")
}

/// A binary unit like contrib/systemd/awui.service, without TS checkout dependencies.
pub fn unit_for(exe: &Path, path: &str) -> String {
    format!(
        "{MANAGED}[Unit]\nDescription=awui: the web UI for Pi, omp, Hermes, and Claude Code\nAfter=network.target\n\n[Service]\nExecStart={}\nEnvironment=\"PATH={}\"\n# SIGTERM is a clean exit, while bad configuration (78) must not restart-loop.\nRestart=always\nRestartSec=5\nRestartPreventExitStatus=78\n\n[Install]\nWantedBy=default.target\n",
        escape(&exe.to_string_lossy()),
        escape(path)
    )
}

/// Recognize only this installer's marker, not any awui-shaped text the user may have written.
fn managed(text: &str) -> bool {
    text.starts_with(MANAGED)
}

fn fail_if_foreign(text: &str, force: bool, path: &Path) -> Result<(), String> {
    if !force && !managed(text) {
        return Err(format!(
            "refusing to overwrite {} because awui-serve did not write it; use --force to replace it",
            path.display()
        ));
    }
    Ok(())
}

fn write_atomic(path: &Path, content: &str) -> Result<(), String> {
    let file_name = path.file_name().and_then(|name| name.to_str()).ok_or_else(|| format!("invalid unit path {}", path.display()))?;
    let temporary = path.with_file_name(format!(".{file_name}.{}.tmp", std::process::id()));
    let result = (|| {
        std::fs::write(&temporary, content).map_err(|error| format!("cannot write {}: {error}", temporary.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o644)).map_err(|error| format!("cannot set {} permissions: {error}", temporary.display()))?;
        }
        std::fs::rename(&temporary, path).map_err(|error| format!("cannot install {}: {error}", path.display()))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(temporary);
    }
    result
}

/// The one systemd invocation family used by both operations, never a shell command.
fn run_manager(systemctl: &impl SystemctlRunner, arguments: &[&str]) -> Result<(), String> {
    let output = systemctl.run(arguments)?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!(
        "systemctl {} failed with {}{}",
        arguments.join(" "),
        output.status,
        if output.stderr.is_empty() { String::new() } else { format!(": {}", String::from_utf8_lossy(&output.stderr).trim()) }
    ))
}

/// Write and enable a unit without starting it, even on a reinstall while a service runs.
pub fn install_service(
    options: &InstallOptions<'_>,
    systemctl: &impl SystemctlRunner,
    out: &mut dyn Write,
) -> Result<(), String> {
    let unit = unit_for(options.current_exe, options.env.get("PATH").unwrap_or(""));
    let path = options.unit_dir.join(UNIT_NAME);
    if options.print {
        return write!(out, "{unit}").map_err(|error| error.to_string());
    }
    if let Ok(existing) = std::fs::read_to_string(&path) {
        fail_if_foreign(&existing, options.force, &path)?;
    }
    std::fs::create_dir_all(options.unit_dir).map_err(|error| format!("cannot create {}: {error}", options.unit_dir.display()))?;
    write_atomic(&path, &unit)?;
    run_manager(systemctl, &["--user", "daemon-reload"])?;
    run_manager(systemctl, &["--user", "enable", UNIT_NAME])?;
    writeln!(out, "awui installed: {} → {} (enabled; start it yourself with `systemctl --user start awui`)", options.current_exe.display(), path.display()).map_err(|error| error.to_string())?;
    Ok(())
}

/// Disable and remove this installer's unit; the running process is intentionally untouched.
pub fn uninstall_service(
    options: &UninstallOptions<'_>,
    systemctl: &impl SystemctlRunner,
    out: &mut dyn Write,
) -> Result<(), String> {
    let path = options.unit_dir.join(UNIT_NAME);
    let existing = std::fs::read_to_string(&path).ok();
    if let Some(existing) = &existing {
        fail_if_foreign(existing, options.force, &path)?;
    }
    if options.print {
        writeln!(out, "systemctl --user disable {UNIT_NAME}\n# remove {}", path.display()).map_err(|error| error.to_string())?;
        return Ok(());
    }
    if existing.is_some() {
        run_manager(systemctl, &["--user", "disable", UNIT_NAME])?;
        std::fs::remove_file(&path).map_err(|error| format!("cannot remove {}: {error}", path.display()))?;
        run_manager(systemctl, &["--user", "daemon-reload"])?;
    }
    writeln!(out, "awui service uninstalled: {} (any running service was left alone)", path.display()).map_err(|error| error.to_string())?;
    Ok(())
}

/// Option parsing stays outside the pure installer, so it cannot accidentally accept a service start.
pub(crate) fn run(
    arguments: &[String],
    env: &Env,
    options: &crate::CliOptions,
    current_exe: &Path,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let Some(action) = arguments.first().map(String::as_str) else {
        return usage(err, "expected `service` after `install` or `uninstall`");
    };
    if !matches!(action, "install" | "uninstall") || arguments.get(1).map(String::as_str) != Some("service") {
        return usage(err, "expected `install service [--print] [--force]` or `uninstall service [--print] [--force]`");
    }
    let mut print = false;
    let mut force = false;
    let mut unit_dir = options.unit_dir.clone();
    let mut at = 2;
    while at < arguments.len() {
        match arguments[at].as_str() {
            "--print" => print = true,
            "--force" => force = true,
            "--unit-dir" => {
                at += 1;
                let Some(value) = arguments.get(at).filter(|value| !value.is_empty()) else {
                    return usage(err, "--unit-dir needs a path");
                };
                unit_dir = Some(PathBuf::from(value));
            }
            other => return usage(err, &format!("unknown service option {other}")),
        }
        at += 1;
    }
    if print && force {
        return usage(err, "--force only changes a write, so it cannot be combined with --print");
    }
    let dir = unit_dir.get_or_insert_with(|| default_unit_dir(env));
    let runner = ProcessSystemctl::new(options.systemctl.as_deref());
    let result = if action == "install" {
        install_service(&InstallOptions { unit_dir: dir, current_exe, env, print, force }, &runner, out)
    } else {
        uninstall_service(&UninstallOptions { unit_dir: dir, print, force }, &runner, out)
    };
    if let Err(error) = result {
        crate::write_error(err, error);
        return 1;
    }
    0
}

fn usage(err: &mut dyn Write, message: &str) -> u8 {
    crate::write_error(err, format!("awui service: {message}\n\nUsage:\n  awui-serve install service [--print] [--force]\n  awui-serve uninstall service [--print] [--force]"));
    64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::FakeSystemctl;

    fn temporary(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("awui-cli-service-{name}-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_unit_points_to_this_binary_and_escapes_systemd_values() {
        let text = unit_for(Path::new("/a path/awui%serve"), "/bin:/x%y");
        assert!(text.contains("ExecStart=/a path/awui%%serve"));
        assert!(text.contains("Environment=\"PATH=/bin:/x%%y\""));
        assert!(text.starts_with(MANAGED));
        assert!(!text.contains("dist/server"));
    }

    #[test]
    fn install_enables_without_starting_and_refuses_a_foreign_unit() {
        let dir = temporary("install");
        let runner = FakeSystemctl { calls: std::sync::Mutex::new(Vec::new()), fail: false };
        let env = Env::from_pairs(&[("PATH", "/bin")]);
        let mut out = Vec::new();
        let install = InstallOptions { unit_dir: &dir, current_exe: Path::new("/tmp/awui-serve"), env: &env, print: false, force: false };
        install_service(&install, &runner, &mut out).unwrap();
        assert_eq!(runner.calls.lock().unwrap().as_slice(), [
            vec!["--user".to_string(), "daemon-reload".to_string()],
            vec!["--user".to_string(), "enable".to_string(), UNIT_NAME.to_string()],
        ]);
        std::fs::write(dir.join(UNIT_NAME), "[Service]\nExecStart=/mine\n").unwrap();
        assert!(install_service(&install, &runner, &mut out).unwrap_err().contains("did not write"));
        assert_eq!(runner.calls.lock().unwrap().len(), 2);
        install_service(&InstallOptions { force: true, ..install }, &runner, &mut out).unwrap();
        assert_eq!(runner.calls.lock().unwrap().len(), 4);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn print_and_uninstall_have_no_side_effects_or_service_stop() {
        let dir = temporary("print");
        let runner = FakeSystemctl { calls: std::sync::Mutex::new(Vec::new()), fail: false };
        let env = Env::from_pairs(&[]);
        let mut out = Vec::new();
        install_service(&InstallOptions { unit_dir: &dir, current_exe: Path::new("/tmp/awui-serve"), env: &env, print: true, force: false }, &runner, &mut out).unwrap();
        assert!(!dir.join(UNIT_NAME).exists());
        assert!(runner.calls.lock().unwrap().is_empty());
        std::fs::write(dir.join(UNIT_NAME), unit_for(Path::new("/tmp/awui-serve"), "")).unwrap();
        uninstall_service(&UninstallOptions { unit_dir: &dir, print: false, force: false }, &runner, &mut out).unwrap();
        assert_eq!(runner.calls.lock().unwrap()[0], ["--user", "disable", UNIT_NAME]);
        assert!(!dir.join(UNIT_NAME).exists());
        assert!(runner.calls.lock().unwrap().iter().flatten().all(|arg| arg != "--now" && arg != "stop" && arg != "restart"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_dispatch_accepts_a_temporary_unit_directory_and_print_does_not_call_systemctl() {
        let dir = temporary("parameter");
        let unit = dir.join("nested/unit");
        let log = dir.join("calls.log");
        let manager = dir.join("systemctl");
        std::fs::write(&manager, format!("#!/bin/sh\necho called >> {}\n", log.display())).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&manager, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let options = crate::CliOptions { unit_dir: None, systemctl: Some(manager) };
        let env = Env::from_pairs(&[("PATH", "/bin")]);
        let mut out = Vec::new();
        let mut err = Vec::new();
        let args = vec!["install".to_string(), "service".to_string(), "--unit-dir".to_string(), unit.display().to_string(), "--print".to_string()];
        assert_eq!(run(&args, &env, &options, Path::new("/tmp/native-awui"), &mut out, &mut err), 0);
        assert!(!unit.exists());
        assert!(!log.exists());
        assert!(String::from_utf8_lossy(&out).contains("ExecStart=/tmp/native-awui"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
