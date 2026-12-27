//! Settings → Computers in words: what a linked computer's row, its permission editor and the pairing sheet say, and the
//! small state rules behind them (which tone a status dot takes, when "Ask me first" shows, when a level change must ask,
//! how long a code has left). The native clients draw these; nothing here draws.
//!
//! Times follow the server's own units: a computer's `createdAt` and `lastSeen` are seconds, a code's `expiresAt` is
//! milliseconds. Every function takes "now" from its caller, so the words are the same in a test and on screen.

use awui_client::{Computer, ComputerLevel, ComputerState, GrantPatch};

/// The four levels in the order the pills and the menu list them, weakest first.
pub const LEVELS: [ComputerLevel; 4] = [ComputerLevel::NotAllowed, ComputerLevel::SeeSessions, ComputerLevel::RunAgents, ComputerLevel::FullControl];

/// How long the "just linked" wash stays on a new row, in milliseconds.
pub const JUST_LINKED_MS: f64 = 1200.0;

/// The level as the row's chip says it ("Can run agents").
pub fn level_chip(level: ComputerLevel) -> &'static str {
    match level {
        ComputerLevel::NotAllowed => "Not allowed",
        ComputerLevel::SeeSessions => "Can see sessions",
        ComputerLevel::RunAgents => "Can run agents",
        ComputerLevel::FullControl => "Full control",
    }
}

/// The level as a pill in the editor or the pairing sheet says it ("Run agents").
pub fn level_pill(level: ComputerLevel) -> &'static str {
    match level {
        ComputerLevel::NotAllowed => "Not allowed",
        ComputerLevel::SeeSessions => "See sessions",
        ComputerLevel::RunAgents => "Run agents",
        ComputerLevel::FullControl => "Full control",
    }
}

/// The one-line hint beside a level in the chip's menu.
pub fn level_hint(level: ComputerLevel) -> &'static str {
    match level {
        ComputerLevel::NotAllowed => "Linked, but sees nothing here",
        ComputerLevel::SeeSessions => "Reads the session list and transcripts",
        ComputerLevel::RunAgents => "Opens chats and delegated agents",
        ComputerLevel::FullControl => "Also edits files and opens terminals",
    }
}

/// The most this computer may do on a linked one, as the control lists it: everything that one allows, or less.
/// Doing nothing there is what a pause is for.
pub const LIMITS: [Option<ComputerLevel>; 3] = [None, Some(ComputerLevel::RunAgents), Some(ComputerLevel::SeeSessions)];

/// What that control is called, on the web and here.
pub const LIMIT_LABEL: &str = "Most this computer may do there";

/// A limit as its pill says it.
pub fn limit_pill(limit: Option<ComputerLevel>) -> &'static str {
    limit.map_or("Everything", level_pill)
}

/// Under the control: what the other computer allows, and that only it can allow more.
pub fn limit_hint(computer: &Computer) -> String {
    let name = shown_name(computer);
    match computer.outbound_offer {
        Some(offer) => format!("{name} allows: {}. Choose less to hold this computer's chats and agents back; only {name} can allow more.", level_pill(offer)),
        None => format!("{name} has not said what it allows yet."),
    }
}

/// The index of a level in [`LEVELS`], for the gliding face over the pills.
pub fn level_index(level: ComputerLevel) -> usize {
    LEVELS.iter().position(|l| *l == level).unwrap_or(0)
}

/// The name a row shows: the owner's nickname when one is set, else the name the computer gave itself.
pub fn shown_name(computer: &Computer) -> &str {
    computer.nickname.as_deref().filter(|n| !n.trim().is_empty()).unwrap_or(&computer.name)
}

/// The status dot's meaning. The client picks the colour; the word in the state line carries the same fact, so the dot
/// is never the only sign (WCAG 1.4.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DotTone {
    Online,
    Offline,
    Paused,
    Danger,
}

/// The dot for a computer: a pause wins over the link state, a changed identity wins over everything.
pub fn dot_tone(computer: &Computer) -> DotTone {
    match computer.state {
        ComputerState::IdentityChanged => DotTone::Danger,
        _ if computer.paused => DotTone::Paused,
        ComputerState::Paused => DotTone::Paused,
        ComputerState::Online => DotTone::Online,
        ComputerState::Offline => DotTone::Offline,
    }
}

/// Whether the row's state line and chip are the danger kind: the computer now answers with another key.
pub fn identity_changed(computer: &Computer) -> bool {
    computer.state == ComputerState::IdentityChanged
}

/// How the computer is reached, read from its addresses: a Tailscale address (100.64.0.0/10) says "Tailscale", any
/// other says "this network", none says nothing.
pub fn route_word(addresses: &[String]) -> Option<&'static str> {
    let first = addresses.first()?;
    // "100.101.2.3:4790", "[fd7a::1]:4790" or a bare address: only the IPv4 host part decides Tailscale.
    let host = first.rsplit_once(':').map_or(first.as_str(), |(h, _)| h).trim_matches(['[', ']']);
    let tailscale = host.split('.').map(str::parse::<u8>).collect::<Result<Vec<_>, _>>().ok().is_some_and(|o| o.len() == 4 && o[0] == 100 && (64..128).contains(&o[1]));
    let tailnet_v6 = host.to_ascii_lowercase().starts_with("fd7a:115c:a1e0");
    Some(if tailscale || tailnet_v6 { "Tailscale" } else { "this network" })
}

/// "3 h ago" from seconds: the coarse age a last-seen line needs.
fn seen_ago(seen_s: i64, now_ms: f64) -> String {
    let secs = (now_ms / 1000.0 - seen_s as f64).max(0.0);
    let min = (secs / 60.0).round();
    if min < 1.0 {
        return "just now".into();
    }
    if min < 60.0 {
        return format!("{min} min ago");
    }
    let h = (min / 60.0).round();
    if h < 48.0 {
        return format!("{h} h ago");
    }
    format!("{} days ago", (h / 24.0).round())
}

/// The row's second line: "Online · Tailscale · 2 agents running", "Offline · last seen 3 h ago", "Paused", or the
/// identity warning. `running` is how many of its agents run here now.
pub fn state_line(computer: &Computer, running: usize, now_ms: f64) -> String {
    if identity_changed(computer) {
        return "Identity changed: this is not the computer you linked. Unlink it, then link again.".into();
    }
    let mut parts: Vec<String> = Vec::new();
    match dot_tone(computer) {
        DotTone::Paused => parts.push("Paused".into()),
        DotTone::Online => {
            parts.push("Online".into());
            if let Some(route) = route_word(&computer.addresses) {
                parts.push(capitalise(route));
            }
        }
        _ => {
            parts.push("Offline".into());
            match computer.last_seen {
                Some(seen) => parts.push(format!("last seen {}", seen_ago(seen, now_ms))),
                None => parts.push("not seen yet".into()),
            }
        }
    }
    if running > 0 {
        parts.push(format!("{running} {} running", if running == 1 { "agent" } else { "agents" }));
    }
    parts.join(" · ")
}

fn capitalise(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// The editor's heading: "What Laptop can do on this computer".
pub fn editor_title(name: &str) -> String {
    format!("What {name} can do on this computer")
}

/// The sentence over the folder list, which says what the level reaches and that the folders bound it.
pub fn scope_hint(name: &str, level: ComputerLevel) -> String {
    match level {
        ComputerLevel::NotAllowed => format!("{name} stays linked but cannot see or run anything here."),
        ComputerLevel::SeeSessions => format!("{name} can read the sessions here, in:"),
        ComputerLevel::RunAgents => format!("{name} can open chats and delegated agents here, and read files, in:"),
        ComputerLevel::FullControl => format!("{name} can run agents, edit files and open terminals here, in:"),
    }
}

/// Whether the folder list shows at this level: a computer that is not allowed anything has no folders to choose.
pub fn shows_folders(level: ComputerLevel) -> bool {
    level != ComputerLevel::NotAllowed
}

/// "Ask me first" shows only at Full control, the one level that can edit files and open terminals.
pub fn shows_ask_first(level: ComputerLevel) -> bool {
    level == ComputerLevel::FullControl
}

/// The hint under "Ask me first".
pub fn ask_first_hint(name: &str) -> String {
    format!("Before {name} edits files or opens a terminal here.")
}

/// What a level change asks first, when it would leave running agents above their new level: "Laptop has 2 agents
/// running here. They keep running; new ones need Run agents." `None` when the change needs no question.
pub fn downgrade_question(name: &str, from: ComputerLevel, to: ComputerLevel, running: usize) -> Option<String> {
    let below_run = level_index(to) < level_index(ComputerLevel::RunAgents);
    if running == 0 || !below_run || level_index(to) >= level_index(from) {
        return None;
    }
    Some(format!("{name} has {running} {} running here. They keep running; new ones need Run agents.", if running == 1 { "agent" } else { "agents" }))
}

/// The unlink dialog's question and its sentence.
pub fn unlink_question(name: &str) -> (String, String) {
    (format!("Unlink {name}?"), "It will stop seeing this computer, and this computer stops seeing it. Its running agents here keep running.".to_string())
}

/// The patch a level pill sends. Leaving Full control also clears "Ask me first", which only that level shows.
pub fn level_patch(to: ComputerLevel) -> GrantPatch {
    GrantPatch { level: Some(to), ask_first: (!shows_ask_first(to)).then_some(false), ..GrantPatch::default() }
}

/// The patch that removes one folder from the grant.
pub fn without_folder(folders: &[String], folder: &str) -> GrantPatch {
    GrantPatch { folders: Some(folders.iter().filter(|f| f.as_str() != folder).cloned().collect()), ..GrantPatch::default() }
}

/// The patch that adds a folder, or `None` when it is already granted or blank.
pub fn with_folder(folders: &[String], folder: &str) -> Option<GrantPatch> {
    let folder = folder.trim();
    if folder.is_empty() || folders.iter().any(|f| f == folder) {
        return None;
    }
    let mut next = folders.to_vec();
    next.push(folder.to_string());
    Some(GrantPatch { folders: Some(next), ..GrantPatch::default() })
}

/// The four words, as the "This computer" card prints them.
pub fn words_line(words: &[String]) -> String {
    words.join(" · ")
}

/// The fingerprint as hex in groups of four, for the Advanced fold.
pub fn grouped_hex(hex: &str) -> String {
    hex.as_bytes().chunks(4).filter_map(|c| std::str::from_utf8(c).ok()).collect::<Vec<_>>().join(" ")
}

/// The choices for "Reachable on", and which one the setting is: Tailscale, this network, or an address typed in
/// config.yml (shown as itself, not offered as a pill to pick).
pub const REACHABLE: [&str; 2] = ["Tailscale", "This network"];

/// The pill the setting picks: 0 Tailscale (the default), 1 this network, `None` for an explicit address.
pub fn reachable_index(reachable_on: Option<&str>) -> Option<usize> {
    match reachable_on.map(str::trim) {
        None | Some("") | Some("tailscale") => Some(0),
        Some("network") => Some(1),
        Some(_) => None,
    }
}

/// The value config.yml takes for a pill.
pub fn reachable_value(index: usize) -> &'static str {
    if index == 1 { "network" } else { "tailscale" }
}

/// The pairing sheet's three ways in.
pub const PAIRING_TABS: [&str; 3] = ["Show a code", "Enter a code", "Nearby"];

/// "Expires in 9:42", counting down to "This code has expired"; `expires_at_ms` is the server's milliseconds.
pub fn expiry_words(expires_at_ms: i64, now_ms: f64) -> String {
    let left = ((expires_at_ms as f64 - now_ms) / 1000.0).floor();
    if left <= 0.0 {
        return "This code has expired".into();
    }
    let left = left as i64;
    if left >= 3600 {
        return format!("Expires in {}:{:02}:{:02}", left / 3600, (left % 3600) / 60, left % 60);
    }
    format!("Expires in {}:{:02}", left / 60, left % 60)
}

/// A long code cut in its middle so both ends stay readable: "awui-link:1:Q2h4…kP0".
pub fn middle_cut(code: &str, keep: usize) -> String {
    let chars: Vec<char> = code.chars().collect();
    if chars.len() <= keep + 1 {
        return code.to_string();
    }
    let tail = (keep / 4).max(3);
    let head = keep.saturating_sub(tail);
    format!("{}…{}", chars[..head].iter().collect::<String>(), chars[chars.len() - tail..].iter().collect::<String>())
}

/// Why a pasted code cannot be sent yet, before asking the server; `None` when it looks like a code.
pub fn code_issue(text: &str) -> Option<&'static str> {
    let code = text.trim();
    if code.is_empty() {
        return Some("Paste the code from the other computer");
    }
    if !code.starts_with("awui-link:") {
        return Some("That is not an awui linking code: it starts with awui-link:");
    }
    None
}

/// A link refusal in the sheet's words, from the server's error code; `name` is the other computer when known.
pub fn link_error(code: &str, message: &str, name: Option<&str>) -> String {
    let other = name.unwrap_or("the other computer");
    match code {
        "code_expired" => format!("This code has expired: make a new one on {other}."),
        "link_refused" => format!("{} refused this code, or it was already used: make a new one.", capitalise(other)),
        "invalid_code" => "This code is not complete: copy all of it again.".into(),
        "identity_changed" => format!("{} answered with a different identity than the code names. Do not link it.", capitalise(other)),
        "already_linked" => message.to_string(),
        "link_offline" => "Linking is off on this computer: turn on Linking above.".into(),
        "computer_offline" | "link_call_timeout" => format!("Can't reach {other} at any address it gave: is Tailscale on?"),
        _ => message.to_string(),
    }
}

/// The progress line while a code is redeemed: first reaching the address, then checking the key.
pub fn link_progress(name: Option<&str>, address: Option<&str>, checking: bool) -> String {
    if checking {
        return "Checking identity…".into();
    }
    match (name, address) {
        (Some(n), Some(a)) => format!("Reaching {n} at {a}…"),
        (Some(n), None) => format!("Reaching {n}…"),
        _ => "Reaching the other computer…".into(),
    }
}

/// The wash on a row that just arrived: 1 at the moment it linked, fading to 0 over [`JUST_LINKED_MS`].
pub fn just_linked(arrived_ms: f64, now_ms: f64) -> f32 {
    let t = ((now_ms - arrived_ms) / JUST_LINKED_MS).clamp(0.0, 1.0);
    (1.0 - t) as f32
}

/// The empty list's hint.
pub const EMPTY_HINT: &str = "No computers yet: link one to see its sessions here and run agents on it.";

/// The web's "Ask-first approvals" block: its name, the description under it, and the empty line.
pub const APPROVALS_LABEL: &str = "Ask-first approvals";
pub const APPROVALS_HINT: &str = "A linked computer's requests that this computer's grant set to ask: approve or deny. Unanswered requests expire.";
pub const NOTHING_ASKING: &str = "Nothing is asking.";

/// One approval's remaining time, in the web's largest whole unit: "12m left", "9s left", or "expired".
/// An approval the server sent with no expiry reads as no words at all.
pub fn time_left(expires_at_ms: Option<i64>, now_ms: f64) -> String {
    let Some(expires_at_ms) = expires_at_ms else { return String::new() };
    let ms = expires_at_ms as f64 - now_ms;
    if ms <= 0.0 {
        return "expired".to_string();
    }
    let minutes = (ms / 60_000.0).floor() as i64;
    if minutes >= 1 { format!("{minutes}m left") } else { format!("{}s left", (ms / 1000.0).floor() as i64) }
}

/// One approval's line: who asked, what it asks for (its summary, else its capability, else its method), and the time left.
pub fn approval_words(approval: &awui_client::PendingApproval, now_ms: f64) -> String {
    let computer = approval.computer.as_deref().unwrap_or("A linked computer");
    let what = approval.summary.as_deref().or(approval.capability.as_deref()).or(approval.method.as_deref()).unwrap_or_default();
    let left = time_left(approval.expires_at, now_ms);
    match (what.is_empty(), left.is_empty()) {
        (true, true) => computer.to_string(),
        (true, false) => format!("{computer} · {left}"),
        (false, true) => format!("{computer}: {what}"),
        (false, false) => format!("{computer}: {what} · {left}"),
    }
}

/// The line while Nearby searches.
pub const NEARBY_SEARCHING: &str = "Looking on Tailscale and this network";

/// What the joiner reads after asking a nearby computer: compare the words there.
pub fn nearby_check(name: &str) -> String {
    format!("Check that {name} shows the same words, then approve there.")
}

// Remote sessions (the plan's G4 to G7): the words a session that lives on another computer carries wherever it is drawn,
// the sidebar's age slot, the chat's header chip and link banner, a delegated run's computer and the start screen's target.

/// How long the "Back online" banner stays before it leaves, in milliseconds.
pub const BACK_ONLINE_MS: f64 = 1500.0;

/// How long a lost link waits before the banner offers Retry: the 30 s backoff step.
pub const RETRY_AFTER_MS: f64 = 30_000.0;

/// The sidebar row's age slot once a computer is linked: "Desk · 17m". An offline computer reads "Desk offline" in place of
/// the age; a row with no age yet is just the hostname.
pub fn age_slot(host: &str, age: &str, online: bool) -> String {
    if !online {
        return format!("{host} offline");
    }
    if age.is_empty() { host.to_string() } else { format!("{host} · {age}") }
}

/// Whether a session's computer is reachable now, for its row and its chat.
pub fn info_online(info: &awui_client::ComputerInfo) -> bool {
    matches!(info.state, ComputerState::Online)
}

/// The chip after a remote chat's title, and the tail its accessible label gains: "on Desk".
pub fn on_computer(name: &str) -> String {
    format!("on {name}")
}

/// A remote chat as its snapshot tells it (`computer`, `readOnly`, `link` from the proxy): which computer, whether the
/// link is up, and whether this computer may write to it.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteChat {
    pub id: String,
    pub name: String,
    pub online: bool,
    pub reconnecting: bool,
    pub read_only: bool,
    /// The last update the link carried, in milliseconds; `None` before any.
    pub last_update_ms: Option<f64>,
}

/// The remote side of a chat snapshot, or `None` for a chat on this computer.
pub fn remote_chat(snapshot: &serde_json::Value) -> Option<RemoteChat> {
    use serde_json::Value;
    let computer = snapshot.get("computer").filter(|c| c.is_object())?;
    let name = computer.get("name").and_then(Value::as_str).filter(|n| !n.trim().is_empty()).unwrap_or("Linked computer").to_string();
    let id = computer.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
    let state_online = computer.get("state").and_then(Value::as_str).is_none_or(|s| s == "online");
    let link = snapshot.get("link");
    let online = link.and_then(|l| l.get("online")).and_then(Value::as_bool).unwrap_or(state_online);
    let reconnecting = link.and_then(|l| l.get("reconnecting")).and_then(Value::as_bool).unwrap_or(false) && !online;
    let last_update_ms = link.and_then(|l| l.get("lastUpdateAt")).and_then(Value::as_f64).filter(|ms| *ms > 0.0);
    let read_only = snapshot.get("readOnly").and_then(Value::as_bool).unwrap_or(false) || !online;
    Some(RemoteChat { id, name, online, reconnecting, read_only, last_update_ms })
}

/// Target data only: catalog-get's grant-filtered project and harness names plus the
/// session config a target publishes. Remote starts never read the caller's catalog.
#[derive(Debug, Clone)]
pub struct LinkedCatalog {
    pub harness: String,
    pub workspace: awui_client::Workspace,
    pub models: Vec<awui_client::ModelInfo>,
    pub model: Option<String>,
    pub thinking_level: Option<String>,
    pub thinking_levels: Vec<String>,
    pub permission: Option<String>,
    pub permission_modes: Vec<awui_client::PermissionMode>,
}
impl LinkedCatalog {
    pub fn from_answer(answer: &awui_client::RemoteCatalogResponse, harness: Option<&str>) -> Result<Self, String> {
        let h = answer.harnesses.iter().find(|h| Some(h.id.as_str()) == harness).or_else(|| answer.harnesses.iter().find(|h| h.available)).ok_or("The computer offers no harness to start with")?;
        let workspace = answer.folders.first().ok_or("The computer grants no projects in which to start")?;
        Ok(Self { harness: h.id.clone(), workspace: awui_client::Workspace { id: workspace.id.clone(), name: workspace.name.clone(), path: workspace.path.clone(), direnv: None }, models: h.models.iter().map(|model| awui_client::ModelInfo { key: format!("{}/{}",model.provider,model.key), provider: model.provider.clone(), id: model.key.clone(), name: model.name.clone(), provider_name: None, reasoning: None, vision: None, levels: model.levels.clone(), favorite: None, custom: None }).collect(), model: None, thinking_level: None, thinking_levels: h.thinking_levels.clone(), permission: h.permission_modes.first().cloned(), permission_modes: h.permission_modes.iter().map(|mode| awui_client::PermissionMode { id: mode.clone(), label: mode.clone(), description: String::new(), caution: None, is_default: None }).collect() })
    }
}

/// A reconnect's fresh saved history is a successful read, not proof that the socket is live.
/// Only the proxy clears the banner on a subsequent live snapshot; never manufacture Back online from one GET.
pub fn remote_history(value: &mut serde_json::Value) {
    value["link"] = serde_json::json!({"online": false, "reconnecting": false, "lastUpdateAt": 0});
    value["readOnly"] = serde_json::Value::Bool(true);
}

/// The banner's kind: the link is being re-made, the computer is gone, it came back, or it lets this computer only read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BannerKind {
    Reconnecting,
    Offline,
    BackOnline,
    ReadOnly,
}

/// What the banner over a remote chat says, and whether it offers Retry.
#[derive(Debug, Clone, PartialEq)]
pub struct Banner {
    pub kind: BannerKind,
    pub text: String,
    pub retry: bool,
}

/// "14:02" from milliseconds and the caller's zone offset.
fn clock(ms: f64, offset_ms: f64) -> String {
    let minutes = ((ms + offset_ms) / 60_000.0).floor() as i64;
    let day = minutes.rem_euclid(24 * 60);
    format!("{:02}:{:02}", day / 60, day % 60)
}

/// The banner for a remote chat, or none while its link is plainly up. `lost_at` is when this window saw the link drop
/// (Retry waits out [`RETRY_AFTER_MS`] from it), `back_at` when it saw it return (the "Back online" bar holds for
/// [`BACK_ONLINE_MS`]).
pub fn banner(chat: &RemoteChat, lost_at: Option<f64>, back_at: Option<f64>, now_ms: f64, offset_ms: f64) -> Option<Banner> {
    let retry = lost_at.is_some_and(|at| now_ms - at >= RETRY_AFTER_MS);
    if !chat.online && chat.reconnecting {
        return Some(Banner { kind: BannerKind::Reconnecting, text: format!("Reconnecting to {}…", chat.name), retry });
    }
    if !chat.online {
        let text = match chat.last_update_ms {
            Some(ms) => format!("{} is offline · last update {}", chat.name, clock(ms, offset_ms)),
            None => format!("{} is offline · showing its saved history", chat.name),
        };
        return Some(Banner { kind: BannerKind::Offline, text, retry: true });
    }
    if back_at.is_some_and(|at| now_ms - at < BACK_ONLINE_MS) {
        return Some(Banner { kind: BannerKind::BackOnline, text: format!("Back online · {}", chat.name), retry: false });
    }
    if chat.read_only {
        return Some(Banner { kind: BannerKind::ReadOnly, text: format!("Read only: {} shares this chat to read, not to write", chat.name), retry: false });
    }
    None
}

/// A delegated run's link, for its row's glyph and second line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RunLink {
    /// Running or settled with the link up.
    #[default]
    Live,
    /// The link dropped while the run was going: it waits for the computer.
    Waiting,
    /// The computer went away and the run settled Interrupted.
    Lost,
}

/// A delegated run's second line, shown only when its link is not plain: "Waiting for Desk · reconnecting".
pub fn run_line(name: &str, link: RunLink) -> Option<String> {
    match link {
        RunLink::Live => None,
        RunLink::Waiting => Some(format!("Waiting for {name} · reconnecting")),
        RunLink::Lost => Some(format!("{name} went offline")),
    }
}

/// The start screen's target chip: "This computer", or the chosen computer's name.
pub fn target_label(chosen: Option<&Computer>) -> String {
    chosen.map_or_else(|| "This computer".to_string(), |c| shown_name(c).to_string())
}

/// Why a computer cannot be picked as a start target, or `None` when it can: it must be online and not paused.
pub fn target_refusal(computer: &Computer) -> Option<&'static str> {
    // Starting a chat runs on the other computer, so its grant to us (outbound) decides;
    // its inbound grant says what it may do here and is unrelated.
    if !matches!(computer.outbound_grant.level, ComputerLevel::RunAgents | ComputerLevel::FullControl) { return Some("no chat permission"); }
    match dot_tone(computer) {
        DotTone::Online => None,
        DotTone::Paused => Some("paused"),
        DotTone::Danger => Some("identity changed"),
        DotTone::Offline => Some("offline"),
    }
}

/// The state word beside a computer in the target menu: "Online", or the reason it is disabled.
pub fn target_note(computer: &Computer) -> String {
    target_refusal(computer).map_or_else(|| "Online".to_string(), str::to_string)
}

/// The context panel's top line for a chat's computer: "Desk · Online", "Desk · Offline", or just this computer's name.
pub fn panel_line(name: &str, online: Option<bool>) -> String {
    match online {
        Some(true) => format!("{name} · Online"),
        Some(false) => format!("{name} · Offline"),
        None => name.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use awui_client::ComputerGrant;

    #[test]
    fn a_old_history_read_stays_offline_and_replay_starts_over() {
        let mut value = serde_json::json!({"computer":{"id":"d","name":"Desk","state":"online"},"readOnly":false,"link":{"online":true,"lastUpdateAt":40},"lastEventId":83});
        value["lastEventId"] = serde_json::Value::from(0);
        remote_history(&mut value);
        let chat = remote_chat(&value).expect("linked chat");
        assert!(!chat.online && !chat.reconnecting);
        assert_eq!(banner(&chat, None, None, 0.0, 0.0).map(|banner| banner.kind), Some(BannerKind::Offline));
    }

    #[test]
    fn a_remote_row_names_its_computer_in_the_age_slot() {
        assert_eq!(age_slot("Desk", "17m", true), "Desk · 17m");
        assert_eq!(age_slot("Desk", "", true), "Desk");
        assert_eq!(age_slot("Desk", "17m", false), "Desk offline");
        assert_eq!(on_computer("Desk"), "on Desk");
    }

    #[test]
    fn an_approval_reads_who_summary_and_the_time_left() {
        let now = 1_700_000_000_000.0;
        let approval = |computer: Option<&str>, summary: Option<&str>, capability: Option<&str>, expires: Option<i64>| awui_client::PendingApproval {
            id: "ask-1".into(),
            computer: computer.map(str::to_string),
            summary: summary.map(str::to_string),
            capability: capability.map(str::to_string),
            expires_at: expires,
            ..Default::default()
        };
        assert_eq!(time_left(Some(now as i64 + 12 * 60_000), now), "12m left");
        assert_eq!(time_left(Some(now as i64 + 9_500), now), "9s left");
        assert_eq!(time_left(Some(now as i64 - 1), now), "expired");
        assert_eq!(time_left(None, now), "");
        assert_eq!(approval_words(&approval(Some("Laptop"), Some("run a command"), None, Some(now as i64 + 60_000)), now), "Laptop: run a command · 1m left");
        assert_eq!(approval_words(&approval(None, None, Some("terminal"), None), now), "A linked computer: terminal");
        assert_eq!(approval_words(&approval(None, None, None, Some(now as i64 - 1)), now), "A linked computer · expired");
    }

    #[test]
    fn a_snapshot_tells_a_remote_chat_and_its_link() {
        assert_eq!(remote_chat(&serde_json::json!({"chatId":"c"})), None);
        let live = remote_chat(&serde_json::json!({"computer":{"id":"d1","name":"Desk","state":"online"},"link":{"online":true,"lastUpdateAt":0}})).unwrap();
        assert!(live.online && !live.read_only && !live.reconnecting);
        assert_eq!(live.last_update_ms, None);
        let lost = remote_chat(&serde_json::json!({"computer":{"id":"d1","name":"Desk","state":"offline"},"readOnly":true,"link":{"online":false,"reconnecting":true,"lastUpdateAt":1000}})).unwrap();
        assert!(!lost.online && lost.read_only && lost.reconnecting);
    }

    #[test]
    fn the_banner_follows_the_link() {
        let chat = |online: bool, reconnecting: bool, read_only: bool| RemoteChat { id: "d1".into(), name: "Desk".into(), online, reconnecting, read_only, last_update_ms: Some(14.0 * 3_600_000.0 + 2.0 * 60_000.0) };
        assert_eq!(banner(&chat(true, false, false), None, None, 0.0, 0.0), None);
        let b = banner(&chat(false, true, true), Some(0.0), None, 10_000.0, 0.0).unwrap();
        assert_eq!((b.kind, b.text.as_str(), b.retry), (BannerKind::Reconnecting, "Reconnecting to Desk…", false));
        assert!(banner(&chat(false, true, true), Some(0.0), None, 30_000.0, 0.0).unwrap().retry);
        assert_eq!(banner(&chat(false, false, true), None, None, 0.0, 0.0).unwrap().text, "Desk is offline · last update 14:02");
        assert_eq!(banner(&chat(true, false, false), None, Some(0.0), 1000.0, 0.0).unwrap().kind, BannerKind::BackOnline);
        assert_eq!(banner(&chat(true, false, false), None, Some(0.0), 1600.0, 0.0), None);
        assert_eq!(banner(&chat(true, false, true), None, None, 0.0, 0.0).unwrap().kind, BannerKind::ReadOnly);
    }

    #[test]
    fn a_delegated_run_and_the_start_target_say_where() {
        assert_eq!(run_line("Desk", RunLink::Live), None);
        assert_eq!(run_line("Desk", RunLink::Waiting).as_deref(), Some("Waiting for Desk · reconnecting"));
        assert_eq!(run_line("Desk", RunLink::Lost).as_deref(), Some("Desk went offline"));
        assert_eq!(target_label(None), "This computer");
        let online = computer(ComputerState::Online, false, None, &[]);
        assert_eq!((target_label(Some(&online)), target_note(&online)), ("Laptop".to_string(), "Online".to_string()));
        assert_eq!(target_refusal(&computer(ComputerState::Offline, false, None, &[])), Some("offline"));
        assert_eq!(target_refusal(&computer(ComputerState::Online, true, None, &[])), Some("paused"));
        let mut inbound_only = computer(ComputerState::Online, false, None, &[]);
        inbound_only.grant.level = ComputerLevel::FullControl;
        inbound_only.outbound_grant.level = ComputerLevel::SeeSessions;
        assert_eq!(target_refusal(&inbound_only), Some("no chat permission"));
        let mut outbound_only = computer(ComputerState::Online, false, None, &[]);
        outbound_only.grant.level = ComputerLevel::SeeSessions;
        outbound_only.outbound_grant.level = ComputerLevel::RunAgents;
        assert_eq!(target_refusal(&outbound_only), None);
        assert_eq!(panel_line("Desk", Some(false)), "Desk · Offline");
        assert_eq!(panel_line("arch", None), "arch");
    }

    fn computer(state: ComputerState, paused: bool, last_seen: Option<i64>, addresses: &[&str]) -> Computer {
        Computer {
            id: "a1b2c3d4".into(),
            name: "Laptop".into(),
            nickname: None,
            state,
            grant: ComputerGrant { level: ComputerLevel::RunAgents, folders: vec!["~/code".into()], ..ComputerGrant::default() },
            outbound_grant: ComputerGrant { level: ComputerLevel::RunAgents, folders: vec!["~/code".into()], ..ComputerGrant::default() },
            outbound_offer: Some(ComputerLevel::RunAgents),
            outbound_limit: None,
            paused,
            created_at: 1_700_000_000,
            last_seen,
            addresses: addresses.iter().map(|a| a.to_string()).collect(),
            extra: Default::default(),
        }
    }

    const NOW: f64 = 1_700_010_800_000.0; // three hours after created_at, in ms.

    #[test]
    fn a_limit_says_what_the_other_computer_allows() {
        assert_eq!(LIMITS.map(limit_pill), ["Everything", "Run agents", "See sessions"]);
        let mut desk = computer(ComputerState::Online, false, None, &[]);
        assert_eq!(limit_hint(&desk), "Laptop allows: Run agents. Choose less to hold this computer's chats and agents back; only Laptop can allow more.");
        desk.outbound_offer = None;
        assert_eq!(limit_hint(&desk), "Laptop has not said what it allows yet.");
    }

    #[test]
    fn the_state_line_reads_as_the_plan_draws_it() {
        let online = computer(ComputerState::Online, false, Some(1_700_010_800), &["100.64.0.7:4790"]);
        assert_eq!(state_line(&online, 2, NOW), "Online · Tailscale · 2 agents running");
        assert_eq!(state_line(&online, 1, NOW), "Online · Tailscale · 1 agent running");
        let lan = computer(ComputerState::Online, false, None, &["192.168.1.20:4790"]);
        assert_eq!(state_line(&lan, 0, NOW), "Online · This network");
        let offline = computer(ComputerState::Offline, false, Some(1_700_000_000), &[]);
        assert_eq!(state_line(&offline, 0, NOW), "Offline · last seen 3 h ago");
        let never = computer(ComputerState::Offline, false, None, &[]);
        assert_eq!(state_line(&never, 0, NOW), "Offline · not seen yet");
        let paused = computer(ComputerState::Online, true, None, &[]);
        assert_eq!(state_line(&paused, 0, NOW), "Paused");
        let changed = computer(ComputerState::IdentityChanged, true, None, &[]);
        assert!(state_line(&changed, 3, NOW).starts_with("Identity changed"));
    }

    #[test]
    fn the_dot_puts_identity_over_pause_over_link_state() {
        assert_eq!(dot_tone(&computer(ComputerState::IdentityChanged, true, None, &[])), DotTone::Danger);
        assert_eq!(dot_tone(&computer(ComputerState::Online, true, None, &[])), DotTone::Paused);
        assert_eq!(dot_tone(&computer(ComputerState::Online, false, None, &[])), DotTone::Online);
        assert_eq!(dot_tone(&computer(ComputerState::Offline, false, None, &[])), DotTone::Offline);
    }

    #[test]
    fn a_tailscale_address_is_told_from_a_lan_one() {
        assert_eq!(route_word(&["100.127.255.1".into()]), Some("Tailscale"));
        assert_eq!(route_word(&["100.128.0.1:1".into()]), Some("this network"));
        assert_eq!(route_word(&["[fd7a:115c:a1e0::1]:4790".into()]), Some("Tailscale"));
        assert_eq!(route_word(&[]), None);
    }

    #[test]
    fn ask_first_and_folders_follow_the_level() {
        assert!(shows_ask_first(ComputerLevel::FullControl));
        assert!(!shows_ask_first(ComputerLevel::RunAgents));
        assert!(!shows_folders(ComputerLevel::NotAllowed));
        assert_eq!(level_patch(ComputerLevel::RunAgents).ask_first, Some(false));
        assert_eq!(level_patch(ComputerLevel::FullControl).ask_first, None);
        assert_eq!(level_index(ComputerLevel::FullControl), 3);
    }

    #[test]
    fn a_downgrade_under_running_agents_asks_and_nothing_else_does() {
        let q = downgrade_question("Laptop", ComputerLevel::RunAgents, ComputerLevel::SeeSessions, 2).unwrap();
        assert_eq!(q, "Laptop has 2 agents running here. They keep running; new ones need Run agents.");
        assert_eq!(downgrade_question("Laptop", ComputerLevel::RunAgents, ComputerLevel::SeeSessions, 0), None);
        assert_eq!(downgrade_question("Laptop", ComputerLevel::FullControl, ComputerLevel::RunAgents, 2), None);
        assert_eq!(downgrade_question("Laptop", ComputerLevel::SeeSessions, ComputerLevel::RunAgents, 2), None);
    }

    #[test]
    fn folders_are_added_once_and_removed_by_name() {
        let folders = vec!["~/code".to_string(), "~/src/awui".to_string()];
        assert_eq!(without_folder(&folders, "~/code").folders, Some(vec!["~/src/awui".to_string()]));
        assert_eq!(with_folder(&folders, " ~/code "), None);
        assert_eq!(with_folder(&folders, ""), None);
        assert_eq!(with_folder(&folders, "~/lab").and_then(|p| p.folders).map(|f| f.len()), Some(3));
    }

    #[test]
    fn the_code_counts_down_and_cuts_in_its_middle() {
        assert_eq!(expiry_words(1_000_000 + 582_000, 1_000_000.0), "Expires in 9:42");
        assert_eq!(expiry_words(1_000_000 + 3_725_000, 1_000_000.0), "Expires in 1:02:05");
        assert_eq!(expiry_words(1_000_000, 1_000_000.0), "This code has expired");
        assert_eq!(middle_cut("awui-link:1:Q2h4abcdefghijklmnopkP0", 16), "awui-link:1:…pkP0");
        assert_eq!(middle_cut("short", 16), "short");
    }

    #[test]
    fn a_pasted_code_and_a_refusal_say_why() {
        assert_eq!(code_issue("  "), Some("Paste the code from the other computer"));
        assert!(code_issue("hello").unwrap().contains("awui-link:"));
        assert_eq!(code_issue("awui-link:1:abc"), None);
        assert_eq!(link_error("code_expired", "", Some("Desk")), "This code has expired: make a new one on Desk.");
        assert_eq!(link_error("computer_offline", "", Some("Desk")), "Can't reach Desk at any address it gave: is Tailscale on?");
        assert_eq!(link_error("other", "As the server said", None), "As the server said");
        assert_eq!(link_progress(Some("Desk"), Some("100.64.0.7"), false), "Reaching Desk at 100.64.0.7…");
        assert_eq!(link_progress(None, None, true), "Checking identity…");
    }

    #[test]
    fn reachable_on_maps_both_ways_and_an_address_is_its_own() {
        assert_eq!(reachable_index(None), Some(0));
        assert_eq!(reachable_index(Some("network")), Some(1));
        assert_eq!(reachable_index(Some("100.64.0.7:4790")), None);
        assert_eq!(reachable_value(1), "network");
    }

    #[test]
    fn the_wash_fades_over_its_time_and_names_prefer_the_nickname() {
        assert_eq!(just_linked(0.0, 0.0), 1.0);
        assert!((just_linked(0.0, 600.0) - 0.5).abs() < 1e-6);
        assert_eq!(just_linked(0.0, 5000.0), 0.0);
        let mut c = computer(ComputerState::Online, false, None, &[]);
        assert_eq!(shown_name(&c), "Laptop");
        c.nickname = Some("Work laptop".into());
        assert_eq!(shown_name(&c), "Work laptop");
        assert_eq!(words_line(&["amber".into(), "otter".into()]), "amber · otter");
        assert_eq!(grouped_hex("a1b2c3d4e5"), "a1b2 c3d4 e5");
    }
}
