//! The Settings dialog (`SettingsDialog.tsx`, `settings.css`): a room nearly the window (up to 1240 wide and
//! `min(100dvh - 230, 880)` high, the web's outer bounds), a header with the name and a close button, a 240 px rail
//! of sections whose open face glides between rows on the spring, one centred column per section (its name at 17 px
//! over a 12 px-radius card of 64 px rows), and one Save bar under both.
//!
//! A row is the setting's name (14 / 500) and its hint (12.5, muted) on the left and its control on the right: a switch, a
//! segmented choice, or a plain value. The window's own settings (colour scheme, reduced motion) act at once. The server's
//! (agents, tool cards, listening address, folders) edit a `SettingsDraft` that Save sends through `PUT /api/settings` as only
//! the keys that changed; the server's refusal is shown in the Save bar and the draft stays as typed. A window with no server
//! draws a sample draft, and Save says there is nothing to save to.

use awui_view::open_chats::OpenChatsPlace;
use awui_view::settings::{SettingsDraft, SettingsView};
use awui_client::{ApiError, HarnessStatus, ServerSettings};
use rune::{Color, El, ScrollSpec, TextEdit, TextStyle, Transition, col, el, row, text};
use rune_kit::{TextArea, TextInput};

use crate::icons::Glyph;
use crate::theme::{self, Theme};
use crate::ui::{icon, icon_button, icons};
use crate::State;

const RAIL_W: f32 = 240.0;
const ITEM_H: f32 = 36.0;
const ITEM_GAP: f32 = 2.0;
const ROW_H: f32 = 64.0;

/// Sections in the rail's order, as the web's (`SettingsDialog.tsx`'s SECTIONS).
const SECTIONS: &[(&str, &str, Glyph)] = &[
    ("device", "This device", icons::SCREEN),
    ("look", "Appearance", icons::PALETTE),
    ("layout", "Layout", icons::SIDEBAR),
    ("tools", "Tool cards", icons::TOOL),
    ("memory", "Memory", icons::STASH),
    ("voice", "Voice", icons::MIC),
    ("fallbacks", "Fallbacks", icons::REFRESH),
    ("agents", "Agents", icons::AGENTS),
    ("acp", "ACP agents", icons::LINK),
    ("connectors", "Connectors", icons::LINK),
    ("network", "Network and sign-in", icons::GLOBE),
    ("computers", "Computers", icons::MONITOR),
    ("access", "Folders and access", icons::FOLDER),
    ("awui", "Awui harness", icons::SPARK),
    ("desktop", "Desktop app", icons::SCREEN),
    ("invites", "Invitations", icons::SHIELD),
];

/// A section's rail index by its id, so scenes and tests open one without counting the list.
pub(crate) fn section_at(key: &str) -> usize {
    SECTIONS.iter().position(|(id, _, _)| *id == key).unwrap_or(0)
}

/// Restore the last valid named rail section. The web keeps the same per-browser key.
pub(crate) fn restore_section(s: &mut State) {
    if let Some(key) = s.prefs.value("settingsSection").as_str() {
        s.settings.section = SECTIONS.iter().position(|(id, _, _)| *id == key).unwrap_or(0);
    }
}

/// What the dialog keeps: whether it is open, the section, and the server's settings as a draft being edited. The
/// window's own switches (This device) live in the device's prefs beside its per-tab state, never here.
#[derive(Clone, Debug)]
pub struct SettingsState {
    pub open: bool,
    pub section: usize,
    /// The phone's one-pane switch (`settings-dialog.is-detail` on the web): at 640 px and below
    /// the rail is the list and the open section is the detail, with a Back row returning to it.
    pub detail: bool,
    pub search: TextEdit,
    pub light: bool,
    /// The server's settings and the edits over them; `None` until read (or with no server, where the sample stands in).
    pub draft: Option<SettingsDraft>,
    /// A read that failed, shown in place of the server's sections.
    pub load_error: Option<String>,
    /// The Save bar's answer: set when a save lands, cleared by the next change.
    pub saved: bool,
    pub saving: bool,
    /// The server's refusal of the last save, in its own words.
    pub refusal: Option<String>,
    /// A saved setting that waits for a restart, in the Save bar's words.
    pub restart_note: Option<String>,
    /// The typed values, kept as edit buffers (caret, selection, undo) and copied into the draft on every change.
    pub fields: Fields,
    /// Each built-in harness's launch as typed (Settings → Agents' gear), in the server's order.
    pub launches: Vec<crate::launch_ui::LaunchEdit>,
    /// The harness whose launch editor is open under its row.
    pub launch_open: Option<String>,
    /// config.yml's instances as typed, and the form that adds one.
    pub instances: Vec<crate::instances_ui::InstanceEdit>,
    /// Delegation roles' text fields, and which role's card is unfurled.
    pub roles: Vec<crate::roles_ui::RoleEdit>,
    /// Last role removed before Save: an indexed local draft and its position for Undo.
    pub role_removed: Option<(usize, awui_client::DelegationRoleSettings, crate::roles_ui::RoleEdit)>,
    /// Shared agent profiles' text fields, replaced whole on Save (`profiles_ui`).
    pub profiles: Vec<crate::profiles_ui::ProfileEdit>,
    pub role_open: Option<usize>,
    pub add: crate::instances_ui::AddForm,
    /// A buffer for a keystroke that arrives after its field went away.
    pub spare: TextEdit,
    /// Harness model choices only while Settings is open. A saved unknown model stays visible.
    pub fallback: crate::fallback_settings_ui::FallbackEditState,
    pub role_models: std::collections::BTreeMap<String, Result<Vec<String>, String>>,
    /// Models left to read so several fallback rows never lose their request behind one busy channel.
    pub role_models_pending: std::collections::VecDeque<String>,
    pub role_models_loading: bool,
    /// The tool-card Test: running, and its last answer (or why it could not ask).
    pub probing: bool,
    pub probe: Option<Result<awui_client::NormalizerProbe, String>>,
    /// A server-filtered connector read; never configuration text, arguments, env or headers.
    pub mcp: Option<awui_view::mcp_inventory::McpInventory>,
    pub mcp_error: Option<String>,
    /// The harness a Check again is out for, and the last ask's failure for its row.
    pub checking: Option<String>,
    pub check_error: Option<(String, String)>,
    /// Settings → ACP agents: the rows being edited, the Add form and the registry read (`acp_ui`).
    pub acp: crate::acp_ui::AcpState,
    /// Settings → Awui harness: the last provider snapshot and the rows being edited (`awui_harness_ui`).
    pub awui: crate::awui_harness_ui::AwuiState,
    /// The Agents section's "Harness to copy" select's open state (`instances_ui`).
    pub instance_base_select: rune_kit::SelectState,
}

/// The draft's text values as the fields hold them. A list is one entry per line, as the web's textareas take it.
#[derive(Clone, Debug, Default)]
pub struct Fields {
    pub port: TextEdit,
    pub username: TextEdit,
    pub password: TextEdit,
    pub roots: TextEdit,
    pub hosts: TextEdit,
    pub tailscale: TextEdit,
    pub allowed_models: TextEdit,
    pub denied_models: TextEdit,
    pub endpoint: TextEdit,
    pub jev_url: TextEdit,
    pub jev_model: TextEdit,
    pub cf_account: TextEdit,
    pub min_choice: TextEdit,
    pub min_noul: TextEdit,
    pub timeout: TextEdit,
    /// The normalizer's credentials: write-only, empty keeps the stored one, `-` clears it; never seeded from the server.
    pub jev_key: TextEdit,
    pub cc_key: TextEdit,
    pub cf_token: TextEdit,
    pub check_minutes: TextEdit,
    /// Settings → Voice text fields (`voice_ui`); the API key is write-only and never seeded from the server.
    pub voice_endpoint: TextEdit,
    pub voice_model: TextEdit,
    pub voice_speak_model: TextEdit,
    pub voice_speak_voice: TextEdit,
    pub voice_whisper_model: TextEdit,
    pub voice_language: TextEdit,
    pub voice_key: TextEdit,
    /// Settings → Memory's book folder.
    pub memory_dir: TextEdit,
}

impl Fields {
    pub fn of(d: &SettingsDraft) -> Self {
        let v = &d.values;
        Fields {
            port: TextEdit::new(d.port.clone()),
            username: TextEdit::new(v.username.clone()),
            password: TextEdit::new(d.password.clone()),
            roots: TextEdit::new(v.workspace_roots.join("\n")),
            hosts: TextEdit::new(v.allowed_hosts.join("\n")),
            tailscale: TextEdit::new(v.allowed_tailscale_users.join("\n")),
            allowed_models: TextEdit::new(v.orchestration_allowed_models.join("\n")),
            denied_models: TextEdit::new(v.orchestration_denied_models.join("\n")),
            endpoint: TextEdit::new(v.normalizer_endpoint.clone()),
            jev_url: TextEdit::new(v.normalizer_jev_base_url.clone()),
            jev_model: TextEdit::new(v.normalizer_jev_model.clone()),
            cf_account: TextEdit::new(v.normalizer_cloudflare_account_id.clone()),
            min_choice: TextEdit::new(d.normalizer_min_choice_probability.clone()),
            min_noul: TextEdit::new(d.normalizer_min_noul.clone()),
            timeout: TextEdit::new(d.normalizer_timeout_ms.clone()),
            jev_key: TextEdit::default(),
            cc_key: TextEdit::default(),
            cf_token: TextEdit::default(),
            check_minutes: TextEdit::new(d.harness_check_minutes.clone()),
            voice_endpoint: TextEdit::new(v.voice_endpoint.clone()),
            voice_model: TextEdit::new(v.voice_model.clone()),
            voice_speak_model: TextEdit::new(v.voice_speak_model.clone()),
            voice_speak_voice: TextEdit::new(v.voice_speak_voice.clone()),
            voice_whisper_model: TextEdit::new(v.voice_whisper_model.clone()),
            voice_language: TextEdit::new(v.voice_language.clone()),
            voice_key: TextEdit::default(),
            memory_dir: TextEdit::new(v.memory_dir.clone()),
        }
    }

    /// Write the typed values into the draft: lists trimmed per line with the blank lines dropped (the web's `lines`).
    fn apply(&self, d: &mut SettingsDraft) {
        let lines = |e: &TextEdit| e.text.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect::<Vec<_>>();
        d.port = self.port.text.clone();
        d.password = self.password.text.clone();
        d.normalizer_min_choice_probability = self.min_choice.text.clone();
        d.normalizer_min_noul = self.min_noul.text.clone();
        d.normalizer_timeout_ms = self.timeout.text.clone();
        d.harness_check_minutes = self.check_minutes.text.clone();
        let v = &mut d.values;
        v.username = self.username.text.clone();
        v.workspace_roots = lines(&self.roots);
        v.allowed_hosts = lines(&self.hosts);
        v.allowed_tailscale_users = lines(&self.tailscale);
        v.orchestration_allowed_models = lines(&self.allowed_models);
        v.orchestration_denied_models = lines(&self.denied_models);
        v.normalizer_endpoint = self.endpoint.text.clone();
        v.normalizer_jev_base_url = self.jev_url.text.clone();
        v.normalizer_jev_model = self.jev_model.text.clone();
        v.normalizer_cloudflare_account_id = self.cf_account.text.clone();
        v.voice_endpoint = self.voice_endpoint.text.clone();
        v.voice_model = self.voice_model.text.clone();
        v.voice_speak_model = self.voice_speak_model.text.clone();
        v.voice_speak_voice = self.voice_speak_voice.text.clone();
        v.voice_whisper_model = self.voice_whisper_model.text.clone();
        v.voice_language = self.voice_language.text.clone();
        v.memory_dir = self.memory_dir.text.clone();
    }
}

impl SettingsState {
    /// Refill the fields from the draft: after a read, a save, or Discard replaced it.
    pub fn reseed(&mut self) {
        self.fields = self.draft.as_ref().map(Fields::of).unwrap_or_default();
        self.launches = self.draft.as_ref().map(|d| crate::launch_ui::seed(&d.view().server.values.harness_launch)).unwrap_or_default();
        self.instances = self.draft.as_ref().map(|d| crate::instances_ui::seed(&d.view().server.values.harness_instances)).unwrap_or_default();
                self.roles = self.draft.as_ref().map(|d| crate::roles_ui::seed(&d.values.orchestration_roles)).unwrap_or_default();
                self.role_removed = None;
        self.profiles = self.draft.as_ref().map(|d| crate::profiles_ui::seed(&d.values.agent_profiles)).unwrap_or_default();
        self.role_open = None;
        self.add = Default::default();
        self.acp.reseed(&self.draft.as_ref().map(|d| d.values.acp_agents.clone()).unwrap_or_default());
        self.fallback.models = self.draft.as_ref().map(|d| d.values.fallbacks.chain.iter().map(|entry| TextEdit::new(entry.model.as_deref().unwrap_or(""))).collect()).unwrap_or_default();
        self.fallback.thinking = self.draft.as_ref().map(|d| d.values.fallbacks.chain.iter().map(|entry| TextEdit::new(entry.thinking.as_deref().unwrap_or(""))).collect()).unwrap_or_default();
        self.fallback.selects.clear();
    }

    /// `harnessInstances` for Save, when the list changed.
    pub fn instances_patch(&self) -> Option<serde_json::Value> {
        let saved = self.draft.as_ref().map(|d| d.view().server.values.harness_instances).unwrap_or_default();
        crate::instances_ui::patch(&self.instances, &saved)
    }

    /// The first reason Save must wait: an instance or a launch that cannot be saved.
    pub fn issue(&self) -> Option<String> {
        crate::instances_ui::issue(&self.instances)
            .or_else(|| crate::launch_ui::first_issue(&self.launches))
            .or_else(|| crate::roles_ui::issue(self))
            .or_else(|| self.draft.as_ref().and_then(|draft| {
                let text = draft.harness_check_minutes.trim();
                (!text.is_empty() && text.parse::<i64>().map_or(true, |minutes| !(0..=1440).contains(&minutes)))
                    .then(|| "Check the agents every 0–1440 minutes (0 is never).".to_string())
            }))
            .or_else(|| self.draft.as_ref().and_then(|draft| {
                if !draft.view().editable { return None; }
                let port = draft.port.trim();
                if port.is_empty() { return Some("The port cannot be empty.".to_string()); }
                if !port.parse::<u16>().is_ok_and(|port| port > 0) { return Some("The port must be between 1 and 65535.".to_string()); }
                if [draft.normalizer_min_choice_probability.as_str(), draft.normalizer_min_noul.as_str()].into_iter().any(|value| {
                    value.trim().parse::<f64>().map_or(true, |number| number <= 0.0 || number > 1.0)
                }) {
                    return Some("Both tool-card thresholds are numbers between 0.05 and 1.".to_string());
                }
                let timeout = draft.normalizer_timeout_ms.trim();
                if !timeout.is_empty() && !timeout.parse::<u32>().is_ok_and(|ms| (100..=5000).contains(&ms)) {
                    Some("The tool-card timeout is 100–5000 ms, or empty for the backend's own default.".to_string())
                } else { None }
            }))
            .or_else(|| crate::acp_ui::issue(&self.acp))
            .or_else(|| crate::profiles_ui::issue(self))
    }

    /// Whether Save has anything to send: the draft's own keys, a typed credential, or a launch.
    pub fn dirty(&self) -> bool {
        self.draft.as_ref().is_some_and(SettingsDraft::dirty)
            || !self.secrets().is_empty()
            || self.launches.iter().any(crate::launch_ui::LaunchEdit::changed)
            || self.instances_patch().is_some()
            || crate::acp_ui::patch(&self.acp).is_some()
    }

    /// The credentials typed since the last read, as the patch names them (the web's `normalizerJevApiKey` and kin).
    pub fn secrets(&self) -> Vec<(&'static str, String)> {
        let f = &self.fields;
        [("normalizerJevApiKey", &f.jev_key), ("normalizerCommandCodeApiKey", &f.cc_key), ("normalizerCloudflareApiToken", &f.cf_token), ("voiceApiKey", &f.voice_key)]
            .into_iter()
            .filter(|(_, e)| !e.text.trim().is_empty())
            .map(|(k, e)| (k, e.text.trim().to_string()))
            .collect()
    }
}

/// What a worker sends back: the first read of the server's settings, or the answer to a save.
pub enum McpRead {
    Live(awui_view::mcp_inventory::McpInventory),
    Unsupported,
    Failed(String),
}

pub enum SettingsMsg {
    Loaded(Result<SettingsDraft, String>),
    Saved(Result<ServerSettings, ApiError>),
}

impl Default for SettingsState {
    fn default() -> Self {
        // `detail` starts on the section so a scene or a restored window draws its section; the real
        // open path (`open_settings`) returns it to the list on a phone.
        SettingsState { open: false, section: 0, detail: true, search: TextEdit::new(""), light: false, draft: None, load_error: None, saved: false, saving: false, refusal: None, restart_note: None, fields: Fields::default(), launches: Vec::new(), launch_open: None, instances: Vec::new(), roles: Vec::new(), role_removed: None, role_open: None, profiles: Vec::new(), add: Default::default(), spare: TextEdit::default(), probing: false, probe: None, mcp: None, mcp_error: None, checking: None, check_error: None, acp: Default::default(), awui: Default::default(), instance_base_select: Default::default(), fallback: Default::default(), role_models: Default::default(), role_models_pending: Default::default(), role_models_loading: false }
    }
}

/// A server's settings and its harnesses as a window with no server shows them: the layout's sample, not a claim about this machine.
pub fn sample_draft() -> SettingsDraft {
    sample_draft_with(usize::MAX)
}

/// The sample with only its first `harnesses` harnesses, so a scene can show what sits below the list without scrolling to it.
pub fn sample_draft_with(harnesses: usize) -> SettingsDraft {
    let statuses: Vec<HarnessStatus> = [
        ("pi", "Pi", true, Some("1.8.0")),
        ("omp", "omp", true, Some("14.2.1")),
        ("claude", "Claude Code", true, Some("2.1.0")),
        ("codex", "Codex", false, None),
        ("opencode", "OpenCode", true, Some("0.9.4")),
        ("hermes", "Hermes", true, Some("0.4.0")),
        ("grok", "Grok Build", true, Some("0.3.2")),
        ("dsh", "DeepSeek Harness", false, None),
    ]
    .iter()
    .take(harnesses)
    .map(|(id, name, available, version)| {
        serde_json::from_value(serde_json::json!({
            "id": id, "displayName": name, "available": available, "version": version,
            "reason": (!available).then_some("not installed"), "capabilities": {}, "accent": "#808080"
        }))
        .expect("a sample harness status")
    })
    .collect();
    let server: ServerSettings = serde_json::from_str(r#"{
        "editable": true, "writable": true, "canRestart": false, "restartPending": [], "envOverrides": [], "launchEditable": true,
        "harnessDefaultOrder": ["pi", "omp", "claude", "codex", "opencode", "hermes", "grok", "dsh"],
        "values": {
            "port": 4783, "host": "127.0.0.1", "username": "", "hasPassword": false,
            "workspaceRoots": ["~/projects"], "allowedHosts": [], "allowedTailscaleUsers": [],
            "theme": null, "themeScheme": null, "textScale": null, "chatWidth": null, "density": "comfortable",
            "sidebarStyle": null, "toolStyle": null, "statusPlace": null, "font": null,
            "autocollapseSidebar": true, "showStatusBar": false, "herdr": true, "desktopBackground": true,
            "orchestrationEnabled": true, "orchestrationAllowedModels": [], "orchestrationDeniedModels": [],
            "orchestrationRoles": [{"id": "explorer", "route": "Find concrete evidence and cite file:line.", "prompt": "Read only; report unknowns.", "access": "read-only", "isolation": "none", "harness": "pi", "model": "acme/mini"}, {"id": "implementer", "route": "Make the change in its own worktree and run the tests.", "access": "write", "isolation": "worktree", "harness": "claude"}],
            "harnessOrder": [], "harnessesOff": [], "harnessCheckMinutes": 0,
            "harnessInstances": [{"id": "claude-work", "of": "claude", "name": "Claude (work)"}],
            "harnessLaunch": [
                {"id": "pi", "command": "", "args": [], "envNames": [], "commandFromEnv": null, "takesArgs": true, "takesEnv": true},
                {"id": "claude", "command": "~/.local/bin/claude", "args": ["--verbose"], "envNames": ["CLAUDE_CONFIG_DIR"], "commandFromEnv": null, "takesArgs": true, "takesEnv": true},
                {"id": "hermes", "command": "", "args": [], "envNames": [], "commandFromEnv": null, "takesArgs": false, "takesEnv": false}
            ],
            "normalizerEnabled": false, "normalizerBackend": "local-clef-flash", "normalizerEndpoint": "",
            "normalizerJevBaseUrl": "", "normalizerJevModel": "", "normalizerCloudflareAccountId": "",
            "normalizerMinChoiceProbability": 0.7, "normalizerMinNoul": 0.7, "normalizerCache": true,
            "normalizerTimeoutMs": null, "normalizerAllowFreeText": false,
            "hasJevKey": false, "hasCommandCodeKey": false, "hasCloudflareToken": false,
            "voiceProvider": null, "voiceEndpoint": "", "voiceModel": "", "voiceSpeakModel": "", "voiceSpeakVoice": "alloy", "voiceWhisperModel": "", "voiceLanguage": "auto", "voiceShortcutMode": "hold", "hasVoiceKey": false
        }
    }"#)
    .expect("a sample settings document");
    SettingsDraft::from_responses(server, &statuses)
}

/// The draft as the sections draw it: the server's, or the sample.
fn view_of(s: &State) -> (SettingsView, bool) {
    match &s.settings.draft {
        Some(d) => (d.view(), true),
        None => (sample_draft().view(), false),
    }
}

/// Change the draft and clear the Save bar's last answer. With no draft (no server) a change has nowhere to go.
pub(crate) fn edit(s: &mut State, change: impl FnOnce(&mut SettingsDraft)) {
    if let Some(d) = s.settings.draft.as_mut() {
        change(d);
        s.settings.saved = false;
        s.settings.refusal = None;
        s.settings.restart_note = None;
    }
}

/// One device setting: its prefs key, label and hint. These are this device's own choices, kept in
/// the client's prefs file beside its per-tab state — never the server's settings draft — so a
/// flip remembers at once, as the web's device toggles do in browser storage.
struct DeviceFlag(&'static str, &'static str, &'static str);

const DEVICE: &[DeviceFlag] = &[
    DeviceFlag("notify", "Notifications", "When a run finishes, fails, or asks for an answer."),
    DeviceFlag("unifiedNavigation", "Unified sessions", "An experimental, per-device list of sessions across every harness. Restore the classic navigation at any time."),
    DeviceFlag("chime", "Sound", "A chime when a chat finishes out of sight or asks for an answer."),
    DeviceFlag("keepAwake", "Keep the window awake", "Stop the display sleeping while a run is going."),
];

/// Flip a device pref and remember it whole; returns the new state (tests use a store of their own).
pub(crate) fn flip_device_pref(prefs: &mut crate::prefs::Prefs, key: &str) -> bool {
    let next = !prefs.flag(key);
    prefs.set_flag(key, next);
    next
}

/// One settings row as the section draws it beside the words a search matches (`settings-search.ts`).
pub(crate) struct SettingRow {
    pub(crate) text: String,
    el: El,
}

impl SettingRow {
    pub(crate) fn new(label: &str, hint: &str, el: El) -> SettingRow {
        SettingRow { text: format!("{label} {hint}"), el }
    }
}

/// Whether the web's phone form rules apply (`controls.css` and `settings.css` @media 640): rows
/// stack their controls under the words, row padding tightens to 10/14 and the minimum drops to 54.
/// This is the settings sheet's own breakpoint, not the app's 820 px phone layout.
pub(crate) fn phone_rows() -> bool {
    rune::memo::layout_with("root", |r| r[2]).map_or(false, |w| w <= 640.0)
}

/// A row: name and hint at the start, the control at the end, a hairline under all but the last. The hairline is the
/// row's own last child, so a hint that wraps to a second line grows the row instead of running under the rule.
pub(crate) fn setting_row(t: &Theme, key: String, label: &str, hint: &str, control: El, last: bool) -> SettingRow {
    // The web's phone rule: a row whose control is not a switch stacks its words over a full-width
    // control (`controls.css` @media 640), instead of squeezing the words into a word-wide column.
    if phone_rows() {
        stack_row(t, key, label, hint, control, last)
    } else {
        inline_row(t, key, label, hint, control, last)
    }
}

/// A switch row keeps its control beside its words on a narrow sheet too (the web's `.form-row:has(.switch)`).
pub(crate) fn toggle_row(t: &Theme, key: String, label: &str, hint: &str, control: El, last: bool) -> SettingRow {
    inline_row(t, key, label, hint, control, last)
}

fn inline_row(t: &Theme, key: String, label: &str, hint: &str, control: El, last: bool) -> SettingRow {
    let phone = phone_rows();
    let line = row()
        .w_full()
        .min_h(if phone { 54.0 } else { ROW_H })
        .px(if phone { 14.0 } else { 18.0 })
        .py(if phone { 10.0 } else { 14.0 })
        .gap(if phone { 8.0 } else { 32.0 })
        .center_y()
        .child(row_text(t, label, hint).grow(1.0).min_w(0.0))
        .child(control);
    SettingRow::new(label, hint, ruled(t, key, line, last))
}

/// A row whose control is wider than its words (a list, one entry per line): the name and hint over the control (`is-stack`).
pub(crate) fn stack_row(t: &Theme, key: String, label: &str, hint: &str, control: El, last: bool) -> SettingRow {
    let phone = phone_rows();
    // The web's stack keeps the control at its natural width under the words (a button does not
    // stretch); fields and fitted segments set their own full width.
    let body = col()
        .w_full()
        .items_start()
        .px(if phone { 14.0 } else { 18.0 })
        .py(if phone { 10.0 } else { 14.0 })
        .gap(10.0)
        .child(row_text(t, label, hint).w_full())
        .child(control);
    SettingRow::new(label, hint, ruled(t, key, body, last))
}

pub(crate) fn row_text(t: &Theme, label: &str, hint: &str) -> El {
    let mut words = col().gap(2.0);
    if !label.is_empty() {
        words = words.child(text(label.to_string()).font(TextStyle::new(14.0, 500.0).lh(20.0)).color(t.text));
    }
    if hint.is_empty() { words } else { words.child(text(hint.to_string()).font(TextStyle::new(12.5, 400.0).lh(17.0)).color(t.muted).wrap()) }
}

pub(crate) fn ruled(t: &Theme, key: String, body: El, last: bool) -> El {
    let r = col().key(key).w_full().child(body);
    if last { r } else { r.child(el().w_full().h(1.0).fill(t.hairline())) }
}

/// A field changed: keep the port to digits (the web's `inputMode="numeric"` filter), then copy every field into the draft.
pub(crate) fn sync(s: &mut State) {
    let st = &mut s.settings;
    if st.fields.port.text.contains(|c: char| !c.is_ascii_digit()) {
        st.fields.port = TextEdit::new(st.fields.port.text.chars().filter(char::is_ascii_digit).collect::<String>());
    }
    if st.fields.check_minutes.text.contains(|c: char| !c.is_ascii_digit()) {
        st.fields.check_minutes = TextEdit::new(st.fields.check_minutes.text.chars().filter(char::is_ascii_digit).collect::<String>());
    }
    if let Some(d) = st.draft.as_mut() {
        st.fields.apply(d);
        st.saved = false;
        st.refusal = None;
        st.restart_note = None;
    }
}

/// A one-line field bound to the draft through `sync`.
fn input(edit: &TextEdit, label: &str, placeholder: &str, width: f32, get: fn(&mut State) -> &mut TextEdit) -> TextInput {
    let width = if phone_rows() { narrow_control_width() } else { width };
    TextInput::new(edit).label(label.to_string()).placeholder(placeholder.to_string()).width(Some(width)).on_edit(get).on_change(|s: &mut State, _tx: &mut rune::Tx| sync(s))
}

/// A list field: one entry per line, full width under its row's words.
fn list(s: &State, key: &str, edit: &TextEdit, label: &str, placeholder: &str, get: fn(&mut State) -> &mut TextEdit) -> El {
    list_enabled(s, key, edit, label, placeholder, false, get)
}

/// A list field that is read-only when the server owns it (the environment or a limited session).
fn list_enabled(s: &State, key: &str, edit: &TextEdit, label: &str, placeholder: &str, read_only: bool, get: fn(&mut State) -> &mut TextEdit) -> El {
    TextArea::new(edit)
        .label(label.to_string())
        .placeholder(placeholder.to_string())
        .width(None)
        .auto_grow(2, 6)
        .read_only(read_only)
        .on_edit(get)
        .on_change(|s: &mut State, _tx: &mut rune::Tx| sync(s))
        .build(&s.kit)
        .key(key.to_string())
}

/// The Test button and, once it has answered, its line and the counters under it.
fn probe_control(s: &State) -> El {
    let t = &s.theme;
    let st = &s.settings;
    let mut button = crate::ui::small_action(t, "probe-button", if st.probing { "Testing…" } else { "Test" }, crate::ui::SmallTone::Neutral, !st.probing, None);
    if !st.probing {
        button = button.on_press(|s: &mut State| s.test_normalizer());
    }
    let mut out = col().key("probe").w_full().gap(6.0).child(row().child(button));
    // The web's line opens with ✓ or ✗; the embedded mono face has neither, so the mark is drawn as an icon.
    let mut lines: Vec<(Option<(Glyph, Color)>, String, Color)> = Vec::new();
    match &st.probe {
        None => {}
        Some(Err(error)) => lines.push((Some((icons::X, t.danger)), error.clone(), t.danger)),
        Some(Ok(probe)) => {
            let line = awui_view::settings::probe_line(probe);
            let words = line.trim_start_matches(['✓', '✗']).trim_start().to_string();
            let (mark, tint) = if probe.ok { (icons::CHECK, t.ok) } else { (icons::X, t.danger) };
            lines.push((Some((mark, tint)), words, tint));
            if let Some(status) = &probe.status {
                lines.push((None, awui_view::settings::status_line(status), t.muted));
            }
        }
    }
    for (i, (mark, words, tint)) in lines.into_iter().enumerate() {
        let mut line = row().key(format!("probe-line-{i}")).w_full().gap(6.0).transition(Transition::opacity()).transition_motion(theme::ENTER, theme::LEAVE);
        if let Some((glyph, ink)) = mark {
            line = line.child(el().pt(2.0).child(icon("mark", glyph, 13.0, ink)));
        }
        out = out.child(line.child(text(words).font(theme::mono_small()).color(tint).wrap().grow(1.0).min_w(0.0)));
    }
    out
}

/// What each backend does with the output, in the web's words (`NORMALIZER_EGRESS`).
fn egress(backend: &awui_client::NormalizerBackend) -> &'static str {
    use awui_client::NormalizerBackend as B;
    match backend {
        B::CommandCodeJev => "Sends the tool output to Command Code's Provider API and its TypeSafe upstream; Command Code has no zero-data-retention option for Jev. Remote.",
        B::Jev => "Sends the tool output to TypeSafe, or to the proxy URL you set. Remote.",
        B::WorkersAiClefFlash => "Sends the tool output to Cloudflare Workers AI. Remote.",
        _ => "Stays on this machine: nothing is sent anywhere. It needs the endpoint below before it can be turned on.",
    }
}

fn switch(s: &State, key: &str, label: &str) -> El {
    let key = key.to_string();
    crate::controls::switch(s, format!("flag-{key}"), s.prefs.flag(&key), label, move |s: &mut State| {
        let on = flip_device_pref(&mut s.prefs, &key);
        // Turning Sound on plays the chime once, as the web's switch does.
        if key == "chime" && on {
            crate::desktop::chime();
        }
    })
}

/// The Notifications row's status words (`NOTIFY_NOTE`, adapted to a desktop window the tray keeps
/// running): what the switch currently means, in the fewest words that say whether it worked.
fn notify_status(on: bool) -> &'static str {
    if on {
        "On, even with this window closed."
    } else {
        "When a run finishes, fails, or asks for an answer."
    }
}

/// The width a stacked Settings row's control has at the current window width: the compact rail takes 48 px,
/// a wider sheet keeps the 240 px rail, and the dialog's 64 px of page, the pane's 40 px (18 on a phone)
/// and the row's own 18 px (14 on a phone) all come off the room, as the web's grid computes it.
pub(crate) fn narrow_control_width() -> f32 {
    let row_pad = if phone_width() { 14.0 } else { 18.0 };
    (narrow_pane_width() - row_pad * 2.0).max(120.0)
}

fn phone_width() -> bool {
    window_width() <= 640.0
}

fn window_width() -> f32 {
    rune::memo::layout_with("root", |r| r[2]).unwrap_or(390.0)
}

/// The width of a section's cards on a narrow sheet: the pane inside its own padding.
pub(crate) fn narrow_pane_width() -> f32 {
    let room = (window_width() - 64.0).min(1240.0);
    let phone = phone_width();
    // On a phone the open section is the whole pane (list/detail), so no rail comes off the width.
    let rail = if phone { 0.0 } else { RAIL_W + 18.0 };
    let pane_pad = if phone { 18.0 } else { 40.0 };
    (room - rail - pane_pad * 2.0).max(148.0)
}

/// A choice as joined pills: the chosen one on the raised face. One pill persists under the labels and its offset springs
/// to the chosen slot (the web's `glide()` on `--spring-indicator`). Slots share one width sized to the longest label, unless
/// a width is known and the labels need more room than equal slots give: then each slot takes its label's share of the width,
/// so every label fits inside its button and nothing runs past the row's end.
pub(crate) fn segmented_width(t: &Theme, key: &str, options: &[&str], chosen: usize, width: Option<f32>, on_pick: impl Fn(&mut State, usize) + Clone + 'static) -> El {
    segmented_enabled_width(t, key, options, chosen, width, true, on_pick)
}

pub(crate) fn segmented(t: &Theme, key: &str, options: &[&str], chosen: usize, on_pick: impl Fn(&mut State, usize) + Clone + 'static) -> El {
    segmented_enabled_width(t, key, options, chosen, None, true, on_pick)
}

/// The same choice filling the stacked Settings row on a narrow sheet, where its available width is known.
pub(crate) fn segmented_fit(t: &Theme, key: &str, options: &[&str], chosen: usize, on_pick: impl Fn(&mut State, usize) + Clone + 'static) -> El {
    segmented_fit_enabled(t, key, options, chosen, true, on_pick)
}

/// A fitted choice that can be read-only (a server setting the environment or a limited session owns).
pub(crate) fn segmented_fit_enabled(t: &Theme, key: &str, options: &[&str], chosen: usize, enabled: bool, on_pick: impl Fn(&mut State, usize) + Clone + 'static) -> El {
    let width = phone_rows().then(narrow_control_width);
    segmented_enabled_width(t, key, options, chosen, width, enabled, on_pick)
}

/// A label's advance width at 13 px Inter, from glyph weights calibrated against the measured controls
/// ("Command Code" is 100.25 px, "Comfortable" 77.4 px), with a pixel of slack so no label touches its pill edge.
fn label_width(text: &str) -> f32 {
    let advance = |c: char| match c {
        ' ' | '.' | ',' | ':' | ';' | '!' => 250.0,
        '|' => 240.0,
        '-' => 330.0,
        'i' | 'l' => 230.0,
        'j' => 250.0,
        'f' => 300.0,
        'r' | 't' => 350.0,
        's' | 'z' => 480.0,
        'k' | 'c' | 'v' | 'x' | 'y' => 500.0,
        'a' | 'e' => 520.0,
        'b' | 'd' | 'g' | 'h' | 'n' | 'o' | 'p' | 'q' | 'u' => 540.0,
        'm' => 810.0,
        'w' => 720.0,
        '0'..='9' => 540.0,
        'A' => 620.0,
        'B' | 'V' => 600.0,
        'C' => 640.0,
        'D' | 'H' | 'N' => 660.0,
        'E' | 'T' => 540.0,
        'F' | 'L' => 520.0,
        'G' => 650.0,
        'I' => 280.0,
        'J' => 470.0,
        'K' | 'X' => 580.0,
        'M' => 800.0,
        'O' | 'Q' => 680.0,
        'P' | 'S' | 'Y' => 560.0,
        'R' => 590.0,
        'U' => 650.0,
        'W' => 860.0,
        'Z' => 550.0,
        _ => 520.0,
    };
    text.chars().map(advance).sum::<f32>() * (13.0 / 1000.0 * 1.12) + 1.2
}

pub(crate) fn segmented_enabled_width(t: &Theme, key: &str, options: &[&str], chosen: usize, width: Option<f32>, enabled: bool, on_pick: impl Fn(&mut State, usize) + Clone + 'static) -> El {
    segmented_slots(t, key, options, chosen, width, 4.0, enabled, on_pick)
}

/// The choice exactly as wide as `width`, for one that shares both edges with the rows under it.
pub(crate) fn segmented_filling(t: &Theme, key: &str, options: &[&str], chosen: usize, width: f32, on_pick: impl Fn(&mut State, usize) + Clone + 'static) -> El {
    segmented_slots(t, key, options, chosen, Some(width), 0.0, true, on_pick)
}

/// `step` is what equal slots are rounded down to, 0 for no rounding.
fn segmented_slots(t: &Theme, key: &str, options: &[&str], chosen: usize, width: Option<f32>, step: f32, enabled: bool, on_pick: impl Fn(&mut State, usize) + Clone + 'static) -> El {
    let count = options.len().max(1);
    let texts: Vec<f32> = options.iter().map(|name| label_width(name)).collect();
    let widths: Vec<f32> = if let Some(width) = width {
        let available = (width - 4.0).max(0.0);
        let share = available / count as f32;
        let uniform = if step > 0.0 { (share / step).floor() * step } else { share };
        let widest = texts.iter().copied().fold(0.0f32, f32::max);
        if widest + 2.0 <= uniform {
            vec![uniform; options.len()]
        } else {
            let sum = texts.iter().sum::<f32>().max(1.0);
            if sum <= available {
                let pad = (available - sum) / count as f32;
                texts.iter().map(|text| text + pad).collect()
            } else {
                // Spend the labels' measuring slack before shaving any glyph: a group a hair too
                // wide still shows every word whole (the proportional cut below truncates them).
                let tight: Vec<f32> = texts.iter().map(|text| (text - 1.2).max(8.0)).collect();
                let tight_sum = tight.iter().sum::<f32>();
                if tight_sum <= available {
                    let pad = (available - tight_sum) / count as f32;
                    tight.iter().map(|text| text + pad).collect()
                } else {
                    texts.iter().map(|text| text * available / sum).collect()
                }
            }
        }
    } else {
        let slot = texts.iter().copied().fold(0.0f32, f32::max).ceil() + 24.0;
        vec![slot; options.len()]
    };
    let at = chosen.min(options.len().saturating_sub(1));
    let offset: f32 = widths.iter().take(at).sum();
    let chosen_width = widths.get(at).copied().unwrap_or(0.0);
    // A group that takes its room's width is another group at another width: its face is in place then, not gliding there.
    let flight = if step > 0.0 { key.to_string() } else { format!("{key}@{}", width.unwrap_or(0.0)) };
    let (left, face_width, _) = crate::sliding_indicator::place(&flight, 2.0 + offset, chosen_width, false, false);
    let mut group = row().key(key.to_string()).h(32.0).padding(2.0).gap(0.0).radius(10.0).fill(t.hover());
    group = group.child(
        el().key(format!("{key}-pill"))
            .absolute(left, 2.0)
            .frame_motion(rune::Anim::INSTANT)
            .w(face_width)
            .h(28.0)
            .radius(8.0)
            .fill(t.raised())
            .border(1.0, t.hairline()),
    );
    for (i, name) in options.iter().enumerate() {
        let pick = on_pick.clone();
        let item_key = format!("{key}-{i}");
        let width = widths.get(i).copied().unwrap_or(0.0);
        let mut b = el().key(item_key.clone()).role("button").label(name.to_string()).focusable(enabled).w(width).h(28.0).radius(8.0).center();
        if enabled {
            b = b.on_press(move |s: &mut State| pick(s, i));
        } else {
            b = b.opacity(0.5);
        }
        if i != chosen {
            b = b.hover(t.hover());
        }
        b = b.child(text(name.to_string()).font(theme::body_medium_13()).color(if i == chosen { t.text } else { t.muted }).truncate().min_w(0.0).motion(theme::SPRING));
        b = b.press_scale(theme::PILL_PRESS).press_motion(theme::PRESS_DOWN, theme::PRESS_UP);
        group = group.child(crate::ripple::on(b, &item_key, 8.0, t.text, 0.12));
    }
    group
}

fn value(t: &Theme, v: &str) -> El {
    text(v.to_string()).font(theme::mono_small()).color(t.text_2)
}

/// The section's card: its rows over one face with a 12 px radius and a hairline.
pub(crate) fn card(t: &Theme, rows: Vec<El>) -> El {
    let mut c = col().w_full().radius(12.0).clip_rounded(12.0).fill(crate::context_ui::face(t)).border(1.0, t.hairline());
    for r in rows {
        c = c.child(r);
    }
    c
}

/// A switch bound to the draft: `get` reads it off the view's values, `set` writes the new state.
pub(crate) fn draft_switch(s: &State, on: bool, label: &str, set: impl Fn(&mut SettingsDraft, bool) + 'static) -> El {
    draft_switch_enabled(s, on, label, true, set)
}

/// A draft switch that can be read-only (a server setting the environment or a limited session owns).
fn draft_switch_enabled(s: &State, on: bool, label: &str, enabled: bool, set: impl Fn(&mut SettingsDraft, bool) + 'static) -> El {
    crate::controls::switch_enabled(s, format!("switch-{label}"), on, label, enabled, move |s: &mut State| {
        let next = !on;
        edit(s, |d| set(d, next));
    })
}

/// Every row a section draws, in its own order: the element and the words a search reads. Computers
/// and Connectors build their own section body (`section` returns them directly), so their search
/// words come from the fixed row names beside the rail's matcher.
fn rows_for(s: &State, key: &str) -> Vec<SettingRow> {
    let t = &s.theme;
    let (view, _live) = view_of(s);
    let values = view.values();
    match key {
        "computers" | "connectors" | "acp" | "awui" => Vec::new(),
        "device" => {
            let mut rows = vec![setting_row(
                t,
                "pair".into(),
                "Other devices",
                "Open awui on a phone by scanning a code.",
                crate::ui::small_action(t, "pair-button", "Pair phone", crate::ui::SmallTone::Neutral, true, None).on_press(|s: &mut State| crate::pair_phone_ui::open(s)),
                false,
            )];
            // Notifications carries its status words and, while on, the test button beside the switch.
            let notify_on = s.prefs.flag("notify");
            let mut notify_control = rune::row().key("notify-control").gap(8.0).center_y();
            if notify_on {
                notify_control = notify_control.child(
                    crate::ui::small_action(t, "notify-test", "Send a test", crate::ui::SmallTone::Ghost, true, None)
                        .on_press(|_s: &mut State| {
                            crate::desktop::notify(vec![("awui".to_string(), "Test notification".to_string())]);
                        }),
                );
            }
            notify_control = notify_control.child(switch(s, "notify", "Notifications"));
            rows.push(toggle_row(t, "notify".into(), "Notifications", notify_status(notify_on), notify_control, false));
            rows.push(toggle_row(
                t, "performance-hud-setting".into(), crate::performance::LABEL,
                "Show frame timings, process load, and chat stream activity. You can also press F12.",
                crate::controls::switch(s, "switch-performance-hud".into(), s.overlay, crate::performance::LABEL, crate::performance::toggle),
                false,
            ));
            let place = crate::open_chats_ui::place(s);
            rows.push(setting_row(
                t, "open-chats".into(), OpenChatsPlace::SETTING, place.note(),
                segmented_fit(t, "open-chats-place", &OpenChatsPlace::LABELS, OpenChatsPlace::ALL.iter().position(|p| *p == place).unwrap_or(0), |s: &mut State, i| {
                    if let Some(place) = OpenChatsPlace::ALL.get(i) { crate::open_chats_ui::choose(s, *place); }
                }),
                false,
            ));
            rows.extend(
                DEVICE
                    .iter()
                    .filter(|f| f.0 != "notify")
                    .enumerate()
                    .map(|(i, f)| toggle_row(t, format!("row-{}", f.0), f.1, f.2, switch(s, f.0, f.1), i + 2 == DEVICE.len())),
            );
            rows
        }
        "look" => crate::appearance_ui::rows(s),
        "layout" => {
            let editable = view.editable && view.writable;
            let herdr_locked = !editable || view.env_overrides.iter().any(|name| name == "herdr");
            vec![
                toggle_row(t, "autocollapse".into(), "Fold the sidebar away in narrow windows", "It comes back as a drawer from the edge.", draft_switch(s, values.autocollapse_sidebar, "Fold the sidebar away in narrow windows", |d, on| d.values.autocollapse_sidebar = on), false),
                toggle_row(t, "status-bar".into(), "Status bar", "Off by default: a thin strip under the conversation with the connection, the folder, and the version. The header and this dialog say both already.", draft_switch(s, values.show_status_bar, "Status bar", |d, on| d.values.show_status_bar = on), false),
                toggle_row(t, "herdr".into(), "Work with herdr", "Mark the sessions open in its panes, and let atui in a pane report its chats.", draft_switch_enabled(s, values.herdr, "Work with herdr", !herdr_locked, |d, on| d.values.herdr = on), true),
            ]},
        "agents" => {
            // The launch editor is the machine's to edit; the list itself follows the form's own editable.
            let editable = view.server.launch_editable.unwrap_or(view.editable);
            let launch_editable = editable;
            std::iter::once(crate::agents_ui::agent_list(s, view.editable && view.writable, launch_editable))
                .chain(std::iter::once(stack_row(
                    t,
                    "instances-row".into(),
                    "Instances",
                    "An agent started again under a name of its own, on a folder of its own: a second Claude Code account, a Codex with another home. Its sessions and sign-in live in that folder; once running, its gear above sets the rest of its launch. Applies after a restart.",
                    crate::instances_ui::editor(s, editable),
                    false,
                )))
                .chain(std::iter::once(stack_row(
                    t,
                    "roles-row".into(),
                    "Delegation roles",
                    "Named kinds of work an agent can hand to a child, with the harness, model and access the child gets. A delegating agent chooses one by name.",
                    crate::roles_ui::editor(s, editable),
                    false,
                )))
                .chain(std::iter::once(toggle_row(
                    t,
                    "auto-resume".into(),
                    "Auto-resume interrupted runs",
                    "Continue an interrupted run when you reopen its chat after a server restart. Turn this off to open the chat without sending a message.",
                    draft_switch(s, values.auto_resume, "Auto-resume interrupted runs", |d, on| d.values.auto_resume = on),
                    false,
                )))
                .chain(std::iter::once(toggle_row(
                    t,
                    "prompt-suggestions".into(),
                    "Suggest the next prompt",
                    "After a run, the empty composer offers what you might ask next: Tab takes it, Escape puts it away. Each one is an extra request on your plan. Works with Claude Code and Codex; a Claude Code chat that is already open picks a change up when it is reopened.",
                    draft_switch(s, values.prompt_suggestions, "Suggest the next prompt", |d, on| d.values.prompt_suggestions = on),
                    false,
                )))
                .chain(std::iter::once(toggle_row(
                    t,
                    "delegate".into(),
                    "Agents delegate to other agents",
                    "A chat's agent can hand a task to another agent chat, watch it, stop it, and read the result back. Off: no chat is given the tools.",
                    draft_switch(s, values.orchestration_enabled, "Agents delegate to other agents", |d, on| d.values.orchestration_enabled = on),
                    false,
                )))
                .chain(std::iter::once(stack_row(
                    t,
                    "allowed-models".into(),
                    "Allowed delegation models",
                    "Optional, one full harness/model glob per line. Empty allows every harness and model. More specific modes cannot widen this ceiling.",
                    list(s, "field-allowed-models", &s.settings.fields.allowed_models, "Allowed delegation models", "one glob per line", |s| &mut s.settings.fields.allowed_models),
                    false,
                )))
                .chain(std::iter::once(stack_row(
                    t,
                    "denied-models".into(),
                    "Denied delegation models",
                    "Optional, one harness/model glob per line. Denial always wins, including over an allowed pattern.",
                    list(s, "field-denied-models", &s.settings.fields.denied_models, "Denied delegation models", "one glob per line", |s| &mut s.settings.fields.denied_models),
                    false,
                )))
                .chain(std::iter::once(stack_row(
                    t,
                    "profiles-row".into(),
                    "Shared agent profiles",
                    "Named seats every room and delegation can use, in config.yml for every device: a harness, the model and thinking level it offers here, its permission mode, and a note a delegating model reads. An empty field is that harness's own default. Provider logins stay in each harness's own auth; a profile never holds one.",
                    crate::profiles_ui::editor(s, editable),
                    true,
                )))
                .collect()
        }
        "tools" => {
            use awui_client::NormalizerBackend as B;
            let n = &view.normalizer;
            let f = &s.settings.fields;
            let backend = values.normalizer_backend.clone();
            let mut rows = vec![
                toggle_row(
                    t,
                    "normalizer".into(),
                    "Decide test cards with a model",
                    if n.enabled { egress(&backend) } else { "Off: nothing is sent anywhere. Turning it on is the only thing that may send tool output off this machine." },
                    draft_switch(s, n.enabled, "Decide test cards with a model", |d, on| d.values.normalizer_enabled = on),
                    false,
                ),
                setting_row(
                    t,
                    "normalizer-backend".into(),
                    "Backend",
                    egress(&backend),
                    segmented_fit(
                        t,
                        "backend-pick",
                        &["Local", "Command Code", "Jev", "Workers AI"],
                        match backend {
                            B::CommandCodeJev => 1,
                            B::Jev => 2,
                            B::WorkersAiClefFlash => 3,
                            _ => 0,
                        },
                        |s, i| edit(s, |d| d.values.normalizer_backend = [B::LocalClefFlash, B::CommandCodeJev, B::Jev, B::WorkersAiClefFlash][i].clone()),
                    ),
                    false,
                ),
            ];
            match backend {
                B::CommandCodeJev | B::Jev => rows.push(setting_row(
                    t,
                    "normalizer-jev".into(),
                    "Jev endpoint and model",
                    if backend == B::Jev {
                        "Any System One-compatible proxy. The default is https://api.typesafe.ai/v1/systemone with jev-latest; pin jev-1.14.0 to hold the version."
                    } else {
                        "Command Code's Provider API is fixed: https://api.commandcode.ai/provider/v1/systemone with model typesafe/jev-1.14.0. These fields apply to the Jev backend."
                    },
                    col()
                        .gap(6.0)
                        .child(input(&f.jev_url, "Jev endpoint", "https://api.typesafe.ai/v1/systemone", 280.0, |s| &mut s.settings.fields.jev_url).build(&s.kit).key("field-jev-url"))
                        .child(input(&f.jev_model, "Jev model", "jev-latest", 280.0, |s| &mut s.settings.fields.jev_model).build(&s.kit).key("field-jev-model")),
                    false,
                )),
                B::WorkersAiClefFlash => rows.push(setting_row(
                    t,
                    "normalizer-cloudflare".into(),
                    "Workers AI account",
                    "The account id Cloudflare's dashboard shows; the request goes to its ai/run path for @cf/cloudflare/clef-flash.",
                    input(&f.cf_account, "Cloudflare account id", "account id", 280.0, |s| &mut s.settings.fields.cf_account).build(&s.kit).key("field-cf-account"),
                    false,
                )),
                _ => rows.push(setting_row(
                    t,
                    "normalizer-endpoint".into(),
                    "Local endpoint",
                    "Where your own Clef-flash answers. Nothing leaves this machine with this backend; the switch above cannot turn on without it.",
                    input(&f.endpoint, "Local endpoint", "http://127.0.0.1:8000/v1/systemone", 280.0, |s| &mut s.settings.fields.endpoint).build(&s.kit).key("field-endpoint"),
                    false,
                )),
            }
            // The keys: write-only, so a stored one only says that it is set.
            let key_row = |key: &str, label: &str, field: &TextEdit, has: bool, what: &str, get: fn(&mut State) -> &mut TextEdit, extra: &str| {
                setting_row(
                    t,
                    key.into(),
                    label,
                    &format!(
                        "{}{extra}Stored in config.yml (mode 0600) and never shown again.",
                        if has { format!("A {what} is set. Type a new one to replace it, or - to clear it. ") } else { format!("No {what} set. ") }
                    ),
                    input(field, label, if has { "Set (type to change)" } else { if what == "token" { "No token" } else { "No key" } }, 280.0, get).secure().build(&s.kit).key(format!("field-{key}")),
                    false,
                )
            };
            if matches!(backend, B::CommandCodeJev | B::Jev) {
                rows.push(key_row("jev-key", "Jev API key", &f.jev_key, n.has_jev_key, "key", |s| &mut s.settings.fields.jev_key, "TYPESAFE_API_KEY in the server's environment wins over this one. "));
            }
            if backend == B::CommandCodeJev {
                rows.push(key_row("command-code-key", "Command Code API key", &f.cc_key, n.has_command_code_key, "key", |s| &mut s.settings.fields.cc_key, "CMD_API_KEY in the server's environment wins over this one. "));
            }
            if backend == B::WorkersAiClefFlash {
                rows.push(key_row("cloudflare-token", "Workers AI API token", &f.cf_token, n.has_cloudflare_token, "token", |s| &mut s.settings.fields.cf_token, ""));
            }
            rows.extend([
                setting_row(
                    t,
                    "normalizer-thresholds".into(),
                    "How sure it must be",
                    "A card is drawn only when the model's own probability for it is at least this high, on both questions. Below it the call keeps its ordinary row.",
                    // On a phone each field takes the row (the web's `width: 100%`), so the pair wraps. Beside its words the
                    // pair keeps its own width: full there took the whole row and left the words one word wide.
                    if phone_rows() { row().w_full().flex_wrap() } else { row() }
                        .gap(6.0)
                        .child(input(&f.min_choice, "Minimum probability for a card", "0.7", 72.0, |s| &mut s.settings.fields.min_choice).build(&s.kit).key("field-min-choice"))
                        .child(input(&f.min_noul, "Minimum probability for the test question", "0.7", 72.0, |s| &mut s.settings.fields.min_noul).build(&s.kit).key("field-min-noul")),
                    false,
                ),
                toggle_row(
                    t,
                    "normalizer-cache".into(),
                    "Remember answers",
                    "Identical outputs are not asked twice. What is stored is the answer, never the output.",
                    draft_switch(s, n.cache, "Remember answers", |d, on| d.values.normalizer_cache = on),
                    false,
                ),
                toggle_row(
                    t,
                    "normalizer-free".into(),
                    "Allow free text",
                    "Let the model write its own label when no listed choice fits.",
                    draft_switch(s, n.allow_free_text, "Allow free text", |d, on| d.values.normalizer_allow_free_text = on),
                    false,
                ),
                setting_row(
                    t,
                    "normalizer-timeout".into(),
                    "Give up after",
                    "Milliseconds (100–5000). Empty uses the backend's own default. Past it the row keeps its ordinary look.",
                    input(&f.timeout, "Timeout in milliseconds", "backend default", 120.0, |s| &mut s.settings.fields.timeout).build(&s.kit).key("field-timeout"),
                    false,
                ),
                stack_row(
                    t,
                    "normalizer-test".into(),
                    "Test the saved settings",
                    "Runs one tiny canned request through the selected backend (a fixed two-line example, never your tool output) and reports latency, tokens and what it answered. Save first: it reads what config.yml holds now.",
                    probe_control(s),
                    true,
                ),
            ]);
            rows
        }
        "voice" => crate::voice_ui::settings_rows(s),
        "memory" => crate::memory_ui::settings_rows(s),
        "fallbacks" => crate::fallback_settings_ui::settings_rows(s),
        "network" => {
            let everywhere = values.host.as_str() == "0.0.0.0";
            let editable = view.editable && view.writable;
            let overridden = |key: &str| view.env_overrides.iter().any(|name| name == key);
            let field = |key: &str| !editable || overridden(key);
            let f = &s.settings.fields;
            let has_password = view.remote_sign_in.has_password;
            let removing = s.settings.draft.as_ref().is_some_and(|d| d.remove_password);
            let mut rows = vec![
                setting_row(
                    t,
                    "host".into(),
                    "Listen on",
                    if everywhere { "Every network this machine is on (0.0.0.0); other devices sign in." } else { "This machine only (127.0.0.1): no sign-in needed here." },
                    segmented_fit_enabled(t, "host-pick", &["This machine", "All networks"], usize::from(everywhere), !field("host"), |s, i| {
                        edit(s, |d| d.values.host = if i == 1 { awui_client::ListenHost::Everywhere } else { awui_client::ListenHost::Loopback });
                    }),
                    false,
                ),
                setting_row(t, "address".into(), "Address", "Where this server answers now.", value(t, &view.listen_address), false),
                setting_row(t, "port".into(), "Port", "", input(&f.port, "Port", "4783", 96.0, |s| &mut s.settings.fields.port).read_only(field("port")).build(&s.kit).key("field-port").opacity(if field("port") { 0.55 } else { 1.0 }), false),
                setting_row(
                    t,
                    "username".into(),
                    "Username",
                    "For signing in from other devices.",
                    input(&f.username, "Username", "", 220.0, |s| &mut s.settings.fields.username).read_only(field("username")).build(&s.kit).key("field-username").opacity(if field("username") { 0.55 } else { 1.0 }),
                    false,
                ),
                setting_row(
                    t,
                    "password".into(),
                    "Password",
                    if has_password { "Set. Type a new one to change it." } else { "Not set." },
                    input(&f.password, "Password", if has_password { "••••••••" } else { "Not set" }, 220.0, |s| &mut s.settings.fields.password)
                        .secure()
                        .read_only(field("hasPassword") || removing)
                        .build(&s.kit)
                        .key("field-password")
                        .opacity(if field("hasPassword") || removing { 0.5 } else { 1.0 }),
                    !has_password,
                ),
            ];
            if has_password && !overridden("hasPassword") {
                rows.push(toggle_row(
                    t,
                    "remove-password".into(),
                    "Remove the password from config.yml",
                    "Other devices can no longer sign in with it.",
                    crate::controls::switch_enabled(s, "switch-remove-password".into(), removing, "Remove the password from config.yml", editable, move |s: &mut State| {
                        s.settings.fields.password = TextEdit::new("");
                        edit(s, |d| {
                            d.remove_password = !removing;
                            d.password.clear();
                        });
                    }),
                    true,
                ));
            }
            rows
        }
        "desktop" => vec![toggle_row(
            t,
            "background".into(),
            "Keep running in the background",
            "Closing the window hides it to the tray, so finished runs and approvals still notify you. Quit from the tray or with Ctrl+Q. Off: closing the window quits the app.",
            draft_switch(s, values.desktop_background, "Keep running in the background", |d, on| d.values.desktop_background = on),
            true,
        )],
        "invites" => crate::invitations_ui::rows(s)
            .into_iter()
            .map(|row| stack_row(t, format!("invite-{}-row", row.key), row.label, row.hint, row.control, row.last))
            .collect(),
        _ => {
            let f = &s.settings.fields;
            let editable = view.editable && view.writable;
            let overridden = |key: &str| view.env_overrides.iter().any(|name| name == key);
            vec![
                stack_row(t, "roots".into(), "Workspace roots", "The folders projects may be opened in.", list_enabled(s, "field-roots", &f.roots, "Workspace roots", "Your home folder", !editable || overridden("workspaceRoots"), |s| &mut s.settings.fields.roots).opacity(if !editable || overridden("workspaceRoots") { 0.6 } else { 1.0 }), false),
                stack_row(
                    t,
                    "hosts".into(),
                    "Allowed hosts",
                    "Names this server answers to besides localhost.",
                    list_enabled(s, "field-hosts", &f.hosts, "Allowed hosts", "e.g. machine.tailnet.ts.net", !editable || overridden("allowedHosts"), |s| &mut s.settings.fields.hosts).opacity(if !editable || overridden("allowedHosts") { 0.6 } else { 1.0 }),
                    false,
                ),
                stack_row(
                    t,
                    "tailscale".into(),
                    "Allowed Tailscale users",
                    "Empty lets anyone on the tailnet who signs in.",
                    list_enabled(s, "field-tailscale", &f.tailscale, "Allowed Tailscale users", "one login per line", !editable || overridden("allowedTailscaleUsers"), |s| &mut s.settings.fields.tailscale).opacity(if !editable || overridden("allowedTailscaleUsers") { 0.6 } else { 1.0 }),
                    false,
                ),
                setting_row(t, "state".into(), "State folder", "Where awui keeps its own notes, never your sessions.", value(t, view.state_folder.as_deref().unwrap_or("kept by the server")), true),
            ]
        }
    }
}

fn section(s: &State) -> El {
    let t = &s.theme;
    let (key, name, _) = SECTIONS[s.settings.section.min(SECTIONS.len() - 1)];
    if key == "computers" {
        return crate::computers_ui::section(s);
    }
    if key == "connectors" {
        return crate::connectors_ui::section(s);
    }
    if key == "acp" {
        return crate::acp_ui::section(s);
    }
    if key == "awui" {
        return crate::awui_harness_ui::section(s);
    }
    let (view, _live) = view_of(s);
    let rows = visible_rows(s, name, rows_for(s, key));
    // The detail swap glides like the rail: a new section enters on the spring while the old one
    // leaves on the quick exit; Reduce Motion lands it whole (the runtime turns transitions off).
    let mut body = col()
        .key(format!("settings-section-{key}"))
        .w_full()
        .max_w(880.0)
        .gap(10.0)
        .transition(Transition::offset(0.0, 8.0).combined(Transition::opacity()))
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .transition_opacity_motion(theme::ENTER, theme::LEAVE);
    body = body.child(text(name.to_string()).font(TextStyle::new(17.0, 600.0).lh(24.0)).color(t.text));
    match key {
        // The web's Appearance form-note: what saving this section means on every device.
        "look" => body = body.child(note(t, "Saved to config.yml for every device: it applies here at once, and on other devices at their next page load (atui at its next start).")),
        "network" => body = body.child(note(t, "Takes effect when the server restarts.")),
        "access" => body = body.child(note(t, "One per line. Takes effect when the server restarts.")),
        "invites" => body = body.child(note(t, "A limited sign-in can only do what its invitation names. Revoke to cut a session off at once.")),
        "voice" => {
            let editable = view.editable && view.writable && view.server.launch_editable.unwrap_or(view.editable);
            body = body.child(note(t, &format!("Dictation puts the transcript in your draft. Recordings go to the selected provider and awui does not save the audio.{}", if editable { "" } else { " Voice settings can only be edited on the machine running the server." })));
        }
        "memory" => body = body.child(note(t, crate::memory_ui::SETTINGS_NOTE)),
        _ => {}
    }
    if let Some(error) = &s.settings.load_error {
        body = body.child(text(format!("Could not read the server's settings: {error}")).font(theme::small()).color(t.danger).wrap());
    }
    body = body.child(card(t, rows.into_iter().map(|row| row.el).collect()));
    if key == "memory" {
        if let Some(status) = &s.memory.status {
            if status.oversized > 0 {
                body = body.child(note(t, &format!("Skipped oversized chapters: {}.", awui_view::memory_view::count_words(status.oversized as usize, "chapter"))));
            }
        }
    }
    if key == "access" && !view.env_overrides.is_empty() {
        body = body.child(note(t, &format!("Set by the environment, so config.yml cannot change: {}.", view.env_overrides.join(", "))));
    }
    if key == "invites" {
        if let Some(error) = crate::invitations_ui::error(s) {
            body = body.child(text(error).font(theme::small()).color(t.danger).wrap().key("invites-error"));
        }
    }
    body
}

/// A section's note under its name (`form-note`).
pub(crate) fn note(t: &Theme, words: &str) -> El {
    text(words.to_string()).font(theme::small()).color(t.muted).wrap()
}

/// The rows a search keeps: a query hides every row whose words (with its section's name) do not
/// say what was typed, as the web's `shows` does; no query keeps every row.
fn visible_rows(s: &State, section_label: &str, rows: Vec<SettingRow>) -> Vec<SettingRow> {
    let Some(matcher) = crate::settings_search::Matcher::parse(&s.settings.search.text) else { return rows };
    rows.into_iter().filter(|row| matcher.keeps_row(section_label, &row.text)).collect()
}

/// Row names for the sections that build their own body (Computers and Connectors), so a search for
/// "ask-first" or "MCP" still keeps them in the rail. The other sections read their own rows.
fn fixed_rows(key: &str) -> &'static [&'static str] {
    match key {
        "computers" => &["This computer", "Linked computers", "Link a computer", "Waiting for an Accept", "Accept", "Decline", "Ask-first approvals", "Nothing is asking."],
        "connectors" => &["Connectors", "The MCP servers each harness is configured to reach, read from the server's inventory."],
        _ => &[],
    }
}

/// The sections a search keeps, in rail order: a section survives when any of its rows still matches
/// its name and words together (the web reads its page's `data-settings-row` the same way).
fn matched_sections(s: &State) -> Option<Vec<usize>> {
    let matcher = crate::settings_search::Matcher::parse(&s.settings.search.text)?;
    Some(
        SECTIONS
            .iter()
            .enumerate()
            .filter(|(_, (key, label, _))| {
                let rows: Vec<String> = rows_for(s, key).into_iter().map(|row| row.text).collect();
                let rows: Vec<String> = if rows.is_empty() { fixed_rows(key).iter().map(|row| row.to_string()).collect() } else { rows };
                // A section that builds its own body and has no indexed rows (ACP agents, Awui harness)
                // still matches by its own name.
                if rows.is_empty() {
                    return matcher.says(label);
                }
                rows.iter().any(|row| matcher.keeps_row(label, row))
            })
            .map(|(index, _)| index)
            .collect(),
    )
}

/// Persist the current valid rail row on this device, independently of the server's Save draft.
pub(crate) fn choose_section(s: &mut State, i: usize) {
    s.settings.section = i.min(SECTIONS.len() - 1);
    if let Some((key, _, _)) = SECTIONS.get(s.settings.section) {
        s.prefs.set_value("settingsSection", (*key).into());
    }
    section_opened(s);
}

/// Typing a search returns the phone to the list (the web's `setDetail(false)` on every edit), and a
/// search that no row of the open section matches opens the first section that does: the pane never
/// sits empty while another section holds what was asked for.
pub(crate) fn search_changed(s: &mut State) {
    s.settings.detail = false;
    let Some(matches) = matched_sections(s) else { return };
    let current = s.settings.section.min(SECTIONS.len() - 1);
    if matches.is_empty() || matches.contains(&current) {
        return;
    }
    choose_section(s, matches[0]);
}

/// The section just shown reads what it needs. Computers save as they change and read their own list, not the settings draft.
pub(crate) fn section_opened(s: &mut State) {
    match SECTIONS.get(s.settings.section).map(|(key, _, _)| *key) {
        Some("computers") => crate::computers_ui::load(s),
        Some("fallbacks") => {
            let ids: Vec<String> = s.settings.draft.as_ref().map(|draft| draft.values.fallbacks.chain.iter().map(|entry| entry.harness.clone()).collect()).unwrap_or_default();
            s.settings.role_models_pending.extend(ids);
            read_pending_models(s);
        }
        Some("memory") => crate::memory_ui::read_status(s),
        Some("awui") if s.settings.awui.snapshot.is_none() && !s.settings.awui.busy => s.load_awui_settings(),
        _ => {}
    }
    if SECTIONS.get(s.settings.section).is_some_and(|(key, _, _)| *key == "invites") {
        crate::invitations_ui::load(s);
    }
}
/// Drain the next missing harness catalog, after its predecessor has answered.
pub(crate) fn read_pending_models(s: &mut State) {
    if s.role_models_rx.is_some() || !s.settings.open { return; }
    while let Some(harness) = s.settings.role_models_pending.pop_front() {
        if s.settings.role_models.contains_key(&harness) { continue; }
        s.ask_role_models(harness);
        break;
    }
}

/// Whether Settings is on the Awui harness section, which reads its own providers.
pub(crate) fn on_awui_section(s: &State) -> bool {
    SECTIONS.get(s.settings.section).is_some_and(|(key, _, _)| *key == "awui")
}

fn rail(s: &State, phone: bool) -> El {
    let t = &s.theme;
    let filtering = crate::settings_search::Matcher::parse(&s.settings.search.text).is_some();
    // The Awui harness section exists only while that harness is registered (the web hides it the same way).
    let shown = |key: &str| key != "awui" || s.settings.awui.snapshot.is_some() || s.settings.draft.as_ref().is_some_and(|d| d.view().harnesses.iter().any(|h| h.id == "awui")) || s.harnesses.iter().any(|h| h.id == "awui");
    let mut matched = matched_sections(s).unwrap_or_else(|| (0..SECTIONS.len()).collect::<Vec<_>>());
    matched.retain(|index| SECTIONS.get(*index).is_some_and(|(key, _, _)| shown(key)));
    let at = if matched.contains(&s.settings.section) { s.settings.section.min(SECTIONS.len() - 1) } else { 0 };
    // The list scrolls under a search that never moves (the web's `.settings-rail` flex column).
    let mut list = col().key("settings-rail-list").role("tablist").label("Settings sections").orientation(rune::Orientation::Vertical).focus_group().w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).gap(ITEM_GAP);
    // The indicator belongs to the displayed section, not to the section's former position in a filtered list.
    if matched.contains(&s.settings.section) { list = list.child(el().key("settings-face").absolute(0.0, 0.0).w_full().h(ITEM_H).radius(8.0).fill(t.raised()).border(1.0, t.hairline()).offset(0.0, matched.iter().position(|index| *index == at).unwrap_or(0) as f32 * (ITEM_H + ITEM_GAP)).motion(theme::SPRING)); }
    for (i, (key, label, _glyph)) in SECTIONS.iter().enumerate().filter(|(index, _)| matched.contains(index)) {
        let on = i == at;
        // The web's rail rows are words alone at 13.5 px, medium only while chosen (`settings-rail-item`).
        let item = row().key(format!("section-{key}")).role("tab").label(label.to_string()).focusable(true).focus_selected(on).checked(on).w_full().h(ITEM_H).px(12.0).radius(8.0).center_y().hover(if on { Color::p3(0.0, 0.0, 0.0).alpha(0.0) } else { t.hover() })
            .on_press(move |s: &mut State| { s.settings.detail = true; choose_section(s, i); })
            .child(text(label.to_string()).font(TextStyle::new(13.5, if on { 500.0 } else { 400.0 }).lh(19.5)).color(if on { t.text } else { t.text_2 }).truncate().min_w(0.0));
        list = list.child(item);
    }
    if filtering && matched.is_empty() {
        list = list.child(text(format!("Nothing matches “{}”", s.settings.search.text.trim())).font(theme::small()).color(t.muted).px(12.0).py(8.0));
    }
    // The web's inset field (`.input.settings-rail-search`): the page's --bg under one
    // hairline-strong edge at the control radius, 34 high, no leading glyph, 13 px words.
    let search = row().w_full().h(34.0).px(10.0).center_y().radius(8.0).fill(t.bg).border(1.0, t.hairline_strong()).child(
        TextInput::new(&s.settings.search).label("Search settings").plain().width(None).placeholder("Search settings").text_style(theme::small()).on_edit(|s: &mut State| &mut s.settings.search).on_change(|s: &mut State, _tx: &mut rune::Tx| search_changed(s)).on_key(|s: &mut State, key: &rune::KeyEvent, _tx: &mut rune::Tx| { if key.key == rune::Key::Escape && !s.settings.search.text.is_empty() { s.settings.search.text.clear(); true } else { false } }).build(&s.kit).key("settings-search")
    );
    // The web's 240 px grid column starts after the body's 18 px left padding, so from the room's
    // own edge the rail measures 258: its words keep the same 18/12 insets at every width.
    let rail_box = col().key("settings-rail").h_full().pl(18.0).pr(12.0).py(16.0).gap(12.0);
    let rail_box = if phone { rail_box.w_full() } else { rail_box.w(RAIL_W + 18.0) };
    rail_box
        // The web's rail sits on --surface against the dialog's --card; its right rule only exists
        // while the section stands beside it (the phone's list is the whole pane).
        .fill(t.surface)
        .border_sides([0.0, if phone { 0.0 } else { 1.0 }, 0.0, 0.0], t.hairline())
        .child(search)
        .child(list)
}

/// The Save bar's leading words: the server's version, as the web's `.settings-version`.
/// A window with no server yet says just "awui" rather than inventing a version.
fn version_label(s: &State) -> El {
    let v = &s.appearance.server_version;
    text(if v.is_empty() { "awui".to_string() } else { format!("awui v{v}") })
        .key("settings-version")
        .font(TextStyle::new(12.0, 400.0).lh(18.0))
        .color(s.theme.muted)
}

fn save_bar(s: &State, compact: bool) -> El {
    let t = &s.theme;
    let st = &s.settings;
    let section_key = SECTIONS.get(st.section).map(|(key, _, _)| *key).unwrap_or("device");
    // Invitations, Computers and Connectors have no form to save: the bar carries only the version.
    if matches!(section_key, "invites" | "computers" | "connectors") {
        return row()
            .key("settings-save")
            .w_full()
            .h(SAVE_H)
            // Alone on the bar the version keeps the pane's own edge; only a bar with buttons needs the phone's 8 px.
            .px(18.0)
            .py(10.0)
            .center_y()
            .border_sides([1.0, 0.0, 0.0, 0.0], t.hairline_strong())
            .child(version_label(s));
    }
    // The Awui harness saves its own read-only chat providers, apart from the form's draft.
    if section_key == "awui" {
        let awui = &st.awui;
        let (words, tint) = if let Some(error) = &awui.error {
            (error.clone(), t.danger)
        } else if awui.busy {
            ("Saving…".to_string(), t.muted)
        } else if awui.saved {
            ("Saved.".to_string(), t.ok)
        } else {
            (String::new(), t.muted)
        };
        let live = awui.snapshot.is_some() && !awui.busy;
        let mut add = crate::ui::small_action(t, "awui-bar-add", "Add provider", crate::ui::SmallTone::Ghost, live, Some(icons::PLUS));
        if live {
            add = add.on_press(|s: &mut State| s.settings.awui.add_provider());
        }
        let failed = awui.error.is_some();
        let saved = awui.saved && !awui.busy && !failed;
        let save_tone = if failed { crate::ui::SmallTone::Failed } else if saved { crate::ui::SmallTone::Saved } else { crate::ui::SmallTone::Primary };
        let save_label = if awui.busy { "Saving…" } else if failed { "Couldn't save" } else if saved { "Saved" } else { "Save" };
        let save_lead = if saved { Some(icons::CHECK) } else { None };
        let save_clickable = live && !saved;
        let save_enabled = live || awui.busy || saved || failed;
        let mut save = crate::ui::small_action(t, "awui-bar-save", save_label, save_tone, save_enabled, save_lead).w(109.0);
        if save_clickable {
            save = save.on_press(|s: &mut State| s.save_awui_settings());
        } else if awui.busy || saved {
            save = save.aria_disabled(true);
        }
        let add = if live { crate::ripple::on(add, "awui-bar-add", 8.0, t.text, 0.12) } else { add };
        let save = if save_clickable { crate::ripple::on(save, "awui-bar-save", 8.0, t.bg, 0.20) } else { save };
        return row()
            .key("settings-save")
            .w_full()
            .h(SAVE_H)
            .px(if compact { 8.0 } else { 18.0 })
            .py(10.0)
            .gap(8.0)
            .center_y()
            .border_sides([1.0, 0.0, 0.0, 0.0], t.hairline_strong())
            .child(version_label(s))
            .child(el().grow(1.0))
            .child(text(words).font(theme::small()).color(tint).wrap().min_w(0.0).shrink())
            .child(add)
            .child(save);
    }
    let dirty = st.dirty();
    let blocked = st.issue();
    // A limited session (or a server that cannot write config.yml) may read but not save.
    let editable = st.draft.as_ref().is_some_and(|draft| draft.view().editable && draft.view().writable);
    let (words, tint) = if let Some(refusal) = &st.refusal {
        (refusal.clone(), t.danger)
    } else if let Some(issue) = &blocked {
        (issue.clone(), t.danger)
    } else if st.saving {
        ("Saving…".to_string(), t.muted)
    } else if let Some(note) = &st.restart_note {
        (note.clone(), t.warn)
    } else if st.saved {
        // The web's `settings-foot-state`: Saved. / Unsaved changes, and silence otherwise.
        ("Saved.".to_string(), t.ok)
    } else if !editable {
        ("These settings are read-only here: this server cannot write config.yml.".to_string(), t.muted)
    } else if dirty {
        ("Unsaved changes".to_string(), t.text_2)
    } else {
        (String::new(), t.muted)
    };
    let ready = editable && dirty && !st.saving && blocked.is_none();
    let discard_enabled = editable && dirty && !st.saving;
    let mut discard = crate::ui::small_action(t, "discard-button", "Discard", crate::ui::SmallTone::Ghost, discard_enabled, None);
    if discard_enabled {
        discard = discard.on_press(|s: &mut State| {
            if let Some(d) = s.settings.draft.as_mut() {
                d.discard();
            }
            s.settings.reseed();
            s.settings.refusal = None;
            s.settings.saved = false;
        });
    }
    let discard = if discard_enabled { crate::ripple::on(discard, "discard-button", 8.0, t.text, 0.12) } else { discard };
    let failed = st.refusal.is_some();
    let saved = st.saved && !dirty && !st.saving;
    let save_tone = if st.saving || !failed && !saved { crate::ui::SmallTone::Primary } else if failed { crate::ui::SmallTone::Failed } else { crate::ui::SmallTone::Saved };
    let save_label = if st.saving { "Saving…" } else if failed { "Couldn't save" } else if saved { "Saved" } else { "Save" };
    let save_lead = if saved { Some(icons::CHECK) } else { None };
    let save_clickable = !st.saving && !saved && ready;
    let save_enabled = save_clickable || st.saving || saved;
    let mut save = crate::ui::small_action(t, "save-button", save_label, save_tone, save_enabled, save_lead).w(109.0);
    if save_clickable {
        save = save.on_press(|s: &mut State| s.save_settings());
    } else if st.saving || saved {
        save = save.aria_disabled(true);
    }
    let save = if save_clickable { crate::ripple::on(save, "save-button", 8.0, t.bg, 0.20) } else { save };
    let bar = row()
        .key("settings-save")
        .w_full()
        .h(SAVE_H)
        .px(if compact { 8.0 } else { 18.0 })
        .py(10.0)
        .gap(8.0)
        .center_y()
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hairline_strong())
        .child(version_label(s))
        .child(el().grow(1.0));
    if !editable {
        // The web drops the buttons entirely when there is nothing to save to; the words stay.
        return bar.child(text(words).font(theme::small()).color(tint).wrap().min_w(0.0).shrink());
    }
    bar.child(text(words).font(theme::small()).color(tint).wrap().min_w(0.0).shrink())
        .child(row().key("settings-discard").child(discard))
        .child(save)
}

/// The overlay: the dim, and the room over it.
///
/// The web's outer bounds (`settings.css`): the room is `min(1240px, 100vw - 64px)` wide at every
/// window size (32 px of page on each side, a phone included). Above 640 px the whole dialog is
/// exactly `min(100dvh - 230px, 880px)` high, so switching sections never resizes it; at 640 and
/// below the sheet caps at `min(70dvh, 640px)` and shows one pane at a time (`phone` here).
fn dialog_geometry(window: (f32, f32)) -> (f32, f32, bool) {
    let w = (window.0 - 64.0).min(1240.0);
    let phone = window.0 <= 640.0;
    let h = if phone { (window.1 * 0.70).min(640.0) } else { (window.1 - 230.0).min(880.0) };
    (w, h, phone)
}

/// The room's own chrome as the web's grid rows measure it: the title block (16 px over the head,
/// an 8 px gap under it) and the Save bar (1 px rule, 10 + 28 + 14). The close button is 34 px on a
/// wide window and 38 under the web's ≤819 px rules, which is what changes the head's height.
#[cfg(test)]
fn head_height(narrow: bool) -> f32 {
    16.0 + if narrow { 38.0 } else { 34.0 } + 8.0
}
const SAVE_H: f32 = 53.0;

pub fn dialog(s: &State, window: (f32, f32)) -> El {
    let t = &s.theme;
    let (w, h, phone) = dialog_geometry(window);
    let narrow = window.0 < 820.0;
    // The web's head: the title's 16 px line against the close button, with no rule under it —
    // the panes below carry the only horizontal edges (the rail's right rule and the Save bar's top).
    let head = row()
        .key("settings-head")
        .w_full()
        .h(if narrow { 38.0 } else { 34.0 })
        .center_y()
        .child(text("Settings").font(TextStyle::new(16.0, 600.0).lh(24.0)).color(t.text))
        .child(el().grow(1.0))
        .child(icon_button("settings-close", icons::X, "Close settings", t.muted, t).on_press(|s: &mut State| s.settings.open = false));
    // The phone's way back from a section to the list (the web's `.settings-back`).
    let back = row()
        .key("settings-back")
        .role("button")
        .label("Sections".to_string())
        .focusable(true)
        .w_full()
        .pb(10.0)
        .gap(6.0)
        .center_y()
        .on_press(|s: &mut State| s.settings.detail = false)
        .child(icon("g", icons::CHEVRON_LEFT, 13.0, t.text_2))
        .child(text("Sections").font(theme::small()).color(t.text_2));
    let pane = col()
        .key("settings-pane")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .scroll(ScrollSpec { stick_bottom: false })
        .child(
            col()
                .w_full()
                .items_center()
                .px(if phone { 18.0 } else { 40.0 })
                .pt(if phone { 14.0 } else { 28.0 })
                .pb(if phone { 40.0 } else { 56.0 })
                .children(if phone { vec![back, section(s)] } else { vec![section(s)] }),
        );
    let mut body = row().key("settings-body").w_full().grow(1.0).min_h(0.0);
    // One pane at a time on a phone: the rail is the list until a section opens the detail.
    if !phone {
        body = body.child(rail(s, false));
    } else if !s.settings.detail {
        body = body.child(rail(s, true));
    }
    if !phone || s.settings.detail {
        body = body.child(pane);
    }
    let room = col()
        .key("settings-room")
        .w(w)
        .h(h)
        .radius(14.0)
        .clip_rounded(14.0)
        .fill(t.card())
        .border(1.0, t.hairline())
        .shadow(2.0, 6.0, t.shadow_near()).shadow(16.0, 40.0, t.shadow_far())
        .on_escape(|s: &mut State, _tx: &mut rune::Tx| s.settings.open = false)
        // The web's dialog-in: rise 18 px into place on the spring, no scale, so its
        // text stays sharp; out quick on the shut curve, retained by the kit.
        .transition(theme::dialog())
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .child(col().key("settings-head-block").w_full().pt(16.0).pb(8.0).px(18.0).child(head))
        .child(body)
        .child(save_bar(s, phone));
    let scrim = col()
        .key("settings-scrim")
        .absolute(0.0, 0.0)
        .w(window.0)
        .h(window.1)
        .center()
        .on_press(|s: &mut State| s.settings.open = false)
        .child(room);
    crate::dialog::modal(scrim, "settings", window, Color::p3(0.0, 0.0, 0.0).alpha(0.40))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_room_matches_the_webs_outer_bounds_at_every_width() {
        // Web at 1280x800: 1216x570 (1240 cap untouched by the 64 px page, height 800 - 230).
        assert_eq!(dialog_geometry((1280.0, 800.0)), (1216.0, 570.0, false));
        // Web at 960x720: 896x490.
        assert_eq!(dialog_geometry((960.0, 720.0)), (896.0, 490.0, false));
        // The 1240 px cap and the 880 px body cap.
        assert_eq!(dialog_geometry((1600.0, 1200.0)), (1240.0, 880.0, false));
        // The web's list/detail switch is at 640, never at 744: both of these are two-pane.
        assert_eq!(dialog_geometry((744.0, 800.0)), (680.0, 570.0, false));
        assert_eq!(dialog_geometry((743.0, 800.0)), (679.0, 570.0, false));
        assert_eq!(dialog_geometry((641.0, 800.0)), (577.0, 570.0, false));
        // At 640 the sheet caps at 70% of the window (the web's min(70dvh, 640px)).
        assert_eq!(dialog_geometry((640.0, 800.0)), (576.0, 560.0, true));
        // Web at 390x844: 326 wide, capped at 590.8 (the 16 px phone margin does not exist).
        assert_eq!(dialog_geometry((390.0, 844.0)), (326.0, 590.8, true));
        // A tall narrow window never lets the sheet pass 640 px.
        assert_eq!(dialog_geometry((390.0, 1200.0)), (326.0, 640.0, true));
    }

    #[test]
    fn the_head_and_save_bar_are_the_webs_grid_rows() {
        // Web's rows at 1280: 16 + 34 + 8 above the panes; 53 for the Save bar.
        assert_eq!(head_height(false), 58.0);
        // At <=819 px the close button grows to 38, so the whole block does.
        assert_eq!(head_height(true), 62.0);
        assert_eq!(SAVE_H, 53.0);
    }

    #[test]
    fn the_sample_draft_starts_clean_and_a_switch_makes_it_dirty() {
        let mut draft = sample_draft();
        assert!(!draft.dirty());
        assert_eq!(draft.view().harnesses.len(), 8);
        assert!(draft.set_harness_enabled("grok", false));
        assert!(draft.dirty());
        assert_eq!(draft.patch()["harnessesOff"], serde_json::json!(["grok"]));
        draft.discard();
        assert!(!draft.dirty());
    }

    #[test]
    fn the_last_enabled_agent_cannot_be_switched_off() {
        let mut draft = sample_draft();
        let ids: Vec<String> = draft.view().harnesses.iter().map(|h| h.id.clone()).collect();
        for id in &ids[..ids.len() - 1] {
            draft.set_harness_enabled(id, false);
        }
        assert!(!draft.set_harness_enabled(&ids[ids.len() - 1], false), "one agent must stay on");
    }

    #[test]
    fn typed_lists_and_numbers_reach_the_patch_as_the_web_sends_them() {
        let mut draft = sample_draft();
        let mut fields = Fields::of(&draft);
        assert_eq!(fields.roots.text, "~/projects");
        fields.roots = TextEdit::new("  ~/projects \n\n~/work  ");
        fields.port = TextEdit::new("4800");
        fields.username = TextEdit::new(" me ");
        fields.timeout = TextEdit::new("");
        fields.apply(&mut draft);
        let patch = draft.patch();
        assert_eq!(patch["workspaceRoots"], serde_json::json!(["~/projects", "~/work"]));
        assert_eq!(patch["port"], serde_json::json!(4800));
        assert_eq!(patch["username"], serde_json::json!("me"));
        assert!(patch.get("normalizerTimeoutMs").is_none(), "an empty timeout that was already empty is no change");
    }

    #[test]
    fn a_typed_key_is_sent_and_an_empty_one_keeps_the_stored_key() {
        let mut st = SettingsState { draft: Some(sample_draft()), ..Default::default() };
        st.reseed();
        assert!(!st.dirty());
        st.fields.jev_key = TextEdit::new("  sk-new  ");
        st.fields.cf_token = TextEdit::new("   ");
        assert_eq!(st.secrets(), vec![("normalizerJevApiKey", "sk-new".to_string())]);
        assert!(st.dirty());
        st.reseed();
        assert!(st.secrets().is_empty(), "a read or save forgets what was typed");
    }

    #[test]
    fn look_layout_and_delegation_edits_reach_the_patch() {
        let mut draft = sample_draft();
        assert!(!draft.dirty());
        draft.values.font = Some(awui_client::UiFont::System);
        draft.values.chat_width = Some(awui_client::ChatWidth::Wide);
        draft.values.autocollapse_sidebar = false;
        draft.values.herdr = false;
        draft.values.orchestration_enabled = false;
        draft.values.auto_resume = false;
        let mut fields = Fields::of(&draft);
        fields.allowed_models = TextEdit::new("pi/*\nclaude/sonnet*");
        fields.denied_models = TextEdit::new("grok/*");
        fields.apply(&mut draft);
        let patch = draft.patch();
        assert_eq!(patch["font"], serde_json::json!("system"));
        assert_eq!(patch["chatWidth"], serde_json::json!("wide"));
        assert_eq!(patch["autocollapseSidebar"], serde_json::json!(false));
        assert_eq!(patch["herdr"], serde_json::json!(false));
        assert_eq!(patch["orchestrationEnabled"], serde_json::json!(false));
        assert_eq!(patch["autoResume"], serde_json::json!(false));
        assert_eq!(patch["orchestrationAllowedModels"], serde_json::json!(["pi/*", "claude/sonnet*"]));
        assert_eq!(patch["orchestrationDeniedModels"], serde_json::json!(["grok/*"]));
    }

    #[test]
    fn a_device_flag_flips_in_the_devices_own_store_and_survives_a_reload() {
        let dir = std::env::temp_dir().join(format!("awui-rune-device-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut prefs = crate::prefs::Prefs::at(dir.join("prefs.json"));
        assert!(!prefs.flag("chime"));
        assert!(flip_device_pref(&mut prefs, "chime"));
        assert!(crate::prefs::Prefs::at(dir.join("prefs.json")).flag("chime"));
        assert!(!flip_device_pref(&mut prefs, "chime"), "a second flip turns it back off");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
