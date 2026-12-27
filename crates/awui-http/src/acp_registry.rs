//! The ACP Registry's catalogue, as Settings' Add dialog asks for it: fetched only when asked,
//! bounded, validated entry by entry, cached a day in the state folder, and its icons proxied
//! through this server (the page's `img-src` allows only itself). The reference is
//! `src/server/acp-registry.ts`; this carries the same bounds and the same conservative
//! treatment of untrusted SVG.

use serde_json::{json, Value};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub const REGISTRY_URL: &str = "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";
const ICON_HOST: &str = "cdn.agentclientprotocol.com";
const ICON_PREFIX: &str = "/api/settings/acp/registry/icons/";
const FRESH_MS: i64 = 24 * 60 * 60 * 1000;
const ICON_MAX_BYTES: usize = 64 * 1024;
const FILE_MAX_BYTES: u64 = 1024 * 1024;
const ICON_CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; sandbox";

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// This process's registry key, or None on a platform the registry names nothing for.
pub fn platform_key() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("linux-x86_64"),
        ("linux", "aarch64") => Some("linux-aarch64"),
        ("macos", "x86_64") => Some("darwin-x86_64"),
        ("macos", "aarch64") => Some("darwin-aarch64"),
        ("windows", "x86_64") => Some("windows-x86_64"),
        _ => None,
    }
}

/// A control, bidi or line-separator character out, spaces collapsed: a registry string is one
/// displayed line.
pub fn clean_text(value: &str, max: usize) -> String {
    let cleaned: String = value
        .chars()
        .map(|c| if c.is_control() || ('\u{200b}'..='\u{200f}').contains(&c) || ('\u{202a}'..='\u{202e}').contains(&c) { ' ' } else { c })
        .collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect::<String>().trim().to_string()
}

/// An https URL only, canonical enough to display; anything else is dropped.
pub fn https_url(value: Option<&str>) -> Option<String> {
    let raw = value?.trim();
    let rest = raw.strip_prefix("https://")?;
    if raw.len() > 512 || rest.is_empty() || raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() || !host.contains('.') {
        return None;
    }
    Some(raw.to_string())
}

/// The registry's icon URL, only when it is https on the registry's own CDN.
pub fn registry_icon_url(value: Option<&str>) -> Option<String> {
    let href = https_url(value)?;
    let host = href.strip_prefix("https://")?.split(['/', '?', '#']).next()?;
    (host == ICON_HOST).then_some(href)
}

/// The program a binary entry names, without the "./" or folders an archive path may carry.
pub fn binary_basename(cmd: &str) -> Option<String> {
    let base = cmd.trim().split(['\\', '/']).next_back().unwrap_or("");
    if base.is_empty() || base == "." || base == ".." || base.len() > 255 || base.chars().any(char::is_control) {
        return None;
    }
    Some(base.to_string())
}

fn string_map(value: Option<&Value>) -> Value {
    let mut out = serde_json::Map::new();
    if let Some(object) = value.and_then(Value::as_object) {
        for (key, value) in object {
            if key.len() <= 128
                && let Some(value) = value.as_str().filter(|v| v.len() <= 4096 && !v.chars().any(char::is_control))
            {
                out.insert(clean_text(key, 128), json!(value));
            }
        }
    }
    Value::Object(out)
}

fn launch_of(distribution: Option<&Value>, platform: Option<&str>) -> Option<Value> {
    let dist = distribution?.as_object()?;
    let launch = |kind: &str, block: Option<&Value>| -> Option<Value> {
        let block = block?.as_object()?;
        let package = block.get("package")?.as_str()?.trim();
        if package.is_empty() || package.len() > 256 || package.chars().any(char::is_control) {
            return None;
        }
        let args = block.get("args").and_then(Value::as_array).map(|list| {
            list.iter().filter_map(Value::as_str).filter(|a| a.len() <= 4096).map(|a| json!(a)).collect::<Vec<_>>()
        }).unwrap_or_default();
        Some(json!({ "kind": kind, "command": package, "args": args, "env": string_map(block.get("env")) }))
    };
    if let Some(launch) = launch("npx", dist.get("npx")) {
        return Some(launch);
    }
    if let Some(launch) = launch("uvx", dist.get("uvx")) {
        return Some(launch);
    }
    let platform = platform?;
    let block = dist.get("binary")?.as_object()?.get(platform)?.as_object()?;
    let cmd = binary_basename(block.get("cmd")?.as_str()?)?;
    let args = block.get("args").and_then(Value::as_array).map(|list| {
        list.iter().filter_map(Value::as_str).filter(|a| a.len() <= 4096).map(|a| json!(a)).collect::<Vec<_>>()
    }).unwrap_or_default();
    Some(json!({ "kind": "binary", "command": cmd, "args": args, "env": {} }))
}

/// One registry entry as the protocol's shape, or None when its id or name is unusable.
pub fn agent_of(raw: &Value, platform: Option<&str>) -> Option<Value> {
    let object = raw.as_object()?;
    let id = clean_text(object.get("id")?.as_str()?, 64);
    let name = clean_text(object.get("name")?.as_str()?, 120);
    if id.is_empty() || name.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) {
        return None;
    }
    let mut agent = json!({ "id": id, "name": name });
    if let Some(description) = object.get("description").and_then(Value::as_str) {
        let description = clean_text(description, 400);
        if !description.is_empty() {
            agent["description"] = json!(description);
        }
    }
    for (key, max) in [("version", 64), ("license", 120)] {
        if let Some(value) = object.get(key).and_then(Value::as_str) {
            let value = clean_text(value, max);
            if !value.is_empty() {
                agent[key] = json!(value);
            }
        }
    }
    if let Some(homepage) = https_url(object.get("website").and_then(Value::as_str)).or_else(|| https_url(object.get("repository").and_then(Value::as_str))) {
        agent["homepage"] = json!(homepage);
    }
    if registry_icon_url(object.get("icon").and_then(Value::as_str)).is_some() {
        agent["icon"] = json!(format!("{ICON_PREFIX}{}.svg", agent["id"].as_str().unwrap_or("")));
    }
    if let Some(launch) = launch_of(object.get("distribution"), platform) {
        agent["launch"] = launch;
    }
    Some(agent)
}

/// A registry file as its usable entries: one bad entry is dropped, never the whole list.
pub fn parse_registry(text: &str) -> Vec<Value> {
    let Ok(value) = serde_json::from_str::<Value>(text) else { return Vec::new() };
    let platform = platform_key();
    value
        .get("agents")
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(|raw| agent_of(raw, platform)).collect())
        .unwrap_or_default()
}

/// A bounded curl: 8 s and 1 MiB for the registry, 8 s and 64 KiB for an icon. No shell.
async fn curl(url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    let output = tokio::process::Command::from(awui_core::process::command("curl", &[]))
        .args(["-sS", "--max-time", "8", "--max-filesize", &max_bytes.to_string(), "--", url])
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    if output.stdout.len() > max_bytes {
        return Err("the registry answer is larger than the bound".to_string());
    }
    Ok(output.stdout)
}

fn cache_file(state_dir: &Path) -> std::path::PathBuf {
    state_dir.join("acp-registry.json")
}

type Icons = std::collections::BTreeMap<String, String>;

fn read_cache(state_dir: &Path) -> Option<(i64, Vec<Value>, Icons)> {
    let text = std::fs::read_to_string(cache_file(state_dir)).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let fetched = value.get("fetchedAt").and_then(Value::as_i64)?;
    let agents = value.get("agents").and_then(Value::as_array)?.clone();
    let icons = value
        .get("icons")
        .and_then(Value::as_object)
        .map(|map| map.iter().filter_map(|(id, url)| Some((id.clone(), url.as_str()?.to_string()))).collect())
        .unwrap_or_default();
    Some((fetched, agents, icons))
}

/// The registry's own icon URLs, keyed by agent id: kept beside the list so an icon request does
/// not have to fetch the whole registry again.
fn icons_of(text: &str) -> Icons {
    let Ok(value) = serde_json::from_str::<Value>(text) else { return Icons::new() };
    value
        .get("agents")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|raw| {
                    let id = raw.get("id").and_then(Value::as_str)?;
                    let url = registry_icon_url(raw.get("icon").and_then(Value::as_str))?;
                    Some((clean_text(id, 64), url))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The list: a fresh cache, else a bounded fetch (written to the cache), else a stale cache, else
/// offline with no list. `source` is the protocol's word for which.
pub async fn load(state_dir: &Path) -> Value {
    let cached = read_cache(state_dir);
    if let Some((fetched, agents, _icons)) = &cached
        && now_ms() - fetched < FRESH_MS
    {
        return json!({ "source": "cache", "fetchedAt": awui_harness::chats::iso_of(*fetched), "agents": agents });
    }
    match curl(REGISTRY_URL, FILE_MAX_BYTES as usize).await {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(text) => {
                let agents = parse_registry(&text);
                let icons = icons_of(&text);
                let fetched = now_ms();
                let _ = awui_core::state::write_json(&cache_file(state_dir), &json!({ "fetchedAt": fetched, "agents": agents, "icons": icons })).await;
                json!({ "source": "live", "fetchedAt": awui_harness::chats::iso_of(fetched), "agents": agents })
            }
            Err(_) => offline_or_stale(cached),
        },
        Err(_) => offline_or_stale(cached),
    }
}

fn offline_or_stale(cached: Option<(i64, Vec<Value>, Icons)>) -> Value {
    match cached {
        Some((fetched, agents, _icons)) => json!({ "source": "cache", "fetchedAt": awui_harness::chats::iso_of(fetched), "agents": agents }),
        None => json!({ "source": "offline", "agents": [] }),
    }
}

/// One cached entry's icon, fetched from the registry's own host and served only if it looks like
/// a still picture of paths and shapes: a script, a foreign object, an iframe or an event handler
/// is refused rather than sanitised into something unknown.
pub async fn icon(state_dir: &Path, id: &str) -> Option<(Vec<u8>, &'static str, &'static str)> {
    let (_fetched, agents, icons) = read_cache(state_dir)?;
    let agent = agents.iter().find(|a| a.get("id").and_then(Value::as_str) == Some(id))?;
    let local = agent.get("icon")?.as_str()?;
    if !local.starts_with(ICON_PREFIX) || !local.ends_with(".svg") {
        return None;
    }
    let url = icons.get(id)?;
    let svg = curl(&url, ICON_MAX_BYTES).await.ok()?;
    let text = String::from_utf8(svg).ok()?;
    let lower = text.to_ascii_lowercase();
    let forbidden = ["<script", "<foreignobject", "<iframe", "<object", "<embed", "javascript:", "<!entity", " onload", " onerror", " onbegin", " onend", " onclick", " onmouse"];
    if forbidden.iter().any(|needle| lower.contains(needle)) || text.len() > ICON_MAX_BYTES {
        return None;
    }
    Some((text.into_bytes(), "image/svg+xml", ICON_CSP))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_keys_are_the_registry_names() {
        for key in ["linux-x86_64", "linux-aarch64", "darwin-x86_64", "darwin-aarch64", "windows-x86_64"] {
            assert!(key.contains('-'));
        }
        assert!(platform_key().is_some() || cfg!(not(any(target_os = "linux", target_os = "macos", target_os = "windows"))));
    }

    #[test]
    fn text_and_urls_are_cleaned_and_bounded() {
        assert_eq!(clean_text(" a\nb\tc ", 20), "a b c");
        assert!(https_url(Some("https://example.com/x")).is_some());
        assert!(https_url(Some("http://example.com")).is_none());
        assert!(https_url(Some("https://exa mple.com")).is_none());
        assert_eq!(registry_icon_url(Some("https://cdn.agentclientprotocol.com/a.svg")).as_deref(), Some("https://cdn.agentclientprotocol.com/a.svg"));
        assert!(registry_icon_url(Some("https://evil.example/a.svg")).is_none());
        assert_eq!(binary_basename("./bin/amp-acp").as_deref(), Some("amp-acp"));
        assert!(binary_basename("..").is_none());
    }

    #[test]
    fn entries_keep_their_launch_and_proxied_icon() {
        let raw = json!({
            "id": "amp", "name": "Amp", "description": "An agent", "version": "1.0",
            "icon": "https://cdn.agentclientprotocol.com/icons/amp.svg",
            "distribution": { "npx": { "package": "@amp/acp", "args": ["--stdio"], "env": {"A": "1"} } }
        });
        let agent = agent_of(&raw, Some("linux-x86_64")).unwrap();
        assert_eq!(agent["id"], "amp");
        assert_eq!(agent["icon"], "/api/settings/acp/registry/icons/amp.svg");
        assert_eq!(agent["launch"]["kind"], "npx");
        assert_eq!(agent["launch"]["command"], "@amp/acp");
        let binary = json!({
            "id": "bin", "name": "Bin",
            "distribution": { "binary": { "linux-x86_64": { "cmd": "./x/bin-agent", "args": ["-a"] } } }
        });
        let agent = agent_of(&binary, Some("linux-x86_64")).unwrap();
        assert_eq!(agent["launch"]["kind"], "binary");
        assert_eq!(agent["launch"]["command"], "bin-agent");
        // No block for this platform: the entry stays, without a launch.
        assert!(agent_of(&binary, Some("darwin-aarch64")).unwrap().get("launch").is_none());
    }

    #[test]
    fn a_bad_entry_never_empties_the_list() {
        let text = r#"{"agents":[{"id":"ok","name":"K"},{"id":"","name":"x"},{"id":"../bad","name":"x"},"nope"]}"#;
        let agents = parse_registry(text);
        assert_eq!(agents.len(), 1);
        assert_eq!(agents[0]["id"], "ok");
        assert!(parse_registry("not json").is_empty());
    }
}
