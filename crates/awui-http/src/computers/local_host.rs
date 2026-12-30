//! The target side of linked-computer session reads.
//! A `LocalComputerHost` binds the trusted caller's grant to this application's state: the wire's
//! `LocalHost` trait deliberately receives no grant. There is no networking or transcript store here;
//! live chats and harness adapters remain the only sources of sessions and their events.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use tokio::sync::broadcast;

use awui_core::workspaces::{WorkspaceInfo, workspace_id};
use awui_harness::chats::{Chat, Frame};
use awui_harness::types::Adapter;
use awui_link::grants::Grant;
use awui_link::{protocol::*, rpc::RpcConnection};

use crate::app::AppState;

const MAX_SESSION_ID_CHARS: usize = 512;
const MAX_MODEL_KEY_CHARS: usize = 512;
const MAX_ROLE_DESCRIPTION_CHARS: usize = 2_000;

pub(crate) fn refusal(code: ErrorCode, message: impl Into<String>) -> LinkError { LinkError::new(code, message) }
fn forbidden(capability: Capability) -> LinkError { refusal(ErrorCode::Forbidden, format!("This computer's grant does not allow {}", capability_name(capability))) }
fn unsupported(method: &str) -> LinkError { refusal(ErrorCode::Unsupported, format!("{method} is not implemented on this computer")) }
fn internal() -> LinkError { refusal(ErrorCode::InternalError, "This computer could not read the session") }

fn capability_name(capability: Capability) -> &'static str {
    match capability {
        Capability::Discover => "discover", Capability::SessionsRead => "sessions.read", Capability::SessionsWrite => "sessions.write",
        Capability::TaskRun => "task.run", Capability::FsRead => "fs.read", Capability::FsWrite => "fs.write", Capability::TermOpen => "term.open",
    }
}

/// Everything the transport needs after an attach but the fixed L0 response has no fields for:
/// its ordered replay, its live receiver, and whether the caller may send commands.
/// `snapshot` is empty on a successful cursor resume, because replay carries that state instead.
/// How long a harness may take to name the session of a chat a linked computer opens: a cold Hermes needs about twenty
/// seconds on a busy machine. The caller waits longer (`remote_chats::OPEN_TIMEOUT`).
const SESSION_WAIT: std::time::Duration = std::time::Duration::from_secs(45);

#[derive(Debug)]
pub struct ChatAttachment {
    pub response: SessionAttachResponse,
    pub replay: Vec<Frame>,
    pub live: awui_harness::chats::Subscription,
    pub read_only: bool,
}

#[derive(Debug)]
pub struct FrameValue { pub id: u64, pub event: Value }
/// One framed push, projected with the same grant, path, image and size rules as replay.
pub type FrameProjection = Arc<dyn Fn(Value) -> Result<Option<Value>, LinkError> + Send + Sync>;
pub type CurrentGrant = Arc<std::sync::RwLock<Grant>>;
/// Projected replay plus the same one-frame transform for every subsequent live frame.
pub struct ProjectedAttachment {
    pub response: SessionAttachResponse,
    pub replay: Vec<FrameValue>,
    pub live: awui_harness::chats::Subscription,
    pub project: FrameProjection,
    /// A widened or narrowed viewer must be replaced by its currently permitted view.
    pub read_only: Arc<dyn Fn() -> bool + Send + Sync>,
    pub session_id: Option<String>,
    pub remote_chat_id: String,
}

/// The live half of an overview subscription, including the replay cursor already registered.
/// No background task is needed: dropping the receiver disconnects this viewer.
#[derive(Debug)]
pub struct OverviewAttachment {
    pub response: OverviewSubscribeResponse,
    pub live: broadcast::Receiver<Frame>,
}

/// Target-owned receipts and in-flight images. Each authenticated caller has its own
/// command and upload namespace.
#[derive(Clone, Default)]
pub struct SharedWrites {
    commands: Arc<std::sync::Mutex<HashMap<String, CachedCommand>>>,
    opens: Arc<std::sync::Mutex<HashMap<String, (String, String, SessionOpenResponse)>>>,
    uploads: Arc<std::sync::Mutex<HashMap<(String, String), PartialUpload>>>,
    image_tokens: Arc<std::sync::Mutex<HashMap<String,(String,String,String)>>>,
}
struct CachedCommand { caller: String, chat: String, command: SessionCommand, result: SessionCommandResponse }
struct PartialUpload { owner:String, name: String, mime: String, bytes: Vec<u8>, next: u32, total: u64 }
const EMPTY_CHAT_UPLOAD: &str = "__new__";
const MAX_UPLOAD_PARTS: usize = 32;

struct SessionRecord {
    adapter: Arc<dyn Adapter>,
    workspace: WorkspaceInfo,
    native_id: String,
    live: Option<Arc<Chat>>,
}

#[derive(Clone)]
pub struct LocalComputerHost {
    pub(crate) state: AppState,
    pub(crate) grant: Grant,
    name: Arc<String>,
    pub(crate) caller: Option<String>,
}

impl LocalComputerHost {
    pub fn new(state: AppState, grant: Grant) -> Self { Self::named(state, grant, computer_name()) }

    /// An explicit name is useful to the link manager once configuration and tests own it.
    pub fn named(state: AppState, grant: Grant, name: impl Into<String>) -> Self {
        Self { state, grant, name: Arc::new(name.into()), caller:None }
    }
    pub fn with_caller(mut self,caller:String)->Self{self.caller=Some(caller);self}

    pub(crate) fn require(&self, capability: Capability) -> Result<(), LinkError> {
        self.grant.allows(capability).then_some(()).ok_or_else(|| forbidden(capability))
    }

    fn folder_granted(&self, workspace: &WorkspaceInfo) -> bool {
        self.grant.resolve_path(Path::new(&workspace.path), &self.state.config().workspace_roots).is_ok()
    }

    fn harness_granted(&self, adapter: &dyn Adapter) -> bool { self.grant.harnesses.is_empty() || self.grant.harnesses.iter().any(|id| id == adapter.id()) }

    fn adapter_workspace(&self, real: PathBuf) -> WorkspaceInfo {
        WorkspaceInfo {
            id: workspace_id(&real),
            name: real.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(),
            path: real.to_string_lossy().into_owned(), direnv: None,
        }
    }

    pub(crate) fn visible_chat(&self, chat: &Arc<Chat>) -> bool {
        self.state.adapter_for(&chat.harness_id).is_some_and(|adapter|self.harness_granted(adapter.as_ref()))
            && self.folder_granted(&chat.workspace)
            && chat.side_id().is_none()
            && (!chat.is_hidden() || chat.lineage().is_some())
    }

    fn parse_id(request: &SessionHistoryRequest) -> Result<&str, LinkError> { Self::session_id(&request.session_id) }
    fn session_id(session_id: &str) -> Result<&str, LinkError> {
        if session_id.is_empty() || session_id.chars().count() > MAX_SESSION_ID_CHARS || session_id.contains('\0') {
            return Err(refusal(ErrorCode::InvalidParams, "sessionId must be a non-empty, bounded id"));
        }
        Ok(session_id)
    }

    fn native_id<'a>(session_id: &'a str, harness_id: &str) -> Result<&'a str, LinkError> {
        let (prefix, native_id) = session_id.split_once(':').ok_or_else(|| refusal(ErrorCode::InvalidParams, "A session id names its harness"))?;
        if prefix != harness_id || native_id.is_empty() { return Err(refusal(ErrorCode::NotFound, "Session not found")); }
        Ok(native_id)
    }

    fn known_root(&self, folder: &std::path::Path) -> bool {
        self.state.workspaces().root_list().iter().any(|root| folder.starts_with(root))
    }

    fn lookup_roots(&self) -> Vec<PathBuf> {
        let mut roots = self.grant.folders.iter().filter_map(|folder|awui_core::platform::real_path(folder).ok()).filter(|root|self.known_root(root) && {
            let workspace = self.adapter_workspace(root.clone());
            self.folder_granted(&workspace)
        }).collect::<Vec<_>>();
        roots.dedup();
        roots
    }

    /// Search only the caller's intersection of harness allow-list, grants, and workspace roots.
    /// The listing root is narrowed before an adapter can enumerate history in another project.
    async fn find_record(&self, session_id: &str) -> Result<SessionRecord, LinkError> {
        let session_id = Self::session_id(session_id)?;
        self.require(Capability::SessionsRead)?;
        if let Some(chat) = self.state.chats().list().into_iter().find(|chat| chat.session_id().as_deref() == Some(session_id)) {
            if !self.visible_chat(&chat) { return Err(refusal(ErrorCode::NotFound, "Session not found")); }
            let native_id = Self::native_id(session_id, &chat.harness_id)?.to_string();
            let adapter = self.state.adapter_for(&chat.harness_id).ok_or_else(|| refusal(ErrorCode::NotFound, "Session not found"))?;
            return Ok(SessionRecord { adapter, workspace: chat.workspace.clone(), native_id, live: Some(chat) });
        }
        let (harness_id, native_id) = session_id.split_once(':').ok_or_else(|| refusal(ErrorCode::InvalidParams, "A session id names its harness"))?;
        if native_id.is_empty() { return Err(refusal(ErrorCode::InvalidParams, "A session id names its harness")); }
        let adapter = self.state.adapter_for(harness_id).filter(|adapter| self.harness_granted(adapter.as_ref())).ok_or_else(|| refusal(ErrorCode::NotFound, "Session not found"))?;
        if adapter.hidden_session_ids().contains(native_id) { return Err(refusal(ErrorCode::NotFound, "Session not found")); }
        // A cold harness read can include very large histories. Neither parsing nor filesystem IO
        // may occupy an async worker; also, its result exposes no local folder beyond the grant.
        let roots = self.lookup_roots();
        let lookup = native_id.to_string();
        let reader = adapter.clone();
        let row = tokio::task::spawn_blocking(move || {
            reader.recent_sessions(&roots, MAX_SESSION_ROWS).into_iter().find(|session| session.native_id == lookup)
        }).await.map_err(|_| internal())?;
        let Some(row) = row else { return Err(refusal(ErrorCode::NotFound, "Session not found")); };
        let Some(folder) = row.cwd else { return Err(refusal(ErrorCode::NotFound, "Session not found")); };
        let real = awui_core::platform::real_path_async(folder).await.map_err(|_| refusal(ErrorCode::NotFound, "Session not found"))?;
        if !self.known_root(&real) { return Err(refusal(ErrorCode::NotFound, "Session not found")); }
        let workspace = self.adapter_workspace(real);
        if !self.folder_granted(&workspace) { return Err(refusal(ErrorCode::NotFound, "Session not found")); }
        Ok(SessionRecord { adapter, workspace, native_id: native_id.to_string(), live: None })
    }

    fn read_snapshot(chat_id: String, workspace: &WorkspaceInfo, session_id: &str, status: &str) -> Value {
        json!({
            "chatId": chat_id, "sessionId": session_id, "harnessId": session_id.split_once(':').map(|(id,_)|id).unwrap_or(""),
            "workspace": json!({"id":workspace.id,"name":workspace.name,"path":workspace.path}), "title": "New chat", "status": status, "items": [], "capabilities": {},
        })
    }

    fn permitted_capabilities(capabilities: Value, writable: bool, handed: bool) -> BTreeMap<String, bool> {
        let mut projected = capabilities.as_object().cloned().unwrap_or_default().into_iter().filter_map(|(key, value)| value.as_bool().map(|allowed| (key, allowed))).collect::<BTreeMap<_,_>>();
        // Project folders choose the target rather than check out a folder. Cross-computer forks,
        // rewinds, handoffs and branch operations are a separate protocol, not local attachments.
        for key in ["supportsFork", "supportsBranches", "supportsHandoff", "supportsRewind"] { projected.insert(key.into(), false); }
        if !writable || handed {
            for key in ["supportsSteer","supportsFollowUp","supportsCompact","supportsExtensions","supportsInteractiveRequests","supportsRename","supportsModelSelection","supportsQueueEdit"] {
                projected.insert(key.into(), false);
            }
        }
        projected.insert("readOnly".into(), !writable || handed);
        projected
    }

    /// A reader keeps transcript rows, but not pending inputs or the prompts an interactive user may act on.
    fn mask_interactive_bodies(value: &mut Value) {
        for key in ["request", "pending", "questions"] {
            if let Some(body) = value.get_mut(key) {
                *body = json!([]);
            }
        }
        // A real request's prompt and actionable id never appear on an ordinary read-only wire.
        if let Some(item) = value.get_mut("item").filter(|item| item.get("kind").and_then(Value::as_str) == Some("request")) { Self::mask_request_item(item); }
        if let Some(snapshot) = value.get_mut("snapshot") {
            snapshot["pending"] = json!([]);
            snapshot["readOnly"] = json!(true);
            if let Some(items) = snapshot.get_mut("items").and_then(Value::as_array_mut) {
                for item in items.iter_mut().filter(|item|item.get("kind").and_then(Value::as_str)==Some("request")) { Self::mask_request_item(item); }
            }
        }
    }

    fn mask_request_item(item: &mut Value) {
        item["request"] = json!({"id":item.get("id").cloned().unwrap_or(Value::Null),"kind":"unknown","title":"Question available on the target","createdAt":0});
        item["readOnly"] = json!(true);
    }

    fn bounded_snapshot(&self, source: &mut Value, writable: bool, handed: bool) -> Result<ChatSnapshot, LinkError> {
        self.project_snapshot(source, writable, handed, MAX_HISTORY_BYTES)?;
        serde_json::from_value(source.clone()).map_err(|_| internal())
    }

    fn project_snapshot(&self, source: &mut Value, writable: bool, handed: bool, byte_limit: usize) -> Result<(), LinkError> {
        // Keep caller-visible chat metadata, but not workspace roots, shell launch details, or tool credentials.
        // An absolute path on a recognised file field is reduced to a project-relative label, never a host path.
        let root = source.get("workspace").and_then(|w|w.get("path")).and_then(Value::as_str).map(str::to_string);
        if let Some(items) = source.get_mut("items").and_then(Value::as_array_mut) {
            for item in items { redact_paths(item, root.as_deref()); include_image_bytes(item); }
        }
        let workspace = source.get("workspace").cloned().unwrap_or_else(|| json!({}));
        source["workspace"] = json!({"id":workspace.get("id").cloned().unwrap_or(Value::Null),"name":workspace.get("name").cloned().unwrap_or(Value::Null)});

        if let Some(config) = source.get("config").cloned()
            && let Some(object) = source.as_object_mut()
        {
            let config = config.as_object().map(|config| config.iter().filter(|(key,_)| matches!(key.as_str(), "model"|"models"|"thinkingLevel"|"thinkingLevels"|"permissionMode"|"permissionModes")).map(|(key,value)|(key.clone(),value.clone())).collect::<serde_json::Map<_,_>>()).unwrap_or_default();
            object.insert("config".into(), Value::Object(config));
        }
        // These fields can contain file paths, a process command or a launch environment. Session
        // commands do not yet cross a link, so a read-only remote view needs none of them.
        if let Some(object) = source.as_object_mut() {
            for field in ["checkpoints","lineage","chain","chainPaused","sideChats","side"] { object.remove(field); }
            if !writable || handed {
                for field in ["queue","pending"] { object.insert(field.into(), if field=="pending" {json!([])} else {json!({"steering":[],"followUp":[]})}); }
            }
        }
        if !writable || handed {
            Self::mask_interactive_bodies(source);
            // Reply shapes stay decodable; only actionable bodies are withheld.
            if let Some(items)=source.get_mut("items").and_then(Value::as_array_mut) {
                for item in items.iter_mut().filter(|item|item.get("kind").and_then(Value::as_str)==Some("request")) { Self::mask_request_item(item); }
            }
            source["pending"] = json!([]);
        }
        let capabilities = Self::permitted_capabilities(source.get("capabilities").cloned().unwrap_or_else(||json!({})), writable, handed);
        source["capabilities"] = serde_json::to_value(capabilities).map_err(|_|internal())?;
        if !writable || handed { source["readOnly"] = json!(true); }
        if let Some(title) = source.get("title").and_then(Value::as_str).map(str::to_string) { source["title"] = json!(bounded_text(&title, MAX_TITLE_CHARS)); }
        let (items, truncated) = page_items(source.get("items").cloned().unwrap_or_else(||json!([])), byte_limit.saturating_sub(64 * 1024), true);
        source["items"] = json!(items);
        if truncated { source["truncated"] = json!(true); }
        if serde_json::to_vec(source).map_err(|_| internal())?.len() > byte_limit { return Err(refusal(ErrorCode::Limit,"History payload exceeds its bound")); }
        Ok(())
    }

    /// One target-owned attachment carries the session's workspace and handover state with its
    /// receiver. Every replayed and incremental frame therefore follows the original snapshot,
    /// rather than bypassing it with the chat's raw event log.
    pub fn project_attachment(&self, attachment: ChatAttachment) -> Result<ProjectedAttachment, LinkError> {
        self.project_attachment_for_task(attachment, false)
    }

    pub(crate) fn project_attachment_for_task(&self, attachment: ChatAttachment, task: bool) -> Result<ProjectedAttachment, LinkError> {
        let grant = self.grant.clone();
        self.project_attachment_with_grant(attachment, Arc::new(std::sync::RwLock::new(grant)), task)
    }

    pub fn project_attachment_with_grant(&self, attachment: ChatAttachment, grant: CurrentGrant, task: bool) -> Result<ProjectedAttachment, LinkError> {
        let state=self.state.clone();
        let remote_chat_id=attachment.response.remote_chat_id.clone();
        let session_id=attachment.response.snapshot.session_id.clone();
        let read_only_session=session_id.clone();
        let read_only_grant=grant.clone();
        let read_only_state=state.clone();
        let read_only_chat=remote_chat_id.clone();
        let read_only=Arc::new(move||read_only_session.as_deref().is_some_and(|id|read_only_state.handovers().has(id)) || !read_only_grant.read().unwrap_or_else(|error|error.into_inner()).allows(Capability::SessionsWrite) || read_only_state.chats().get(&read_only_chat).is_some_and(|chat|chat.read_only_harness()));
        let required_session=session_id.clone();
        let retained_chat=remote_chat_id.clone();
        if required_session.is_none(){return Err(refusal(ErrorCode::NotFound,"The attached chat has no target session"));}
        let projection=move |mut payload:Value| {
            let grant=grant.read().unwrap_or_else(|error|error.into_inner()).clone();
            let handed=session_id.as_deref().is_some_and(|session_id|state.handovers().has(session_id));
            let current=LocalComputerHost::named(state.clone(),grant.clone(),"linked projection");
            let chat=state.chats().get(&remote_chat_id).ok_or_else(||refusal(ErrorCode::NotFound,"The attached chat is no longer live"))?;
            let workspace=chat.workspace.path.clone();
            if !grant.allows(Capability::SessionsRead) || (task && !grant.allows(Capability::TaskRun)) || !current.visible_chat(&chat) { return Err(refusal(ErrorCode::Forbidden,"The current grant no longer allows this attachment")); }
            let writable=grant.allows(Capability::SessionsWrite)&&!chat.read_only_harness()&&!handed;
            if !current.project_frame(&mut payload,&workspace,writable,handed,task)? { return Ok(None); }
            RpcConnection::validate_push("",0,&payload)?;
            Ok(Some(payload))
        };
        let mut replay=Vec::new();
        for frame in attachment.replay {
            let payload=frame.event().clone();
            if let Some(event)=projection(payload)?{replay.push(FrameValue{id:frame.id,event});}
        }
        Ok(ProjectedAttachment { response:attachment.response,replay,live:attachment.live,project:Arc::new(projection),read_only,session_id:required_session,remote_chat_id:retained_chat })
    }


    fn project_frame(&self, value: &mut Value, workspace: &str, writable: bool, handed: bool, task: bool) -> Result<bool, LinkError> {
        let read_only = !writable;
        if read_only && !task && matches!(value.get("type").and_then(Value::as_str), Some("request"|"request_resolved")) { return Ok(false); }
        if read_only && matches!(value.get("type").and_then(Value::as_str), Some("queue"|"checkpoints"|"chain"|"side_chats")) { return Ok(false); }
        // Redact host paths before transport. Raster bytes come from the target's own image store.
        redact_paths(value, Some(workspace));
        materialize_frame_images(value);
        for field in ["checkpoints","lineage","chain","chainPaused","sideChats","side"] { if let Some(body)=value.as_object_mut(){body.remove(field);} }
        if let Some(config)=value.get_mut("config").and_then(Value::as_object_mut) {
            config.retain(|key,_|matches!(key.as_str(),"model"|"models"|"thinkingLevel"|"thinkingLevels"|"permissionMode"|"permissionModes"));
        }
        if let Some(capabilities)=value.get("capabilities").cloned() {
            value["capabilities"] = serde_json::to_value(Self::permitted_capabilities(capabilities,writable,handed)).map_err(|_|internal())?;
        }
        if read_only && !task { Self::mask_interactive_bodies(value); }
        if value.get("type").and_then(Value::as_str)==Some("snapshot")
            && let Some(snapshot)=value.get_mut("snapshot")
        {
            // Reserve the outer request/envelope so this frame never becomes a transport-level refusal.
            self.project_snapshot(snapshot,writable,handed,MAX_FRAME_BYTES.saturating_sub(64 * 1024))?;
        }
        Ok(true)
    }

    fn session_summary(&self, mut row: Value) -> SessionSummary {
        let title = bounded_text(&awui_core::envelope::title_without_memory(row.get("title").and_then(Value::as_str).unwrap_or("New chat")), MAX_TITLE_CHARS);
        let id = row.get("id").and_then(Value::as_str).unwrap_or("").into();
        let harness_id = row.get("harnessId").and_then(Value::as_str).unwrap_or("").into();
        let workspace_id = row.get("workspaceId").and_then(Value::as_str).unwrap_or("").into();
        SessionSummary {
            id, harness_id, title, workspace_id,
            updated_at: row.get("updatedAt").and_then(Value::as_str).map(str::to_string).filter(|value|!value.is_empty()),
            message_count: row.get("messageCount").and_then(Value::as_u64),
            live_chat_id: row.get("liveChatId").and_then(Value::as_str).map(str::to_string),
            status: row.get("status").and_then(Value::as_str).map(str::to_string),
            asking: row.get("asking").and_then(Value::as_bool),
            origin: row.get("origin").and_then(Value::as_str).map(str::to_string),
            extra: row.as_object_mut().map(|row| {
                let mut extra = BTreeMap::new();
                for key in ["inbox","handover","agentStatus"] {
                    if let Some(value) = row.remove(key) { extra.insert(key.into(), value); }
                }
                extra
            }).unwrap_or_default(),
        }
    }

    fn record_row(&self, row: awui_harness::types::SessionRow, adapter: &dyn Adapter) -> Option<(SessionSummary, WorkspaceInfo)> {
        let real = awui_core::platform::real_path(row.cwd.as_deref()?).ok()?;
        self.known_root(&real).then_some(())?;
        let workspace = self.adapter_workspace(real);
        self.folder_granted(&workspace).then_some(())?;
        let id = format!("{}:{}",adapter.id(),row.native_id);
        let row = json!({"id":id,"harnessId":adapter.id(),"title":awui_core::envelope::title_without_memory(&row.title),"updatedAt":row.updated_at.map(awui_harness::chats::iso_of),"status":"idle","workspaceId":workspace.id,"handover":self.state.handovers().has(&id)});
        Some((self.session_summary(row), workspace))
    }

    /// Open through the ordinary resume contract unless the live registry already owns the writer.
    async fn open_record(&self, record: &SessionRecord) -> Result<Arc<Chat>, LinkError> {
        if let Some(chat) = self.state.chats().live_for(record.adapter.id(), &record.native_id) {
            return Ok(chat);
        }
        // Native CLI ownership does not change lookup permission: history is readable, but even a
        // deferred `Adapter::open` would be a second writer. Return its file-backed record instead.
        if self.state.handovers().has(&format!("{}:{}",record.adapter.id(),record.native_id)) {
            return Err(refusal(ErrorCode::Conflict, "This session is handed to a terminal; its transcript is available read-only"));
        }
        if let Some(herdr) = self.state.herdr()
            && herdr.by_session().await.contains_key(&format!("{}:{}",record.adapter.id(),record.native_id))
        {
            return Err(refusal(ErrorCode::Conflict, "This session is open elsewhere and can only be read from its saved transcript"));
        }
        let adapter = record.adapter.clone();
        let native_id = record.native_id.clone();
        let history = tokio::task::spawn_blocking({
            let folder = record.workspace.path.clone();
            move || adapter.history(Path::new(&folder), &native_id)
        }).await.map_err(|_|internal())?;
        let history = awui_core::envelope::visible_items(history);
        if history.is_empty() && !record.adapter.replays_on_open() {
            return Err(refusal(ErrorCode::NotFound, "Session not found in this harness's own store"));
        }
        // Another open may have taken this session while its transcript was being read: attach to it.
        Ok(self.state.chats().attach_or_create(record.adapter.as_ref(), record.workspace.clone(), &record.native_id, history, None).0)
    }

    /// The replay stream and initial snapshot for L1/L4. Attaching never creates a command writer
    /// for an already-open session; all command capability flags are masked by this caller's grant.
    pub async fn attach_stream(&self, request: SessionAttachRequest) -> Result<ChatAttachment, LinkError> {
        let record = self.find_record(&request.session_id).await?;
        let session_id = request.session_id.clone();
        let handed = self.state.handovers().has(&session_id);
        let chat = match self.open_record(&record).await {
            Ok(chat) => chat,
            // An external lease blocks even a deferred Adapter::open. Its normal resume history
            // remains readable without spurious claims about a live chat held by this process.
            Err(error) if error.code==ErrorCode::Conflict => return self.attach_external(record,request).await,
            Err(error) => return Err(error),
        };
        self.attach_live(chat, &record, request, handed).await
    }
}

impl LocalComputerHost {
    async fn attach_external(&self, record:SessionRecord,request:SessionAttachRequest) -> Result<ChatAttachment,LinkError> {
        // Repeat the registry lookup after any external lease check. A session that just became live
        // always wins, so a reader never replaces an ordinary writer with a synthetic offline record.
        if let Some(chat) = self.state.chats().live_for(record.adapter.id(), &record.native_id) { return self.attach_live(chat, &record, request, true).await; }
        let folder = record.workspace.path.clone();
        let items = tokio::task::spawn_blocking({
            let adapter=record.adapter.clone();let native_id=record.native_id.clone();
            move || adapter.history(Path::new(&folder), &native_id)
        }).await.map_err(|_|internal()).map(awui_core::envelope::visible_items)?;
        let mut raw = Self::read_snapshot(format!("read-only:{}",request.session_id), &record.workspace, &request.session_id, "idle");
        raw["title"] = items_title(&items);
        raw["items"] = json!(items);
        let snapshot = self.bounded_snapshot(&mut raw, false, true)?;
        Ok(ChatAttachment { response: SessionAttachResponse { remote_chat_id: snapshot.chat_id.clone(), snapshot, seq: 0, reset: true }, replay: Vec::new(), live: new_detached_receiver(), read_only: true })
    }

    async fn attach_live(&self, chat: Arc<Chat>, record: &SessionRecord, request: SessionAttachRequest, handed: bool) -> Result<ChatAttachment, LinkError> {
        // A cursor-less attach still wants the buffered transcript events beside its reset
        // snapshot, while subscribe(None) is the SSE contract of snapshot only, no replay.
        let (replay, live, resumable) = match request.after_seq {
            None => { let (_, live, _) = chat.subscribe(None); (chat.buffered_frames(), live, false) }
            Some(_) => chat.subscribe(request.after_seq),
        };
        let resumed = request.after_seq.is_some() && resumable;
        let mut raw = if resumed {
            Self::read_snapshot(chat.chat_id.clone(), &record.workspace, &request.session_id, chat.status().as_str())
        } else {
            // Its items and `lastEventId` are read together, after the subscription: the viewer drops the live
            // frames up to that id, so nothing is missed and no streamed text is added twice.
            let mut raw = chat.snapshot();
            raw["chatId"] = json!(chat.chat_id);
            raw
        };
        let seq = if resumed { chat.last_event_id() } else { raw["lastEventId"].as_u64().unwrap_or_default() };
        // Replay is complete on its own. It may begin mid-turn, so it must not be folded into a
        // fabricated transcript snapshot; `items` stays empty until the first snapshot resets it.
        let items = if resumed { Vec::new() } else { raw["items"].as_array().cloned().unwrap_or_default() };
        raw["title"] = items_title(&items);
        if !chat.title().is_empty() { raw["title"] = json!(chat.title()); }
        raw["capabilities"] = serde_json::to_value(record.adapter.capabilities()).map_err(|_|internal())?;
        raw["items"] = json!(items);
        let snapshot = self.bounded_snapshot(&mut raw, self.grant.allows(Capability::SessionsWrite), handed)?;

        Ok(ChatAttachment { response: SessionAttachResponse { remote_chat_id: chat.chat_id.clone(), snapshot, seq, reset: !resumed }, replay, live, read_only: handed || !self.grant.allows(Capability::SessionsWrite) })
    }

    fn shared_writes(&self)->Result<SharedWrites,LinkError>{self.state.computers().map(|service|service.writes.clone()).ok_or_else(||refusal(ErrorCode::Conflict,"Linked-computer writes are unavailable"))}
    pub(crate) fn pace(&self)->super::files::WritePace { self.state.computers().map(|service|service.pace.clone()).unwrap_or_default() }
    pub(crate) fn caller_of(&self)->Result<String,LinkError>{self.caller.clone().filter(|caller|!caller.is_empty()).ok_or_else(||refusal(ErrorCode::Forbidden,"a handoff needs an authenticated linked computer"))}

    fn chats_announce(&self,chat:&Arc<Chat>){self.state.chats().announce(chat);}

    async fn writable_chat(&self,id:&str)->Result<Arc<Chat>,LinkError>{
        // The home registry resolves an exact chat id, never a fabricated harness prefix. A target
        // restart may invalidate that id; the native session id is the durable identity in that case.
        if let Some(chat)=self.state.orchestration().and_then(|service|service.link_chat(id)).or_else(||self.state.chats().get(id))
            .or_else(||self.state.chats().list().into_iter().find(|chat|chat.session_id().as_deref()==Some(id)))
        {
            if !self.visible_chat(&chat) {return Err(refusal(ErrorCode::Forbidden,"This chat is outside the granted folder or harness"));}
            if self.state.handovers().has(&chat.session_id().unwrap_or_default()) {return Err(refusal(ErrorCode::Conflict,"This session is handed to a terminal"));}
            if chat.read_only_harness() {return Err(refusal(ErrorCode::Forbidden,"This harness is read-only"));}
            return Ok(chat)
        }
        if id.contains(':') {
            let record=self.find_record(id).await?;
            let chat=self.open_record(&record).await.map_err(|_|refusal(ErrorCode::Conflict,"This session cannot accept a linked command right now"))?;
            return Ok(chat)
        }
        Err(refusal(ErrorCode::NotFound,"Linked chat not found"))
    }

    fn require_permission_mode(&self,mode:Option<&str>)->Result<(),LinkError>{
        let Some(mode)=mode else{return Ok(())};
        if matches!(mode,"full-access"|"bypass"|"bypassPermissions"){return Err(refusal(ErrorCode::Forbidden,"Full-access permission never crosses a linked computer"));}
        match self.grant.ceiling.unwrap_or(PermissionCeiling::ReadOnly) {
            PermissionCeiling::ReadOnly if matches!(mode,"default"|"plan"|"read-only")=>Ok(()),
            PermissionCeiling::ReadOnly=>Err(refusal(ErrorCode::Forbidden,"The linked permission ceiling allows only the target's default read-only mode")),
            PermissionCeiling::AutoEdit if mode=="auto-edit"||mode=="acceptEdits"||mode=="default"||mode=="plan"||mode=="read-only"=>Ok(()),
            PermissionCeiling::AutoEdit=>Err(refusal(ErrorCode::Forbidden,"This permission mode exceeds the linked auto-edit ceiling")),
            PermissionCeiling::FullAccess=>Err(refusal(ErrorCode::Forbidden,"A linked computer cannot be granted full access")),
        }
    }

    fn upload_id(&self,token:&str,chat:&Chat)->Result<String,LinkError>{
        let shared=self.shared_writes()?;
        let tokens=shared.image_tokens.lock().unwrap_or_else(|error|error.into_inner());
        match tokens.get(token) {
            Some((caller,owner,id)) if caller==&self.caller.clone().unwrap_or_default() && owner==&chat.chat_id=>Ok(id.clone()),
            Some(_) => Err(refusal(ErrorCode::Forbidden,"That image belongs to another linked chat or computer")),
            None => Err(refusal(ErrorCode::NotFound,"An uploaded image is unknown")),
        }
    }

    fn uploaded_images(&self,chat:&Chat,tokens:&[String])->Result<Vec<Value>,LinkError>{
        if tokens.len()>MAX_IMAGES_PER_MESSAGE {return Err(refusal(ErrorCode::Limit,"A linked message may carry at most four images"));}
        let mut images=Vec::new();
        for token in tokens {
            if images.iter().any(|image: &Value|image["token"]==json!(token)){return Err(refusal(ErrorCode::InvalidParams,"An image id may occur only once in a message"));}
            let id=self.upload_id(token,chat)?;
            let image=awui_core::image_store::stored_image(&id).ok_or_else(||refusal(ErrorCode::NotFound,"An uploaded image is unknown or no longer held"))?;
            let data=base64::Engine::encode(&base64::engine::general_purpose::STANDARD,image.bytes);
            images.push(json!({"id":id,"token":token,"mimeType":image.mime_type,"data":data}));
        }
        Ok(images)
    }

    pub fn project_overview(&self, event: &Value) -> Option<OverviewEvent> { overview_event(event, self) }

    pub async fn subscribe_overview_stream(&self) -> Result<OverviewAttachment, LinkError> {
        self.require(Capability::Discover)?;
        // A subscribe with no cursor requests only the live socket, never replay. L3 starts at the
        // current head and replays it as its initial metadata, rather than mistaking that for an
        // empty overview. `reset` stays true because the fixed request cannot specify a cursor.
        let head=self.state.chats().overview_head();
        let (frames, live, _) = self.state.chats().subscribe_overview(Some(head.saturating_sub(OVERVIEW_REPLAY_ROWS as u64)));
        let mut projected = BTreeMap::new();
        let cursor = frames.iter().rev().take(OVERVIEW_REPLAY_ROWS).rev().map(|frame|frame.id).next_back().unwrap_or(0);
        for frame in frames.iter().rev().take(OVERVIEW_REPLAY_ROWS).rev() {
            let Some(event) = overview_event(frame.event(), self) else { continue };
            projected.insert(event.id.clone(),event);
        }
        let replayed = projected.into_values().take(OVERVIEW_REPLAY_ROWS).collect();
        // The protocol's subscribe request has no cursor. Its initial metadata is one delta per
        // session; `project_overview` keeps subsequent pushes subject to the same rule.
        Ok(OverviewAttachment { response: OverviewSubscribeResponse { cursor, reset: true, replayed, grant: Some(self.grant.clone().into()) }, live })
    }

    fn roles(&self) -> Vec<RoleInfo> {
        self.user_roles().into_iter().filter(|role| role.harness.as_ref().is_none_or(|harness|self.grant.harnesses.is_empty() || self.grant.harnesses.iter().any(|id|id==harness.as_str()))).map(|role| RoleInfo {
            label: role.id.as_str().split('-').map(|word| { let mut chars=word.chars();chars.next().map(|first|first.to_uppercase().collect::<String>()+chars.as_str()).unwrap_or_default() }).collect::<Vec<_>>().join(" "),
            id: role.id.as_str().to_string(), description: bounded_text(&role.route, MAX_ROLE_DESCRIPTION_CHARS),
        }).collect()
    }

    /// The agents a linked caller may name: those offered everywhere, and a project's own only where a granted folder is that project.
    fn user_roles(&self) -> Vec<awui_orchestrate::roles::DelegationRole> {
        let Some(orchestration)=self.state.orchestration() else {return Vec::new()};
        let mut roles=orchestration.settings_in("").1;
        for folder in self.folders() {
            for role in orchestration.settings_in(&folder.path).1 { if !roles.iter().any(|known|known.id==role.id) { roles.push(role); } }
        }
        roles
    }

    fn folders(&self) -> Vec<WorkspaceInfo> {
        let mut folders = Vec::new();
        for root in self.grant.folders.iter().filter_map(|folder|awui_core::platform::real_path(folder).ok()) {
            if !self.known_root(&root) { continue; }
            let workspace = self.adapter_workspace(root);
            if self.folder_granted(&workspace) && !folders.iter().any(|known: &WorkspaceInfo|known.id==workspace.id) { folders.push(workspace); }
        }
        folders.sort_by(|a,b|a.name.cmp(&b.name));
        folders
    }

    async fn harnesses(&self) -> Vec<HarnessInfo> {
        let folders = self.folders().into_iter().map(|workspace|PathBuf::from(workspace.path)).collect::<Vec<_>>();
        let folders = &folders;
        let off = self.state.harnesses().into_iter().filter(|status|!status.available).map(|status|status.id).collect::<Vec<_>>();
        let off = &off;
        futures::future::join_all(self.state.adapters().into_iter().filter(|adapter|self.harness_granted(adapter.as_ref())).map(|adapter| async move {
            let capabilities = adapter.capabilities();
            let available = !off.iter().any(|id|id==adapter.id());
            let mut models = BTreeMap::new();
            let mut modes = Vec::new();
            let mut levels = Vec::new();
            // Model names never come from the caller: the target publishes its own catalog. The
            // reference fake adapter is the one adapter whose initial catalog lives in config, not a probe.
            let mut catalogs = if available { self.state.model_catalog().across(adapter.clone(),folders,MODELS_WAIT).await } else { Vec::new() };
            if adapter.id() == "fake" || adapter.id().starts_with("fake-") { catalogs.push(serde_json::json!({"models":awui_harness::fake::fake_models(), "thinkingLevels":awui_harness::fake::fake_thinking_levels()})); }
            for catalog in catalogs {
                for model in catalog.get("models").and_then(Value::as_array).into_iter().flatten() {
                    let key = model.get("key").and_then(Value::as_str).or_else(||model.get("id").and_then(Value::as_str)).unwrap_or("");
                    if key.is_empty() || key.chars().count()>MAX_MODEL_KEY_CHARS { continue; }
                    let provider = model.get("provider").and_then(Value::as_str).unwrap_or(key.split_once('/').map(|(provider,_)|provider).unwrap_or("")).to_string();
                    let name = model.get("name").and_then(Value::as_str).or_else(||model.get("id").and_then(Value::as_str)).unwrap_or(key).to_string();
                    let model_levels = string_list(model.get("levels").or_else(||model.get("thinkingLevels")));
                    for level in &model_levels { if !levels.contains(level) { levels.push(level.clone()); } }
                    models.entry(key.to_string()).or_insert(ModelInfo { key: key.to_string(), provider, name, levels: model_levels });
                }
                for mode in catalog.get("permissionModes").and_then(Value::as_array).into_iter().flatten() {
                    let id = mode.as_str().or_else(||mode.get("id").and_then(Value::as_str)).unwrap_or("");
                    if !id.is_empty() && !modes.contains(&id.to_string()) { modes.push(id.to_string()); }
                }
                for level in string_list(catalog.get("thinkingLevels")) { if !levels.contains(&level) { levels.push(level); } }
            }
            HarnessInfo { id: adapter.id().into(), display_name: adapter.display_name().into(), available, supports_read_only_open: capabilities.supports_read_only_open, permission_modes: modes, models: models.into_values().collect(), thinking_levels: levels }
        })).await
    }
}

/// How long a linked computer's call waits for a harness whose models were never listed: well under its own twenty seconds.
pub(crate) const MODELS_WAIT: std::time::Duration = std::time::Duration::from_secs(8);

const OVERVIEW_REPLAY_ROWS: usize = 500;

impl LocalComputerHost {
    pub async fn task_attachment(&self,id:&str)->Result<String,LinkError>{
        self.require(Capability::TaskRun)?;
        let caller=self.caller_of()?;
        let task=self.state.orchestration().ok_or_else(||unsupported("task.attach"))?.link_task(id,&caller).await.map_err(orchestration_link)?;
        task.child_session_id.map(|id|id.to_string()).ok_or_else(||refusal(ErrorCode::NotFound,"The target child has no native session"))
    }
}



fn new_detached_receiver() -> awui_harness::chats::Subscription {
    let (sender, receiver) = broadcast::channel(1);
    drop(sender);
    awui_harness::chats::Subscription::detached_with(receiver)
}

fn bounded_text(text: &str, count: usize) -> String { text.chars().take(count).collect() }
fn bounded_required(text: &str,count:usize,field:&str)->Result<String,LinkError>{if text.is_empty()||text.chars().count()>count{return Err(refusal(ErrorCode::InvalidParams,format!("{field} must have 1-{count} characters")));}Ok(text.to_string())}
fn command_error(error:(u16,&'static str,&'static str))->LinkError {
    let (_,code,message)=error;
    let kind=match code {"not_found"=>ErrorCode::NotFound,"unsupported"=>ErrorCode::Unsupported,"busy"|"request_resolved"|"not_running"=>ErrorCode::Conflict,_=>ErrorCode::InvalidParams};
    refusal(kind,message)
}
fn command_error_short(error:(u16,&'static str))->LinkError {command_error((error.0,error.1,error.1))}

fn relative_path(raw: &str, workspace: Option<&str>) -> String {
    let path = Path::new(raw);
    if !path.is_absolute() { return raw.to_string(); }
    if let Some(workspace) = workspace
        && let Ok(relative) = path.strip_prefix(workspace)
    {
        let relative = relative.to_string_lossy();
        return if cfg!(windows) { relative.replace('\\', "/") } else { relative.into_owned() };
    }
    path.file_name().map(|name|name.to_string_lossy().into_owned()).unwrap_or_else(||"external path".into())
}

/// Remote attachments are opaque raster bytes, not prompt text. Include them for the viewer's
/// own image store; the snapshot still stays below its item-page and 8 MiB payload bounds.
pub(crate) fn materialize_frame_images(value:&mut Value) {
    // The outer frame's event/item tree owns the images; never treat the frame's own id as an image.
    for key in ["event","item","snapshot"] {
        if let Some(value)=value.get_mut(key){include_image_bytes(value);}
    }
}

fn include_image_bytes(value:&mut Value){
    match value {
        Value::Array(items)=>for item in items{include_image_bytes(item)},
        Value::Object(fields)=>{
            // Never carry inline non-raster markup or a caller-supplied image URL across the link.
            if fields.get("mimeType").and_then(Value::as_str).is_some_and(|mime|!matches!(mime,"image/png"|"image/jpeg"|"image/gif"|"image/webp")) {
                fields.remove("data");fields.remove("url");
            }
            if let Some(images)=fields.get_mut("images").and_then(Value::as_array_mut) {
                images.retain(|image|matches!(image.get("mimeType").and_then(Value::as_str),Some("image/png"|"image/jpeg"|"image/gif"|"image/webp")));
            }
            for key in ["id","imageId"] {
                let Some(id)=fields.get(key).and_then(Value::as_str).map(str::to_string)else{continue};
                let mime=fields.get("mimeType").and_then(Value::as_str).unwrap_or("");
                if !matches!(mime,"image/png"|"image/jpeg"|"image/gif"|"image/webp")||fields.contains_key("data"){continue}
                if let Some(stored)=awui_core::image_store::stored_image(&id) {
                    fields.insert("data".into(),json!(base64::Engine::encode(&base64::engine::general_purpose::STANDARD,stored.bytes)));
                    fields.insert("mimeType".into(),json!(stored.mime_type));
                }
            }
            for value in fields.values_mut(){include_image_bytes(value)}
        },
        _=>{},
    }
}

fn redact_paths(value: &mut Value, workspace: Option<&str>) {
    match value {
        Value::Array(values) => for value in values { redact_paths(value, workspace); },
        Value::Object(fields) => {
            for (key, value) in fields {
                match key.as_str() {
                    "path"|"cwd"|"worktree"|"worktreePath"|"workspacePath"|"folder"|"projectPath"|"file"|"filePath"|"absolutePath" if value.as_str().is_some() => {
                        if let Some(raw) = value.as_str() { *value = json!(relative_path(raw, workspace)); }
                    },
                    "paths"|"filenames" if value.is_array() => for path in value.as_array_mut().into_iter().flatten() {
                        if let Some(raw) = path.as_str() { *path = json!(relative_path(raw, workspace)); }
                    },
                    _ => redact_paths(value, workspace),
                }
            }
        },
        _ => {},
    }
}

/// Return one contiguous item page within the snapshot's global byte bound; there is no transcript gap.
fn page_items(value: Value, budget: usize, tail: bool) -> (Vec<Value>,bool) {
    let items=value.as_array().cloned().unwrap_or_default();
    let mut kept=VecDeque::new();
    let mut bytes: usize=0;
    let ordered: Box<dyn Iterator<Item=Value>>=if tail {Box::new(items.into_iter().rev())}else{Box::new(items.into_iter())};
    let mut truncated=false;
    for item in ordered {
        let encoded=serde_json::to_vec(&item).unwrap_or_default();
        if bytes.saturating_add(encoded.len())>budget { truncated=true;break; }
        bytes+=encoded.len();if tail{kept.push_front(item)}else{kept.push_back(item)}
    }
    (kept.into_iter().collect(),truncated)
}


fn items_title(items: &[Value]) -> Value {
    items.iter().find(|item|item.get("kind").and_then(Value::as_str)==Some("user")).and_then(|item|item.get("text").and_then(Value::as_str)).map(|text|json!(bounded_text(&awui_core::envelope::visible_of_prompt(text),MAX_TITLE_CHARS))).unwrap_or_else(||json!("New chat"))
}

fn overview_event(event: &Value, host: &LocalComputerHost) -> Option<OverviewEvent> {
    if event.get("type").and_then(Value::as_str)!=Some("session") || !host.grant.allows(Capability::SessionsRead) { return None; }
    let chat_id=event.get("liveChatId").and_then(Value::as_str)?;
    let chat=host.state.chats().get(chat_id).filter(|chat|host.visible_chat(chat));
    let chat=chat?;
    let row={
        let mut row=chat.overview_meta();
        row["type"]=json!("session");
        row["nativeId"]=chat.session_id().and_then(|id|id.split_once(':').map(|(_,native)|json!(native))).unwrap_or(Value::Null);
        row["workspaceId"]=json!(chat.workspace.id);
        row
    };
    let native_id=row.get("id").and_then(Value::as_str)?;
    Some(OverviewEvent { kind:"session".into(), id:Some(native_id.into()), summary:SessionSummaryDelta {
        native_id:row.get("nativeId").and_then(Value::as_str).map(str::to_string), harness_id:row.get("harnessId").and_then(Value::as_str).map(str::to_string),
        workspace_id:row.get("workspaceId").and_then(Value::as_str).map(str::to_string), title:row.get("title").and_then(Value::as_str).map(|title|bounded_text(title,MAX_TITLE_CHARS)),
        updated_at:row.get("updatedAt").and_then(Value::as_str).map(str::to_string), message_count:row.get("messageCount").and_then(Value::as_u64),
        live_chat_id:row.get("liveChatId").and_then(Value::as_str).map(str::to_string), status:row.get("status").and_then(Value::as_str).map(str::to_string),
        asking:row.get("asking").and_then(Value::as_bool), inbox:row.get("inbox").and_then(Value::as_bool), disposed:row.get("disposed").and_then(Value::as_bool),
        agent_status:host.state.agent_statuses().get(native_id), extra:BTreeMap::new(),
    }})
}

fn normalize_remote(value:&str)->String {value.trim().trim_end_matches('/').trim_end_matches(".git").strip_prefix("git@").map(|rest|rest.replace(':',"/")).unwrap_or_else(||value.trim().trim_end_matches('/').trim_end_matches(".git").into())}
fn orchestration_link(error:awui_orchestrate::lifecycle::OrchestrationError)->LinkError {
    let code=match error.code.as_str() {"unknown_task"|"chat_not_found"=>ErrorCode::NotFound,"no_second_hop"=>ErrorCode::NoSecondHop,"read_only_unsupported"|"mode_escalation_denied"|"forbidden"|"caller_read_only"=>ErrorCode::Forbidden,"max_depth"|"too_many_tasks"|"limit"=>ErrorCode::Limit,_=>ErrorCode::InvalidParams};
    LinkError::new(code,error.message)
}

fn computer_name() -> String { awui_core::platform::computer_name().unwrap_or_else(|| "This computer".into()) }

fn string_list(value: Option<&Value>) -> Vec<String> {
    value.and_then(Value::as_array).into_iter().flatten().filter_map(|item|item.as_str().or_else(||item.get("id").and_then(Value::as_str))).filter(|id|!id.is_empty()).map(str::to_string).collect()
}


macro_rules! unimplemented_method {
    ($name:ident, $request:ty, $result:ty) => {
        fn $name(&self, _request: $request) -> HostFuture<'_, $result> { Box::pin(async { Err(unsupported(stringify!($name))) }) }
    };
    ($name:ident, $result:ty) => {
        fn $name(&self) -> HostFuture<'_, $result> { Box::pin(async { Err(unsupported(stringify!($name))) }) }
    };
}

impl LocalHost for LocalComputerHost {
    unimplemented_method!(link_hello, LinkHello, LinkHelloResponse);
    unimplemented_method!(link_redeem, LinkRedeem, LinkRedeemResponse);
    unimplemented_method!(link_request, LinkRequest, LinkRequestResponse);
    unimplemented_method!(link_revoke, LinkRevoke, EmptyResponse);
    unimplemented_method!(ping, PingResponse);
    fn session_open(&self,request:SessionOpenRequest)->HostFuture<'_,SessionOpenResponse>{
        Box::pin(async move{
            self.require(Capability::SessionsWrite)?;
            let key=request.client_request_id.clone().unwrap_or_default();
            let caller=self.caller.clone().unwrap_or_default();
            if key.len()>128||!key.is_empty()&&!crate::idempotency::key_ok(&key){return Err(refusal(ErrorCode::InvalidParams,"clientRequestId must be 8-128 letters, digits, or _ . : -"));}
            let writes=self.shared_writes()?;
            if !key.is_empty() {
                let cached=writes.opens.lock().unwrap_or_else(|error|error.into_inner()).get(&key).cloned();
                if let Some((caller,prior,response))=cached {
                    if caller!=self.caller.clone().unwrap_or_default()||prior!=serde_json::to_string(&request).unwrap_or_default(){return Err(refusal(ErrorCode::Conflict,"This clientRequestId was used for a different session"));}
                    return Ok(response);
                }
            }
            let continued=self.continued_workspace(&request).await?;
            let adapter=self.state.adapter_for(&request.harness_id).filter(|adapter|self.harness_granted(adapter.as_ref())).ok_or_else(||refusal(ErrorCode::NotFound,"The selected harness is not granted on this computer"))?;
            let folder=super::asks::require_path(&self.state,&self.grant,self.caller.as_deref(),Capability::SessionsWrite,"session.open",Path::new(&request.workspace_path)).await?;
            let workspace=self.adapter_workspace(folder.clone());
            if workspace.id!=request.workspace_id{return Err(refusal(ErrorCode::InvalidParams,"workspaceId does not name the granted folder"));}
            if let Some(continued)=continued.as_deref() && folder!=continued{return Err(refusal(ErrorCode::Forbidden,"The continued worktree is not in the granted folders"));}
            if request.read_only&&!adapter.capabilities().supports_read_only_open{return Err(refusal(ErrorCode::Unsupported,"This harness cannot open read-only"));}
            if let Some(seed)=request.seed.as_ref() { seed.validate()?; }
            if let Some(prompt)=request.prompt.as_deref() {bounded_required(prompt,MAX_BRIEF_CHARS,"prompt")?;}
            self.require_permission_mode(request.permission_mode.as_deref())?;
            let seed=request.seed.as_ref().map(|wire|(wire, super::wire_seed::into_seed(wire)));
            let native=match &seed {
                Some((_, seed)) if !seed.is_empty() && adapter.capabilities().supports_handoff =>
                    Some(adapter.seed_session(Path::new(&folder), seed).map_err(|error|refusal(ErrorCode::InternalError,format!("{} could not start a session from this transcript: {error}", adapter.display_name())))?),
                _ => None,
            };
            let record=match &seed {
                Some((wire, seed)) if native.is_none() && !seed.is_empty() => {
                    let (text, images)=awui_harness::handoff::record_prompt(seed, &wire.from, &wire.project, request.prompt.as_deref());
                    if text.chars().count()>awui_harness::handoff::MAX_MESSAGE_CHARS { return Err(refusal(ErrorCode::Limit,"The handoff record exceeds the message limit")); }
                    Some((text, images))
                },
                _ => None,
            };
            let chat=if let Some(native)=native.as_deref() {
                self.state.chats().create_seeded(adapter.as_ref(), workspace, native, request.read_only)
            } else {
                let mut options=adapter.open_options(&folder);options.read_only=request.read_only;
                self.state.chats().create_with_options(adapter.as_ref(), workspace, None, Vec::new(), Some(options))
            };
            if let Some((_, seed))=seed.as_ref() && adapter.capabilities().supports_rename && let Some(title)=seed.title.clone() { let _=chat.rename(&title); }
            let mut patch=serde_json::Map::new();
            for (field,entry) in [("model",request.model.clone()),("thinkingLevel",request.thinking_level.clone()),("permissionMode",request.permission_mode.clone())] {if let Some(value)=entry{patch.insert(field.into(),json!(value));}}
            if !patch.is_empty() {chat.pick_config(&Value::Object(patch)).map_err(|(_,code)|refusal(ErrorCode::InvalidParams,code))?;}
            if let Some(own)=self.state.orchestration() {own.attach_chat(&chat).await;}
            if let Some(caller)=self.caller.as_deref() {
                let mut lineage=chat.lineage().unwrap_or_else(||json!({}));lineage["origin"]=json!(format!("link:{caller}"));
                if continued.is_some() { lineage["continuedWorktree"]=json!(request.workspace_path.clone());lineage["continuationId"]=json!(request.continuation_id.clone()); }
                chat.set_lineage(lineage);
            }
            if let Some((text,images))=record { chat.send_with_images(&text,images); }
            else if let Some(prompt)=request.prompt.as_deref() {chat.send_mode(prompt,"normal").await.map_err(command_error_short)?;}
            let Some(session)=chat.session_ready(SESSION_WAIT).await else {
                // Nobody could ever name this chat, so it must not stay open here unseen.
                chat.dispose("The harness started no session");
                self.state.chats().remove(&chat.chat_id);
                return Err(refusal(ErrorCode::InternalError,format!("{} could not start a session on this computer",adapter.display_name())));
            };
            let attached=self.attach_stream(SessionAttachRequest{session_id:session,after_seq:None,stream:None}).await?;
            if let (Some(source), Some(continuation), Some((wire, _)))=(self.caller.as_deref(), request.continuation_id.as_deref(), seed.as_ref()) {
                // The target's new chat reads the source chat's full turns over the link with handoff_read.
                let prefix=format!("{}:",adapter.id());
                let native=chat.session_id().map(|session|session.strip_prefix(&prefix).unwrap_or(&session).to_string());
                let key=native.map_or_else(||format!("chat:{}",chat.chat_id),|native|format!("{}:{}",adapter.id(),native));
                self.state.handoff_grants().add(crate::handoff_grants::HandoffGrant{
                    key, source_harness:String::new(), source_native_id:String::new(), cwd:String::new(), from:wire.from.clone(), at:crate::security::now_ms(),
                    source_computer:Some(source.to_string()), continuation_id:Some(continuation.to_string()), fallback: None,
                });
            }
            let response=SessionOpenResponse{chat_id:chat.chat_id.clone(),session_id:chat.session_id(),isolated:None,attach:attached.response};
            if !key.is_empty()&&!caller.is_empty() {
                let mut opens=writes.opens.lock().unwrap_or_else(|error|error.into_inner());
                opens.retain(|_,(owner,_,_)|*owner==caller);
                if opens.len()>=128 {if let Some(oldest)=opens.keys().next().cloned(){opens.remove(&oldest);}}
                opens.insert(key,(caller,serde_json::to_string(&request).unwrap_or_default(),response.clone()));
            }
            Ok(response)
        })
    }

    fn session_command(&self,request:SessionCommandRequest)->HostFuture<'_,SessionCommandResponse>{
        Box::pin(async move{
            self.require(Capability::SessionsWrite)?;
            let writes=self.shared_writes()?;
            if request.idempotency_key.len()>128 || !crate::idempotency::key_ok(&request.idempotency_key) {return Err(refusal(ErrorCode::InvalidParams,"idempotencyKey must be 8-128 letters, digits, or _ . : -"));}
            let caller=self.caller.clone().unwrap_or_default();
            match writes.commands.lock() {
                Ok(mut commands) => {
                    commands.retain(|_,cached|!caller.is_empty()&&cached.caller==caller);
                    match commands.get(&request.idempotency_key) {
                        Some(cached) if cached.chat==request.remote_chat_id && cached.command==request.command => return Ok(cached.result.clone()),
                        Some(_) => return Err(refusal(ErrorCode::Conflict,"This idempotency key was used for a different linked command")),
                        None => {},
                    }
                },
                Err(_) => {},
            }
            let chat=self.writable_chat(&request.remote_chat_id).await?;
            match request.command.clone() {
                SessionCommand::Send{text,images,mode}=>{
                    let mode=match mode {SendMode::Normal=>"normal",SendMode::Steer=>"steer",SendMode::FollowUp=>"followUp",SendMode::StopAndSend=>"stopAndSend"};
                    let images=self.uploaded_images(&chat,&images)?;
                    let (text,images)=crate::paste_store::prepare_images(&chat.chat_id,&text,&images,&chat.config_json()).map_err(|error|refusal(ErrorCode::InvalidParams,error.message))?;
                    chat.send_mode_with_images(&text,mode,images).await.map_err(command_error_short)?;
                    self.chats_announce(&chat);
                    Ok(SessionCommandResponse::Send(SendAccepted{accepted:true,mode:match mode{"normal"=>SendMode::Normal,"steer"=>SendMode::Steer,"followUp"=>SendMode::FollowUp,_=>SendMode::StopAndSend}}))
                },
                SessionCommand::Steer{text}=>{chat.send_mode(&text,"steer").await.map_err(command_error_short)?;Ok(SessionCommandResponse::Steer(Accepted{accepted:true}))},
                SessionCommand::FollowUp{text}=>{chat.send_mode(&text,"followUp").await.map_err(command_error_short)?;Ok(SessionCommandResponse::FollowUp(Accepted{accepted:true}))},
                SessionCommand::Stop=>{chat.abort();Ok(SessionCommandResponse::Stop(Accepted{accepted:true}))},
                SessionCommand::Answer{request_id,answer,denial_reason}=>{
                    let request_id=bounded_required(&request_id,256,"requestId")?;
                    let answer=serde_json::to_value(answer).map_err(|_|internal())?;
                    let outcome=chat.answer(&request_id,answer,denial_reason.as_deref()).map_err(command_error)?;
                    Ok(SessionCommandResponse::Answer(AnswerAccepted{outcome:json!(outcome)}))
                },
                SessionCommand::Configure{model,thinking_level,permission_mode,agent}=>{
                    self.require_permission_mode(permission_mode.as_deref())?;
                    let mut patch=serde_json::Map::new();
                    for (key,value) in [("model",model),("thinkingLevel",thinking_level),("permissionMode",permission_mode),("agent",agent)] { if let Some(value)=value {patch.insert(key.into(),json!(value));} }
                    let config=chat.pick_config(&Value::Object(patch)).map_err(command_error_short)?;
                    Ok(SessionCommandResponse::Configure(config))
                },
                SessionCommand::Rename{name}=>{let name=bounded_required(&name,MAX_TITLE_CHARS,"name")?.trim().to_string();if name.is_empty(){return Err(refusal(ErrorCode::InvalidParams,"name must be non-empty"));}chat.rename(&name).map_err(command_error_short)?;self.chats_announce(&chat);Ok(SessionCommandResponse::Rename(RenameAccepted{title:name}))},
                SessionCommand::QueueEdit{steering,follow_up}=>{chat.replace_queue(steering,follow_up).map_err(command_error_short)?;Ok(SessionCommandResponse::QueueEdit(Accepted{accepted:true}))},
            }.map(|response|{
                if let Ok(mut commands)=writes.commands.lock() {
                    if commands.len()>=1000 { if let Some(key)=commands.keys().next().cloned(){commands.remove(&key);} }
                    commands.insert(request.idempotency_key.clone(),CachedCommand{caller,chat:request.remote_chat_id.clone(),command:request.command.clone(),result:response.clone()});
                }
                response
            })
        })
    }

    fn session_upload(&self,request:SessionUploadRequest)->HostFuture<'_,SessionUploadResponse>{
        Box::pin(async move{
            self.require(Capability::SessionsWrite)?;
            use base64::Engine as _;
            let caller=self.caller.clone().ok_or_else(||refusal(ErrorCode::Forbidden,"A linked upload needs an authenticated caller"))?;
            if request.upload_id.is_empty()||request.upload_id.len()>128||!request.upload_id.chars().all(|ch|ch.is_ascii_alphanumeric()||matches!(ch,'_'|'.'|':'|'-')){return Err(refusal(ErrorCode::InvalidParams,"uploadId must be a bounded stable id"));}
            // Refuse before storing a chunk, including a caller who never started an upload.
            if request.remote_chat_id!=EMPTY_CHAT_UPLOAD { self.writable_chat(&request.remote_chat_id).await?; }
            let writes=self.shared_writes()?;
            if request.total_bytes==0||request.total_bytes as usize>MAX_IMAGE_BYTES{return Err(refusal(ErrorCode::Limit,"An image must contain 1-8 MiB"));}
            if request.bytes.len()>UPLOAD_CHUNK_BYTES.div_ceil(3)*4+4{return Err(refusal(ErrorCode::Limit,"An image chunk must contain 1-512 KiB"));}
            let data=base64::engine::general_purpose::STANDARD.decode(&request.bytes).map_err(|_|refusal(ErrorCode::InvalidParams,"Image chunks must be standard base64"))?;
            if data.is_empty()||data.len()>UPLOAD_CHUNK_BYTES{return Err(refusal(ErrorCode::Limit,"An image chunk must contain 1-512 KiB"));}
            if request.name.is_empty()||request.name.chars().count()>256||!matches!(request.mime.as_str(),"image/png"|"image/jpeg"|"image/gif"|"image/webp"){return Err(refusal(ErrorCode::InvalidParams,"Only PNG, JPEG, GIF, or WebP images are accepted"));}
            let chat_for_token=request.remote_chat_id.clone();
            let part={
                let mut pending=writes.uploads.lock().unwrap_or_else(|error|error.into_inner());
                pending.retain(|(owner,_),_|owner==&caller);
                let key=(caller.clone(),request.upload_id.clone());
                if request.index==0 {
                    if pending.contains_key(&key){return Err(refusal(ErrorCode::Conflict,"This upload is already in progress; retry its next chunk"));}
                    if pending.len()>=MAX_UPLOAD_PARTS{return Err(refusal(ErrorCode::Limit,"Too many unfinished linked image uploads"));}
                    pending.insert(key.clone(),PartialUpload{owner:caller.clone(),name:request.name.clone(),mime:request.mime.clone(),bytes:Vec::with_capacity(request.total_bytes as usize),next:0,total:request.total_bytes});
                }
                let Some(part)=pending.get_mut(&key)else{return Err(refusal(ErrorCode::InvalidParams,"A resumed upload is unknown or already completed"))};
                if part.name!=request.name||part.mime!=request.mime||part.total!=request.total_bytes||part.next!=request.index{return Err(refusal(ErrorCode::InvalidParams,"Image chunks must arrive in order with unchanged metadata"));}
                if part.bytes.len().saturating_add(data.len()) as u64>part.total{return Err(refusal(ErrorCode::Limit,"The image exceeds its declared size"));}
                part.bytes.extend_from_slice(&data);part.next+=1;
                if !request.last_chunk {
                    if part.bytes.len() as u64>=part.total{return Err(refusal(ErrorCode::InvalidParams,"The image needs another chunk after its declared size"));}
                    return Ok(SessionUploadResponse{id:String::new(),mime_type:part.mime.clone()});
                }
                if part.bytes.len() as u64!=part.total{return Err(refusal(ErrorCode::InvalidParams,"The final image chunk does not match the declared size"));}
                pending.remove(&key).expect("present upload")
            };
            let owner=part.owner.clone();
            let chat=if chat_for_token==EMPTY_CHAT_UPLOAD { chat_for_token } else { self.writable_chat(&chat_for_token).await?.chat_id.clone() };
            let encoded=base64::engine::general_purpose::STANDARD.encode(&part.bytes);
            let image=awui_core::image_store::remember_image(&part.mime,&encoded).ok_or_else(||refusal(ErrorCode::InvalidParams,"The attachment is not a supported raster image"))?;
            let id=image["id"].as_str().ok_or_else(||internal())?.to_string();
            let token=format!("image-{}-{}",awui_harness::chats::uuid_v4(),id);
            self.shared_writes()?.image_tokens.lock().unwrap_or_else(|error|error.into_inner()).insert(token.clone(),(owner,chat,id));
            Ok(SessionUploadResponse{id:token,mime_type:part.mime})
        })
    }
    fn fs_stat(&self,request:FsStatRequest)->HostFuture<'_,FsStatResponse>{Box::pin(async move{self.fs_stat_call(request).await})}
    fn fs_list(&self,request:FsListRequest)->HostFuture<'_,FsListResponse>{Box::pin(async move{self.fs_list_call(request).await})}
    fn fs_read(&self,request:FsReadRequest)->HostFuture<'_,FsReadResponse>{Box::pin(async move{self.fs_read_call(request).await})}
    fn fs_write(&self,request:FsWriteRequest)->HostFuture<'_,FsWriteResponse>{Box::pin(async move{self.fs_write_call(request).await})}
    fn handoff_export(&self,request:HandoffExportRequest)->HostFuture<'_,HandoffExportResponse>{Box::pin(async move{self.handoff_export_call(request).await})}
    fn handoff_read(&self,request:HandoffReadRequest)->HostFuture<'_,HandoffReadResponse>{Box::pin(async move{self.handoff_read_call(request).await})}
    fn handoff_source(&self,request:HandoffSourceRequest)->HostFuture<'_,HandoffSourceResponse>{Box::pin(async move{self.handoff_source_call(request).await})}
    fn handoff_begin(&self,request:HandoffBeginRequest)->HostFuture<'_,HandoffBeginResponse>{Box::pin(async move{self.handoff_begin_call(request).await})}
    fn handoff_chunk(&self,request:HandoffChunkRequest)->HostFuture<'_,EmptyResponse>{Box::pin(async move{self.handoff_chunk_call(request).await})}
    fn handoff_finish(&self,request:HandoffFinishRequest)->HostFuture<'_,HandoffFinishResponse>{Box::pin(async move{self.handoff_finish_call(request).await})}
    fn handoff_abort(&self,request:HandoffAbortRequest)->HostFuture<'_,EmptyResponse>{Box::pin(async move{self.handoff_abort_call(request).await})}
    fn term_detach(&self, request: TermDetachRequest) -> HostFuture<'_,EmptyResponse> { Box::pin(async move{self.term_detach_call(request).await?;Ok(EmptyResponse{})}) }
    fn term_open(&self, request: TermOpenRequest) -> HostFuture<'_,TermOpenResponse> { Box::pin(async move{self.term_open_call(request).await}) }
    fn term_input(&self, request: TermInputRequest) -> HostFuture<'_,EmptyResponse> { Box::pin(async move{self.term_input_call(request).await?;Ok(EmptyResponse{})}) }
    fn term_resize(&self, request: TermResizeRequest) -> HostFuture<'_,EmptyResponse> { Box::pin(async move{self.term_resize_call(request).await?;Ok(EmptyResponse{})}) }
    fn term_close(&self, request: TermCloseRequest) -> HostFuture<'_,EmptyResponse> { Box::pin(async move{self.term_close_call(request).await?;Ok(EmptyResponse{})}) }
    fn term_attach(&self, request: TermAttachRequest) -> HostFuture<'_,TermAttachResponse> { Box::pin(async move{self.term_poll_call(request, u64::MAX).await}) }
    fn term_attach_with_id(&self, request: TermAttachRequest, request_id:u64) -> HostFuture<'_,TermAttachResponse> { Box::pin(async move{self.term_poll_call(request, request_id).await}) }
    fn term_list(&self) -> HostFuture<'_,TermListResponse> { Box::pin(async move{self.term_list_call().await}) }

    fn catalog_get(&self)->HostFuture<'_,CatalogGetResponse>{
        Box::pin(async move{self.require(Capability::Discover)?;Ok(CatalogGetResponse{harnesses:self.harnesses().await,roles:self.roles(),folders:self.folders().into_iter().map(workspace_link).collect()})})
    }
    fn continuation(&self,request:ContinuationRequest)->HostFuture<'_,ContinuationResponse>{
        Box::pin(async move{
            self.require(Capability::FsRead)?;
            let record=self.find_record(&request.session_id).await?;
            let Some(chat)=record.live else{return Err(refusal(ErrorCode::NotFound,"This session was not made by Continue on"))};
            let Some(lineage)=chat.lineage() else{return Err(refusal(ErrorCode::NotFound,"This session was not made by Continue on"))};
            let id=lineage.get("continuationId").and_then(Value::as_str).unwrap_or("");
            Ok(ContinuationResponse{worktree:self.continued_record_for_read(id).await?})
        })
    }
    fn projects_match(&self,request:ProjectsMatchRequest)->HostFuture<'_,ProjectsMatchResponse>{
        Box::pin(async move{
            self.require(Capability::TaskRun)?;
            if request.remote_urls.len()>MAX_PROJECT_REMOTE_URLS || request.remote_urls.iter().any(|url|url.len()>2048) || request.basename.is_empty() || request.basename.len()>256 {return Err(refusal(ErrorCode::InvalidParams,"Project remotes and basename exceed their bounds"));}
            let mut paths=Vec::new();
            for root in self.grant.folders.iter().filter_map(|root|awui_core::platform::real_path(root).ok()) {
                paths.push(root.clone());
                if let Ok(entries)=std::fs::read_dir(&root) {paths.extend(entries.filter_map(|entry|entry.ok()).filter(|entry|entry.file_type().is_ok_and(|kind|kind.is_dir()||kind.is_symlink())).map(|entry|entry.path()));}
            }
            let mut matches=Vec::new();
            for candidate in paths.into_iter().filter_map(|path|awui_core::platform::real_path(path).ok()) {
                if matches.contains(&candidate) || !self.known_root(&candidate) || self.grant.resolve_path(&candidate,&self.state.config().workspace_roots).is_err() {continue}
                let mut remotes=Vec::new();
                for remote in ["origin","upstream"] {
                    let args=vec!["config".into(),"--get".into(),format!("remote.{remote}.url")];
                    // Exit 1 means this remote is absent, not that its URL is empty. The runner's
                    // hardening and 30 s / 64 KiB bounds still apply to that ordinary no-match case.
                    if let Ok(output)=awui_core::git::run(Path::new("git"),&candidate,&args,awui_core::git::Options{timeout:std::time::Duration::from_secs(30),ok_exit:&[1],max_output:64*1024,..Default::default()}).await && output.code == Some(0) {
                        remotes.push(normalize_remote(awui_core::git::text(&output).trim()));
                    }
                }
                let basename=candidate.file_name().map(|name|name.to_string_lossy()).unwrap_or_default();
                let url_match=!request.remote_urls.is_empty()&&request.remote_urls.iter().any(|url|remotes.contains(&normalize_remote(url)));
                let basename_match=remotes.is_empty()&&basename==request.basename;
                if url_match||basename_match {matches.push(candidate);}
            }
            matches.sort();let mut projects=matches.into_iter().map(|path|workspace_link(self.adapter_workspace(path))).collect::<Vec<_>>();projects.truncate(MAX_PROJECT_CANDIDATES);
            Ok(ProjectsMatchResponse{projects})
        })
    }
    fn task_open(&self,request:TaskOpenRequest)->HostFuture<'_,TaskOpenResponse>{
        Box::pin(async move{
            self.require(Capability::TaskRun)?;
            if request.routing.computer.is_some() {return Err(refusal(ErrorCode::NoSecondHop,"This task arrived over a link. Delegate on this computer instead."));}
            let Some(orchestration)=self.state.orchestration() else{return Err(unsupported("task.open"))};
            let caller=self.caller_of()?;
            let workspace= if let Some(folder)=request.routing.folder.as_deref() {
                let path=Path::new(folder);
                self.grant.resolve_path(path,&self.state.config().workspace_roots).map_err(|error|refusal(ErrorCode::Forbidden,error.to_string()))?
            } else {
                let basename=Path::new(&request.launch.workspace_path).file_name().map(|name|name.to_string_lossy().into_owned()).unwrap_or_default();
                let matches=self.projects_match(ProjectsMatchRequest{remote_urls:Vec::new(),basename}).await?.projects;
                if matches.len()!=1 {return Err(refusal(ErrorCode::Conflict,format!("Choose a folder explicitly. Candidate granted projects: {}",serde_json::to_string(&matches).unwrap_or_default())));}
                PathBuf::from(matches[0].path.clone())
            };
            let mut request=request;
            request.launch.workspace_path=workspace.to_string_lossy().into_owned();
            // The role decides first: the grant below is held against what will really run, not against what the caller runs.
            let chosen=orchestration.linked_role(&request,|id|self.state.adapter_for(id).is_some_and(|adapter|self.harness_granted(adapter.as_ref()))).await.map_err(orchestration_link)?;
            if let Some(spec)=&chosen {
                request.launch.harness_id=spec.harness.to_string();
                request.launch.read_only=spec.access==awui_orchestrate::Access::ReadOnly;
            }
            let adapter=self.state.adapter_for(&request.launch.harness_id).filter(|adapter|self.harness_granted(adapter.as_ref())).ok_or_else(||refusal(ErrorCode::Forbidden,"This harness is not granted to the linked caller"))?;
            if self.grant.ceiling.unwrap_or(PermissionCeiling::ReadOnly)!=PermissionCeiling::AutoEdit&&!request.launch.read_only{return Err(refusal(ErrorCode::Forbidden,"A linked task cannot exceed the read-only ceiling"));}
            if request.launch.read_only&&!adapter.capabilities().supports_read_only_open{return Err(refusal(ErrorCode::Unsupported,"This harness cannot open read-only"));}
            let mut opened=orchestration.task_open(request,caller,self.grant.max_tasks,chosen).await.map_err(orchestration_link)?;
            let attached=self.task_attach(TaskAttachRequest{remote_task_id:opened.remote_task_id.clone(),after_seq:None,stream:None}).await?;
            opened.attach=attached;
            Ok(opened)
        })
    }
    fn task_attach(&self,request:TaskAttachRequest)->HostFuture<'_,TaskAttachResponse>{
        Box::pin(async move{
            self.require(Capability::TaskRun)?;
            let session=self.task_attachment(&request.remote_task_id).await?;
            let attached=self.attach_stream(SessionAttachRequest{session_id:session.to_string(),after_seq:request.after_seq,stream:Some(format!("task:{}",request.remote_task_id))}).await?;
            Ok(attached.response)
        })
    }
    fn task_cancel(&self,request:TaskCancelRequest)->HostFuture<'_,EmptyResponse>{
        Box::pin(async move{self.require(Capability::TaskRun)?;let Some(orchestration)=self.state.orchestration()else{return Err(unsupported("task.cancel"))};let caller=self.caller_of()?;orchestration.cancel_target_task(&request.remote_task_id,&caller).await.map_err(orchestration_link)?;Ok(EmptyResponse{}) })
    }
    fn task_decision(&self,request:TaskDecisionRequest)->HostFuture<'_,TaskDecisionResponse>{
        Box::pin(async move{self.require(Capability::TaskRun)?;let Some(orchestration)=self.state.orchestration()else{return Err(unsupported("task.decision"))};let caller=self.caller_of()?;orchestration.task_decision(request,&caller).await.map_err(orchestration_link) })
    }
    fn task_decision_answer(&self,request:TaskDecisionAnswerRequest)->HostFuture<'_,EmptyResponse>{Box::pin(async move{self.require(Capability::TaskRun)?;let Some(orchestration)=self.state.orchestration()else{return Err(unsupported("task.decision.answer"))};let caller=self.caller_of()?;orchestration.task_decision_answer_for(&caller,request).await.map_err(orchestration_link)?;Ok(EmptyResponse{}) })}

    fn link_info(&self) -> HostFuture<'_, LinkInfo> {
        Box::pin(async move {
            self.require(Capability::Discover)?;
            let chats = self.state.chats().list();
            let mut running = 0;
            let mut asking = 0;
            for chat in chats.into_iter().filter(|chat|self.visible_chat(chat)) {
                running += u64::from(chat.status()==awui_harness::chats::Status::Starting || chat.status().is_busy());
                asking += u64::from(chat.session_meta().get("asking").and_then(Value::as_bool)==Some(true));
            }
            let folders = self.folders();
            let folders = folders.into_iter().map(workspace_link).collect();
            Ok(LinkInfo { proto: LinkInfo::PROTOCOL_VERSION, features: vec!["sessions".into(),"tasks".into(),SEED_FEATURE.into(),SOURCE_FEATURE.into()], version: self.state.version().to_string(), name: self.name.as_ref().clone(), capabilities: self.grant.capabilities().to_vec(), folders, harnesses: self.harnesses().await, roles: self.roles(), running, asking })
        })
    }

    fn overview_subscribe(&self, _request: OverviewSubscribe) -> HostFuture<'_, OverviewSubscribeResponse> {
        Box::pin(async move { Ok(self.subscribe_overview_stream().await?.response) })
    }

    fn session_list(&self, request: SessionListRequest) -> HostFuture<'_, SessionListResponse> {
        Box::pin(async move {
            self.require(Capability::SessionsRead)?;
            request.validate()?;
            let hidden = crate::routines::RoutineRuns::read(&self.state.config().state_dir);
            let mut rows = Vec::<SessionSummary>::new();
            let mut workspaces = Vec::<WorkspaceInfo>::new();
            let mut live = HashSet::new();
            for chat in self.state.chats().list().into_iter().filter(|chat|self.visible_chat(chat)) {
                let Some(id) = chat.session_id() else { continue };
                if chat.session_meta().get("status").and_then(Value::as_str)==Some("disposed") { continue; }
                live.insert(id);
                let mut row = chat.session_meta();
                row["workspaceId"] = json!(chat.workspace.id);
                if let Some(marks) = self.state.session_marks().json_of(row["id"].as_str().unwrap_or(""))
                    && let (Some(row),Some(marks))=(row.as_object_mut(),marks.as_object()) { for (key,value) in marks { row.insert(key.clone(),value.clone()); } }
                if let Some(status)=self.state.agent_statuses().get(row["id"].as_str().unwrap_or("")) { row["agentStatus"]=status; }
                rows.push(self.session_summary(row));
                if !workspaces.iter().any(|known|known.id==chat.workspace.id) { workspaces.push(chat.workspace.clone()); }
            }
            let roots = self.lookup_roots();
            let mut listings = tokio::task::JoinSet::new();
            for adapter in self.state.adapters().iter().filter(|adapter|self.harness_granted(adapter.as_ref())).cloned() {
                let roots = roots.clone();
                listings.spawn_blocking(move || { let rows = adapter.recent_sessions(&roots,MAX_SESSION_ROWS); (adapter,rows) });
            }
            let mut errors = Vec::new();
            while let Some(result)=listings.join_next().await {
                let Ok((adapter,history))=result else { errors.push("One harness's session list could not be read".into());continue };
                for row in history {
                    let id = format!("{}:{}",adapter.id(),row.native_id);
                    if live.contains(&id) {
                        // Only opened here: the row keeps the saved session's date.
                        if let Some(at) = row.updated_at.filter(|_|self.state.chats().live_for(adapter.id(),&row.native_id).is_some_and(|chat|chat.talked_at().is_none()))
                            && let Some(known)=rows.iter_mut().find(|known|known.id==id) { known.updated_at=Some(awui_harness::chats::iso_of(at)); }
                        continue;
                    }
                    if self.state.side_chats().owns_session(&id) || hidden.is_hidden(&id) || adapter.hidden_session_ids().contains(&row.native_id) { continue; }
                    if let Some((summary,workspace))=self.record_row(row,adapter.as_ref()) {
                        rows.push(summary);
                        if !workspaces.iter().any(|known|known.id==workspace.id) { workspaces.push(workspace); }
                    }
                }
            }
            rows.sort_by(|a,b|b.updated_at.cmp(&a.updated_at));
            rows.truncate(request.effective_limit());
            workspaces.sort_by(|a,b|a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
            Ok(SessionListResponse { sessions: rows, workspaces: workspaces.into_iter().map(workspace_link).collect::<Vec<_>>(), errors })
        })
    }

    fn session_history(&self, request: SessionHistoryRequest) -> HostFuture<'_, SessionHistoryResponse> {
        Box::pin(async move {
            let session_id = Self::parse_id(&request)?.to_string();
            if request.head_chars==Some(0) || request.tail_chars==Some(0) { return Err(refusal(ErrorCode::InvalidParams,"History character bounds must be positive")); }
            if request.head_chars.is_some_and(|chars|chars>MAX_HISTORY_BYTES) || request.tail_chars.is_some_and(|chars|chars>MAX_HISTORY_BYTES) { return Err(refusal(ErrorCode::Limit,"A history page cannot exceed 8 MiB")); }
            let record = self.find_record(&session_id).await?;
            let Some(chat)=record.live.clone() else {
                let adapter = record.adapter.clone();
                let native_id = record.native_id.clone();
                let folder = record.workspace.path.clone();
                let items = tokio::task::spawn_blocking(move ||adapter.history(Path::new(&folder),&native_id)).await.map_err(|_|internal()).map(awui_core::envelope::visible_items)?;
                if items.is_empty() && !record.adapter.replays_on_open() { return Err(refusal(ErrorCode::NotFound,"Session not found in this harness's own store")); }
                let mut raw = Self::read_snapshot(format!("history:{session_id}"),&record.workspace,&session_id,"idle");
                raw["title"]=items_title(&items);raw["items"]=json!(items);
                let snapshot = self.bounded_snapshot(&mut raw,false,self.state.handovers().has(&session_id))?;
                // An unopened, cold record has no event ring to resume. `replays_on_open` means its
                // next attach can still fetch the canonical history instead of making a silent substitute.
                return Ok(SessionHistoryResponse { session_id, history: ChatHistory { items: snapshot.items.clone(), truncated: snapshot.extra.get("truncated").and_then(Value::as_bool).unwrap_or(false), reset: true, seq: 0, extra: BTreeMap::new() }, snapshot });
            };
            if chat.status()==awui_harness::chats::Status::Disposed { return Err(refusal(ErrorCode::NotFound,"Session not found")); }
            // The head cursor before the snapshot below: the snapshot stands for every frame before it.
            let head = chat.last_event_id();
            let mut raw = chat.snapshot();
            let raw_items = raw.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
            let (raw_items,truncated)=head_tail_chars(raw_items,request.head_chars,request.tail_chars,request.tail);
            raw["items"]=json!(raw_items);
            // Bounding items happens before previewing the snapshot below; the output-cap check is
            // repeated at return because the snapshot's own metadata also occupies the payload.
            let seq=raw.get("lastEventId").and_then(Value::as_u64).unwrap_or(head);
            let snapshot=self.bounded_snapshot(&mut raw,self.grant.allows(Capability::SessionsWrite),self.state.handovers().has(&session_id))?;
            Ok(SessionHistoryResponse { session_id, history: ChatHistory { items:snapshot.items.clone(),truncated,reset:false,seq,extra:BTreeMap::new() },snapshot })
        })
    }

    fn session_attach(&self, request: SessionAttachRequest) -> HostFuture<'_, SessionAttachResponse> {
        Box::pin(async move {
            self.require(Capability::SessionsRead)?;
            let attachment=self.attach_stream(request).await?;
            if !attachment.response.reset && !attachment.replay.is_empty() {
                // L0 has no replay field in this response. The adapter's `attach_stream` supplies it;
                // never pretend that an empty latest-events page is the whole session transcript.
                return Err(refusal(ErrorCode::Conflict,"Replay requires the local attachment stream"));
            }
            Ok(attachment.response)
        })
    }

    fn session_detach(&self, request: SessionDetachRequest) -> HostFuture<'_, EmptyResponse> {
        Box::pin(async move {
            self.require(Capability::SessionsRead)?;
            let Some(chat)=self.state.chats().get(&request.remote_chat_id) else { return Ok(EmptyResponse {}); };
            if !self.visible_chat(&chat) { return Err(refusal(ErrorCode::NotFound,"Chat not found")); }
            // Receiver ownership is cancellation: `Chat::subscribe` has no global unsubscribe call,
            // and closing a remote viewer must never stop or dispose the user's run.
            let _ = chat; // It stays live; dropping `ChatAttachment::live` removes its receiver.
            Ok(EmptyResponse {})
        })
    }
}

fn head_tail_chars(items: Vec<Value>, head: Option<usize>, tail: Option<usize>, prefer_tail: bool) -> (Vec<Value>, bool) {
    if head.is_none() && tail.is_none() { return page_items(Value::Array(items),MAX_HISTORY_BYTES,prefer_tail); }
    // An explicit budget applies to characters across item text, then to whole item pages. Both
    // bounds are independent: two specified 10k budgets cannot silently become one 10k budget.
    let mut budget = if prefer_tail { tail.or(head).unwrap_or(MAX_HISTORY_BYTES) } else { head.or(tail).unwrap_or(MAX_HISTORY_BYTES) };
    let mut selected = Vec::new();
    let mut remaining = items.clone();
    while let Some(item)=if prefer_tail {remaining.pop()} else if remaining.is_empty(){None}else{Some(remaining.remove(0))} {
        let required=item.get("text").or_else(||item.get("output")).and_then(Value::as_str).unwrap_or("").chars().count();
        if required>budget { return (selected,true); }
        if prefer_tail {selected.insert(0,item)} else {selected.push(item)}
        budget=budget.saturating_sub(required);
        if budget==0 { break; }
    }
    let truncated=selected.len()<items.len();
    let (selected,overflow)=page_items(json!(selected),MAX_HISTORY_BYTES,prefer_tail);
    (selected,truncated||overflow)
}

// Aliases keep the public wire type and the server's workspace type unmistakable at conversion sites.
use awui_link::protocol::WorkspaceInfo as WorkspaceInfoLink;
use std::collections::VecDeque;

fn workspace_link(workspace: WorkspaceInfo) -> WorkspaceInfoLink { WorkspaceInfoLink { id: workspace.id, path: workspace.path, name: workspace.name } }
