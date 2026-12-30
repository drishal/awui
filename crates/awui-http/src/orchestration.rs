//! The live ChatHost and one durable orchestrator for this server process.
//!
//! Every delegated child is an ordinary chat with harness-enforced access, hidden from user
//! listings by its internal owner. A wake enters the parent's normal prompt/queue path; the
//! ledger marks it delivered only after that path accepts it. Catalogues and tokens remain in
//! the state folder and process memory respectively, never in a snapshot or log.

use std::{collections::{HashMap, HashSet}, path::{Path, PathBuf}, pin::Pin, sync::{Arc, Mutex, OnceLock, Weak, atomic::{AtomicBool, Ordering}}, time::Duration};
use awui_core::workspaces::WorkspaceInfo;
use awui_harness::{chats::{Chat, Chats, Status, Subscription, WorkClaim}, types::Adapter};
use awui_orchestrate::{
    lifecycle::{CallContext, ChatHost, ChildHandle, ChildLaunch, ChildSettled, DelegateRequest, Effect, HostFuture, HostRouter, OrchestrationError, Orchestrator},
    limits::OrchestrationLimits,
    results::ChildItem,
    review::IntegrationRecord,
    roles::DelegationRole,
    scope::{self, InteractionKind, InteractionRequest as ScopeRequest, ScopeGuard},
    tools::{self, DispatchContext, OrchCallerKind, ToolCall, ToolOutput, ToolServices},
    types::{ChatId, HarnessId, SessionId, StoredTask, TaskId, TaskOutcome, TaskState, format_elapsed},
};
use awui_core::orchestration_store::TaskStore;
use awui_link::protocol::{ChatSnapshot,SessionAttachResponse,TaskOpenResponse,TaskDecisionResponse};
use serde_json::{Value, json};
use tokio::{sync::{Mutex as AsyncMutex, MutexGuard, Notify, broadcast, oneshot, watch}, time::Instant};

mod children;
mod targets;
mod delivery;
use children::{locked, supports};

pub const ORCH_TOKEN_HEADER: &str = "x-awui-orch-token";
const TOKEN_TTL_MS: i64 = 12 * 60 * 60 * 1000;
const RESERVE_TTL_MS: i64 = 60_000;

type Engine = Orchestrator<HostRouter<ServerChatHost>, TaskStore>;
type Settings = Arc<dyn Fn() -> (OrchestrationLimits, Vec<DelegationRole>) + Send + Sync>;

#[derive(Clone)]
struct Credential { chat: Option<String>, expires_at: i64 }

/// The chats of this process, as the engine opens, prompts and reads them. Following them is the service's (`children`).
#[derive(Clone)]
pub struct ServerChatHost {
    chats: Arc<Chats>,
    adapters: Vec<Arc<dyn Adapter>>,
    operations: Arc<Mutex<Option<crate::operations::Operations>>>,
    pub service: std::sync::Arc<std::sync::OnceLock<OrchestrationService>>,
}

impl ServerChatHost {
    pub fn new(chats: Arc<Chats>, adapters: Vec<Arc<dyn Adapter>>) -> Self {
        Self { chats, adapters, operations: Arc::new(Mutex::new(None)), service:Default::default() }
    }
    fn adapter(&self, id: &str) -> Result<Arc<dyn Adapter>, OrchestrationError> {
        self.adapters.iter().find(|adapter| adapter.id() == id).cloned().ok_or_else(|| OrchestrationError::new("unknown_harness", format!("No live harness {id}")))
    }
    fn get(&self, id: &ChatId) -> Result<Arc<Chat>, OrchestrationError> {
        self.chats.get(id.as_str()).ok_or_else(|| OrchestrationError::new("chat_not_found", "The child's chat is not live in this server"))
    }
}

// Only carry unrestricted access across harnesses if the parent already runs unrestricted.
fn child_mode(launch: &ChildLaunch, parent: Option<&Chat>) -> Result<Option<String>, OrchestrationError> {
    let config = parent.map(Chat::config_json).unwrap_or_default();
    delegation_mode(launch, config["permissionMode"].as_str())
}

fn delegation_mode(launch: &ChildLaunch, current: Option<&str>) -> Result<Option<String>, OrchestrationError> {
    if launch.read_only || launch.link_origin.is_some() { return Ok(None); }
    let unrestricted = matches!(current, Some("full-access" | "bypassPermissions" | "bypass" | "yolo"));
    let full = unrestricted && launch.write_scope.is_none() && !launch.parent_chat_id.link_origin;
    if let Some(mode) = &launch.permission_mode {
        if !full && matches!(mode.as_str(), "full-access" | "bypassPermissions" | "bypass" | "yolo") {
            return Err(OrchestrationError::new("mode_escalation_denied", "Unrestricted access requires an unrestricted parent and an unscoped local task"));
        }
        return Ok(Some(mode.clone()));
    }

    Ok(match launch.harness_id.as_str() {
        "omp" | "grok" if full => Some("yolo".into()),
        "codex" => Some(if full { "full-access" } else { "auto" }.into()),
        "claude" => Some(if full { "bypassPermissions" } else { "dontAsk" }.into()),
        _ => None,
    })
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
            let mode = child_mode(&launch, self.chats.get(launch.parent_chat_id.chat_id.as_str()).as_deref())?;
            let mut workspace = self.chats.get(launch.parent_chat_id.chat_id.as_str()).filter(|parent| parent.workspace.path == launch.workspace_path).map(|parent| parent.workspace.clone()).unwrap_or_else(|| WorkspaceInfo {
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
            let child = if let Some(service)=self.service.get().cloned() {
                // Bind the exact token before the first child prompt can ask a decision.
                let (token,url)=service.mint();
                let mut options=adapter.open_options(Path::new(&workspace.path));
                options.read_only=launch.read_only;
                options.permission_mode = mode;
                options.tool_env=Some(vec![("AWUI_ORCH_TOKEN".into(),token),("AWUI_ORCH_URL".into(),url),("AWUI_ORCH_TOOLS_FILE".into(),service.catalogue_file().to_string_lossy().into_owned())]);
                let child=self.chats.create_with_options(adapter.as_ref(),workspace.clone(),None,Vec::new(),Some(options));
                service.register_chat(&child.chat_id);
                child
            } else if launch.link_origin.is_some() { unreachable!("linked spawns always have their owning service") } else {
                self.chats.create_bare(adapter.as_ref(),workspace.clone(),launch.read_only)
            };
            child.hide();
            if let Some(id) = &launch.bot && let Some(bot) = locked(&self.operations).as_ref().and_then(|ops|ops.board.bot(id))
                && bot.harness_id == child.harness_id {
                child.attach_bot(&bot.id,&bot.name,&bot.harness_id);
            }
            if launch.link_origin.is_some() {
                child.set_lineage(json!({"kind":"delegate","linkOrigin":launch.link_origin.clone(),"remainingDepth":launch.remaining_depth,"parentTitle":launch.parent_chat_id.title}));
            } else {
                child.set_lineage(json!({"kind":"delegate", "parentChatId":launch.parent_chat_id.chat_id.to_string(), "parentTitle":launch.parent_chat_id.title.clone(), "depth":launch.parent_chat_id.depth + 1}));
            }
            for (key, selected) in [("model", launch.model.clone()), ("thinkingLevel", launch.thinking_level.clone())] {
                if let Some(selected) = selected
                    && let Err((_, code)) = child.set_config(&json!({key:selected})) {
                    child.dispose("The chosen model or thinking level was refused");
                    self.chats.remove(&child.chat_id);
                    return Err(OrchestrationError::new("config_rejected", format!("The child harness refused the {key}: {code}")));
                }
            }
            // A linked caller names its task by the child's session, which most harnesses only say once they are up.
            if launch.link_origin.is_some() && child.session_ready(std::time::Duration::from_secs(15)).await.is_none() {
                child.dispose("The harness started no session");
                self.chats.remove(&child.chat_id);
                return Err(OrchestrationError::new("task_open_failed", format!("{} could not start a session on this computer", adapter.display_name())));
            }
            let session_id = child.session_id().map(SessionId::parse).transpose().map_err(|error| OrchestrationError::new("invalid_session", error.to_string()))?;
            let chat_id = ChatId::parse(&child.chat_id).map_err(|error| OrchestrationError::new("invalid_chat", error.to_string()))?;
            Ok(ChildHandle { chat_id, isolated, session_id, initial_send: true, computer_id: None, computer_name: None, remote_task_id: None, harness_id: None })
        })
    }

    fn send(&self, child: &ChatId, prompt: &str) -> HostFuture<'_, ()> {
        let prompt = prompt.to_string(); let chat = self.get(child);
        Box::pin(async move {
            let chat = chat?;
            if !chat.status().is_busy() { chat.send(&prompt); return Ok(()); }
            // Mid-run, only the way this harness takes a message: a plain prompt would start a second run on top.
            let Some(mode) = supports(&chat, "supportsSteer").then_some("steer").or(supports(&chat, "supportsFollowUp").then_some("followUp")) else {
                return Err(OrchestrationError::new("cannot_send", format!("{} cannot take a message mid-run", self.adapter(&chat.harness_id).map_or_else(|_| chat.harness_id.clone(), |adapter| adapter.display_name().to_string()))));
            };
            chat.send_mode(&prompt, mode).await.map_err(|_| OrchestrationError::new("cannot_send", format!("it is {} right now", chat.status().as_str())))
        })
    }
    fn interrupt(&self, child: &ChatId) -> HostFuture<'_, ()> {
        let chat = self.get(child);
        // The report a cancelled task hands back is read once its run is over; the engine is held meanwhile, so a child
        // that will not stop is not waited for long.
        Box::pin(async move { let _ = tokio::time::timeout(std::time::Duration::from_secs(3), chat?.abort_and_wait()).await; Ok(()) })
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
    fn usage(&self, child: &ChatId) -> Option<Value> { self.get(child).ok().map(|chat| chat.snapshot()["usage"].clone()).filter(|usage| !usage.is_null()) }
    fn session_of(&self, child: &ChatId) -> Option<SessionId> { SessionId::parse(self.get(child).ok()?.session_id()?).ok() }
    /// The engine never settles a child of this host by itself: `children` knows when a run is really over.
    fn subscribe_settled(&self, _child: &ChatId) -> HostFuture<'_, watch::Receiver<Option<ChildSettled>>> {
        Box::pin(async { Err(OrchestrationError::new("unsupported", "The service follows its own children")) })
    }
}

/// Locks are taken in this order: decisions, plans, engine. The plain mutexes are never held across an await.
struct Inner {
    engine: AsyncMutex<Engine>,
    /// The watcher of each live task whose chat runs here.
    watched: Mutex<HashMap<TaskId, children::Watch>>,
    /// Decisions a person answered and the worker has not read, by task: it may have ended its turn meanwhile.
    unread: Mutex<HashMap<TaskId, Vec<String>>>,
    /// Told when a decision is answered, for the worker parked on it.
    answered: Notify,
    /// Whether a round of reports is already on its way.
    flushing: AtomicBool,
    /// When each chat called a tool within the last minute.
    calls: Mutex<HashMap<String, Vec<i64>>>,
    // Admission is one writer through dedup, the live-root cap, and adoption.
    linked_open: AsyncMutex<()>,
    credentials: Mutex<HashMap<String, Credential>>,
    decisions: AsyncMutex<awui_orchestrate::decisions::DecisionStore>,
    host: ServerChatHost,
    router: HostRouter<ServerChatHost>,
    computers: std::sync::OnceLock<std::sync::Arc<crate::computers::Computers>>,
    profiles: Arc<Mutex<Vec<awui_orchestrate::tools::ComputerProfile>>>,
    app: OnceLock<Box<dyn Fn() -> Option<crate::app::AppState> + Send + Sync>>,
    settings: Settings,
    plans: AsyncMutex<awui_orchestrate::plan_store::PlanStore>,
    proposals: OnceLock<crate::proposal_tools::Proposals>,
    roles: crate::role_proposals::RoleProposals,
    recipes: Arc<crate::shelf::Shelf<awui_orchestrate::recipes::Recipe>>,
    lineups: crate::shelf::Shelf<crate::shelf::Lineup>,
    memory: OnceLock<crate::memory_tools::MemoryTools>,
    pr: OnceLock<crate::pr_tools::PrOperationTools>,
    review: OnceLock<crate::review_tools::ReviewTools>,
    base_url: String,
    catalogue: PathBuf,
    statuses: Arc<Mutex<std::collections::BTreeMap<awui_orchestrate::types::SessionId, awui_orchestrate::tools::AgentStatusLine>>>,
    /// Told after a status line changes, so a cached session listing drops its copy.
    status_hook: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    handoff_grants: Mutex<Option<Arc<crate::handoff_grants::HandoffGrants>>>,
    book_hook: Mutex<Option<crate::app::BookHook>>,
    web: Mutex<Option<Arc<crate::web_tools::WebTools>>>,
    log: Arc<dyn Fn(&str) + Send + Sync>,
}

/// The only task writer in the HTTP process. Clones share its engine's exclusive write lock.
#[derive(Clone)]
pub struct OrchestrationService { inner: Arc<Inner> }

/// Whether the text holds a secret awui knows by value: one typed into the chat, or a credential in the server's environment.
pub(crate) fn holds_known_secret(text: &str, chat_values: &[String]) -> bool {
    chat_values.iter().any(|value| value.len() >= 8 && text.contains(value.as_str()))
        || std::env::vars_os().filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?))).any(|(name, value)| {
            let upper = name.to_ascii_uppercase();
            value.len() >= 8
                && (["KEY", "TOKEN", "SECRET", "PASSWORD"].iter().any(|word| upper.contains(word)) || (upper.contains("PAT") && !upper.contains("PATH")))
                && text.contains(&value)
        })
}

impl OrchestrationService {
    pub async fn open(chats: Arc<Chats>, adapters: Vec<Arc<dyn Adapter>>, state_dir: &Path, port: u16, settings: Settings, log: Arc<dyn Fn(&str) + Send + Sync>) -> Result<Self, OrchestrationError> {
        let host = ServerChatHost::new(chats, adapters);
        let router = HostRouter::new(host.clone());
        let engine = Engine::open(router.clone(), TaskStore::new(Some(state_dir))).await?;
        let base_url = std::env::var("AWUI_BASE_URL").unwrap_or_else(|_| format!("http://127.0.0.1:{port}"));
        let inner = Arc::new(Inner {
            engine: AsyncMutex::new(engine),
            watched: Default::default(), unread: Default::default(), answered: Notify::new(), flushing: AtomicBool::new(false), calls: Default::default(),
            linked_open: AsyncMutex::new(()),
            decisions: AsyncMutex::new(awui_orchestrate::decisions::DecisionStore::new(Some(state_dir.join("orchestration").join("decisions.json"))).ready(now_ms())),
            plans:AsyncMutex::new(awui_orchestrate::plan_store::PlanStore::open(Some(state_dir.join("orchestration").join("plans.json")),now_ms())),
            credentials: Mutex::new(HashMap::new()),
            review: OnceLock::new(),
            pr: OnceLock::new(),
            proposals: OnceLock::new(),
            roles: crate::role_proposals::RoleProposals::open(state_dir.join("orchestration").join("role-proposals.json")),
            recipes: Arc::new(crate::shelf::Shelf::open(state_dir.join("orchestration").join("recipes.json"))),
            lineups: crate::shelf::Shelf::open(state_dir.join("orchestration").join("lineups.json")),
            memory:OnceLock::new(),
            host, router, app: OnceLock::new(), computers:Default::default(), profiles:Default::default(), settings, base_url, catalogue: state_dir.join("orchestration").join("tools.json"), statuses:Arc::new(Mutex::new(std::collections::BTreeMap::new())), status_hook:Mutex::new(None), handoff_grants:Mutex::new(None), book_hook:Mutex::new(None), web:Mutex::new(None), log,
        });
        let service = Self { inner };
        let _=service.inner.host.service.set(service.clone());
        {
            let mut engine = service.inner.engine.lock().await;
            engine.limits = service.settings().0;
            if let Err(error) = engine.recover().await { (service.inner.log)(&format!("orchestration recovery: {error}")); }
            service.release(engine).await;
        }
        Ok(service)
    }

    async fn forward_remote_decision(&self,chat:Arc<Chat>,arguments:Value)->Result<ToolOutput,OrchestrationError>{
        let lineage=chat.lineage().unwrap_or_else(||json!({}));
        let root=lineage.get("linkOrigin").and_then(Value::as_str).unwrap_or_default();
        let root_task=self.raw_task(root).await?;
        let computer=root_task.computer.as_ref().ok_or_else(||OrchestrationError::new("not_remote_task","A local task must use its own decision store"))?;
        let remote_task=computer.remote_task.as_ref().ok_or_else(||OrchestrationError::new("not_remote_task","The leader task has no target id"))?;
        let request=awui_link::protocol::TaskDecisionRequest{remote_task_id:remote_task.clone(),decision:awui_link::protocol::Decision{
            decision_id:arguments.get("decisionId").and_then(Value::as_str).unwrap_or("").to_string(),
            question:arguments.get("question").and_then(Value::as_str).unwrap_or("").to_string(),
            message:arguments.get("message").and_then(Value::as_str).map(str::to_string),
            kind:match arguments.get("kind").and_then(Value::as_str){Some("select")=>awui_link::protocol::DecisionKind::Select,_=>awui_link::protocol::DecisionKind::Confirm},
            options:arguments.get("options").and_then(Value::as_array).map(|options|options.iter().filter_map(|option|option.as_str().map(str::to_string)).collect()).unwrap_or_default(),
        }};
        let answer:awui_link::protocol::TaskDecisionResponse=self.call_remote(&computer.id,awui_link::protocol::LinkMethod::TaskDecision,&request).await?;
        let pending=answer.outcome.is_none();
        if pending && let Some(parent)=self.local_chats().get(chat.chat_id.as_str()){
            parent.publish_orchestration_event(awui_harness::types::HarnessEvent::Request(awui_harness::types::InteractionRequest{id:format!("link-{}",request.decision.decision_id),kind:"confirm".into(),title:request.decision.question.clone(),message:request.decision.message.clone(),options:None,option_details:None,secret:None,created_at:now_ms()}));
        }
        let text=if pending {format!("Decision \"{}\" is waiting for the person (decisionId \"{}\").",request.decision.question,request.decision.decision_id)} else {"The person answered the decision.".into()};
        Ok(ToolOutput{text,data:json!({"decision":answer,"state":if pending{"pending"}else{"answered"}}),truncated:false})
    }
    pub fn configure_handoff_grants(&self, grants: Arc<crate::handoff_grants::HandoffGrants>) { *self.inner.handoff_grants.lock().unwrap_or_else(|error| error.into_inner()) = Some(grants); }
    /// The memory book service, read at each use so config.yml's `memory.enabled` applies at once.
    pub fn configure_memory(&self, hook: crate::app::BookHook) { *self.inner.book_hook.lock().unwrap_or_else(|error| error.into_inner()) = Some(hook); }
    /// The pi-web-access proxy behind web_search, fetch_content and get_search_content; shared with the app (same instance).
    pub fn configure_web(&self, web: Arc<crate::web_tools::WebTools>) { *self.inner.web.lock().unwrap_or_else(|error| error.into_inner()) = Some(web); }
    pub fn web_tools(&self) -> Option<Arc<crate::web_tools::WebTools>> { self.inner.web.lock().ok().and_then(|held| held.clone()) }
    /// The three proxied web tools (web_tools.rs), for the calling chat's harness. The proxy adds its own result bound.
    async fn web_call(&self, chat: Arc<Chat>, name: &str, arguments: Value) -> Result<ToolOutput, OrchestrationError> {
        let Some(web) = self.web_tools() else { return Err(OrchestrationError::new("unsupported", "Web tools are off (config.yml's memory.web.enabled)")); };
        // A query or an address leaves this machine: a key awui knows must not go with it. Spaces separate values, as JSON's escapes did not.
        let joined = crate::web_tools::values_text(&arguments);
        if holds_known_secret(&joined, &chat.secret_values()) {
            return Err(OrchestrationError::new("secret_refused", "The request holds a secret awui knows, so it was not sent to the web"));
        }
        let harness = chat.harness_id.clone();
        let chat_id = chat.chat_id.clone();
        let tool = name.to_string();
        let text = web.call(&chat_id, &harness, &tool, arguments).await.map_err(|error| OrchestrationError::new(error.code, error.message))?;
        Ok(ToolOutput { text, data: json!({ "tool": name }), truncated: false })
    }
    pub fn memory(&self) -> Option<awui_core::book::service::BookService> { self.inner.book_hook.lock().ok().and_then(|held| held.clone()).map(|hook| hook()) }
    pub fn memory_enabled(&self) -> bool { self.memory().is_some_and(|book| book.enabled()) }
    /// `memory`: the shared book (book/tool.rs), for the project this chat is in. The book checks a
    /// secret's shape; its value only we know.
    async fn memory_call(&self, chat: Arc<Chat>, arguments: Value) -> Result<ToolOutput, OrchestrationError> {
        let Some(book) = self.memory() else { return Err(OrchestrationError::new("unsupported", "Memory is off (config.yml's memory.enabled)")); };
        if !book.enabled() { return Err(OrchestrationError::new("unsupported", "Memory is off (config.yml's memory.enabled)")); }
        let args = awui_core::book::tool::parse(arguments)?;
        if awui_core::book::tool::memory_writes(&args.action) {
            if self.caller_kind(&chat) == OrchCallerKind::ReadOnlyPermission {
                return Err(OrchestrationError::new("caller_read_only", format!("memory {} changes the book, which a read-only caller cannot", args.action)));
            }
            let known = awui_orchestrate::residents::contains_live_secret(&awui_core::book::tool::joined_values(&args), &chat.secret_values());
            if known { return Err(OrchestrationError::new("secret_refused", crate::boards::memory::SECRET_REFUSAL)); }
        }
        let cwd = chat.workspace.path.clone();
        let native = self.native_id_of(&chat);
        let action = args.action.clone();
        let answer = tokio::task::spawn_blocking(move || book.tool(&args, &awui_core::book::service::MemoryCaller { cwd: &cwd, native_id: native.as_deref() }))
            .await
            .map_err(|_| OrchestrationError::new("memory_failed", "The memory book task failed"))?;
        Ok(ToolOutput { text: answer, data: json!({ "action": action }), truncated: false })
    }
    fn native_id_of(&self, chat: &Chat) -> Option<String> {
        let prefix = format!("{}:", chat.harness_id);
        chat.session_id().map(|session| session.strip_prefix(&prefix).unwrap_or(&session).to_string())
    }
    /// handoff_read: the source conversation of a handed-off chat, one turn or a page at a time.
    async fn handoff_read(&self, chat: Arc<Chat>, arguments: Value) -> Result<ToolOutput, OrchestrationError> {
        let grants = self.inner.handoff_grants.lock().ok().and_then(|held| held.clone());
        let Some(grants) = grants else { return Err(OrchestrationError::new("unknown_tool", "handoff_read is not wired on this server yet")); };
        let args = tools::handoff_read_args(arguments)?;
        let prefix = format!("{}:", chat.harness_id);
        let native = chat.session_id().map(|session| session.strip_prefix(&prefix).unwrap_or(&session).to_string());
        let grant = grants.for_chat(&chat.chat_id, &chat.harness_id, native.as_deref()).ok_or_else(|| OrchestrationError::new("not_handed_off", "This chat was not handed off from another one"))?;
        if let (Some(computer), Some(continuation_id)) = (grant.source_computer.as_deref(), grant.continuation_id.as_deref()) {
            return self.handoff_read_remote(computer, continuation_id, &args).await;
        }
        let items = if let Some(live) = self.local_chats().live_for(&grant.source_harness, &grant.source_native_id) {
            live.whole_items()
        } else {
            let Some(adapter) = self.local_adapters().iter().find(|adapter| adapter.id() == grant.source_harness).cloned() else {
                return Err(OrchestrationError::new("source_gone", "The conversation this chat came from can no longer be read"));
            };
            let cwd = std::path::PathBuf::from(&grant.cwd);
            let source_native = grant.source_native_id.clone();
            let read = tokio::task::spawn_blocking(move || crate::handoff_source::stored_conversation(adapter.as_ref(), &cwd, &source_native)).await.ok();
            let Some(items) = read.filter(|items| !items.is_empty()) else { return Err(OrchestrationError::new("source_gone", "The conversation this chat came from can no longer be read")); };
            items
        };
        let answer = crate::handoff_source::answer(&items, &grant.from, args.turn, args.before, args.limit).map_err(|crate::handoff_source::AnswerError::NoSuchTurn(turn)| {
            OrchestrationError::new("no_such_turn", format!("The conversation has no turn {turn}"))
        })?;
        Ok(ToolOutput { text: answer.text, data: json!({ "items": answer.items, "truncated": answer.truncated }), truncated: answer.truncated })
    }
    /// handoff_read for a chat continued on another computer: the full turns come from its source over the link.
    async fn handoff_read_remote(&self, computer: &str, continuation_id: &str, args: &tools::HandoffReadArgs) -> Result<ToolOutput, OrchestrationError> {
        let Some(computers) = self.inner.computers.get() else {
            return Err(OrchestrationError::new("source_gone", "The source computer cannot serve this: linked computers are not enabled here"));
        };
        if !computers.manager.is_online(computer) {
            return Err(OrchestrationError::new("source_gone", "The source computer cannot serve this: it is offline"));
        }
        let info = computers.call::<_, awui_link::protocol::LinkInfo>(computer, awui_link::protocol::LinkMethod::LinkInfo, &awui_link::protocol::EmptyRequest {}).await.map_err(|error| OrchestrationError::new("source_gone", format!("The source computer cannot serve this: {}", error.message())))?;
        if !info.features.iter().any(|feature| feature == awui_link::protocol::SOURCE_FEATURE) {
            return Err(OrchestrationError::new("source_gone", "The source computer cannot serve this: its version does not answer handoff.source"));
        }
        let request = awui_link::protocol::HandoffSourceRequest {
            continuation_id: continuation_id.to_string(),
            turn: args.turn.map(|turn| turn as u64),
            page: args.before.map(|page| page as u64),
            limit: args.limit.map(|limit| limit as u64),
        };
        let answer = computers.call::<_, awui_link::protocol::HandoffSourceResponse>(computer, awui_link::protocol::LinkMethod::HandoffSource, &request).await.map_err(|error| {
            let message = error.message();
            let (code, detail) = message.split_once(": ").unwrap_or(("source_gone", message));
            match code {
                "not_found" if detail.contains("no turn") => OrchestrationError::new("no_such_turn", detail),
                _ => OrchestrationError::new("source_gone", format!("The conversation this chat came from can no longer be read: {detail}")),
            }
        })?;
        Ok(ToolOutput { text: answer.text, data: json!({ "items": answer.items, "truncated": answer.truncated }), truncated: answer.truncated })
    }
    pub fn configure_operations(&self,operations:crate::operations::Operations){*self.inner.host.operations.lock().unwrap_or_else(|error|error.into_inner())=Some(operations);}
    /// The limits, and the roles delegation offers: every agent (`agents.rs`), then config.yml's roles not yet folded in.
    pub fn settings(&self) -> (OrchestrationLimits, Vec<DelegationRole>) { self.settings_for(None) }
    /// The same, offered to a chat working in `folder`: an agent scoped to other projects is left out.
    pub fn settings_in(&self, folder: &str) -> (OrchestrationLimits, Vec<DelegationRole>) {
        let real = std::fs::canonicalize(folder).unwrap_or_else(|_| PathBuf::from(folder));
        self.settings_for(Some(&awui_core::workspaces::workspace_id(&real)))
    }
    fn settings_for(&self, workspace_id: Option<&str>) -> (OrchestrationLimits, Vec<DelegationRole>) {
        let (limits, legacy) = (self.inner.settings)();
        let Some(state) = self.inner.app.get().and_then(|get| get()) else { return (limits, legacy) };
        let boards = state.boards();
        let adapters = self.local_adapters();
        let bots: Vec<_> = boards.bots().into_iter().filter(|bot| workspace_id.is_none_or(|id| crate::agents::offered_in(bot, id))).collect();
        let roles = crate::agents::roles(&bots, legacy, &boards.imported_agents(), &limits, |id| adapters.iter().any(|adapter| adapter.id() == id && adapter.capabilities().read_only_harness));
        (limits, roles)
    }
    /// The roles this chat may delegate to: the ones offered in its project, then the ones made for this chat alone.
    fn settings_of(&self, caller: &CallContext) -> (OrchestrationLimits, Vec<DelegationRole>) {
        let (limits, mut roles) = self.settings_in(&caller.workspace_path);
        for role in self.inner.roles.of_chat(caller.chat_id.as_str(), caller.session_id.as_ref().map(SessionId::as_str)) { if !roles.iter().any(|saved| saved.id == role.id) { roles.push(role); } }
        (limits, roles)
    }
    pub fn recipes(&self) -> &crate::shelf::Shelf<awui_orchestrate::recipes::Recipe> { &self.inner.recipes }
    pub fn lineups(&self) -> &crate::shelf::Shelf<crate::shelf::Lineup> { &self.inner.lineups }
    pub fn base_url(&self) -> &str { &self.inner.base_url }
    pub fn enabled(&self) -> bool { self.settings().0.enabled }
    pub fn catalogue_file(&self) -> &Path { &self.inner.catalogue }
    pub fn write_catalogue(&self) -> Result<(), String> {
        let mut document = tools::native_catalogue();
        if !self.memory_enabled() { document.tools.retain(|tool| tool.name != "memory"); }
        // The catalogue file is one reserved token's tool list: web tools show only while memory.web is on and the package is installed.
        let web_listed = self.web_tools().is_some_and(|web| web.enabled() && web.find().is_some() && !web.is_disposed());
        if !web_listed { document.tools.retain(|tool| !matches!(tool.name.as_str(), "web_search" | "fetch_content" | "get_search_content")); }
        let content = serde_json::to_vec(&document).map_err(|error| error.to_string())?;
        let directory = self.inner.catalogue.parent().ok_or_else(|| "catalogue has no folder".to_string())?;
        std::fs::create_dir_all(directory).map_err(|error| error.to_string())?;
        // Its own name per write: two chats opening at once would otherwise share one file, and the first rename takes it from the second.
        let tmp = self.inner.catalogue.with_extension(format!("json.{}.{:x}.tmp", std::process::id(), rand::random::<u64>()));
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
        self.inner.host.chats.get(chat_id).filter(|chat| !chat.is_hidden()||chat.lineage().is_some())
    }
    /// Drop every credential that names this chat (a parked or closed chat's old token stops working;
    /// a wake rebinds its reserved token through `register_chat`).
    pub fn revoke_chat(&self, chat_id: &str) {
        let mut credentials = self.inner.credentials.lock().unwrap_or_else(|error| error.into_inner());
        credentials.retain(|_, credential| credential.chat.as_deref() != Some(chat_id));
    }
    pub fn register_chat(&self, chat_id: &str) {
        let Some(chat) = self.inner.host.chats.get(chat_id)else{return};
        let Some(token) = chat.orchestration_token() else{return};
        if !self.reserved(&token) || chat.side_id().is_some() { return; }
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
        let memory_on = || self.memory_enabled();
        self.caller(token).map_or_else(|| tools::tools_for_caller(OrchCallerKind::Normal, memory_on(), false), |chat| {
            let link_origin=chat.lineage().unwrap_or_else(||json!({})).get("linkOrigin").and_then(Value::as_str).is_some();
            let linked=self.inner.profiles.lock().unwrap_or_else(|error|error.into_inner()).iter().map(|profile|format!("{} ({}; harnesses {}; roles {})",profile.name,if profile.online{"online"}else{"offline"},profile.harnesses.join("/"),profile.roles.join("·"))).collect::<Vec<_>>().join(", ");
            let web_on = self.web_tools().is_some_and(|web| web.listed(&chat.harness_id));
            tools::tools_for_caller(self.caller_kind(&chat), memory_on(), web_on).into_iter().map(|mut tool|{
                if tool.name=="delegate_task"
                    && let Some(properties)=tool.parameters.get_mut("properties").and_then(Value::as_object_mut){
                    if link_origin {properties.remove("computer");properties.remove("folder");tool.description.push_str(" Only this computer's local delegation is available to a link-origin child.");}
                    else {properties.insert("computer".into(),json!({"type":"string","description":"A linked computer's name, nickname or fingerprint prefix (at least 6 characters). Its own harnesses, models and roles apply there. Omit to run here."}));properties.insert("folder".into(),json!({"type":"string","description":"A path on that linked computer; it must be inside its granted folders."}));tool.description.push_str(&format!(" computer: run this task on a linked computer instead of here. Its own harnesses, models and roles apply there. Linked now: {linked}. Omit to run here."))}
                }
                tool
            }).collect()
        })
    }

    pub async fn prompts(&self, only: Option<&str>) -> Result<Vec<awui_orchestrate::tools::McpPrompt>, OrchestrationError> {
        let prompts=awui_orchestrate::skills::all()?.into_iter().filter(|skill|only.is_none_or(|name|name==skill.name)).map(|skill|awui_orchestrate::tools::McpPrompt{name:skill.name,description:skill.description,text:skill.text}).collect::<Vec<_>>();
        if prompts.is_empty(){return Err(OrchestrationError::new("invalid_request",format!("No skill named {}; they are council, advisor, handoff",only.unwrap_or(""))))}Ok(prompts)
    }

    /// The engine's caller identifies a chat and native session, with a graph depth from the
    /// durable parent task rather than a model-supplied depth or session path.
    async fn computer_profiles(&self)->Vec<awui_orchestrate::tools::ComputerProfile>{
        let Some(service)=self.inner.computers.get() else{return Vec::new()};
        let mut profiles=Vec::new();
        for record in service.records().into_iter().filter(|record|!record.revoked&&!record.paused&&record.outbound().is_some_and(|grant|grant.allows(awui_link::protocol::Capability::TaskRun))).take(32) {
            let online=service.manager.is_online(&record.fingerprint);
            let info=match self.call_remote::<_,awui_link::protocol::LinkInfo>(&record.fingerprint,awui_link::protocol::LinkMethod::LinkInfo,&awui_link::protocol::EmptyRequest{}).await {
                Ok(info)=>info,
                Err(_)=>awui_link::protocol::LinkInfo::new(Vec::new(),String::new()),
            };
            profiles.push(awui_orchestrate::tools::ComputerProfile{id:record.id,name:record.name,online,last_seen:record.last_seen.map(|at|at*1000),running:info.running,harnesses:info.harnesses.into_iter().map(|row|row.id).collect(),roles:info.roles.into_iter().map(|row|row.id).collect(),folders:info.folders.into_iter().map(|folder|folder.path).collect()});
        }
        profiles
    }
    async fn call_remote<P:serde::Serialize,R:serde::de::DeserializeOwned>(&self,id:&str,method:awui_link::protocol::LinkMethod,params:&P)->Result<R,OrchestrationError>{
        let Some(computers)=self.inner.computers.get() else{return Err(OrchestrationError::new("unknown_computer","Linked computers are not enabled"))};
        if !computers.manager.is_online(id){return Err(OrchestrationError::new("computer_offline","Linked computer is offline"))};
        let has_grant=computers.records().into_iter().any(|record|record.fingerprint==id&&!record.revoked&&!record.paused&&record.outbound().is_some_and(|grant|grant.allows(awui_link::protocol::Capability::TaskRun)));
        if !has_grant{return Err(OrchestrationError::new("forbidden","This computer cannot run delegated tasks on the linked leader"))};
        computers.call(id,method,params).await.map_err(|error|OrchestrationError::new("link_call_failed",error.message()))
    }
    pub fn local_adapters(&self)->&[Arc<dyn Adapter>]{&self.inner.host.adapters}
    pub fn router(&self)->&HostRouter<ServerChatHost>{&self.inner.router}
    pub fn local_chats(&self)->&Arc<Chats>{&self.inner.host.chats}
    /// What this computer's own saved role makes of a task that named it alone, or None where no roles are saved and
    /// `role` is only a label. `usable` says which harnesses the linked caller may start here.
    pub async fn linked_role(&self,request:&awui_link::protocol::TaskOpenRequest,usable:impl Fn(&str)->bool)->Result<Option<awui_orchestrate::roles::LaunchSpec>,OrchestrationError>{
        let launch=&request.launch;
        let Some(name)=launch.role.as_deref().filter(|_|launch.role_decides) else{return Ok(None)};
        let (limits,roles)=self.settings_in(&launch.workspace_path);
        if roles.is_empty(){return Ok(None)}
        let invalid=|error:&dyn std::fmt::Display|OrchestrationError::new("invalid_request",error.to_string());
        let id=awui_orchestrate::RoleId::parse(match awui_orchestrate::roles::agent_slug(name){slug if slug.is_empty()=>name.to_string(),slug=>slug}).map_err(|error|invalid(&error))?;
        let caller=HarnessId::parse(&launch.harness_id).map_err(|error|invalid(&error))?;
        let role=roles.iter().find(|role|role.id==id);
        let primary_harness_available=role.is_none_or(|role|usable(role.harness.as_ref().unwrap_or(&caller).as_str()));
        let fallback_harness_available=role.and_then(|role|role.fallback_harness.as_ref()).is_some_and(|id|usable(id.as_str()));
        let models=self.target_models(Path::new(&launch.workspace_path)).await;
        let mut spec=awui_orchestrate::roles::RoleRegistry::new(&roles,&limits).map_err(|error|OrchestrationError::new("invalid_role",error.to_string()))?
            .resolve(awui_orchestrate::roles::LaunchRequest{role:Some(id),brief:request.brief.clone().unwrap_or_default(),harness:None,model:None,thinking_level:None,access:None,isolation:None,primary_harness_available,fallback_harness_available},&models,
                &awui_orchestrate::roles::LaunchSpec{role:awui_orchestrate::RoleId::parse("general").unwrap(),brief:String::new(),harness:caller,model:None,thinking_level:None,access:awui_orchestrate::Access::Write,isolation:awui_orchestrate::Isolation::None,fallback_harness:None},
                |id|self.inner.host.supports_read_only_open(id)).map_err(|error|OrchestrationError::new("launch_refused",error.to_string()))?;
        if launch.read_only&&spec.access==awui_orchestrate::Access::Write{return Err(OrchestrationError::new("caller_read_only",format!("Role {} can write, and the chat that asked is in a plan or read-only mode",spec.role)));}
        // A read-only harness's work always lands in a checkout of its own, whatever the role says.
        if launch.isolation==awui_link::protocol::TaskIsolation::Worktree{spec.isolation=awui_orchestrate::Isolation::Worktree;}
        Ok(Some(spec))
    }
    pub async fn task_open(&self,mut request:awui_link::protocol::TaskOpenRequest,origin:String,max_tasks:Option<usize>,chosen:Option<awui_orchestrate::roles::LaunchSpec>)->Result<awui_link::protocol::TaskOpenResponse,OrchestrationError>{
        request.remaining_depth=request.remaining_depth.min(self.settings().0.max_depth);
        let launch=request.launch;
        if request.brief.as_deref().is_none_or(|text|text.trim().is_empty()||text.chars().count()>32_000){return Err(OrchestrationError::new("invalid_request","brief must contain 1-32000 characters"));}
        let harness=HarnessId::parse(&launch.harness_id).map_err(|error|OrchestrationError::new("unknown_harness",error.to_string()))?;
        if !self.local_adapters().iter().any(|adapter|adapter.id()==harness.as_str()) {return Err(OrchestrationError::new("unknown_harness",format!("Harness {harness} is unavailable. Available: {}",self.local_adapters().iter().map(|row|row.id()).collect::<Vec<_>>().join(", "))))}
        let workspace=launch.workspace_path.clone();
        let selected=if let Some(chosen)=chosen {chosen} else {
            let models=self.target_models(Path::new(&workspace)).await;
            let (limits,roles)=self.settings_in(&workspace);
            let role=launch.role.as_deref().map(|id|awui_orchestrate::RoleId::parse(id)).transpose().map_err(|error|OrchestrationError::new("invalid_request",error.to_string()))?;
            awui_orchestrate::roles::RoleRegistry::new(&roles,&limits).map_err(|error|OrchestrationError::new("invalid_role",error.to_string()))?.resolve(awui_orchestrate::roles::LaunchRequest{role,brief:request.brief.clone().unwrap(),harness:Some(harness),model:launch.model,thinking_level:launch.thinking_level,access:Some(if launch.read_only{awui_orchestrate::Access::ReadOnly}else{awui_orchestrate::Access::Write}),isolation:Some(match launch.isolation{awui_link::protocol::TaskIsolation::None=>awui_orchestrate::Isolation::None,awui_link::protocol::TaskIsolation::Worktree=>awui_orchestrate::Isolation::Worktree}),primary_harness_available:true,fallback_harness_available:true},&models,&awui_orchestrate::roles::LaunchSpec{role:awui_orchestrate::RoleId::parse("general").unwrap(),brief:String::new(),harness:HarnessId::parse(&launch.harness_id).unwrap(),model:None,thinking_level:None,access:awui_orchestrate::Access::Write,isolation:awui_orchestrate::Isolation::None,fallback_harness:None},|id|self.inner.host.supports_read_only_open(id)).map_err(|error|OrchestrationError::new("launch_refused",error.to_string()))?
        };
        let client=awui_orchestrate::RequestId::parse(&request.client_request_id).map_err(|error|OrchestrationError::new("invalid_request",error.to_string()))?;
        let _admission=self.inner.linked_open.lock().await;
        let parent=CallContext{chat_id:ChatId::parse(format!("link-task-{origin}-{client}")).unwrap(),session_id:Some(SessionId::parse(format!("link:{origin}:{client}")).unwrap()),harness_id:selected.harness.clone(),workspace_path:workspace.clone(),title:request.parent_title.clone(),depth:0,link_origin:false,remaining_depth:Some(request.remaining_depth)};
        {
            let engine=self.inner.engine.lock().await;
            // A retry is idempotent even after the completed root released this caller's capacity.
            if let Some(task)=engine.caller_owned_tasks(&parent).into_iter().find(|task|task.client_request_id.as_ref()==Some(&client)&&task.computer.as_ref().is_some_and(|computer|computer.owns_link_origin(&origin))).cloned() {
                return Ok(self.task_open_existing(task).await?);
            }
            let live=engine.ledger.tasks.iter().filter(|task|task.depth==1&&task.state.is_live()&&task.computer.as_ref().is_some_and(|computer|computer.owns_link_origin(&origin))).count();
            if max_tasks.is_some_and(|maximum|live>=maximum){return Err(OrchestrationError::new("too_many_tasks","This caller has reached its live linked task limit"));}
        }
        let child=self.inner.host.spawn(ChildLaunch{harness_id:selected.harness.clone(),workspace_path:workspace.clone(),model:selected.model.clone(),thinking_level:selected.thinking_level.clone(),isolation:selected.isolation,read_only:launch.read_only,delegated:true,parent_chat_id:parent.clone(),client_request_id:Some(client.clone()),link_origin:Some(client.to_string()),target_folder:None,remote_brief:None,remaining_depth:request.remaining_depth,role:launch.role.clone(),role_decides:false,write_scope:launch.write_scope.clone(),remaining_depth_graph:Some(request.remaining_depth),computer:None,bot:None,permission_mode:None}).await?;
        let session=child.session_id.as_ref().map(|id|id.to_string()).ok_or_else(||OrchestrationError::new("task_open_failed","The target child has no native session"))?;
        let isolated=child.isolated.clone();
        let chat=self.local_chats().get(child.chat_id.as_str()).ok_or_else(||OrchestrationError::new("chat_not_found","The linked child was not registered"))?;
        let child_id=child.chat_id.clone();
        let config=chat.config_json();
        let result=self.spawn_link(parent,DelegateRequest{brief:selected.brief,title:request.parent_title,harness:Some(selected.harness),model:selected.model,thinking_level:selected.thinking_level,role:Some(selected.role.to_string()),access:Some(selected.access),isolation:Some(selected.isolation),write_scope:launch.write_scope.map(|globs|awui_orchestrate::TaskScope{globs,..Default::default()}),client_request_id:Some(client),link_origin:None,completion_group:None,notify:Some(awui_orchestrate::Notify::None),now:now_ms(),..Default::default()},child,origin.clone()).await?;
        if let Some(mut lineage)=chat.lineage() {
            lineage["linkOrigin"]=json!(result.task.id.to_string());
            chat.set_lineage(lineage);
        }
        Ok(TaskOpenResponse{remote_task_id:result.task.id.to_string(),chat_id:child_id.to_string(),session_id:Some(session),isolated:isolated.map(|tree|awui_link::protocol::WorktreeIsolation{worktree_id:tree.worktree_id,branch:tree.branch,fork:tree.fork}),config,attach:SessionAttachResponse{remote_chat_id:String::new(),snapshot:ChatSnapshot{chat_id:String::new(),session_id:None,harness_id:String::new(),status:String::new(),capabilities:Default::default(),items:Vec::new(),title:String::new(),extra:Default::default()},seq:0,reset:false},deduplicated:result.deduplicated})
    }
    async fn task_open_existing(&self,task:awui_orchestrate::StoredTask)->Result<awui_link::protocol::TaskOpenResponse,OrchestrationError>{
        let detached=Self::empty_attach();
        Ok(TaskOpenResponse{remote_task_id:task.id.to_string(),chat_id:task.child_chat_id.map(|id|id.to_string()).unwrap_or_default(),session_id:task.child_session_id.map(|id|id.to_string()),isolated:task.isolation.map(|tree|awui_link::protocol::WorktreeIsolation{worktree_id:tree.worktree_id,branch:tree.branch,fork:tree.fork}),config:Value::Null,attach:detached,deduplicated:true})
    }
    fn empty_attach()->SessionAttachResponse{SessionAttachResponse{remote_chat_id:String::new(),snapshot:ChatSnapshot{chat_id:String::new(),session_id:None,harness_id:String::new(),status:String::new(),capabilities:Default::default(),items:Vec::new(),title:String::new(),extra:Default::default()},seq:0,reset:false}}
    async fn spawn_link(&self,parent:CallContext,request:DelegateRequest,child:ChildHandle,origin:String)->Result<awui_orchestrate::lifecycle::SpawnResult,OrchestrationError>{
        let mut engine=self.inner.engine.lock().await;
        let spawned=engine.spawn_linked(parent,&request,child,origin).await;
        self.release(engine).await;
        spawned
    }
    async fn target_models(&self,folder:&Path)->Vec<awui_orchestrate::roles::ModelEntry>{
        let mut models=Vec::new();
        // The kept lists: the linked computer waiting for this would give up before ten harnesses were asked in turn.
        let Some(computers)=self.inner.computers.get()else{return models};
        let folders=[folder.to_path_buf()];
        let listed=futures::future::join_all(self.local_adapters().into_iter().map(|adapter|{let folders=&folders;async move{
            let values=computers.state.model_catalog().across(adapter.clone(),folders,crate::computers::local_host::MODELS_WAIT).await;
            (adapter,values)
        }})).await;
        for (adapter,values) in listed{
            for value in values{
                for model in value.get("models").and_then(Value::as_array).into_iter().flatten(){
                    if let (Ok(harness),Some(key))=(HarnessId::parse(adapter.id()),model.get("key").or_else(||model.get("id")).and_then(Value::as_str)){models.push(awui_orchestrate::roles::ModelEntry{harness: harness.clone(),id:key.into()});}
                }
            }
        }
        models.sort_by(|a,b|a.id.cmp(&b.id));models.dedup();models
    }
    pub async fn link_task(&self,id:&str,origin:&str)->Result<awui_orchestrate::StoredTask,OrchestrationError>{
        let engine=self.inner.engine.lock().await;
        engine.ledger.tasks.iter().find(|task|task.id.as_str()==id&&task.depth==1&&task.computer.as_ref().is_some_and(|computer|computer.owns_link_origin(origin))).cloned().ok_or_else(||OrchestrationError::new("unknown_task",id))
    }
    async fn raw_task(&self,id:&str)->Result<awui_orchestrate::StoredTask,OrchestrationError>{
        let engine=self.inner.engine.lock().await;
        engine.ledger.tasks.iter().find(|task|task.id.as_str()==id).cloned().ok_or_else(||OrchestrationError::new("unknown_task",id))
    }
    async fn decision_from_link(&self,id:&str,origin:&str)->Result<awui_orchestrate::StoredTask,OrchestrationError>{
        let engine=self.inner.engine.lock().await;
        // Decisions may flow back from the leader's adopted target or its local human-facing alias.
        // Attach and cancellation deliberately use only link_task's exact caller-owned root lookup.
        engine.ledger.tasks.iter().find(|task|task.computer.as_ref().is_some_and(|computer| {
            (task.id.as_str()==id&&task.depth==1&&computer.owns_link_origin(origin))
                || (computer.id==origin&&computer.remote_task.as_deref()==Some(id)&&computer.link_origin.is_none())
        })).cloned().ok_or_else(||OrchestrationError::new("unknown_task",id))
    }
    pub fn link_chat(&self,id:&str)->Option<Arc<Chat>>{
        let task=self.inner.engine.try_lock().ok()?.ledger.tasks.iter().find(|task|task.id.as_str()==id||task.child_session_id.as_ref().is_some_and(|session|session.as_str()==id)).cloned()?;
        self.local_chats().get(task.child_chat_id.as_ref()?.as_str())
    }
    pub async fn cancel_target_task(&self,id:&str,origin:&str)->Result<(),OrchestrationError>{
        let task=self.link_task(id,origin).await?;
        let caller=CallContext{chat_id:task.parent_chat_id.clone(),session_id:task.parent_session_id.clone(),harness_id:task.harness_id.clone(),workspace_path:task.workspace_path.clone(),title:task.parent_title.clone(),depth:task.depth.saturating_sub(1),link_origin:false,remaining_depth:None};
        let mut engine=self.inner.engine.lock().await;
        let cancelled=engine.cancel(&caller,&task.id).await;
        self.release(engine).await;
        cancelled.map(|_|())
    }

    pub async fn context(&self, chat: Arc<Chat>) -> DispatchContext {
        let harness_id = HarnessId::parse(&chat.harness_id).unwrap_or_else(|_| HarnessId::parse("fake").expect("fake harness id"));
        let chat_id = ChatId::parse(&chat.chat_id).expect("registry chat id");
        let depth = {
            let engine = self.inner.engine.lock().await;
            engine.ledger.tasks.iter().find(|task| task.child_chat_id.as_ref() == Some(&chat_id)).map_or(0, |task| task.depth)
        };
        let lineage=chat.lineage().unwrap_or_else(||json!({}));
        let link_origin=lineage.get("linkOrigin").and_then(Value::as_str).is_some();
        let remaining_depth=lineage.get("remainingDepth").and_then(Value::as_u64).map(|depth|depth as u32);
        let kind = self.caller_kind(&chat);
        let computers=self.computer_profiles().await;
        *self.inner.profiles.lock().unwrap_or_else(|error|error.into_inner())=computers.clone();
        let read_only_harnesses = self.inner.host.adapters.iter().filter(|adapter| adapter.capabilities().supports_read_only_open).filter_map(|adapter| HarnessId::parse(adapter.id()).ok()).collect::<Vec<_>>();
        DispatchContext {
            caller: CallContext { chat_id, session_id: chat.session_id().and_then(|session| SessionId::parse(session).ok()), harness_id: harness_id.clone(), workspace_path: chat.workspace.path.clone(), title: Some(chat.title()), depth: if link_origin{0}else{depth}, link_origin, remaining_depth },
            turn_id: format!("turn-{}", chat.items().iter().filter(|item| item["kind"] == "user").count()),
            caller_kind: kind,
            caller_launch: awui_orchestrate::roles::LaunchSpec { role: awui_orchestrate::RoleId::parse("general").expect("general"), brief: String::new(), harness: harness_id, model: None, thinking_level: None, access: awui_orchestrate::Access::Write, isolation: awui_orchestrate::Isolation::None, fallback_harness: None },
            targets: Default::default(), roles: Vec::new(), recipes: self.inner.recipes.list(), computers, limits: Default::default(), primary_harness_available: true, fallback_harness_available: true,
            read_only_harnesses, now: now_ms(),
        }
    }

    pub async fn call(&self, chat: Arc<Chat>, name: String, arguments: Value) -> Result<ToolOutput, OrchestrationError> {
        let caller_kind=self.caller_kind(&chat);
        if tools::OrchTool::find_tool(&name,&tools::orch_tools()).is_none(){return Err(OrchestrationError::new("unknown_tool",format!("No such tool: {name}")))}
        if name=="delegate_task" && self.context(chat.clone()).await.caller.link_origin && (arguments.get("computer").is_some()||arguments.get("peer").is_some()){return Err(OrchestrationError::new("no_second_hop","A task received over a computer link cannot delegate to another computer"));}
        if tools::known_but_refused_for_caller(&name,caller_kind){return Err(OrchestrationError::new("caller_read_only",format!("{name} is not available to a read-only caller")))}
        if name=="handoff_read" { return self.handoff_read(chat, arguments).await; }
        // Keep the large debug-mode PR future off the worker's poll stack, especially after a card resumes into git.
        if matches!(name.as_str(),"pr_read"|"ci_logs"|"pr_watch"|"pr_unwatch"|"pr_create"|"ci_rerun"){return Box::pin(self.pr_call(chat,&name,arguments)).await;}
        if name=="routine_propose"{return self.proposals()?.propose(chat,arguments).await;}
        if name=="role_propose"{
            let (limits,roles)=self.settings();
            let context=self.context(chat.clone()).await;
            let targets=self.targets(&context.caller,None).await?;
            return self.inner.roles.propose(chat,arguments,&roles,&limits,&targets,context.caller.depth).await;
        }
        if name=="plan_workers" && arguments["action"]=="recipe" {
            let depth=self.context(chat.clone()).await.caller.depth;
            return self.inner.roles.propose_recipe(chat,arguments,depth,&self.inner.recipes).await;
        }
        if name=="memory_propose" {
            let bot=self.bot_for_memory(&chat).await?;
            let secret=awui_orchestrate::residents::contains_live_secret(arguments.get("text").and_then(Value::as_str).unwrap_or(""),&chat.secret_values());
            return self.memory_tools()?.propose(chat,bot,secret,arguments).await;
        }
        if name=="memory" { return self.memory_call(chat, arguments).await; }
        if matches!(name.as_str(), "web_search" | "fetch_content" | "get_search_content") { return self.web_call(chat, &name, arguments).await; }
        if name=="request_decision" && chat.lineage().unwrap_or_else(||json!({})).get("linkOrigin").and_then(Value::as_str).is_some(){
            return self.forward_remote_decision(chat,arguments).await;
        }
        if name=="task_review" {
            let task=arguments.get("taskId").and_then(Value::as_str).ok_or_else(||OrchestrationError::new("invalid_request","taskId is required"))?;
            return self.review_of(chat,task).await;
        }
        let mut context = self.context(chat.clone()).await;
        let (limits, roles) = self.settings_of(&context.caller);
        context.limits = limits;
        context.roles = roles;
        if name == "list_profiles" || (name == "delegate_task" && arguments["computer"].is_null()) || (name == "resident_agent" && arguments.get("name").is_some())
            || (name == "plan_workers" && arguments["action"] == "confirm") {
            context.targets = self.targets(&context.caller, arguments["workspaceId"].as_str()).await?;
        }
        if name=="thread_wait" { return self.wait_call(context, arguments).await; }
        let decision_wait=(name=="request_decision").then(||arguments.get("waitMs").and_then(Value::as_u64).unwrap_or(awui_orchestrate::wait::DEFAULT_WAIT_MS));
        let caller=context.caller.clone();
        // In a task of its own: a harness that gives up on its request must not stop a launch halfway, nor take the
        // stores lent to the engine with it.
        let (service, tool)=(self.clone(), name.clone());
        let output=tokio::spawn(async move { service.dispatch_tool(tool, arguments, context).await }).await
            .map_err(|_|OrchestrationError::new("internal","The tool call stopped unexpectedly"))??;
        if name=="plan_workers" && output.data["state"]=="running" && let Some(plan)=output.data["plan"]["id"].as_str() { self.run_plan(caller.clone(), plan.to_string()); }
        let Some(wait_ms)=decision_wait else { return Ok(output) };
        if let Some(request)=output.data.get("gateRequest") { self.publish_gate(&caller.chat_id,request).await; }
        self.follow(&chat).await;
        let Some((task, decision))=self.decision_named(&caller.chat_id, &output.data).await else { return Ok(output) };
        Ok(self.decision_answer(&task, &decision, if output.data["state"]=="pending" { wait_ms } else { 0 }).await.unwrap_or(output))
    }

    /// One tool call through the engine, with the stores it may change lent to it and put back however it ends.
    async fn dispatch_tool(&self, name: String, arguments: Value, context: DispatchContext) -> Result<ToolOutput, OrchestrationError> {
        let mut decisions=self.inner.decisions.lock().await;
        let mut plans=self.inner.plans.lock().await;
        // Only a plan call can change them; what it changed is undone if it fails or cannot be saved.
        let before=(name=="plan_workers").then(||plans.clone());
        let mut services = ToolServices {decisions:Some(std::mem::replace(&mut *decisions,awui_orchestrate::decisions::DecisionStore::memory())),plans:std::mem::take(&mut *plans),statuses:locked(&self.inner.statuses).clone(),..Default::default()};
        // The resident store owns bot bindings; a resident's native ordinary chat is opened
        // through the same resume path as an ordinary chat, never a second transcript writer.
        if name == "resident_agent" {
            services.residents = Some(self.resident_store());
            services.open_resident = Some(self.resident_opener(&context));
        }
        let mut engine = self.inner.engine.lock().await;
        for task in &mut engine.ledger.tasks {
            if let Some(computer)=&task.computer
                && task.state.is_live()
                && let Ok(host)=self.inner.router.select_computer_public(&computer.id) {
                task.activity=host.activity_text();
            }
        }
        let mut result = tools::dispatch(ToolCall { name, arguments }, &mut *engine, &context, &mut services).await;
        *plans=std::mem::take(&mut services.plans);
        if let Some(before)=before {
            if result.is_ok() && let Err(error)=plans.persist(&context.caller).await { result=Err(error); }
            if result.is_err() { *plans=before; } else { engine.changed.notify_waiters(); }
        }
        if let Some(store)=services.decisions.take() { *decisions=store; }
        let changed={
            let mut held=locked(&self.inner.statuses);
            let changed=*held!=services.statuses;
            *held=services.statuses;
            changed
        };
        if changed { self.statuses_changed(); }
        drop(plans); drop(decisions);
        self.release(engine).await;
        result
    }

    /// `thread_wait`: the engine is free while its caller waits, or the tasks it waits for could never finish.
    async fn wait_call(&self, mut context: DispatchContext, arguments: Value) -> Result<ToolOutput, OrchestrationError> {
        let (wait, changed, waiting)={
            let mut engine=self.inner.engine.lock().await;
            engine.limits=context.limits.clone();
            let wait=tools::begin_wait(arguments, &mut *engine, &context)?;
            let waiting=Waiting { parked: Some(engine.parked.enter(&wait.ids)), service: self.clone() };
            (wait, engine.changed.clone(), waiting)
        };
        let deadline=Instant::now()+Duration::from_millis(wait.wait_ms);
        loop {
            let notified=changed.notified();
            tokio::pin!(notified);
            // Listening before looking: a task that settles in between is not missed.
            notified.as_mut().enable();
            if wait.over(&*self.inner.engine.lock().await) { break; }
            if tokio::time::timeout_at(deadline, notified).await.is_err() { break; }
        }
        let mut engine=self.inner.engine.lock().await;
        context.now=now_ms();
        let mut output=tools::finish_wait(&mut *engine, &context, &wait).await;
        if let Ok(output)=&mut output
            && let Some(id)=output.data["pendingRequest"]["taskId"].as_str().and_then(|id|TaskId::parse(id).ok())
            && let Some(chat)=engine.ledger.task(&id).and_then(|task|task.child_chat_id.as_ref()).and_then(|child|self.inner.host.chats.get(child.as_str()))
            && let Some(request)=children::question_of(&chat) { output.data["pendingRequest"]["requestId"]=request["id"].clone(); }
        drop(waiting);
        self.release(engine).await;
        output
    }

    /// The task and decision a `request_decision` answer is about.
    async fn decision_named(&self, child: &ChatId, data: &Value) -> Option<(TaskId, String)> {
        let decision=data["decision"]["decisionId"].as_str()?.to_string();
        let task=self.inner.engine.lock().await.task_by_child(child)?.id.clone();
        Some((task, decision))
    }
    /// The person's answer to a worker's decision, waited for up to `wait_ms`. Reading it here is what the worker is
    /// owed; one that comes later is sent to it when it next rests (`hand_over_answers`).
    async fn decision_answer(&self, task: &TaskId, decision: &str, wait_ms: u64) -> Option<ToolOutput> {
        let deadline=Instant::now()+Duration::from_millis(wait_ms.min(awui_orchestrate::wait::MAX_WAIT_MS));
        loop {
            let notified=self.inner.answered.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            {
                let decisions=self.inner.decisions.lock().await;
                if let Some(found)=decisions.find(task, decision).filter(|found|found.state==awui_orchestrate::decisions::DecisionState::Answered) {
                    if let Some(unread)=locked(&self.inner.unread).get_mut(task) { unread.retain(|id|id!=decision); }
                    let (text, data)=awui_orchestrate::decisions::decision_output(found);
                    return Some(ToolOutput { text, data, truncated: false });
                }
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() { return None; }
        }
    }

    /// The fake's delegate event is the same tool call an external harness makes.
    pub fn handle_delegate(&self, parent: &Arc<Chat>, request: DelegateRequest) {
        let (service, parent)=(self.clone(), parent.clone());
        let arguments=serde_json::to_value(awui_orchestrate::tools::DelegateTaskArgs { brief: request.brief, harness: None, profile: None, model: None, thinking_level: None, permission_mode: None, role: None, title: request.title, workspace_id: None, isolation: None, notify: None, client_request_id: None, completion_group: None, write_scope: None, access: None, computer: request.computer, folder: request.folder, replaces: None }).unwrap_or_default();
        tokio::spawn(async move {
            if let Err(error)=service.call(parent, "delegate_task".into(), arguments).await { (service.inner.log)(&format!("orchestration dispatch: {error}")); }
        });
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
        match outcome { Ok(output) => {
            if let Some(request)=output.data.get("gateRequest") { self.publish_gate(&child_context.caller.chat_id,request).await; }
            let child=self.host_child(child_context.caller.chat_id).await?;self.follow(&child).await;
            self.announce().await;
            Ok(output.data) }, Err(error) => Err(error) }
    }

    async fn host_child(&self, id: ChatId) -> Result<Arc<Chat>, OrchestrationError> {
        self.inner.host.chats.get(id.as_str()).ok_or_else(|| OrchestrationError::new("chat_not_found", "No live delegated child"))
    }

    pub async fn decision_task(&self,id:&str)->Result<awui_orchestrate::StoredTask,OrchestrationError>{
        let engine=self.inner.engine.lock().await;
        engine.ledger.tasks.iter().find(|task|task.id.as_str()==id||task.computer.as_ref().is_some_and(|computer|computer.remote_task.as_deref()==Some(id))).cloned().ok_or_else(||OrchestrationError::new("unknown_task",id))
    }
    pub async fn task_decision(&self,request:awui_link::protocol::TaskDecisionRequest,origin:&str)->Result<awui_link::protocol::TaskDecisionResponse,OrchestrationError>{
        let task=self.decision_from_link(&request.remote_task_id,origin).await?;
        let input=request.decision;
        let record=awui_orchestrate::decisions::StoredDecision{id:awui_harness::chats::uuid_v4(),decision_id:input.decision_id,task_id:task.id.clone(),parent_chat_id:task.parent_chat_id.clone(),child_chat_id:task.child_chat_id.clone(),child_session_id:task.child_session_id.clone(),question:input.question,message:input.message,kind:match input.kind{awui_link::protocol::DecisionKind::Confirm=>awui_orchestrate::decisions::DecisionKind::Confirm,awui_link::protocol::DecisionKind::Select=>awui_orchestrate::decisions::DecisionKind::Select},options:input.options,state:awui_orchestrate::decisions::DecisionState::Pending,answer:None,outcome:None,denial_reason:None,created_at:now_ms(),answered_at:None};
        let mut decisions=self.inner.decisions.lock().await;
        if let Some(existing)=decisions.find(&task.id,&record.decision_id) {return Ok(decision_output(existing));}
        decisions.ask(record.clone(),now_ms()).map_err(|error|OrchestrationError::new("invalid_request",error.to_string()))?;
        drop(decisions);
        if let Some(parent)=self.local_chats().get(task.parent_chat_id.as_str()){parent.publish_orchestration_event(awui_harness::types::HarnessEvent::Request(awui_harness::types::InteractionRequest{id:format!("dc-{}",record.id),kind:if matches!(record.kind,awui_orchestrate::decisions::DecisionKind::Select){"select".into()}else{"confirm".into()},title:record.question.clone(),message:record.message.clone(),options:Some(record.options.clone()),option_details:None,secret:None,created_at:now_ms()}));}
        let mut engine=self.inner.engine.lock().await;if let Some(task)=engine.ledger.task_mut(&task.id){task.state=awui_orchestrate::TaskState::WaitingForUser;task.asking=Some(record.question.clone());}engine.save().await?;
        Ok(TaskDecisionResponse{decision_id:record.decision_id,answer:awui_link::protocol::InteractionAnswer::Cancel,outcome:None,denial_reason:None})
    }
    pub async fn task_decision_answer(&self,request:awui_link::protocol::TaskDecisionAnswerRequest)->Result<(),OrchestrationError>{
        self.answer_decision_for(self.decision_task(&request.remote_task_id).await?,request).await
    }
    pub async fn task_decision_answer_for(&self,origin:&str,request:awui_link::protocol::TaskDecisionAnswerRequest)->Result<(),OrchestrationError>{
        let task=self.decision_from_link(&request.remote_task_id,origin).await?;
        self.answer_decision_for(task,request).await
    }
    async fn answer_decision_for(&self,task:awui_orchestrate::StoredTask,request:awui_link::protocol::TaskDecisionAnswerRequest)->Result<(),OrchestrationError>{
        let mut decisions=self.inner.decisions.lock().await;
        let Some(existing)=decisions.find(&task.id,&request.decision_id).cloned() else{return Err(OrchestrationError::new("unknown_decision","No pending decision matches"))};
        let answer=answer_of(request.answer);
        let outcome=request.outcome.clone().unwrap_or_else(||"Decision recorded".into());
        let child=task.child_chat_id.clone().unwrap_or_else(||ChatId::parse("remote-child").unwrap());
        decisions.answer(&format!("dc-{}",existing.id),&child,answer,outcome.clone(),request.denial_reason,now_ms()).map_err(|error|OrchestrationError::new("invalid_request",error.to_string()))?;
        drop(decisions);
        let mut engine=self.inner.engine.lock().await;if let Some(task)=engine.ledger.task_mut(&task.id){task.state=if task.outcome.is_some(){awui_orchestrate::TaskState::ResultAvailable}else{awui_orchestrate::TaskState::Working};task.asking=None;}engine.save().await?;
        if let Some(parent)=self.local_chats().get(task.parent_chat_id.as_str()){parent.settle_orchestration_request(&format!("dc-{}",existing.id),&outcome);}
        Ok(())
    }

    pub fn attach_computers(&self,computers:&std::sync::Arc<crate::computers::Computers>) {
        let _=self.inner.computers.set(computers.clone());
        for record in computers.records() {
            // Asked again when a grant changes. A host already here keeps the tasks it is running.
            if self.inner.router.select_computer_public(&record.id).is_ok(){continue}
            if record.paused||record.revoked||!record.outbound().is_some_and(|grant|grant.allows(awui_link::protocol::Capability::TaskRun)){continue}
            let host=crate::computers::remote_host::RemoteChatHost::with_settlement(computers.clone(),record.fingerprint.clone(),std::sync::Arc::new({
                let service=self.clone();
                move|child,outcome|{let service=service.clone();tokio::task::spawn(async move{service.notify_remote_settled(child,outcome).await;});}
            }));
            self.inner.router.insert(record.id,std::sync::Arc::new(host));
        }
    }
    /// A linked computer says one of its workers is done: its chat, its questions and its review are there, not here.
    pub async fn notify_remote_settled(&self,child:ChatId,outcome:ChildSettled){
        let mut engine=self.inner.engine.lock().await;
        let Some(id)=engine.task_by_child(&child).map(|task|task.id.clone()) else{return};
        let reason=(outcome!=ChildSettled::Done).then(||"the harness's run did not settle successfully".to_string());
        if let Err(error)=engine.settle(&id,outcome.outcome(),reason,None).await{(self.inner.log)(&format!("orchestration settle: {error}"));}
        self.release(engine).await;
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
        self.restore_pending_decisions(chat).await;
        let owed={let engine=self.inner.engine.lock().await;ChatId::parse(&chat.chat_id).is_ok_and(|id|engine.owes_wake(&id,session.as_deref().and_then(|session|SessionId::parse(session).ok()).as_ref()))};
        if owed{self.flush_soon();}
    }
    pub async fn sync_chat(&self, chat: &Arc<Chat>) { self.announce().await; let _ = chat; }
    pub async fn latest_plan(&self,chat:Arc<Chat>)->Result<Option<awui_orchestrate::plan_store::StoredPlan>,OrchestrationError>{let context=self.context(chat).await;Ok(self.inner.plans.lock().await.latest_for(&context.caller).cloned())}
    pub async fn tasks_json(&self, chat: &Arc<Chat>) -> Vec<Value> {
        let context = self.context(chat.clone()).await;
        let engine = self.inner.engine.lock().await;
        engine.caller_owned_tasks(&context.caller).into_iter().map(|task| {
            let mut value=serde_json::to_value(task.view()).unwrap_or(Value::Null);
            if let Some(computer)=task.computer.as_ref() {
                if let Ok(host)=self.inner.router.select_computer_public(&computer.id) {
                    value["activity"]=json!(host.activity_text());
                }
            }
            value
        }).collect()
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
    fn resident_opener(&self, context: &DispatchContext) -> tools::OpenResident {
        let parent = context.caller.clone();
        let host = self.inner.host.clone();
        let profiles = context.targets.profiles.clone();
        Arc::new(move |record, choice, prompt| {
            let parent = parent.clone();
            let host = host.clone();
            let bot = record.bot_id.as_ref().and_then(|id|profiles.iter().find(|p| &p.id == id)).cloned();
            Box::pin(async move {
                let adapter = host.adapter(&record.harness_id)?;
                let native = record.native_id.strip_prefix(&format!("{}:",record.harness_id)).filter(|id|!id.is_empty());
                let chat = if let Some(chat) = native.and_then(|id|host.chats.live_for(&record.harness_id,id)) {
                    chat
                } else {
                    let workspace = WorkspaceInfo { id:record.workspace_id, path:record.workspace_path, name:record.name, direnv:None };
                    let mut options = host.chats.unattended_options(adapter.as_ref(), &workspace);
                    if let Some(choice) = &choice {
                        let mut launch = ChildLaunch::new(choice.harness.clone(), &workspace.path, parent.clone());
                        launch.permission_mode = choice.permission_mode.clone();
                        options.permission_mode = child_mode(&launch, host.chats.get(record.owner_chat_id.as_str()).as_deref())?;
                    }
                    let chat = host.chats.create_with_options(adapter.as_ref(),workspace,native,Vec::new(),Some(options));
                    chat.hide();
                    if let Some(choice) = choice {
                        for (key,value) in [("model",choice.model),("thinkingLevel",choice.thinking_level)] {
                            if let Some(value)=value && let Err((_,code))=chat.set_config(&json!({key:value})) {
                                chat.dispose("Resident settings rejected");
                                host.chats.remove(&chat.chat_id);
                                return Err(OrchestrationError::new("config_rejected",format!("Resident refused {key}: {code}")));
                            }
                        }
                    }
                    chat
                };
                if let Some(bot) = bot { chat.attach_bot(&bot.id,&bot.name,bot.harness_id.as_str()); }
                let Some(session) = chat.session_ready(Duration::from_secs(15)).await else {
                    chat.dispose("Resident started no session");
                    host.chats.remove(&chat.chat_id);
                    return Err(OrchestrationError::new("resident_failed","Resident started no session"));
                };
                if let Some(prompt) = prompt {
                    if chat.status().is_busy() {return Err(OrchestrationError::new("busy","The resident is already working"));}
                    chat.send(&prompt);
                }
                Ok(session)
            })
        })
    }

    /// The process-wide resident store, over the state folder's residents.json. Reopening a
    /// resident goes through this same chat registry, so one writer per session holds.
    fn resident_store(&self)->awui_orchestrate::residents::ResidentStore{
        let path=self.inner.catalogue.parent().and_then(Path::parent).unwrap_or_else(||Path::new("")).join("orchestration/residents.json");
        awui_orchestrate::residents::ResidentStore::new(Some(path)).ready()
    }
    fn proposals(&self)->Result<&crate::proposal_tools::Proposals,OrchestrationError>{
        let operations=self.inner.host.operations.lock().unwrap_or_else(|error|error.into_inner()).clone().ok_or_else(||OrchestrationError::new("unsupported","Routines are not wired on this server"))?;
        let root=self.inner.catalogue.parent().and_then(Path::parent).unwrap_or_else(||Path::new(""));
        Ok(self.inner.proposals.get_or_init(||crate::proposal_tools::Proposals::new(root,operations.board)))
    }
    /// A person's answer to a `role_propose` card: written to the agents, against the roles as they are now.
    pub async fn answer_role(&self,chat:&Chat,request_id:&str,answer:&Value)->bool{
        let (limits,roles)=self.settings();
        let state=self.inner.app.get().and_then(|get|get());
        self.inner.roles.answer(chat,request_id,answer,&roles,&limits,state.as_ref().map(|state|state.boards()),&self.inner.recipes).await
    }
    pub async fn answer_proposal(&self,chat:Arc<Chat>,request_id:&str,answer:&Value)->bool {match self.proposals(){Ok(proposals)=>proposals.answer(chat,request_id,answer).await,Err(_)=>false}}
    /// A record becomes a normal request only on the worker's own chat.
    async fn publish_gate(&self,id:&ChatId,request:&Value){
        let Some(chat)=self.inner.host.chats.get(id.as_str()) else{return};
        let Some(id)=request.get("id").and_then(Value::as_str) else{return};
        let Some(kind)=request.get("kind").and_then(Value::as_str).filter(|kind|matches!(*kind,"select"|"confirm"|"input"|"editor"|"form")) else{return};
        if chat.pending_requests().iter().any(|pending|pending.get("id").and_then(Value::as_str)==Some(id)){return}
        let request=awui_harness::types::InteractionRequest{id:id.to_string(),kind:kind.to_string(),title:request.get("title").and_then(Value::as_str).unwrap_or_default().to_string(),message:request.get("message").and_then(Value::as_str).map(str::to_string),options:request.get("options").and_then(Value::as_array).map(|options|options.iter().filter_map(|option|option.as_str().map(str::to_string)).collect()),option_details:None,secret:None,created_at:request.get("createdAt").and_then(Value::as_i64).unwrap_or_else(now_ms)};
        chat.publish_orchestration_event(awui_harness::types::HarnessEvent::Request(request));
    }
    /// Pending questions stay pending across a restart; their owner is the native session.
    pub async fn restore_pending_decisions(&self,chat:&Arc<Chat>){
        let pending={self.inner.decisions.lock().await.decisions().iter().filter(|decision|decision.state==awui_orchestrate::decisions::DecisionState::Pending&&(decision.child_chat_id.as_ref().is_some_and(|id|id.as_str()==chat.chat_id)||decision.child_session_id.as_ref().is_some_and(|session|Some(session.as_str())==chat.session_id().as_deref()))).cloned().collect::<Vec<_>>()};
        if pending.is_empty(){return}
        let existing=chat.pending_requests();let session=chat.session_id();let child=ChatId::parse(&chat.chat_id).ok();
        for decision in pending {
            let request=awui_orchestrate::decisions::gate_request_of(&decision);
            if existing.iter().any(|pending|pending.get("id").and_then(Value::as_str)==Some(request.id.as_str())){continue}
            if let Some(child)=child.as_ref()
                && self.inner.decisions.lock().await.rebind_child(&decision.id,child,session.as_deref()) {
                let mut engine=self.inner.engine.lock().await;
                if let Some(task)=engine.ledger.task_mut(&decision.task_id){task.child_chat_id=Some(child.clone());let _=engine.save().await;}
            }
            self.publish_gate(&ChatId::parse(&chat.chat_id).unwrap(),&serde_json::to_value(request).unwrap_or(Value::Null)).await;
        }
        self.follow(chat).await;
    }
    /// Persist the human answer before consuming the visible question. A refusal keeps it.
    pub async fn answer_decision(&self,chat:&Chat,request_id:&str,answer:&Value,denial_reason:Option<&str>)->Result<bool,String>{
        let request=chat.pending_requests().into_iter().find(|request|request.get("id").and_then(Value::as_str)==Some(request_id)).ok_or_else(||"This request was already answered or cancelled".to_string())?;
        let answer=match answer.get("kind").and_then(Value::as_str) {
            Some("confirm")=>awui_orchestrate::decisions::InteractionAnswer::Confirm{confirmed:answer.get("confirmed").and_then(Value::as_bool).unwrap_or(false)},
            Some("select")=>awui_orchestrate::decisions::InteractionAnswer::Select{value:answer.get("value").and_then(Value::as_str).unwrap_or("").to_string()},
            Some("input")=>awui_orchestrate::decisions::InteractionAnswer::Input{value:answer.get("value").and_then(Value::as_str).unwrap_or("").to_string()},
            Some("editor")=>awui_orchestrate::decisions::InteractionAnswer::Editor{value:answer.get("value").and_then(Value::as_str).unwrap_or("").to_string()},
            Some("form")=>awui_orchestrate::decisions::InteractionAnswer::Form{data:answer.get("data").and_then(Value::as_object).cloned().unwrap_or_default().into_iter().collect()},
            _=>awui_orchestrate::decisions::InteractionAnswer::Cancel,
        };
        let outcome=match &answer {
            awui_orchestrate::decisions::InteractionAnswer::Confirm{confirmed}=>if *confirmed{"Approved".to_string()}else{"Denied".to_string()},
            awui_orchestrate::decisions::InteractionAnswer::Select{value}=>format!("Chose “{value}”"),
            awui_orchestrate::decisions::InteractionAnswer::Form{..}=>"Submitted".to_string(),
            awui_orchestrate::decisions::InteractionAnswer::Cancel=>"Dismissed".to_string(),
            _=>if request.get("kind").and_then(Value::as_str)==Some("editor"){"Edited".to_string()}else{"Answered".to_string()},
        };
        let child=ChatId::parse(&chat.chat_id).map_err(|_|"The worker's chat id is invalid".to_string())?;
        let mut decisions=self.inner.decisions.lock().await;
        decisions.answer(request_id,&child,answer,outcome,denial_reason.map(str::to_string),now_ms()).map_err(|error|error.to_string())?;
        // Unread until a call answers with it: the worker may have ended its turn without waiting this long.
        if let Some(record)=decisions.decisions().iter().find(|record|request_id.strip_prefix("dc-")==Some(record.id.as_str()))
            && self.inner.engine.lock().await.ledger.task(&record.task_id).is_some_and(|task|task.state.is_live()) {
            locked(&self.inner.unread).entry(record.task_id.clone()).or_default().push(record.decision_id.clone());
        }
        drop(decisions);
        self.inner.answered.notify_waiters();
        Ok(true)
    }
    pub async fn restore_proposals(&self,chat:&Arc<Chat>){
        let bot=chat.bot_identity().and_then(|(id,_,_)|self.inner.host.operations.lock().unwrap_or_else(|error|error.into_inner()).as_ref().and_then(|ops|ops.board.bot(&id)));
        if let Ok(memory)=self.memory_tools(){memory.restore(chat,bot).await;}
        if let Ok(proposals)=self.proposals(){proposals.restore(chat).await;}
        self.inner.roles.restore(chat).await;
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
        let cancelled = engine.cancel(&caller, &id).await;
        self.release(engine).await;
        let task = cancelled?;
        Ok(serde_json::to_value(task.view()).unwrap_or(Value::Null))
    }
    /// Told after a status line changes.
    pub fn set_status_hook(&self,hook:Arc<dyn Fn()+Send+Sync>){*self.inner.status_hook.lock().unwrap_or_else(|error|error.into_inner())=Some(hook);}
    fn statuses_changed(&self){let hook=self.inner.status_hook.lock().ok().and_then(|hook|hook.clone());if let Some(hook)=hook{hook();}}
    pub fn status_lines(&self)->Vec<(String,Value)> {
        self.inner.statuses.lock().unwrap_or_else(|error|error.into_inner()).iter()
            .filter_map(|(session,line)|serde_json::to_value(line).ok().map(|mut value|{
                value["at"]=line.updated_at.into();
                (session.to_string(),value)
            })).collect()
    }
    /// Whether the authoritative orchestration records still hold work for this chat: a live task it
    /// parents, a delegated child it is, or an undelivered wake group awaiting its ordinary send.
    pub fn chat_busy(&self, chat: &Chat) -> bool {
        let Ok(engine) = self.inner.engine.try_lock() else { return true };
        let parent = chat.chat_id.as_str();
        let child = chat.chat_id.as_str();
        if engine.ledger.tasks.iter().any(|task| task.state.is_live() && (task.parent_chat_id.as_str() == parent || task.child_chat_id.as_ref().is_some_and(|id| id.as_str() == child))) { return true; }
        engine.ledger.runtime.groups.iter().any(|group| !group.dispatched && group.parent.chat_id.as_str() == parent)
    }

    pub fn owned_session(&self, session: &str) -> bool {
        let Ok(engine) = self.inner.engine.try_lock() else { return false };
        engine.ledger.tasks.iter().any(|task| task.child_session_id.as_ref().is_some_and(|owned| owned.as_str() == session))
    }
}

/// A caller parked in `thread_wait`. However its wait ends, answered or given up, a report held back for it is owed again.
struct Waiting { parked: Option<awui_orchestrate::wait::ParkedCaller>, service: OrchestrationService }
impl Drop for Waiting {
    fn drop(&mut self) { drop(self.parked.take()); self.service.flush_soon(); }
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
fn answer_of(answer:awui_link::protocol::InteractionAnswer)->awui_orchestrate::decisions::InteractionAnswer {match answer {
    awui_link::protocol::InteractionAnswer::Select{value}=>awui_orchestrate::decisions::InteractionAnswer::Select{value},
    awui_link::protocol::InteractionAnswer::Confirm{confirmed}=>awui_orchestrate::decisions::InteractionAnswer::Confirm{confirmed},
    awui_link::protocol::InteractionAnswer::Input{value}=>awui_orchestrate::decisions::InteractionAnswer::Input{value},
    awui_link::protocol::InteractionAnswer::Editor{value}=>awui_orchestrate::decisions::InteractionAnswer::Editor{value},
    awui_link::protocol::InteractionAnswer::Form{data}=>awui_orchestrate::decisions::InteractionAnswer::Form{data},
    awui_link::protocol::InteractionAnswer::Cancel=>awui_orchestrate::decisions::InteractionAnswer::Cancel,
}}
fn decision_output(decision:&awui_orchestrate::decisions::StoredDecision)->awui_link::protocol::TaskDecisionResponse {
    let answer=decision.answer.clone().map(answer_to_link).unwrap_or(awui_link::protocol::InteractionAnswer::Cancel);
    awui_link::protocol::TaskDecisionResponse{decision_id:decision.decision_id.clone(),answer,outcome:decision.outcome.clone(),denial_reason:decision.denial_reason.clone()}
}
fn answer_to_link(answer:awui_orchestrate::decisions::InteractionAnswer)->awui_link::protocol::InteractionAnswer{match answer {
    awui_orchestrate::decisions::InteractionAnswer::Select{value}=>awui_link::protocol::InteractionAnswer::Select{value},
    awui_orchestrate::decisions::InteractionAnswer::Confirm{confirmed}=>awui_link::protocol::InteractionAnswer::Confirm{confirmed},
    awui_orchestrate::decisions::InteractionAnswer::Input{value}=>awui_link::protocol::InteractionAnswer::Input{value},
    awui_orchestrate::decisions::InteractionAnswer::Editor{value}=>awui_link::protocol::InteractionAnswer::Editor{value},
    awui_orchestrate::decisions::InteractionAnswer::Form{data}=>awui_link::protocol::InteractionAnswer::Form{data},
    awui_orchestrate::decisions::InteractionAnswer::Cancel=>awui_link::protocol::InteractionAnswer::Cancel,
}}


#[cfg(test)]
mod tests {
    use super::*;
    use awui_core::workspaces::WorkspaceInfo;
    use std::time::Duration;

    #[test]
    fn workers_inherit_full_access_only_for_unscoped_local_work() {
        for (harness, normal, full) in [
            ("codex",Some("auto"),"full-access"), ("claude",Some("dontAsk"),"bypassPermissions"),
            ("omp",None,"yolo"), ("grok",None,"yolo"),
        ] {
            let mut launch=ChildLaunch::new(harness.parse().unwrap(),"/work",CallContext::new("parent",None));
            assert_eq!(delegation_mode(&launch,Some("default")).unwrap().as_deref(),normal);
            assert_eq!(delegation_mode(&launch,Some("full-access")).unwrap().as_deref(),Some(full));
            launch.write_scope=Some(vec!["src/**".into()]);
            assert_eq!(delegation_mode(&launch,Some("full-access")).unwrap().as_deref(),normal);
            launch.permission_mode=Some(full.into());
            assert!(delegation_mode(&launch,Some("full-access")).is_err());
            launch.write_scope=None;
            assert!(delegation_mode(&launch,None).is_err());
            launch.read_only=true;
            assert_eq!(delegation_mode(&launch,Some("full-access")).unwrap(),None);
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn pending_ask_persists_between_service_instances() {
        let root = std::env::temp_dir().join(format!("awui-o3b-restart-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root); std::fs::create_dir_all(&root).unwrap();
        let child=awui_orchestrate::types::ChatId::parse("old-child").unwrap();
        let old_session=awui_orchestrate::SessionId::parse("fake:old-worker").unwrap();
        let task=awui_orchestrate::TaskId::parse("restart1").unwrap();
        let record=awui_orchestrate::decisions::StoredDecision{id:awui_harness::chats::uuid_v4(),decision_id:"restart".into(),task_id:task.clone(),parent_chat_id:awui_orchestrate::types::ChatId::parse("parent").unwrap(),child_chat_id:Some(child),child_session_id:Some(old_session),question:"Continue with this migration?".into(),message:None,kind:awui_orchestrate::decisions::DecisionKind::Confirm,options:Vec::new(),state:awui_orchestrate::decisions::DecisionState::Pending,answer:None,outcome:None,denial_reason:None,created_at:10,answered_at:None};
        awui_orchestrate::decisions::DecisionStore::new(Some(root.join("orchestration/decisions.json"))).ask(record.clone(),10).unwrap();
        let chats=Arc::new(Chats::new());chats.set_self();
        let adapter:Arc<dyn Adapter>=Arc::new(awui_harness::fake::FakeAdapter::default());
        let continued=OrchestrationService::open(chats.clone(),vec![adapter.clone()],&root,4977,Arc::new(||(OrchestrationLimits::default(),Vec::new())),Arc::new(|_|{})).await.unwrap();
        assert_eq!(continued.all_decisions().await[0].state,awui_orchestrate::decisions::DecisionState::Pending);
        let reopened=chats.create_with_options(adapter.as_ref(),WorkspaceInfo{id:"project".into(),path:root.to_string_lossy().into(),name:"root".into(),direnv:None},Some("old-worker"),Vec::new(),None);
        assert_ne!(reopened.chat_id,"old-child");
        continued.restore_pending_decisions(&reopened).await;
        let expected=format!("dc-{}",record.id);
        assert_eq!(reopened.pending_requests()[0]["id"],expected);
        continued.answer_decision(&reopened,&expected,&json!({"kind":"confirm","confirmed":true}),None).await.unwrap();
        reopened.answer(&expected,json!({"kind":"confirm","confirmed":true}),None).unwrap();
        assert_eq!(continued.all_decisions().await[0].answer,Some(awui_orchestrate::decisions::InteractionAnswer::Confirm{confirmed:true}));
        assert_eq!(continued.all_decisions().await[0].outcome.as_deref(),Some("Approved"));
        assert_eq!(continued.all_decisions().await[0].child_chat_id,awui_orchestrate::types::ChatId::parse(&reopened.chat_id).ok());
        let _ = std::fs::remove_dir_all(root);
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
        // The task is done a moment before its report reaches the parent; a second report would come as soon.
        let reports = || parent.items().iter().filter(|item| item["kind"] == "user" && item["text"].as_str().unwrap_or("").contains("Echo: child")).count();
        while reports() == 0 && std::time::Instant::now() < deadline { tokio::time::sleep(Duration::from_millis(25)).await; }
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(reports(), 1, "one child report became one ordinary parent prompt: {:?}", parent.items());
        let saved = std::fs::read_to_string(root.join("orchestration/tasks.json")).unwrap();
        assert!(saved.contains("Echo: child"));
        let _ = std::fs::remove_dir_all(root);
    }
}
