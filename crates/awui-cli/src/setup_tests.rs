//! `awui setup` with a scripted person and scripted agents in a scratch home: what it prints, what it asks, and what it
//! leaves in config.yml. No agent of the developer's is started, no server is looked for outside the scratch state
//! folder, and systemd is a script.
use super::*;
use std::path::PathBuf;

struct Computer { root: PathBuf, pairs: Vec<(String, String)> }

impl Drop for Computer {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.root); }
}

impl Computer {
    /// Claude Code (signed out) and Codex (signed in) are here, omp is broken, and the rest are missing.
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("awui-setup-cli-{:x}", rand::random::<u64>()));
        std::fs::create_dir_all(root.join("bin")).unwrap();
        let program = |name: &str, text: &str| crate::write_program(&root.join("bin").join(name), format!("#!/bin/sh\n{text}\n"));
        program("claude", "case \"$*\" in --version) echo 2.4.1;; 'auth status') echo '{\"loggedIn\": false}'; exit 1;; esac");
        program("codex", "case \"$*\" in --version) echo 0.98.0;; 'login status') echo 'Logged in using ChatGPT';; esac");
        program("omp", "echo 'bad install' >&2; exit 1");
        program("systemctl", &format!("echo \"$*\" >> '{}'", root.join("systemctl.log").display()));
        let path = |name: &str| root.join(name).to_string_lossy().into_owned();
        let mut pairs = vec![("HOME".into(), path("home")), ("AWUI_CONFIG_DIR".into(), path("config")), ("AWUI_STATE_DIR".into(), path("state")), ("AWUI_INSTALL_BIN_DIR".into(), path("installed")), ("HERMES_HOME".into(), path("hermes")), ("LANG".into(), "en_US.UTF-8".into()), ("PATH".into(), "/usr/bin:/bin".into())];
        for id in ["claude", "codex", "omp", "pi", "hermes", "opencode", "grok", "dsh"] { pairs.push((format!("{}_BIN", id.to_uppercase()), path(&format!("bin/{id}")))); }
        Self { root, pairs }
    }

    fn with(mut self, name: &str, value: &str) -> Self { self.pairs.push((name.into(), value.into())); self }

    /// The exit code, what it printed, and its errors.
    fn run(&self, args: &[&str], typed: Option<&str>) -> (u8, String, String) {
        let pairs: Vec<(&str, &str)> = self.pairs.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
        let env = Env::from_pairs(&pairs);
        let options = crate::CliOptions { systemctl: Some(self.root.join("bin/systemctl")), unit_dir: Some(self.root.join("units")) };
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        let exe = self.root.join("bin/claude");
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run_with(&args, &Surroundings { env: &env, options: &options, current_exe: &exe, terminal: typed.is_some() }, &mut typed.unwrap_or("").as_bytes(), &mut out, &mut err);
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    }

    fn saved(&self) -> Option<UserConfig> { read_user_config(Some(&self.root.join("config"))).unwrap().map(|read| read.config) }
}

#[test]
fn enter_all_the_way_keeps_the_defaults_and_is_not_asked_again() {
    let computer = Computer::new();
    setup::save(&computer.root.join("state"), SetupStatus::Pending).unwrap();
    // Agents, sidebar, theme, service (no), desktop.
    let (code, out, err) = computer.run(&[], Some("\n\n\nn\n\n"));
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    assert!(out.contains("  1 [x] Claude Code  Installed, not signed in: run `claude auth login`"), "{out}");
    assert!(out.contains("  2 [x] Codex        0.98.0 · Signed in"), "{out}");
    assert!(out.contains("      - omp          Didn't start: `omp --version` failed: bad install"), "{out}");
    assert!(out.contains("Pi: https://pi.dev"), "{out}");
    assert!(out.ends_with("Start it with `awui`. Open http://127.0.0.1:4783\n"), "{out}");
    let saved = computer.saved().unwrap();
    assert_eq!((saved.harnesses_off.as_slice(), saved.sidebar_layout.as_deref(), saved.theme.as_deref()), (&[][..], Some("agents"), Some("system")));
    assert!(!setup::pending(&computer.root.join("state")), "the page does not ask the same questions");
    assert!(!out.contains('\x1b'), "no TERM, no escapes");
}

#[test]
fn the_answers_are_saved_and_one_agent_stays_on() {
    let computer = Computer::new();
    let (code, out, err) = computer.run(&[], Some("1 2\n7\n\n2\n9\n3\nn\nn\n"));
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    assert!(out.contains("One agent always stays on."), "{out}");
    assert!(out.contains("Use the numbers 1 to 2."), "{out}");
    assert!(out.contains("Use a number from 1 to 3."), "{out}");
    let saved = computer.saved().unwrap();
    assert_eq!((saved.harnesses_off, saved.sidebar_layout.as_deref(), saved.theme.as_deref()), (vec!["claude".to_string()], Some("inbox"), Some("dark")));

    // Asked again, it starts from what was saved.
    let (code, out, _) = computer.run(&[], Some("\n\n\nn\nn\n"));
    assert_eq!(code, 0);
    assert!(out.contains("  1 [ ] Claude Code") && out.contains("Number, or Enter for 2:") && out.contains("Number, or Enter for 3:"), "{out}");
    assert_eq!(computer.saved().unwrap().harnesses_off, ["claude"]);
}

#[test]
fn an_input_that_ends_early_saves_nothing() {
    let computer = Computer::new();
    for typed in ["", "1\n", "\n2\n", "\n\n\n", "\n\n\nn\n"] {
        let (code, _, err) = computer.run(&[], Some(typed));
        assert_eq!(code, 1, "{typed:?}");
        assert!(err.contains("nothing was saved"), "{typed:?}: {err}");
    }
    assert!(computer.saved().is_none());
}

#[test]
fn without_a_terminal_it_asks_nothing_and_writes_only_when_told() {
    let computer = Computer::new();
    let (code, out, err) = computer.run(&[], None);
    assert_eq!(code, 1);
    assert!(out.contains("Codex") && err.contains("--yes"), "{out}{err}");
    let (code, out, _) = computer.run(&["--json"], None);
    let plan: Value = serde_json::from_str(&out).expect("stdout is the report alone");
    let codex = plan["agents"].as_array().unwrap().iter().find(|agent| agent["id"] == "codex").unwrap();
    assert_eq!((code, &plan["saved"], &codex["on"], &codex["status"]), (0, &json!(false), &json!(true), &json!("0.98.0 · Signed in")));
    assert!(computer.saved().is_none());

    let (code, out, err) = computer.run(&["--yes", "--json", "--agents", "codex", "--sidebar", "inbox", "--theme", "light", "--service"], None);
    assert_eq!((code, err.as_str()), (0, ""));
    assert_eq!(serde_json::from_str::<Value>(&out).unwrap()["saved"], json!(true));
    let saved = computer.saved().unwrap();
    assert_eq!((saved.harnesses_off, saved.sidebar_layout.as_deref(), saved.theme.as_deref()), (vec!["claude".to_string()], Some("inbox"), Some("light")));
    if cfg!(target_os = "linux") {
        assert!(computer.root.join("units/awui.service").is_file());
        assert!(std::fs::read_to_string(computer.root.join("systemctl.log")).unwrap().contains("--user enable --now awui.service"));
    }
}

#[test]
fn an_answer_that_cannot_be_is_refused_before_anything_is_written() {
    let computer = Computer::new();
    for (args, said) in [(&["--agents", "pi", "--yes"][..], "pi is not ready"), (&["--agents", ",", "--yes"], "at least one"), (&["--theme", "pink"], "system, light, dark"), (&["--sidebar"], "needs a value"), (&["--nope"], "unknown option")] {
        let (code, _, err) = computer.run(args, None);
        assert_eq!(code, EXIT_USAGE, "{args:?}");
        assert!(err.contains(said), "{args:?}: {err}");
    }
    assert!(computer.saved().is_none());
}

#[cfg(target_os = "linux")]
#[test]
fn a_remote_server_is_told_how_to_be_reached_and_stay_up() {
    let computer = Computer::new().with("SSH_CONNECTION", "10.0.0.9 50000 10.0.0.2 22").with("USER", "sam").with("DISPLAY", ":0");
    let (code, out, err) = computer.run(&[], Some("\n\n\n\n\n"));
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    assert!(out.contains("running in the background? [Y/n]") && out.contains("desktop app too? [y/N]"), "{out}");
    assert!(out.contains("loginctl enable-linger"), "{out}");
    assert!(out.contains("From your own computer, run\n\n  ssh -L 4783:127.0.0.1:4783 sam@10.0.0.2\n"), "{out}");
    // Set up once, it is not offered a second service.
    let (_, out, _) = computer.run(&[], Some("\n\n\n\n"));
    assert!(!out.contains("background?"), "{out}");
}

#[test]
fn a_plain_locale_gets_plain_letters_and_a_capable_terminal_bold_titles() {
    let computer = Computer::new().with("LANG", "C").with("TERM", "xterm");
    let (_, out, _) = computer.run(&[], Some("\n\n\nn\nn\n"));
    assert!(out.is_ascii(), "{out}");
    assert!(out.contains("0.98.0 - Signed in") && out.contains("\x1b[1mWhich theme?\x1b[0m"), "{out}");
    let (_, out, _) = Computer::new().with("TERM", "xterm").with("NO_COLOR", "1").run(&[], Some("\n\n\nn\nn\n"));
    assert!(!out.contains('\x1b'));
}
