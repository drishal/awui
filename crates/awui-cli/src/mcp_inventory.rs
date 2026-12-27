//! Which MCP servers each harness is configured with, and which of them the Awui
//! harness's own chats can reach (src/server/mcp-inventory.ts). Read-only and deliberately
//! shallow: awui opens the user-level config file each harness already reads, takes a
//! server's name, its transport, and the program or endpoint host, and stops. Arguments,
//! `env` values and `headers` never reach an entry, so no token leaves the server, and no
//! server is ever started to ask it anything.
//!
//! Bounds and refusals: one file per harness, 256 KB at most, at most 40 servers listed; a
//! path that resolves outside the home folder (or the state folder, for the Awui harness) is
//! refused rather than followed, and a file that does not parse is reported in awui's words,
//! never a parser's.
use std::path::{Path, PathBuf};

use serde_json::Value;
#[cfg(test)]
use serde_json::json;

/// One config file's cap: an MCP file is a handful of entries, and a huge one is not read.
const MAX_CONFIG_BYTES: u64 = 256 * 1024;
/// Longest program or host a row carries.
const MAX_TARGET: usize = 200;
/// Most harnesses one inventory groups, and most servers one harness's file is listed with.
pub const MAX_MCP_GROUPS: usize = 24;
pub const MAX_MCP_SERVERS: usize = 40;
/// Longest harness id one group carries: an id is this server's own discovery key, never a title.
const MAX_HARNESS_ID: usize = 64;
/// Longest display name one group carries: the dialog shows one line.
const MAX_DISPLAY_NAME: usize = 80;
/// The two servers awui serves to a harness that takes MCP config (src/shared/awui-mcp.ts).
pub const AWUI_MCP_SERVER_PREFIX: &str = "awui-";
pub const AWUI_RENDER_MCP_SERVER: &str = "awui";
pub const AWUI_ORCH_MCP_SERVER: &str = "awui-orchestrate";
/// The Awui harness's isolated agent folder under the state folder.
pub const AWUI_AGENT_DIR: &str = "awui-agent";

/// How one harness's own file spells its servers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpConfigShape {
    McpServers,
    Claude,
    OpenCode,
    Hermes,
    Codex,
}

/// One server as its config names it. Exactly five fields: no argument, env value or header.

pub use awui_api::mcp_inventory::McpServerEntry;

/// What one file said: its servers, and why the list is empty or short when it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpFileReading {
    pub servers: Vec<McpServerEntry>,
    pub note: Option<String>,
}

/// One group: a harness, where its file is, and what it holds.

pub use awui_api::mcp_inventory::McpInventoryGroup;

/// The whole read: what was read, one group per coding harness, and the Awui harness apart.

pub use awui_api::mcp_inventory::McpInventory;

pub struct McpHarnessInput {
    pub id: String,
    pub display_name: String,
    /// Discovery's verdict: an uninstalled harness's file is not read.
    pub installed: bool,
}

pub struct McpInventoryInput {
    pub home: PathBuf,
    /// The server's state folder, where the Awui harness's agent folder lives; None when it has none.
    pub state_dir: Option<PathBuf>,
    /// The harnesses this server runs, in the order its menu lists them.
    pub harnesses: Vec<McpHarnessInput>,
}

fn is_record(value: &Value) -> Option<&serde_json::Map<String, Value>> {
    value.as_object()
}

/// A name or a program cut to one row: a config may hold anything, and the dialog shows one line.
fn clip(text: &str, max: usize) -> String {
    if text.encode_utf16().count() <= max {
        return text.to_string();
    }
    let (mut cut, mut units) = (0usize, 0usize);
    for (at, ch) in text.char_indices() {
        if units + ch.len_utf16() > max - 1 { break; }
        units += ch.len_utf16();
        cut = at + ch.len_utf8();
    }
    let mut result = text[..cut].to_string();
    result.push('…');
    result
}

/// awui's own tool servers as a harness config names them: the render server, the
/// orchestration server, or one chat's pair on OpenCode (`awui-r-<id>`, `awui-o-<id>`).
pub fn is_awui_own_server(name: &str) -> bool {
    name == AWUI_RENDER_MCP_SERVER || name == AWUI_ORCH_MCP_SERVER || per_chat_server(name)
}

/// `^awui-[ro]-[a-z0-9]+$`.
fn per_chat_server(name: &str) -> bool {
    let Some(rest) = name.strip_prefix(AWUI_MCP_SERVER_PREFIX) else { return false };
    let mut chars = rest.chars();
    let Some(kind) = chars.next() else { return false };
    (kind == 'r' || kind == 'o')
        && rest[1..].starts_with('-')
        && rest[2..].chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && rest[2..].chars().next().is_some()
}

/// The program a stdio entry runs, as written: one executable, so no argument rides along.
fn stdio_target(command: Option<&Value>) -> String {
    let first = match command {
        Some(Value::Array(items)) => items.first(),
        Some(Value::String(text)) => Some(&Value::String(text.clone())),
        _ => None,
    };
    first.and_then(Value::as_str).map(|text| clip(text.trim(), MAX_TARGET)).unwrap_or_default()
}

/// An endpoint's host, never its path, query, or a userinfo a URL can carry a credential in.
fn http_target(url: Option<&Value>) -> String {
    let Some(text) = url.and_then(Value::as_str) else { return String::new() };
    let text = text.trim();
    let Some((scheme, rest)) = text.split_once("://") else { return String::new() };
    let mut scheme_chars = scheme.chars();
    let valid_scheme = scheme_chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && scheme_chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'));
    if !valid_scheme {
        return String::new();
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or(authority);
    if host.is_empty() || host.contains(char::is_whitespace) {
        return String::new();
    }
    clip(host, MAX_TARGET)
}

/// One entry, from the couple of fields every shape shares.
fn server_entry(name: &str, fields: ServerFields<'_>) -> McpServerEntry {
    let transport = if fields.url.is_some_and(|url| url.as_str().is_some_and(|text| !text.is_empty())) {
        "http"
    } else if fields.command.is_some() {
        "stdio"
    } else {
        "unknown"
    };
    McpServerEntry {
        name: clip(name.trim(), 120),
        transport: transport.to_string(),
        target: match transport {
            "http" => http_target(fields.url),
            "stdio" => stdio_target(fields.command),
            _ => String::new(),
        },
        disabled: fields.disabled,
        awui_own: is_awui_own_server(name),
    }
}

/// The shared fields of every shape; `disabled` is already resolved from its own switch.
#[derive(Default, Clone, Copy)]
struct ServerFields<'a> {
    command: Option<&'a Value>,
    url: Option<&'a Value>,
    disabled: bool,
}

/// An entry whose own switch is off: `enabled: false` (pi, OpenCode, Codex) or `disabled: true`.
fn switched_off(value: &serde_json::Map<String, Value>) -> bool {
    value.get("enabled") == Some(&Value::Bool(false)) || value.get("disabled") == Some(&Value::Bool(true))
}

fn fields_of(value: &serde_json::Map<String, Value>) -> ServerFields<'_> {
    ServerFields { command: value.get("command"), url: value.get("url"), disabled: switched_off(value) }
}

/// The list cut at the cap, with the reason said once when it was.
fn bounded(servers: Vec<McpServerEntry>) -> McpFileReading {
    if servers.len() <= MAX_MCP_SERVERS {
        return McpFileReading { servers, note: None };
    }
    McpFileReading { servers: servers.into_iter().take(MAX_MCP_SERVERS).collect(), note: Some(format!("Only the first {MAX_MCP_SERVERS} servers are listed.")) }
}

/// The `mcpServers` shape pi, omp, and Claude Code write: each entry a command or a URL.
fn read_mcp_servers_object(servers: Option<&Value>) -> McpFileReading {
    let Some(servers) = servers else { return McpFileReading { servers: Vec::new(), note: None } };
    let Some(records) = is_record(servers) else {
        return McpFileReading { servers: Vec::new(), note: Some("Its mcpServers is not an object of servers.".into()) };
    };
    bounded(records.iter().map(|(name, value)| match is_record(value) {
        Some(record) => server_entry(name, fields_of(record)),
        None => server_entry(name, ServerFields::default()),
    }).collect())
}

/// OpenCode's `mcp` map: `local` runs a command array, `remote` has a URL.
fn read_opencode(mcp: Option<&Value>) -> McpFileReading {
    let Some(mcp) = mcp else { return McpFileReading { servers: Vec::new(), note: None } };
    let Some(records) = is_record(mcp) else {
        return McpFileReading { servers: Vec::new(), note: Some("Its mcp is not an object of servers.".into()) };
    };
    bounded(records.iter().map(|(name, value)| match is_record(value) {
        Some(record) => {
            let remote = record.get("type").and_then(Value::as_str) == Some("remote") || record.get("url").is_some();
            server_entry(name, ServerFields { command: if remote { None } else { record.get("command") }, url: if remote { record.get("url") } else { None }, disabled: switched_off(record) })
        }
        None => server_entry(name, ServerFields::default()),
    }).collect())
}

/// Hermes's `mcp_servers` map (or a list of named entries, which its docs also allow).
fn read_hermes(servers: Option<&Value>) -> McpFileReading {
    let Some(servers) = servers else { return McpFileReading { servers: Vec::new(), note: None } };
    let pairs: Vec<(String, &Value)> = match servers {
        Value::Array(items) => items.iter().enumerate().flat_map(|(index, value)| {
            let record = is_record(value)?;
            let name = record.get("name").and_then(Value::as_str).map(str::trim).filter(|name| !name.is_empty()).map(str::to_string).unwrap_or_else(|| format!("server {}", index + 1));
            Some((name, value))
        }).collect(),
        Value::Object(records) => records.iter().map(|(name, value)| (name.clone(), value)).collect(),
        _ => return McpFileReading { servers: Vec::new(), note: Some("Its mcp_servers is not an object of servers.".into()) },
    };
    bounded(pairs.into_iter().map(|(name, value)| match is_record(value) {
        Some(record) => server_entry(&name, fields_of(record)),
        None => server_entry(&name, ServerFields::default()),
    }).collect())
}

/// Codex's config.toml, read for `[mcp_servers.<name>]` tables only: `command`, `url`, and
/// `enabled`. No TOML parser ships here, and adding one for three keys is not worth a
/// dependency; this reads the recorded shape and ignores every other table, so an
/// unreadable corner costs an entry, never a wrong one.
pub fn read_codex_toml(text: &str) -> McpFileReading {
    #[derive(Default)]
    struct Current {
        name: String,
        command: Option<String>,
        url: Option<String>,
        disabled: bool,
    }
    fn done(current: Current) -> McpServerEntry {
        let transport = match (&current.url, &current.command) {
            (Some(_), _) => "http",
            (None, Some(_)) => "stdio",
            _ => "unknown",
        };
        McpServerEntry {
            name: clip(current.name.trim(), 120),
            transport: transport.into(),
            target: match transport {
                "http" => clip(&current.url.as_deref().map(|url| {
                    let Some((scheme, rest)) = url.split_once("://") else { return String::new() };
                    if scheme.is_empty() || !scheme.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) || !scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-')) { return String::new() }
                    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
                    authority.rsplit('@').next().unwrap_or(authority).to_string()
                }).unwrap_or_default(), MAX_TARGET),
                "stdio" => clip(current.command.as_deref().unwrap_or("").trim(), MAX_TARGET),
                _ => String::new(),
            },
            disabled: current.disabled,
            awui_own: is_awui_own_server(&current.name),
        }
    }
    let mut entries: Vec<McpServerEntry> = Vec::new();
    let mut current: Option<Current> = None;
    let flush = |current: &mut Option<Current>, entries: &mut Vec<McpServerEntry>| {
        if let Some(finished) = current.take() {
            entries.push(done(finished));
        }
    };
    for raw in text.split('\n') {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(header) = table_header(line) {
            let parts: Vec<String> = header.split('.').map(|part| part.trim().trim_matches(|c| c == '"' || c == '\'').to_string()).collect();
            // `[mcp_servers.name]` opens the entry; `[mcp_servers.name.env]` is a table inside
            // the same server, so the entry keeps the fields it already had.
            let name = if parts.first().map(String::as_str) == Some("mcp_servers") { parts.get(1).cloned().unwrap_or_default() } else { String::new() };
            if name.is_empty() {
                flush(&mut current, &mut entries);
                continue;
            }
            if current.as_ref().is_none_or(|present| present.name != name) {
                flush(&mut current, &mut entries);
                current = Some(Current { name, command: None, url: None, disabled: false });
            }
            continue;
        }
        let Some(open) = current.as_mut() else { continue };
        let Some((key, value)) = line.split_once('=') else { continue };
        let key = key.trim();
        let value = strip_toml_comment(value.trim()).trim();
        let unquoted = unquote(value);
        match key {
            "command" => {
                if let Some(text) = unquoted {
                    open.command = Some(text.to_string());
                }
            }
            "url" => {
                if let Some(text) = unquoted {
                    open.url = Some(text.to_string());
                }
            }
            "enabled" => match value {
                "false" => open.disabled = true,
                "true" => open.disabled = false,
                _ => {}
            },
            _ => {}
        }
    }
    flush(&mut current, &mut entries);
    bounded(entries)
}

/// `[[table]]` or `[table]`'s inner name.
fn table_header(line: &str) -> Option<&str> {
    let inner = if let Some(value) = line.strip_prefix("[[") { value.strip_suffix("]]")? } else { line.strip_prefix('[')?.strip_suffix(']')? };
    Some(inner)
}

fn strip_toml_comment(value: &str) -> &str {
    let bytes = value.as_bytes();
    let mut quote: Option<u8> = None;
    for (index, byte) in bytes.iter().enumerate() {
        match byte {
            b'"' | b'\'' if quote == Some(*byte) => quote = None,
            b'"' | b'\'' if quote.is_none() => quote = Some(*byte),
            b'#' if quote.is_none() => return &value[..index],
            _ => {}
        }
    }
    value
}

fn unquote(value: &str) -> Option<&str> {
    let quote = value.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let rest = &value[quote.len_utf8()..];
    let end = rest.strip_suffix(quote)?;
    if end.contains(quote) && quote == '\'' && end.contains('\'') {
        return None;
    }
    Some(end)
}

/// One harness's file as text, read as its shape says. Pure: the text is the caller's.
pub fn read_mcp_servers(shape: McpConfigShape, text: &str) -> McpFileReading {
    // An empty file is a file with nothing in it, not one that failed to parse.
    if text.trim().is_empty() {
        return McpFileReading { servers: Vec::new(), note: None };
    }
    if shape == McpConfigShape::Codex {
        return read_codex_toml(text);
    }
    let parsed: Value = if shape == McpConfigShape::Hermes {
        match serde_norway::from_str::<serde_norway::Value>(text) {
            Ok(value) => match serde_json::to_value(value) {
                Ok(value) => value,
                Err(_) => return McpFileReading { servers: Vec::new(), note: Some("Its YAML does not parse, so nothing was read.".into()) },
            },
            Err(_) => return McpFileReading { servers: Vec::new(), note: Some("Its YAML does not parse, so nothing was read.".into()) },
        }
    } else {
        match serde_json::from_str(text) {
            Ok(value) => value,
            // The parser's own words are not repeated: a JSON error can quote the line it failed on.
            Err(_) => return McpFileReading { servers: Vec::new(), note: Some("Its JSON does not parse, so nothing was read.".into()) },
        }
    };
    let Some(parsed) = is_record(&parsed) else {
        return McpFileReading { servers: Vec::new(), note: Some("It is not an object of settings.".into()) };
    };
    match shape {
        McpConfigShape::OpenCode => read_opencode(parsed.get("mcp")),
        McpConfigShape::Hermes => read_hermes(parsed.get("mcp_servers")),
        _ => {
            let reading = read_mcp_servers_object(parsed.get("mcpServers"));
            if shape != McpConfigShape::Claude || reading.note.is_some() {
                return reading;
            }
            // Claude Code keeps `claude mcp add -s local` entries per project inside this same
            // file. This panel is machine-wide, so they are counted, not listed.
            let project_count: usize = match parsed.get("projects") {
                Some(Value::Object(projects)) => projects.values().filter_map(is_record).map(|project| match project.get("mcpServers") {
                    Some(Value::Object(servers)) => servers.len(),
                    _ => 0,
                }).sum(),
                _ => 0,
            };
            let note = if project_count == 0 { None } else { Some(format!("{project_count} project-scoped {} not listed here.", if project_count == 1 { "entry is" } else { "entries are" })) };
            McpFileReading { servers: reading.servers, note }
        }
    }
}

/// Whether `child` is `root` or sits under it, after both were resolved.
fn inside(child: &Path, root: &Path) -> bool {
    child == root || child.strip_prefix(root).is_ok()
}

/// A file's text or the reason it was not read; `text: None, problem: None` is "no such file".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigFileRead {
    pub text: Option<String>,
    pub problem: Option<String>,
}

/// One config file, read only when it really is a file under `root`: a symlink is resolved
/// first and a target outside `root` is refused, and a file past the cap or holding a NUL
/// byte is refused too. Errors are awui's words, never the OS's (which can name a path).
pub fn read_config_file(abs: &Path, root: &Path) -> ConfigFileRead {
    match std::fs::symlink_metadata(abs) {
        Ok(_) => {}
        Err(error) if matches!(error.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => return ConfigFileRead { text: None, problem: None },
        Err(_) => return ConfigFileRead { text: None, problem: Some("It could not be read.".into()) },
    }
    let (Ok(real), Ok(root)) = (awui_core::platform::real_path(abs), awui_core::platform::real_path(root)) else {
        return ConfigFileRead { text: None, problem: Some("It could not be read.".into()) };
    };
    if !inside(&real, &root) {
        return ConfigFileRead { text: None, problem: Some("It is a link outside the folder awui reads, so it was not followed.".into()) };
    }
    let Ok(target) = std::fs::metadata(&real) else {
        return ConfigFileRead { text: None, problem: Some("It could not be read.".into()) };
    };
    if !target.is_file() {
        return ConfigFileRead { text: None, problem: Some("It is not a regular file.".into()) };
    }
    if target.len() > MAX_CONFIG_BYTES {
        return ConfigFileRead { text: None, problem: Some("It is larger than 256 KB, so it was not read.".into()) };
    }
    let Ok(text) = std::fs::read_to_string(&real) else {
        return ConfigFileRead { text: None, problem: Some("It could not be read.".into()) };
    };
    if text.chars().take(8192).any(|c| c == '\0') {
        return ConfigFileRead { text: None, problem: Some("It is not a text file.".into()) };
    }
    ConfigFileRead { text: Some(text), problem: None }
}

/// One harness's user-level file: where it is, how it spells its servers, and how a person writes that path.
struct HarnessFile {
    file: &'static str,
    shape: McpConfigShape,
    label: &'static str,
}

/// The file each harness reads its user-level servers from. A harness with no line here is
/// reported as one awui cannot read, rather than guessed at.
fn harness_file(id: &str) -> Option<HarnessFile> {
    Some(match id {
        "pi" => HarnessFile { file: ".pi/agent/mcp.json", shape: McpConfigShape::McpServers, label: "~/.pi/agent/mcp.json" },
        "omp" => HarnessFile { file: ".omp/agent/mcp.json", shape: McpConfigShape::McpServers, label: "~/.omp/agent/mcp.json" },
        "claude" => HarnessFile { file: ".claude.json", shape: McpConfigShape::Claude, label: "~/.claude.json" },
        "codex" => HarnessFile { file: ".codex/config.toml", shape: McpConfigShape::Codex, label: "~/.codex/config.toml" },
        "opencode" => HarnessFile { file: ".config/opencode/opencode.json", shape: McpConfigShape::OpenCode, label: "~/.config/opencode/opencode.json" },
        // Hermes keeps its profile under the account's local application data on Windows (platform::hermes_home).
        "hermes" if cfg!(windows) => HarnessFile { file: "AppData/Local/hermes/config.yaml", shape: McpConfigShape::Hermes, label: "%LOCALAPPDATA%\\hermes\\config.yaml" },
        "hermes" => HarnessFile { file: ".hermes/config.yaml", shape: McpConfigShape::Hermes, label: "~/.hermes/config.yaml" },
        _ => return None,
    })
}

/// Awui's isolated agent source is named, not exposed as the server's local filesystem path.
/// The harness's own configuration read remains confined to the state folder above.
fn awui_source() -> Option<String> { Some("Awui agent folder".into()) }

type Group = McpInventoryGroup;

fn group_of(harness: &McpHarnessInput, installed: bool, source: Option<String>, note: Option<String>, servers: Vec<McpServerEntry>) -> Group {
    Group {
        harness_id: harness.id.trim().into(),
        display_name: clip(harness.display_name.trim(), MAX_DISPLAY_NAME),
        installed,
        source,
        note,
        servers,
    }
}

/// One harness's group, read from its own file. Never fails for a missing or unreadable file.
fn read_harness_group(input: &McpInventoryInput, harness: &McpHarnessInput) -> Group {
    let Some(read) = harness_file(&harness.id) else {
        return group_of(harness, harness.installed, None, Some("awui does not read this harness's MCP setup: it keeps its servers in its own store or takes them per session.".into()), Vec::new());
    };
    if !harness.installed {
        return group_of(harness, false, Some(read.label.into()), Some("Not installed here.".into()), Vec::new());
    }
    let file = read_config_file(&input.home.join(read.file), &input.home);
    let source = Some(read.label.into());
    if let Some(problem) = file.problem {
        return group_of(harness, true, source, Some(problem), Vec::new());
    }
    let Some(text) = file.text else {
        return group_of(harness, true, source, Some("No such file, so it has no MCP servers of its own.".into()), Vec::new());
    };
    let reading = read_mcp_servers(read.shape, &text);
    group_of(harness, true, source, reading.note, reading.servers)
}

/// The Awui harness's own list, read from its isolated agent folder. It is not a coding
/// group: a bot's own chat reaches connectors only from here.
fn read_awui_group(input: &McpInventoryInput, enabled: bool) -> Group {
    let base = McpHarnessInput { id: "awui".into(), display_name: "Awui".into(), installed: enabled };
    let Some(state_dir) = &input.state_dir else {
        return group_of(&base, false, None, Some("This server keeps no state folder, so the Awui harness has no agent folder.".into()), Vec::new());
    };
    let file = state_dir.join(AWUI_AGENT_DIR).join("mcp.json");
    let source = awui_source();
    if !enabled {
        return group_of(&base, false, source, Some("The Awui harness is not enabled on this server.".into()), Vec::new());
    }
    let read = read_config_file(&file, state_dir);
    if let Some(problem) = read.problem {
        return group_of(&base, true, source, Some(problem), Vec::new());
    }
    let Some(text) = read.text else {
        return group_of(&base, true, source, Some("Its agent folder has no mcp.json, so its chats reach no MCP server.".into()), Vec::new());
    };
    let reading = read_mcp_servers(McpConfigShape::McpServers, &text);
    group_of(&base, true, source, reading.note, reading.servers)
}

/// What this route read, said once above the list.
const SCOPE: &str = "Read from the user-level config file each harness already reads, as this server's user; a project's own .mcp.json (or .pi/mcp.json, opencode.json, .claude.json project entry) is not read here. Names, transports, and a program or a host only: never an argument, an environment value, or a header.";

/// The whole inventory: one group per harness this server runs, and the Awui harness's own
/// list apart. Pure apart from the bounded file reads; a group that cannot be read says why.
pub fn gather(input: McpInventoryInput) -> McpInventory {
    // Overlong discovery identifiers are omitted from this display-only list, never truncated into
    // a duplicate identity. Native session IDs are unrelated and are not involved in this list.
    let coding: Vec<&McpHarnessInput> = input.harnesses.iter().filter(|harness| harness.id != "awui" && harness.id.encode_utf16().count() <= MAX_HARNESS_ID).take(MAX_MCP_GROUPS - 1).collect();
    let awui_enabled = input.harnesses.iter().any(|harness| harness.id == "awui" && harness.installed);
    let groups = coding.into_iter().map(|harness| read_harness_group(&input, harness)).collect();
    let awui = read_awui_group(&input, awui_enabled);
    McpInventory { scope: SCOPE.into(), groups, awui }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PI_JSON: &str = r#"{"mcpServers":{"filesystem":{"command":"npx","args":["-y","@modelcontextprotocol/server-filesystem","/home/u"],"env":{"GITHUB_TOKEN":"ghp_secret"}},"docs":{"url":"https://mcp.example.com/mcp?token=abc","headers":{"Authorization":"Bearer sk-secret"}},"sleeper":{"command":"uvi","enabled":false},"awui":{"url":"http://127.0.0.1:4783/api/orchestration/mcp"},"awui-orchestrate":{"command":"awui","args":["mcp"]}}}"#;

    fn rows(reading: McpFileReading) -> Vec<(String, String, String, bool)> {
        reading.servers.into_iter().map(|server| (server.name, server.transport, server.target, server.disabled)).collect()
    }

    #[test]
    fn reads_pi_mcp_servers_switch() {
        let reading = read_mcp_servers(McpConfigShape::McpServers, PI_JSON);
        assert_eq!(reading.note, None);
        assert_eq!(rows(reading), vec![
            ("filesystem".into(), "stdio".into(), "npx".into(), false),
            ("docs".into(), "http".into(), "mcp.example.com".into(), false),
            ("sleeper".into(), "stdio".into(), "uvi".into(), true),
            ("awui".into(), "http".into(), "127.0.0.1:4783".into(), false),
            ("awui-orchestrate".into(), "stdio".into(), "awui".into(), false),
        ]);
    }

    #[test]
    fn never_carries_an_argument_env_value_or_header() {
        let text = r#"{"mcpServers":{"a":{"command":"npx","args":["--token","sk-1"],"env":{"KEY":"sk-2"},"headers":{"Authorization":"Bearer sk-3"}}}}"#;
        let server = read_mcp_servers(McpConfigShape::McpServers, text);
        let [entry] = server.servers.as_slice() else { panic!("one entry") };
        let keys: Vec<&str> = entry_keys(entry);
        assert_eq!(keys, ["awuiOwn", "disabled", "name", "target", "transport"]);
        let encoded = serde_json::to_string(entry).unwrap();
        assert!(!encoded.contains("sk-"));
    }

    fn entry_keys(entry: &McpServerEntry) -> Vec<&'static str> {
        let mut keys = list_keys(serde_json::to_value(entry).unwrap().as_object().unwrap());
        keys.sort();
        keys
    }

    fn list_keys(map: &serde_json::Map<String, Value>) -> Vec<&'static str> {
        let mut out: Vec<&'static str> = Vec::new();
        for key in map.keys() {
            out.push(match key.as_str() {
                "name" => "name",
                "transport" => "transport",
                "target" => "target",
                "disabled" => "disabled",
                "awuiOwn" => "awuiOwn",
                _ => unreachable!(),
            });
        }
        out
    }

    #[test]
    fn marks_only_awuis_own_servers() {
        let names: Vec<(String, bool)> = read_mcp_servers(McpConfigShape::McpServers, PI_JSON).servers.into_iter().map(|server| (server.name, server.awui_own)).collect();
        assert!(names.contains(&("awui".into(), true)));
        assert!(names.contains(&("awui-orchestrate".into(), true)));
        assert!(names.contains(&("filesystem".into(), false)));
        assert!(is_awui_own_server(AWUI_RENDER_MCP_SERVER));
        assert!(is_awui_own_server(AWUI_ORCH_MCP_SERVER));
        assert!(is_awui_own_server("awui-r-abc123"));
        assert!(is_awui_own_server("awui-o-abc123"));
        assert!(!is_awui_own_server("awui-render"));
        assert!(!is_awui_own_server("github"));
    }

    #[test]
    fn reads_claudes_file_and_counts_project_entries() {
        let text = r#"{"mcpServers":{"sentry":{"type":"http","url":"https://mcp.sentry.dev/mcp"}},"projects":{"/home/u/app":{"mcpServers":{"local":{"command":"uvx","args":["tools"]}}},"/home/u/other":{"mcpServers":{}}}}"#;
        let reading = read_mcp_servers(McpConfigShape::Claude, text);
        assert_eq!(reading.servers, vec![McpServerEntry { name: "sentry".into(), transport: "http".into(), target: "mcp.sentry.dev".into(), disabled: false, awui_own: false }]);
        assert_eq!(reading.note.as_deref(), Some("1 project-scoped entry is not listed here."));
    }

    #[test]
    fn reads_opencodes_map() {
        let text = r#"{"mcp":{"tools":{"type":"local","command":["uvx","tools-mcp"],"environment":{"TOOLS_KEY":"sk-secret"},"enabled":true},"notion":{"type":"remote","url":"https://mcp.notion.com/mcp","headers":{"Authorization":"Bearer sk-secret"}},"gone":{"type":"local","command":["npx","x"],"enabled":false}}}"#;
        assert_eq!(rows(read_mcp_servers(McpConfigShape::OpenCode, text)), vec![
            ("tools".into(), "stdio".into(), "uvx".into(), false),
            ("notion".into(), "http".into(), "mcp.notion.com".into(), false),
            ("gone".into(), "stdio".into(), "npx".into(), true),
        ]);
    }

    #[test]
    fn reads_hermes_map() {
        let text = "mcp_servers:\n  time:\n    command: uvx\n    args: [\"mcp-server-time\"]\n  feeds:\n    url: https://feeds.example.com/mcp\n    headers:\n      X-Key: \"sk-secret\"\n";
        assert_eq!(rows(read_mcp_servers(McpConfigShape::Hermes, text)), vec![
            ("time".into(), "stdio".into(), "uvx".into(), false),
            ("feeds".into(), "http".into(), "feeds.example.com".into(), false),
        ]);
    }

    #[test]
    fn reads_codex_tables_only() {
        let text = [
            "model = \"gpt-5\"",
            "[tui]",
            "screen_reader_detection_done = true",
            "",
            "[mcp_servers.filesystem]",
            "command = \"npx\"",
            "args = [\"-y\", \"@modelcontextprotocol/server-filesystem\"]",
            "env = { GITHUB_TOKEN = \"ghp_secret\" }",
            "",
            "[mcp_servers.filesystem.env]",
            "EXTRA = \"sk-secret\"",
            "",
            "[mcp_servers.docs]",
            "url = \"https://mcp.example.com/mcp\"",
            "bearer_token_env_var = \"DOCS_TOKEN\"",
            "",
            "[mcp_servers.old]",
            "command = \"avi\"",
            "enabled = false",
        ].join("\n");
        assert_eq!(rows(read_mcp_servers(McpConfigShape::Codex, &text)), vec![
            ("filesystem".into(), "stdio".into(), "npx".into(), false),
            ("docs".into(), "http".into(), "mcp.example.com".into(), false),
            ("old".into(), "stdio".into(), "avi".into(), true),
        ]);
    }

    #[test]
    fn broken_files_use_awuis_words() {
        let reading = read_mcp_servers(McpConfigShape::McpServers, r#"{"mcpServers": {"x": {"env": {"TOKEN": "sk-secret"}}"#);
        assert!(reading.servers.is_empty());
        assert_eq!(reading.note.as_deref(), Some("Its JSON does not parse, so nothing was read."));
        assert_eq!(read_codex_toml("[mcp_servers.weird]\nurl = \"://\"\n").servers.len(), 1);
        let yaml = read_mcp_servers(McpConfigShape::Hermes, "mcp_servers:\n  a:\n   - [unclosed");
        assert_eq!(yaml.note.as_deref(), Some("Its YAML does not parse, so nothing was read."));
    }

    #[test]
    fn an_empty_file_is_a_file_with_no_servers() {
        assert_eq!(read_mcp_servers(McpConfigShape::McpServers, "\n"), McpFileReading { servers: Vec::new(), note: None });
        assert_eq!(read_mcp_servers(McpConfigShape::Codex, "# nothing yet\n"), McpFileReading { servers: Vec::new(), note: None });
    }

    #[test]
    fn caps_the_list_and_says_so() {
        let many: serde_json::Map<String, Value> = (0..45).map(|index| (format!("s{index}"), json!({"command": "cmd"}))).collect();
        let reading = read_mcp_servers(McpConfigShape::McpServers, &serde_json::to_string(&json!({ "mcpServers": many })).unwrap());
        assert_eq!(reading.servers.len(), 40);
        assert_eq!(reading.note.as_deref(), Some("Only the first 40 servers are listed."));
    }

    fn temp_home(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("awui-mcp-{name}-{}-{}", std::process::id(), rand::random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn harness(id: &str, installed: bool) -> McpHarnessInput {
        McpHarnessInput { id: id.into(), display_name: id.into(), installed }
    }

    #[test]
    fn groups_a_harness_file_and_reads_awui_apart() {
        let home = temp_home("home");
        std::fs::create_dir_all(home.join(".pi/agent")).unwrap();
        std::fs::write(home.join(".pi/agent/mcp.json"), PI_JSON).unwrap();
        std::fs::create_dir_all(home.join("state/awui-agent")).unwrap();
        std::fs::write(home.join("state/awui-agent/mcp.json"), r#"{"mcpServers":{"awui-r-abcd12":{"command":"node"}}}"#).unwrap();
        let inventory = gather(McpInventoryInput {
            home: home.clone(),
            state_dir: Some(home.join("state")),
            harnesses: vec![harness("pi", true), harness("grok", true), harness("awui", true)],
        });
        assert_eq!(inventory.groups.iter().map(|group| group.harness_id.as_str()).collect::<Vec<_>>(), ["pi", "grok"]);
        let pi = &inventory.groups[0];
        assert_eq!(pi.source.as_deref(), Some("~/.pi/agent/mcp.json"));
        assert_eq!(pi.note, None);
        assert_eq!(pi.servers.len(), 5);
        assert_eq!(inventory.groups[1].source, None);
        assert!(inventory.groups[1].servers.is_empty());
        assert_eq!(inventory.awui.source.as_deref(), Some("Awui agent folder"));
        assert_eq!(inventory.awui.servers.iter().map(|server| (server.name.as_str(), server.awui_own)).collect::<Vec<_>>(), [("awui-r-abcd12", true)]);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn says_why_a_harness_has_nothing() {
        let home = temp_home("empty");
        let inventory = gather(McpInventoryInput { home: home.clone(), state_dir: None, harnesses: vec![harness("pi", true), harness("awui", true)] });
        assert_eq!(inventory.groups[0].note.as_deref(), Some("No such file, so it has no MCP servers of its own."));
        assert_eq!(inventory.groups[0].source.as_deref(), Some("~/.pi/agent/mcp.json"));
        assert!(!inventory.awui.installed);
        assert!(inventory.awui.note.as_deref().unwrap().contains("no state folder"));
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn does_not_read_an_uninstalled_harness() {
        let home = temp_home("uninstalled");
        std::fs::create_dir_all(home.join(".pi/agent")).unwrap();
        std::fs::write(home.join(".pi/agent/mcp.json"), PI_JSON).unwrap();
        let inventory = gather(McpInventoryInput { home: home.clone(), state_dir: None, harnesses: vec![harness("pi", false)] });
        assert!(!inventory.groups[0].installed);
        assert!(inventory.groups[0].servers.is_empty());
        assert_eq!(inventory.groups[0].note.as_deref(), Some("Not installed here."));
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn refuses_a_link_outside_the_home_and_follows_one_inside() {
        let outside = temp_home("outside").join("mcp.json");
        std::fs::write(&outside, PI_JSON).unwrap();
        let home = temp_home("linked");
        std::fs::create_dir_all(home.join(".pi/agent")).unwrap();
        let link = home.join(".pi/agent/mcp.json");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        let inventory = gather(McpInventoryInput { home: home.clone(), state_dir: None, harnesses: vec![harness("pi", true)] });
        assert_eq!(inventory.groups[0].note.as_deref(), Some("It is a link outside the folder awui reads, so it was not followed."));
        let inside = home.join("shared-mcp.json");
        std::fs::write(&inside, PI_JSON).unwrap();
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&inside, &link).unwrap();
        let followed = gather(McpInventoryInput { home: home.clone(), state_dir: None, harnesses: vec![harness("pi", true)] });
        assert_eq!(followed.groups[0].servers.len(), 5);
        std::fs::remove_dir_all(home).unwrap();
        std::fs::remove_dir_all(outside.parent().unwrap()).unwrap();
    }

    #[test]
    fn bounds_a_group_identity_and_does_not_reveal_a_state_folder_outside_the_home() {
        let home = temp_home("identity");
        let state = temp_home("state-outside");
        std::fs::create_dir_all(state.join("awui-agent")).unwrap();
        std::fs::write(state.join("awui-agent/mcp.json"), r#"{"mcpServers":{"awui-r-abcd12":{"command":"node"}}}"#).unwrap();
        let long_name = "A very long harness display name that goes on and on ".repeat(3);
        let inventory = gather(McpInventoryInput {
            home: home.clone(),
            state_dir: Some(state.clone()),
            harnesses: vec![McpHarnessInput { id: "pi".into(), display_name: long_name.clone(), installed: true }, harness("awui", true)],
        });
        let pi = &inventory.groups[0];
        assert_eq!(pi.display_name.encode_utf16().count(), 80);
        assert!(pi.display_name.ends_with('…'));
        assert!(pi.display_name.starts_with(&long_name[..79]));
        assert_eq!(inventory.awui.source.as_deref(), Some("Awui agent folder"));
        assert!(!inventory.awui.source.as_deref().unwrap().contains(&state.to_string_lossy().to_string()));
        assert_eq!(inventory.awui.servers.len(), 1);
        std::fs::remove_dir_all(home).unwrap();
        std::fs::remove_dir_all(state).unwrap();
    }

    #[test]
    fn text_fits_wire_lengths_without_splitting_unicode_or_changing_identity() {
        let home = temp_home("identity-utf16");
        let shared = "x".repeat(65);
        let inventory = gather(McpInventoryInput {
            home: home.clone(), state_dir: Some(home.clone()),
            harnesses: vec![
                McpHarnessInput { id: format!("{shared}-a"), display_name: "One".into(), installed: true },
                McpHarnessInput { id: format!("{shared}-b"), display_name: "Two".into(), installed: true },
            ],
        });
        assert!(inventory.groups.is_empty(), "oversize IDs are omitted, not folded into one identity");
        let inventory = gather(McpInventoryInput {
            home: home.clone(), state_dir: Some(home.clone()),
            harnesses: vec![McpHarnessInput { id: "pi".into(), display_name: "😀".repeat(41), installed: true }],
        });
        assert_eq!(inventory.groups[0].harness_id, "pi");
        // The ellipsis reserves one UTF-16 unit, and retaining a partial emoji is never correct.
        assert_eq!(inventory.groups[0].display_name.encode_utf16().count(), 79, "surrogate pairs are never split at a wire limit");
        serde_json::to_string(&inventory).unwrap();
        assert_eq!(inventory.awui.source.as_deref(), Some("Awui agent folder"));
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn refuses_an_oversize_file_and_a_folder() {
        let home = temp_home("big");
        std::fs::create_dir_all(home.join(".pi/agent")).unwrap();
        std::fs::write(home.join(".pi/agent/mcp.json"), format!("{{\"mcpServers\": {{\"a\": {{\"command\": \"{}\"}}}}}}", "x".repeat(300 * 1024))).unwrap();
        let big = gather(McpInventoryInput { home: home.clone(), state_dir: None, harnesses: vec![harness("pi", true)] });
        assert_eq!(big.groups[0].note.as_deref(), Some("It is larger than 256 KB, so it was not read."));
        let folder_home = temp_home("folder");
        std::fs::create_dir_all(folder_home.join(".claude.json")).unwrap();
        let folder = gather(McpInventoryInput { home: folder_home.clone(), state_dir: None, harnesses: vec![harness("claude", true)] });
        assert_eq!(folder.groups[0].note.as_deref(), Some("It is not a regular file."));
        std::fs::remove_dir_all(home).unwrap();
        std::fs::remove_dir_all(folder_home).unwrap();
    }
}
