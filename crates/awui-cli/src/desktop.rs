//! `awui desktop` activates the native Rune client, not the retired Electron shell.
//! A sibling binary takes precedence over PATH so a packaged install opens its
//! matching client. The child stays detached: this command only starts it.
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use awui_core::config::Env;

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
        .find(|candidate| executable(candidate))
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
        let text = "awui desktop [app arguments]\n\nLaunch the native Rune desktop client. Electron is not used.\nThe client is found beside awui, on PATH, or at AWUI_RUNE_BIN.";
        return writeln!(out, "{text}").map_or(1, |()| 0)
    }
    if let Some(bad) = args.iter().find(|argument| argument.starts_with("--install-icon")) {
        crate::write_error(err, format!("desktop: {bad} belongs to the Electron installer; install the Rune client with its own package"));
        return 64
    }
    match find_rune(current_exe, env) {
        None => {
            crate::write_error(err, "desktop: the native Rune client (awui-rune) is not installed beside awui or on PATH; install it or set AWUI_RUNE_BIN. Electron is not launched.");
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
        let mut out = Vec::new();
        let mut err = Vec::new();
        assert_eq!(run(&[], &Env::from_pairs(&[]), &root.join("none/awui"), &mut out, &mut err), 1);
        assert!(String::from_utf8_lossy(&err).contains("awui-rune"));
        assert!(String::from_utf8_lossy(&err).contains("Electron is not launched"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn launching_returns_after_the_client_is_started() {
        let root = std::env::temp_dir().join(format!("awui-desktop-launch-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&root).unwrap();
        let client = root.join("awui-rune");
        let marker = root.join("started.txt");
        std::fs::write(&client, format!("#!/bin/sh\nprintf '%s\\n' \"$*\" > '{}'\n", marker.display())).unwrap();
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&client, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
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