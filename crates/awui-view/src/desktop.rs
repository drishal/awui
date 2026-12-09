//! The desktop shell's decisions before a window exists (`src/shared/desktop.ts`): which port to look at,
//! what the health answer means, and the page a menu, tray item, notification or `awui://` link opens.
//! No Electron, server, DOM or filesystem work belongs here. `parse_endpoint` and `parse_health` are already
//! ported in `awui_proto::desktop` and are deliberately not duplicated in this crate.

use crate::prompt_link::encode_uri_component;
use crate::strings::utf16_slice;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// awui's default port, shared with the server.
pub const DEFAULT_PORT: u16 = 4783;
/// How many ports a shell tries, from its base upward, before it gives up.
pub const PORT_TRIES: i32 = 8;

/// `/api/health` on this machine. Loopback by construction: the shell only drives a local server.
pub fn health_url(port: u16) -> String { format!("http://127.0.0.1:{port}/api/health") }

/// What a probe of one port found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProbeState { Awui, Other, Free }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Probe { pub port: u16, pub state: ProbeState }
/// The ports a shell looks at, in order, from its base. JavaScript permits fractional and negative counts;
/// this native boundary accepts a signed count and emits numbers only for nonnegative iterations below it.
pub fn ports_from(base: f64, count: Option<f64>) -> Vec<f64> {
    let count = count.unwrap_or(PORT_TRIES as f64);
    if count.is_nan() { return Vec::new(); }
    let mut out = Vec::new();
    let mut i = 0.0;
    while i < count {
        out.push(base + i);
        i += 1.0;
    }
    out
}

/// Whether to attach, spawn, or do nothing, and on which port (zero when none).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Launch { pub action: LaunchAction, pub port: u16 }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LaunchAction { Attach, Spawn, None }
/// Attach to an existing awui even when a free port comes first: two servers over one state folder would
/// violate one live writer per session. Otherwise spawn on the first free port, or return none.
pub fn plan_launch(probes: &[Probe]) -> Launch {
    if let Some(probe) = probes.iter().find(|probe| probe.state == ProbeState::Awui) { return Launch { action: LaunchAction::Attach, port: probe.port }; }
    if let Some(probe) = probes.iter().find(|probe| probe.state == ProbeState::Free) { return Launch { action: LaunchAction::Spawn, port: probe.port }; }
    Launch { action: LaunchAction::None, port: 0 }
}

/// What a menu item, tray item, notification or `awui://` link opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Target {
    Home,
    New,
    Sessions,
    Prompt { text: String },
    /// Only an app's own notes open these, never an untrusted link.
    Chat { #[serde(rename = "chatId")] chat_id: String },
    Room { #[serde(rename = "roomId")] room_id: String },
}

/// The page a target opens in the query grammar the web app already reads. Prompt links fill, never send.
pub fn target_url(base: &str, target: &Target) -> String {
    match target {
        Target::Home => format!("{base}/"),
        Target::New => format!("{base}/?new=1"),
        Target::Sessions => format!("{base}/?sessions=1"),
        Target::Prompt { text } => format!("{base}/?prompt={}", encode_uri_component(text)),
        Target::Chat { chat_id } => format!("{base}/#chat={}", encode_uri_component(chat_id)),
        Target::Room { room_id } => format!("{base}/#room={}", encode_uri_component(room_id)),
    }
}

/// The fields of a server note (`PushNote`) the desktop shows and opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopNote {
    pub id: String,
    pub kind: String,
    pub chat_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
    pub title: String,
    pub body: String,
}
/// Validated notes and the server's clock.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesktopNotes { pub notes: Vec<DesktopNote>, pub now: f64 }
/// `GET /api/notifications`'s answer, checked field by field: the shell trusts no shape it did not see.
pub fn parse_notes(text: &str) -> Option<DesktopNotes> {
    let doc: Value = serde_json::from_str(text).ok()?;
    let notes = doc.get("notes")?.as_array()?;
    let now = doc.get("now")?.as_f64()?;
    let mut out = Vec::new();
    for note in notes {
        let Some(note) = note.as_object() else { continue; };
        let string = |key| note.get(key).and_then(Value::as_str);
        let (Some(id), Some(kind), Some(chat_id), Some(title), Some(body)) = (string("id"), string("kind"), string("chatId"), string("title"), string("body")) else { continue; };
        out.push(DesktopNote {
            id: id.into(), kind: kind.into(), chat_id: chat_id.into(),
            room_id: string("roomId").filter(|id| !id.is_empty()).map(str::to_string),
            title: utf16_slice(title, 0, 200), body: utf16_slice(body, 0, 500),
        });
    }
    Some(DesktopNotes { notes: out, now })
}
/// Where clicking a note goes: its room, else its chat, else just the window.
pub fn note_target(note: &DesktopNote) -> Option<Target> {
    if let Some(room_id) = note.room_id.as_ref().filter(|id| !id.is_empty()) { return Some(Target::Room { room_id: room_id.clone() }); }
    if note.chat_id.is_empty() { return None; }
    Some(Target::Chat { chat_id: note.chat_id.clone() })
}

/// `GET /api/settings`'s `desktopBackground`; null when the answer does not say.
pub fn parse_background(text: &str) -> Option<bool> { serde_json::from_str::<Value>(text).ok()?.get("values")?.get("desktopBackground")?.as_bool() }

fn query_value(query: &str, wanted: &str) -> Option<String> {
    for pair in query.split('&') {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        if decode_query(name).as_deref() == Some(wanted) { return decode_query(value); }
    }
    None
}
fn decode_query(text: &str) -> Option<String> {
    let mut bytes = Vec::new();
    let raw = text.as_bytes();
    let mut at = 0;
    while at < raw.len() {
        match raw[at] {
            b'+' => { bytes.push(b' '); at += 1; }
            b'%' if at + 2 < raw.len() && raw[at + 1].is_ascii_hexdigit() && raw[at + 2].is_ascii_hexdigit() => {
                let hex = std::str::from_utf8(&raw[at + 1..at + 3]).ok()?;
                bytes.push(u8::from_str_radix(hex, 16).ok()?);
                at += 3;
            }
            b => { bytes.push(b); at += 1; }
        }
    }
    // URLSearchParams replaces malformed UTF-8, never returns a decoding exception.
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// A `awui://` link as a target. Unknown and malformed links open the window instead of a blank page.
pub fn target_from_link(link: &str) -> Option<Target> {
    // The URL constructor strips leading/trailing C0 controls and spaces, and all tabs/newlines.
    let link = link.trim_matches(|c: char| c <= ' ').replace(['\t', '\n', '\r'], "");
    let rest = link.strip_prefix("awui:")?;
    if !rest.starts_with("//") && !rest.starts_with("chat/") && !rest.starts_with("room/") { return None; }
    let tail = rest.strip_prefix("//").unwrap_or(rest);
    let path = tail.split(['?', '#']).next().unwrap_or("");
    let query = tail.split_once('?').map(|(_, tail)| tail.split('#').next().unwrap_or("")).unwrap_or("");
    let (raw_host, raw_path) = path.split_once('/').unwrap_or((path, ""));
    // WHATWG hostnames lower-case only for special schemes; awui keeps its hostname's case, as new URL does.
    let hostname = if raw_host.contains(['%', '[', ']', ':', '\\']) { return None; } else { raw_host };
    if hostname.contains('@') || raw_path.contains('\\') { return None; }
    let what = if hostname.is_empty() { raw_path.trim_start_matches('/').split('/').next().unwrap_or("").to_lowercase() } else { hostname.to_lowercase() };
    match what.as_str() {
        "new" => return Some(Target::New),
        "sessions" => return Some(Target::Sessions),
        "prompt" => {
            let text = query_value(query, "text").or_else(|| query_value(query, "prompt")).unwrap_or_default();
            return if text.is_empty() { None } else { Some(Target::Prompt { text }) };
        }
        "" => return Some(Target::Home),
        _ => {}
    }
    let parts: Vec<&str> = raw_path.split('/').filter(|part| !part.is_empty()).collect();
    let key = if hostname.is_empty() { parts.get(1).copied().unwrap_or("") } else { parts.first().copied().unwrap_or("") };
    let single = if hostname.is_empty() { parts.len() == 2 } else { parts.len() == 1 };
    if single && !key.is_empty() && key.encode_utf16().count() <= 160 {
        if what == "chat" && key.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'+' | b'-')) { return Some(Target::Chat { chat_id: key.into() }); }
        if what == "room" && key.encode_utf16().count() <= 64 && key.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')) { return Some(Target::Room { room_id: key.into() }); }
    }
    None
}

/// The count the page puts in its title — `(2) awui`, `(99+) awui` — for the tray tooltip and window flash.
pub fn title_count(title: &str) -> u64 {
    let Some(rest) = title.strip_prefix('(') else { return 0; };
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 { return 0; }
    let remainder = &rest[digits..];
    let suffix = remainder.strip_prefix('+').unwrap_or(remainder);
    if !suffix.starts_with(") ") && !suffix.starts_with(")\t") && !suffix.starts_with(")\n") && !suffix.starts_with(")\r") { return 0; }
    rest[..digits].parse().unwrap_or(0)
}

/// Expand a leading `~` or `~/` against `home`. `~user` is left alone; a bare path is unchanged.
pub fn expand_home(path: &str, home: &str) -> String {
    if path == "~" { return home.into(); }
    let Some(rest) = path.strip_prefix("~/") else { return path.into(); };
    if rest.is_empty() { return home.into(); }
    let separator = if home.contains('\\') && !home.contains('/') { "\\" } else { "/" };
    let base = home.strip_suffix(['/', '\\']).unwrap_or(home);
    format!("{base}{separator}{rest}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn probe(port: u16, state: ProbeState) -> Probe { Probe { port, state } }

    #[test]
    fn attaches_before_using_a_free_port_and_spawns_on_the_first_free_one() {
        assert_eq!(plan_launch(&[probe(4783, ProbeState::Free), probe(4784, ProbeState::Awui)]), Launch { action: LaunchAction::Attach, port: 4784 });
        assert_eq!(plan_launch(&[probe(4783, ProbeState::Other), probe(4784, ProbeState::Awui)]), Launch { action: LaunchAction::Attach, port: 4784 });
        assert_eq!(plan_launch(&[probe(4783, ProbeState::Other), probe(4784, ProbeState::Free), probe(4785, ProbeState::Free)]), Launch { action: LaunchAction::Spawn, port: 4784 });
        assert_eq!(plan_launch(&[probe(4783, ProbeState::Other), probe(4784, ProbeState::Other)]), Launch { action: LaunchAction::None, port: 0 });
        assert_eq!(ports_from(5000.0, Some(3.0)), [5000.0, 5001.0, 5002.0]);
        assert_eq!(health_url(4783), "http://127.0.0.1:4783/api/health");
    }

    #[test]
    fn opens_the_pages_the_web_app_knows() {
        let base = "http://127.0.0.1:4783";
        assert_eq!(target_url(base, &Target::Home), format!("{base}/"));
        assert_eq!(target_url(base, &Target::New), format!("{base}/?new=1"));
        assert_eq!(target_url(base, &Target::Sessions), format!("{base}/?sessions=1"));
        assert_eq!(target_url(base, &Target::Prompt { text: "read src/app.ts & say hi".into() }), format!("{base}/?prompt=read%20src%2Fapp.ts%20%26%20say%20hi"));
        assert_eq!(target_url(base, &Target::Chat { chat_id: "c 1".into() }), format!("{base}/#chat=c%201"));
        assert_eq!(target_url(base, &Target::Room { room_id: "r1".into() }), format!("{base}/#room=r1"));
    }

    #[test]
    fn maps_awui_links_and_refuses_the_rest() {
        assert_eq!(target_from_link("awui://new"), Some(Target::New));
        assert_eq!(target_from_link("awui://sessions"), Some(Target::Sessions));
        assert_eq!(target_from_link("awui://prompt?text=hello%20there"), Some(Target::Prompt { text: "hello there".into() }));
        assert_eq!(target_from_link("awui:///prompt?prompt=hi"), Some(Target::Prompt { text: "hi".into() }));
        assert_eq!(target_from_link("awui://"), Some(Target::Home));
        assert_eq!(target_from_link("awui://prompt"), None);
        assert_eq!(target_from_link("https://example.com/"), None);
        assert_eq!(target_from_link("not a url"), None);
    }

    #[test]
    fn maps_stable_chat_and_room_links_and_refuses_malformed_keys() {
        assert_eq!(target_from_link("awui://chat/pi:9f8e7d6c"), Some(Target::Chat { chat_id: "pi:9f8e7d6c".into() }));
        assert_eq!(target_from_link("awui:///chat/ab12cd34"), Some(Target::Chat { chat_id: "ab12cd34".into() }));
        assert_eq!(target_from_link("awui://room/r1"), Some(Target::Room { room_id: "r1".into() }));
        assert_eq!(target_from_link("awui://chat/bad key"), None);
        assert_eq!(target_from_link("awui://chat/x/y"), None);
        assert_eq!(target_from_link("awui://room/"), None);
        assert_eq!(target_from_link("awui://chat?id=c1"), None);
    }

    #[test]
    fn counts_what_the_title_says_needs_you() {
        assert_eq!(title_count("(2) awui"), 2);
        assert_eq!(title_count("(99+) awui"), 99);
        assert_eq!(title_count("awui"), 0);
        assert_eq!(title_count("awui (2)"), 0);
    }

    #[test]
    fn expands_only_this_accounts_tilde() {
        assert_eq!(expand_home("~", "/home/me"), "/home/me");
        assert_eq!(expand_home("~/state", "/home/me"), "/home/me/state");
        assert_eq!(expand_home("~/", "/home/me"), "/home/me");
        assert_eq!(expand_home("~user/state", "/home/me"), "~user/state");
        assert_eq!(expand_home("/tmp/awui", "/home/me"), "/tmp/awui");
        assert_eq!(expand_home("~/state", "C:\\Users\\me"), "C:\\Users\\me\\state");
    }

    #[test]
    fn reads_notes_field_by_field_and_targets_room_before_chat() {
        let answer = parse_notes(&json!({"now": 42, "notes": [
            {"id":"1", "kind":"done", "chatId":"c1", "sessionId":null, "title":"Fix tests", "body":"All green", "at":1},
            {"id":"2", "kind":"ask", "chatId":"", "roomId":"r1", "title":"Room", "body":"Approve?", "at":2},
            {"id":3, "kind":"done", "chatId":"c2", "title":"bad id", "body":""},
            "junk",
        ]}).to_string()).unwrap();
        assert_eq!(answer.now, 42.0);
        assert_eq!(answer.notes.iter().map(|note| note.id.as_str()).collect::<Vec<_>>(), ["1", "2"]);
        assert_eq!(note_target(&answer.notes[0]), Some(Target::Chat { chat_id: "c1".into() }));
        assert_eq!(note_target(&answer.notes[1]), Some(Target::Room { room_id: "r1".into() }));
        assert_eq!(note_target(&DesktopNote { id: "t".into(), kind: "done".into(), chat_id: "".into(), room_id: None, title: "awui".into(), body: "test".into() }), None);
        assert_eq!(parse_notes("<html>"), None);
        assert_eq!(parse_notes("{\"notes\":[]}"), None);
    }

    #[test]
    fn reads_desktop_background_and_nothing_else() {
        assert_eq!(parse_background("{\"values\":{\"desktopBackground\":false}}"), Some(false));
        assert_eq!(parse_background("{\"values\":{\"desktopBackground\":true}}"), Some(true));
        assert_eq!(parse_background("{\"values\":{}}"), None);
        assert_eq!(parse_background("nope"), None);
    }
}
