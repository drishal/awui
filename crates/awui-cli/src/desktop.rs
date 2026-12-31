//! `awui desktop` activates the native Rune client, not the retired Electron shell.
//! A sibling binary takes precedence over PATH so a packaged install opens its
//! matching client. The child stays detached: this command only starts it.
//!
//! `awui install desktop` fetches that client from this version's GitHub release. It is not part of the server's
//! download because it is several times its size and a computer that only serves never needs it.
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use awui_core::config::Env;
use sha2::{Digest, Sha256};

/// Where the releases are; `AWUI_RELEASES_URL` names another copy laid out the same way (a mirror, a folder as `file://`).
const RELEASES: &str = "https://github.com/drishal/awui/releases/download";
/// Neither the download nor what it unpacks to may fill a disk: today they are about 50 and 160 MB.
const MAX_PACKED: u64 = 256 << 20;
const MAX_CLIENT: u64 = 768 << 20;

fn executable(path: &Path) -> bool {
    if !path.is_file() { return false }
    #[cfg(unix)] {
        use std::os::unix::fs::PermissionsExt;
        return path.metadata().is_ok_and(|metadata| metadata.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    true
}

/// An explicit program path serves tests and unusual installations; normal lookup
/// never guesses a frontend entry point or a checkout's UI source.
pub fn find_rune(current_exe: &Path, env: &Env) -> Option<PathBuf> {
    if let Some(path) = env.non_empty("AWUI_RUNE_BIN").map(PathBuf::from) {
        return executable(&path).then_some(path)
    }
    if let Some(parent) = current_exe.parent() {
        let sibling = parent.join(if cfg!(windows) { "awui-rune.exe" } else { "awui-rune" });
        if executable(&sibling) { return Some(sibling); }
    }
    let name = if cfg!(windows) { "awui-rune.exe" } else { "awui-rune" };
    env.get("PATH").unwrap_or("").split(if cfg!(windows) { ';' } else { ':' })
        .filter(|dir| !dir.is_empty())
        .map(|dir| Path::new(dir).join(name))
        // Where `awui install desktop` puts it, which is not on every PATH.
        .chain(crate::service::default_bin_dir(env).ok().map(|dir| dir.join(name)))
        .find(|candidate| executable(candidate))
}

/// One file of a release, by curl, which knows this computer's proxy and certificates and draws its own progress.
fn download(url: &str, to: &Path, progress: bool) -> Result<(), String> {
    let mut command = awui_core::process::command("curl", &[]);
    command.args(["-fL", "--proto", "=https,file", "--proto-redir", "=https", "--max-redirs", "5", "--connect-timeout", "20", "--speed-limit", "1000", "--speed-time", "60"])
        .args(["--max-filesize", &MAX_PACKED.to_string(), if progress { "--progress-bar" } else { "-sS" }, "-o"]).arg(to).args(["--", url])
        .stdin(std::process::Stdio::null());
    // The progress bar is drawn on stderr, so only the quiet request's words can be kept for the error.
    if progress { command.stderr(std::process::Stdio::inherit()); }
    let output = command.output().map_err(|error| format!("cannot run curl, which downloads the client: {error}"))?;
    if output.status.success() { return Ok(()) }
    let said = String::from_utf8_lossy(&output.stderr);
    Err(format!("cannot download {url}{}{}", if said.trim().is_empty() { "" } else { ": " }, said.trim()))
}

/// Unpack a verified download and prove it starts here, before it takes the installed client's place.
fn unpack(packed: &Path, sum: &Path, client: &Path, version: &str) -> Result<(), String> {
    let bytes = std::fs::read(packed).map_err(|error| format!("cannot read the download: {error}"))?;
    let expected = std::fs::read_to_string(sum).map_err(|error| format!("cannot read the checksum: {error}"))?;
    let actual: String = Sha256::digest(&bytes).iter().map(|byte| format!("{byte:02x}")).collect();
    if expected.split_whitespace().next() != Some(actual.as_str()) {
        return Err("the download does not match its published checksum, so nothing was installed; try again".into())
    }
    let mut from = zstd::stream::read::Decoder::new(bytes.as_slice()).map_err(|error| format!("cannot unpack the download: {error}"))?.take(MAX_CLIENT);
    {
        let mut to = std::fs::File::create(client).map_err(|error| format!("cannot write {}: {error}", client.display()))?;
        std::io::copy(&mut from, &mut to).map_err(|error| format!("cannot unpack the download: {error}"))?;
    }
    #[cfg(unix)] {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(client, std::fs::Permissions::from_mode(0o755)).map_err(|error| format!("cannot set {} permissions: {error}", client.display()))?;
    }
    // `awui desktop` starts it detached with nowhere to print, so a missing system library is only ever told here.
    let output = Command::new(client).arg("--version").stdin(std::process::Stdio::null()).output().map_err(|error| format!("the client does not run on this computer: {error}"))?;
    if output.status.success() && String::from_utf8_lossy(&output.stdout).trim() == version { return Ok(()) }
    Err(format!("the client does not run on this computer, so nothing was installed: {}", String::from_utf8_lossy(&output.stderr).trim()))
}

/// A client someone set up by hand is not this command's to replace or remove: `setup.sh --rune`'s link into a checkout,
/// or a launcher script around one. Both are tiny, and a released client is over a hundred megabytes.
fn refuse_foreign(target: &Path) -> Result<(), String> {
    if std::fs::symlink_metadata(target).is_ok_and(|metadata| metadata.len() < 1 << 20) {
        return Err(format!("{} is a link or a script for a client built from source, not a downloaded one; it was left alone (remove it yourself to use the released client)", target.display()))
    }
    Ok(())
}

/// `awui install desktop`: this version's client into ~/.local/bin, replaced in one rename.
pub(crate) fn install(env: &Env, out: &mut dyn Write) -> Result<(), String> {
    let version = env!("CARGO_PKG_VERSION");
    let bin = crate::service::default_bin_dir(env)?;
    let target = bin.join("awui-rune");
    refuse_foreign(&target)?;
    crate::service::create_private_dir(&bin)?;
    let name = format!("awui-rune-{version}-{}-unknown-linux-gnu.zst", std::env::consts::ARCH);
    let url = format!("{}/v{version}/{name}", env.non_empty("AWUI_RELEASES_URL").unwrap_or(RELEASES).trim_end_matches('/'));
    let part = |kind: &str| bin.join(format!(".awui-rune.{}.{kind}", std::process::id()));
    let (sum, packed, client) = (part("sha256"), part("zst"), part("tmp"));
    let result = (|| {
        // The small file first: a version without a desktop client is told before anything big is fetched.
        download(&format!("{url}.sha256"), &sum, false).map_err(|error| format!("{error}\nawui {version} may have no desktop client for this computer; ./setup.sh --rune in a checkout builds one"))?;
        writeln!(out, "downloading awui-rune {version}").map_err(|error| error.to_string())?;
        download(&url, &packed, true)?;
        unpack(&packed, &sum, &client, version)?;
        std::fs::rename(&client, &target).map_err(|error| format!("cannot install {}: {error}", target.display()))
    })();
    for file in [&sum, &packed, &client] { let _ = std::fs::remove_file(file); }
    result?;
    writeln!(out, "awui-rune {version} installed at {}; start it with `awui desktop`.", target.display()).map_err(|error| error.to_string())
}

/// `awui uninstall desktop`: the client's one file; its settings stay.
pub(crate) fn uninstall(env: &Env, out: &mut dyn Write) -> Result<(), String> {
    let target = crate::service::default_bin_dir(env)?.join("awui-rune");
    refuse_foreign(&target)?;
    let said = match std::fs::remove_file(&target) {
        Ok(()) => format!("removed {}", target.display()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => format!("no desktop client at {}", target.display()),
        Err(error) => return Err(format!("cannot remove {}: {error}", target.display())),
    };
    writeln!(out, "{said}").map_err(|error| error.to_string())
}

/// Starting keeps the child out of the CLI's terminal and lifetime without a shell.
/// An ordinary spawn still leaves a parent/child process relationship only.
fn launch_detached(program: &Path, args: &[String]) -> Result<(), String> {
    let mut command = Command::new(program);
    command.args(args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(unix)] {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command.spawn().map(|_| ()).map_err(|error| format!("cannot start {}: {error}", program.display()))
}

pub(crate) fn run(args: &[String], env: &Env, current_exe: &Path, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if args.iter().any(|argument| matches!(argument.as_str(), "--help" | "-h")) {
        let text = "awui desktop [app arguments]\n\nLaunch the native Rune desktop client. Electron is not used.\nThe client is found beside awui, on PATH, or at AWUI_RUNE_BIN.\n`awui install desktop` downloads the one for this version.";
        return writeln!(out, "{text}").map_or(1, |()| 0)
    }
    if let Some(bad) = args.iter().find(|argument| argument.starts_with("--install-icon")) {
        crate::write_error(err, format!("desktop: {bad} belongs to the Electron installer; `awui install desktop` installs the Rune client"));
        return 64
    }
    match find_rune(current_exe, env) {
        None => {
            crate::write_error(err, "desktop: the native Rune client (awui-rune) is not installed beside awui or on PATH; `awui install desktop` downloads it. Electron is not launched.");
            1
        }
        Some(program) => match launch_detached(&program, args) {
            Ok(()) => writeln!(out, "started the native Rune client: {}", program.display()).map_or(1, |()| 0),
            Err(error) => { crate::write_error(err, error); 1 }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(path: &Path) {
        std::fs::write(path, b"#!/bin/sh\nexit 0\n").unwrap();
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    #[test]
    fn finds_a_rune_sibling_before_path_and_a_missing_client_has_a_clear_answer() {
        let root = std::env::temp_dir().join(format!("awui-desktop-cli-{}", rand::random::<u64>()));
        std::fs::create_dir_all(root.join("bin")).unwrap();
        std::fs::create_dir_all(root.join("path")).unwrap();
        touch(&root.join("path/awui-rune"));
        let env = Env::from_pairs(&[("PATH", root.join("path").to_str().unwrap())]);
        assert_eq!(find_rune(&root.join("bin/awui"), &env), Some(root.join("path/awui-rune")));
        touch(&root.join("bin/awui-rune"));
        assert_eq!(find_rune(&root.join("bin/awui"), &env), Some(root.join("bin/awui-rune")));
        assert_eq!(find_rune(&root.join("bin/awui"), &Env::from_pairs(&[("AWUI_RUNE_BIN", "/missing/rune")])), None);
        // `awui install desktop`'s folder is looked in even when PATH does not name it.
        assert_eq!(find_rune(&root.join("none/awui"), &Env::from_pairs(&[("AWUI_INSTALL_BIN_DIR", root.join("path").to_str().unwrap())])), Some(root.join("path/awui-rune")));
        let mut out = Vec::new();
        let mut err = Vec::new();
        assert_eq!(run(&[], &Env::from_pairs(&[]), &root.join("none/awui"), &mut out, &mut err), 1);
        assert!(String::from_utf8_lossy(&err).contains("awui-rune"));
        assert!(String::from_utf8_lossy(&err).contains("awui install desktop"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn launching_returns_after_the_client_is_started() {
        let root = std::env::temp_dir().join(format!("awui-desktop-launch-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&root).unwrap();
        let client = root.join("awui-rune");
        let marker = root.join("started.txt");
        crate::write_program(&client, format!("#!/bin/sh\nprintf '%s\\n' \"$*\" > '{}'\n", marker.display()));
        let mut out = Vec::new();
        let mut err = Vec::new();
        let env = Env::from_pairs(&[("AWUI_RUNE_BIN", client.to_str().unwrap())]);
        assert_eq!(run(&["--chat".into(), "one".into()], &env, Path::new("/awui"), &mut out, &mut err), 0, "{}", String::from_utf8_lossy(&err));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let mut content = String::new();
        while std::time::Instant::now() < deadline {
            content = std::fs::read_to_string(&marker).unwrap_or_default();
            if !content.is_empty() { break }
            std::thread::yield_now();
        }
        assert_eq!(content, "--chat one\n");
        std::fs::remove_file(marker).unwrap();
        let _ = std::fs::remove_dir_all(root);
    }
}
