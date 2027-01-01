//! The first-run setup, shared by its screens in the browser and the desktop app and by `awui setup`: whether this
//! computer has been through it, where each agent is installed from, and what an agent's own CLI says about being
//! signed in. awui never reads an agent's credentials: it asks the agent, and where the agent has no answer worth
//! trusting, setup makes no claim.
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

const FILE: &str = "setup.json";

/// Where setup stands. A computer that used awui before this existed has no file and counts as done.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SetupStatus {
    Pending,
    Completed,
    Skipped,
}

#[derive(Serialize, Deserialize)]
struct SetupFile {
    version: u32,
    status: SetupStatus,
}

fn file_of(state_dir: &Path) -> PathBuf { state_dir.join(FILE) }

/// Whether the screens should open by themselves.
pub fn pending(state_dir: &Path) -> bool {
    std::fs::read_to_string(file_of(state_dir)).ok().and_then(|text| serde_json::from_str::<SetupFile>(&text).ok()).is_some_and(|file| file.status == SetupStatus::Pending)
}

pub fn save(state_dir: &Path, status: SetupStatus) -> std::io::Result<()> {
    crate::state::write_json_sync(&file_of(state_dir), &SetupFile { version: 1, status })
}

/// Ask for setup on a computer that has never run awui. Called before a server writes its first files: the cookie
/// secret is the oldest of them, so its presence, or a config.yml, means somebody is already at home here.
pub fn mark_first_run(state_dir: &Path, config_dir: Option<&Path>) {
    let Some(config_dir) = config_dir else { return };
    if file_of(state_dir).exists() || state_dir.join("cookie-secret").exists() || config_dir.join("config.yml").exists() { return; }
    // A folder that cannot be written is reported by the server's own start; setup is only offered.
    let _ = save(state_dir, SetupStatus::Pending);
}

/// Whether an agent's program is on this computer at all, so one that will not start is not called missing.
pub fn installed(program: &str, env: &[(String, String)]) -> bool {
    let path = env.iter().find(|(name, _)| name == "PATH").map_or("", |(_, path)| path.as_str());
    // On Windows this is the file a chat would start, npm's `.cmd` among them; elsewhere the name as it was given.
    let file = crate::process::program(program, Some(path));
    if file.components().count() > 1 { return file.is_file(); }
    std::env::split_paths(path).filter(|dir| dir.is_absolute()).any(|dir| dir.join(&file).is_file())
}

/// An agent's own program and the variables its chats are started with, over `base` (this process's own).
pub fn launch_of(config: &crate::config::ServerConfig, id: &str, base: impl IntoIterator<Item = (String, String)>) -> (String, Vec<(String, String)>) {
    let launch = config.launch.iter().find(|(name, _)| name == id).map(|(_, launch)| launch.clone()).unwrap_or_default();
    let mut environment: Vec<(String, String)> = base.into_iter().filter(|(name, _)| !launch.env.iter().any(|(own, _)| own == name)).collect();
    environment.extend(launch.env.0);
    (launch.command.unwrap_or_else(|| id.to_string()), environment)
}

/// The page that says how to install an agent, for one that is not here yet.
pub fn install_page(harness: &str) -> Option<&'static str> {
    Some(match harness {
        "claude" => "https://code.claude.com/docs/en/setup",
        "codex" => "https://developers.openai.com/codex/cli",
        "opencode" => "https://opencode.ai/docs",
        "pi" => "https://pi.dev",
        "omp" => "https://omp.sh",
        "hermes" => "https://github.com/NousResearch/hermes-agent",
        "grok" => "https://docs.x.ai/build/overview",
        "dsh" => "https://github.com/deepseek-ai/deepseek-harness",
        _ => return None,
    })
}

/// How an agent signs in from the browser alone, and how it says whether it is signed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignIn {
    /// Opens the agent's sign-in page and ends by itself once the person has finished there.
    pub login: &'static [&'static str],
    status: &'static [&'static str],
}

/// Only agents that were seen to do both without a terminal. The others ask in their first chat, as they always have.
pub fn sign_in(harness: &str) -> Option<SignIn> {
    match harness {
        "claude" => Some(SignIn { login: &["auth", "login"], status: &["auth", "status"] }),
        "codex" => Some(SignIn { login: &["login"], status: &["login", "status"] }),
        _ => None,
    }
}

/// What the status command's answer means; `None` for one this does not know (an older version, an error).
fn signed_in(harness: &str, ok: bool, stdout: &str, stderr: &str) -> Option<bool> {
    match harness {
        "claude" => serde_json::from_str::<serde_json::Value>(stdout).ok()?.get("loggedIn")?.as_bool(),
        // Codex words the good answer by account type, on stderr in some versions; the bad one is always these words.
        "codex" if ok => Some(true),
        "codex" => [stdout, stderr].iter().any(|text| text.contains("Not logged in")).then_some(false),
        _ => None,
    }
}

/// Ask the agent whether it is signed in. The answer's text may name an account, so it goes no further than this.
pub fn ask_signed_in(harness: &str, program: &str, environment: Vec<(String, String)>) -> Option<bool> {
    let args: Vec<String> = sign_in(harness)?.status.iter().map(|arg| arg.to_string()).collect();
    let output = crate::process::bounded_with_environment(Path::new(program), &args, Duration::from_secs(15), environment).ok()?;
    signed_in(harness, output.status.success(), &String::from_utf8_lossy(&output.stdout), &String::from_utf8_lossy(&output.stderr))
}

/// The address a login prints for a browser that did not open by itself.
pub fn sign_in_page(output: &str) -> Option<&str> {
    output.split_whitespace().find(|word| word.starts_with("https://"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_installed_when_its_file_is_on_the_path() {
        let folder = Folder::new();
        let name = if cfg!(windows) { "agent.cmd" } else { "agent" };
        let env = vec![("PATH".to_string(), folder.0.to_string_lossy().into_owned())];
        assert!(!installed("agent", &env));
        std::fs::write(folder.0.join(name), "").unwrap();
        assert!(installed("agent", &env));
        assert!(installed(&folder.0.join(name).to_string_lossy(), &[]));
        assert!(!installed("agent", &[]));
    }

    struct Folder(PathBuf);
    impl Folder {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("awui-setup-{:x}", rand::random::<u64>()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    #[test]
    fn only_a_computer_new_to_awui_is_asked() {
        let folder = Folder::new();
        let (state, config) = (folder.0.join("state"), folder.0.join("config"));
        mark_first_run(&state, None);
        assert!(!pending(&state), "a server without a settings folder has nowhere to save the answers");
        mark_first_run(&state, Some(&config));
        assert!(pending(&state));
        save(&state, SetupStatus::Skipped).unwrap();
        mark_first_run(&state, Some(&config));
        assert!(!pending(&state), "once answered it is never asked again");

        let used = folder.0.join("used");
        std::fs::create_dir_all(&used).unwrap();
        std::fs::write(used.join("cookie-secret"), "x").unwrap();
        mark_first_run(&used, Some(&config));
        assert!(!pending(&used), "an earlier awui ran here");

        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(config.join("config.yml"), "theme: dark\n").unwrap();
        mark_first_run(&folder.0.join("other"), Some(&config));
        assert!(!pending(&folder.0.join("other")), "config.yml was written by hand");
    }

    #[test]
    fn a_sign_in_is_claimed_only_on_a_known_answer() {
        assert_eq!(signed_in("claude", false, r#"{"loggedIn": false, "authMethod": "none"}"#, ""), Some(false));
        assert_eq!(signed_in("claude", true, r#"{"loggedIn": true}"#, ""), Some(true));
        assert_eq!(signed_in("claude", false, "unknown command: auth", ""), None);
        assert_eq!(signed_in("codex", true, "Logged in using ChatGPT", ""), Some(true));
        assert_eq!(signed_in("codex", false, "", "Not logged in\n"), Some(false));
        assert_eq!(signed_in("codex", false, "", "error: unrecognized subcommand"), None);
        assert_eq!(signed_in("pi", true, "yes", ""), None);
    }

    #[test]
    fn the_sign_in_page_is_found_in_what_a_login_prints() {
        assert_eq!(sign_in_page("Opening browser to sign in…\nIf the browser didn't open, visit:\nhttps://claude.ai/oauth/authorize?x=1\nPaste code"), Some("https://claude.ai/oauth/authorize?x=1"));
        assert_eq!(sign_in_page("Starting local login server on http://localhost:1455."), None);
    }
}
