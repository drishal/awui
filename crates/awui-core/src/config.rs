//! The server's resolved configuration: environment variables (which win) over
//! `config.yml` (user_config.rs), the bind address, the state folder, and the
//! allowed hosts. The rules are `src/server/config.ts`'s, including its
//! messages: a bad PORT or HOST stops startup with exit code 78.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::platform::{default_config_dir, default_state_dir, expand_home};
use crate::user_config::{UserConfig, config_env_of};

pub const DEFAULT_PORT: u16 = 4783;

/// The harnesses a server starts with when AWUI_HARNESSES names none.
pub const DEFAULT_HARNESSES: [&str; 9] = [
    "pi", "omp", "hermes", "claude", "codex", "opencode", "grok", "dsh", "awui",
];

/// Bad settings (EX_CONFIG): retrying cannot help, so supervisors should not restart on it.
pub const EXIT_CONFIG: i32 = 78;

/// A settings problem the person has to fix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError(pub String);

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

/// The process environment as a map, so a test can hand the loader its own.
#[derive(Debug, Clone, Default)]
pub struct Env(BTreeMap<String, String>);

impl Env {
    pub fn from_process() -> Self {
        let mut map = BTreeMap::new();
        for (key, value) in crate::platform::environment() {
            map.insert(key, value);
        }
        Self(map)
    }

    pub fn from_pairs(pairs: &[(&str, &str)]) -> Self {
        Self(
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        )
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }

    /// A variable that is present and not empty, which is how the server reads one.
    pub fn non_empty(&self, key: &str) -> Option<&str> {
        self.get(key).filter(|v| !v.is_empty())
    }

    pub fn set(&mut self, key: &str, value: impl Into<String>) {
        self.0.insert(key.to_string(), value.into());
    }

    pub fn contains(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }

    /// Every variable as (name, value), sorted by name.
    pub fn pairs(&self) -> Vec<(String, String)> {
        self.0.iter().map(|(key, value)| (key.clone(), value.clone())).collect()
    }
}

/// Bind address: this machine only, or the LAN with a sign-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindHost {
    Loopback,
    Lan,
}

impl BindHost {
    pub fn as_str(self) -> &'static str {
        match self {
            BindHost::Loopback => "127.0.0.1",
            BindHost::Lan => "0.0.0.0",
        }
    }

    pub fn is_lan(self) -> bool {
        self == BindHost::Lan
    }
}

/// Password-mode login from AUTH_USERNAME/AUTH_PASSWORD (it takes precedence over the credentials file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Login {
    pub username: String,
    pub password: String,
}

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub port: u16,
    pub host: BindHost,
    /// Password-mode credentials (scrypt hash written by `npm run set-password`).
    pub credentials_file: PathBuf,
    pub login: Option<Login>,
    pub workspace_roots: Vec<PathBuf>,
    pub allowed_hosts: Vec<String>,
    pub allowed_tailscale_users: Vec<String>,
    /// The harnesses this server was built for (AWUI_HARNESSES, else the built-ins).
    pub harnesses: Vec<String>,
    /// Each built-in's launch after its `*_BIN` override and `~/` expansion.
    pub launch: Vec<(String, crate::user_config::LaunchSetting)>,
    /// The ACP agents `config.yml` defines, resolved (`~/` expanded, `name` fallen back to the id):
    /// each one is a harness this server starts itself.
    pub acp_agents: Vec<crate::user_config::AcpAgentDef>,
    /// Built-ins started again under their own ids and launches.
    pub instances: Vec<crate::user_config::HarnessInstance>,
    /// ~/.config/awui (config.yml, theme.yml), or None when ignored.
    pub config_dir: Option<PathBuf>,
    pub theme_file: PathBuf,
    pub theme_file_explicit: bool,
    pub state_dir: PathBuf,
    pub orchestration: awui_orchestrate::limits::OrchestrationLimits,
    pub roles: Vec<awui_orchestrate::roles::DelegationRole>,
    pub fallbacks: crate::user_config::FallbackSettings,
    /// config.yml's `hibernate_after_minutes` resolved: absent 10; 0 disables child parking.
    pub hibernate_after_minutes: i64,
    /// Whether `hibernate_after_minutes` was explicitly present in config.yml (drives early removal).
    pub hibernate_after_minutes_explicit: bool,
    /// config.yml's `max_live_chats` resolved: absent 4; positive explicit minutes with cap absent yields 0.
    pub max_live_chats: i64,
    pub home: PathBuf,
}

/// A username `npm run set-password` accepts.
pub fn valid_username(name: &str) -> bool {
    let bytes = name.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'@' | b'-'))
}

/// A hostname or `host:port` as the one authority parser accepts: no whitespace, `/`,
/// `@`, `?`, `#`, or `\`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Authority {
    pub hostname: String,
    pub port: String,
    pub authority: String,
}

/// Parse `host[:port]` the way the TypeScript server's URL-based parser does: trimmed,
/// lower cased, a default port dropped, a bracketed IPv6 host kept in brackets.
pub fn parse_authority(value: Option<&str>) -> Option<Authority> {
    let trimmed = value.map(str::trim)?;
    if trimmed.is_empty()
        || trimmed
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '@' | '?' | '#' | '\\' | '/'))
    {
        return None;
    }
    let lowered = trimmed.to_ascii_lowercase();
    let (raw_host, raw_port) = if let Some(rest) = lowered.strip_prefix('[') {
        let end = rest.find(']')?;
        let host = &rest[..end];
        if host.is_empty() || host.contains(['[', ']']) {
            return None;
        }
        let after = &rest[end + 1..];
        let port = if after.is_empty() {
            ""
        } else {
            after.strip_prefix(':')?
        };
        (format!("[{host}]"), port.to_string())
    } else {
        if lowered.contains('[') || lowered.contains(']') {
            return None;
        }
        match lowered.rfind(':') {
            Some(at) if !lowered[..at].contains(':') => {
                (lowered[..at].to_string(), lowered[at + 1..].to_string())
            }
            Some(_) => return None, // more than one colon: only a bracketed IPv6 host may hold one
            None => (lowered.clone(), String::new()),
        }
    };
    if raw_host.is_empty() {
        return None;
    }
    // The URL parser's host grammar: letters, digits, dots, dashes, underscores, and a bracketed IPv6 literal.
    let host_ok = raw_host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .map_or_else(
            || {
                raw_host
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
            },
            |inner| {
                !inner.is_empty()
                    && inner
                        .chars()
                        .all(|c| c.is_ascii_hexdigit() || matches!(c, ':' | '.' | '%'))
            },
        );
    if !host_ok {
        return None;
    }
    let port = if raw_port.is_empty() {
        String::new()
    } else {
        let number: u32 = raw_port.parse().ok()?;
        if number > 65535 {
            return None;
        }
        // The URL parser drops the scheme's default port from the authority.
        if number == 80 {
            String::new()
        } else {
            number.to_string()
        }
    };
    let authority = if port.is_empty() {
        raw_host.clone()
    } else {
        format!("{raw_host}:{port}")
    };
    Some(Authority {
        hostname: raw_host,
        port,
        authority,
    })
}

/// Normalize an ALLOWED_HOSTS entry to a lowercase `host` or `host:port` authority.
pub fn normalize_authority(entry: &str) -> Result<String, ConfigError> {
    parse_authority(Some(entry))
        .map(|a| a.authority)
        .ok_or_else(|| ConfigError(format!("Invalid ALLOWED_HOSTS entry: {entry}")))
}

/// The settings folder, or None when AWUI_CONFIG_DIR is set to "".
pub fn config_dir(env: &Env) -> Option<PathBuf> {
    if let Some(explicit) = env.get("AWUI_CONFIG_DIR") {
        return if explicit.is_empty() {
            None
        } else {
            Some(resolve(explicit, &home_dir(env)))
        };
    }
    Some(default_config_dir(
        &|k| env.get(k).map(str::to_string),
        &home_dir(env),
    ))
}

fn home_dir(env: &Env) -> PathBuf {
    env.get("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// A path the way a setting's folder is read: `~` expanded, then made absolute. Shared
/// with the settings dialog, whose saved roots must compare equal to the bound ones.
pub(crate) fn resolve(p: &str, home: &Path) -> PathBuf {
    let expanded = expand_home(p, home);
    if expanded.is_absolute() {
        expanded
    } else {
        std::path::absolute(&expanded).unwrap_or(expanded)
    }
}

fn list(value: Option<&str>, sep: char) -> Vec<String> {
    value
        .unwrap_or("")
        .split(sep)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn parse_port(raw: &str) -> Result<u16, ConfigError> {
    let number: i64 = raw
        .trim()
        .parse()
        .map_err(|_| ConfigError("PORT must be an integer".to_string()))?;
    // Zero is the embedding API's OS-assigned port; every public port keeps the schema's range.
    if number != 0 && !(1024..=65535).contains(&number) {
        return Err(ConfigError(
            "PORT must be 0 (OS-assigned) or between 1024 and 65535".to_string(),
        ));
    }
    Ok(number as u16)
}

/// The settings folder's name under $XDG_STATE_HOME; it was agent-web-ui before the rename to awui.
pub const STATE_DIR_NAME: &str = "awui";
const OLD_STATE_DIR_NAME: &str = "agent-web-ui";
const OLD_CONFIG_DIR_NAME: &str = "agentwebui";

/// Move the state folder from its old name the first time this version starts, so the
/// sign-in, cookie secret, checkpoints, pins, and push keys carry over.
pub fn migrate_state_dir(state_dir: &Path) -> bool {
    if state_dir.file_name().and_then(|n| n.to_str()) != Some(STATE_DIR_NAME) || state_dir.exists()
    {
        return false;
    }
    let Some(parent) = state_dir.parent() else {
        return false;
    };
    let old = parent.join(OLD_STATE_DIR_NAME);
    if !old.exists() {
        return false;
    }
    std::fs::rename(&old, state_dir).is_ok()
}

/// Move the settings folder from its old name (agentwebui); an explicit AWUI_CONFIG_DIR is authoritative.
pub fn migrate_config_dir(env: &Env) -> bool {
    if env.contains("AWUI_CONFIG_DIR") {
        return false;
    }
    let dir = default_config_dir(&|k| env.get(k).map(str::to_string), &home_dir(env));
    let Some(parent) = dir.parent() else {
        return false;
    };
    let old = parent.join(OLD_CONFIG_DIR_NAME);
    if !old.exists() || dir.exists() {
        return false;
    }
    std::fs::rename(&old, &dir).is_ok()
}

/// The whole configuration: real environment variables win over `config.yml`.
pub fn load_config(env: &Env, file: Option<&UserConfig>) -> Result<ServerConfig, ConfigError> {
    let home = home_dir(env);
    // config.yml's values as the environment variables the loader reads, then the real environment over them.
    let mut merged = Env::default();
    if let Some(config) = file {
        for (key, value) in config_env_of(config) {
            merged.set(&key, value);
        }
    }
    for (key, value) in &env.0 {
        merged.set(key, value.clone());
    }

    let port = match merged.non_empty("PORT") {
        Some(raw) => parse_port(raw)?,
        None => DEFAULT_PORT,
    };
    let host = match merged.non_empty("HOST") {
        None => BindHost::Loopback,
        Some("127.0.0.1") => BindHost::Loopback,
        Some("0.0.0.0") => BindHost::Lan,
        Some(_) => {
            return Err(ConfigError(
                "host (HOST) must be 127.0.0.1 (default) or 0.0.0.0 (LAN, username/password sign-in)".to_string(),
            ));
        }
    };
    let state_dir = match merged.non_empty("AWUI_STATE_DIR") {
        Some(dir) => resolve(dir, &home),
        None => default_state_dir(&|k| merged.get(k).map(str::to_string), &home),
    };
    let login = match merged.non_empty("AUTH_PASSWORD") {
        Some(password) => {
            let username = merged.get("AUTH_USERNAME").unwrap_or("").trim().to_string();
            if !valid_username(&username) {
                return Err(ConfigError(
                    "auth.password (AUTH_PASSWORD) needs auth.username (AUTH_USERNAME): 1-64 letters, digits, or . _ @ -".to_string(),
                ));
            }
            Some(Login {
                username,
                password: password.to_string(),
            })
        }
        None => None,
    };
    // WORKSPACE_ROOTS is a path list: `:` between folders on POSIX, `;` on Windows.
    let roots: Vec<PathBuf> = list(
        merged.non_empty("WORKSPACE_ROOTS"),
        if cfg!(windows) { ';' } else { ':' },
    )
    .iter()
    .map(|root| resolve(root, &home))
    .collect();
    let config_dir = config_dir(&merged);
    let explicit_theme = merged
        .non_empty("THEME_FILE")
        .map(|file| resolve(file, &home));
    let theme_file = explicit_theme.clone().unwrap_or_else(|| {
        config_dir
            .clone()
            .unwrap_or_else(|| default_config_dir(&|k| merged.get(k).map(str::to_string), &home))
            .join(crate::user_config::THEME_FILE)
    });
    Ok(ServerConfig {
        port,
        host,
        credentials_file: match merged.non_empty("AUTH_CREDENTIALS_FILE") {
            Some(file) => resolve(file, &home),
            None => state_dir.join("credentials.json"),
        },
        login,
        workspace_roots: if roots.is_empty() {
            vec![home.clone()]
        } else {
            roots
        },
        allowed_hosts: list(merged.non_empty("ALLOWED_HOSTS"), ',')
            .iter()
            .map(|entry| normalize_authority(entry))
            .collect::<Result<_, _>>()?,
        allowed_tailscale_users: list(merged.non_empty("ALLOWED_TAILSCALE_USERS"), ',')
            .into_iter()
            .map(|u| u.to_lowercase())
            .collect(),
        launch: crate::user_config::all_launch_settings(file, env, &home),
        acp_agents: crate::user_config::acp_agents_resolved(file, &home),
        instances: file.map(|config| config.instances.clone()).unwrap_or_default(),
        fallbacks: file.map(|config| config.fallbacks.clone()).unwrap_or_default(),
        hibernate_after_minutes: file.and_then(|config| config.hibernate_after_minutes).unwrap_or(10),
        hibernate_after_minutes_explicit: file.and_then(|config| config.hibernate_after_minutes).is_some(),
        max_live_chats: match file {
            None => 4,
            Some(config) => match config.max_live_chats {
                Some(cap) => cap,
                None if config.hibernate_after_minutes.is_some_and(|minutes| minutes > 0) => 0,
                None => 4,
            },
        },
        harnesses: {
            let named = list(merged.non_empty("AWUI_HARNESSES"), ',');
            let chosen: Vec<String> = if named.is_empty() {
                // config.yml's own ACP agents are harnesses too; they join the built-ins.
                DEFAULT_HARNESSES.iter().map(|id| id.to_string())
                    .chain(file.map(|config| config.acp_agents.iter().map(|agent| agent.id.clone())).into_iter().flatten())
                    .collect()
            } else {
                named
            };
            let instances = file.map(|config| &config.instances).into_iter().flatten();
            chosen.iter().flat_map(|id| std::iter::once(id.clone()).chain(instances.clone().filter(|entry| entry.of == *id && !chosen.contains(&entry.id)).map(|entry| entry.id.clone()))).collect()
        },
        theme_file_explicit: explicit_theme.is_some(),
        theme_file,
        config_dir,
        state_dir,
        orchestration: crate::user_config::orchestration_limits(file),
        roles: file.map(|config| config.orchestration.as_ref().map(|orchestration| orchestration.delegation_roles()).unwrap_or_default()).unwrap_or_default(),
        home,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hibernate_minutes_and_cap_precedence_mirror_the_reference() {
        let parse = |yaml: &str| crate::user_config::check_user_config(&serde_norway::from_str::<serde_norway::Value>(yaml).unwrap(), std::path::Path::new("/tmp/config.yml")).unwrap();
        let load = |user: Option<&crate::user_config::UserConfig>| load_config(&Env::default(), user).unwrap();
        let absent = load(None);
        assert_eq!((absent.hibernate_after_minutes, absent.max_live_chats, absent.hibernate_after_minutes_explicit), (10, 4, false));
        let zero = parse("hibernate_after_minutes: 0\n");
        let zero = load(Some(&zero));
        assert_eq!((zero.hibernate_after_minutes, zero.max_live_chats, zero.hibernate_after_minutes_explicit), (0, 4, true));
        let positive = parse("hibernate_after_minutes: 120\n");
        let positive = load(Some(&positive));
        assert_eq!((positive.hibernate_after_minutes, positive.max_live_chats, positive.hibernate_after_minutes_explicit), (120, 0, true));
        let explicit = parse("hibernate_after_minutes: 120\nmax_live_chats: 7\n");
        let explicit = load(Some(&explicit));
        assert_eq!((explicit.hibernate_after_minutes, explicit.max_live_chats), (120, 7));
        let cap = parse("max_live_chats: 0\n");
        assert_eq!((load(Some(&cap)).hibernate_after_minutes, load(Some(&cap)).max_live_chats), (10, 0));
    }

    #[test]
    fn authorities_match_the_url_parser() {
        assert_eq!(
            parse_authority(Some("localhost:5173")).unwrap().authority,
            "localhost:5173"
        );
        assert_eq!(
            parse_authority(Some("[::1]:4783")).unwrap().authority,
            "[::1]:4783"
        );
        assert_eq!(
            parse_authority(Some("a.ts.net")).unwrap().authority,
            "a.ts.net"
        );
        assert_eq!(
            parse_authority(Some("b.example:8443")).unwrap().authority,
            "b.example:8443"
        );
        assert_eq!(
            parse_authority(Some("example.com:80")).unwrap().authority,
            "example.com"
        );
        assert_eq!(
            parse_authority(Some("127.0.0.1.evil.example"))
                .unwrap()
                .authority,
            "127.0.0.1.evil.example"
        );
        assert!(parse_authority(Some("user@127.0.0.1")).is_none());
        assert!(parse_authority(Some("a b")).is_none());
        assert!(parse_authority(Some("h:99999")).is_none());
        assert!(parse_authority(Some("a:b:c")).is_none());
        assert!(parse_authority(None).is_none());
        assert!(parse_authority(Some("")).is_none());
    }

    #[test]
    fn ports_are_checked_like_the_schema() {
        assert_eq!(parse_port("4783").unwrap(), 4783);
        assert_eq!(parse_port("0").unwrap(), 0);
        assert_eq!(parse_port("x").unwrap_err().0, "PORT must be an integer");
        assert_eq!(parse_port("1.5").unwrap_err().0, "PORT must be an integer");
        assert_eq!(parse_port("70000").unwrap_err().0, "PORT must be 0 (OS-assigned) or between 1024 and 65535");
        assert_eq!(parse_port("80").unwrap_err().0, "PORT must be 0 (OS-assigned) or between 1024 and 65535");
    }

    #[test]
    fn a_lan_bind_needs_the_right_spelling() {
        let env = Env::from_pairs(&[("HOST", "192.168.1.1")]);
        assert!(load_config(&env, None).is_err());
        let env = Env::from_pairs(&[("HOST", "0.0.0.0")]);
        assert_eq!(load_config(&env, None).unwrap().host, BindHost::Lan);
    }
}
