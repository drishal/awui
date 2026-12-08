//! Per-harness child environments: config.yml's variables sit over the server's
//! environment for one adapter. awui's per-chat render/orchestration credentials
//! are assigned after that, so a saved variable cannot replace a chat's tools.
use std::path::{Path, PathBuf};

/// Apply one adapter's own variables and return the whole environment for `Command`.
pub fn child_env(own: &[(String, String)]) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = std::env::vars().collect();
    // A saved AWUI_* token is never a real per-chat token.
    env.retain(|(name, _)| !matches!(name.as_str(), "AWUI_RENDER_TOKEN" | "AWUI_RENDER_URL" | "AWUI_ORCH_TOKEN" | "AWUI_ORCH_URL"));
    for (name, value) in own {
        if matches!(name.as_str(), "AWUI_RENDER_TOKEN" | "AWUI_RENDER_URL" | "AWUI_ORCH_TOKEN" | "AWUI_ORCH_URL") { continue; }
        if let Some(current) = env.iter_mut().find(|(existing, _)| existing == name) { current.1 = value.clone(); }
        else { env.push((name.clone(), value.clone())); }
    }
    env
}

/// When no explicit session directory was saved, Pi itself receives its per-project default.
pub fn session_dir(cwd: &Path, agent: Option<&str>) -> Option<PathBuf> {
    agent.map(|dir| {
        // `--<cwd with / and : replaced>--`, as pi's getDefaultSessionDirPath.
        let key = cwd.to_string_lossy().replace(['/', ':'], "-");
        let home = std::env::var("HOME").unwrap_or_default();
        let dir = if let Some(rest) = dir.strip_prefix("~/") { PathBuf::from(home).join(rest) } else { PathBuf::from(dir) };
        dir.join("sessions").join(format!("--{key}--"))
    })
}
