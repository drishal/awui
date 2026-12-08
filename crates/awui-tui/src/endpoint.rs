//! CLI argument and server discovery decisions, separate from the process's environment.
//! The read-only `server.json` lookup follows `cli-run.ts`; no server is started here.
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq, Eq)]
pub struct Options {
    pub url: Option<String>,
}

pub fn args<I>(arguments: I) -> Result<Options, String>
where
    I: IntoIterator<Item = String>,
{
    let mut arguments = arguments.into_iter();
    let mut options = Options { url: None };
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--url" => {
                let url = arguments.next().ok_or("--url needs an http:// or https:// address")?;
                options.url = Some(url);
            }
            "--help" | "-h" => return Err("usage: awui-tui [--url http://127.0.0.1:4783]".into()),
            _ if argument.starts_with("--url=") => options.url = Some(argument.trim_start_matches("--url=").to_string()),
            _ => return Err(format!("unknown argument: {argument}\nusage: awui-tui [--url http://127.0.0.1:4783]")),
        }
    }
    Ok(options)
}

pub fn state_dir(get: &dyn Fn(&str) -> Option<String>, home: &Path) -> PathBuf {
    let base = get("XDG_STATE_HOME").filter(|value| !value.is_empty()).map_or_else(|| {
        if cfg!(windows) {
            get("LOCALAPPDATA").filter(|value| !value.is_empty()).map_or_else(|| home.join("AppData/Local"), PathBuf::from)
        } else {
            home.join(".local/state")
        }
    }, PathBuf::from);
    base.join("awui")
}

pub fn server_in_file(text: &str) -> Option<String> {
    let value: Value = serde_json::from_str(text).ok()?;
    let port = value.get("port")?.as_u64().filter(|port| (1..=65535).contains(port))?;
    Some(format!("http://127.0.0.1:{port}"))
}

/// None when the file is stale or malformed, so the ordinary default can still be tried.
pub fn recorded_server(directory: &Path) -> Option<String> {
    std::fs::read_to_string(directory.join("server.json")).ok().and_then(|text| server_in_file(&text))
}

/// The addresses to try, in order. An address the person named (`--url`, then `$AWUI_URL`) is the only one tried: falling
/// through to the recorded or default server would silently drive a different server (and its live chats) than the one asked for.
pub fn candidates(options: &Options, environment_url: Option<&str>, state: &Path) -> Vec<String> {
    let named = options.url.clone().or_else(|| environment_url.map(|url| url.trim().trim_end_matches('/').to_string()).filter(|url| !url.is_empty()));
    if let Some(url) = named {
        return vec![url];
    }
    let mut urls = Vec::new();
    for candidate in [recorded_server(state), Some("http://127.0.0.1:4783".to_string())] {
        if let Some(url) = candidate.filter(|url| !urls.contains(url)) { urls.push(url); }
    }
    urls
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_discovery_precedes_the_default_and_rejects_bad_files() {
        let options = args(vec!["--url".into(), "http://localhost:4931".into()]).unwrap();
        assert_eq!(candidates(&options, Some("http://other/"), Path::new("/missing")), vec!["http://localhost:4931".to_string()]);
        let none = Options { url: None };
        assert_eq!(candidates(&none, Some("http://other/"), Path::new("/missing")), vec!["http://other".to_string()]);
        assert_eq!(candidates(&none, None, Path::new("/missing")), vec!["http://127.0.0.1:4783".to_string()]);
        assert_eq!(server_in_file(r#"{"port":4931,"host":"127.0.0.1","pid":12}"#).as_deref(), Some("http://127.0.0.1:4931"));
        assert_eq!(server_in_file(r#"{"port":0}"#), None);
        assert_eq!(server_in_file("broken"), None);
        assert_eq!(args(vec!["--url".into()]).unwrap_err(), "--url needs an http:// or https:// address");
    }
}
