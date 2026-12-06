//! Where settings and running state live, and how a leading `~` expands. One
//! home for the OS differences, so every module asks the same place.
use std::path::{Path, PathBuf};

/// This account's home folder, when the platform names one.
pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn config_base(env: &dyn Fn(&str) -> Option<String>, home: &Path) -> PathBuf {
    if let Some(xdg) = env("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(xdg);
    }
    if cfg!(windows) {
        return env("APPDATA")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData").join("Roaming"));
    }
    home.join(".config")
}

fn state_base(env: &dyn Fn(&str) -> Option<String>, home: &Path) -> PathBuf {
    if let Some(xdg) = env("XDG_STATE_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(xdg);
    }
    if cfg!(windows) {
        return env("LOCALAPPDATA")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData").join("Local"));
    }
    home.join(".local").join("state")
}

/// Default awui settings folder: `$XDG_CONFIG_HOME/awui` (or `%APPDATA%\awui`).
pub fn default_config_dir(env: &dyn Fn(&str) -> Option<String>, home: &Path) -> PathBuf {
    config_base(env, home).join("awui")
}

/// Default awui state folder: `$XDG_STATE_HOME/awui` (or `%LOCALAPPDATA%\awui`).
pub fn default_state_dir(env: &dyn Fn(&str) -> Option<String>, home: &Path) -> PathBuf {
    state_base(env, home).join("awui")
}

/// Expand a leading `~` or `~/` against `home`. `~user` is left alone (not this account).
pub fn expand_home(p: &str, home: &Path) -> PathBuf {
    if p == "~" {
        return home.to_path_buf();
    }
    if let Some(rest) = p.strip_prefix("~/") {
        if rest.is_empty() {
            return home.to_path_buf();
        }
        return home.join(rest);
    }
    PathBuf::from(p)
}
