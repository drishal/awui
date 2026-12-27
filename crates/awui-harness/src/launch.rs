//! Per-harness child environments: config.yml's variables sit over the server's
//! environment for one adapter. awui's per-chat render/orchestration credentials
//! are assigned after that, so a saved variable cannot replace a chat's tools.
use std::path::{Path, PathBuf};

/// Apply one adapter's own variables and return the whole environment for `Command`.
pub fn child_env(own: &[(String, String)]) -> Vec<(String, String)> {
    // inherited Pi variables belong to the user's own account, not an isolated omp/Awui child;
    // those adapters explicitly map only the variables they permit. Keychain-related variables are
    // deliberately left alone, as the harness's own login model remains its source of truth.
    let mut env: Vec<(String, String)> = awui_core::platform::environment().filter(|(name, _)| !name.starts_with("AWUI_") && !name.starts_with("PI_CODING_AGENT_")).collect();
    // A saved AWUI_* token is never a real per-chat token.
    for (name, value) in own {
        if matches!(name.as_str(), "AWUI_RENDER_TOKEN" | "AWUI_RENDER_URL" | "AWUI_RENDER_TOOLS_FILE" | "AWUI_ORCH_TOKEN" | "AWUI_ORCH_URL" | "AWUI_ORCH_TOOLS_FILE") { continue; }
        if let Some(current) = env.iter_mut().find(|(existing, _)| existing == name) { current.1 = value.clone(); }
        else { env.push((name.clone(), value.clone())); }
    }
    env
}

/// When no explicit session directory was saved, Pi itself receives its per-project default.
pub fn session_dir(cwd: &Path, agent: Option<&str>) -> Option<PathBuf> {
    // The native folder name strips one leading path separator, not the Windows drive marker.
    let raw = cwd.to_string_lossy();
    let key = crate::pi_sessions::sessions_dir_name(raw.strip_prefix(['/', '\\']).unwrap_or(&raw));
    let Some(dir) = agent else { return Some(PathBuf::from(key)) };
    let home = std::env::var("HOME").unwrap_or_default();
    let dir = if let Some(rest) = dir.strip_prefix("~/") { PathBuf::from(home).join(rest) } else { PathBuf::from(dir) };
    Some(dir.join("sessions").join(key))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn child_env_never_takes_a_saved_per_chat_tool_variable() {
        let own: Vec<(String, String)> = ["AWUI_RENDER_TOKEN", "AWUI_RENDER_URL", "AWUI_RENDER_TOOLS_FILE", "AWUI_ORCH_TOKEN", "AWUI_ORCH_URL", "AWUI_ORCH_TOOLS_FILE"]
            .into_iter()
            .map(|name| (name.to_string(), "/saved/other".to_string()))
            .chain(std::iter::once(("KEEP_ME".to_string(), "yes".to_string())))
            .collect();
        let env = child_env(&own);
        assert!(env.iter().all(|(name, _)| !name.starts_with("AWUI_")));
        assert!(env.iter().any(|(name, value)| name == "KEEP_ME" && value == "yes"));
    }
}
