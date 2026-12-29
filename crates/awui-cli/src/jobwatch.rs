//! `awui jobwatch`: run a long command in a tmux session of its own and hand the call back at once. The
//! session is the one a person can attach to; its terminal is recorded in a log in awui's state folder, which
//! the server reads to draw the build's or the test run's progress in the chat that started it, whatever the
//! agent (`crates/awui-harness/src/job_files.rs`, `src/server/harness/job-files.ts`).
//!
//! `script` does the recording: a program that draws a bar for a terminal still finds one, and its exit code
//! comes back. The first line printed is the one a server looks for: `jobwatch: <id> <log>`.
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use awui_core::config::Env;

use crate::mcp_setup::shell_quote;

const HELP: &str = "awui jobwatch [--tmux NAME] COMMAND [ARGS...]

Runs a long command in a tmux session and returns at once. A chat that started it shows how far it has got.
The command's own words are run as they are; for a pipe or `&&`, pass `sh -c '...'`.

  --tmux NAME   the session's name (default: the job's id); `tmux attach -r -t NAME` watches it
";
/// Kept this long after a job ended, for a chat reopened later in the day.
const KEEP: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, PartialEq, Eq)]
struct Request {
    name: Option<String>,
    command: Vec<String>,
}

fn parse(args: &[String]) -> Result<Request, String> {
    let mut args = args.iter().map(String::as_str).peekable();
    let mut name = None;
    while let Some(arg) = args.peek().copied().filter(|arg| arg.starts_with('-')) {
        args.next();
        if arg == "--" { break; }
        name = Some(match arg.split_once('=') {
            Some(("--tmux", name)) => name,
            None if arg == "--tmux" => args.next().ok_or("--tmux needs a name")?,
            _ => return Err(format!("unknown option {arg}")),
        }.to_string());
    }
    // tmux reads `.` and `:` in a name as a window and a pane.
    if let Some(name) = &name && (name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))) {
        return Err("a session's name is letters, digits, - and _".into());
    }
    let command: Vec<String> = args.map(str::to_string).collect();
    if command.is_empty() { return Err("no command to run".into()); }
    Ok(Request { name, command })
}

/// Variables that tell a program an agent is reading, which makes test runners hide the progress this is for,
/// and those that belong to the terminal the call came from.
fn dropped(name: &str) -> bool {
    matches!(name, "CLAUDECODE" | "AI_AGENT" | "AGENT" | "NO_COLOR" | "TERM" | "TMUX" | "TMUX_PANE" | "PWD" | "OLDPWD" | "SHLVL" | "_") || name.starts_with("CLAUDE_CODE_")
}

/// The script the session runs. The caller's environment goes with it (a `devenv shell`'s PATH; tmux's own
/// server would give another), and it deletes itself before the command: that environment is for the job alone.
fn runner(command: &[String], cwd: &Path, vars: impl Iterator<Item = (OsString, OsString)>, log: &Path, macos: bool) -> String {
    let quote = |path: &Path| shell_quote(&path.to_string_lossy());
    let mut out = String::new();
    for (name, value) in vars {
        let (Some(name), Some(value)) = (name.to_str(), value.to_str()) else { continue };
        let named = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if named && !dropped(name) { out += &format!("export {name}={}\n", shell_quote(value)); }
    }
    let words = command.iter().map(|word| shell_quote(word)).collect::<Vec<_>>().join(" ");
    let record = if macos { format!("script -qF {} {words}", quote(log)) } else { format!("script -qefc {} {}", shell_quote(&words), quote(log)) };
    let exit = quote(&log.with_extension("exit"));
    out + &format!("rm -f -- \"$0\"\ncd {} || exit 1\necho $$ > {}\ntrap 'echo stopped > {}; exit 129' HUP TERM\n{record}\necho $? > {exit}\n", quote(cwd), quote(&log.with_extension("pid")), exit.replace('\'', "'\\''"))
}

/// Take away what jobs that ended over a day ago left behind.
fn tidy(dir: &Path) {
    for file in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = file.path();
        let old = file.metadata().and_then(|info| info.modified()).is_ok_and(|at| SystemTime::now().duration_since(at).is_ok_and(|age| age > KEEP));
        let ours = path.file_stem().and_then(|stem| stem.to_str()).is_some_and(awui_harness::job_files::is_jobwatch_id);
        if !old || !ours { continue; }
        // A quiet job that still runs keeps its log.
        let pid = std::fs::read_to_string(path.with_extension("pid")).ok().and_then(|pid| pid.trim().parse::<u32>().ok());
        if path.with_extension("exit").exists() || !pid.is_some_and(awui_harness::hermes::process_alive) { let _ = std::fs::remove_file(path); }
    }
}

#[cfg(unix)]
fn private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
}

#[cfg(unix)]
fn write_private(file: &Path, text: &str) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(file)?.write_all(text.as_bytes())
}

#[cfg(not(unix))]
fn private_dir(dir: &Path) -> std::io::Result<()> { std::fs::create_dir_all(dir) }

#[cfg(not(unix))]
fn write_private(file: &Path, text: &str) -> std::io::Result<()> { std::fs::write(file, text) }

fn launch(request: &Request, dir: &Path, cwd: &Path, tmux: &Path) -> Result<(String, String, PathBuf), String> {
    private_dir(dir).map_err(|error| format!("cannot make {}: {error}", dir.display()))?;
    tidy(dir);
    let id = format!("jw-{:08x}", rand::random::<u32>());
    let log = dir.join(format!("{id}.log"));
    let name = request.name.clone().unwrap_or_else(|| id.clone());
    let script = log.with_extension("sh");
    write_private(&log, "").and_then(|()| write_private(&script, &runner(&request.command, cwd, std::env::vars_os(), &log, cfg!(target_os = "macos"))))
        .map_err(|error| format!("cannot write in {}: {error}", dir.display()))?;
    let made = std::process::Command::new(tmux).args(["new-session", "-d", "-x", "160", "-y", "48", "-s", &name, "sh"]).arg(&script).output();
    let failed = match made {
        Ok(made) if made.status.success() => return Ok((id, name, log)),
        Ok(made) => String::from_utf8_lossy(&made.stderr).trim().to_string(),
        Err(error) => format!("tmux is needed and did not start: {error}"),
    };
    let _ = std::fs::remove_file(&script);
    let _ = std::fs::remove_file(&log);
    Err(failed)
}

pub fn run(args: &[String], env: &Env, cwd: &Path, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if matches!(args.first().map(String::as_str), None | Some("--help" | "-h")) {
        let _ = write!(out, "{HELP}");
        return if args.is_empty() { crate::EXIT_USAGE } else { crate::EXIT_OK };
    }
    if cfg!(windows) {
        crate::write_error(err, "jobwatch: tmux is needed, and Windows has none");
        return crate::EXIT_FAILED;
    }
    let request = match parse(args) {
        Ok(request) => request,
        Err(error) => {
            crate::write_error(err, format!("jobwatch: {error}"));
            return crate::EXIT_USAGE;
        }
    };
    match launch(&request, &crate::clients::state_dir(env).join("jobs"), cwd, Path::new("tmux")) {
        Ok((id, name, log)) => {
            let _ = writeln!(out, "jobwatch: {id} {}\nRunning in the tmux session {name}, which closes when it ends. Its exit code is written to {} then.", log.display(), log.with_extension("exit").display());
            crate::EXIT_OK
        }
        Err(error) => {
            crate::write_error(err, format!("jobwatch: {error}"));
            crate::EXIT_FAILED
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn words(words: &[&str]) -> Vec<String> { words.iter().map(ToString::to_string).collect() }

    #[test]
    fn its_own_option_stops_where_the_command_starts() {
        assert_eq!(parse(&words(&["--tmux", "t", "npm", "test", "--", "--run"])).unwrap(), Request { name: Some("t".into()), command: words(&["npm", "test", "--", "--run"]) });
        assert_eq!(parse(&words(&["--", "-x"])).unwrap(), Request { name: None, command: words(&["-x"]) });
        for bad in [&["--tmux"][..], &["--tmux", "a:b", "ls"], &["--wat", "ls"], &["--tmux", "a"]] { assert!(parse(&words(bad)).is_err(), "{bad:?}"); }
    }

    /// The runner without tmux: the recording, the exit code, the environment and the folder are all its own work.
    #[test]
    fn the_runner_records_the_command_and_its_exit_code() {
        let dir = std::env::temp_dir().join(format!("awui-jobwatch-{}-it's", rand::random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("jw-0011aabb.log");
        let script = log.with_extension("sh");
        let vars = [("PATH", std::env::var("PATH").unwrap()), ("GREETING", "it's $HOME".into()), ("CLAUDECODE", "1".into())];
        let vars = vars.into_iter().map(|(name, value)| (name.into(), value.into()));
        std::fs::write(&script, runner(&words(&["sh", "-c", "echo \"$GREETING\" [$CLAUDECODE] in \"$(pwd)\"; test -t 1 && echo terminal; exit 7"]), &dir, vars, &log, cfg!(target_os = "macos"))).unwrap();
        std::process::Command::new("sh").arg(&script).env_remove("CLAUDECODE").stdout(std::process::Stdio::null()).status().unwrap();
        let said = std::fs::read_to_string(&log).unwrap();
        assert!(said.contains("it's $HOME [] in ") && said.contains("it's\r\nterminal"), "{said}");
        assert_eq!(std::fs::read_to_string(log.with_extension("exit")).unwrap(), "7\n");
        assert!(!script.exists(), "the environment does not outlive the start");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
