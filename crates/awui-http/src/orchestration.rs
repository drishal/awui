//! The live ChatHost and one durable orchestrator for this server process.
//!
//! Every delegated child is an ordinary chat with harness-enforced access, hidden from user
//! listings by its internal owner. A wake enters the parent's normal prompt/queue path; the
//! ledger marks it delivered only after that path accepts it. Catalogues and tokens remain in
//! the state folder and process memory respectively, never in a snapshot or log.

use std::{collections::HashMap, path::{Path, PathBuf}, sync::{Arc, Mutex, OnceLock}};
use awui_core::workspaces::WorkspaceInfo;
use awui_harness::{chats::{Chat, Chats, Status}, types::Adapter};
use awui_orchestrate::{
    lifecycle::{CallContext, ChatHost, ChildHandle, ChildLaunch, ChildSettled, DelegateRequest, Effect, HostFuture, OrchestrationError, Orchestrator},
    limits::OrchestrationLimits,
    results::ChildItem,
    review::IntegrationRecord,
    roles::DelegationRole,
    tools::{self, DispatchContext, OrchCallerKind, ToolCall, ToolOutput, ToolServices},
    types::{ChatId, HarnessId, SessionId, TaskId},
};
use awui_core::orchestration_store::TaskStore;
use serde_json::{Value, json};
use tokio::sync::{Mutex as AsyncMutex, watch};

pub const ORCH_TOKEN_HEADER: &str = "x-awui-orch-token";
const TOKEN_TTL_MS: i64 = 12 * 60 * 60 * 1000;
const RESERVE_TTL_MS: i64 = 60_000;

type Engine = Orchestrator<ServerChatHost, TaskStore>;
type Settings = Arc<dyn Fn() -> (OrchestrationLimits, Vec<DelegationRole>) + Send + Sync>;

#[derive(Clone)]
struct Credential { chat: Option<String>, expires_at: i64 }

/// A host-owned registry subscription; a consumer may be replaced only after it has ended.
#[derive(Clone)]
pub struct ServerChatHost {
    chats: Arc<Chats>,
    adapters: Vec<Arc<dyn Adapter>>,
    operations: Arc<Mutex<Option<crate::operations::Operations>>>,
    waiting: Arc<Mutex<HashMap<String, watch::Receiver<Option<ChildSettled>>>>>,
    observers: Arc<Mutex<HashMap<String, tokio::task::JoinHandle<()>>>>,
}

impl ServerChatHost {
    pub fn new(chats: Arc<Chats>, adapters: Vec<Arc<dyn Adapter>>) -> Self {
        Self { chats, adapters, operations: Arc::new(Mutex::new(None)), waiting: Arc::new(Mutex::new(HashMap::new())), observers: Arc::new(Mutex::new(HashMap::new())) }
    }
    fn adapter(&self, id: &str) -> Result<Arc<dyn Adapter>, OrchestrationError> {
        self.adapters.iter().find(|adapter| adapter.id() == id).cloned().ok_or_else(|| OrchestrationError::new("unknown_harness", format!("No live harness {id}")))
    }
    fn get(&self, id: &ChatId) -> Result<Arc<Chat>, OrchestrationError> {
        self.chats.get(id.as_str()).ok_or_else(|| OrchestrationError::new("chat_not_found", "The child's chat is not live in this server"))
    }
    fn watch(&self, service: &OrchestrationService, child: ChatId, receiver: watch::Receiver<Option<ChildSettled>>) {
        if self.observers.lock().unwrap_or_else(|error| error.into_inner()).contains_key(child.as_str()) { return; }
        let weak = Arc::downgrade(&service.inner);
        let host = self.clone();
        let key = child.to_string();
        let handle = tokio::spawn({
            let finished = host.observers.clone();
            let key = key.clone();
            async move {
            let mut settled = receiver;
            loop {
                if let Some(outcome) = { *settled.borrow() } {
                    if let Some(inner) = weak.upgrade() { OrchestrationService { inner }.child_settled(&child, outcome).await; }
                    if !settled.has_changed().unwrap_or(false) { break; }
                }
                if settled.changed().await.is_err() { break; }
            }
            finished.lock().unwrap_or_else(|error| error.into_inner()).remove(&key);
            }
        });
        self.observers.lock().unwrap_or_else(|error| error.into_inner()).insert(key, handle);
    }
}

impl ChatHost for ServerChatHost {
    fn supports_read_only_open(&self, harness_id: &HarnessId) -> bool {
        self.adapter(harness_id.as_str()).is_ok_and(|adapter| adapter.capabilities().supports_read_only_open)
    }

    fn spawn(&self, launch: ChildLaunch) -> HostFuture<'_, ChildHandle> {
        Box::pin(async move {
            let adapter = self.adapter(launch.harness_id.as_str())?;
            if launch.read_only && !adapter.capabilities().supports_read_only_open {
                return Err(OrchestrationError::new("read_only_unsupported", "This harness cannot open a child read-only"));
            }
            let mut workspace = self.chats.get(launch.parent_chat_id.chat_id.as_str()).map(|parent| parent.workspace.clone()).unwrap_or_else(|| WorkspaceInfo {
                id: awui_core::workspaces::workspace_id(Path::new(&launch.workspace_path)),
                path: launch.workspace_path.clone(),
                name: Path::new(&launch.workspace_path).file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default(),
                direnv: None,
            });
            let mut isolated = None;
            if launch.isolation == awui_orchestrate::Isolation::Worktree {
                let ops = self.operations.lock().unwrap_or_else(|error| error.into_inner()).clone().ok_or_else(|| OrchestrationError::new("unsupported", "Isolation is not wired on this server"))?;
                let fork = ops.runner.git(Path::new(&workspace.path), &["rev-parse", "HEAD"], Default::default()).await.map_err(|error| OrchestrationError::new("bad_base", error.message))?;
                let fork = fork.trim().to_string();
                let slug = format!("task-{}", awui_harness::chats::uuid_v4().chars().take(8).collect::<String>());
                let tree = ops.trees.create(&workspace, &slug, &fork, &[]).await.map_err(|error| OrchestrationError::new("worktree_failed", error.message))?;
                workspace.path = tree.info.path.clone();
                isolated = Some(awui_orchestrate::WorktreeIsolation { worktree_id: tree.info.id, branch: tree.info.branch, fork });
            }
            // The bare explicit open disables inherited credentials and preserves read-only flags.
            let child = self.chats.create_bare(adapter.as_ref(), workspace, launch.read_only);
            child.hide();
            child.set_lineage(json!({"kind":"delegate", "parentChatId":launch.parent_chat_id.chat_id.to_string(), "parentTitle":launch.parent_chat_id.title.clone(), "depth":launch.parent_chat_id.depth + 1}));
            for (key, selected) in [("model", launch.model.clone()), ("thinkingLevel", launch.thinking_level.clone())] {
                if let Some(selected) = selected
                    && let Err((_, code)) = child.set_config(&json!({key:selected})) {
                    child.dispose("The chosen model or thinking level was refused");
                    self.chats.remove(&child.chat_id);
                    return Err(OrchestrationError::new("config_rejected", format!("The child harness refused the {key}: {code}")));
                }
            }
            let session_id = child.session_id().map(SessionId::parse).transpose().map_err(|error| OrchestrationError::new("invalid_session", error.to_string()))?;
            let chat_id = ChatId::parse(&child.chat_id).map_err(|error| OrchestrationError::new("invalid_chat", error.to_string()))?;
            let (settle_tx, settle_rx) = watch::channel(None);
            self.waiting.lock().unwrap_or_else(|error| error.into_inner()).insert(child.chat_id.clone(), settle_rx.clone());
            // Subscribe before the engine sends. An immediately-settling fake cannot lose its end.
            let mut events = child.subscribe(None).1;
            tokio::spawn(async move {
                loop {
                    match events.recv().await {
                        Ok(frame) if frame.event.get("type").and_then(Value::as_str) == Some("status") => match frame.event.get("status").and_then(Value::as_str) {
                            Some("idle") => { let _ = settle_tx.send(Some(ChildSettled::Done)); },
                            Some("error") => { let _ = settle_tx.send(Some(ChildSettled::Failed)); },
                            Some("disposed") => { let _ = settle_tx.send(Some(ChildSettled::Closed)); break; },
                            _ => {},
                        },
                        Ok(_) => {},
                        Err(_) => break,
                    }
                }
            });
            Ok(ChildHandle { chat_id, isolated, session_id, computer_id: None, computer_name: None, remote_task_id: None })
        })
    }

    fn send(&self, child: &ChatId, prompt: &str) -> HostFuture<'_, ()> {
        let prompt = prompt.to_string(); let chat = self.get(child);
        Box::pin(async move { chat?.send(&prompt); Ok(()) })
    }
    fn interrupt(&self, child: &ChatId) -> HostFuture<'_, ()> {
        let chat = self.get(child);
        Box::pin(async move { chat?.abort(); Ok(()) })
    }
    fn items(&self, child: &ChatId) -> HostFuture<'_, Vec<ChildItem>> {
        let chat = self.get(child);
        Box::pin(async move {
            Ok(chat?.items().into_iter().filter_map(|item| {
                let kind = match item.get("kind").and_then(Value::as_str)? {
                    "user" => awui_orchestrate::results::ChildItemKind::User,
                    "assistant" => awui_orchestrate::results::ChildItemKind::Assistant,
                    "tool" => awui_orchestrate::results::ChildItemKind::Tool,
                    "notice" => awui_orchestrate::results::ChildItemKind::Notice,
                    "request" => awui_orchestrate::results::ChildItemKind::Request,
                    _ => return None,
                };
                Some(ChildItem { kind, text: item.get("text").and_then(Value::as_str).unwrap_or("").to_string(), error: item.get("error").and_then(Value::as_str).map(str::to_string) })
            }).collect())
        })
    }
    fn settled_status(&self, child: &ChatId) -> Option<ChildSettled> {
        self.get(child).ok().and_then(|chat|match chat.status(){Status::Idle=>Some(ChildSettled::Done),Status::Error|Status::Disposed=>Some(ChildSettled::Failed),_=>None})
    }
    fn subscribe_settled(&self, child: &ChatId) -> HostFuture<'_, watch::Receiver<Option<ChildSettled>>> {
        let receiver = self.waiting.lock().unwrap_or_else(|error| error.into_inner()).get(child.as_str()).cloned();
        Box::pin(async move { receiver.ok_or_else(|| OrchestrationError::new("subscription_failed", "This child has no settlement subscription")) })
    }
}

struct Inner {
    engine: AsyncMutex<Engine>,
    credentials: Mutex<HashMap<String, Credential>>,
    decisions: AsyncMutex<awui_orchestrate::decisions::DecisionStore>,
    host: ServerChatHost,
    settings: Settings,
    plans: AsyncMutex<awui_orchestrate::plan_store::PlanStore>,
    proposals: OnceLock<crate::proposal_tools::Proposals>,
    memory: OnceLock<crate::memory_tools::MemoryTools>,
    pr: OnceLock<crate::pr_tools::PrOperationTools>,
    review: OnceLock<crate::review_tools::ReviewTools>,
    base_url: String,
    catalogue: PathBuf,
    statuses: Arc<Mutex<std::collections::BTreeMap<awui_orchestrate::types::SessionId, awui_orchestrate::tools::AgentStatusLine>>>,
    log: Arc<dyn Fn(&str) + Send + Sync>,
}

/// The only task writer in the HTTP process. Clones share its engine's exclusive write lock.
#[derive(Clone)]
pub struct OrchestrationService { inner: Arc<Inner> }

impl OrchestrationService {
    pub async fn open(chats: Arc<Chats>, adapters: Vec<Arc<dyn Adapter>>, state_dir: &Path, port: u16, settings: Settings, log: Arc<dyn Fn(&str) + Send + Sync>) -> Result<Self, OrchestrationError> {
        let host = ServerChatHost::new(chats, adapters);
        let engine = Engine::open(host.clone(), TaskStore::new(Some(state_dir))).await?;
        let base_url = std::env::var("AWUI_BASE_URL").unwrap_or_else(|_| format!("http://127.0.0.1:{port}"));
        let inner = Arc::new(Inner {
            engine: AsyncMutex::new(engine),
            decisions: AsyncMutex::new(awui_orchestrate::decisions::DecisionStore::new(Some(state_dir.join("orchestration").join("decisions.json"))).ready(now_ms())),
            plans:AsyncMutex::new(awui_orchestrate::plan_store::PlanStore::open(Some(state_dir.join("orchestration").join("plans.json")),now_ms())),
            credentials: Mutex::new(HashMap::new()),
            review: OnceLock::new(),
            pr: OnceLock::new(),
            proposals: OnceLock::new(),
            memory:OnceLock::new(),
            host, settings, base_url, catalogue: state_dir.join("orchestration").join("tools.json"), statuses:Arc::new(Mutex::new(std::collections::BTreeMap::new())), log,
        });
        let service = Self { inner };
        let effects = {
            let mut engine = service.inner.engine.lock().await;
            if let Err(error) = engine.recover().await { (service.inner.log)(&format!("orchestration recovery: {error}")); }
            let _ = engine.flush_wakes();
            engine.take_effects()
        };
        service.dispatch_effects(effects).await;
        Ok(service)
    }

    pub fn configure_operations(&self,operations:crate::operations::Operations){*self.inner.host.operations.lock().unwrap_or_else(|error|error.into_inner())=Some(operations);}
    pub fn settings(&self) -> (OrchestrationLimits, Vec<DelegationRole>) { (self.inner.settings)() }
    pub fn base_url(&self) -> &str { &self.inner.base_url }
    pub fn enabled(&self) -> bool { self.settings().0.enabled }
    pub fn catalogue_file(&self) -> &Path { &self.inner.catalogue }
    pub fn write_catalogue(&self) -> Result<(), String> {
        let content = serde_json::to_vec(&tools::catalogue()).map_err(|error| error.to_string())?;
        let directory = self.inner.catalogue.parent().ok_or_else(|| "catalogue has no folder".to_string())?;
        std::fs::create_dir_all(directory).map_err(|error| error.to_string())?;
        let tmp = self.inner.catalogue.with_extension(format!("json.{}.tmp", std::process::id()));
        std::fs::write(&tmp, content).map_err(|error| error.to_string())?;
        #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600)).map_err(|error| error.to_string())?; }
        std::fs::rename(tmp, &self.inner.catalogue).map_err(|error| error.to_string())
    }

    pub fn mint(&self) -> (String, String) {
        let token = awui_harness::chats::uuid_v4().replace('-', "") + &awui_harness::chats::uuid_v4().replace('-', "");
        self.inner.credentials.lock().unwrap_or_else(|error| error.into_inner()).insert(token.clone(), Credential { chat: None, expires_at: now_ms() + RESERVE_TTL_MS });
        (token, format!("{}/api/orchestration", self.inner.base_url))
    }
    pub fn reserved(&self, token: &str) -> bool {
        if token.is_empty() { return false; }
        let mut credentials = self.inner.credentials.lock().unwrap_or_else(|error| error.into_inner());
        credentials.retain(|_, credential| credential.expires_at > now_ms());
        credentials.contains_key(token)
    }
    pub fn token_expired(&self, token: &str) -> bool {
        self.inner.credentials.lock().unwrap_or_else(|error| error.into_inner()).get(token).is_some_and(|credential| credential.expires_at <= now_ms())
    }
    pub fn caller(&self, token: &str) -> Option<Arc<Chat>> {
        if token.is_empty() { return None; }
        let credentials = self.inner.credentials.lock().unwrap_or_else(|error| error.into_inner());
        let credential = credentials.get(token)?;
        if credential.expires_at <= now_ms() { return None; }
        if credential.chat.as_deref().is_none(){return None;}
        let chat_id = credential.chat.as_ref()?;
        self.inner.host.chats.get(chat_id).filter(|chat| !chat.is_hidden() && chat.side_id().is_none())
    }
    pub fn register_chat(&self, chat_id: &str) {
        let Some(chat) = self.inner.host.chats.get(chat_id)else{return};
        let Some(token) = chat.orchestration_token() else{return};
        if !self.reserved(&token) || chat.is_hidden() || chat.side_id().is_some() { return; }
        let service=self.clone();
        tokio::spawn(async move {service.restore_proposals(&chat).await;});
        if let Some(mut credentials) = self.inner.credentials.lock().ok()
            && let Some(credential) = credentials.get_mut(&token) {
            credential.chat = Some(chat_id.to_string());
            credential.expires_at = now_ms() + TOKEN_TTL_MS;
        }
    }
    fn caller_kind(&self, chat: &Arc<Chat>) -> OrchCallerKind {
        if chat.config_json().get("permissionMode").and_then(Value::as_str).is_some_and(|mode| tools::is_read_only_permission_mode(Some(mode))) { OrchCallerKind::ReadOnlyPermission }
        else if chat.read_only_harness() { OrchCallerKind::ReadOnlyHarness }
        else { OrchCallerKind::Normal }
    }
    pub fn tools_for(&self, token: &str) -> Vec<awui_orchestrate::tools::OrchTool> {
        self.caller(token).map_or_else(|| tools::tools_for_caller(OrchCallerKind::Normal), |chat| tools::tools_for_caller(self.caller_kind(&chat)))
    }

    pub async fn prompts(&self, only: Option<&str>) -> Result<Vec<awui_orchestrate::tools::McpPrompt>, OrchestrationError> {
        let prompts=awui_orchestrate::skills::all()?.into_iter().filter(|skill|only.is_none_or(|name|name==skill.name)).map(|skill|awui_orchestrate::tools::McpPrompt{name:skill.name,description:skill.description,text:skill.text}).collect::<Vec<_>>();
        if prompts.is_empty(){return Err(OrchestrationError::new("invalid_request",format!("No skill named {}; they are council, advisor, handoff",only.unwrap_or(""))))}Ok(prompts)
    }

    /// The engine's caller identifies a chat and native session, with a graph depth from the
    /// durable parent task rather than a model-supplied depth or session path.
    pub async fn context(&self, chat: Arc<Chat>) -> DispatchContext {
        let harness_id = HarnessId::parse(&chat.harness_id).unwrap_or_else(|_| HarnessId::parse("fake").expect("fake harness id"));
        let chat_id = ChatId::parse(&chat.chat_id).expect("registry chat id");
        let depth = {
            let engine = self.inner.engine.lock().await;
            engine.ledger.tasks.iter().find(|task| task.child_chat_id.as_ref() == Some(&chat_id)).map_or(0, |task| task.depth)
        };
        let kind = self.caller_kind(&chat);
        let read_only_harnesses = self.inner.host.adapters.iter().filter(|adapter| adapter.capabilities().supports_read_only_open).filter_map(|adapter| HarnessId::parse(adapter.id()).ok()).collect::<Vec<_>>();
        DispatchContext {
            caller: CallContext { chat_id, session_id: chat.session_id().and_then(|session| SessionId::parse(session).ok()), harness_id: harness_id.clone(), workspace_path: chat.workspace.path.clone(), title: Some(chat.title()), depth, link_origin: false, remaining_depth: None },
            turn_id: format!("turn-{}", chat.items().iter().filter(|item| item["kind"] == "user").count()),
            caller_kind: kind,
            caller_launch: awui_orchestrate::roles::LaunchSpec { role: awui_orchestrate::RoleId::parse("general").expect("general"), brief: String::new(), harness: harness_id, model: None, thinking_level: None, access: awui_orchestrate::Access::Write, isolation: awui_orchestrate::Isolation::None, fallback_harness: None },
            models: Vec::new(), roles: Vec::new(), limits: Default::default(), primary_harness_available: true, fallback_harness_available: true,
            read_only_harnesses, now: now_ms(),
        }
    }

    pub async fn call(&self, chat: Arc<Chat>, name: String, arguments: Value) -> Result<ToolOutput, OrchestrationError> {
        let caller_kind=self.caller_kind(&chat);
        if tools::OrchTool::find_tool(&name,&tools::orch_tools()).is_none(){return Err(OrchestrationError::new("unknown_tool",format!("No such tool: {name}")))}
        if tools::known_but_refused_for_caller(&name,caller_kind){return Err(OrchestrationError::new("caller_read_only",format!("{name} is not available to a read-only caller")))}
        // Keep the large debug-mode PR future off the worker's poll stack, especially after a card resumes into git.
        if matches!(name.as_str(),"pr_read"|"ci_logs"|"pr_watch"|"pr_unwatch"|"pr_create"|"ci_rerun"){return Box::pin(self.pr_call(chat,&name,arguments)).await;}
        if name=="routine_propose"{return self.proposals()?.propose(chat,arguments).await;}
        if name=="memory_propose" {
            let bot=self.bot_for_memory(&chat).await?;
            let secret=awui_orchestrate::residents::contains_live_secret(arguments.get("text").and_then(Value::as_str).unwrap_or(""),&chat.secret_values());
            return self.memory_tools()?.propose(chat,bot,secret,arguments).await;
        }
        if name=="task_review" {
            let task=arguments.get("taskId").and_then(Value::as_str).ok_or_else(||OrchestrationError::new("invalid_request","taskId is required"))?;
            return self.review_of(chat,task).await;
        }
        let (limits, roles) = self.settings();
        let mut context = self.context(chat).await;
        context.limits = limits;
        context.roles = roles;
        let mut decisions=self.inner.decisions.lock().await;
        let mut plans=self.inner.plans.lock().await;
        let mut services = ToolServices {decisions:Some(std::mem::replace(&mut *decisions,awui_orchestrate::decisions::DecisionStore::memory())),plans:std::mem::take(&mut *plans),statuses:self.inner.statuses.lock().unwrap_or_else(|error|error.into_inner()).clone(),..Default::default()};
        let mut engine = self.inner.engine.lock().await;
        let result = tools::dispatch(ToolCall { name, arguments }, &mut *engine, &context, &mut services).await;
        let effects = engine.take_effects();
        if result.is_ok() { let output=std::mem::take(&mut services.plans); *plans=output;plans.persist(&context.caller).await?; }
        drop(plans);
        if let Some(store)=services.decisions {*decisions=store;}
        *self.inner.statuses.lock().unwrap_or_else(|error|error.into_inner())=services.statuses;
        drop(decisions);
        let children = engine.ledger.tasks.iter().filter(|task| task.state.is_live()).filter_map(|task| task.child_chat_id.clone()).collect::<Vec<_>>();
        drop(engine);
        self.observe_children(children).await;
        self.announce().await;
        self.dispatch_effects(effects).await;
        self.announce().await;
        result
    }

    /// The fake's delegate event follows exactly the same engine dispatch as an external tool.
    pub fn handle_delegate(&self, parent: &Arc<Chat>, request: DelegateRequest) {
        let parent = parent.clone(); let service = self.clone();
        tokio::spawn(async move {
            let brief = request.brief.clone(); let title = request.title.clone();
            let (limits, roles) = service.settings();
            let mut context = service.context(parent.clone()).await;
            let tool = ToolCall::new("delegate_task", serde_json::to_value(awui_orchestrate::tools::DelegateTaskArgs { brief, harness: None, profile: None, model: None, thinking_level: None, permission_mode: None, role: None, title, workspace_id: None, isolation: None, notify: None, client_request_id: None, completion_group: None, write_scope: None, access: None, computer: None, folder: None }).unwrap_or(Value::Null));
            context.limits = limits; context.roles = roles;
            let mut decisions = service.inner.decisions.lock().await;
            let mut services = ToolServices { decisions: Some(std::mem::replace(&mut *decisions, awui_orchestrate::decisions::DecisionStore::memory())), ..Default::default() };
            let mut engine = service.inner.engine.lock().await;
            let dispatch_result = tools::dispatch(tool, &mut *engine, &context, &mut services).await;
            if let Some(store)=services.decisions {*decisions=store;}
            drop(decisions);
            if let Err(error) = dispatch_result {
                (service.inner.log)(&format!("orchestration dispatch: {error}"));
            }
            let effects = engine.take_effects();
            let children = engine.ledger.tasks.iter().filter(|task| task.state.is_live()).filter_map(|task| task.child_chat_id.clone()).collect::<Vec<_>>();
            drop(engine);
            service.observe_children(children).await;
            service.announce().await;
            service.dispatch_effects(effects).await;
            service.announce().await;
        });
    }

    async fn observe_children(&self, children: Vec<ChatId>) {
        for child in children {
            let receiver = self.inner.host.waiting.lock().unwrap_or_else(|error| error.into_inner()).get(child.as_str()).cloned();
            if let Some(receiver) = receiver { self.inner.host.watch(self, child, receiver); }
        }
    }
    pub async fn all_decisions(&self) -> Vec<awui_orchestrate::decisions::StoredDecision> {
        self.inner.decisions.lock().await.decisions().to_vec()
    }

    pub async fn ask_decision_once(
        &self,
        chat: Arc<Chat>,
        id: &str,
    ) -> Result<Value, OrchestrationError> {
        let context = self.context(chat.clone()).await;
        let task = {
            let engine = self.inner.engine.lock().await;
            let id = TaskId::parse(id).map_err(|error| OrchestrationError::new("unknown_task", error.to_string()))?;
            engine.owned_task(&context.caller, &id).cloned()?
        };
        let Some(child_id) = task.child_chat_id.filter(|_|task.state.is_live()) else { return Err(OrchestrationError::new("task_not_running", "The delegated child is not live")); };
        let child_context = self.context(self.host_child(child_id).await?).await;
        let mut decisions = self.inner.decisions.lock().await;
        let mut engine = self.inner.engine.lock().await;
        let mut services = ToolServices { decisions: Some(std::mem::replace(&mut *decisions, awui_orchestrate::decisions::DecisionStore::memory())), ..Default::default() };
        let outcome = tools::dispatch(ToolCall::new("request_decision", serde_json::json!({"question":"Keep this decision?", "decisionId":"restart"})), &mut *engine, &child_context, &mut services).await;
        drop(engine);
        if let Some(store) = services.decisions { *decisions = store; }
        match outcome { Ok(output) => Ok(output.data), Err(error) => Err(error) }
    }

    async fn host_child(&self, id: ChatId) -> Result<Arc<Chat>, OrchestrationError> {
        self.inner.host.chats.get(id.as_str()).ok_or_else(|| OrchestrationError::new("chat_not_found", "No live delegated child"))
    }

    async fn child_settled(&self, child: &ChatId, outcome: ChildSettled) {
        let mut engine = self.inner.engine.lock().await;
        let Some(id) = engine.task_by_child(child).map(|task| task.id.clone()) else { return };
        let reason = (outcome != ChildSettled::Done).then(|| "the harness's run did not settle successfully".to_string());
        if let Err(error) = engine.settle(&id, outcome.outcome(), reason, None).await { (self.inner.log)(&format!("orchestration settle: {error}")); }
        let _ = engine.flush_wakes();
        let effects = engine.take_effects();
        let task = engine.task_by_child(child).cloned();
        drop(engine);
        if let Some(task)=task && task.isolation.is_some() {
            let Some(parent)=self.inner.host.chats.get(task.parent_chat_id.as_str()) else{return};
            let Some(isolation)=task.isolation else{return};
            let load = async {
                let owner=self.reviews()?;
                let lead=owner.git_runner().git(Path::new(&parent.workspace.path),&["rev-parse","HEAD"],Default::default()).await.map_err(|error|OrchestrationError::new("git_failed",error.message))?;
                owner.track(awui_orchestrate::review::IntegrationRecord {task_id:task.id.to_string(),workspace_id:parent.workspace.id.clone(),workspace_path:parent.workspace.path.clone(),worktree_id:isolation.worktree_id,branch:isolation.branch,fork:isolation.fork,lead_head:lead.trim().to_string(),created_at:now_ms(),review:None,applied_at:None,discarded_at:None}).await
            };
            if let Err(error)=load.await {(self.inner.log)(&format!("orchestration review track: {error}"));}
        }
        self.announce().await;
        self.dispatch_effects(effects).await;
        self.announce().await;
    }

    async fn dispatch_effects(&self, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::Wake { parent, text, task_ids } => self.wake_parent(parent, text, task_ids).await,
                Effect::Interrupt(child) => { let _ = self.inner.host.interrupt(&child).await; },
            }
        }
    }

    async fn wake_parent(&self, parent: CallContext, text: String, ids: Vec<TaskId>) {
        let Some(chat) = self.inner.host.chats.get(parent.chat_id.as_str()).or_else(|| parent.session_id.as_ref().and_then(|session| self.inner.host.chats.live_for(&parent.harness_id.to_string(), session.as_str().strip_prefix(&format!("{}:", parent.harness_id)).unwrap_or(session.as_str())))) else {
            // A pending durable group is eligible again after its next ordinary parent registers.
            let mut engine = self.inner.engine.lock().await;
            for group in &mut engine.ledger.runtime.groups { if ids.iter().all(|id| group.members.contains_key(id)) { group.dispatched = false; } }
            return;
        };
        let busy = matches!(chat.status(), Status::Running | Status::Starting | Status::Compacting);
        let capabilities = chat.snapshot().get("capabilities").cloned().unwrap_or(Value::Null);
        let mode = if busy && capabilities["supportsSteer"] == true { "steer" } else if busy && capabilities["supportsFollowUp"] == true { "followUp" } else { "normal" };
        match chat.send_mode(&text, mode).await {
            Ok(()) => { let mut engine = self.inner.engine.lock().await; let _ = engine.mark_wake_delivered(&ids, now_ms()).await; },
            Err((_, message)) => {
                (self.inner.log)(&format!("orchestration: could not wake parent {}: {message}", parent.chat_id));
                let mut engine = self.inner.engine.lock().await;
                for group in &mut engine.ledger.runtime.groups { if ids.iter().all(|id| group.members.contains_key(id)) { group.dispatched = false; } }
            },
        }
    }

    /// Publish the task row, as well as its parent snapshot; there is no second transcript DB.
    async fn announce(&self) {
        let tasks = { self.inner.engine.lock().await.ledger.tasks.clone() };
        for chat in self.inner.host.chats.list() {
            let session = chat.session_id();
            let views = tasks.iter().filter(|task| task.parent_chat_id.as_str() == chat.chat_id || session.as_ref().is_some_and(|session| task.parent_session_id.as_ref().is_some_and(|id| id.as_str() == session))).map(|task| serde_json::to_value(task.view()).unwrap_or(Value::Null)).collect::<Vec<_>>();
            chat.replace_delegated(views.clone(), false);
            for task in views { if let Some(id) = task["id"].as_str() { chat.update_delegated(id, json!({})); } }
        }
    }
    /// Re-attach a resumed/opened chat to its native-session-owned task and lineage facts.
    /// This stamps the live registry before the route returns its snapshot or row.
    pub async fn attach_chat(&self, chat: &Arc<Chat>) {
        let tasks = self.inner.engine.lock().await.ledger.tasks.clone();
        if chat.lineage().is_none()
            && let Some(task) = tasks.iter().find(|task| task.child_session_id.as_ref().is_some_and(|session|Some(session.as_str())==chat.session_id().as_deref()) || task.child_chat_id.as_ref().is_some_and(|id|id.as_str()==chat.chat_id))
        {
            chat.set_lineage(json!({"kind":"delegate", "taskId":task.id, "parentChatId":task.parent_chat_id, "parentTitle":task.parent_title, "parentSessionId":task.parent_session_id, "depth":task.depth, "taskTitle":task.title, "role":(!task.role.is_empty()).then(||task.role.clone())}));
        }
        let session = chat.session_id();
        let views = tasks.into_iter().filter(|task|task.parent_chat_id.as_str()==chat.chat_id || session.as_ref().is_some_and(|session|task.parent_session_id.as_ref().is_some_and(|id|id.as_str()==session))).map(|task|serde_json::to_value(task.view()).unwrap_or(Value::Null)).collect();
        chat.replace_delegated(views,false);
    }
    pub async fn sync_chat(&self, chat: &Arc<Chat>) { self.announce().await; let _ = chat; }
    pub async fn latest_plan(&self,chat:Arc<Chat>)->Result<Option<awui_orchestrate::plan_store::StoredPlan>,OrchestrationError>{let context=self.context(chat).await;Ok(self.inner.plans.lock().await.latest_for(&context.caller).cloned())}
    pub async fn tasks_json(&self, chat: &Arc<Chat>) -> Vec<Value> {
        let context = self.context(chat.clone()).await;
        let engine = self.inner.engine.lock().await;
        engine.caller_owned_tasks(&context.caller).into_iter().map(|task| serde_json::to_value(task.view()).unwrap_or(Value::Null)).collect()
    }
    fn pr(&self)->Result<&crate::pr_tools::PrOperationTools,OrchestrationError>{
        let operations=self.inner.host.operations.lock().unwrap_or_else(|error|error.into_inner()).clone().ok_or_else(||OrchestrationError::new("unsupported","PR tools are not wired on this server"))?;
        let settings=self.inner.settings.clone();
        Ok(self.inner.pr.get_or_init(||crate::pr_tools::PrOperationTools::new(&operations.runner,Arc::new(move||settings().0.pr_tools),operations.pr_watches,operations.wake_pr_watches)))
    }
    pub async fn pr_answer(&self,chat:&Chat,id:&str,answer:&Value)->bool {match self.pr(){Ok(pr)=>pr.answer(chat,id,answer).await,Err(_)=>false}}
    pub async fn pr_call(&self,chat:Arc<Chat>,name:&str,arguments:Value)->Result<ToolOutput,OrchestrationError>{self.pr()?.call(chat,name,arguments).await}
    fn memory_tools(&self)->Result<&crate::memory_tools::MemoryTools,OrchestrationError>{
        let operations=self.inner.host.operations.lock().unwrap_or_else(|error|error.into_inner()).clone().ok_or_else(||OrchestrationError::new("unsupported","Bot memory is not wired on this server"))?;
        let root=self.inner.catalogue.parent().and_then(Path::parent).unwrap_or_else(||Path::new(""));
        Ok(self.inner.memory.get_or_init(||crate::memory_tools::MemoryTools::with_store(root,operations.board.memory().clone())))
    }
    async fn bot_for_memory(&self,chat:&Arc<Chat>)->Result<crate::boards::BotRecord,OrchestrationError>{
        let operations=self.inner.host.operations.lock().unwrap_or_else(|error|error.into_inner()).clone().ok_or_else(||OrchestrationError::new("unsupported","Bot memory is not wired on this server"))?;
        let Some((id,_,_))=chat.bot_identity()else{return Err(OrchestrationError::new("not_a_bot","Only a bot's own chat may propose to its memory"))};
        operations.board.bot(&id).ok_or_else(||OrchestrationError::new("no_bot","No such bot profile"))
    }
    pub async fn answer_memory(&self,chat:Arc<Chat>,request_id:&str,answer:&Value)->bool{
        let bot=chat.bot_identity().and_then(|(id,_,_)|self.inner.host.operations.lock().unwrap_or_else(|error|error.into_inner()).as_ref().and_then(|ops|ops.board.bot(&id)));
        let text=if request_id.ends_with("-edit"){answer.get("value").and_then(Value::as_str).unwrap_or("")}else{""};
        let secret=if text.is_empty(){false}else{awui_orchestrate::residents::contains_live_secret(text,&chat.secret_values())};
        match self.memory_tools(){Ok(memory)=>memory.answer(chat,bot,secret,request_id,answer).await,Err(_)=>false}
    }
    pub async fn bound_resident_notes(&self,bot_id:&str,name:&str)->Result<Vec<(String,String)>,OrchestrationError>{
        // The resident store is deliberately not opened with unbound arbitrary resident data.
        // It owns bot bindings; only those entries feed the separate bot-memory document.
        let path=self.inner.catalogue.parent().and_then(Path::parent).unwrap_or_else(||Path::new("")).join("orchestration/residents.json");
        let store=awui_orchestrate::residents::ResidentStore::new(Some(path)).ready();
        if let Some(resident)=store.bound_by_name(name).filter(|resident|resident.bot_id.as_deref()==Some(bot_id)){
            return Ok(resident.notes.iter().map(|note|(note.key.clone(),note.text.clone())).collect());
        }
        Err(OrchestrationError::new("no_resident",format!("No resident named “{name}” is bound to this bot")))
    }
    fn proposals(&self)->Result<&crate::proposal_tools::Proposals,OrchestrationError>{
        let operations=self.inner.host.operations.lock().unwrap_or_else(|error|error.into_inner()).clone().ok_or_else(||OrchestrationError::new("unsupported","Routines are not wired on this server"))?;
        let root=self.inner.catalogue.parent().and_then(Path::parent).unwrap_or_else(||Path::new(""));
        Ok(self.inner.proposals.get_or_init(||crate::proposal_tools::Proposals::new(root,operations.board)))
    }
    pub async fn answer_proposal(&self,chat:Arc<Chat>,request_id:&str,answer:&Value)->bool {match self.proposals(){Ok(proposals)=>proposals.answer(chat,request_id,answer).await,Err(_)=>false}}
    pub async fn restore_proposals(&self,chat:&Arc<Chat>){
        let bot=chat.bot_identity().and_then(|(id,_,_)|self.inner.host.operations.lock().unwrap_or_else(|error|error.into_inner()).as_ref().and_then(|ops|ops.board.bot(&id)));
        if let Ok(memory)=self.memory_tools(){memory.restore(chat,bot).await;}
        if let Ok(proposals)=self.proposals(){proposals.restore(chat).await;}
    }
    fn reviews(&self) -> Result<&crate::review_tools::ReviewTools,OrchestrationError> {
        let operations=self.inner.host.operations.lock().unwrap_or_else(|error|error.into_inner()).clone().ok_or_else(||OrchestrationError::new("unsupported","Reviews are not wired on this server"))?;
        let root=self.inner.catalogue.parent().and_then(Path::parent).unwrap_or_else(||Path::new(""));
        Ok(self.inner.review.get_or_init(||crate::review_tools::ReviewTools::new(root,operations.runner,operations.trees)))
    }
    pub async fn review_of(&self,chat:Arc<Chat>,prefix:&str)->Result<ToolOutput,OrchestrationError>{
        let caller=self.context(chat.clone()).await;
        let task={let engine=self.inner.engine.lock().await;let id=engine.resolve_task_id(&caller.caller,prefix)?;engine.owned_task(&caller.caller,&id)?.clone()};
        if task.isolation.is_none(){return Ok(ToolOutput{text:format!("Task {} shared this chat's working tree, so there is nothing to review.",task.id),data:json!({"taskId":task.id,"review":null,"state":task.state}),truncated:false})}
        let tools=self.reviews()?;
        let Some(record)=tools.record(task.id.as_str()).await else{return Ok(ToolOutput{text:format!("Task {} finished but its review is not recorded yet; there is nothing to review.",task.id),data:json!({"taskId":task.id,"review":null,"state":task.state}),truncated:false})};
        let reason=tools.heads(&record,&record.workspace_path).await.err().map(|error|error.code);
        if let Some(at)=record.applied_at{return Ok(ToolOutput{text:format!("Task {}'s work was reviewed and applied into the lead checkout{}.",task.id,record.review.as_ref().filter(|row|!row.note.is_empty()).map_or(String::new(),|row|format!(": {}",row.note))),data:json!({"taskId":task.id,"review":record.review,"appliedAt":at}),truncated:false})}
        if let Some(at)=record.discarded_at{return Ok(ToolOutput{text:format!("Task {}'s work was reviewed and discarded{}.",task.id,record.review.as_ref().filter(|row|!row.note.is_empty()).map_or(String::new(),|row|format!(": {}",row.note))),data:json!({"taskId":task.id,"review":record.review,"discardedAt":at}),truncated:false})}
        Ok(ToolOutput{text:format!("Task {} is finished and waiting for review{} The person applies or discards it from the chat's task panel.",task.id,reason.as_ref().map_or(String::new(),|reason|format!(", but the recorded heads no longer match ({reason}), so the apply is guarded."))),data:json!({"taskId":task.id,"review":null,"headsMatch":reason.is_none(),"reason":reason}),truncated:false})
    }
    async fn checked_record(&self,chat:Arc<Chat>,prefix:&str)->Result<IntegrationRecord,OrchestrationError>{let caller=self.context(chat.clone()).await;let id={let engine=self.inner.engine.lock().await;let id=engine.resolve_task_id(&caller.caller,prefix)?;let _=engine.owned_task(&caller.caller,&id)?;id};self.reviews()?.record(id.as_str()).await.ok_or_else(||OrchestrationError::new("no_integration",format!("No review record for task {id}")))}
    fn operation_workspace(record:&IntegrationRecord)->WorkspaceInfo {WorkspaceInfo{id:record.workspace_id.clone(),path:record.workspace_path.clone(),name:std::path::Path::new(&record.workspace_path).file_name().map_or_else(||"project".into(),|name|name.to_string_lossy().to_string()),direnv:None}}
    pub async fn review_check(&self,chat:Arc<Chat>,task:&str)->Result<Value,OrchestrationError>{let record=self.checked_record(chat,task).await?;let reason=self.reviews()?.heads(&record,&record.workspace_path).await.err().map(|error|error.code);Ok(json!({"record":record,"headsMatch":reason.is_none(),"reason":reason}))}
    pub async fn decide_review(&self,chat:Arc<Chat>,task:&str,decision:&str,note:&str,workspace:&str)->Result<Value,OrchestrationError>{let record=self.checked_record(chat,task).await?;if record.workspace_id!=workspace{return Err(OrchestrationError::new("wrong_workspace","This task's review belongs to another project"))}let(record,applied)=self.reviews()?.decide(task,decision,note,"local",&Self::operation_workspace(&record)).await?;Ok(json!({"record":record,"applied":applied,"instructions":format!("Task {task}'s reviewed files are unstaged; nothing is committed or pushed." )}))}
    pub async fn unreview(&self,chat:Arc<Chat>,task:&str)->Result<Value,OrchestrationError>{let record=self.checked_record(chat,task).await?;let record=self.reviews()?.unreview(task,&Self::operation_workspace(&record)).await?;Ok(json!({"record":record}))}
    pub async fn diff_review(&self,chat:Arc<Chat>,task:&str,file:&str)->Result<Value,OrchestrationError>{let record=self.checked_record(chat,task).await?;let(path,diff)=self.reviews()?.diff(task,file,&Self::operation_workspace(&record)).await?;Ok(json!({"path":path,"diff":diff}))}
    pub async fn cleanup_review(&self,chat:Arc<Chat>,task:&str)->Result<Value,OrchestrationError>{let record=self.checked_record(chat,task).await?;let(removed,branch,reason)=self.reviews()?.cleanup(task,&Self::operation_workspace(&record)).await?;Ok(json!({"removed":removed,"branchRemoved":branch,"reason":reason}))}
    pub async fn cancel(&self, chat: Arc<Chat>, prefix: &str) -> Result<Value, OrchestrationError> {
        let caller = self.context(chat).await.caller;
        let mut engine = self.inner.engine.lock().await;
        let id = engine.resolve_task_id(&caller, prefix)?;
        let task = engine.cancel(&caller, &id).await?;
        let effects = engine.take_effects(); drop(engine);
        self.dispatch_effects(effects).await; self.announce().await;
        Ok(serde_json::to_value(task.view()).unwrap_or(Value::Null))
    }
    pub fn status_lines(&self)->Vec<(String,Value)> {
        self.inner.statuses.lock().unwrap_or_else(|error|error.into_inner()).iter()
            .filter_map(|(session,line)|serde_json::to_value(line).ok().map(|mut value|{
                value["at"]=line.updated_at.into();
                (session.to_string(),value)
            })).collect()
    }
    pub fn owned_session(&self, session: &str) -> bool {
        let Ok(engine) = self.inner.engine.try_lock() else { return false };
        engine.ledger.tasks.iter().any(|task| task.child_session_id.as_ref().is_some_and(|owned| owned.as_str() == session))
    }
}

/// Set on AppState; it forwards the registry's open hook to the service's exact token binding.
#[derive(Clone, Default)]
pub struct ChatCredentials(pub Option<OrchestrationService>);
impl ChatCredentials {
    pub fn new(service: Option<OrchestrationService>) -> Self { Self(service) }
    pub fn as_ref(&self) -> Option<&OrchestrationService> { self.0.as_ref() }
    pub fn register_chat(&self, chat_id: &str) { if let Some(service) = &self.0 { service.register_chat(chat_id); } }
}

fn now_ms() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |duration| duration.as_millis() as i64) }

#[cfg(test)]
mod tests {
    use super::*;
    use awui_core::workspaces::WorkspaceInfo;
    use std::time::Duration;

    async fn fake_host(root: &std::path::Path) -> (Arc<Chats>, OrchestrationService, Arc<Chat>, Arc<dyn Adapter>) {
        let adapter: Arc<dyn Adapter> = Arc::new(awui_harness::fake::FakeAdapter::default());
        let chats = Arc::new(Chats::new()); chats.set_self();
        let service = OrchestrationService::open(chats.clone(), vec![adapter.clone()], root, 4977, Arc::new(|| (OrchestrationLimits::default(), Vec::new())), Arc::new(|_|{})).await.unwrap();
        let parent = chats.create(adapter.as_ref(), WorkspaceInfo { id:"project".into(),path:root.to_string_lossy().into(),name:"root".into(),direnv:None });
        (chats, service, parent, adapter)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn pending_ask_persists_between_service_instances() {
        let root = std::env::temp_dir().join(format!("awui-o3b-restart-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root); std::fs::create_dir_all(&root).unwrap();
        let (_chats, service, parent, _adapter) = fake_host(&root).await;
        let started = service.call(parent.clone(), "delegate_task".into(), json!({"brief":"inspect"})).await.unwrap();
        let id = started.data["id"].as_str().unwrap();
        let child_caller = service.ask_decision_once(parent.clone(), id).await.unwrap();
        assert!(child_caller["decision"]["state"].as_str().is_some());
        let (chats, adapter, _, root2) = (Arc::new(Chats::new()), awui_harness::fake::FakeAdapter::default(), (), root);
        let continued = OrchestrationService::open(chats, vec![Arc::new(adapter)], &root2, 4977, Arc::new(||(OrchestrationLimits::default(),Vec::new())),Arc::new(|_|{})).await.unwrap();
        let decisions = continued.all_decisions().await;
        assert_eq!(decisions.len(), 1);
        assert_eq!(decisions[0].state, awui_orchestrate::decisions::DecisionState::Pending);
        let _ = std::fs::remove_dir_all(root2);
    }

    #[tokio::test(flavor="multi_thread",worker_threads=2)]
    async fn three_skill_prompts_and_named_filter_read_the_files() {
        let root=std::env::temp_dir().join(format!("awui-o3b-prompts-{}",std::process::id()));
        let _=std::fs::remove_dir_all(&root);std::fs::create_dir_all(&root).unwrap();
        let adapter:Arc<dyn Adapter>=Arc::new(awui_harness::fake::FakeAdapter::default());
        let service=OrchestrationService::open(Arc::new(Chats::new()),vec![adapter],&root,1,Arc::new(||(OrchestrationLimits::default(),Vec::new())),Arc::new(|_|{})).await.unwrap();
        let all=service.prompts(None).await.unwrap();
        assert_eq!(all.len(),3);assert!(all.iter().any(|prompt|prompt.name=="advisor"&&prompt.text.contains("one delegated review")));
        assert_eq!(service.prompts(Some("advisor")).await.unwrap().len(),1);assert!(service.prompts(Some("missing")).await.is_err());
        let _=std::fs::remove_dir_all(root);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn fake_child_settles_once_and_the_parent_receives_its_report() {
        let root = std::env::temp_dir().join(format!("awui-o3b-host-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root); std::fs::create_dir_all(&root).unwrap();
        let adapter: Arc<dyn Adapter> = Arc::new(awui_harness::fake::FakeAdapter::default());
        let chats = Arc::new(Chats::new()); chats.set_self();
        let service = OrchestrationService::open(chats.clone(), vec![adapter.clone()], &root, 4977, Arc::new(|| (OrchestrationLimits::default(), Vec::new())), Arc::new(|_|{})).await.unwrap();
        let parent = chats.create(adapter.as_ref(), WorkspaceInfo { id:"project".into(),path:root.to_string_lossy().into(),name:"root".into(),direnv:None });
        service.call(parent.clone(), "delegate_task".into(), json!({"brief":"child"})).await.unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        loop {
            let tasks = service.tasks_json(&parent).await;
            if tasks.first().is_some_and(|task| task["state"] == "done" || task["state"] == "result_available" && task["result"].is_object()) { break; }
            assert!(std::time::Instant::now() < deadline, "child did not settle: {tasks:?}");
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let wakes = parent.items().iter().filter(|item| item["kind"] == "user" && item["text"].as_str().unwrap_or("").contains("Echo: child")).count();
        assert_eq!(wakes, 1, "one child report became one ordinary parent prompt: {:?}", parent.items());
        let saved = std::fs::read_to_string(root.join("orchestration/tasks.json")).unwrap();
        assert!(saved.contains("Echo: child"));
        let _ = std::fs::remove_dir_all(root);
    }
}
