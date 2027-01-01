//! Device-independent Settings data and the local draft behind a native Save action.
//!
//! `/api/settings` owns config.yml and every validation decision. This model owns no IO or
//! terminal state: it joins the saved document with bootstrap's harness availability,
//! keeps textual form fields as typed, and emits only changed keys in the web dialog's wire shape.
//! Passwords and provider keys remain write-only; a blank replacement is omitted, never a deletion.

use awui_client::{ApiError, HarnessStatus, NormalizerBackend, RestartSetting, ServerSettings, SettingsValues};
use serde_json::{Map, Number, Value, json};

/// One harness in Settings → Agents. `detail` is a display hint, not an inferred availability flag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HarnessView {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub available: bool,
    pub detail: String,
}

/// Only sign-in state crosses this boundary. Neither the stored password nor its hash is returned.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemoteSignInView {
    pub username: String,
    pub has_password: bool,
}

/// The server's part of Settings. Device-local scheme, motion and notification choices stay out.
/// `state_folder` is optional because neither current Settings response reports it; callers can
/// supply it from a trusted environment, never infer it from workspace roots or this machine.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsView {
    pub editable: bool,
    pub writable: bool,
    pub can_restart: bool,
    pub needs_restart: bool,
    pub restart_pending: Vec<RestartSetting>,
    pub env_overrides: Vec<String>,
    pub harnesses: Vec<HarnessView>,
    pub listen_address: String,
    pub remote_sign_in: RemoteSignInView,
    pub workspace_roots: Vec<String>,
    pub allowed_hosts: Vec<String>,
    pub allowed_tailscale_users: Vec<String>,
    pub state_folder: Option<String>,
    /// `server.values` holds draft values after `SettingsDraft::view`; `values()` reads them without duplication.
    pub server: ServerSettings,
    /// Bootstrap's original rows, retained so creating a draft cannot degrade availability to placeholders.
    harness_statuses: Vec<HarnessStatus>,
}

impl SettingsView {
    /// The bootstrap statuses joined with the saved document, without routing through its compact display rows.
    pub fn harness_statuses(&self) -> &[HarnessStatus] { &self.harness_statuses }
    /// The complete server values, including appearance fields without a separate section.
    pub fn values(&self) -> &SettingsValues { &self.server.values }

    /// Join the two real server reads. Bootstrap supplies executable status; Settings supplies enabled flags and order.
    pub fn from_responses(server: ServerSettings, harnesses: &[HarnessStatus]) -> Self {
        let mut view = view_of(&server, harnesses, None);
        view.harness_statuses = harnesses.to_vec();
        view
    }

    /// Attach an explicitly known state folder. This is optional data, not a filesystem lookup.
    pub fn with_state_folder(mut self, state_folder: impl Into<String>) -> Self {
        self.state_folder = Some(state_folder.into());
        self
    }

    /// Match the web Save bar's wording while retaining future restart keys verbatim.
    pub fn restart_message(&self) -> Option<String> {
        if self.restart_pending.is_empty() {
            return None;
        }
        let fields = self.restart_pending.iter().map(|setting| restart_label(setting)).collect::<Vec<_>>().join(", ");
        Some(format!("Saved; takes effect after a restart: {fields}."))
    }
}

/// A changed Settings form. Public typed values let a native control edit one field directly;
/// the port and four normalizer numeric fields stay strings so an invalid draft is not silently
/// rounded or replaced by a plausible value before the server gets to refuse it.
#[derive(Clone, Debug)]
pub struct SettingsDraft {
    baseline: ServerSettings,
    /// Original roles for this structured document, so absence and explicit null remain distinct.
    role_wire: Vec<Value>,
    harnesses: Vec<HarnessStatus>,
    /// An absent saved section never becomes a defaults write; an intentional edit still emits it.
    fallback_seen: bool,
    state_folder: Option<String>,
    pub values: SettingsValues,
    pub port: String,
    pub password: String,
    pub remove_password: bool,
    pub normalizer_min_choice_probability: String,
    pub normalizer_min_noul: String,
    pub normalizer_timeout_ms: String,
    pub normalizer_requests_per_hour: String,
    /// `harnessCheckMinutes` as typed: an integer 0-1440, saved as a number (`0` is never).
    pub harness_check_minutes: String,
}

impl SettingsDraft {
    /// Decode a live Settings document, then retain its exact role entries for the draft PATCH.
    pub fn from_value(value: Value, harnesses: &[HarnessStatus]) -> Result<Self, serde_json::Error> {
        let role_wire = roles_from_value(&value);
        let fallback_seen = value.get("values").and_then(Value::as_object).is_some_and(|values| values.contains_key("fallbacks"));
        let mut draft = Self::from_responses(serde_json::from_value(value)?, harnesses);
        draft.role_wire = role_wire;
        draft.fallback_seen = fallback_seen;
        Ok(draft)
    }

    pub fn new(view: &SettingsView) -> Self {
        let values = view.values().clone();
        Self {
            role_wire: values.orchestration_roles.iter().map(role_wire).collect(),
            fallback_seen: values.fallbacks != awui_client::FallbackSettings::default(),
            baseline: view.server.clone(),
            harnesses: view.harness_statuses.clone(),
            state_folder: view.state_folder.clone(),
            port: values.port.to_string(),
            normalizer_min_choice_probability: values.normalizer_min_choice_probability.to_string(),
            normalizer_min_noul: values.normalizer_min_noul.to_string(),
            normalizer_timeout_ms: values.normalizer_timeout_ms.map_or_else(String::new, |value| value.to_string()),
            normalizer_requests_per_hour: values.normalizer_requests_per_hour.to_string(),
            password: String::new(),
            remove_password: false,
            harness_check_minutes: values.harness_check_minutes.to_string(),
            values,
        }
    }

    /// Preserve the actual availability and detail fields, not only the tiny joined rows a view exposes.
    pub fn from_responses(server: ServerSettings, harnesses: &[HarnessStatus]) -> Self {
        let mut draft = Self::new(&SettingsView::from_responses(server, harnesses));
        draft.harnesses = harnesses.to_vec();
        draft
    }

    /// A readable projection after a local edit. No save is claimed by this method.
    /// The values as last saved, without this draft's edits.
    pub fn saved_values(&self) -> &SettingsValues { &self.baseline.values }

    pub fn view(&self) -> SettingsView {
        let mut server = self.baseline.clone();
        server.values = self.values.clone();
        let mut view = view_of(&server, &self.harnesses, self.state_folder.clone());
        view.harness_statuses = self.harnesses.clone();
        view.remote_sign_in.username = self.values.username.trim().to_string();
        view.remote_sign_in.has_password = if self.remove_password { false } else { self.values.has_password || !self.password.is_empty() };
        view.listen_address = format!("{}:{}", self.values.host.as_str(), self.port.trim());
        view
    }

    /// The baseline's pending values, not unsaved edits. A refused save never claims a restart itself.
    pub fn needs_restart(&self) -> bool { !self.baseline.restart_pending.is_empty() }

    /// Whether the server's settings are editable at all (the web's `server.editable`); a profile
    /// list's duplicate-name issue only matters when a save could carry it.
    pub fn editable(&self) -> bool { self.baseline.editable }

    pub fn dirty(&self) -> bool { !self.patch().as_object().is_some_and(Map::is_empty) }

    /// Only changed keys, as `SettingsDialog.tsx`'s `patchOf` sends them. The server remains the
    /// authority on schema validation: malformed numeric text stays a string for it to reject.
    pub fn patch(&self) -> Value {
        let current = serde_json::to_value(&self.values).unwrap_or(Value::Null);
        let saved = serde_json::to_value(&self.baseline.values).unwrap_or(Value::Null);
        let empty = Map::new();
        let current = current.as_object().unwrap_or(&empty);
        let saved = saved.as_object().unwrap_or(&empty);
        let mut patch = Map::new();
        for key in SCALAR_PATCH_FIELDS {
            let now = match *key {
                "orchestrationRoles" => Value::Array(self.values.orchestration_roles.iter().enumerate().map(|(index, role)| role_patch(role, self.role_wire.get(index))).collect()),
                "port" => number(self.port.trim()),
                "harnessCheckMinutes" => number(self.harness_check_minutes.trim()),
                "normalizerMinChoiceProbability" => number(self.normalizer_min_choice_probability.trim()),
                "normalizerMinNoul" => number(self.normalizer_min_noul.trim()),
                "normalizerTimeoutMs" if self.normalizer_timeout_ms.trim().is_empty() => Value::Null,
                "normalizerTimeoutMs" => number(self.normalizer_timeout_ms.trim()),
                "normalizerRequestsPerHour" => number(self.normalizer_requests_per_hour.trim()),
                "username" => json!(self.values.username.trim()),
                "voiceEndpoint" | "voiceModel" | "voiceSpeakModel" | "voiceSpeakVoice" | "voiceWhisperModel" => {
                    json!(current.get(*key).and_then(Value::as_str).map(str::trim).unwrap_or_default())
                }
                "voiceLanguage" => {
                    let language = current.get(*key).and_then(Value::as_str).map(str::trim).unwrap_or_default();
                    json!(if language.is_empty() { "auto" } else { language })
                }
                "normalizerEndpoint" | "normalizerJevBaseUrl" | "normalizerJevModel" | "normalizerCloudflareAccountId" | "normalizerDecisionModel" | "normalizerApiBaseUrl" | "normalizerApiModel" | "memoryDir" => {
                    json!(current.get(*key).and_then(Value::as_str).map(str::trim).unwrap_or_default())
                }
                _ => current.get(*key).cloned().unwrap_or(Value::Null),
            };
            let before = if *key == "orchestrationRoles" { Value::Array(self.baseline.values.orchestration_roles.iter().enumerate().map(|(index, role)| role_patch(role, self.role_wire.get(index))).collect()) }
                else if *key == "fallbacks" && self.fallback_seen { saved.get(*key).cloned().unwrap_or(Value::Null) }
                else if *key == "fallbacks" { Value::Null }
                else { saved.get(*key).cloned().unwrap_or(Value::Null) };
            // `patchOf` normalizes an unset text scale to 1: selecting Default over a saved
            // null writes nothing, and changing a saved non-default back to 1 writes 1.
            let changed = if *key == "textScale" { now.as_f64().unwrap_or(1.0) != before.as_f64().unwrap_or(1.0) } else { now != before };
            if changed {
                let now = if *key == "orchestrationRoles" { role_defaults_for_changed_roles(now) } else { now };
                // The list as it loaded: the server refuses a save over roles an agent changed since.
                if *key == "orchestrationRoles" { patch.insert("orchestrationRolesBase".into(), serde_json::to_value(&self.baseline.values.orchestration_roles).unwrap_or_default()); }
                patch.insert((*key).to_string(), now);
            }
        }
        if self.remove_password {
            patch.insert("password".into(), Value::Null);
        } else if !self.password.is_empty() {
            patch.insert("password".into(), json!(self.password));
        }
        Value::Object(patch)
    }

    /// Match the web guard: a page must retain one enabled agent. Unknown ids change nothing.
    /// The returned bool says whether this edit was accepted and is now part of the draft.
    pub fn set_harness_enabled(&mut self, id: &str, enabled: bool) -> bool {
        if !self.harnesses.iter().any(|harness| harness.id == id) {
            return false;
        }
        let rows = harness_rows(&self.harnesses, &self.values, &self.baseline.harness_default_order);
        if !enabled && rows.iter().filter(|row| row.enabled).count() == 1 && rows.iter().any(|row| row.id == id && row.enabled) {
            return false;
        }
        self.values.harnesses_off.retain(|off| off != id);
        if !enabled && !self.values.harnesses_off.iter().any(|off| off == id) {
            self.values.harnesses_off.push(id.to_string());
        }
        true
    }

    /// Arrange by the same stable saved order as the web: named rows first, the rest in server order.
    /// This stores the complete visible order, which is the `harnessOrder` patch's whole-list shape.
    pub fn move_harness(&mut self, from: usize, to: usize) -> bool {
        let mut ids = harness_rows(&self.harnesses, &self.values, &self.baseline.harness_default_order).into_iter().map(|row| row.id).collect::<Vec<_>>();
        if from >= ids.len() || from == to.min(ids.len().saturating_sub(1)) {
            return false;
        }
        let id = ids.remove(from);
        ids.insert(to.min(ids.len()), id);
        if ids == self.values.harness_order {
            return false;
        }
        self.values.harness_order = ids;
        true
    }

    /// Go back to the server's default harness order: the web sends the whole list empty.
    pub fn reset_harness_order(&mut self) -> bool {
        if self.values.harness_order.is_empty() {
            return false;
        }
        self.values.harness_order.clear();
        true
    }

    /// Put one harness's freshly checked row in place (Settings → Agents' Check again), keeping its place.
    pub fn refresh_harness(&mut self, status: HarnessStatus) -> bool {
        let Some(row) = self.harnesses.iter_mut().find(|row| row.id == status.id) else {
            return false;
        };
        *row = status;
        true
    }

    /// Return to the last loaded or accepted server values, discarding write-only input too.
    pub fn discard(&mut self) {
        *self = Self { harnesses: self.harnesses.clone(), role_wire: self.role_wire.clone(), ..Self::new(&SettingsView::from_responses(self.baseline.clone(), &self.harnesses)) };
    }

    /// A successful PUT is the new baseline. Harness status is not guessed from Settings alone:
    /// either pass a freshly read list or retain the prior rows with their enabled display refreshed.
    pub fn saved(&mut self, response: ServerSettings, harnesses: Option<&[HarnessStatus]>) {
        if let Some(harnesses) = harnesses {
            self.harnesses = harnesses.to_vec();
        }
        self.role_wire = response.values.orchestration_roles.iter().map(role_wire).collect();
        self.fallback_seen = response.values.fallbacks != awui_client::FallbackSettings::default();
        self.baseline = response;
        self.discard();
    }

    /// Keep an HTTP refusal as readable UI state, and only inherited restart pending as its restart flag.
    /// The caller owns the draft independently, so the failed edit remains present for correction/retry.
    pub fn refusal(&self, error: &ApiError) -> SettingsSaveRefusal {
        SettingsSaveRefusal::from_error(error, &self.baseline)
    }
}

/// A save refusal for the footer. `needs_restart` describes an earlier accepted save still in the
/// loaded response; a rejection has not written the current edit, so it cannot create that state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsSaveRefusal {
    pub message: String,
    pub needs_restart: bool,
}

impl SettingsSaveRefusal {
    pub fn from_error(error: &ApiError, current: &ServerSettings) -> Self {
        let message = match error {
            ApiError::Http { code, message, .. } if code == "no_settings_folder" => {
                "This server runs without a settings folder, so there is nothing to save to.".to_string()
            }
            ApiError::Http { message, .. } if !message.trim().is_empty() => message.clone(),
            ApiError::Transport(message) if !message.trim().is_empty() => message.clone(),
            ApiError::Decode(message) => format!("The server's Settings answer could not be read: {message}"),
            _ => "Settings could not be saved.".to_string(),
        };
        Self { message, needs_restart: !current.restart_pending.is_empty() }
    }
}

fn role_defaults_for_changed_roles(value: Value) -> Value {
    let Some(roles) = value.as_array() else { return value };
    Value::Array(roles.iter().map(|role| {
        let mut object = role.as_object().cloned().unwrap_or_default();
        // A web role read has defaults in its draft, even when its saved YAML left these optional.
        object.entry("access").or_insert_with(|| json!("read-only"));
        object.entry("isolation").or_insert_with(|| json!("none"));
        for key in ["harness", "model", "thinkingLevel"] { object.entry(key).or_insert(Value::Null); }
        Value::Object(object)
    }).collect())
}

fn roles_from_value(value: &Value) -> Vec<Value> {
    value.pointer("/values/orchestrationRoles").and_then(Value::as_array).cloned().unwrap_or_default()
}

fn role_wire(role: &awui_client::DelegationRoleSettings) -> Value {
    // Serde omits optional fields on a raw config read. `rolePatchOf` maps missing access/isolation
    // to the form defaults and null missing targets, but that is not yet a config write.
    role_patch(role, None)
}

fn role_patch(role: &awui_client::DelegationRoleSettings, saved: Option<&Value>) -> Value {
    let mut object = saved.and_then(Value::as_object).cloned().unwrap_or_default();
    object.insert("id".to_string(), json!(role.id));
    object.insert("route".to_string(), json!(role.route));
    let baseline = saved.and_then(Value::as_object).cloned().unwrap_or_default();
    if saved.is_none() || role.prompt.is_some() { object.insert("prompt".to_string(), json!(role.prompt.clone().unwrap_or_default())); }
    if saved.is_none() || role.access.is_some() { object.insert("access".to_string(), json!(role.access.as_ref().map_or("read-only", awui_client::RoleAccess::as_str))); }
    if saved.is_none() || role.isolation.is_some() { object.insert("isolation".to_string(), json!(role.isolation.as_ref().map_or("none", awui_client::RoleIsolation::as_str))); }
    for key in ["harness", "model", "thinkingLevel"] {
        let value = match key { "harness" => &role.harness, "model" => &role.model, _ => &role.thinking_level };
        if value.is_some() || baseline.get(key).is_some_and(Value::is_null) || saved.is_none() { object.insert(key.to_string(), json!(value)); }
        else { object.remove(key); }
    }
    Value::Object(object)
}

fn number(text: &str) -> Value {
    // JavaScript Number("") is zero. Preserve that corner instead of changing what the web would send.
    if text.is_empty() {
        return json!(0);
    }
    if let Ok(integer) = text.parse::<i64>() {
        return json!(integer);
    }
    let Some(float) = text.parse::<f64>().ok().filter(|value| value.is_finite()) else { return json!(text) };
    // serde_json distinguishes integral and floating representations; JSON.stringify(Number("4800.0")) does not.
    // Do not emit an unchanged integer port merely because the user typed its decimal spelling.
    if float.fract() == 0.0 && (-9_007_199_254_740_992.0..=9_007_199_254_740_992.0).contains(&float) {
        return json!(float as i64);
    }
    Number::from_f64(float).map_or_else(|| json!(text), Value::Number)
}

/// What the chosen tool-card source still needs before it can be turned on; None when it is ready.
pub fn normalizer_missing(values: &SettingsValues) -> Option<&'static str> {
    let unset = |text: &str| text.trim().is_empty();
    match values.normalizer_backend {
        NormalizerBackend::LocalClefFlash if unset(&values.normalizer_endpoint) => Some("Set your decision server's address first."),
        NormalizerBackend::Agent if unset(&values.normalizer_agent_harness) => Some("Pick an agent first."),
        NormalizerBackend::OpenaiApi if unset(&values.normalizer_api_base_url) || unset(&values.normalizer_api_model) => Some("Set the API's address and model first."),
        _ => None,
    }
}

fn view_of(server: &ServerSettings, harnesses: &[HarnessStatus], state_folder: Option<String>) -> SettingsView {
    SettingsView {
        editable: server.editable,
        writable: server.writable,
        can_restart: server.can_restart,
        needs_restart: !server.restart_pending.is_empty(),
        restart_pending: server.restart_pending.clone(),
        env_overrides: server.env_overrides.clone(),
        harnesses: harness_rows(harnesses, &server.values, &server.harness_default_order),
        listen_address: format!("{}:{}", server.values.host.as_str(), server.values.port),
        remote_sign_in: RemoteSignInView { username: server.values.username.clone(), has_password: server.values.has_password },
        workspace_roots: server.values.workspace_roots.clone(),
        allowed_hosts: server.values.allowed_hosts.clone(),
        allowed_tailscale_users: server.values.allowed_tailscale_users.clone(),
        state_folder,
        harness_statuses: Vec::new(),
        server: server.clone(),
    }
}

fn arrange(mut rows: Vec<HarnessStatus>, default_order: &[String], order: &[String]) -> Vec<HarnessStatus> {
    let default_order: Vec<String> = if default_order.is_empty() { rows.iter().map(|row| row.id.clone()).collect() } else { default_order.to_vec() };
    let mut arranged: Vec<(usize, usize, HarnessStatus)> = rows.drain(..).enumerate().map(|(index, row)| {
        let default_at = default_order.iter().position(|id| id == &row.id).unwrap_or(default_order.len() + index);
        (default_at, index, row)
    }).collect();
    arranged.sort_by_key(|(at, index, _)| (*at, *index));
    let mut arranged: Vec<(usize, usize, HarnessStatus)> = arranged.into_iter().enumerate().map(|(index, (_, _, row))| {
        // A missing saved order is the bootstrap/default order, not a user change to emit on Save.
        let at = order.iter().position(|id| id == &row.id).unwrap_or(order.len() + index);
        (at, index, row)
    }).collect();
    // The secondary index makes duplicate future saved ids stable rather than dependent on sort internals.
    arranged.sort_by_key(|(at, index, _)| (*at, *index));
    arranged.into_iter().map(|(_, _, row)| row).collect()
}

fn harness_rows(harnesses: &[HarnessStatus], values: &SettingsValues, default_order: &[String]) -> Vec<HarnessView> {
    let ordered = arrange(harnesses.to_vec(), default_order, &values.harness_order);
    ordered.into_iter().map(|harness| {
        let enabled = !values.harnesses_off.contains(&harness.id);
        let detail = if !enabled {
            harness.version.as_ref().map_or_else(|| "Off".to_string(), |version| format!("Off · {version}"))
        } else if !harness.available {
            harness.reason.clone().unwrap_or_else(|| "Not available".to_string())
        } else {
            harness.version.clone().unwrap_or_else(|| "Ready".to_string())
        };
        HarnessView { id: harness.id, name: harness.display_name, enabled, available: harness.available, detail }
    }).collect()
}

fn restart_label(setting: &RestartSetting) -> &str {
    match setting {
        RestartSetting::Port => "port",
        RestartSetting::Host => "listening address",
        RestartSetting::Username => "username",
        RestartSetting::Password => "password",
        RestartSetting::WorkspaceRoots => "workspace roots",
        RestartSetting::AllowedHosts => "allowed hosts",
        RestartSetting::AllowedTailscaleUsers => "Tailscale users",
        RestartSetting::AcpAgents => "ACP agents",
        RestartSetting::HarnessLaunch => "agent commands and environments",
        RestartSetting::HarnessInstances => "agent instances",
        RestartSetting::Orchestration => "delegation limits",
        RestartSetting::OrchestrationRoles => "delegation roles",
        RestartSetting::Other(value) => value,
    }
}

/// These keys use the same value shape in the read and write document. Structured command entries
/// are intentionally absent: their read form has `envNames`, whereas a write takes secret env values,
/// so a generic diff must never turn those redacted names into a command or credential write.
const SCALAR_PATCH_FIELDS: &[&str] = &[
    "port", "host", "username", "workspaceRoots", "allowedHosts", "allowedTailscaleUsers",
    "theme", "themeScheme", "textScale", "chatWidth", "density", "sidebarStyle", "sidebarLayout", "toolStyle", "statusPlace", "followupMode", "autoResume", "promptSuggestions", "modelScores", "memoryEnabled", "memoryDir", "font", "tuiIcons",
    "autocollapseSidebar", "showStatusBar", "herdr", "desktopBackground",
    "orchestrationEnabled", "orchestrationAllowedModels", "orchestrationDeniedModels", "orchestrationRoles", "agentProfiles",
    "harnessOrder", "harnessesOff", "harnessCheckMinutes",
    "normalizerEnabled", "normalizerBackend", "normalizerEndpoint", "normalizerJevBaseUrl", "normalizerJevModel", "normalizerCloudflareAccountId",
    "normalizerMinChoiceProbability", "normalizerMinNoul", "normalizerCache", "normalizerTimeoutMs", "normalizerAllowFreeText",
    "normalizerDecisionModel", "normalizerAgentHarness", "normalizerAgentModel", "normalizerApiBaseUrl", "normalizerApiModel", "normalizerLiveProgress", "normalizerRequestsPerHour",
    "voiceProvider", "voiceEndpoint", "voiceModel", "voiceSpeakModel", "voiceSpeakVoice", "voiceWhisperModel", "voiceLanguage", "voiceShortcutMode",
    "fallbacks",
];

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn settings_text(port: u16) -> String {
        format!(r#"{{
            "editable": true, "writable": true, "canRestart": false, "launchEditable": true,
            "restartPending": [], "envOverrides": [], "harnessDefaultOrder": ["pi", "claude"], "futureServer": 1,
            "values": {{
                "port": {port}, "host": "127.0.0.1", "username": "", "hasPassword": false,
                "workspaceRoots": [], "allowedHosts": [], "allowedTailscaleUsers": [],
                "theme": "base16", "themeScheme": null, "textScale": null, "chatWidth": null, "density": null,
                "sidebarStyle": null, "sidebarLayout": null, "toolStyle": null, "statusPlace": null, "font": null,
                "autocollapseSidebar": true, "showStatusBar": false, "herdr": true, "desktopBackground": true,
                "orchestrationEnabled": true, "orchestrationAllowedModels": [], "orchestrationDeniedModels": [],
                "orchestrationRoles": [{{"id":"explorer","route":"Find paths.","harness":null,"model":null,"thinkingLevel":null,"maxDepth":0}}],
                "acpAgents": [], "harnessLaunch": [], "harnessInstances": [], "modelPrefs": {{}}, "agentProfiles": [],
                "harnessOrder": ["claude", "pi"], "harnessesOff": [], "harnessCheckMinutes": 0,
                "normalizerEnabled": false, "normalizerBackend": "local-clef-flash", "normalizerEndpoint": "",
                "normalizerJevBaseUrl": "https://api.typesafe.ai/v1/systemone", "normalizerJevModel": "jev-latest", "normalizerCloudflareAccountId": "",
                "normalizerMinChoiceProbability": 0.7, "normalizerMinNoul": 0.7, "normalizerCache": true, "normalizerTimeoutMs": null, "normalizerAllowFreeText": false,
                "hasJevKey": false, "hasCommandCodeKey": false, "hasCloudflareToken": false, "futureValue": {{"kept":true}}
            }}
        }}"#)
    }

    fn settings(port: u16) -> ServerSettings { serde_json::from_str(&settings_text(port)).unwrap() }

    fn harness(id: &str, name: &str, available: bool, version: Option<&str>) -> HarnessStatus {
        serde_json::from_value(json!({
            "id": id, "displayName": name, "available": available, "version": version,
            "reason": (!available).then_some("Install it on the server"), "capabilities": {}, "accent": "#808080"
        })).unwrap()
    }

    fn harnesses() -> Vec<HarnessStatus> { vec![harness("pi", "Pi", true, Some("1.8.0")), harness("claude", "Claude", false, Some("2.0.0"))] }

    #[test]
    fn the_view_joins_saved_preferences_with_bootstrap_availability() {
        let mut settings = settings(4783);
        settings.values.harnesses_off.push("claude".into());
        let view = SettingsView::from_responses(settings, &harnesses()).with_state_folder("/home/me/.local/state/awui");
        assert_eq!(view.listen_address, "127.0.0.1:4783");
        assert!(!view.needs_restart);
        assert_eq!(view.harnesses.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(), ["claude", "pi"]);
        assert_eq!(view.harnesses[0], HarnessView { id: "claude".into(), name: "Claude".into(), enabled: false, available: false, detail: "Off · 2.0.0".into() });
        assert_eq!(view.harnesses[1].detail, "1.8.0");
        assert_eq!(view.values().normalizer_backend, NormalizerBackend::LocalClefFlash);
        assert_eq!(normalizer_missing(view.values()), Some("Set your decision server's address first."));
        assert_eq!(view.state_folder.as_deref(), Some("/home/me/.local/state/awui"));
        let round_trip = SettingsDraft::new(&view);
        assert_eq!(round_trip.view().harnesses, view.harnesses, "new(view) keeps availability, names and display details");
        assert_eq!(round_trip.view().state_folder, view.state_folder);
    }

    #[test]
    fn saved_roles_seed_and_edit_without_losing_null_targets_or_defaults() {
        let mut draft = SettingsDraft::from_value(serde_json::from_str(&settings_text(4783)).unwrap(), &harnesses()).unwrap();
        let role = &draft.values.orchestration_roles[0];
        assert_eq!(role.id, "explorer");
        assert_eq!(role.route, "Find paths.");
        assert_eq!(role.access, None);
        assert_eq!(role.harness, None);
        assert_eq!(role.max_depth, Some(0));
        // An untouched saved document is not a save, and does not invent execution defaults.
        assert_eq!(draft.patch(), json!({}));
        draft.values.orchestration_roles[0].prompt = Some("Read only.".into());
        let patch = draft.patch();
        assert_eq!(patch["orchestrationRoles"], json!([{"id":"explorer","route":"Find paths.","prompt":"Read only.","access":"read-only","isolation":"none","harness":null,"model":null,"thinkingLevel":null,"maxDepth":0}]));
        // The list as it loaded rides along, so the server can refuse a save over roles an agent changed since.
        assert_eq!(patch["orchestrationRolesBase"][0]["route"], "Find paths.");
        assert!(patch["orchestrationRolesBase"][0].get("prompt").is_none_or(Value::is_null));
        draft.values.orchestration_roles[0].harness = Some("fake".into());
        assert_eq!(draft.patch()["orchestrationRoles"][0]["harness"], "fake");
        draft.values.orchestration_roles[0].harness = None;
        assert_eq!(draft.patch()["orchestrationRoles"][0]["harness"], Value::Null);
        draft.values.orchestration_roles.clear();
        assert_eq!(draft.patch()["orchestrationRoles"], json!([]));
    }

    #[test]
    fn the_patch_contains_only_changed_server_keys_and_uses_textarea_list_shape() {
        let mut draft = SettingsDraft::from_responses(settings(4783), &harnesses());
        assert!(!draft.dirty());
        assert_eq!(draft.patch(), json!({}));
        draft.values.followup_mode = Some(awui_client::FollowupMode::Queue);
        assert_eq!(draft.patch()["followupMode"], "queue");
        draft.values.followup_mode = None;
        assert_eq!(draft.patch()["followupMode"], Value::Null);
        draft.port = "4800".into();
        draft.values.username = " me \n".into();
        draft.values.workspace_roots = vec!["/home/me/code".into()];
        draft.values.allowed_tailscale_users = vec!["Me@Example.com".into()];
        draft.values.normalizer_enabled = true;
        draft.values.normalizer_endpoint = "  http://127.0.0.1:8080/systemone  ".into();
        draft.normalizer_timeout_ms = "1200.0".into();
        let patch = draft.patch();
        assert_eq!(patch, json!({
            "port": 4800, "username": "me", "workspaceRoots": ["/home/me/code"], "allowedTailscaleUsers": ["Me@Example.com"],
            "normalizerEnabled": true, "normalizerEndpoint": "http://127.0.0.1:8080/systemone", "normalizerTimeoutMs": 1200
        }));
        assert!(draft.dirty());
        assert!(draft.patch().get("harnessesOff").is_none());
        assert!(draft.patch().get("hasJevKey").is_none());
    }

    #[test]
    fn text_scale_default_does_not_leak_into_unrelated_saves() {
        let mut draft = SettingsDraft::from_responses(settings(4783), &harnesses());
        assert_eq!(draft.patch(), json!({}));
        draft.values.text_scale = Some(1.0);
        assert_eq!(draft.patch(), json!({}));
        draft.values.text_scale = Some(1.22);
        assert_eq!(draft.patch(), json!({"textScale":1.22}));
        let mut server = draft.view().server;
        server.values.text_scale = Some(1.22);
        let mut reset = SettingsDraft::from_responses(server, &harnesses());
        reset.values.text_scale = Some(1.0);
        assert_eq!(reset.patch(), json!({"textScale":1.0}));
        reset.values.text_scale = None;
        assert_eq!(reset.patch(), json!({"textScale":null}));
    }

    #[test]
    fn fallbacks_use_the_wire_defaults_and_only_a_changed_section_patches() {

        let mut draft = SettingsDraft::from_responses(settings(4783), &harnesses());
        assert_eq!(draft.values.fallbacks, awui_client::FallbackSettings::default());
        assert_eq!(draft.patch(), json!({}));
        draft.values.fallbacks.chain.push(awui_client::FallbackEntry { harness: "pi".into(), model: Some("acme/model".into()), thinking: Some("high".into()), ..Default::default() });
        draft.values.fallbacks.how = awui_client::FallbackHow::Copy;
        draft.values.fallbacks.on_limit = awui_client::FallbackOnLimit::Handoff;
        draft.values.fallbacks.max_hops = 16;
        assert_eq!(draft.patch(), json!({"fallbacks":{"chain":[{"harness":"pi","model":"acme/model","thinking":"high"}],"how":"copy","on_limit":"handoff","max_hops":16}}));
    }

    #[test]
    fn voice_fields_patch_only_what_changed_and_keep_the_saved_key() {
        let mut document: serde_json::Value = serde_json::from_str(&settings_text(4783)).unwrap();
        document["values"]["voiceProvider"] = json!("openai-compatible");
        document["values"]["voiceEndpoint"] = json!("https://api.openai.com/v1");
        document["values"]["voiceModel"] = json!("whisper-1");
        document["values"]["voiceLanguage"] = json!("auto");
        document["values"]["hasVoiceKey"] = json!(true);
        let server: ServerSettings = serde_json::from_value(document).unwrap();
        let mut draft = SettingsDraft::from_responses(server, &harnesses());
        draft.values.has_voice_key = true;
        assert_eq!(draft.patch(), json!({}), "a server-only key flag is never a write");
        draft.values.voice_provider = None;
        draft.values.voice_endpoint = "  https://speech.example/v1  ".into();
        draft.values.voice_language = "  ".into();
        draft.values.voice_shortcut_mode = awui_client::VoiceMode::Toggle;
        assert_eq!(draft.patch(), json!({"voiceProvider": null, "voiceEndpoint": "https://speech.example/v1", "voiceShortcutMode": "toggle"}), "only changed voice keys, trimmed, null clears the provider");
        draft.values.voice_language = "pt-BR".into();
        assert_eq!(draft.patch(), json!({"voiceProvider": null, "voiceEndpoint": "https://speech.example/v1", "voiceLanguage": "pt-BR", "voiceShortcutMode": "toggle"}));
        draft.discard();
        draft.values.voice_provider = Some(awui_client::VoiceProvider::WhisperCli);
        draft.values.voice_whisper_model = "  /models/ggml-base.bin  ".into();
        draft.values.voice_speak_model = " tts-1 ".into();
        draft.values.voice_speak_voice = " nova ".into();
        assert_eq!(draft.patch(), json!({"voiceProvider": "whisper-cli", "voiceWhisperModel": "/models/ggml-base.bin", "voiceSpeakModel": "tts-1", "voiceSpeakVoice": "nova"}));
    }

    #[test]
    fn normalizer_numeric_drafts_and_passwords_follow_write_only_semantics() {
        let mut draft = SettingsDraft::from_responses(settings(4783), &harnesses());
        draft.normalizer_timeout_ms.clear();
        draft.normalizer_timeout_ms = "1000".into();
        draft.normalizer_min_choice_probability.clear();
        let patch = draft.patch();
        assert_eq!(patch["normalizerTimeoutMs"].as_i64(), Some(1000));
        assert_eq!(patch["normalizerMinChoiceProbability"].as_f64(), Some(0.0));
        assert_eq!(patch.as_object().unwrap().len(), 2);
        draft = SettingsDraft::from_responses(settings(4783), &harnesses());
        draft.values.has_jev_key = true; // A server-only flag never becomes a replacement credential.
        assert_eq!(draft.patch(), json!({}));
        draft.password = "new pass".into();
        assert_eq!(draft.patch(), json!({"password":"new pass"}));
        draft.password.clear();
        draft.remove_password = true;
        assert_eq!(draft.patch(), json!({"password":null}));
        draft.values.extra.insert("futureValue".into(), json!({"changed":true}));
        assert_eq!(draft.patch(), json!({"password":null}), "unknown future wire keys remain data, not guessed writes");
        let mut invalid = SettingsDraft::from_responses(settings(4783), &harnesses());
        invalid.port = "no port".into();
        invalid.normalizer_timeout_ms = "never".into();
        assert_eq!(invalid.patch(), json!({"port":"no port","normalizerTimeoutMs":"never"}), "invalid text is refused as a value, never null that deletes a setting");
        invalid.discard();
        assert_eq!(invalid.patch(), json!({}));
    }

    #[test]
    fn agent_toggles_keep_one_enabled_and_moving_updates_the_whole_order() {
        let mut draft = SettingsDraft::from_responses(settings(4783), &harnesses());
        assert!(!draft.set_harness_enabled("missing", false));
        assert!(draft.set_harness_enabled("claude", false));
        assert_eq!(draft.patch(), json!({"harnessesOff":["claude"]}));
        assert!(!draft.set_harness_enabled("pi", false), "the last enabled agent stays on");
        assert_eq!(draft.patch(), json!({"harnessesOff":["claude"]}));
        assert!(draft.set_harness_enabled("claude", true));
        assert!(draft.move_harness(0, 1));
        assert_eq!(draft.view().harnesses.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(), ["pi", "claude"]);
        assert_eq!(draft.patch(), json!({"harnessOrder":["pi","claude"]}));
    }

    #[test]
    fn a_saved_response_rebases_the_form_and_reports_restart_without_clearing_it() {
        let mut draft = SettingsDraft::from_responses(settings(4783), &harnesses());
        draft.port = "4800".into();
        draft.password = "not saved again".into();
        draft.values.workspace_roots = vec!["/home/me/code".into()];
        draft.values.has_password = true;
        let mut accepted = settings(4800);
        accepted.values.workspace_roots = vec!["/home/me/code".into()];
        accepted.values.has_password = true;
        accepted.restart_pending = vec![RestartSetting::Port, RestartSetting::WorkspaceRoots, RestartSetting::Other("futureRestart".into())];
        draft.saved(accepted, None);
        assert!(draft.needs_restart());
        assert!(!draft.dirty());
        assert_eq!(draft.view().restart_message().unwrap(), "Saved; takes effect after a restart: port, workspace roots, futureRestart.");
        assert_eq!(draft.patch(), json!({}), "the write-only password is not repeated after success");
        assert_eq!(draft.view().remote_sign_in.has_password, true);
    }

    #[test]
    fn refusals_remain_readable_and_do_not_claim_a_restart_or_destroy_edits() {
        let reason = "Tool cards need a decision server address before they can be turned on";
        let error = ApiError::Http { status: 422, code: "invalid_settings".into(), message: reason.into() };
        let draft = SettingsDraft::from_responses(settings(4783), &harnesses());
        assert_eq!(draft.refusal(&error), SettingsSaveRefusal { message: reason.into(), needs_restart: false });
        let missing = ApiError::Http { status: 409, code: "no_settings_folder".into(), message: "AWUI_CONFIG_DIR is empty".into() };
        assert_eq!(draft.refusal(&missing).message, "This server runs without a settings folder, so there is nothing to save to.");
        let mut pending = settings(4783);
        pending.restart_pending.push(RestartSetting::Host);
        let pending = SettingsDraft::from_responses(pending, &harnesses());
        assert!(pending.refusal(&error).needs_restart, "an earlier accepted host change remains visible after a later failure");
        let changed = pending.clone();
        assert!(!changed.dirty(), "the fixture started clean; edit tracking is separate from the server refusal");
    }

    #[test]
    fn an_untouched_fallback_section_stays_empty_even_with_defaults_added_locally() {
        let mut draft = SettingsDraft::from_value(json!({"editable":true,"writable":true,"values":{"port":4783,"host":"127.0.0.1","username":"","hasPassword":false,"workspaceRoots":[],"allowedHosts":[],"allowedTailscaleUsers":[],"theme":null,"chatWidth":null,"density":null,"sidebarStyle":null,"toolStyle":null,"statusPlace":null,"font":null,"autocollapseSidebar":true,"showStatusBar":false,"herdr":true,"normalizerEnabled":false,"normalizerBackend":"local-clef-flash","normalizerEndpoint":"","normalizerJevBaseUrl":"","normalizerJevModel":"","normalizerCloudflareAccountId":"","normalizerMinChoiceProbability":0.7,"normalizerMinNoul":0.7,"normalizerCache":true,"normalizerAllowFreeText":false,"hasJevKey":false,"hasCommandCodeKey":false,"hasCloudflareToken":false}}), &[]).unwrap();
        assert!(draft.patch().get("fallbacks").is_none(), "an absent saved value is not a defaults write");
        draft.values.fallbacks.on_limit = awui_client::FallbackOnLimit::Wait;
        assert!(draft.patch().get("fallbacks").is_some(), "an intentional change is still sent");
    }
}

/// The Test's one line: what came back, in the fewest words that say whether it worked (`probeLine`).
pub fn probe_line(probe: &awui_client::NormalizerProbe) -> String {
    if !probe.ok {
        return format!("✗ {}", probe.error.as_deref().unwrap_or("no answer"));
    }
    let took = if probe.latency_ms >= 1000 { format!("{} s", crate::words::js_to_fixed(probe.latency_ms as f64 / 1000.0, 1)) } else { format!("{} ms", probe.latency_ms) };
    let answers = if probe.answers_seen.is_empty() { "none".to_string() } else { probe.answers_seen.join(", ") };
    format!("✓ {} · {} · {took} · {} input tokens · answers: {answers}", probe.backend, if probe.model.is_empty() { "?" } else { &probe.model }, probe.input_tokens)
}

/// The counters under the Test button (`statusLine`).
pub fn status_line(status: &awui_client::NormalizerStatus) -> String {
    let mut bits = vec![
        format!("backend {}", status.backend),
        format!("decisions {}", status.decisions),
        format!("cache: {} hits, {} asked", status.cache_hits, status.cache_misses),
        format!("{} input tokens", status.spent_input_tokens),
    ];
    if let Some(error) = &status.last_error {
        bits.push(format!("last error: {error}"));
    }
    bits.join(" · ")
}

#[cfg(test)]
mod probe_tests {
    use super::*;

    #[test]
    fn a_probe_reads_as_the_web_words_it() {
        let ok = awui_client::NormalizerProbe { ok: true, backend: "jev".into(), model: "jev-1.14.0".into(), latency_ms: 1250, input_tokens: 278, answers_seen: vec!["pass".into(), "fail".into()], ..Default::default() };
        assert_eq!(probe_line(&ok), "✓ jev · jev-1.14.0 · 1.3 s · 278 input tokens · answers: pass, fail");
        let fast = awui_client::NormalizerProbe { latency_ms: 400, model: String::new(), answers_seen: vec![], ..ok };
        assert_eq!(probe_line(&fast), "✓ jev · ? · 400 ms · 278 input tokens · answers: none");
        assert_eq!(probe_line(&awui_client::NormalizerProbe { error: Some("HTTP 401".into()), ..Default::default() }), "✗ HTTP 401");
        let status = awui_client::NormalizerStatus { backend: "jev".into(), last_error: Some("timeout".into()), cache_hits: 2, cache_misses: 5, decisions: 3, spent_input_tokens: 1390 };
        assert_eq!(status_line(&status), "backend jev · decisions 3 · cache: 2 hits, 5 asked · 1390 input tokens · last error: timeout");
    }
}
