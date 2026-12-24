//! Expiring guest links for one chat (`src/server/guests.ts`): one browser, a
//! text-only history, and messages the owner releases. State keeps SHA-256 of the
//! invitation and client keys and bounded pending texts, never a credential.
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use awui_core::workspaces::WorkspaceInfo;

/// A link's life: 24 hours.
pub const GUEST_TTL_MS: i64 = 24 * 60 * 60_000;
const MAX_GUESTS: usize = 32;
const MAX_MESSAGES: usize = 32;
const MAX_TEXT: usize = 4_000;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn hash(value: &str) -> String {
    Sha256::digest(value.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn random_hex(bytes: usize) -> String {
    let mut out = String::new();
    for _ in 0..bytes {
        let byte: u8 = rand::random();
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn random_key() -> String {
    use base64::Engine;
    let bytes: [u8; 32] = rand::random();
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// A guest refusal with the status and code its route sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestError {
    pub status: u16,
    pub code: &'static str,
    pub message: String,
}

impl GuestError {
    fn new(status: u16, code: &'static str, message: &str) -> Self {
        Self {
            status,
            code,
            message: message.to_string(),
        }
    }
}

/// One message a guest offered and the owner has not released or dismissed.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct PendingMessage {
    id: String,
    text: String,
    #[serde(rename = "clientId")]
    client_id: String,
    at: i64,
    state: String,
}

/// What a guest link opens: one chat.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct GuestRecord {
    id: String,
    #[serde(rename = "tokenHash")]
    token_hash: String,
    #[serde(rename = "browserHash")]
    browser_hash: Option<String>,
    #[serde(rename = "createdAt")]
    created_at: i64,
    #[serde(rename = "expiresAt")]
    expires_at: i64,
    #[serde(rename = "revokedAt")]
    revoked_at: Option<i64>,
    harness_id: String,
    native_id: String,
    workspace: WorkspaceInfo,
    title: String,
    #[serde(default,skip_serializing_if="Option::is_none")]
    page: Option<crate::pinned_pages::PageTarget>,
    messages: Vec<PendingMessage>,
}

/// A link as the owner and the guest both read it.
#[derive(Debug, Clone, Serialize)]
pub struct GuestView {
    pub id: String,
    pub title: String,
    #[serde(rename = "harnessId")]
    pub harness_id: String,
    #[serde(rename = "workspaceName")]
    pub workspace_name: String,
    #[serde(rename = "expiresAt")]
    pub expires_at: i64,
    #[serde(rename = "browserSession")]
    pub browser_session: &'static str,
    #[serde(skip_serializing_if="Option::is_none")]
    pub page: Option<crate::pinned_pages::PageTarget>,
    pub pending: Vec<Value>,
}

/// Every link this server made, and the ones still live.
#[derive(Debug)]
pub struct GuestStore {
    records: Mutex<Vec<GuestRecord>>,
    file: Option<PathBuf>,
}

impl GuestStore {
    pub fn open(file: Option<PathBuf>) -> Self {
        let mut records = Vec::new();
        if let Some(file) = &file
            && let Ok(text) = std::fs::read_to_string(file)
            && let Ok(data) = serde_json::from_str::<Value>(&text)
            && let Some(list) = data.get("guests").and_then(|g| g.as_array())
        {
            for raw in list {
                if let Ok(record) = serde_json::from_value::<GuestRecord>(raw.clone())
                    && trusted_record(&record)
                {
                    records.push(record);
                }
            }
        }
        let store = Self {
            records: Mutex::new(records),
            file,
        };
        store.prune();
        store
    }

    fn prune(&self) {
        if let Ok(mut records) = self.records.lock() {
            let now = now_ms();
            records.retain(|record| record.revoked_at.is_none() && record.expires_at > now);
        }
    }

    fn valid(&self, record: &GuestRecord) -> bool {
        record.revoked_at.is_none() && record.expires_at > now_ms()
    }

    fn view(&self, record: &GuestRecord) -> GuestView {
        GuestView {
            id: record.id.clone(),
            title: record.title.clone(),
            harness_id: record.harness_id.clone(),
            workspace_name: record.workspace.name.clone(),
            page: record.page.clone(),
            expires_at: record.expires_at,
            browser_session: if record.browser_hash.is_some() {
                "bound"
            } else {
                "unused"
            },
            pending: record
                .messages
                .iter()
                .filter(|message| message.state == "queued")
                .map(|message| json!({ "id": message.id, "text": message.text, "at": message.at }))
                .collect(),
        }
    }

    /// Make one link for a chat, returning its token (shown once) and the owner's view.
    pub fn create(
        &self,
        harness_id: &str,
        native_id: &str,
        workspace: WorkspaceInfo,
        title: &str,
    ) -> Result<(GuestView, String), GuestError> {
        self.prune();
        let mut records = self
            .records
            .lock()
            .map_err(|_| GuestError::new(500, "guest_failed", "The guest list is unavailable"))?;
        if records.len() >= MAX_GUESTS {
            return Err(GuestError::new(
                429,
                "guest_limit",
                "Revoke an older share before making another. At most 32 links are allowed.",
            ));
        }
        let id = random_hex(16);
        let token = random_key();
        let now = now_ms();
        let record = GuestRecord {
            id: id.clone(),
            token_hash: hash(&token),
            browser_hash: None,
            created_at: now,
            expires_at: now + GUEST_TTL_MS,
            revoked_at: None,
            harness_id: harness_id.to_string(),
            native_id: native_id.to_string(),
            workspace,
            title: title.to_string(),
            page:None,
            messages: Vec::new(),
        };
        let view = self.view(&record);
        records.push(record);
        drop(records);
        self.save();
        Ok((view, token))
    }

    /// A page-only invitation shares the existing bounded guest-record persistence.
    pub fn create_page(&self,owner:&crate::pinned_pages::Owner,render_id:&str,title:&str)->Result<(GuestView,String),GuestError>{
        if !crate::html_render::is_render_id(render_id){return Err(GuestError::new(400,"invalid_target","The page needs its stored render id"));}
        let (mut view,token)=self.create("page","",WorkspaceInfo{id:String::new(),path:String::new(),name:String::new(),direnv:None},title)?;
        self.prune();
        let mut records=self.records.lock().map_err(|_|GuestError::new(500,"guest_failed","The guest list is unavailable"))?;
        let target=crate::pinned_pages::PageTarget{owner:owner.clone(),render_id:render_id.into(),title:title.into()};
        let Some(record)=records.iter_mut().find(|record|record.id==view.id)else{return Err(GuestError::new(500,"guest_failed","The page link could not be made"));};
        record.page=Some(target.clone());view.page=Some(target);view.harness_id="page".into();record.harness_id="page".into();
        drop(records);self.save();Ok((view,token))
    }
    pub fn page_target(&self,guest_id:&str)->Result<crate::pinned_pages::PageTarget,GuestError>{
        let records=self.records.lock().map_err(|_|GuestError::new(500,"guest_failed","The guest list is unavailable"))?;
        records.iter().find(|record|record.id==guest_id&&self.valid(record)).and_then(|record|record.page.clone()).ok_or_else(||GuestError::new(403,"wrong_guest","This guest link opens a chat, not a pinned page"))
    }
    pub fn list_for_page(&self,owner:&crate::pinned_pages::Owner,render_id:&str)->Vec<GuestView>{
        self.prune();
        self.records.lock().map(|records|records.iter().filter(|record|record.page.as_ref().is_some_and(|page|page.owner==*owner&&page.render_id==render_id)).map(|record|self.view(record)).collect()).unwrap_or_default()
    }

    /// Claim a link for one browser; a link already claimed by another is refused.
    pub fn redeem(
        &self,
        token: &str,
        old_browser_key: Option<&str>,
    ) -> Result<(GuestView, String), GuestError> {
        if token.len() < 16 || token.len() > 100 {
            return Err(GuestError::new(
                410,
                "guest_expired",
                "Guest link expired or invalid",
            ));
        }
        let wanted = hash(token);
        let mut records = self
            .records
            .lock()
            .map_err(|_| GuestError::new(500, "guest_failed", "The guest list is unavailable"))?;
        let Some(record) = records
            .iter_mut()
            .find(|record| record.token_hash == wanted)
        else {
            return Err(GuestError::new(
                410,
                "guest_expired",
                "Guest link is expired or revoked",
            ));
        };
        if !self.valid(record) {
            return Err(GuestError::new(
                410,
                "guest_expired",
                "Guest link is expired or revoked",
            ));
        }
        let old_hash = old_browser_key.map(hash);
        if let Some(bound) = &record.browser_hash
            && Some(bound) != old_hash.as_ref()
        {
            return Err(GuestError::new(
                403,
                "guest_in_use",
                "This link was already claimed by another browser",
            ));
        }
        let browser_key = match (old_browser_key, &record.browser_hash) {
            (Some(key), Some(bound)) if *bound == hash(key) => key.to_string(),
            _ => random_key(),
        };
        record.browser_hash = Some(hash(&browser_key));
        let view = self.view(record);
        drop(records);
        self.save();
        Ok((view, browser_key))
    }

    /// The live link this browser claimed.
    pub fn session(&self, browser_key: &str) -> Result<GuestView, GuestError> {
        let wanted = hash(browser_key);
        let records = self
            .records
            .lock()
            .map_err(|_| GuestError::new(500, "guest_failed", "The guest list is unavailable"))?;
        records
            .iter()
            .find(|record| {
                record.browser_hash.as_deref() == Some(wanted.as_str()) && self.valid(record)
            })
            .map(|record| self.view(record))
            .ok_or_else(|| {
                GuestError::new(410, "guest_expired", "Guest session expired or revoked")
            })
    }

    /// The chat a guest's link opens (its harness and native id).
    /// The project folder a chat guest's session runs in, for a reader that opens no chat.
    pub fn workspace_path(&self, guest_id: &str) -> Option<String> {
        let records = self.records.lock().ok()?;
        records.iter().find(|record| record.id == guest_id && record.page.is_none()).map(|record| record.workspace.path.clone())
    }

    pub fn target(&self, guest_id: &str) -> Result<(String, String), GuestError> {
        let records = self
            .records
            .lock()
            .map_err(|_| GuestError::new(500, "guest_failed", "The guest list is unavailable"))?;
        let record = records
            .iter()
            .find(|record| record.id == guest_id && self.valid(record));
        record.filter(|record|record.page.is_none())
            .map(|record| (record.harness_id.clone(), record.native_id.clone()))
            .ok_or_else(|| GuestError::new(403, "wrong_guest", "This guest link opens a pinned page, not a chat"))
    }

    /// Queue one message for the owner's review, or replay an identical retry.
    pub fn offer(&self, browser_key: &str, client_id: &str, text: &str) -> Result<(), GuestError> {
        if client_id.len() < 6
            || client_id.len() > 64
            || !client_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(GuestError::new(
                400,
                "invalid_request_id",
                "Retry ids are bounded opaque strings",
            ));
        }
        let content = text.trim();
        // The cap is the same length the TypeScript server measures: UTF-16 units.
        let length: usize = content.chars().map(char::len_utf16).sum();
        if content.is_empty() || length > MAX_TEXT {
            return Err(GuestError::new(
                422,
                "invalid_guest_message",
                "Write up to 4,000 characters for the owner to evaluate",
            ));
        }
        let wanted = hash(browser_key);
        let mut records = self
            .records
            .lock()
            .map_err(|_| GuestError::new(500, "guest_failed", "The guest list is unavailable"))?;
        let Some(record) = records
            .iter_mut()
            .find(|record| record.browser_hash.as_deref() == Some(wanted.as_str()))
        else {
            return Err(GuestError::new(
                410,
                "guest_expired",
                "This guest session expired",
            ));
        };
        if !self.valid(record) {
            return Err(GuestError::new(
                410,
                "guest_expired",
                "This guest session expired",
            ));
        }
        if record.page.is_some() { return Err(GuestError::new(403,"wrong_guest","A page guest can only read the page")); }
        if record.messages.len() >= MAX_MESSAGES {
            return Err(GuestError::new(
                429,
                "guest_queue_limit",
                "Waiting queue is full; the owner must review a message before more can arrive",
            ));
        }
        if let Some(existing) = record
            .messages
            .iter()
            .find(|message| message.client_id == client_id)
        {
            if existing.text == content {
                return Ok(());
            }
            return Err(GuestError::new(
                409,
                "request_reused",
                "This retry id belongs to another message; exactly matching retries are replay-safe",
            ));
        }
        record.messages.push(PendingMessage {
            id: random_hex(8),
            text: content.to_string(),
            client_id: client_id.to_string(),
            at: now_ms(),
            state: "queued".to_string(),
        });
        drop(records);
        self.save();
        Ok(())
    }

    /// Take one queued message for sending; its text, or None when it is gone.
    pub fn claim(&self, guest_id: &str, message_id: &str) -> Option<String> {
        let mut records = self.records.lock().ok()?;
        let record = records.iter_mut().find(|record| record.id == guest_id)?;
        let message = record
            .messages
            .iter_mut()
            .find(|message| message.id == message_id && message.state == "queued")?;
        message.state = "sending".to_string();
        let text = message.text.clone();
        drop(records);
        self.save();
        Some(text)
    }

    pub fn mark_sent(&self, guest_id: &str, message_id: &str) {
        if let Ok(mut records) = self.records.lock()
            && let Some(record) = records.iter_mut().find(|record| record.id == guest_id)
            && let Some(message) = record
                .messages
                .iter_mut()
                .find(|message| message.id == message_id)
            && message.state == "sending"
        {
            message.state = "sent".to_string();
            drop(records);
            self.save();
        }
    }

    pub fn requeue(&self, guest_id: &str, message_id: &str) {
        if let Ok(mut records) = self.records.lock()
            && let Some(record) = records.iter_mut().find(|record| record.id == guest_id)
            && let Some(message) = record
                .messages
                .iter_mut()
                .find(|message| message.id == message_id)
            && message.state != "sent"
        {
            message.state = "queued".to_string();
            drop(records);
            self.save();
        }
    }

    pub fn dismiss(&self, guest_id: &str, message_id: &str) -> bool {
        let Ok(mut records) = self.records.lock() else {
            return false;
        };
        let Some(record) = records.iter_mut().find(|record| record.id == guest_id) else {
            return false;
        };
        let Some(message) = record
            .messages
            .iter_mut()
            .find(|message| message.id == message_id)
        else {
            return false;
        };
        if message.state == "sent" {
            return false;
        }
        message.state = "dismissed".to_string();
        drop(records);
        self.save();
        true
    }

    pub fn revoke(&self, guest_id: &str) -> bool {
        let Ok(mut records) = self.records.lock() else {
            return false;
        };
        let Some(record) = records.iter_mut().find(|record| record.id == guest_id) else {
            return false;
        };
        record.revoked_at = Some(now_ms());
        record.browser_hash = None;
        drop(records);
        self.save();
        true
    }

    /// The live links for one session.
    pub fn list(&self, harness_id: Option<&str>, native_id: Option<&str>) -> Vec<GuestView> {
        self.prune();
        let Ok(records) = self.records.lock() else {
            return Vec::new();
        };
        records
            .iter()
            .filter(|record| {
                record.page.is_none()
                    && harness_id.is_none_or(|id| record.harness_id == id)
                    && native_id.is_none_or(|id| record.native_id == id)
            })
            .map(|record| self.view(record))
            .collect()
    }

    fn save(&self) {
        let Some(file) = &self.file else { return };
        let Ok(records) = self.records.lock() else {
            return;
        };
        let data = json!({ "guests": records.clone() });
        let file = file.clone();
        drop(records);
        tokio::spawn(async move {
            let _ = awui_core::state::write_json(&file, &data).await;
        });
    }
}

/// A record a previous process wrote is only trusted when every field it needs is
/// the shape this server writes: a malformed row never becomes an owner selection.
fn trusted_record(record: &GuestRecord) -> bool {
    let hex = |value: &str, len: usize| {
        value.len() == len && value.chars().all(|c| c.is_ascii_hexdigit())
    };
    hex(&record.id, 32)
        && hex(&record.token_hash, 64)
        && record
            .browser_hash
            .as_ref()
            .is_none_or(|hash| hex(hash, 64))
        && !record.name_is_empty()
        && record.page.as_ref().is_none_or(|page|crate::html_render::is_render_id(&page.render_id)&&page.title.len()<=200&&crate::pinned_pages::Owner::of(page.owner.label(),&page.owner.id).as_ref()==Some(&page.owner))
        && record.messages.iter().all(|message| {
            !message.text.is_empty()
                && matches!(
                    message.state.as_str(),
                    "queued" | "sending" | "sent" | "dismissed"
                )
        })
}

impl GuestRecord {
    fn name_is_empty(&self) -> bool {
        // A link without a title is still a link (a chat titled later); only the
        // record's shape is checked here.
        false
    }
}

/// The guest history: only the chat's own words, never a call, a path, or a result.
pub fn guest_history(items: &[Value]) -> Vec<Value> {
    let mut out: Vec<Value> = items
        .iter()
        .filter(|item| matches!(item.get("kind").and_then(|k| k.as_str()), Some("user") | Some("assistant")))
        .map(|item| {
            let mut row = json!({
                "id": item.get("id").cloned().unwrap_or(Value::Null),
                "kind": item.get("kind").cloned().unwrap_or(Value::Null),
                "text": item.get("text").and_then(|t| t.as_str()).unwrap_or("").chars().take(16_384).collect::<String>(),
            });
            if let Some(at) = item.get("at") {
                row["at"] = at.clone();
            }
            row
        })
        .collect();
    if out.len() > 200 {
        out = out.split_off(out.len() - 200);
    }
    out
}

/// `guest-sessions.json` in the state folder.
pub fn guests_file_of(state_dir: &std::path::Path) -> PathBuf {
    state_dir.join("guest-sessions.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace() -> WorkspaceInfo {
        WorkspaceInfo {
            id: "w".into(),
            path: "/tmp".into(),
            name: "tmp".into(), direnv: None,
        }
    }

    #[test]
    fn one_browser_claims_a_link_and_a_retry_replays() {
        let store = GuestStore::open(None);
        let (view, token) = store.create("fake", "n1", workspace(), "Hello").unwrap();
        assert_eq!(view.browser_session, "unused");
        let (_, key) = store.redeem(&token, None).unwrap();
        assert!(store.redeem(&token, None).is_err());
        store.offer(&key, "guestmsg1", "please do this").unwrap();
        store.offer(&key, "guestmsg1", "please do this").unwrap();
        assert!(matches!(
            store.offer(&key, "guestmsg1", "other"),
            Err(GuestError {
                code: "request_reused",
                ..
            })
        ));
        let view = store.session(&key).unwrap();
        assert_eq!(view.pending.len(), 1);
        assert!(store.revoke(&view.id));
        assert!(store.session(&key).is_err());
    }
}
