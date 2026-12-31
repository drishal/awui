//! `awui install service` and `awui install tui`, ported from
//! src/server/install-service.ts and install-tui.ts for Linux. Install puts the
//! binary at ~/.local/bin/awui (copied by default, symlinked only with --link, for
//! a dev checkout where a rebuild should be live) and makes the same atui link
//! beside it: run through that name the binary is the terminal client. The unit
//! runs the installed copy, enables it with --now, and retires a leftover legacy
//! `agent-web-ui.service` first so the two do not fight over the port. A managed
//! marker keeps a foreign unit safe unless --force is given; --print touches
//! neither the filesystem nor systemd. Other platforms are refused explicitly.
//! Install paths and systemctl are injected, so tests never touch a real service.
use std::io::Write;
use std::path::{Path, PathBuf};

use awui_core::config::Env;

use crate::system::{ProcessSystemctl, SystemctlRunner};

pub(crate) const UNIT_NAME: &str = "awui.service";
/// The pre-rename node-run unit: installing the native binary retires it, as the TS installer does.
const LEGACY_UNIT_NAME: &str = "agent-web-ui.service";
const MANAGED: &str = "# Managed by awui-serve install service; edit the source install, not this file.\n";

pub use crate::system::SystemctlRunner as Systemctl;

/// Installation writes the binary under `bin_dir` and the unit under `unit_dir`;
/// both are injected so tests stay away from the person's home and systemd.
pub struct InstallOptions<'a> {
    pub unit_dir: &'a Path,
    pub bin_dir: &'a Path,
    pub current_exe: &'a Path,
    pub env: &'a Env,
    pub print: bool,
    pub force: bool,
    pub link: bool,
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

/// The user's bin folder. `AWUI_INSTALL_BIN_DIR` is a test/staging override only, like the unit directory's XDG.
pub fn default_bin_dir(env: &Env) -> Result<PathBuf, String> {
    if let Some(dir) = env.get("AWUI_INSTALL_BIN_DIR").filter(|dir| !dir.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    let home = env.get("HOME").filter(|home| !home.is_empty()).ok_or_else(|| "$HOME is not set".to_string())?;
    Ok(PathBuf::from(home).join(".local").join("bin"))
}

/// systemd reads "%" as a specifier and backslash/quote as escapes.
fn escape(value: &str) -> String {
    value.replace('%', "%%").replace('\\', "\\\\").replace('"', "\\\"")
}

/// The shell's PATH minus nested package bins, deduplicated in order, so the unit finds real agent CLIs.
pub fn unit_path(path: &str) -> String {
    let mut seen: Vec<&str> = Vec::new();
    for entry in path.split(':').filter(|entry| !entry.is_empty()) {
        if !entry.replace('\\', "/").ends_with("/node_modules/.bin") && !seen.contains(&entry) {
            seen.push(entry);
        }
    }
    seen.join(":")
}

/// A binary unit like contrib/systemd/awui.service, pointing at the installed copy.
pub fn unit_for(exe: &Path, path: &str) -> String {
    format!(
        "{MANAGED}[Unit]\nDescription=awui: the web UI for Pi, omp, Hermes, and Claude Code\nAfter=network.target\n\n[Service]\nExecStart={}\n# The shell's PATH when installed, so pi, omp, hermes, claude, and the agents' own tools are found.\nEnvironment=\"PATH={}\"\nRestart=always\nRestartSec=5\nRestartPreventExitStatus=78\n\n[Install]\nWantedBy=default.target\n",
        escape(&exe.to_string_lossy()),
        escape(&unit_path(path))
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

pub(crate) fn create_private_dir(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    let created = !path.exists();
    std::fs::create_dir_all(path).map_err(|error| format!("cannot create {}: {error}", path.display()))?;
    // The mode is the installer's wish at creation only, as the TS mkdir mode is:
    // an existing ~/.local/bin keeps whatever the person chose.
    #[cfg(unix)]
    if created {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).map_err(|error| format!("cannot set {} permissions: {error}", path.display()))?;
    }
    Ok(())
}

/// Copy the binary to its installed name in one rename, so a half-written file is never runnable.
fn copy_binary(self_exe: &Path, bin_path: &Path) -> Result<(), String> {
    let temporary = bin_path.with_file_name(format!("{}.{}.tmp", bin_path.file_name().and_then(|name| name.to_str()).unwrap_or("awui"), std::process::id()));
    let result = (|| {
        std::fs::copy(self_exe, &temporary).map_err(|error| format!("cannot copy {}: {error}", self_exe.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o755)).map_err(|error| format!("cannot set {} permissions: {error}", temporary.display()))?;
        }
        std::fs::rename(&temporary, bin_path).map_err(|error| format!("cannot install {}: {error}", bin_path.display()))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(temporary);
    }
    result
}

/// What an `atui` link points at for `install tui`, which copies nothing: `awui`
/// beside the link when that is this very binary (a reinstall is the new atui
/// too), else this binary, which looks `awui-tui` up at run time (clients.rs).
fn atui_target(bin_dir: &Path, self_exe: &Path) -> PathBuf {
    let sibling = bin_dir.join("awui");
    let same = match (awui_core::platform::real_path(&sibling), awui_core::platform::real_path(self_exe)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    if same { PathBuf::from("awui") } else { self_exe.to_path_buf() }
}

/// Carry a native `awui-tui` that sits beside this executable into the install,
/// so the installed `atui` runs without a changed PATH. A build without it skips.
fn place_companion(self_exe: &Path, bin_dir: &Path) -> Result<(), String> {
    let name = format!("awui-tui{}", std::env::consts::EXE_SUFFIX);
    let Some(source) = self_exe.parent().map(|dir| dir.join(&name)).filter(|path| path.is_file()) else {
        return Ok(());
    };
    let target = bin_dir.join(&name);
    if awui_core::platform::real_path(&source).ok() == awui_core::platform::real_path(&target).ok() {
        return Ok(());
    }
    copy_binary(&source, &target)
}

/// A file symlink; Windows needs the explicit file kind.
fn symlink(target: &Path, link: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link)
    }
    #[cfg(windows)]
    {
        std::os::windows::fs::symlink_file(target, link)
    }
}

/// Make `bin_dir`/atui a symlink to `target`, replacing a link or the old Bun wrapper script in one rename.
fn link_atui(bin_dir: &Path, target: &Path) -> Result<PathBuf, String> {
    let file = bin_dir.join("atui");
    create_private_dir(bin_dir)?;
    let temporary = bin_dir.join(format!("atui.{}.tmp", std::process::id()));
    let _ = std::fs::remove_file(&temporary);
    let created = symlink(target, &temporary);
    created.map_err(|error| format!("cannot link {} to {}: {error}", temporary.display(), target.display()))?;
    std::fs::rename(&temporary, &file).map_err(|error| format!("cannot install {}: {error}", file.display()))?;
    Ok(file)
}

/// The one systemd invocation family used by both operations, never a shell command.
pub(crate) fn run_manager(systemctl: &impl SystemctlRunner, arguments: &[&str]) -> Result<(), String> {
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

/// Disable and remove a leftover legacy unit. A manager failure is tolerated: the file goes either way.
fn retire_legacy(unit_dir: &Path, systemctl: &impl SystemctlRunner, out: &mut dyn Write) -> Result<(), String> {
    let path = unit_dir.join(LEGACY_UNIT_NAME);
    if !path.exists() {
        return Ok(());
    }
    let _ = run_manager(systemctl, &["--user", "disable", "--now", LEGACY_UNIT_NAME]);
    std::fs::remove_file(&path).map_err(|error| format!("cannot remove {}: {error}", path.display()))?;
    writeln!(out, "retired legacy {LEGACY_UNIT_NAME}").map_err(|error| error.to_string())
}

/// Install the binary (or a link), the atui link, and an enabled+started unit.
/// `--print` reports the unit and stops before any filesystem or systemd work.
pub fn install_service(
    options: &InstallOptions<'_>,
    systemctl: &impl SystemctlRunner,
    out: &mut dyn Write,
) -> Result<(), String> {
    let path = options.unit_dir.join(UNIT_NAME);
    let bin_path = options.bin_dir.join("awui");
    // The report names where it would install, not where this process happens to run from.
    if options.print {
        return write!(out, "{}", unit_for(&bin_path, options.env.get("PATH").unwrap_or(""))).map_err(|error| error.to_string());
    }
    if let Ok(existing) = std::fs::read_to_string(&path) {
        fail_if_foreign(&existing, options.force, &path)?;
    }
    retire_legacy(options.unit_dir, systemctl, out)?;
    create_private_dir(options.bin_dir)?;
    if options.link {
        let _ = std::fs::remove_file(&bin_path);
        symlink(options.current_exe, &bin_path)
            .map_err(|error| format!("cannot link {} to {}: {error}", bin_path.display(), options.current_exe.display()))?;
    } else {
        copy_binary(options.current_exe, &bin_path)?;
    }
    place_companion(options.current_exe, options.bin_dir)?;
    // `atui` is the installed awui under that name: the file a reinstall replaces.
    let atui = link_atui(options.bin_dir, Path::new("awui"))?;
    create_private_dir(options.unit_dir)?;
    write_atomic(&path, &unit_for(&bin_path, options.env.get("PATH").unwrap_or("")))?;
    run_manager(systemctl, &["--user", "daemon-reload"])
        .and_then(|()| run_manager(systemctl, &["--user", "enable", "--now", UNIT_NAME]))
        .map_err(|error| format!("wrote {} and {} but systemd failed: {error}", path.display(), bin_path.display()))?;
    writeln!(out, "awui installed: {} → {} (enabled, started; also {})", bin_path.display(), path.display(), atui.display())
        .map_err(|error| error.to_string())
}

/// Disable and remove this installer's unit; the running process is intentionally untouched
/// (no --now, which the TS installer has no uninstall for). The installed binary and atui link stay.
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
    writeln!(out, "awui service uninstalled: {} (any running service was left alone; `awui` and `atui` stay on PATH)", path.display())
        .map_err(|error| error.to_string())
}

/// `awui install tui`: the atui link alone, no unit and no process touched.
/// The binary run as `atui` starts this binary's terminal client, so the link IS the client.
pub fn install_tui(env: &Env, current_exe: &Path, out: &mut dyn Write) -> Result<(), String> {
    let bin = default_bin_dir(env)?;
    let file = link_atui(&bin, &atui_target(&bin, current_exe))?;
    writeln!(out, "atui installed at {}; run it with `atui` (or `awui tui`).", file.display()).map_err(|error| error.to_string())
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
        return usage(err, "expected `service`, `tui` or `desktop` after `install`");
    };
    if action == "install" && arguments.get(1).map(String::as_str) == Some("tui") {
        let mut at = 2;
        while at < arguments.len() {
            match arguments[at].as_str() {
                // Accepted like TS's shared flag list; a native link has no fetch or state copy to select.
                "--link" | "--state-dir" => {
                    if arguments[at] == "--state-dir" {
                        at += 1;
                        if arguments.get(at).is_none() {
                            return usage(err, "--state-dir needs a path");
                        }
                    }
                }
                other => return usage(err, &format!("unknown install tui option {other}")),
            }
            at += 1;
        }
        if let Some(code) = platform_refusal(err) {
            return code;
        }
        return finish(install_tui(env, current_exe, out), err);
    }
    if matches!(action, "install" | "uninstall") && arguments.get(1).map(String::as_str) == Some("desktop") {
        if let Some(other) = arguments.get(2) {
            return usage(err, &format!("unknown {action} desktop option {other}"));
        }
        if let Some(code) = platform_refusal(err) {
            return code;
        }
        return finish(if action == "install" { crate::desktop::install(env, out) } else { crate::desktop::uninstall(env, out) }, err);
    }
    if !matches!(action, "install" | "uninstall") || arguments.get(1).map(String::as_str) != Some("service") {
        return usage(err, "expected `install service [--print] [--force] [--link]`, `uninstall service [--print] [--force]`, `install tui`, or `install|uninstall desktop`");
    }
    let mut print = false;
    let mut force = false;
    let mut link = false;
    let mut unit_dir = options.unit_dir.clone();
    let mut at = 2;
    while at < arguments.len() {
        match arguments[at].as_str() {
            "--print" => print = true,
            "--force" => force = true,
            "--link" => link = true,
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
    if action == "uninstall" && link {
        return usage(err, "--link only changes an install");
    }
    let dir = unit_dir.get_or_insert_with(|| default_unit_dir(env));
    if let Some(code) = platform_refusal(err) {
        return code;
    }
    let runner = ProcessSystemctl::new(options.systemctl.as_deref());
    if action == "uninstall" {
        return finish(uninstall_service(&UninstallOptions { unit_dir: dir, print, force }, &runner, out), err);
    }
    // A printed unit is only read, so it needs no HOME to name where it would go.
    let bin = if print { default_bin_dir(env).unwrap_or_else(|_| PathBuf::from("~/.local/bin")) } else { match default_bin_dir(env) { Ok(bin) => bin, Err(error) => return finish(Err(error), err) } };
    finish(install_service(&InstallOptions { unit_dir: dir, bin_dir: &bin, current_exe, env, print, force, link }, &runner, out), err)
}

/// Linux owns the native service and links; other platforms refuse rather than write a wrong unit.
fn platform_refusal(err: &mut dyn Write) -> Option<u8> {
    if std::env::consts::OS == "linux" {
        return None;
    }
    Some(usage(err, &format!("the service, atui and desktop installations are supported on Linux only, not {}", std::env::consts::OS)))
}

/// A used result becomes an exit code, a failure is reported as 1.
fn finish(result: Result<(), String>, err: &mut dyn Write) -> u8 {
    match result {
        Ok(()) => 0,
        Err(error) => {
            crate::write_error(err, error);
            1
        }
    }
}

fn usage(err: &mut dyn Write, message: &str) -> u8 {
    crate::write_error(err, format!("awui install: {message}\n\nUsage:\n  awui-serve install service [--print] [--force] [--link]\n  awui-serve uninstall service [--print] [--force]\n  awui-serve install tui\n  awui-serve install desktop\n  awui-serve uninstall desktop"));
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

    fn fake_binary(dir: &Path) -> PathBuf {
        let exe = dir.join("awui-serve");
        std::fs::write(&exe, "#!/bin/sh\n").unwrap();
        exe
    }

    #[test]
    fn the_unit_points_to_the_installed_copy_and_escapes_systemd_values() {
        let text = unit_for(Path::new("/home/me/.local/bin/awui"), "/bin:/x%y;/weird");
        assert!(text.contains("ExecStart=/home/me/.local/bin/awui"));
        assert!(text.contains("Environment=\"PATH=/bin:/x%%y;/weird\""));
        assert!(text.starts_with(MANAGED));
        assert!(!text.contains("dist/server"));
        // Quotes and backslashes are escaped even though ExecStart is unquoted, as in the TS unit.
        assert!(unit_for(Path::new("/a b/aw\"ui\\x"), "").contains("ExecStart=/a b/aw\\\"ui\\\\x"));
    }

    #[test]
    fn the_unit_path_drops_nested_package_bins_and_repeats() {
        assert_eq!(unit_path("/a:/a:/b/node_modules/.bin:/c:/c:\\node_modules\\.bin:/d::"), "/a:/c:/d");
    }

    #[test]
    fn install_copies_the_binary_links_atui_and_enables_with_now() {
        let dir = temporary("install");
        let exe = fake_binary(&dir);
        let bin = dir.join("bin");
        let units = dir.join("units");
        let runner = FakeSystemctl { calls: std::sync::Mutex::new(Vec::new()), fail: false };
        let env = Env::from_pairs(&[("PATH", "/bin:/x/node_modules/.bin:/bin")]);
        let mut out = Vec::new();
        let options = InstallOptions { unit_dir: &units, bin_dir: &bin, current_exe: &exe, env: &env, print: false, force: false, link: false };
        install_service(&options, &runner, &mut out).unwrap();
        assert_eq!(runner.calls.lock().unwrap().as_slice(), [
            vec!["--user".to_string(), "daemon-reload".to_string()],
            vec!["--user".to_string(), "enable".to_string(), "--now".to_string(), UNIT_NAME.to_string()],
        ]);
        assert_eq!(std::fs::read(bin.join("awui")).unwrap(), std::fs::read(&exe).unwrap());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(bin.join("awui")).unwrap().permissions().mode() & 0o777, 0o755);
            assert_eq!(std::fs::metadata(&bin).unwrap().permissions().mode() & 0o777, 0o700);
        }
        // `atui` is the installed copy under that name, as the TS installer's sibling case.
        assert_eq!(std::fs::read_link(bin.join("atui")).unwrap(), Path::new("awui"));
        let unit = std::fs::read_to_string(units.join(UNIT_NAME)).unwrap();
        assert!(unit.contains(&format!("ExecStart={}", bin.join("awui").display())));
        assert!(unit.contains("PATH=/bin"));
        assert!(String::from_utf8_lossy(&out).contains("also"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn link_install_symlinks_the_binary_and_a_second_install_repoints_atui() {
        let dir = temporary("link");
        let exe = fake_binary(&dir);
        let other = dir.join("other");
        std::fs::create_dir_all(&other).unwrap();
        let other_exe = fake_binary(&other);
        let bin = dir.join("bin");
        let units = dir.join("units");
        let runner = FakeSystemctl { calls: std::sync::Mutex::new(Vec::new()), fail: false };
        let env = Env::from_pairs(&[]);
        let mut out = Vec::new();
        let options = InstallOptions { unit_dir: &units, bin_dir: &bin, current_exe: &exe, env: &env, print: false, force: false, link: true };
        install_service(&options, &runner, &mut out).unwrap();
        assert_eq!(std::fs::read_link(bin.join("awui")).unwrap(), exe);
        // A different binary reinstalled over it: awui is the new link, atui follows to it.
        install_service(&InstallOptions { current_exe: &other_exe, ..options }, &runner, &mut out).unwrap();
        assert_eq!(std::fs::read_link(bin.join("awui")).unwrap(), other_exe);
        assert_eq!(std::fs::read_link(bin.join("atui")).unwrap(), Path::new("awui"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn install_enables_and_retires_a_legacy_unit_but_keeps_a_foreign_unit_without_force() {
        let dir = temporary("legacy");
        let exe = fake_binary(&dir);
        let bin = dir.join("bin");
        let units = dir.join("units");
        std::fs::create_dir_all(&units).unwrap();
        std::fs::write(units.join(LEGACY_UNIT_NAME), "[Service]\nExecStart=/node\n").unwrap();
        let runner = FakeSystemctl { calls: std::sync::Mutex::new(Vec::new()), fail: false };
        let env = Env::from_pairs(&[]);
        let mut out = Vec::new();
        let install = InstallOptions { unit_dir: &units, bin_dir: &bin, current_exe: &exe, env: &env, print: false, force: false, link: false };
        install_service(&install, &runner, &mut out).unwrap();
        assert!(!units.join(LEGACY_UNIT_NAME).exists());
        assert_eq!(runner.calls.lock().unwrap()[0], ["--user", "disable", "--now", LEGACY_UNIT_NAME]);
        assert!(String::from_utf8_lossy(&out).contains("retired legacy"));
        // A unit this installer did not write is kept until --force.
        std::fs::write(units.join(UNIT_NAME), "[Service]\nExecStart=/mine\n").unwrap();
        assert!(install_service(&install, &runner, &mut out).unwrap_err().contains("did not write"));
        assert_eq!(std::fs::read_to_string(units.join(UNIT_NAME)).unwrap(), "[Service]\nExecStart=/mine\n");
        install_service(&InstallOptions { force: true, ..install }, &runner, &mut out).unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn print_and_uninstall_have_no_side_effects_or_service_stop() {
        let dir = temporary("print");
        let exe = fake_binary(&dir);
        let bin = dir.join("bin");
        let units = dir.join("units");
        std::fs::create_dir_all(&units).unwrap();
        std::fs::write(units.join(LEGACY_UNIT_NAME), "legacy\n").unwrap();
        let runner = FakeSystemctl { calls: std::sync::Mutex::new(Vec::new()), fail: false };
        let env = Env::from_pairs(&[]);
        let mut out = Vec::new();
        install_service(&InstallOptions { unit_dir: &units, bin_dir: &bin, current_exe: &exe, env: &env, print: true, force: false, link: false }, &runner, &mut out).unwrap();
        assert!(!bin.exists());
        assert!(units.join(LEGACY_UNIT_NAME).exists(), "--print must not retire the legacy unit");
        assert!(runner.calls.lock().unwrap().is_empty());
        assert!(String::from_utf8_lossy(&out).contains(&format!("ExecStart={}", bin.join("awui").display())));
        std::fs::write(units.join(UNIT_NAME), unit_for(Path::new("/tmp/awui-serve"), "")).unwrap();
        uninstall_service(&UninstallOptions { unit_dir: &units, print: false, force: false }, &runner, &mut out).unwrap();
        assert_eq!(runner.calls.lock().unwrap()[0], ["--user", "disable", UNIT_NAME]);
        assert!(!units.join(UNIT_NAME).exists());
        assert!(runner.calls.lock().unwrap().iter().flatten().all(|arg| arg != "--now" && arg != "stop" && arg != "restart"));
        assert!(!bin.exists(), "uninstall keeps the installed files and touches no bin dir");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn atui_names_the_sibling_awui_or_this_binary_for_install_tui() {
        let dir = temporary("native");
        let exe = fake_binary(&dir);
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        assert_eq!(atui_target(&bin, &exe), exe);
        // An awui beside the link that is this binary: the relative name, so a
        // reinstall of awui is the new atui too.
        symlink(&exe, &bin.join("awui")).unwrap();
        assert_eq!(atui_target(&bin, &exe), Path::new("awui"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_build_with_a_client_beside_it_carries_it_into_the_install() {
        let dir = temporary("companion");
        let exe = fake_binary(&dir);
        let client = dir.join("awui-tui");
        std::fs::write(&client, "tui").unwrap();
        let bin = dir.join("bin");
        let units = dir.join("units");
        let runner = FakeSystemctl { calls: std::sync::Mutex::new(Vec::new()), fail: false };
        let env = Env::from_pairs(&[]);
        let mut out = Vec::new();
        let options = InstallOptions { unit_dir: &units, bin_dir: &bin, current_exe: &exe, env: &env, print: false, force: false, link: false };
        install_service(&options, &runner, &mut out).unwrap();
        assert_eq!(std::fs::read(bin.join("awui-tui")).unwrap(), b"tui");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn install_tui_links_atui_alone_and_a_second_call_replaces_the_wrapper() {
        let dir = temporary("tui");
        let exe = fake_binary(&dir);
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        // The old Bun wrapper script stands in for a TS install.
        std::fs::write(bin.join("atui"), "#!/bin/sh\nexec bun ...\n").unwrap();
        let env = Env::from_pairs(&[("AWUI_INSTALL_BIN_DIR", bin.to_str().unwrap())]);
        let mut out = Vec::new();
        install_tui(&env, &exe, &mut out).unwrap();
        assert_eq!(std::fs::read_link(bin.join("atui")).unwrap(), exe);
        assert!(String::from_utf8_lossy(&out).contains("atui installed at"));
        // Beside an awui link that is this very binary, the link is the name, not a path.
        symlink(&exe, &bin.join("awui")).unwrap();
        install_tui(&env, &exe, &mut out).unwrap();
        assert_eq!(std::fs::read_link(bin.join("atui")).unwrap(), Path::new("awui"));
        // A different awui beside it (an old install) links this binary instead.
        std::fs::remove_file(bin.join("awui")).unwrap();
        symlink(Path::new("/opt/awui-new/awui"), &bin.join("awui")).unwrap();
        install_tui(&env, &exe, &mut out).unwrap();
        assert_eq!(std::fs::read_link(bin.join("atui")).unwrap(), exe);
        // Default bin without an override and without HOME is a reported failure.
        assert!(install_tui(&Env::from_pairs(&[]), &exe, &mut out).unwrap_err().contains("$HOME"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_dispatch_accepts_a_temporary_unit_directory_and_print_does_not_call_systemctl() {
        let dir = temporary("parameter");
        let unit = dir.join("nested/unit");
        let log = dir.join("calls.log");
        let manager = dir.join("systemctl");
        crate::write_program(&manager, format!("#!/bin/sh\necho called >> {}\n", log.display()));
        let options = crate::CliOptions { unit_dir: None, systemctl: Some(manager) };
        let env = Env::from_pairs(&[("PATH", "/bin"), ("AWUI_INSTALL_BIN_DIR", dir.join("bin").to_str().unwrap())]);
        let mut out = Vec::new();
        let mut err = Vec::new();
        let args = vec!["install".to_string(), "service".to_string(), "--unit-dir".to_string(), unit.display().to_string(), "--print".to_string()];
        assert_eq!(run(&args, &env, &options, Path::new("/tmp/native-awui"), &mut out, &mut err), 0);
        assert!(!unit.exists());
        assert!(!log.exists());
        assert!(String::from_utf8_lossy(&out).contains(&format!("ExecStart={}", dir.join("bin/awui").display())));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_dispatch_installs_tui_and_refuses_link_on_uninstall() {
        let dir = temporary("dispatch");
        let exe = fake_binary(&dir);
        let bin = dir.join("bin");
        let units = dir.join("units");
        let options = crate::CliOptions { unit_dir: Some(units.clone()), systemctl: None };
        let env = Env::from_pairs(&[("AWUI_INSTALL_BIN_DIR", bin.to_str().unwrap())]);
        let mut out = Vec::new();
        let mut err = Vec::new();
        let args = vec!["install".to_string(), "tui".to_string()];
        assert_eq!(run(&args, &env, &options, &exe, &mut out, &mut err), 0);
        assert_eq!(std::fs::read_link(bin.join("atui")).unwrap(), exe);
        let args = vec!["uninstall".to_string(), "service".to_string(), "--link".to_string()];
        assert_eq!(run(&args, &env, &options, &exe, &mut out, &mut err), 64);
        assert!(String::from_utf8_lossy(&err).contains("--link only changes an install"));
        let args = vec!["install".to_string(), "tui".to_string(), "--nope".to_string()];
        assert_eq!(run(&args, &env, &options, &exe, &mut out, &mut err), 64);
        let _ = std::fs::remove_dir_all(dir);
    }
}
