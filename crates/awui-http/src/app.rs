//! The router: every path the TypeScript server answers (`src/server/app.ts`), in
//! its order — trust, then the public routes, then the sign-in gate — with the
//! headers helmet sets and the compression every large JSON answer gets.
use std::net::SocketAddr;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use bytes::Bytes;
use serde_json::{Value, json};
use tokio::sync::broadcast;
use tokio_stream::StreamExt;

use awui_core::config::{Env, ServerConfig};
use awui_core::pressure::SharedPressure;
use awui_core::theme::{BootTheme, Polarity, ThemeInfo, ThemeStore, boot_theme_of};
use awui_core::user_config::{ReadUserConfig, UserConfig, theme_choice};
use awui_core::workspaces::{WorkspaceInfo, Workspaces};

use awui_harness::chats::{Chat, Chats};
use awui_harness::fake::FakeAdapter;
use awui_harness::types::HarnessStatus;

use crate::orchestration::OrchestrationService;
use crate::assets::{WebAssets, build_id_of};
use crate::boards::{Board, BoardError, MemberRecord};
use crate::compress::{CompressionCache, compressible, negotiate};
use crate::guests::{GuestError, GuestStore, guest_history, guests_file_of};
use crate::idempotency::{self, Idempotency};
use crate::invites::{GRANTS, InviteStore, is_grant};
use crate::security::{
    CredentialError, HostKind, PasswordAuth, Security, SecurityOptions, Trust, fail_delay,
    load_credentials, now_millis,
};
use crate::static_web::static_response;
use crate::terminal::{TerminalEvent, Terminals};
use awui_core::saved_prompts::{PromptError, SavedPrompts};

/// What the server was built with.
pub struct AppOptions {
    pub config: ServerConfig,
    pub web: WebAssets,
    /// The cookie-signing secret (state folder's `cookie-secret`).
    pub secret: Vec<u8>,
    /// The sign-in hash; absent means this machine only.
    pub password: Option<Arc<PasswordAuth>>,
    /// config.yml as read at startup; every page reload reads it again.
    pub user_config: Option<ReadUserConfig>,
    /// The environment variables the server started with, before AUTH_PASSWORD left it: the
    /// settings those beat config.yml on, which the dialog names and cannot change.
    pub env: Env,
    /// The release version the binary reports.
    pub version: String,
    /// The project shells this process keeps.
    pub terminals: Arc<Terminals>,
    /// The folders a chat may work in.
    pub workspaces: Arc<Workspaces>,
    /// The live chats this process keeps.
    pub chats: Arc<Chats>,
    /// The harness rows the sidebar and Settings draw, in the person's order.
    pub harnesses: Vec<HarnessStatus>,
    /// The deterministic adapter tests drive; None when it was not selected.
    /// Every stand-in harness this server runs, by id. The suite drives two (`fake` and
    /// `fake-b`) so a cross-harness flow — a handoff, a second opinion — has somewhere to go;
    /// a server with one harness offers none of those actions, because it has nowhere to go.
    pub adapters: Vec<std::sync::Arc<dyn awui_harness::types::Adapter>>,
    /// The externally configured tools, so an isolated HTTP test can use its own gh and git.
    pub github: awui_core::github::Runner,
    /// State-folder backed delegated chat lifecycle, when app initialization supplies one.
    pub orchestration: Option<crate::orchestration::OrchestrationService>,
    /// Managed project checkouts and PR stacks; both use this same isolated runner.
    pub trees: std::sync::Arc<awui_core::worktrees::ManagedWorktrees>,
    pub stacks: std::sync::Arc<awui_core::stacks::PrStacks>,
    /// The one backend transport; tests inject a recording stub instead of any network call.
    pub normalizer_transport: Arc<dyn awui_harness::normalizer::service::NormalizerTransport>,
    pub log: Arc<dyn Fn(&str) + Send + Sync>,
}

struct Inner {
    options: AppOptions,
    terminals: Arc<Terminals>,
    remote_terminals: std::sync::Arc<std::sync::Mutex<crate::computers::remote_terms::RemoteTerminals>>,
    invites: InviteStore,
    guests: GuestStore,
    render_tokens:std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String,String>>>,
    pages: crate::pinned_pages::PinnedPages,
    boards: std::sync::Arc<Board>,
    prompts: SavedPrompts,
    security: Arc<Security>,
    compression: CompressionCache,
    /// Canonical workspace roots, resolved once at startup; a listing must not re-stat
    /// the roots on every request.
    canonical_roots: Vec<std::path::PathBuf>,
    build: String,
    pressure: SharedPressure,
    idempotency: Idempotency,
    session_marks: crate::session_marks::SessionMarks,
    /// Sessions whose interrupted runs wait for a person's explicit open.
    resume_intents: std::sync::Arc<crate::resume_intents::ResumeIntents>,
    /// Two seconds of reuse for the sidebar listing, cleared by any sidebar-visible change.
    sessions_cache: crate::sessions_cache::SessionsCache,
    search_texts: crate::session_discovery::SearchTexts,
    /// The adapters Settings may replace while idle; live chats hold their own Arc.
    adapters: std::sync::RwLock<Vec<std::sync::Arc<dyn awui_harness::types::Adapter>>>,
    /// The latest harness status rows: provisional at startup, then the background probe's.
    harness_rows: std::sync::RwLock<Vec<HarnessStatus>>,
    /// True once the initial harness probe settled (or when no probe is pending).
    harness_ready: tokio::sync::watch::Sender<bool>,
    /// When a probe last replaced rows that pages had already been given.
    harnesses_replaced: std::sync::RwLock<Option<std::time::Instant>>,
    /// When each harness was last asked again on its own; held through the asking, so callers share one answer.
    harness_asked: tokio::sync::Mutex<std::collections::HashMap<String, std::time::Instant>>,
    /// Agents being signed in to from the setup screens, and what each last said about it.
    setup_logins: crate::setup_routes::Logins,
    agent_statuses: crate::agent_status::AgentStatuses,
    review_threads: crate::review_threads::ReviewThreads,
    /// Saved review guides: navigation reads only the current PR head.
    pr_tours: awui_core::pr_tour::PrTours,
    /// The opt-in, native-session-owned PR watches and their repair records.
    pr_watches: Arc<awui_core::pr_watches::PrWatches>,
    /// Stop the one timer without making the AppState itself a timer-owned strong ref.
    pr_watch_stop: std::sync::Mutex<Option<tokio::sync::watch::Sender<bool>>>,
    reaper_stop: std::sync::Arc<std::sync::Mutex<Option<tokio::sync::watch::Sender<bool>>>>,
    /// Writers a summary handoff asked for, by the source chat's id: a Stop sets the flag
    /// and the waiting request answers 409 handoff_stopped.
    handoff_writers: std::sync::Mutex<std::collections::HashMap<String, Arc<std::sync::atomic::AtomicBool>>>,
    /// Hand-made session orders, by `harnessId:workspaceId`: the sidebar's Move up/down.
    session_orders: crate::session_order::SessionOrders,
    /// Sessions handed to a terminal, by the namespaced session id: the resume lock.
    handovers: crate::handover::Handovers,
    /// Where each handed-off chat came from, for its agent's handoff_read.
    fallback_offers: std::sync::Mutex<std::collections::HashMap<String, crate::fallbacks::Offer>>,
    handoff_grants: std::sync::Arc<crate::handoff_grants::HandoffGrants>,
    /// Which chat each continuation id names on this computer, for `handoff.source`.
    handoff_sources: std::sync::Arc<crate::handoff_source::HandoffSources>,
    /// Projects' icon picks, and what each folder holds (project_icons.rs).
    project_icons: crate::project_icons::ProjectIcons,
    /// The start screen's models per harness and project, kept across restarts (model_catalog.rs).
    model_catalog: crate::model_catalog::ModelCatalog,
    /// The Compare chart's scores (model_scores.rs).
    model_scores: crate::model_scores::ModelScores,
    /// Side chats' durable records (side_chats.rs).
    side_chats: crate::side_chats::SideChats,
    /// herdr's panes, when the integration is on: its socket, read quietly.
    herdr: Option<std::sync::Arc<crate::herdr::Herdr>>,
    /// The awui.yml versions a person trusted, in the state folder.
    project_config_trust: std::sync::Arc<awui_core::project_config::Trust>,
    /// Comparisons of agents in isolated worktrees (races.rs).
    races: crate::races::Races,
    /// One decision service shared across app Settings and every chat, with no keys exposed.
    normalizer: Arc<awui_harness::normalizer::service::NormalizerService>,
    /// One shared lifecycle store and live ChatHost for delegated ordinary chats.
    orchestration: crate::orchestration::ChatCredentials,
    /// Agent presets (atui's named harness + model + level bundles), written whole.
    presets: std::sync::Mutex<Vec<serde_json::Value>>,
    /// Recent notifications, subscription keys, and quota readings for the whole app.
    notifier: crate::notify::Notifier,
    /// In-memory attention tracking; visibility reports never enter the state folder.
    presence: crate::presence::Presence,
    limits: std::sync::Arc<crate::limits::Limits>,
    /// One process-owned history: a routine's session is hidden before and after settlement.
    routine_runs: crate::routines::SharedRoutineRuns,
    /// Slot ownership is shared by the timer, manual triggers, and webhook launches.
    routines: std::sync::Arc<tokio::sync::Mutex<crate::routines::Routines>>,
    /// A heartbeat prompts only the saved native session that scheduled it.
    heartbeats: std::sync::Arc<tokio::sync::Mutex<crate::routines::Heartbeats>>,
    opinions: crate::second_opinions::SecondOpinions,
    /// Linked computers are armed once by awui-serve after building the router.
    computers: std::sync::OnceLock<std::sync::Arc<crate::computers::Computers>>,
    /// The memory book's cross-request caches (project ids and parsed session files).
    book_shared: std::sync::Arc<awui_core::book::service::BookShared>,
    web: std::sync::Arc<crate::web_tools::WebTools>,
    capture: std::sync::Arc<crate::capture::CaptureQueue>,
}

/// The router's shared state.
#[derive(Clone)]
pub struct AppState {
    inner: Arc<Inner>,
}

/// Reads the current memory book service (config.yml's `memory.enabled` applies at each use).
pub type BookHook = std::sync::Arc<dyn Fn() -> awui_core::book::service::BookService + Send + Sync>;

/// The native session id after its harness prefix, for the capture digest tag.
fn short_native(session: &str, prefix: &str) -> Option<String> {
    Some(session.strip_prefix(prefix).unwrap_or(session).to_string())
}

/// The trust decision for the request being handled, and its headers.
#[derive(Clone, Debug)]
pub struct Trusted {
    pub trust: Trust,
    pub headers: HeaderMap,
}

impl AppState {
    pub fn new(
        options: AppOptions,
        invites: InviteStore,
        mut boards: Board,
        prompts: SavedPrompts,
    ) -> Self {
        let state_dir = options.config.state_dir.clone();
        let state_dir_for_recovery=state_dir.clone();
        let security = Arc::new(Security::new(SecurityOptions {
            port: options.config.port,
            allowed_hosts: options.config.allowed_hosts.clone(),
            allowed_tailscale_users: options.config.allowed_tailscale_users.clone(),
            secret: options.secret.clone(),
            password: options.password.clone(),
            lan_hosts: options.config.host.is_lan(),
            revoked_file: Some(options.config.state_dir.join("signed-out.json")),
        }));
        // The build names the bundle a page loaded: the disk shell wins, else the embedded one.
        let shell = options
            .web
            .disk_dir
            .as_ref()
            .and_then(|dir| std::fs::read_to_string(dir.join("index.html")).ok())
            .or_else(|| options.web.embedded_shell_text());
        let build = build_id_of(shell.as_deref());
        let guests = GuestStore::open(Some(guests_file_of(&options.config.state_dir)));
        let session_marks = crate::session_marks::SessionMarks::open(&options.config.state_dir);
        let resume_intents = std::sync::Arc::new(crate::resume_intents::ResumeIntents::open(&options.config.state_dir));
        if !crate::resume_intents::enabled(options.config.config_dir.as_deref()) { resume_intents.clear(); }
        let agent_statuses = crate::agent_status::AgentStatuses::open(&options.config.state_dir);
        let handovers = crate::handover::Handovers::open(&options.config.state_dir);
        let handoff_grants = std::sync::Arc::new(crate::handoff_grants::HandoffGrants::open(Some(&options.config.state_dir)));
        let handoff_sources = std::sync::Arc::new(crate::handoff_source::HandoffSources::open(Some(&options.config.state_dir)));
        let project_icons = crate::project_icons::ProjectIcons::open(&options.config.state_dir, &options.config.home);
        let side_chats = crate::side_chats::SideChats::open(&options.config.state_dir);
        let project_config_trust = std::sync::Arc::new(awui_core::project_config::Trust::open(&options.config.state_dir));
        let races = crate::races::Races::open(&options.config.state_dir);
        // The integration follows AWUI_HERDR (the launcher's own switch) then config.yml's
        // `herdr`; a herdr that is not running answers no panes, which is not an error.
        let herdr_on = match std::env::var("AWUI_HERDR") {
            Ok(value) => value != "0",
            Err(_) => options
                .user_config
                .as_ref()
                .and_then(|read| read.config.herdr)
                .unwrap_or(true),
        };
        let herdr = herdr_on.then(|| {
            let socket = crate::herdr::socket_path(
                std::env::var("HERDR_SOCKET_PATH").ok().as_deref(),
                None,
                &options.config.home,
            );
            std::sync::Arc::new(crate::herdr::Herdr::new(socket))
        });
        let reaper_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        // The reaper the reference starts in its manager: an idle chat with nobody reading it
        // is closed, so a long-lived server does not keep every chat it ever served. Only when
        // a runtime exists — a unit test that builds a state has nothing to schedule on.
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let config = options.config.clone();
            let weak = std::sync::Arc::downgrade(&options.chats);
            let (stop, mut stopping) = tokio::sync::watch::channel(false);
            if let Ok(mut held) = reaper_slot.lock() { *held = Some(stop); }
            handle.spawn(async move {
                let age_ms = (config.hibernate_after_minutes.max(0)) * 60_000;
                let cap = if config.hibernate_after_minutes > 0 { config.max_live_chats.max(0) } else { 0 };
                let early = if config.hibernate_after_minutes_explicit && config.hibernate_after_minutes > 0 {
                    Some((config.hibernate_after_minutes * 60_000).min(30 * 60_000))
                } else { None };
                loop {
                    tokio::select! {
                        _ = tokio::time::sleep(std::time::Duration::from_secs(60)) => {
                            let Some(chats) = weak.upgrade() else { break };
                            let _ = tokio::task::spawn_blocking(move || chats.sweep_idle(age_ms, cap, 30 * 60_000, early)).await;
                        }
                        _ = stopping.changed() => break,
                    }
                }
            });
        }
        let review_threads = crate::review_threads::ReviewThreads::open(&options.config.state_dir);
        let pr_tours = awui_core::pr_tour::PrTours::new(options.github.clone());
        let pr_watches = std::sync::Arc::new(awui_core::pr_watches::PrWatches::open(options.github.clone(), Some(&options.config.state_dir)));
        let terminals = options.terminals.clone();
        let loaded_presets = std::fs::read_to_string(options.config.state_dir.join("agent-presets.json"))
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .and_then(|value| value.get("presets").and_then(serde_json::Value::as_array).cloned())
            .unwrap_or_default();
        let chats = options.chats.clone();
        let normalizer = {
            let config_dir = options.config.config_dir.clone();
            let initial_config = options.user_config.clone();
            let env = options.env.clone();
            let home = options.config.home.clone();
            let cache_file = options.config.state_dir.join("normalizer-cache.json");
            Arc::new(awui_harness::normalizer::service::NormalizerService::new(
                Arc::new(move || {
                    let read = awui_core::user_config::read_user_config(config_dir.as_deref()).ok().flatten().or_else(|| initial_config.clone());
                    let file = read.map(|read| read.config.normalizer).flatten();
                    Some(awui_harness::normalizer::config::normalizer_config_of(file.as_ref(), &env))
                }),
                Arc::new(move || home.to_string_lossy().to_string()),
                options.normalizer_transport.clone(),
                Some(cache_file),
                Arc::new(awui_harness::normalizer::cache::DecisionCache::system_time),
            ))
        };
        chats.set_normalizer(normalizer.clone());
        let orchestration = options.orchestration.clone();
        let chats = options.chats.clone();
        boards.attach_chats(chats.clone());
        let render_tokens=std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::<String,String>::new()));
        let notifier = crate::notify::Notifier::open(&options.config.state_dir);
        let limits = std::sync::Arc::new(crate::limits::Limits::open(&options.config.state_dir));
        let routine_runs = std::sync::Arc::new(tokio::sync::Mutex::new(crate::routines::RoutineRuns::recovered(&options.config.state_dir)));
        // Unfinished runs failed once at application construction; ordinary reads never rewrite history.
        let state_dir=state_dir_for_recovery.clone();
        let routines = std::sync::Arc::new(tokio::sync::Mutex::new(crate::routines::Routines::open(&options.config.state_dir)));
        let heartbeats = std::sync::Arc::new(tokio::sync::Mutex::new(crate::routines::Heartbeats::open(&options.config.state_dir)));
        let mut initial_adapters = options.adapters.clone();
        for agent in &options.config.acp_agents {
            if !initial_adapters.iter().any(|adapter| adapter.id() == agent.id) {
                initial_adapters.push(Arc::new(awui_harness::acp::AcpAdapter::from_agent(agent, &options.config.home, &options.config.state_dir)));
            }
        }
        let canonical_roots: Vec<std::path::PathBuf> = options.config.workspace_roots.iter().filter_map(|root| awui_core::platform::real_path(root).ok()).collect();
        // The web tools: one lazy pi-web-access MCP child shared by every chat, config re-read per request.
        let web = std::sync::Arc::new(crate::web_tools::WebTools::new({
            let config_dir = options.config.config_dir.clone();
            let initial_config = options.user_config.clone().map(|read| read.config);
            let env = options.env.clone();
            let home = options.config.home.clone();
            let log = options.log.clone();
            crate::web_tools::WebToolsOptions {
                config: std::sync::Arc::new(move || {
                    awui_core::user_config::read_user_config(config_dir.as_deref()).ok().flatten().map(|read| read.config).or_else(|| initial_config.clone())
                }),
                env, home, log: Some(log), timeout_ms: None, init_timeout_ms: None, batch_timeout_ms: None,
            }
        }));
        // Automatic capture runs beside the book service: on each settled run, and once per project for old digests.
        let capture_shared = std::sync::Arc::new(awui_core::book::service::BookShared::default());
        let capture = crate::capture::CaptureQueue::new(crate::capture::CaptureQueueOptions {
            user_config: {
                let config_dir = options.config.config_dir.clone();
                let initial_config = options.user_config.clone().map(|read| read.config);
                std::sync::Arc::new(move || awui_core::user_config::read_user_config(config_dir.as_deref()).ok().flatten().map(|read| read.config).or_else(|| initial_config.clone()))
            },
            env: options.env.clone(),
            home: options.config.home.clone(),
            state_dir: options.config.state_dir.clone(),
            shared: capture_shared.clone(),
            timeout_ms: std::env::var("AWUI_CAPTURE_TIMEOUT_MS").ok().and_then(|value| value.parse().ok()),
            retry_delay_ms: std::env::var("AWUI_CAPTURE_RETRY_MS").ok().and_then(|value| value.parse().ok()),
            log: Some(options.log.clone()),
        });
        let harness_rows = options.harnesses.clone();
        let (harness_ready, _) = tokio::sync::watch::channel(true);
        let state = Self {
            inner: Arc::new(Inner {                options,
                adapters: std::sync::RwLock::new(initial_adapters),
                harness_rows: std::sync::RwLock::new(harness_rows),
                harness_ready,
                harnesses_replaced: Default::default(),
                harness_asked: Default::default(),
                setup_logins: Default::default(),
                normalizer,
            orchestration: crate::orchestration::ChatCredentials::new(orchestration),
                terminals,
                remote_terminals: Default::default(),
                invites,
                guests,
                render_tokens:render_tokens.clone(),
                pages:crate::pinned_pages::PinnedPages::open(Some(state_dir.join("pinned-pages.json"))),
                boards:std::sync::Arc::new(boards),
                prompts,
                security,
                compression: CompressionCache::new(),
                canonical_roots,
                build,
                pressure: SharedPressure::new(),
                idempotency: Idempotency::new(),
                session_marks,
                resume_intents,
                sessions_cache: crate::sessions_cache::SessionsCache::new(),
                search_texts: Default::default(),
                agent_statuses,
                review_threads,
                pr_tours,
                pr_watches,
                pr_watch_stop: std::sync::Mutex::new(None),
                reaper_stop: std::sync::Arc::clone(&reaper_slot),

                handoff_writers: std::sync::Mutex::new(std::collections::HashMap::new()),
                fallback_offers: std::sync::Mutex::new(std::collections::HashMap::new()),
                handoff_grants,
                handoff_sources,
                session_orders: crate::session_order::SessionOrders::open(&state_dir),
                model_catalog: crate::model_catalog::ModelCatalog::open(Some(state_dir.join("start-catalog.json"))),
                model_scores: crate::model_scores::ModelScores::open(&state_dir),
                handovers,
                project_icons,
                side_chats,
                herdr,
                project_config_trust,
                races,
                presets: std::sync::Mutex::new(loaded_presets),
                notifier,
                presence: crate::presence::Presence::default(),
                limits,
                routine_runs,
                routines,
                heartbeats,
                opinions: crate::second_opinions::SecondOpinions::open(&state_dir),
                computers: std::sync::OnceLock::new(),
                book_shared: capture_shared,
                web,
                capture,
            }),
        };
        state.ensure_pr_watch_polling();
        // The history is recovered already; only its write waits for the runtime. Swapping in a second read of the
        // file here lost any run a routine started in between.
        let recovered=state.routine_runs().clone();
        if let Ok(handle)=tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let _=recovered.lock().await.persist().await;
            });
        }
        state.install_chat_hooks();
        state.install_memory_hook();
        state.normalizer().set_asker(Arc::new(CardAsker(Arc::downgrade(&state.inner))));
        if let Some(service)=state.orchestration(){
            let hook_state=state.clone();
            let weak = Arc::downgrade(&state.inner);
            service.configure_targets(move || weak.upgrade().map(|inner| AppState { inner }));
            service.configure_memory(std::sync::Arc::new(move || crate::book_routes::book_service(&hook_state)));
            service.configure_web(state.inner.web.clone());
            service.configure_handoff_grants(state.inner.handoff_grants.clone());service.configure_operations(crate::operations::Operations{runner:state.github().clone(),trees:state.inner.options.trees.clone(),board:state.inner.boards.clone(),pr_watches:state.inner.pr_watches.clone(),wake_pr_watches:Arc::new({let inner=std::sync::Arc::downgrade(&state.inner);move||{if let Some(inner)=inner.upgrade(){AppState{inner}.pr_watch_signal();}}})});}
        state
    }


    /// A list read behind the sidebar's rows (`Adapter::sidebar_sessions`) that came back different makes every open
    /// sidebar read it again: without this the rows would land for the next request, which may never come.
    fn bind_listing(&self, adapter: &Arc<dyn awui_harness::types::Adapter>) {
        let inner = Arc::downgrade(&self.inner);
        adapter.bind_listing_changed(Arc::new(move || {
            let Some(inner) = inner.upgrade() else { return };
            let state = AppState { inner };
            // The cached answer goes first, so the read this event starts never meets it.
            state.invalidate_sessions();
            state.chats().announce_listing();
        }));
    }

    fn install_chat_hooks(&self) {
        let credentials = self.inner.orchestration.clone();
        // Every sidebar-visible write clears the listing cache: a chat's status, title,
        // session or disposal (the overview hook), a mark or order write, an icon pick.
        let invalidate = {
            let cache = self.sessions_cache().clone();
            std::sync::Arc::new(move || cache.invalidate())
        };
        self.chats().set_overview_hook(invalidate.clone());
        self.session_marks().set_on_change(invalidate.clone());
        self.agent_statuses().set_on_change(invalidate.clone());
        self.inner.session_orders.set_on_change(invalidate.clone());
        if let Some(service) = self.orchestration() { service.set_status_hook(invalidate); }
        for adapter in self.adapters() { self.bind_listing(&adapter); self.chats().install_adapter(adapter); }
        let opposite = self.inner.clone();
        // Server-owned work the idle cleanup must not take away: a handed-off session lock, a
        // fallback offer or summary writer in flight, and orchestration records still expecting this chat.
        {
            let inner = std::sync::Arc::downgrade(&opposite);
            self.chats().set_busy_hook(std::sync::Arc::new(move |chat| {
                let Some(inner) = inner.upgrade() else { return false };
                let state = AppState { inner };
                if let Some(session) = chat.session_id() && state.handovers().has(&session) { return true; }
                if state.inner.fallback_offers.lock().is_ok_and(|offers| offers.contains_key(&chat.chat_id)) { return true; }
                if state.inner.handoff_writers.lock().is_ok_and(|writers| writers.contains_key(&chat.chat_id)) { return true; }
                state.orchestration().is_some_and(|service| service.chat_busy(chat))
            }));
        }
        self.chats().set_lifecycle_hook(std::sync::Arc::new({ let inner = std::sync::Arc::downgrade(&opposite); move |chat, lifecycle| {
            let Some(inner) = inner.upgrade() else { return };
            let state = AppState { inner };
            let now = crate::security::now_ms();
            let wake = matches!(lifecycle, awui_harness::chats::ChatLifecycle::Asked(_) | awui_harness::chats::ChatLifecycle::Failed(_));
            match lifecycle {
                awui_harness::chats::ChatLifecycle::Started => {
                    if chat.side_id().is_some() || chat.bot_identity().is_some() || chat.is_hidden() { return; }
                    let Some(session) = chat.session_id() else { return };
                    // One memory update and one off-worker write, not three full-file rewrites.
                    state.session_marks().start_run(&session);
                }
                awui_harness::chats::ChatLifecycle::Asked(request) => {
                    if chat.bot_identity().is_some() && chat.side_id().is_none() { return; }
                    if state.presence().viewed(Some(&chat.chat_id), None, now) { return; }
                    if chat.side_id().is_none() && chat.is_hidden() { return; }
                    let Some(id) = request.get("id").and_then(Value::as_str).filter(|id| !id.is_empty()) else { return };
                    let title = if let Some(meta) = chat.side_meta() {
                        let parent = state.chats().list().into_iter().find(|candidate| candidate.session_id().as_deref() == Some(meta.parent_session_id.as_str())).map_or_else(|| "another chat".to_string(), |candidate| candidate.title());
                        format!("Side chat · {}", if parent.is_empty() { "another chat" } else { &parent })
                    } else { let title = chat.title(); if title.is_empty() { "New chat".to_string() } else { title } };
                    let approval = crate::notify::approval_answers(&request).map(|(approve, deny)| json!({"requestId":id,"approve":approve,"deny":deny}));
                    state.notifier().notify(crate::notify::NewNote { kind: "ask".to_string(), chat_id: chat.chat_id.clone(), room_id: None, session_id: chat.session_id(), title, body: request.get("title").and_then(Value::as_str).unwrap_or("An answer is needed").to_string(), approval }, None);
                }
                awui_harness::chats::ChatLifecycle::Done(_) | awui_harness::chats::ChatLifecycle::Failed(_) if chat.side_id().is_some() || chat.bot_identity().is_some() || chat.is_hidden() || chat.lineage().is_some() => return,
                lifecycle @ (awui_harness::chats::ChatLifecycle::Done(_) | awui_harness::chats::ChatLifecycle::Failed(_)) => {
                    if state.presence().viewed(Some(&chat.chat_id), None, now) { return; }
                    let kind = if matches!(lifecycle, awui_harness::chats::ChatLifecycle::Done(_)) { "done" } else { "error" };
                    let body = match lifecycle { awui_harness::chats::ChatLifecycle::Done(body) | awui_harness::chats::ChatLifecycle::Failed(body) => body, _ => unreachable!() };
                    let title = chat.title();
                    state.notifier().notify(crate::notify::NewNote::new(kind, &chat.chat_id, chat.session_id(), if title.is_empty() { "New chat" } else { &title }, body.as_deref().unwrap_or("Finished")), None);
                }
            }
            if wake && let Some(session) = chat.session_id() {
                let marks = state.session_marks().clone();
                tokio::task::spawn_blocking(move || marks.wake(&session));
            }
        } }));
        self.chats().set_limits_hook(Arc::new({ let inner = Arc::downgrade(&opposite); move |harness_id, account| {
            let Some(inner) = inner.upgrade() else { return };
            let state = AppState { inner };
            let name = state.adapter_for(harness_id).map(|adapter| adapter.display_name().to_string()).unwrap_or_else(|| harness_id.to_string());
            state.limits().report(&awui_harness::registry::own_limits(account, harness_id, &name));
        } }));
        self.chats().set_chain_hook(Arc::new({ let inner = Arc::downgrade(&opposite); move |chat| {
            let Some(inner) = inner.upgrade() else { return };
            tokio::spawn(advance_chain(AppState { inner }, chat.clone()));
        } }));
        self.chats().set_settled_hook(Arc::new({ let inner = Arc::downgrade(&opposite); move |chat| {
            let Some(inner) = inner.upgrade() else { return };
            tokio::spawn(crate::fallbacks::recover(AppState { inner }, chat.clone()));
        } }));
        // Memory capture: a run that settled from running (or stopping) to idle, never a refused prompt,
        // a Board, side or purpose chat; a delegated child and a routine's chat are captured.
        self.chats().add_settled_hook(Arc::new({ let inner = Arc::downgrade(&opposite); move |chat| {
            let Some(inner) = inner.upgrade() else { return };
            if chat.status() != awui_harness::chats::Status::Idle { return; }
            if chat.is_owned() || chat.side_id().is_some() || chat.has_purpose() { return; }
            let prefix = format!("{}:", chat.harness_id);
            let sid = chat.session_id().and_then(|session| short_native(&session, &prefix)).or_else(|| Some(chat.chat_id.clone()));
            let work = crate::capture::SettledWork {
                chat_id: chat.chat_id.clone(),
                cwd: chat.workspace.path.clone(),
                items: chat.items(),
                title: chat.title(),
                sid,
                secret_values: chat.secret_values(),
            };
            AppState { inner }.capture_queue().note_settled(work);
        } }));
        self.chats().set_structural_hook(std::sync::Arc::new({ let inner = std::sync::Arc::downgrade(&opposite); move |weak| {
            let (Some(chat), Some(inner)) = (weak.upgrade(), inner.upgrade()) else { return };
            if let Some(session) = chat.session_id()
                && let Some((_, native)) = session.split_once(':')
            {
                inner.handoff_grants.for_chat(&chat.chat_id, &chat.harness_id, Some(native));
            }
            let Some(meta) = chat.side_meta() else { return };
            let pending = chat.pending_requests().len();
            let status = if pending > 0 { "needs_attention" } else { match chat.status() { status if status.is_busy() => "running", awui_harness::chats::Status::Error => "error", _ => "done" } };
            let title = chat.title();
            let tool = chat.with_items(|items| items.iter().any(|item| item["kind"] == "tool")) && !meta.read_only;
            inner.side_chats.note(&meta.id, crate::side_chats::SideNote { status: Some(status), title: Some(&title), tool_activity: Some(tool), interrupted: Some(false) });
        } }));
        self.chats().set_chat_open_hook(std::sync::Arc::new(move |chat_id| credentials.register_chat(chat_id)));
        // True automatic removal sets the durable parked mark (never a child release under readers).
        {
            let marks_source = std::sync::Arc::downgrade(&opposite);
            self.chats().set_parked_hook(std::sync::Arc::new(move |chat| {
                let Some(inner) = marks_source.upgrade() else { return };
                let Some(session) = chat.session_id() else { return };
                let state = AppState { inner };
                let marks = state.session_marks().clone();
                tokio::spawn(async move {
                    marks.set_async(&session, &crate::session_marks::MarkChange { parked: Some(true), ..Default::default() }).await;
                });
            }));
        }
        let park_render = self.inner.render_tokens.clone();
        let park_orch = self.inner.orchestration.clone();
        self.chats().set_park_hook(std::sync::Arc::new(move |chat| {
            if let Ok(mut tokens) = park_render.lock() { tokens.retain(|_, owner| owner != &chat.chat_id); }
            if let Some(service) = park_orch.as_ref() { service.revoke_chat(&chat.chat_id); }
        }));
        // A closed chat relinquishes its live browser pages wherever the close came from:
        // the dispose route, the idle reaper, or an orchestrated close all land here.
        let dispose_inner = Arc::downgrade(&opposite);
        self.chats().set_dispose_hook(Arc::new(move |chat_id| {
            crate::render_browser::close_chat_pages(chat_id);
            if let Some(inner) = dispose_inner.upgrade() && let Ok(mut offers) = inner.fallback_offers.lock() {
                offers.remove(chat_id);
            }
        }));
        let render_tokens=self.inner.render_tokens.clone();
        let port=self.inner.options.config.port;
        let render_catalogue=self.inner.options.config.state_dir.join("render").join("tools.json");
        self.chats().set_render_env_hook(std::sync::Arc::new(move |chat_id| {
            let token=rand::random::<[u8;32]>().iter().map(|byte|format!("{byte:02x}")).collect::<String>();
            if let Ok(mut tokens)=render_tokens.lock(){tokens.insert(token.clone(),chat_id.to_string());}
            let mut env=vec![("AWUI_RENDER_TOKEN".into(),token),("AWUI_RENDER_URL".into(),format!("http://127.0.0.1:{port}/api/render"))];
            match crate::render_tools::write_catalogue(&render_catalogue) {
                Ok(())=>env.push(("AWUI_RENDER_TOOLS_FILE".into(),render_catalogue.to_string_lossy().into_owned())),
                Err(error)=>eprintln!("awui render catalogue: {error}"),
            }
            Some(env)
        }));
        let Some(launch) = self.inner.orchestration.as_ref().cloned() else { return };
        let delegate=launch.clone();
        self.chats().set_tool_env_hook(std::sync::Arc::new(move || {
            if !launch.enabled() { return None; }
            if let Err(error) = launch.write_catalogue() { eprintln!("awui orchestration catalogue: {error}"); }
            let (token, url) = launch.mint();
            Some(vec![("AWUI_ORCH_TOKEN".into(), token), ("AWUI_ORCH_URL".into(), url), ("AWUI_ORCH_TOOLS_FILE".into(), launch.catalogue_file().to_string_lossy().into_owned())])
        }));
        self.chats().set_delegate_hook(std::sync::Arc::new(move |parent, request| delegate.handle_delegate(parent, request)));
    }

    fn install_memory_hook(&self) {
        let inner = std::sync::Arc::downgrade(&self.inner);
        self.chats().set_memory_hook(std::sync::Arc::new({
            let inner = inner.clone();
            move || {
                let Some(inner) = inner.upgrade() else { return false };
                crate::book_routes::book_service(&AppState { inner }).enabled()
            }
        }));
        self.chats().set_kept_modes(std::sync::Arc::new(crate::session_modes::SessionModes::open(&self.config().state_dir)));
        self.chats().set_suggestions_hook(std::sync::Arc::new({
            let inner = inner.clone();
            move || inner.upgrade().is_some_and(|inner| {
                awui_core::user_config::read_user_config(AppState { inner }.config().config_dir.as_deref()).is_ok_and(|read| read.and_then(|read| read.config.prompt_suggestions) == Some(true))
            })
        }));
        // A chat's first prompt carries the book's matching notes; the book service is read at each send.
        self.chats().set_recall_hook(std::sync::Arc::new(move |chat, prompt| {
            let Some(inner) = inner.upgrade() else { return String::new() };
            let service = AppState { inner: inner.clone() };
            let book = crate::book_routes::book_service(&service);
            if !book.enabled() { return String::new(); }
            let prefix = format!("{}:", chat.harness_id);
            let native = chat.session_id();
            let native = native.as_deref().map(|session| session.strip_prefix(&prefix).unwrap_or(session));
            let project = book.project_for(&chat.workspace.path);
            let answer = book.recall_for(prompt, &awui_core::book::service::MemoryCaller { cwd: &chat.workspace.path, native_id: native });
            if !project.is_empty() { service.capture_queue().expire_once(&project); }
            answer
        }));
    }

    pub fn build(&self) -> &str { &self.inner.build }
    pub fn orchestration(&self) -> Option<&crate::orchestration::OrchestrationService> { self.inner.orchestration.as_ref() }
    pub fn web_tools(&self) -> &std::sync::Arc<crate::web_tools::WebTools> { &self.inner.web }
    pub fn capture_queue(&self) -> &std::sync::Arc<crate::capture::CaptureQueue> { &self.inner.capture }
    /// The build id: a short hash of the served index.html. "dev" when nothing is built.

    pub fn web(&self) -> &WebAssets {
        &self.inner.options.web
    }

    pub fn security(&self) -> &Arc<Security> {
        &self.inner.security
    }

    /// The environment the server started with (PI_MEMORY_DIR and other overrides).
    pub fn inner_env(&self) -> &awui_core::config::Env {
        &self.inner.options.env
    }

    pub fn config(&self) -> &ServerConfig {
        &self.inner.options.config
    }

    pub fn computers(&self) -> Option<&std::sync::Arc<crate::computers::Computers>> { self.inner.computers.get() }

    /// The memory book's cross-request state, shared by every service built for this server.
    pub fn book_shared(&self) -> std::sync::Arc<awui_core::book::service::BookShared> { self.inner.book_shared.clone() }

    pub fn set_computers(&self, computers: std::sync::Arc<crate::computers::Computers>) -> Result<(), String> { self.inner.computers.set(computers).map_err(|_| "linked computers were already armed".into()) }

    pub fn github(&self) -> &awui_core::github::Runner {
        &self.inner.options.github
    }
    pub fn pr_watches(&self) -> &Arc<awui_core::pr_watches::PrWatches> {
        &self.inner.pr_watches
    }

    /// Drive the production poll now, as the unit suite does rather than waiting 30 s.
    pub async fn tick_pr_watches_once(&self) {
        self.inner.pr_watches.tick_with(self.workspaces(), |watch, report| async move { deliver_watch(self, &watch, report).await }).await;
    }

    pub fn pr_watch_signal(&self) { self.stop_pr_watch_polling(); self.ensure_pr_watch_polling(); }
    fn ensure_pr_watch_polling(&self) {
        if self.inner.pr_watches.list(None).is_empty() {
            self.stop_pr_watch_polling();
            return;
        }
        let mut stop = match self.inner.pr_watch_stop.lock() {
            Ok(stop) => stop,
            Err(_) => return,
        };
        if stop.is_some() {
            return;
        }
        let Ok(handle) = tokio::runtime::Handle::try_current() else { return };
        let (tx, mut rx) = tokio::sync::watch::channel(false);
        let weak = std::sync::Arc::downgrade(&self.inner);
        handle.spawn(async move {
            loop {
                tokio::select! {
                    _ = tokio::time::sleep(std::time::Duration::from_millis(awui_core::pr_watches::PR_WATCH_INTERVAL_MS)) => {
                        let Some(inner) = weak.upgrade() else { break };
                        let state = AppState { inner };
                        state.tick_pr_watches_once().await;
                        if state.inner.pr_watches.list(None).is_empty() {
                            break;
                        }
                    }
                    changed = rx.changed() => {
                        if changed.is_err() || *rx.borrow() {
                            break;
                        }
                    }
                }
            }
        });
        *stop = Some(tx);
    }

    fn stop_pr_watch_polling(&self) {
        if let Ok(mut stop) = self.inner.pr_watch_stop.lock()
            && let Some(stop) = stop.take()
        {
            let _ = stop.send(true);
        }
    }

    pub fn trees(&self) -> &std::sync::Arc<awui_core::worktrees::ManagedWorktrees> { &self.inner.options.trees }
    pub fn stacks(&self) -> &std::sync::Arc<awui_core::stacks::PrStacks> { &self.inner.options.stacks }

    pub fn compression(&self) -> &CompressionCache {
        &self.inner.compression
    }

    /// The workspace roots as canonicalized at startup, for session listings.
    pub(crate) fn canonical_workspace_roots(&self) -> &[std::path::PathBuf] {
        &self.inner.canonical_roots
    }

    pub fn pressure(&self) -> &SharedPressure {
        &self.inner.pressure
    }

    /// What a search of saved sessions keeps of each one.
    pub fn search_texts(&self) -> &crate::session_discovery::SearchTexts {
        &self.inner.search_texts
    }

    /// The short-lived cache of `GET /api/sessions`; clear it on any change a row draws.
    pub fn sessions_cache(&self) -> &crate::sessions_cache::SessionsCache {
        &self.inner.sessions_cache
    }

    /// Make the next listing see a change no store hook announced (an icon pick, a handover).
    pub fn invalidate_sessions(&self) {
        self.inner.sessions_cache.invalidate();
    }

    pub fn idempotency(&self) -> &Idempotency {
        &self.inner.idempotency
    }

    /// Where each session sits: pinned, archived, settled, snoozed, and the inbox mark.
    pub fn session_marks(&self) -> &crate::session_marks::SessionMarks {
        &self.inner.session_marks
    }

    /// The bounded status line an agent sets for its own native session.
    pub fn agent_statuses(&self)->&crate::agent_status::AgentStatuses {&self.inner.agent_statuses}

    /// Comments pinned to a chat's diff lines, kept for every device.
    pub fn review_threads(&self) -> &crate::review_threads::ReviewThreads {
        &self.inner.review_threads
    }

    pub fn log(&self, message: &str) {
        (self.inner.options.log)(message);
    }

    pub(crate) fn agent_presets(&self) -> Vec<Value> {
        self.inner.presets.lock().map(|p| p.clone()).unwrap_or_default()
    }

    /// config.yml as it is now; a file broken since startup keeps the last good answer.
    pub fn user_config(&self) -> Option<ReadUserConfig> {
        let dir = self.inner.options.config.config_dir.as_deref();
        match awui_core::user_config::read_user_config(dir) {
            Ok(Some(read)) => Some(read),
            Ok(None) => None,
            Err(error) => {
                self.log(&format!("{error}"));
                self.inner.options.user_config.clone()
            }
        }
    }

    /// The theme a page boots with: config.yml's choice over theme.yml and the library.
    pub fn boot_theme(&self) -> BootTheme {
        let config = self.user_config();
        let choice = theme_choice(config.as_ref().map(|c| &c.config));
        let selected = config.as_ref().and_then(|c| c.config.theme_scheme.clone());
        let store = self.theme_store(selected);
        let info = store.get(&|m| self.log(m));
        boot_theme_of(choice.as_deref(), Some(&info))
    }

    /// The active scheme as `/api/theme` answers it.
    pub fn theme_info(&self) -> ThemeInfo {
        let config = self.user_config();
        let selected = config.as_ref().and_then(|c| c.config.theme_scheme.clone());
        self.theme_store(selected).get(&|m| self.log(m))
    }

    fn theme_store(&self, selected: Option<String>) -> ThemeStore {
        let config = self.config();
        let library = config
            .config_dir
            .as_ref()
            .map(|dir| dir.join(awui_core::user_config::THEMES_DIR));
        ThemeStore::new(
            config.theme_file.clone(),
            config.theme_file_explicit,
            library,
            selected,
        )
    }

    /// The request's grants: None for full access (this machine, or a password session
    /// with no invitation), else the invitation's allow list (empty once revoked).
    pub fn grants(&self, trusted: &Trusted) -> Option<Vec<String>> {
        if trusted.trust.local {
            return None;
        }
        let session =
            self.security()
                .session(&trusted.headers, &trusted.trust.authority, now_millis())?;
        session.invite.map(|id| self.inner.invites.grants_of(&id))
    }

    pub fn invites(&self) -> &InviteStore {
        &self.inner.invites
    }

    pub fn guests(&self) -> &GuestStore {
        &self.inner.guests
    }
    pub fn pages(&self) -> &crate::pinned_pages::PinnedPages {
        &self.inner.pages
    }

    pub fn boards(&self) -> &Board {
        &self.inner.boards
    }

    pub fn prompts(&self) -> &SavedPrompts {
        &self.inner.prompts
    }

    /// Sessions handed to a terminal, by the namespaced session id.
    pub fn handovers(&self) -> &crate::handover::Handovers {
        &self.inner.handovers
    }
    /// Where each handed-off chat came from, for its agent's handoff_read.
    pub fn handoff_grants(&self) -> &crate::handoff_grants::HandoffGrants {
        &self.inner.handoff_grants
    }
    /// Which chat each continuation id names on this computer, for `handoff.source`.
    pub fn handoff_sources(&self) -> &crate::handoff_source::HandoffSources {
        &self.inner.handoff_sources
    }

    /// Projects' icon picks and their detection cache.
    pub fn project_icons(&self) -> &crate::project_icons::ProjectIcons {
        &self.inner.project_icons
    }

    /// Side chats' durable records.
    pub fn side_chats(&self) -> &crate::side_chats::SideChats {
        &self.inner.side_chats
    }

    /// herdr's panes, when the integration is on.
    pub fn herdr(&self) -> Option<&std::sync::Arc<crate::herdr::Herdr>> {
        self.inner.herdr.as_ref()
    }

    /// The awui.yml versions a person trusted.
    pub fn project_config_trust(&self) -> &awui_core::project_config::Trust {
        &self.inner.project_config_trust
    }

    /// The comparisons of agents in isolated worktrees.
    pub fn races(&self) -> &crate::races::Races {
        &self.inner.races
    }

    pub fn workspaces(&self) -> &Arc<Workspaces> {
        &self.inner.options.workspaces
    }

    /// Settings' Test and the running status share their service with live chat decisions.
    pub fn normalizer(&self) -> &Arc<awui_harness::normalizer::service::NormalizerService> {
        &self.inner.normalizer
    }

    pub fn opinions(&self) -> &crate::second_opinions::SecondOpinions { &self.inner.opinions }

    pub fn chats(&self) -> &Arc<Chats> {
        &self.inner.options.chats
    }

    /// The one store shared with shutdown recording and explicit chat opens.
    pub fn resume_intents(&self) -> &std::sync::Arc<crate::resume_intents::ResumeIntents> {
        &self.inner.resume_intents
    }

    /// The hand-made session orders, as `GET /api/sessions` reports them.
    pub fn session_orders(&self) -> serde_json::Value {
        self.inner.session_orders.all()
    }

    /// The target's saved launch environment. Secrets are passed only to the PTY child, never logged.
    pub(crate) fn launch_environment(&self) -> (Option<String>, Option<String>) {
        let env = &self.inner.options.env;
        (env.non_empty("SHELL").map(str::to_string), env.non_empty("HOME").map(str::to_string))
    }
    pub(crate) fn remote_terminals(&self) -> &std::sync::Arc<std::sync::Mutex<crate::computers::remote_terms::RemoteTerminals>> { &self.inner.remote_terminals }
    pub fn terminals(&self) -> &Arc<Terminals> {
        &self.inner.terminals
    }

    pub fn harnesses(&self) -> Vec<HarnessStatus> {
        let adapters = self.adapters();
        let rows = self.inner.harness_rows.read().map(|rows| rows.clone()).unwrap_or_default();
        adapters.iter().map(|adapter| rows.iter().find(|row| row.id == adapter.id()).cloned().unwrap_or_else(|| adapter.provisional_status())).collect()
    }

    /// Replace the cached status rows after a background probe settles. A page that was already answered from the
    /// saved rows reads them once, so a harness that has since gone, or come back, is announced to it.
    pub fn set_harnesses(&self, rows: Vec<HarnessStatus>) {
        let served = *self.inner.harness_ready.borrow();
        let changed = self.inner.harness_rows.write().is_ok_and(|mut held| { let changed = *held != rows; *held = rows; changed });
        self.inner.harness_ready.send_replace(true);
        if served && changed {
            if let Ok(mut at) = self.inner.harnesses_replaced.write() { *at = Some(std::time::Instant::now()); }
            self.chats().announce_harnesses();
        }
    }

    /// Whether the rows were replaced so recently that a page may have read the old ones just before its overview
    /// stream opened, and so missed the event.
    fn harnesses_just_replaced(&self) -> bool {
        self.inner.harnesses_replaced.read().is_ok_and(|at| at.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(60)))
    }

    /// A harness's status for work about to start on it. A kept "no" is believed only after asking again: what was
    /// wrong at startup (a gateway down, a CLI not installed yet) may since be right, and nothing else would notice.
    pub async fn harness_now(&self, id: &str) -> Option<HarnessStatus> {
        let row = self.harnesses().into_iter().find(|row| row.id == id)?;
        if row.available { return Some(row); }
        self.recheck_harness(id, false).await
    }

    pub(crate) fn setup_logins(&self) -> &crate::setup_routes::Logins { &self.inner.setup_logins }

    /// Ask one harness again and keep its answer. Unforced, at most every five seconds, so a broken one is not
    /// spawned per request.
    async fn recheck_harness(&self, id: &str, force: bool) -> Option<HarnessStatus> {
        const RECHECK: std::time::Duration = std::time::Duration::from_secs(5);
        let mut asked = self.inner.harness_asked.lock().await;
        let row = self.harnesses().into_iter().find(|row| row.id == id)?;
        if !force && (row.available || asked.get(id).is_some_and(|at| at.elapsed() < RECHECK)) { return Some(row); }
        let Some(adapter) = self.adapter_for(id) else { return Some(row) };
        let Ok(mut fresh) = tokio::task::spawn_blocking(move || adapter.discover()).await else { return Some(row) };
        asked.insert(id.to_string(), std::time::Instant::now());
        // The kept row carries the name and accent its place in the list gave it.
        fresh.display_name = row.display_name;
        fresh.accent = row.accent;
        let changed = self.inner.harness_rows.write().is_ok_and(|mut rows| rows.iter_mut().find(|held| held.id == id).is_some_and(|held| {
            let changed = *held != fresh; *held = fresh.clone(); changed
        }));
        if changed {
            if let Ok(mut at) = self.inner.harnesses_replaced.write() { *at = Some(std::time::Instant::now()); }
            self.chats().announce_harnesses();
        }
        Some(fresh)
    }

    /// Mark the initial status probe pending so status-sensitive routes wait for its rows.
    pub fn begin_harness_refresh(&self) { self.inner.harness_ready.send_replace(false); }

    /// The harness rows, awaiting the initial probe when it has not settled yet.
    pub async fn harnesses_settled(&self) -> Vec<HarnessStatus> {
        let mut ready = self.inner.harness_ready.subscribe();
        while !*ready.borrow() {
            if ready.changed().await.is_err() { break; }
        }
        self.harnesses()
    }

    /// The harness a route names, when this server runs one by that id.
    pub fn adapter_for(&self, id: &str) -> Option<std::sync::Arc<dyn awui_harness::types::Adapter>> {
        self.inner.adapters.read().ok()?.iter().find(|adapter| adapter.id() == id).cloned()
    }

    /// The first harness: every route that names none uses it.
    pub fn adapter(&self) -> Option<std::sync::Arc<dyn awui_harness::types::Adapter>> {
        let saved = self.user_config().map(|read| read.config).unwrap_or_default();
        self.inner.adapters.read().ok()?.iter()
            .min_by_key(|adapter| saved.harness_order.iter().position(|id| id == adapter.id()).unwrap_or(usize::MAX))
            .filter(|adapter| !saved.harnesses_off.iter().any(|id| id == adapter.id())).cloned()
    }

    /// Every harness this server runs.
    pub fn adapters(&self) -> Vec<std::sync::Arc<dyn awui_harness::types::Adapter>> {
        self.inner.adapters.read().map(|adapters| adapters.clone()).unwrap_or_default()
    }

    /// The harnesses worth asking for a model list before anyone looks: installed, and on in Settings.
    pub fn catalog_adapters(&self) -> Vec<std::sync::Arc<dyn awui_harness::types::Adapter>> {
        let off = self.user_config().map(|read| read.config.harnesses_off).unwrap_or_default();
        let unavailable = self.harnesses().into_iter().filter(|status| !status.available).map(|status| status.id).collect::<Vec<_>>();
        self.adapters().into_iter()
            .filter(|adapter| !off.iter().any(|id| id == adapter.id()) && !unavailable.iter().any(|id| id == adapter.id()))
            .collect()
    }

    /// The kept model lists, for what a linked computer is told of them.
    pub(crate) fn model_catalog(&self) -> &crate::model_catalog::ModelCatalog { &self.inner.model_catalog }

    /// Bring the kept model lists up to date behind startup (model_catalog.rs).
    pub fn warm_model_catalog(&self) { self.inner.model_catalog.warm_saved(self.catalog_adapters()) }

    /// A saved ACP list replaces idle adapters only; live chats never lose their writer.
    pub fn sync_acp_agents(&self, saved: &[awui_core::user_config::AcpAgentDef]) -> Vec<String> {
        let mut adapters = self.adapters();
        let pending = crate::settings_runtime::sync_acp_agents(self.config(), &mut adapters, saved);
        for adapter in &adapters { adapter.bind_state_dir(&self.config().state_dir); self.bind_listing(adapter); }
        if let Ok(mut current) = self.inner.adapters.write() { *current = adapters; }
        pending
    }

    pub fn notifier(&self) -> &crate::notify::Notifier { &self.inner.notifier }
    pub fn presence(&self) -> &crate::presence::Presence { &self.inner.presence }
    pub fn limits(&self) -> &std::sync::Arc<crate::limits::Limits> { &self.inner.limits }

    pub fn routines(&self)->&std::sync::Arc<tokio::sync::Mutex<crate::routines::Routines>> { &self.inner.routines }
    pub fn routine_runs(&self)->&crate::routines::SharedRoutineRuns { &self.inner.routine_runs }
    pub fn heartbeats(&self)->&std::sync::Arc<tokio::sync::Mutex<crate::routines::Heartbeats>> { &self.inner.heartbeats }
    pub fn version(&self) -> &str {
        &self.inner.options.version
    }

    /// Whether this request would pass the gate: not a guest link, and local or signed in.
    pub fn signed_in(&self, trust: &Trust, headers: &HeaderMap) -> bool {
        if self
            .security()
            .guest_browser_key(headers, &trust.authority)
            .is_some()
        {
            return false;
        }
        trust.local
            || self
                .security()
                .has_session(headers, &trust.authority, now_millis())
    }
}

impl WebAssets {
    /// The shell the binary carries, for the build id when nothing is built on disk.
    fn embedded_shell_text(&self) -> Option<String> {
        self.embedded_file("/index.html")
            .and_then(|f| String::from_utf8(f.bytes.to_vec()).ok())
    }
}

/// The whole server: the router and the state behind it (the binary samples the
/// machine's pressure through that state). An empty embedded list means the folder
/// on disk is the only copy of the web app.
pub fn build_app(
    options: AppOptions,
    invites: InviteStore,
    boards: Board,
    prompts: SavedPrompts,
) -> (Router, AppState) {
    let state = AppState::new(options, invites, boards, prompts);
    // Roles, shared profiles and presets are agents now (`agents.rs`): what the older stores still hold is folded in once.
    if let Some(read) = state.user_config() {
        let start = state.inner.options.adapters.first().map(|adapter| adapter.id().to_string()).unwrap_or_else(|| "pi".into());
        let roles = read.config.orchestration.as_ref().map(|orch| orch.delegation_roles()).unwrap_or_default();
        crate::agents::import_legacy(&state.boards(), &roles, &read.config.agent_profiles, &state.agent_presets(), &start);
    } else {
        crate::agents::import_legacy(&state.boards(), &[], &[], &state.agent_presets(), "pi");
    }
    // A side chat's card is derived from its live child (a run, a pending question): the
    // parents' lists are re-read on a short clock, so a rail never says Running while the
    // child waits on the person, and a settle reaches the rail without a reload.
    if tokio::runtime::Handle::try_current().is_ok() {
        let warming = state.clone();
        tokio::spawn(async move {
            // After the first page has loaded: each ask is a harness starting.
            tokio::time::sleep(std::time::Duration::from_secs(4)).await;
            warming.warm_model_catalog();
        });
        let refresher = state.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                for parent in refresher.side_chats().parent_sessions() {
                    refresh_side_chats(&refresher, &parent);
                }
                // A closed stream drops out of the count without an event: the header's
                // device count is corrected on the same clock, so it can go back to one.
                for chat in refresher.chats().list() {
                    chat.note_viewers();
                }
            }
        });
    }
    let api = Router::new()
        .route("/api/health", get(health))
        .route("/api/login", post(login))
        .route("/api/logout", post(logout))
        .route("/api/bootstrap", get(bootstrap))
        .route("/api/voice/transcribe", post(crate::voice::transcribe))
        .route("/api/voice/speak", post(crate::voice::speak))
        .route("/api/invites", get(list_invites).post(create_invite))
        .route(
            "/api/invites/{id}",
            axum::routing::patch(update_invite).delete(remove_invite),
        )
        .route("/api/sessions/marks", post(set_session_mark))
        .route("/api/sessions/marks/bulk", post(set_session_marks))
        .route("/api/settings", get(get_settings).put(put_settings))
        .route("/api/bots", get(list_bots).post(create_bot))
        .merge(crate::memory_routes::routes())
        .merge(crate::shelf::routes())
        .merge(crate::book_routes::routes())
        .route(
            "/api/bots/{id}",
            axum::routing::patch(patch_bot).delete(delete_bot),
        )
        .route("/api/bots/{id}/revisions", get(bot_revisions))
        .route("/api/bots/{id}/revisions/{revision}/restore", post(restore_bot))
        .route("/api/team-pages/{kind}/{ownerId}", get(crate::page_routes::list))
        .route("/api/pages", post(crate::page_routes::pin))
        .route("/api/pages/{kind}/{ownerId}/{renderId}", axum::routing::delete(crate::page_routes::unpin))
        .route("/api/pages/{kind}/{ownerId}/document/{renderId}", get(crate::page_routes::document))
        .route("/api/pages/{kind}/{ownerId}/document/{renderId}/preview", post(crate::render_routes::pinned_preview))
        .route("/api/pages/{kind}/{ownerId}/{renderId}/guests", post(crate::page_routes::create_guest))
        .route("/api/pages/{kind}/{ownerId}/{renderId}/guests/{guestId}", axum::routing::delete(crate::page_routes::revoke_guest))
        .route("/api/page-guest/redeem", post(crate::page_routes::redeem))
        .route("/api/page-guest", get(crate::page_routes::guest))
        .route("/api/page-guest/document/{renderId}", get(crate::page_routes::guest_document))
        .route("/api/chats/{id}/html-render/{renderId}", get(crate::page_routes::chat_document))
        .route("/api/chats/{id}/html-render/{renderId}/preview", post(crate::render_routes::preview))
        .route("/api/rooms", get(list_rooms).post(create_room))
        .route("/api/rooms/{id}", get(get_room).patch(patch_room))
        .route("/api/rooms/{id}/usage", get(room_usage))
        .route("/api/rooms/{id}/messages", post(post_room_message))
        .route("/api/rooms/{id}/requests/{requestId}", post(answer_room_request))
        .route("/api/rooms/{id}/requests/{requestId}/form", get(room_form_document))
        .route("/api/rooms/{id}/requests/{requestId}/answer", post(answer_room_request))
        .route("/api/rooms/{id}/events", get(room_events))
        .route("/api/rooms/{id}/history", get(room_history))
        .route("/api/rooms/{id}/export", get(room_export))
        .route("/api/rooms/{id}/stop", post(room_stop))
        .route("/api/rooms/{id}/queue/{turnId}", axum::routing::delete(room_cancel_queued))
        .route("/api/rooms/{id}/members", post(room_add_member))
        .route("/api/rooms/{id}/members/{memberId}", axum::routing::delete(room_remove_member).patch(patch_room_member))
        .route("/api/rooms/{id}/members/{memberId}/reset", post(room_reset_member))
        .route("/api/workspaces/{id}/files", get(workspace_files))
        .route("/api/workspaces/{id}/file", get(workspace_file))
        .route("/api/workspaces/{id}/search", get(workspace_search))
        .route("/api/workspaces/{id}/upload", post(workspace_upload))
        .route("/api/workspaces/{id}/direnv-allow", post(direnv_allow))
        .route(
            "/api/workspaces/{id}/icon",
            axum::routing::delete(delete_icon).put(put_icon),
        )
        .route("/api/workspaces/{id}/project-config", get(project_config))
        .route("/api/workspaces/{id}/project-config/trust", post(trust_project_config))
        .route("/api/workspaces/{id}/project-skills", get(project_skills))
        .route("/api/workspaces/{id}/logo", get(workspace_logo))
        .route("/api/workspaces/{id}/media", get(workspace_media))
        .route("/api/workspaces/{id}/pr-tour", get(pr_tour))
        .route("/api/chats/{id}/pr-draft", post(pr_draft))
        .route("/api/chats/{id}/pr-watches", get(pr_watches))
        .route("/api/chats/{id}/pr-watch", post(pr_watch).delete(pr_unwatch))
        .route("/api/workspaces/{id}/pr-repair", post(pr_repair))
        .route("/api/workspaces/{id}/worktrees", get(worktrees).post(create_worktree))
        .route(
            "/api/workspaces/{id}/worktrees/{treeId}",
            axum::routing::delete(worktree_delete),
        )
        .route(
            "/api/workspaces/{id}/worktrees/{treeId}/archive",
            post(worktree_archive),
        )
        .route(
            "/api/workspaces/{id}/worktrees/{treeId}/setup",
            post(worktree_setup),
        )
        .route("/api/workspaces/{id}/github", get(github_status))
        .route("/api/workspaces/{id}/github/checks", get(github_checks))
        .route("/api/workspaces/{id}/github/pr", get(github_pr))
        .route("/api/workspaces/{id}/pr-stack", get(pr_stack))
        .route(
            "/api/workspaces/{id}/pr-stack/{stackId}",
            axum::routing::delete(pr_stack_delete),
        )
        .route("/api/chats/{id}/git", get(chat_git))
        .route("/api/chats/{id}/git/diff", get(chat_git_diff))
        .route("/api/chats/link/{key}", get(chat_link))
        .route("/api/harnesses/{id}/status", get(harness_status))
        .route("/api/harnesses/{id}/models", get(harness_models))
        .route("/api/model-scores", get(model_scores))
        .route("/api/harnesses/{id}/sessions", get(crate::session_discovery::harness_sessions))
        .route("/api/harnesses/{id}/check", post(harness_check))
        .merge(crate::setup_routes::routes())
        .merge(crate::harness_marks::routes())
        .merge(crate::harness_marks::acp_routes())
        .route("/api/awui/settings", get(awui_settings).put(awui_settings))
        .route("/api/mcp/inventory", get(mcp_inventory))
        .route("/api/devices", get(devices))
        .route("/api/sessions/search", get(crate::session_discovery::sessions_search))
        .route("/api/sessions/browse", get(crate::session_discovery::sessions_browse))
        .route("/api/sessions/preview", get(crate::session_discovery::sessions_preview))
        .route("/api/sessions/resume-command", get(sessions_resume_command))
        .route("/api/sessions/handover", post(sessions_handover))
        .route("/api/sessions/reclaim", post(sessions_reclaim))
        .route("/api/prompts", get(list_prompts).post(create_prompt))
        .route("/api/prompts/{id}", axum::routing::delete(delete_prompt))
        .merge(crate::theme_routes::routes())
        .route("/api/usage", get(usage))
        .route("/api/limits", get(limits))
        .route("/api/orchestration/prompts", get(crate::orchestration_routes::prompts))
        .route("/api/orchestration/tools", get(crate::orchestration_routes::tools))
        .route("/api/orchestration/call", post(crate::orchestration_routes::call))
        .route("/api/orchestration/mcp", post(crate::orchestration_routes::mcp).get(crate::orchestration_routes::mcp_no_stream).delete(crate::orchestration_routes::mcp_no_stream))
        .route("/api/compare", post(compare_agents))
        .route("/api/races", get(list_races))
        .route("/api/races/{id}", get(get_race))
        .route(
            "/api/races/{id}/members/{chatId}/diff",
            get(race_member_diff),
        )
        .route("/api/push/key", get(push_key))
        .route("/api/push/subscribe", post(push_subscribe))
        .route("/api/push/unsubscribe", post(push_unsubscribe))
        .route("/api/push/test", post(push_test))
        .route("/api/settings/restart", post(restart))
        .route("/api/settings/normalizer/test", post(normalizer_test))

        .route("/api/overview/events", get(overview_events))
        .route("/api/settings/acp/detect", post(acp_detect))
        .route("/api/settings/acp/registry", get(acp_registry))
        .route(
            "/api/settings/acp/registry/icons/{file}",
            get(acp_registry_icon),
        )
        .route("/api/herdr/focus", post(herdr_focus))
        .route("/api/chats/{id}/git/stage", post(git_stage))
        .route("/api/chats/{id}/git/unstage", post(git_unstage))
        .route("/api/chats/{id}/git/commit", post(git_commit))
        .route("/api/chats/{id}/tasks/{taskId}/review", get(crate::orchestration_routes::review_check).post(crate::orchestration_routes::review_decide))
        .route("/api/chats/{id}/tasks/{taskId}/review/diff",get(crate::orchestration_routes::review_diff))
        .route("/api/chats/{id}/tasks/{taskId}/review/cleanup",post(crate::orchestration_routes::review_cleanup))
        .route("/api/chats/{id}/tasks/{taskId}/unreview",post(crate::orchestration_routes::unreview))
        .route("/api/chats/{id}/tasks/{taskId}/cancel", post(crate::orchestration_routes::cancel_task))
        .route("/api/chats/{id}/tasks", get(crate::orchestration_routes::list_tasks))
        .route("/api/races/{id}/winner", post(race_winner))
        .route("/api/races/{id}/cleanup", post(race_cleanup))
        .route("/api/workspaces/{id}/github/push", post(github_push))
        .route("/api/workspaces/{id}/github/pr", post(github_pr_open))
        .route("/api/workspaces/{id}/pr-stack", post(pr_stack_create))
        .route(
            "/api/workspaces/{id}/pr-stack/{stackId}/merge",
            post(pr_stack_merge),
        )
        .route(
            "/api/workspaces/{id}/worktrees/checkout-pr",
            post(worktree_checkout_pr),
        )
        .route("/api/harnesses", get(list_harnesses))
        .route("/api/sessions", get(list_sessions))
        .route("/api/workspaces/browse", get(browse_workspaces))
        .route("/api/workspaces/open", post(open_workspace))
        .route("/api/chats", post(create_chat))
        .route("/api/chats/resume", post(resume_chat))
        .route("/api/chats/{id}/side", get(list_side_chats).post(open_side_chat).delete(discard_side_self))
        .route("/api/chats/{id}/side/{sideId}", axum::routing::delete(discard_side_chat))
        .route(
            "/api/chats/{id}/review-threads",
            get(list_review_threads).post(create_review_thread),
        )
        .route(
            "/api/chats/{id}/review-threads/{threadId}",
            axum::routing::delete(delete_review_thread),
        )
        .route(
            "/api/chats/{id}/review-threads/{threadId}/notes",
            post(add_review_note),
        )
        .route(
            "/api/chats/{id}/review-threads/{threadId}/status",
            post(set_review_status),
        )
        .route("/api/chats/{id}/review-threads/reanchor", post(reanchor_review_threads))
        .route("/api/chats/{id}/review-threads/send", post(send_review_threads))
        .route("/api/images/{cid}/{id}", get(crate::computers::remote_chats::image))
        .route("/api/images/{id}", get(image))
        .route(
            "/api/chats/{id}/handoff",
            post(handoff_chat).delete(cancel_handoff),
        )
        .route("/api/chats/{id}/requests/{requestId}", post(crate::computers::remote_chats::answer_request))
        .route("/api/chats/{id}/requests/{requestId}/form", get(chat_form_document))
        .route("/api/chats/{id}/config", axum::routing::patch(crate::computers::remote_chats::patch_chat_config))
        .route("/api/chats/{id}/queue", axum::routing::put(crate::computers::remote_chats::change_chat_queue))
        .route("/api/chats/{id}/rename", post(crate::computers::remote_chats::rename_chat))
        .route("/api/chats/{id}/run", post(run_block))
        .route("/api/sessions/order", post(set_session_order))
        .route("/api/presets", get(list_presets).put(replace_presets))
        .route("/api/chats/{id}/chain", axum::routing::put(set_chain))
        .route("/api/chats/{id}/compact", post(compact_chat))
        .route("/api/chats/{id}/rewind", post(rewind_chat))
        .route("/api/chats/{id}/tools/{toolId}/agents/{runId}", get(subagent_transcript))
        .route("/api/chats/{id}/earlier", get(earlier_conversation))
        .route("/api/chats/{id}/restart", axum::routing::post(restart_chat))
        .route("/api/chats/{id}/rotate", axum::routing::post(rotate_chat))
        .route("/api/chats/{id}/plans", get(crate::orchestration_routes::get_plan).post(crate::orchestration_routes::save_plan))
        .route("/api/chats/{id}/plans/{action}", post(crate::orchestration_routes::act_plan))
        .route("/api/chats/{id}/models/refresh", axum::routing::post(chat_models_refresh))
        .route("/api/chats/{id}/commands", get(chat_commands))
        .route("/api/chats/{id}/accounts", get(crate::chat_features::accounts))
        .route("/api/chats/{id}/account", post(crate::chat_features::pin_account))
        .route("/api/chats/{id}/second-opinion", get(crate::chat_features::list_opinions).post(crate::chat_features::create_opinion))
        .route("/api/chats/{id}/checkpoints", get(chat_checkpoints))
        .route("/api/chats/{id}/checkpoints/compare", get(chat_checkpoints_compare))
        .route("/api/chats/{id}/checkpoints/{turn}", get(chat_checkpoint_preview))
        .route("/api/chats/{id}/checkpoints/{turn}/restore", axum::routing::post(chat_checkpoint_restore))
        .route("/api/chats/{id}/checkpoints/put-back", axum::routing::post(chat_checkpoint_put_back))
        .route("/api/chats/{id}/pastes", post(create_paste))
        .route("/api/chats/{id}/pastes/{pasteId}", axum::routing::delete(delete_paste))
        .route("/api/chats/{id}/attribution", get(chat_attribution))
        .route("/api/chats/{id}", get(crate::computers::remote_chats::get))
        .route("/api/chats/{id}/events", get(chat_events))
        .route("/api/presence", post(presence))
        .route("/api/render", post(render_document))
        .route("/api/render/action", post(crate::render_routes::action))
        .route("/api/render/call", post(crate::render_call::call))
        .route("/api/render/tools", get(crate::render_call::tools))
        .route("/api/render/{id}", post(render_document))
        .route("/api/chats/{id}/messages", post(crate::computers::remote_chats::send_message))
        .route("/api/chats/{id}/fork",post(fork_chat))
        .route("/api/chats/{id}/branches",get(chat_branches))
        .route("/api/chats/{id}/branch",post(fork_branch))
        .route("/api/workspaces/{id}/terminal", post(create_terminal))
        .route(
            "/api/workspaces/{id}/terminal/{termId}/write",
            post(terminal_write),
        )
        .route(
            "/api/workspaces/{id}/terminal/{termId}/resize",
            post(terminal_resize),
        )
        .route(
            "/api/workspaces/{id}/terminal/{termId}/events",
            get(terminal_events),
        )
        .route(
            "/api/workspaces/{id}/terminal/{termId}",
            axum::routing::delete(close_terminal),
        )
        .route("/api/chats/{id}/abort", post(crate::computers::remote_chats::abort_chat))
        .route("/api/chats/{id}/continue-at", post(continue_at_chat))
        .route("/api/chats/{id}/fallback", post(answer_fallback))
        .route("/api/chats/{id}/dispose", post(dispose_chat))
        .route("/api/guests/redeem", post(redeem_guest))
        .route(
            "/api/guests/{harnessId}/{nativeId}",
            get(list_guests).post(create_guest),
        )
        .route(
            "/api/guests/{id}/messages/{messageId}/send",
            post(send_guest_message),
        )
        .route(
            "/api/guests/{id}/messages/{messageId}/dismiss",
            post(dismiss_guest_message),
        )
        .route("/api/guests/{id}", axum::routing::delete(revoke_guest))
        .route("/api/guest", get(guest_view))
        .route("/api/guest/history", get(guest_history_route))
        .route("/api/guest/messages", post(offer_guest_message))
        .route("/api/theme", get(api_theme))
        .route("/theme.css", get(theme_css))
        // Each area's own routes: they state their grants, shapes, and refusals.
        .merge(crate::routines::routes())
        .merge(crate::notify::routes())
        .merge(crate::computers::routes());
    let router = Router::new()
        .merge(api)
        // The mesh's REST surface is retired in favour of /api/computers: these routes answer
        // the owner with 410 before the general fallback can call them unported.
        .route("/api/mesh", axum::routing::any(mesh_retired))
        .route("/api/mesh/{*rest}", axum::routing::any(mesh_retired))
        .fallback(fallback)
        .method_not_allowed_fallback(unported_method)
        .with_state(state.clone())
        .layer(middleware::from_fn_with_state(state.clone(), gate))
        .layer(middleware::from_fn(helmet))
        .layer(middleware::from_fn_with_state(state.clone(), compress_api));
    state.limits().warm(state.adapters().into());
    (router, state)
}

/// `/api` paths that answer without a session: the health probe, sign-in and
/// sign-out, and the tool callbacks a harness child makes with its own token.
pub fn public_api_path(path: &str) -> bool {
    matches!(
        path,
        "/api/health"
            | "/api/login"
            | "/api/logout"
            | "/api/render"
            | "/api/render/action"
            | "/api/orchestration/call"
            | "/api/orchestration/tools"
            | "/api/orchestration/prompts"
            | "/api/orchestration/mcp"
            | "/api/page-guest/redeem"
            | "/api/page-guest"
            | "/api/guests/redeem"
            | "/api/guest"
            | "/api/guest/history"
            | "/api/guest/messages"
    ) || path.starts_with("/api/hooks/") || path.starts_with("/api/page-guest/document/")
}

/// Host trust, then the sign-in gate, then a no-store cache rule on `/api` answers.
async fn gate(State(state): State<AppState>, mut req: Request, next: Next) -> Response {
    let peer: Option<SocketAddr> = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0);
    let trust = match state.security().trust(req.headers(), peer) {
        Ok(trust) => trust,
        Err(refusal) => return error_response(refusal.status, refusal.code, refusal.message, None),
    };
    let path = req.uri().path().to_string();
    if let Some(id) = path.strip_prefix("/api/chats/").and_then(|rest|rest.split('/').next())
        && let Some(refusal) = crate::computers::remote_refusal(&state, &req, id)
    {
        return refusal;
    }
    let needs_auth = path == "/theme.css" || (path.starts_with("/api") && !public_api_path(&path));
    if needs_auth {
        if state
            .security()
            .guest_browser_key(req.headers(), &trust.authority)
            .is_some()
        {
            return error_response(
                StatusCode::UNAUTHORIZED,
                "guest_required",
                "This is a guest link, not a sign-in; it opens only its own chat",
                None,
            );
        }
        if !trust.local
            && !state
                .security()
                .has_session(req.headers(), &trust.authority, now_millis())
        {
            return error_response(
                StatusCode::UNAUTHORIZED,
                "unauthenticated",
                "Sign in with your username and password",
                Some(("auth", json!("password"))),
            );
        }
    }
    let headers = req.headers().clone();
    let authority = trust.authority.clone();
    let local = trust.local;
    req.extensions_mut().insert(Trusted { trust, headers });
    // A retried mutating request whose answer was lost must not run twice (idempotency.ts).
    let mut response = match idempotent_run(&state, req, next, &authority, local).await {
        Ok(response) => response,
        Err(response) => return response,
    };
    // Session-bearing JSON must never be cached by a browser or proxy.
    if path.starts_with("/api")
        && needs_auth
        && !response.headers().contains_key(header::CACHE_CONTROL)
    {
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}

/// The one document that sets its own CSP: the terminal's own page may compile
/// WebAssembly, which the app's policy never allows.
fn is_own_csp_document(path: &str) -> bool {
    (path.starts_with("/api/render/") && path.ends_with("/doc"))
        || path == "/terminal-shell.html"
        || (path.starts_with("/api/chats/") && path.ends_with("/form"))
        || (path.starts_with("/api/rooms/") && path.ends_with("/form"))
        // A proxied registry icon is a document with no script or network of its own; its
        // `default-src 'none'; sandbox` is the point of the proxy, so the global policy must
        // not replace it.
        || path.starts_with("/api/settings/acp/registry/icons/")
        || path.starts_with("/api/pages/")
        || path.starts_with("/api/page-guest/document/")
        || path.starts_with("/api/chats/") && path.contains("/html-render/")
}

/// The headers helmet sets, plus the Date express always sends.
async fn helmet(req: Request, next: Next) -> Response {
    let path = req.uri().path().to_string();
    let own_csp = is_own_csp_document(&path);
    let mut response = next.run(req).await;
    let headers = response.headers_mut();
    const FIXED: [(&str, &str); 11] = [
        (
            "content-security-policy",
            "default-src 'self';script-src 'self';style-src 'self';img-src 'self' data:;font-src 'self';connect-src 'self';media-src 'self' blob:;object-src 'none';base-uri 'none';form-action 'self';frame-ancestors 'none'",
        ),
        ("cross-origin-opener-policy", "same-origin"),
        ("cross-origin-resource-policy", "same-origin"),
        ("origin-agent-cluster", "?1"),
        ("referrer-policy", "no-referrer"),
        ("x-content-type-options", "nosniff"),
        ("x-dns-prefetch-control", "off"),
        ("x-download-options", "noopen"),
        ("x-frame-options", "SAMEORIGIN"),
        ("x-permitted-cross-domain-policies", "none"),
        ("x-xss-protection", "0"),
    ];
    // A document with its own policy sets it itself, exactly as helmet is skipped there.
    if !own_csp {
        for (name, value) in FIXED {
            headers.insert(
                header::HeaderName::from_static(name),
                HeaderValue::from_static(value),
            );
        }
    }
    if path == "/terminal-shell.html" {
        headers.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(
                "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self' data:; font-src 'self'; connect-src 'self'; frame-ancestors 'self'; sandbox allow-scripts allow-same-origin",
            ),
        );
        headers.insert(
            header::HeaderName::from_static("x-frame-options"),
            HeaderValue::from_static("SAMEORIGIN"),
        );
    }
    headers.insert(
        header::DATE,
        HeaderValue::from_str(&crate::static_web::http_date(std::time::SystemTime::now()))
            .unwrap_or(HeaderValue::from_static("")),
    );
    // Express's res.json() names the charset; axum's Json leaves it out.
    if headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        == Some("application/json")
    {
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json; charset=utf-8"),
        );
    }
    response
}

/// Large `/api` JSON answers as brotli or gzip, per request at a light level.
async fn compress_api(State(state): State<AppState>, req: Request, next: Next) -> Response {
    if !req.uri().path().starts_with("/api") {
        return next.run(req).await;
    }
    let accept = req
        .headers()
        .get(header::ACCEPT_ENCODING)
        .and_then(|v| v.to_str().ok());
    let Some(encoding) = negotiate(accept) else {
        return next.run(req).await;
    };
    let response = next.run(req).await;
    let (mut parts, body) = response.into_parts();
    if parts.status == StatusCode::NO_CONTENT
        || parts.status == StatusCode::NOT_MODIFIED
        || parts.headers.contains_key(header::CONTENT_ENCODING)
    {
        return Response::from_parts(parts, body);
    }
    let content_type = parts
        .headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    if !content_type.to_ascii_lowercase().contains("json") {
        return Response::from_parts(parts, body);
    }
    const API_MIN_BYTES: usize = 2048;
    let collected = match axum::body::to_bytes(body, 64 * 1024 * 1024).await {
        Ok(bytes) => bytes,
        Err(_) => return Response::from_parts(parts, Body::empty()),
    };
    if collected.len() < API_MIN_BYTES || !compressible(&content_type, collected.len()) {
        return Response::from_parts(parts, Body::from(collected));
    }
    let key = {
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(&collected);
        format!(
            "api:{}",
            digest
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        )
    };
    match state
        .compression()
        .get(&key, encoding, collected.clone(), false)
        .await
    {
        Some(compressed) => {
            parts.headers.insert(
                header::CONTENT_ENCODING,
                HeaderValue::from_static(encoding.as_str()),
            );
            parts.headers.insert(
                header::CONTENT_LENGTH,
                HeaderValue::from_str(&compressed.len().to_string())
                    .unwrap_or(HeaderValue::from_static("0")),
            );
            parts
                .headers
                .insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
            let body = Body::from(compressed.as_ref().clone());
            Response::from_parts(parts, body)
        }
        None => Response::from_parts(parts, Body::from(collected)),
    }
}

async fn health(State(state): State<AppState>) -> Response {
    // The pressure state rides here (no auth needed, nothing secret): `awui doctor`
    // reads it while probing the port, as the machine's own view of the running server.
    Json(json!({ "ok": true, "build": state.build(), "pressure": state.pressure().status() }))
        .into_response()
}

/// `POST /api/login { username, password }` (and, later, an invitation's own secret).
async fn login(State(state): State<AppState>, req: Request) -> Response {
    let peer: Option<SocketAddr> = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0);
    let trusted = req.extensions().get::<Trusted>().cloned();
    let Some(trusted) = trusted else {
        return error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "Internal error",
            None,
        );
    };
    let body = match read_json_body(req, 8 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let mut response = login_inner(&state, &trusted, peer, &body).await;
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

async fn login_inner(
    state: &AppState,
    trusted: &Trusted,
    peer: Option<SocketAddr>,
    body: &serde_json::Value,
) -> Response {
    let invite = body
        .get("invite")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .chars()
        .take(64)
        .collect::<String>();
    let secret = body
        .get("inviteSecret")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .chars()
        .take(128)
        .collect::<String>();
    if !secret.is_empty() {
        // A limited session signs in with one invitation's own secret; its cookie then
        // carries only that id, so an edit or a revocation applies on the next request.
        if invite.is_empty() {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invite_incomplete",
                "An invitation sign-in names the invitation and its secret",
                None,
            );
        }
        if !state.invites().verify_secret(&invite, &secret) {
            return error_response(
                StatusCode::UNAUTHORIZED,
                "bad_invite",
                "That invitation's secret is wrong, or the invitation has been revoked",
                None,
            );
        }
        let cookie = state.security().issue_cookie(
            &trusted.trust.authority,
            trusted.trust.kind == HostKind::Remote,
            Some(&invite),
            now_millis(),
        );
        let mut response = Json(json!({ "ok": true, "limited": true })).into_response();
        response.headers_mut().insert(
            header::SET_COOKIE,
            HeaderValue::from_str(&cookie).unwrap_or(HeaderValue::from_static("")),
        );
        return response;
    }
    let Some(password) = state.security().password().cloned() else {
        return error_response(
            StatusCode::NOT_FOUND,
            "not_found",
            "Password sign-in is not configured",
            None,
        );
    };
    let who = Security::login_who(&trusted.headers, peer, trusted.trust.kind);
    let wait = state.security().retry_after(&who);
    if wait > 0 {
        let mut response = error_response(
            StatusCode::TOO_MANY_REQUESTS,
            "locked",
            &format!(
                "Too many failed sign-ins. Try again in {} min.",
                (wait as f64 / 60.0).ceil() as i64
            ),
            Some(("retryAfter", json!(wait))),
        );
        response.headers_mut().insert(
            header::RETRY_AFTER,
            HeaderValue::from_str(&wait.to_string()).unwrap_or(HeaderValue::from_static("0")),
        );
        return response;
    }
    let username = body
        .get("username")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .chars()
        .take(128)
        .collect::<String>();
    let given = body
        .get("password")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .chars()
        .take(1024)
        .collect::<String>();
    let ok = password.verify(&username, &given).await;
    if !ok {
        state.security().record_failure(&who);
        state.log(&format!("sign-in failed from {who}"));
        fail_delay().await;
        return error_response(
            StatusCode::UNAUTHORIZED,
            "bad_credentials",
            "Wrong username or password",
            None,
        );
    }
    state.security().record_success(&who);
    // The owner's password always mints a full session; a limited session signs in with its invitation.
    let cookie = state.security().issue_cookie(
        &trusted.trust.authority,
        trusted.trust.kind == HostKind::Remote,
        None,
        now_millis(),
    );
    let mut response = Json(json!({ "ok": true, "username": password.username() })).into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&cookie).unwrap_or(HeaderValue::from_static("")),
    );
    response
}

/// `POST /api/logout`: the session is void from here on, even for a copy of the cookie.
async fn logout(State(state): State<AppState>, req: Request) -> Response {
    let trusted = req.extensions().get::<Trusted>().cloned();
    if let Some(trusted) = &trusted
        && let Some(session) =
            state
                .security()
                .session(&trusted.headers, &trusted.trust.authority, now_millis())
        && let Some(id) = session.id
    {
        state.security().revoke(&id, session.exp);
    }
    let clear = format!(
        "{}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0",
        state.security().cookie_name()
    );
    let mut response = Json(json!({ "ok": true })).into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&clear).unwrap_or(HeaderValue::from_static("")),
    );
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// `GET /api/theme`: the active scheme every client draws.
async fn api_theme(State(state): State<AppState>) -> Response {
    let info = state.theme_info();
    let vars = info
        .vars
        .iter()
        .map(|(name, value)| (name.clone(), json!(value)))
        .collect::<serde_json::Map<String, serde_json::Value>>();
    let mut body = serde_json::Map::new();
    body.insert("source".to_string(), json!(info.source));
    if let Some(scheme) = &info.scheme {
        body.insert("scheme".to_string(), json!(scheme));
    }
    body.insert("name".to_string(), json!(info.name));
    body.insert(
        "polarity".to_string(),
        json!(info.polarity.map(Polarity::as_str)),
    );
    body.insert("vars".to_string(), serde_json::Value::Object(vars));
    body.insert("themeColor".to_string(), json!(info.theme_color));
    let mut fonts = serde_json::Map::new();
    if let Some(sans) = &info.fonts_sans {
        fonts.insert("sans".to_string(), json!(sans));
    }
    if let Some(mono) = &info.fonts_mono {
        fonts.insert("mono".to_string(), json!(mono));
    }
    body.insert("fonts".to_string(), serde_json::Value::Object(fonts));
    if let Some(problem) = &info.problem {
        body.insert("problem".to_string(), json!(problem));
    }
    Json(serde_json::Value::Object(body)).into_response()
}

/// `GET /theme.css`: the scheme a booting page paints with, before its script runs.
async fn theme_css(State(state): State<AppState>) -> Response {
    // The same answer /api/theme gives, and the same rule: a device that follows the
    // system paints with the page's own colours, so there is no stylesheet to send.
    let Some(css) = state.boot_theme().css else {
        let mut response = StatusCode::NOT_FOUND.into_response();
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/plain; charset=utf-8"),
        );
        return response;
    };
    let mut response = css.into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=31536000, immutable"),
    );
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/css; charset=utf-8"),
    );
    response
}

/// Everything else: `/api` answers 404 JSON, the web app answers the shell or a file.
async fn mesh_retired(req: Request) -> Response {
    let path = req.uri().path();
    // The wildcard route also matches other methods and non-mesh shapes only when axum
    // matched them; this guard keeps the 410 exactly on the retired paths.
    if path != "/api/mesh" && !path.starts_with("/api/mesh/") {
        return StatusCode::NOT_FOUND.into_response();
    }
    error_response(
        StatusCode::GONE,
        "mesh_retired",
        "Retired mesh API; use /api/computers",
        None,
    )
}

async fn fallback(State(state): State<AppState>, req: Request) -> Response {
    if req.uri().path().starts_with("/api") {
        return unported_response(&state, req).await;
    }
    let trusted = req.extensions().get::<Trusted>().cloned();
    match trusted {
        Some(trusted) => static_response(&state, req, &trusted).await,
        None => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// The per-route grant gate (`makeRequireGrant`): full sessions pass, a limited one
/// needs the grant, and a refusal names it.
pub(crate) fn require_grant(
    state: &AppState,
    trusted: Option<&Trusted>,
    grant: &'static str,
) -> Option<Response> {
    let trusted = trusted?;
    match state.grants(trusted) {
        None => None,
        Some(grants) if grants.iter().any(|g| g == grant) => None,
        Some(_) => Some(error_response(
            StatusCode::FORBIDDEN,
            "missing_grant",
            &format!("This session's invitation does not include \"{grant}\""),
            Some(("grant", json!(grant))),
        )),
    }
}

/// The trust-and-grants gate (`requireOwner`): only this machine or a full signed-in
/// session may change a link. A limited invitation that holds `settings.manage` is still
/// not the owner (docs/security.md), and an absent trust fails closed.
pub(crate) fn require_owner(state: &AppState, trusted: Option<&Trusted>) -> Option<Response> {
    match trusted {
        Some(trusted) if state.grants(trusted).is_none() => None,
        _ => Some(error_response(
            StatusCode::FORBIDDEN,
            "owner_only",
            "Only this computer's owner may manage linked computers",
            None,
        )),
    }
}

pub(crate) fn trusted_of(req: &Request) -> Option<Trusted> {
    req.extensions().get::<Trusted>().cloned()
}

/// `GET /api/bootstrap`: everything a page needs before its first paint.
async fn bootstrap(State(state): State<AppState>, req: Request) -> Response {
    state.harnesses_settled().await;
    let Some(trusted) = trusted_of(&req) else {
        return error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "Internal error",
            None,
        );
    };
    let config = state.user_config();
    let profile_config = config.as_ref().map(|c| c.config.clone()).unwrap_or_default();
    let ui = ui_json(config.as_ref().map(|c| &c.config));
    let theme = state.theme_info();
    let mut theme_json = serde_json::Map::new();
    theme_json.insert(
        "active".to_string(),
        json!(theme.name.clone().unwrap_or_else(|| "built-in".to_string())),
    );
    if let Some(problem) = &theme.problem {
        theme_json.insert("problem".to_string(), json!(problem));
    }
    let mut pairing = Vec::new();
    if state.config().host.is_lan() {
        for ip in crate::network::sample_lan_hosts().1 {
            pairing.push(format!("http://{ip}:{}/", state.config().port));
        }
    }
    for host in &state.config().allowed_hosts {
        pairing.push(format!("https://{host}/"));
    }
    let body = json!({
        "version": state.version(),
        "build": state.build(),
        "auth": {
            "mode": if trusted.trust.local { "local" } else { "password" },
            "username": state.security().username(),
            "remoteEnabled": state.security().username().is_some(),
        },
        "grants": state.grants(&trusted),
        "harnesses": harness_views(&state),
        "roots": state.config().workspace_roots.iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>(),
        "home": state.config().home.to_string_lossy(),
        "theme": serde_json::Value::Object(theme_json),
        "ui": ui,
        "breakdown": { "tests": DEFAULT_TESTS, "generated": DEFAULT_GENERATED },
        "agentProfiles": agent_profiles_json(&profile_config.agent_profiles),
        "startHarness": harness_views(&state).into_iter().find(|harness|harness["enabled"]!=false&&harness["available"]==true).and_then(|harness|harness["id"].as_str().map(str::to_string)),
        "pairing": { "urls": pairing },
        "limits": { "maxMessageChars": MAX_MESSAGE_CHARS },
        "features": { "sideChats": true, "sideChatPick": true, "sideChatAttachments": true },
    });
    let mut body = body;
    // Only while it is still to be done, and only for the person at this machine: the screens change it.
    if on_this_machine(Some(&trusted)) && awui_core::setup::pending(&state.config().state_dir) {
        body["setup"] = json!("pending");
    }
    if let Some(mode) = crate::voice::voice_mode(crate::voice::config(&state).as_ref()) {
        body["voiceMode"] = json!(mode);
    }
    if crate::voice::speaks(crate::voice::config(&state).as_ref()) {
        body["voiceSpeak"] = json!(true);
    }
    // Where a save can land, the pickers get the saved prefs; nowhere else do they offer a star.
    if state.config().config_dir.is_some() {
        body["modelPrefs"] = model_prefs_json(&profile_config.models);
    }
    Json(body).into_response()
}

/// What config.yml says about the shared look (`uiSettings`), re-read on every page load.
fn ui_json(config: Option<&UserConfig>) -> serde_json::Value {
    let c = config.cloned().unwrap_or_default();
    json!({
        "theme": theme_choice(config),
        "themeScheme": c.theme_scheme,
        "textScale": c.text_scale,
        "chatWidth": c.chat_width,
        "tuiIcons": c.tui_icons.as_deref().unwrap_or("nerd"),
        "density": c.density,
        "sidebarStyle": c.sidebar_style,
        "sidebarLayout": c.sidebar_layout,
        "toolStyle": c.tool_style,
        "statusPlace": c.status_place,
        "followupMode": c.followup_mode,
        "font": c.font,
        "autocollapseSidebar": c.autocollapse_sidebar.unwrap_or(true),
        "showStatusBar": c.show_status_bar.unwrap_or(false),
        "herdr": herdr_enabled(&c),
    })
}

fn herdr_enabled(config: &UserConfig) -> bool {
    if let Some(value) = std::env::var("AWUI_HERDR")
        .ok()
        .filter(|v| v == "0" || v == "1")
    {
        return value == "1";
    }
    config.herdr.unwrap_or(true)
}

/// `GET /api/invites`: the panel's list and the vocabulary it may grant.
async fn list_invites(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "settings.manage") {
        return refusal;
    }
    Json(json!({ "invites": state.invites().list(), "all": GRANTS })).into_response()
}

/// `POST /api/invites { name, grants }`: a new invitation and its one-time secret.
async fn create_invite(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "settings.manage") {
        return refusal;
    }
    let body = match read_json_body(req, 64 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let name = body
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if name.is_empty() || name.chars().count() > 80 {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "name: must be 1-80 characters",
            None,
        );
    }
    let Some(grants) = grant_list(&body) else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "grants: must be a list of known grants",
            None,
        );
    };
    let (invite, secret) = state.invites().create(&name, &grants);
    let url = format!(
        "/login?invite={}&key={}",
        percent_encode(&invite.id),
        percent_encode(&secret)
    );
    (
        StatusCode::CREATED,
        Json(json!({ "invite": invite, "secret": secret, "url": url })),
    )
        .into_response()
}

/// `PATCH /api/invites/{id}`: change a name or the grants in place.
async fn update_invite(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "settings.manage") {
        return refusal;
    }
    let body = match object_body(req, 64 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let name = body
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let grants = match body.get("grants") {
        None | Some(serde_json::Value::Null) => None,
        Some(_) => match grant_list(&body) {
            Some(grants) => Some(grants),
            None => {
                return error_response(
                    StatusCode::BAD_REQUEST,
                    "invalid_request",
                    "grants: must be a list of known grants",
                    None,
                );
            }
        },
    };
    match state.invites().update(&id, name.as_deref(), grants) {
        Some(invite) => Json(json!({ "invite": invite })).into_response(),
        None => error_response(
            StatusCode::NOT_FOUND,
            "no_invite",
            "No such invitation",
            None,
        ),
    }
}

/// `DELETE /api/invites/{id}`: revocation is immediate on the next request.
async fn remove_invite(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "settings.manage") {
        return refusal;
    }
    if state.invites().remove(&id) {
        Json(json!({ "ok": true })).into_response()
    } else {
        error_response(
            StatusCode::NOT_FOUND,
            "no_invite",
            "No such invitation",
            None,
        )
    }
}

/// The `grants` array of an invite request, refusing an unknown grant or too many.
fn grant_list(body: &serde_json::Value) -> Option<Vec<String>> {
    let items = body.get("grants")?.as_array()?;
    if items.len() > GRANTS.len() {
        return None;
    }
    let mut out = Vec::new();
    for item in items {
        let grant = item.as_str()?;
        if !is_grant(grant) {
            return None;
        }
        if !out.iter().any(|g| g == grant) {
            out.push(grant.to_string());
        }
    }
    Some(out)
}

/// `GET /api/settings`: config.yml as the dialog shows it. A saved value the running
/// server does not use yet is named in `restartPending`.
async fn get_settings(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "settings.manage") {
        return refusal;
    }
    let trusted = trusted_of(&req);
    let launch_editable = trusted.as_ref().is_some_and(|t| {
        t.trust.local
            && t.trust.kind != HostKind::Remote
            && !t.headers.contains_key("tailscale-user-login")
    });
    let values = settings_values(&state);
    let (restart_pending, env_overrides) = settings_meta(&state);
    Json(json!({
        "editable": trusted.as_ref().is_some_and(|t| t.trust.local),
        "writable": state.config().config_dir.is_some(),
        "values": values,
        "restartPending": restart_pending,
        "envOverrides": env_overrides,
        "canRestart": std::env::var_os("INVOCATION_ID").is_some(),
        "launchEditable": launch_editable,
        "harnessDefaultOrder": state.harnesses().iter().map(|row| row.id.clone()).collect::<Vec<_>>(),
    }))
    .into_response()
}

/// What a saved setting waits on, and what the environment already decides: the two lists
/// every settings answer carries. The baseline is what the server started with, never
/// config.yml as it is now (a save has just rewritten that), so a field a save changed
/// reads as pending until a restart applies it. A broken file since startup keeps the
/// last good answer `user_config` gives, as the values do.
fn settings_meta(state: &AppState) -> (Vec<&'static str>, Vec<&'static str>) {
    let running = awui_core::settings_edit::RunningSettings::of(
        state.config(),
        state
            .inner
            .options
            .user_config
            .as_ref()
            .map(|read| &read.config),
    );
    let saved = state.user_config().map(|read| read.config).unwrap_or_default();
    let pending = awui_core::settings_edit::needs_restart(
        &running,
        &saved,
        &state.inner.options.env,
        &state.config().home,
    );
    let overrides = awui_core::settings_edit::env_overrides(&state.inner.options.env);
    (pending, overrides)
}

/// config.yml's saved values, with the defaults the dialog shows for an unset key.
fn settings_values(state: &AppState) -> serde_json::Value {
    let config = state.user_config();
    let c = config
        .as_ref()
        .map(|r| r.config.clone())
        .unwrap_or_default();
    let stored_user = stored_credentials_user(&state.config().credentials_file);
    let theme = theme_choice(Some(&c));
    let ports = c.port.unwrap_or(awui_core::config::DEFAULT_PORT as i64);
    let host = if c.host.as_deref() == Some("0.0.0.0") {
        "0.0.0.0"
    } else {
        "127.0.0.1"
    };
    let username = c
        .auth
        .as_ref()
        .and_then(|a| a.username.clone())
        .or(stored_user.clone())
        .unwrap_or_default();
    let has_password = c
        .auth
        .as_ref()
        .and_then(|a| a.password.as_ref())
        .is_some_and(|p| !p.is_empty())
        || stored_user.is_some();
    let roots = c.workspace_roots.clone().unwrap_or_default();
    let hosts = c.allowed_hosts.clone().unwrap_or_default();
    let users = c.allowed_tailscale_users.clone().unwrap_or_default();
    let voice_default = Default::default();
    let voice = c.voice.as_ref().unwrap_or(&voice_default);
    let normalizer = awui_harness::normalizer::config::normalizer_config_of(c.normalizer.as_ref(), &state.inner.options.env);
    let normalizer = awui_harness::normalizer::config::normalizer_public_values(&normalizer);
    let memory = crate::book_routes::settings_memory_values(Some(&c));
    let capture = awui_core::book::capture::capture_config_of(c.memory.as_ref().and_then(|memory| memory.capture.as_ref()), &state.inner.options.env);
    let mut values = json!({
        "port": ports,
        "host": host,
        "username": username,
        "voiceProvider": voice.provider,
        "voiceEndpoint": voice.endpoint,
        "voiceModel": voice.model,
        "voiceSpeakModel": voice.speak_model,
        "voiceSpeakVoice": voice.speak_voice.as_deref().unwrap_or("alloy"),
        "voiceWhisperModel": voice.whisper_model,
        "voiceLanguage": voice.language.as_deref().unwrap_or("auto"),
        "voiceShortcutMode": voice.shortcut_mode,
        "hasVoiceKey": !voice.api_key.is_empty(),
        "hasPassword": has_password,
        "workspaceRoots": roots,
        "allowedHosts": hosts,
        "allowedTailscaleUsers": users,
        "theme": theme,
        "themeScheme": c.theme_scheme,
        "textScale": c.text_scale,
        "chatWidth": c.chat_width,
        "tuiIcons": c.tui_icons.as_deref().unwrap_or("nerd"),
        "density": c.density,
        "sidebarStyle": c.sidebar_style,
        "sidebarLayout": c.sidebar_layout,
        "toolStyle": c.tool_style,
        "statusPlace": c.status_place,
        "followupMode": c.followup_mode,
        "autoResume": c.auto_resume.unwrap_or(true),
        "promptSuggestions": c.prompt_suggestions.unwrap_or(false),
        "modelScores": c.model_scores.unwrap_or(false),
        "font": c.font,
        "autocollapseSidebar": c.autocollapse_sidebar.unwrap_or(true),
        "showStatusBar": c.show_status_bar.unwrap_or(false),
        "herdr": herdr_enabled(&c),
        "desktopBackground": c.desktop_background.unwrap_or(true),
        "orchestrationEnabled": c.orchestration.as_ref().and_then(|o| o.enabled).unwrap_or(true),
        "orchestrationAllowedModels": c.orchestration.as_ref().and_then(|o| o.allowed_models.clone()).unwrap_or_default(),
        "orchestrationDeniedModels": c.orchestration.as_ref().and_then(|o| o.denied_models.clone()).unwrap_or_default(),
        "orchestrationRoles": c.orchestration.as_ref().map(|o| o.roles.clone()).unwrap_or_default(),
        "acpAgents": c.acp_agents.iter().map(|agent| json!({"id":agent.id,"name":agent.name.as_deref().unwrap_or(&agent.id),"command":agent.command,"args":agent.args,"envNames":agent.env.iter().map(|(name,_)|name).collect::<Vec<_>>(),"authMethod":agent.auth_method})).collect::<Vec<_>>(),
        "harnessLaunch": awui_core::user_config::launch_settings_values(&c, &state.inner.options.env),
        "harnessInstances": awui_core::user_config::instance_settings(&c),
        "modelPrefs": model_prefs_json(&c.models),
        "agentProfiles": agent_profiles_json(&c.agent_profiles),
        "fallbacks": c.fallbacks,
        "harnessOrder": c.harness_order,
        "harnessesOff": c.harnesses_off,
        "harnessCheckMinutes": c.harness_check_minutes.unwrap_or(0),
        "memoryEnabled": memory["memoryEnabled"],
        "memoryDir": memory["memoryDir"],
        "memoryWebEnabled": memory["memoryWebEnabled"],
        "memoryWebHarnesses": memory["memoryWebHarnesses"],
        "memoryCaptureEnabled": capture.enabled,
        "memoryCaptureModel": capture.model,
        "memoryCaptureBaseUrl": capture.base_url,
        "memoryCaptureHasKey": capture.api_key.is_some(),
        "memoryCaptureMaxPerHour": capture.max_per_hour,
        "memoryCaptureTtlDays": capture.ttl_days,
    });
    if let (Some(values), Value::Object(normalizer)) = (values.as_object_mut(), normalizer) { values.extend(normalizer); }
    values
}

/// The model prefs as every model menu reads them: per harness, all three lists, and only
/// a block with something in it (the picker's own filter uses the same rule).
fn model_prefs_json(
    models: &std::collections::BTreeMap<String, awui_core::user_config::ModelPrefs>,
) -> serde_json::Value {
    let mut out = serde_json::Map::new();
    for (id, prefs) in models {
        if prefs.favorites.is_empty() && prefs.hidden.is_empty() && prefs.custom.is_empty() {
            continue;
        }
        out.insert(
            id.clone(),
            json!({
                "favorites": prefs.favorites,
                "hidden": prefs.hidden,
                "custom": prefs.custom,
            }),
        );
    }
    serde_json::Value::Object(out)
}

/// The shared agent profiles in the protocol's spelling (`permissionMode`).
fn agent_profiles_json(profiles: &[awui_core::user_config::AgentProfile]) -> serde_json::Value {
    serde_json::Value::Array(
        profiles
            .iter()
            .map(|profile| {
                json!({
                    "name": profile.name,
                    "harness": profile.harness,
                    "model": profile.model,
                    "thinking": profile.thinking,
                    "permissionMode": profile.permission_mode,
                    "note": profile.note,
                })
            })
            .collect(),
    )
}


fn stored_credentials_user(file: &std::path::Path) -> Option<String> {
    let text = std::fs::read_to_string(file).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    value
        .get("username")
        .and_then(|u| u.as_str())
        .map(str::to_string)
}

/// `encodeURIComponent` for the id and secret a sign-in link carries.
fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'!'
            | b'~'
            | b'*'
            | b'\''
            | b'('
            | b')' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

const MAX_MESSAGE_CHARS: usize = 100_000;
/// A send's body: eight base64 images of at most 20 MiB each, as app.ts accepts.
const MAX_MESSAGE_BODY: usize = MAX_MESSAGE_CHARS * 4 + 8 * (20 * 1024 * 1024_usize).div_ceil(3) * 4 + 64 * 1024;
const DEFAULT_TESTS: [&str; 8] = [
    "**/*.test.*",
    "**/*.spec.*",
    "**/*_test.*",
    "**/__tests__/**",
    "**/test/**",
    "**/tests/**",
    "**/spec/**",
    "**/*.snap",
];
const DEFAULT_GENERATED: [&str; 15] = [
    "**/*.min.*",
    "**/*.gen.*",
    "**/*.generated.*",
    "**/dist/**",
    "**/build/**",
    "**/out/**",
    "**/vendor/**",
    "**/node_modules/**",
    "**/*-lock.json",
    "**/*.lock",
    "**/package-lock.json",
    "**/pnpm-lock.yaml",
    "**/yarn.lock",
    "**/Cargo.lock",
    "**/go.sum",
];

pub(crate) fn workspace_refusal(error: awui_core::workspaces::WorkspaceError) -> Response {
    error_response(
        StatusCode::from_u16(error.status).unwrap_or(StatusCode::BAD_REQUEST),
        error.code,
        &error.message,
        None,
    )
}

fn guest_refusal(error: GuestError) -> Response {
    error_response(
        StatusCode::from_u16(error.status).unwrap_or(StatusCode::BAD_REQUEST),
        error.code,
        &error.message,
        None,
    )
}

/// An uploaded custom harness icon rides on every status projection, with its content hash.
fn harness_views(state: &AppState) -> Vec<Value> {
    let config=state.user_config().map(|read|read.config).unwrap_or_default();
    let mut rows = state.harnesses().iter().map(|harness| {
        let mut row = serde_json::to_value(harness).unwrap_or(Value::Null);
        let harness_id = harness.id.as_str();
        if config.harnesses_off.iter().any(|id| id == harness_id) { row["enabled"] = json!(false); }
        if let Some(icon) = crate::harness_marks::icon_url(&state.config().state_dir, harness_id) { row["icon"] = json!(icon); }
        row
    }).collect::<Vec<_>>();
    rows.sort_by_key(|row|config.harness_order.iter().position(|id|Some(id.as_str())==row["id"].as_str()).unwrap_or(usize::MAX));
    rows
}

/// `GET /api/harnesses`: every harness's row, in the person's order.
async fn list_harnesses(State(state): State<AppState>, req: Request) -> Response {
    state.harnesses_settled().await;
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    Json(harness_views(&state)).into_response()
}

/// `GET /api/sessions`: every live chat as a sidebar row, by project.
/// `POST /api/sessions/marks { sessionId, … }`: pin, archive, settle, snooze, or see.
async fn set_session_mark(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let body = match object_body(req, 8 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    // The inbox, origin, and bot marks are the server's own: a client may not set them.
    if let Some(name) = crate::session_marks::MarkChange::server_owned_attempt(&body) {
        return error_response(
            StatusCode::BAD_REQUEST,
            "server_mark",
            &format!("`{name}` is the server's own mark; a client cannot set it"),
            None,
        );
    }
    let Some(session_id) = body.get("sessionId").and_then(|id| id.as_str()).map(str::to_string) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "sessionId: is required", None);
    };
    let change = crate::session_marks::MarkChange::from_json(&body);
    if let Some(refusal) = future_snooze(&change) {
        return refusal;
    }
    Json(state.session_marks().set_async(&session_id, &change).await).into_response()
}

/// `POST /api/sessions/marks/bulk { ids, … }`: one change, one write, for a selection.
async fn set_session_marks(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let body = match object_body(req, 64 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    if let Some(name) = crate::session_marks::MarkChange::server_owned_attempt(&body) {
        return error_response(
            StatusCode::BAD_REQUEST,
            "server_mark",
            &format!("`{name}` is the server's own mark; a client cannot set it"),
            None,
        );
    }
    let ids: Vec<String> = body
        .get("ids")
        .and_then(|ids| ids.as_array())
        .map(|ids| {
            ids.iter()
                .filter_map(|id| id.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let change = crate::session_marks::MarkChange::from_json(&body);
    if let Some(refusal) = future_snooze(&change) {
        return refusal;
    }
    Json(json!({ "marks": state.session_marks().set_many_async(&ids, &change).await })).into_response()
}

/// A snooze is a time to come: one in the past would hide a row that is already due.
fn future_snooze(change: &crate::session_marks::MarkChange) -> Option<Response> {
    let until = change.snoozed_until.flatten()?;
    (until <= now_millis()).then(|| {
        error_response(
            StatusCode::BAD_REQUEST,
            "bad_snooze",
            "Snooze until a time to come",
            None,
        )
    })
}

/// `GET /api/presets`: the agents that are only a seat (`agents::presets`), as Tern's presets.
async fn list_presets(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    Json(json!({ "presets": crate::agents::presets(state.boards()) })).into_response()
}

/// `PUT /api/presets { presets }`: Tern's whole list, written as agents (`agents::replace_presets`). Names are unique
/// ignoring case and one line, at most 32 characters; at most 12 presets (the reference's bounds).
async fn replace_presets(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let body = match object_body(req, 64 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(list) = body.get("presets").and_then(Value::as_array) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "presets: must be an array", None);
    };
    if list.len() > 12 {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "presets: at most 12", None);
    }
    let mut presets: Vec<Value> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for item in list {
        let Some(name) = item.get("name").and_then(Value::as_str).map(str::trim).filter(|name| {
            !name.is_empty() && name.chars().count() <= 32 && !name.chars().any(char::is_control)
        }) else {
            return error_response(StatusCode::BAD_REQUEST, "invalid_request", "preset name: one line, 1-32 characters", None);
        };
        let Some(harness) = item.get("harnessId").and_then(Value::as_str).filter(|id| !id.is_empty() && id.len() <= 64) else {
            return error_response(StatusCode::BAD_REQUEST, "invalid_request", "harnessId: is required", None);
        };
        if names.iter().any(|seen| seen.eq_ignore_ascii_case(name)) {
            return error_response(StatusCode::CONFLICT, "name_taken", &format!("Two presets are called “{name}”"), None);
        }
        names.push(name.to_string());
        let mut preset = json!({ "name": name, "harnessId": harness });
        for key in ["model", "thinkingLevel", "permissionMode"] {
            if let Some(value) = item.get(key).and_then(Value::as_str).filter(|v| !v.is_empty()) {
                preset[key] = json!(value);
            }
        }
        presets.push(preset);
    }
    match crate::agents::replace_presets(state.boards(), &presets) {
        Ok(presets) => Json(json!({ "presets": presets })).into_response(),
        Err(error) => board_refusal(error),
    }
}

/// `POST /api/sessions/order { harnessId, workspaceId, ids }`: the sidebar's hand-made order
/// for one project and harness. Bounded to 500 ids and 300 projects, as the reference's store.
async fn set_session_order(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let body = match object_body(req, 256 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let (Some(harness), Some(workspace)) = (
        body.get("harnessId").and_then(Value::as_str),
        body.get("workspaceId").and_then(Value::as_str),
    ) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "harnessId and workspaceId are required", None);
    };
    let mut ids: Vec<String> = Vec::new();
    for id in body.get("ids").and_then(Value::as_array).into_iter().flatten() {
        if let Some(id) = id.as_str()
            && !id.is_empty()
            && id.len() <= 512
            && !ids.iter().any(|seen| seen == id)
        {
            ids.push(id.to_string());
        }
    }
    ids.truncate(500);
    state.inner.session_orders.set(harness,workspace,&ids);
    Json(json!({ "ids": ids })).into_response()
}

/// Which git repository each project belongs to, its branch, and whether it is the repository's
/// own working tree: the sidebar groups a repository's projects by it and the hide filter reads
/// "on the default branch" from it. Two git calls per folder, cached 30 seconds as the reference's
/// `checkoutOf` caches; a folder outside git has no entry. A bounded task queue overlaps independent
/// folders, while a per-workspace load lock shares a cold read rather than serializing all git.
const CHECKOUT_FANOUT: usize = 8;
const CHECKOUT_TTL: std::time::Duration = std::time::Duration::from_secs(30);
/// Past this a reading is too old to show at all, and the listing waits for a new one.
const CHECKOUT_STALE: std::time::Duration = std::time::Duration::from_secs(600);
async fn checkouts_json(projects: &[WorkspaceInfo]) -> Value {
    bounded_checkouts(projects, |path: std::path::PathBuf| async move { checkout_of(&path).await }).await
}

async fn bounded_checkouts<F, Fut>(projects: &[WorkspaceInfo], read: F) -> Value
where
    F: Fn(std::path::PathBuf) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = Option<Value>> + Send,
{
    let read = std::sync::Arc::new(read);
    let mut jobs = tokio::task::JoinSet::new();
    let mut rooms = projects.iter();
    let mut out = serde_json::Map::new();
    loop {
        while jobs.len() < CHECKOUT_FANOUT
            && let Some(workspace) = rooms.next()
        {
            let id = workspace.id.clone();
            let folder = std::path::PathBuf::from(&workspace.path);
            let read = read.clone();
            jobs.spawn(async move { (id, read(folder).await) });
        }
        let Some(done) = jobs.join_next().await else { break };
        // A read that panicked costs its own project's checkouts, never the whole listing.
        let Ok((id, value)) = done else { continue };
        if let Some(value) = value {
            out.insert(id, value);
        }
    }
    Value::Object(out)
}

struct CachedCheckout {
    at: std::time::Instant,
    value: Option<Value>,
}

struct CheckoutEntry {
    root: std::path::PathBuf,
    id: String,
    entry: tokio::sync::Mutex<Option<CachedCheckout>>,
    load: tokio::sync::Mutex<()>,
}

type CheckoutCache = std::sync::Mutex<std::collections::HashMap<String, (std::path::PathBuf, std::sync::Arc<CheckoutEntry>)>>;

fn checkout_cache() -> &'static CheckoutCache {
    static CACHE: std::sync::OnceLock<CheckoutCache> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

async fn checkout_of(folder: &std::path::Path) -> Option<Value> {
    let (root, id) = {
        let folder = folder.to_path_buf();
        tokio::task::spawn_blocking(move || {
            let root = awui_core::platform::real_path(folder).ok()?;
            Some((root.clone(), awui_core::workspaces::workspace_id(&root)))
        })
        .await
        .ok()
        .flatten()?
    };
    let entry = {
        let mut cache = checkout_cache().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if cache.len() >= 512 && !cache.contains_key(&id) {
            if let Some(oldest) = cache.keys().next().cloned() {
                cache.remove(&oldest);
            }
        }
        if cache.get(&id).is_some_and(|(old, _)| old != &root) {
            cache.remove(&id);
        }
        cache.entry(id.clone()).or_insert_with(|| (root.clone(), std::sync::Arc::new(CheckoutEntry {
            root,
            id: id.clone(),
            entry: tokio::sync::Mutex::new(None),
            load: tokio::sync::Mutex::new(()),
        }))).1.clone()
    };
    // The sidebar asks every few seconds, and rereading every project's checkout held one listing in thirty
    // back by most of a second. A slightly old answer goes out at once and the reread lands behind it.
    if kept_checkout(&entry, CHECKOUT_TTL).await.is_none()
        && let Some(value) = kept_checkout(&entry, CHECKOUT_STALE).await
    {
        if entry.load.try_lock().is_ok() {
            tokio::spawn(async move { fresh_checkout(&entry, |path| async move { read_checkout(&path).await }).await });
        }
        return value;
    }
    fresh_checkout(&entry, |path| async move { read_checkout(&path).await }).await
}

/// The kept reading, when it is younger than `age` (its own `None` is a folder outside git).
async fn kept_checkout(entry: &CheckoutEntry, age: std::time::Duration) -> Option<Option<Value>> {
    entry.entry.lock().await.as_ref()
        .filter(|cached| cached.at.elapsed() < age && entry.id == awui_core::workspaces::workspace_id(&entry.root))
        .map(|cached| cached.value.clone())
}

async fn fresh_checkout<F, Fut>(entry: &CheckoutEntry, read: F) -> Option<Value>
where
    F: FnOnce(std::path::PathBuf) -> Fut,
    Fut: std::future::Future<Output = Option<Value>>,
{
    if let Some(value) = kept_checkout(entry, CHECKOUT_TTL).await { return value }
    let _serial = entry.load.lock().await;
    let mut cached = entry.entry.lock().await;
    if let Some(cached) = cached.as_ref()
        && cached.at.elapsed() < CHECKOUT_TTL
    {
        return cached.value.clone();
    }
    let value = read(entry.root.clone()).await;
    *cached = Some(CachedCheckout { at: std::time::Instant::now(), value: value.clone() });
    value
}

/// `rev-parse` says the common dir and this tree's git dir (their equality is `primary`);
/// `symbolic-ref` says the branch, and exits 1 with no output on a detached HEAD.
async fn read_checkout(folder: &std::path::Path) -> Option<Value> {
    async fn run(folder: &std::path::Path, args: &[&str]) -> Option<(bool, String)> {
        let args = args.iter().map(|arg| (*arg).to_string()).collect::<Vec<_>>();
        awui_core::git::run(std::path::Path::new("git"), folder, &args, awui_core::git::Options {
            timeout: std::time::Duration::from_secs(5),
            ok_exit: &[1],
            ..Default::default()
        })
        .await
        .map(|output| (output.code == Some(0), awui_core::git::text(&output)))
        .ok()
    }
    let (ok, dirs) = run(folder, &["rev-parse", "--path-format=absolute", "--git-common-dir", "--git-dir"]).await?;
    if !ok {
        return None;
    }
    let mut lines = dirs.lines().filter(|line| !line.trim().is_empty());
    let common = lines.next()?.trim().to_string();
    let own = lines.next()?.trim().to_string();
    let (_, branch) = run(folder, &["symbolic-ref", "-q", "--short", "HEAD"]).await?;
    let branch = branch.trim().to_string();
    use base64::Engine as _;
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(common.as_bytes());
    let repo = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest);
    Some(json!({
        "repo": repo.chars().take(16).collect::<String>(),
        "branch": if branch.is_empty() { Value::Null } else { json!(branch) },
        "primary": common == own,
    }))
}

/// Warm the saved-session listing in the background right after startup, so the first
/// sidebar request does not pay the cold parse of every harness store. Each adapter
/// listing runs on a blocking worker and only fills its persisted fold progress; the
/// answer is discarded and startup never waits for it. Only the harnesses whose listing
/// reads files are warmed: OpenCode, Codex and the custom ACP agents answer from a process of
/// their own, which must not start before anyone asks.
pub fn warm_session_listings(state: &AppState) {
    let roots = state.canonical_workspace_roots().to_vec();
    if roots.is_empty() { return; }
    let rows = state.harnesses();
    let available: std::collections::HashSet<String> = rows.iter().filter(|row| row.available).map(|row| row.id.clone()).collect();
    for adapter in state.adapters() {
        if !available.contains(adapter.id()) || !matches!(adapter.id(), "pi" | "omp" | "claude" | "hermes" | "grok" | "dsh") { continue; }
        let roots = roots.clone();
        tokio::spawn(async move {
            let _ = tokio::task::spawn_blocking(move || adapter.recent_sessions(&roots, 200)).await;
        });
    }
}

/// A saved session's record, read on a blocking worker: a long transcript must not hold up
/// every other request and stream. `None` when the read itself failed, which is never the same
/// as an empty session.
pub(crate) async fn read_history(adapter: &Arc<dyn awui_harness::types::Adapter>, cwd: &str, native: &str) -> Option<Vec<Value>> {
    let (reader, cwd, native) = (adapter.clone(), std::path::PathBuf::from(cwd), native.to_string());
    tokio::task::spawn_blocking(move || reader.history(&cwd, &native)).await.ok().map(awui_core::envelope::visible_items)
}

/// `GET /api/sessions`: the sidebar's listing, reused for two seconds. Concurrent reads
/// share one walk of every harness store, and a sidebar-visible change clears it before
/// answering, so the next GET shows a rename, a mark, a new run or an icon pick.
async fn list_sessions(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let path = query_param(&req, "path").filter(|path| !path.is_empty());
    let computers = query_param(&req, "computers").as_deref() == Some("1");
    let key = format!("{}:{}", path.as_deref().unwrap_or(""), if state.herdr().is_some() { "h" } else { "-" });
    let herdr = state.herdr().is_some();
    let state_for_build = state.clone();
    let local = state.sessions_cache().get_or_build(&key, herdr, move || async move { build_list_sessions(&state_for_build, path.as_deref()).await });
    let Some(linked) = state.computers().filter(|_| computers) else { return Json(&*local.await).into_response() };
    // Linked computers' rows are asked for each time, never cached here: an unlink, a pause, a grant or
    // a change over there does not pass through this server's own invalidation.
    let (local, (remote, workspaces, errors)) = tokio::join!(local, crate::computers::sessions_merge::sessions(linked));
    let mut body = (*local).clone();
    crate::computers::sessions_merge::append_sessions(&mut body, remote, workspaces, errors);
    Json(body).into_response()
}

/// The uncached listing body: live chats, every harness's saved sessions, and the marks,
/// status lines, handovers and project badges a row draws.
async fn build_list_sessions(state: &AppState, path: Option<&str>) -> Value {
    // `?path=` names the folder the page is in. It heads the project list even when the
    // folder has no session yet: a project navigation drawn only from rows would not
    // show the empty project a person just opened (atui's `n` needs that group).
    let current = match path {
        Some(path) => state.workspaces().open(path).await.ok(),
        None => None,
    };
    let mut projects: Vec<WorkspaceInfo> = current.into_iter().collect();
    // Project membership by id set: the per-row scan below was linear in open projects.
    let mut project_ids: std::collections::HashSet<String> = projects.iter().map(|project| project.id.clone()).collect();
    let herdr_panes = match state.herdr() {
        Some(herdr) => herdr.by_session().await,
        None => std::collections::HashMap::new(),
    };
    let mut sessions: Vec<serde_json::Value> = Vec::new();
    for chat in state.chats().list() {
        // Delegated children are ordinary listed sessions with their parent-task provenance;
        // internal writers and side chats remain hidden rather than leaking into this list.
        if chat.is_hidden() && !chat.lineage().is_some() {
            continue;
        }
        let mut row = chat.session_meta();
        if row["status"] == "disposed" {
            continue;
        }
        let workspace = chat.workspace.clone();
        if project_ids.insert(workspace.id.clone()) {
            projects.push(workspace.clone());
        }
        let session_id = row["id"].as_str().unwrap_or("").to_string();
        row["workspaceId"] = json!(workspace.id);
        // A session open in a herdr pane is marked, so a person sees where it runs.
        if let Some(pane) = herdr_panes.get(&session_id) {
            row["herdr"] = json!({ "paneId": pane.pane_id, "status": pane.status });
        }
        // A chat worked in here belongs in the inbox. The chat's own flag is the live
        // truth, because the session id can change when the harness names it; the mark
        // is what carries that across a restart, so it is written under the id the row
        // actually has.
        let worked = chat.ran_here();
        if worked {
            state.session_marks().note_worked(&session_id);
        }
        // Where the session sits travels with it, so the sidebar can place the row
        // without a second request: `inbox` is what puts it in the unified list.
        if let Some(marks) = state.session_marks().json_of(&session_id)
            && let (Some(row), Some(marks)) = (row.as_object_mut(), marks.as_object())
        {
            for (key, value) in marks {
                row.insert(key.clone(), value.clone());
            }
        }
        if worked && chat.lineage().is_none()
            && let Some(row) = row.as_object_mut()
        {
            row.insert("inbox".to_string(), json!(true));
        }
        sessions.push(row);
    }
    // The sessions each harness already has on disk, for projects inside a workspace root. A
    // live chat's row wins: the same session opened here is one row, not two. Each session's own
    // folder is a project row too, because that is what its `workspaceId` names.
    let roots: Vec<std::path::PathBuf> = state.canonical_workspace_roots().to_vec();
    if !roots.is_empty() {
        let live: std::collections::HashSet<String> = sessions
            .iter()
            .filter_map(|row| row["id"].as_str().map(str::to_string))
            .collect();
        let hidden = crate::routines::RoutineRuns::read(state.config().state_dir.as_path());
        // A cold session listing parses independent large logs. Keep blocking IO and parsing
        // off async workers, and do not make one harness's history wait for another's.
        let mut listings = tokio::task::JoinSet::new();
        let mut opened = std::collections::HashMap::new();
        for adapter in state.adapters().iter().cloned() {
            let roots = roots.clone();
            listings.spawn_blocking(move || { let history = adapter.sidebar_sessions(&roots, 200); (adapter, history) });
        }
        while let Some(result) = listings.join_next().await {
            let Ok((adapter, history)) = result else { continue };
            // Fetched once per adapter, not cloned per row.
            let hidden_ids = adapter.hidden_session_ids();
            for session in history {
                let id = format!("{}:{}", adapter.id(), session.native_id);
                if live.contains(&id) {
                    // The live row wins, but a chat only opened here has no date of its own:
                    // it keeps the saved session's, so opening never moves a row.
                    if let Some(at) = session.updated_at
                        && state.chats().live_for(adapter.id(), &session.native_id).is_some_and(|chat| chat.talked_at().is_none())
                        && let Some(row) = sessions.iter_mut().find(|row| row["id"] == id.as_str())
                    {
                        row["updatedAt"] = json!(awui_harness::chats::iso_of(at));
                    }
                    continue;
                }
                if state.side_chats().owns_session(&id) || hidden.is_hidden(&id) || hidden_ids.contains(&session.native_id) {
                    continue;
                }
                // The project is the session's own folder, which is the workspace a person
                // opened. Without one, the row belongs to no project and is not listed. It is
                // opened, not only named: resume looks the row's `workspaceId` up among the opened
                // workspaces, so a folder named here but never opened answered "unknown_workspace".
                let Some(cwd) = session.cwd.as_deref() else { continue };
                let Some(workspace) = crate::session_discovery::workspace_for(&state, &mut opened, cwd).await else { continue };
                if project_ids.insert(workspace.id.clone()) {
                    projects.push(workspace.clone());
                }
                let mut row = json!({
                    "id": id,
                    "harnessId": adapter.id(),
                    "title": awui_core::envelope::title_without_memory(&session.title),
                    "updatedAt": session.updated_at.map(awui_harness::chats::iso_of).unwrap_or_default(),
                    "status": "idle",
                    "workspaceId": workspace.id,
                });
                if let Some(pane) = herdr_panes.get(&id) {
                    row["herdr"] = json!({ "paneId": pane.pane_id, "status": pane.status });
                }
                // A session handed to a terminal is locked, and no chat here holds it: the
                // row says so and carries the line, so the sidebar can offer the reclaim.
                if state.handovers().has(&id) {
                    row["handover"] = json!(true);
                    if let Some(command) = state.handovers().get(&id) {
                        row["handoverCommand"] = json!(command);
                    }
                }
                if let Some(marks) = state.session_marks().json_of(&id)
                    && let (Some(row), Some(marks)) = (row.as_object_mut(), marks.as_object())
                {
                    for (key, value) in marks {
                        row.insert(key.clone(), value.clone());
                    }
                }
                sessions.push(row);
            }
        }
    }
    let agent_lines: std::collections::HashMap<String, Value> = state.orchestration()
        .map(OrchestrationService::status_lines)
        .unwrap_or_default()
        .into_iter()
        .collect();
    // Sync every changed line in memory and write the file at most once per listing.
    let mut changed_lines = std::collections::HashMap::new();
    for row in sessions.iter_mut() {
        let id = row["id"].as_str().unwrap_or("");
        if let Some(line) = agent_lines.get(id) {
            changed_lines.insert(id.to_string(), line.clone());
        }
        let stored = state.agent_statuses().get(id);
        if let Some(line) = agent_lines.get(id).or(stored.as_ref()) {
            row["agentStatus"] = line.clone();
        }
    }
    if state.agent_statuses().update_many(&changed_lines) {
        state.agent_statuses().persist();
    }
    sessions.sort_by(|a, b| {
        b["updatedAt"]
            .as_str()
            .unwrap_or("")
            .cmp(a["updatedAt"].as_str().unwrap_or(""))
    });
    // Every project's badge, from the pick, the repo's logo, or what the folder holds: the
    // sidebar draws them straight from this list, so one request places every row.
    let mut icons = serde_json::Map::new();
    for project in &projects {
        if let Some(icon) = state.project_icons().icon_of(project)
            && let Ok(value) = serde_json::to_value(&icon)
        {
            icons.insert(project.id.clone(), value);
        }
    }
    let body=json!({
        "workspaces": projects,
        "sessions": sessions,
        "errors": [],
        "checkouts": checkouts_json(&projects).await,
        "orders": state.session_orders(),
        "icons": Value::Object(icons),
    });
    body
}

/// `GET /api/workspaces/browse`: the configured roots, or one folder's entries.
async fn browse_workspaces(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "workspaces.manage") {
        return refusal;
    }
    let path = query_param(&req, "path");
    match state.workspaces().browse(path.as_deref()).await {
        Ok(result) => Json(result).into_response(),
        Err(error) => workspace_refusal(error),
    }
}

/// `POST /api/workspaces/open { path }`: a project the client may then work in.
async fn open_workspace(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "workspaces.manage") {
        return refusal;
    }
    let body = match read_json_body(req, 64 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(path) = body.get("path").and_then(|v| v.as_str()) else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "path: must be a string",
            None,
        );
    };
    if path.is_empty() || path.chars().count() > 4096 {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "path: must be 1-4096 characters",
            None,
        );
    }
    match state.workspaces().open(path).await {
        Ok(info) => Json(info).into_response(),
        Err(error) => workspace_refusal(error),
    }
}

/// One query parameter as text: a pair without `=` is skipped, and a value is
/// decoded as UTF-8 bytes (not one character per byte).
pub(crate) fn query_param(req: &Request, name: &str) -> Option<String> {
    let query = req.uri().query()?;
    for pair in query.split('&') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        if key == name {
            return Some(percent_decode_text(value));
        }
    }
    None
}

fn percent_decode_text(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => match u8::from_str_radix(&value[i + 1..i + 3], 16) {
                Ok(byte) => {
                    out.push(byte);
                    i += 3;
                }
                Err(_) => {
                    out.push(b'%');
                    i += 1;
                }
            },
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

/// `POST /api/chats { harnessId, workspaceId }`: a new chat, or a refusal in words.
async fn create_chat(State(state): State<AppState>, req: Request) -> Response {
    state.harnesses_settled().await;
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let body = match object_body(req, 4 * MAX_MESSAGE_CHARS + 64 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(harness_id) = body
        .get("harnessId")
        .and_then(|v| v.as_str())
        .filter(|id| !id.is_empty())
    else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "harnessId: must be a string",
            None,
        );
    };
    let Some(workspace_id) = body
        .get("workspaceId")
        .and_then(|v| v.as_str())
        .filter(|id| !id.is_empty())
    else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "workspaceId: must be a string",
            None,
        );
    };
    if state.user_config().is_some_and(|config| config.config.harnesses_off.iter().any(|id| id == &harness_id)) {
        return error_response(StatusCode::UNPROCESSABLE_ENTITY, "harness_unavailable", "Turned off in Settings", None);
    }
    if let Some(status) = state.harness_now(&harness_id).await.filter(|status| !status.available) {
        return error_response(StatusCode::UNPROCESSABLE_ENTITY, "harness_unavailable", status.reason.as_deref().unwrap_or("The selected harness is not available"), None);
    }
    let Some(adapter) = state.adapter_for(&harness_id) else {
        return error_response(
            StatusCode::NOT_FOUND,
            "unknown_harness",
            "The selected harness is not available",
            None,
        );
    };
    let workspace = match state.workspaces().get(workspace_id).await {
        Ok(workspace) => workspace,
        Err(error) => return workspace_refusal(error),
    };
    let chat = state.chats().create(adapter.as_ref(), workspace);
    if let Some(id)=body.get("botId").and_then(Value::as_str){
        let Some(bot)=state.boards().bot(id).filter(|bot|bot.harness_id==adapter.id())else{return error_response(StatusCode::FORBIDDEN,"bot_mismatch","This bot does not run on the selected harness",None)};
        chat.attach_bot(&bot.id,&bot.name,&bot.harness_id);
    }
    // The start screen's own picks apply before any model call, through the same patch a running
    // chat takes — so a pick the harness refuses refuses the chat, and no chat is left claiming a
    // model it never got.
    let mut patch = serde_json::Map::new();
    for key in ["model", "thinkingLevel", "agent"] {
        if let Some(value) = body.get(key).and_then(|v| v.as_str()).filter(|v| !v.is_empty()) {
            patch.insert(key.to_string(), Value::String(value.to_string()));
        }
    }
    if !patch.is_empty() {
        if let Err((status, code)) = chat.set_config(&Value::Object(patch)) {
            chat.dispose("The chosen model, thinking level, or primary agent was refused");
            state.chats().remove(&chat.chat_id);
            let message = match code {
                "busy" => "The agent is busy",
                "config_rejected" => "The harness refused the choice",
                _ => "This harness has no such setting",
            };
            return error_response(StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST), code, message, None);
        }
    }
    attach_metadata(&state,&chat).await;
    (StatusCode::CREATED, Json(chat.snapshot_json())).into_response()
}

/// `POST /api/chats/resume { harnessId, workspaceId, sessionId }`: open a session the harness
/// already has on disk, with its own record already in it.
///
/// A session the store does not hold is a 404, not a chat with nothing in it: an empty chat that
/// claims to be a session is the one answer a person cannot tell apart from a bug.

/// The user's running chats that a shutdown should carry on at their next explicit open.
pub fn sessions_to_resume<'a>(chats: impl IntoIterator<Item = &'a Arc<Chat>>) -> Vec<String> {
    chats.into_iter().filter_map(|chat| {
        if chat.side_meta().is_some() || chat.bot_identity().is_some() || chat.is_hidden() || !matches!(chat.status(), awui_harness::chats::Status::Running | awui_harness::chats::Status::Starting | awui_harness::chats::Status::Compacting) { return None; }
        chat.session_id()
    }).collect()
}

const RESUME_TEXT: &str = "Resume working.";

/// Only this explicit resume route consumes an intent; app construction never opens work.
fn resume_after_explicit_open(state: &AppState, chat: &Arc<Chat>) {
    if chat.side_meta().is_some() || chat.bot_identity().is_some() || chat.is_hidden() { return; }
    let Some(session_id) = chat.session_id() else { return };
    if state.resume_intents().take(&session_id, now_ms() as f64) && crate::resume_intents::enabled(state.config().config_dir.as_deref()) {
        chat.send(RESUME_TEXT);
    }
}

async fn resume_chat(State(state): State<AppState>, req: Request) -> Response {
    state.harnesses_settled().await;
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let body = match object_body(req, 64 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let field = |name: &str| body.get(name).and_then(|value| value.as_str()).filter(|text| !text.is_empty());
    let (Some(harness_id), Some(workspace_id), Some(session_id)) =
        (field("harnessId"), field("workspaceId"), field("sessionId"))
    else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "harnessId, workspaceId and sessionId must all be non-empty strings",
            None,
        );
    };
    let Some(adapter) = state.adapter_for(harness_id) else {
        return error_response(
            StatusCode::NOT_FOUND,
            "unknown_harness",
            "The selected harness is not available",
            None,
        );
    };
    let workspace = match state.workspaces().get(workspace_id).await {
        Ok(workspace) => workspace,
        Err(error) => return workspace_refusal(error),
    };
    let native = session_id.strip_prefix(&format!("{harness_id}:")).unwrap_or(session_id);
    if let Err(guard) = crate::resume_safety::check_board(&state, adapter.as_ref(),native) {
        return error_response(StatusCode::from_u16(guard.status).unwrap_or(StatusCode::CONFLICT),guard.code,&guard.message,None);
    }
    let side = match crate::resume_safety::side_record(&state,adapter.as_ref(),session_id) {
        Ok(record) => record,
        Err(guard) => return error_response(StatusCode::from_u16(guard.status).unwrap_or(StatusCode::CONFLICT),guard.code,&guard.message,None),
    };
    // The live registry is authoritative: reopening an open session attaches to its writer,
    // instead of constructing a second child that could write the same native session.
    if adapter.hidden_session_ids().contains(native) {
        return error_response(StatusCode::NOT_FOUND, "session_not_found", "Session not found in this harness's own store", None);
    }
    if let Some(chat) = state.chats().live_for(harness_id, native).filter(|chat| !chat.is_closing()) {
        // A parked chat attaches too, with no history read or lease probe: its wake checks those itself.
        resume_after_explicit_open(&state, &chat);
        return Json(chat.snapshot_json()).into_response();
    }
    // A herdr pane already runs this session's harness: a resume here would write the same
    // session file from a second process.
    let asked_anyway = body.get("ignoreHerdr").and_then(Value::as_bool) == Some(true);
    if !asked_anyway
        && let Some(herdr) = state.herdr()
        && let Some(pane) = herdr.by_session().await.get(session_id)
        && state.chats().live_for(harness_id, native).is_none()
    {
        return error_response(
            StatusCode::CONFLICT,
            "open_in_herdr",
            &format!("This session is open in herdr (pane {}, {}): opening it here as well would run a second writer on the same session", pane.pane_id, pane.status),
            None,
        );
    }
    // A handover locked this session: resuming here would be the second writer it forbids,
    // unless the client says it is reclaiming the lock.
    let reclaiming = body.get("reclaim").and_then(Value::as_bool) == Some(true);
    if !reclaiming && state.handovers().has(session_id) {
        let command = state.handovers().get(session_id).unwrap_or_else(|| "its command is no longer retained".to_string());
        return error_response(
            StatusCode::CONFLICT,
            "session_handed",
            &format!("This session was handed to a terminal ({command}); reclaim it before resuming it here"),
            None,
        );
    }
    if reclaiming {
        state.handovers().take(session_id);
        state.invalidate_sessions();
    }
    // Reading a saved transcript is synchronous file work, and the lease probe can wait
    // on a harness subprocess: both run on a blocking worker, never an async one. A
    // failed blocking read reads as no history, which the empty check below refuses.
    let (history, known) = {
        let reader = adapter.clone();
        let probe_state = state.clone();
        let cwd = std::path::PathBuf::from(&workspace.path);
        let native_owned = native.to_string();
        match tokio::task::spawn_blocking(move || {
            if let Err(guard) = crate::resume_safety::check_lease(&probe_state, reader.as_ref(), &native_owned) { return Err(guard); }
            let history = awui_core::envelope::visible_items(reader.history(&cwd, &native_owned));
            // A session nobody has said anything in is a chat with nothing in it, not a missing one: the
            // harness's own list says which.
            let known = !history.is_empty() || reader.replays_on_open()
                || reader.recent_sessions(std::slice::from_ref(&cwd), 1000).iter().any(|row| row.native_id == native_owned);
            Ok((history, known))
        }).await {
            Ok(Ok(read)) => read,
            Ok(Err(guard)) => return error_response(StatusCode::from_u16(guard.status).unwrap_or(StatusCode::CONFLICT),guard.code,&guard.message,None),
            Err(_) => (Vec::new(), adapter.replays_on_open()),
        }
    };
    // A harness that replays a loaded session over the wire needs no file read here: its record
    // arrives as events, so an empty history is not a missing session.
    if !known {
        return error_response(
            StatusCode::NOT_FOUND,
            "session_not_found",
            "Session not found in this harness's own store",
            None,
        );
    }
    // Another open may have taken this session while its transcript was being read: attach to it.
    let options = side.as_ref().map(|_| awui_harness::chats::Chats::side_options(adapter.as_ref()));
    let (chat, created) = state.chats().attach_or_create(adapter.as_ref(), workspace, native, history, options);
    if !created {
        resume_after_explicit_open(&state, &chat);
        return Json(chat.snapshot_json()).into_response();
    }
    if let Some(record) = side {
        state.side_chats().opened(&record.id);
        chat.attach_side(awui_harness::chats::SideMeta { id: record.id, parent_session_id: record.parent_session_id, read_only: record.read_only, context_mode: record.context_mode, anchor_turn: record.anchor_turn, through_turn: record.through_turn, inherited_turns: record.inherited_turns, created_at: record.created_at });
    }
    attach_metadata(&state,&chat).await;
    resume_after_explicit_open(&state, &chat);
    (StatusCode::CREATED, Json(chat.snapshot_json())).into_response()
}

/// `GET /api/chats/{id}/commands`: the slash commands this harness offers, with `/rewind-to`
/// dropped — that one belongs to Edit and Retry, and run by hand it would move the session behind
/// the chat's back.
async fn chat_commands(State(state): State<AppState>, axum::extract::Path(id): axum::extract::Path<String>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let chat = match chat_or_404(&state, &id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    let commands: Vec<Value> = chat
        .commands()
        .into_iter()
        .filter(|command| command.get("name").and_then(|n| n.as_str()) != Some("rewind-to"))
        .collect();
    Json(json!({ "commands": commands })).into_response()
}

/// `POST /api/chats/{id}/models/refresh`: re-read the models the harness offers, and answer the
/// config that follows so the picker can draw the new list.
async fn chat_models_refresh(State(state): State<AppState>, axum::extract::Path(id): axum::extract::Path<String>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    match chat_or_404(&state, &id) {
        Ok(chat) => Json(chat.refresh_models()).into_response(),
        Err(response) => response,
    }
}

/// `POST /api/chats/{id}/rotate`: continue in a fresh native session in the same harness.
/// The old chat stays open and untouched; only the fresh session's model and thinking level follow.
async fn rotate_chat(State(state): State<AppState>, axum::extract::Path(id): axum::extract::Path<String>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") { return refusal; }
    let source = match chat_or_404(&state,&id) { Ok(chat)=>chat,Err(response)=>return response };
    if source.side_id().is_some() { return error_response(StatusCode::CONFLICT,"side_chat_action","Not available in a side chat.",None); }
    let Some(adapter)=state.adapter_for(&source.harness_id) else{return error_response(StatusCode::NOT_FOUND,"unknown_harness","The selected harness is not available",None)};
    if !adapter.capabilities().supports_handoff { return error_response(StatusCode::BAD_REQUEST,"unsupported",&format!("{} cannot start a session from a transcript: compact instead",adapter.display_name()),None); }
    if !matches!(source.status(),awui_harness::chats::Status::Idle|awui_harness::chats::Status::Error) { return error_response(StatusCode::CONFLICT,"busy","Wait until the agent is idle",None); }
    let snapshot=source.snapshot();
    let seed=awui_harness::handoff::to_seed(&source.whole_items(),Some(source.title()),snapshot.get("todos").and_then(Value::as_array).cloned().unwrap_or_default(),None,None,false);
    if source.session_id().is_none() { return error_response(StatusCode::CONFLICT,"not_started","This chat has no session to carry over yet",None); }
    if seed.is_empty() { return error_response(StatusCode::BAD_REQUEST,"empty_seed","There is nothing to carry over yet",None); }
    let fresh=match state.chats().rotate(&source,adapter.as_ref()) {Ok(chat)=>chat,Err(error)=>return error_response(StatusCode::BAD_GATEWAY,"rotate_failed",&format!("{} could not start a session from this transcript: {error}",adapter.display_name()),None)};
    state.chats().announce(&fresh);
    (StatusCode::CREATED,Json(json!({"snapshot":fresh.snapshot_json()}))).into_response()
}

/// `POST /api/chats/{id}/restart`: stop the harness child and open the same session again, in the
/// same project. The conversation is the harness's own file, so it comes back with the chat; what
/// is new is the process. A run in progress is refused rather than killed under the person's hand.
async fn restart_chat(State(state): State<AppState>, axum::extract::Path(id): axum::extract::Path<String>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let old = match chat_or_404(&state, &id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    if !matches!(old.status(), awui_harness::chats::Status::Idle | awui_harness::chats::Status::Error) {
        return error_response(StatusCode::CONFLICT, "busy", "Wait until the agent is idle", None);
    }
    let Some(session_id) = old.session_id().filter(|id| !id.is_empty()) else {
        return error_response(StatusCode::CONFLICT, "no_session", "This chat has no saved session to restart yet", None);
    };
    // The session id is the adapter's own, prefixed by the harness: the harness is the prefix.
    let prefix = format!("{}:", old.harness_id);
    let Some(native) = session_id.strip_prefix(&prefix) else {
        return error_response(StatusCode::CONFLICT, "no_session", "This chat has no saved session to restart yet", None);
    };
    if native.is_empty() {
        return error_response(StatusCode::CONFLICT, "no_session", "This chat has no saved session to restart yet", None);
    }
    let Some(adapter) = state.adapter_for(&old.harness_id) else {
        return error_response(StatusCode::NOT_FOUND, "unknown_harness", "The selected harness is not available", None);
    };
    // A handover survives the old child's disposal. Restarting it here would silently reclaim
    // the native CLI's lease and start a second writer; the explicit sessions/reclaim route owns that.
    if state.handovers().has(&session_id) {
        let command=state.handovers().get(&session_id).unwrap_or_else(||"its command is no longer retained".to_string());
        return error_response(StatusCode::CONFLICT,"session_handed",&format!("This session was handed to a terminal ({command}); reclaim it before resuming it here"),None);
    }
    // Nothing is closed until the record is in hand: a failed read leaves the chat as it was.
    let Some(history) = read_history(&adapter, &old.workspace.path, native).await else {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "history_failed", "This session's transcript could not be read", None);
    };
    // The old child lets go of the session before another opens it: one live writer per session.
    let Some(chat) = state.chats().replace(&old, adapter.as_ref(), native, history) else {
        return error_response(StatusCode::CONFLICT, "busy", "Wait until the agent is idle", None);
    };
    attach_metadata(&state,&chat).await;
    Json(chat.snapshot_json()).into_response()
}

/// Attach an ordinary open to the task records, without starting a second harness writer.
/// A delegated child already has a session; its lineage is recovered from the native id.
async fn attach_metadata(state:&AppState,chat:&Arc<Chat>){if let Some(service)=state.orchestration(){service.attach_chat(chat).await;}}

/// An ordinary chat route or SSE stream serves only a listed chat's transcript.
pub(crate) fn chat_or_404(state: &AppState, id: &str) -> Result<Arc<Chat>, Response> {
    state.chats().get(id).ok_or_else(|| {
        error_response(StatusCode::NOT_FOUND, "chat_not_found", "No such chat", None)
    })
}

/// `GET /api/chats/{id}`: the whole chat as the page draws it.
pub(crate) async fn get_chat(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    match chat_or_404(&state, &id) {
        Ok(chat) => {
            let snapshot = if chat.side_id().is_none()
                && let Some(session) = chat.session_id()
            {
                // A parent's children are part of its snapshot, even on a process that has just
                // read them from the state folder: the panel needs no second fetch.
                chat.snapshot_json_with_side_chats(side_list_of(&state, &session))
            } else {
                chat.snapshot_json()
            };
            Json(snapshot).into_response()
        }
        Err(response) => response,
    }
}

/// Resolve a harness callback's scoped page token without exposing the token map.
pub(crate) fn render_token_chat(state: &AppState, token: &str) -> Option<Arc<Chat>> {
    let id=state.inner.render_tokens.lock().ok()?.get(token)?.clone();
    state.chats().get(&id)
}

impl AppState {
    /// Mint this chat's scoped render token through the same map the launch env hook fills.
    /// Tests exercise the agent's own callback without a harness launch; production mints
    /// inside the hook, so a token never travels outside its one chat.
    pub fn render_token_for(&self, chat_id: &str) -> String {
        let token=rand::random::<[u8;32]>().iter().map(|byte|format!("{byte:02x}")).collect::<String>();
        if let Ok(mut tokens)=self.inner.render_tokens.lock(){tokens.insert(token.clone(),chat_id.to_string());}
        token
    }
}

/// `POST /api/chats/{id}/messages { text }`: accepted, then streamed.
/// The render tool saves a bounded immutable document to this chat's own store.
async fn render_document(State(state):State<AppState>,path:Option<axum::extract::Path<String>>,req:Request)->Response {
    let token=req.headers().get("x-awui-render-token").and_then(|value|value.to_str().ok()).unwrap_or("");
    let chat_id=path.map(|path|path.0);
    let chat=render_token_chat(&state,token).filter(|chat|chat_id.as_deref().is_none_or(|expected|expected==chat.chat_id));
    let Some(chat)=chat else{return error_response(StatusCode::FORBIDDEN,"bad_render_token","Not a live chat's render token",None);};
    let body=match object_body(req,600*1024).await{Ok(body)=>body,Err(response)=>return response};
    let title=body.get("title").and_then(Value::as_str).unwrap_or("HTML").trim().to_string();
    let Some(html)=body.get("html").and_then(Value::as_str)else{return error_response(StatusCode::BAD_REQUEST,"bad_render","Empty or oversized HTML document",None);};
    let Some(height)=body.get("height").and_then(Value::as_f64)else{return error_response(StatusCode::BAD_REQUEST,"bad_render","The page height must be numeric",None);};
    let reference=match crate::html_render::save(&state.config().state_dir,html,&title,height){Ok(reference)=>reference,Err(error)=>return error_response(StatusCode::BAD_REQUEST,"bad_render",error.as_str(),None)};
    if let Some((bot_id,_,_))=chat.bot_identity() {
        let owner=crate::pinned_pages::Owner{kind:crate::pinned_pages::OwnerKind::Bot,id:bot_id.clone()};
        if let Err(error)=state.pages().add(&owner,reference.clone(),"chat",crate::security::now_ms(),true).await {eprintln!("awui pages: page version could not be saved: {}",error.message);}
    }
    Json(json!({"id":reference["id"],"url":format!("/api/chats/{}/html-render/{}",chat.chat_id,reference["id"].as_str().unwrap_or(""))})).into_response()
}

pub(crate) async fn send_message(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let chat = match chat_or_404(&state, &id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    let body = match read_json_body(req, MAX_MESSAGE_BODY).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let text = body.get("text").and_then(|v| v.as_str()).unwrap_or("");
    if text.trim().is_empty() || text.chars().count() > MAX_MESSAGE_CHARS {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "text: must be 1-100000 characters",
            None,
        );
    }
    let raw_images = match attached_images(&body) {
        Ok(images) => images,
        Err(response) => return response,
    };
    let prepared = crate::paste_store::name_pastes(&chat.chat_id, body.get("attachments"), text)
        .and_then(|text| crate::paste_store::prepare_images(&chat.chat_id, &text, &raw_images, &chat.config_json()));
    let (text, mut images) = match prepared {
        Ok(prepared) => prepared,
        Err(error) => return paste_refusal(error),
    };
    let text = text.as_str();
    let mode = body
        .get("mode")
        .and_then(|v| v.as_str())
        .unwrap_or("normal")
        .to_string();
    // there, so a session found on disk is browsed rather than listed until someone
    // works in it (session-marks.ts's `noteWorked`).
    if let Some(session_id) = chat.session_id() {
        state.session_marks().note_worked_async(&session_id).await;
    }
    // Steering and a follow-up are prompts inside or after a run, not new turns: a chat takes
    // them through its own queue, and a harness without one says so.
    if mode != "normal" {
        match chat.send_mode_with_images(text, &mode, std::mem::take(&mut images)).await {
            Ok(()) => {
                state.chats().announce(&chat);
                return (StatusCode::ACCEPTED, Json(json!({ "accepted": true, "mode": mode }))).into_response();
            }
            Err((status, code)) => {
                let message = match code {
                    "not_running" => "Nothing is running to take that",
                    "busy" => "The agent is busy; steer, queue a follow-up, or stop it first",
                    _ => "This harness cannot do that",
                };
                return error_response(StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST), code, message, None);
            }
        }
    }
    // The composer's "Compact" chip: compact before this prompt goes, and only then send it.
    // Compaction reports its own failure as a notice; the message goes either way.
    if body.get("compactFirst").and_then(Value::as_bool) == Some(true)
        && matches!(chat.status(), awui_harness::chats::Status::Idle)
    {
        let compacting = chat.clone();
        let _ = tokio::task::spawn_blocking(move || compacting.compact(None)).await;
        // A long chat takes minutes to compact, and a prompt sent into the middle of it is refused or lost.
        // The bound only frees a send whose harness never says it finished.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(600);
        while chat.status() == awui_harness::chats::Status::Compacting && std::time::Instant::now() < deadline {
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
    }
    // A run in progress refuses an ordinary prompt: the page offers steering, a follow-up, or a
    // stop instead, as the reference's `busy` does.
    if chat.status().is_busy() {
        return error_response(
            StatusCode::CONFLICT,
            "busy",
            "The agent is busy; steer, queue a follow-up, or stop it first",
            None,
        );
    }
    // The status says busy before the snapshot, as the reference's send does: the checkpoint is
    // a git operation, and a client that waits for the run to start must not see idle through it.
    if !chat.mark_running() {
        return error_response(StatusCode::CONFLICT, "handoff_running", "This chat is being handed off", None);
    }
    // The snapshot a prompt's restore would need is taken before the prompt goes: after it, the
    // files it changed are already the ones a restore would keep.
    chat.checkpoint_before(&text).await;
    chat.send_with_images(text, images);
    // The row's marks travel with it, so an open sidebar places it without a reload.
    state.chats().announce(&chat);
    (
        StatusCode::ACCEPTED,
        Json(json!({ "accepted": true, "mode": mode })),
    )
        .into_response()
}

/// `POST /api/chats/{id}/abort`: stop the run.
pub(crate) async fn abort_chat(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let chat = match chat_or_404(&state, &id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    chat.abort();
    (StatusCode::ACCEPTED, Json(json!({ "accepted": true }))).into_response()
}
/// `POST /api/chats/{id}/continue-at`: schedule (or cancel with `at: null`) the
/// carry-on a user asked for after a usage limit resets. The timer is the server's.
async fn continue_at_chat(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") { return refusal; }
    let body = match object_body(req, 4096).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let at = match body.get("at") {
        Some(Value::Null) | None => None,
        Some(value) => match value.as_i64() {
            Some(at) => Some(at),
            None => return error_response(StatusCode::BAD_REQUEST, "bad_continue", "at must be an epoch in milliseconds or null", None),
        },
    };
    let chat = match chat_or_404(&state, &id) { Ok(chat) => chat, Err(response) => return response };
    match chat.schedule_continue(at) {
        Ok(set) => {
            if set.is_some() && let Some(offer) = state.inner.fallback_offers.lock().ok().and_then(|mut offers| offers.remove(&id)) {
                chat.fallback_notice(&offer.id(), "Waiting until the usage limit resets.", None, None);
            }
            Json(json!({ "ok": true, "continueAt": set })).into_response()
        }
        Err((410, code)) => error_response(StatusCode::GONE, code, "This chat was closed", None),
        Err((_, code)) => error_response(StatusCode::BAD_REQUEST, code, "That time has passed or is further away than a month", None),
    }
}


/// `POST /api/chats/{id}/dispose`: close the chat; its session file stays.
async fn dispose_chat(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let chat = match chat_or_404(&state, &id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    chat.dispose("Closed by user");
    state.chats().remove(&id);
    Json(json!({ "disposed": true })).into_response()
}

/// The last event a client saw, from `Last-Event-ID` or `?lastEventId=`.
fn last_event_id(req: &Request) -> Option<u64> {
    let header = req
        .headers()
        .get("last-event-id")
        .and_then(|v| v.to_str().ok());
    let raw = header
        .map(str::to_string)
        .or_else(|| query_param(req, "lastEventId"));
    let raw = raw?;
    if raw.is_empty() || raw.len() > 15 || !raw.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    raw.parse().ok()
}

/// Write one SSE frame, waiting for room when the client is slow. Awaiting capacity bounds the
/// memory a slow viewer can hold; dropping on a full channel used to close the stream mid-replay.
async fn send_sse_frame(
    tx: &tokio::sync::mpsc::Sender<Result<bytes::Bytes, std::io::Error>>,
    encoder: &mut Option<flate2::write::GzEncoder<Vec<u8>>>,
    frame: bytes::Bytes,
) -> bool {
    let out = match encoder {
        Some(encoder) => {
            use std::io::Write;
            if encoder.write_all(&frame).is_err() {
                return false;
            }
            let _ = encoder.flush();
            bytes::Bytes::from(std::mem::take(encoder.get_mut()))
        }
        None => frame,
    };
    tx.send(Ok(out)).await.is_ok()
}
/// One chat's stream: a `retry`, the replay, then live frames and heartbeats.
async fn chat_events(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    if id.starts_with("r-")
        && state.computers().is_some_and(|computers|computers.remotes.contains(&id))
    {
        return crate::computers::remote_chats::events(State(state),axum::extract::Path(id),req).await;
    }
    let chat = match chat_or_404(&state, &id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    let last = last_event_id(&req);
    // Where a client cannot resume — no cursor at all, or one outside the replay window —
    // the stream opens with the whole chat: a client never has to guess what it missed.
    // A cursor still inside the window replays just the frames it missed instead.
    let (replay, mut live, resumable) = chat.subscribe(last);
    // One more stream is watching: the count is said once it settles.
    chat.note_viewers();
    let opening = if resumable {
        None
    } else {
        Some(chat.snapshot_frame())
    };
    // A chat's first frame is its whole snapshot, the largest thing a phone loads:
    // a client that asks for compression (`?z=1`) gets the frames as gzip, flushed
    // after each one (compress.ts's gzipEventStream).
    let wants_gzip = query_param(&req, "z").as_deref() == Some("1")
        && req
            .headers()
            .get(header::ACCEPT_ENCODING)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| {
                value
                    .split(',')
                    .any(|part| part.trim().split(';').next().unwrap_or("") == "gzip")
            });
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<bytes::Bytes, std::io::Error>>(64);
    tokio::spawn(async move {
        // One gzip stream for the whole response: each frame is flushed as it is made.
        let mut encoder = wants_gzip
            .then(|| flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::new(4)));
        if !send_sse_frame(&tx, &mut encoder, bytes::Bytes::from_static(b"retry: 2000\n\n")).await {
            return;
        }
        // The stream joined before the snapshot was written, so events up to its id are in both: they are not sent twice.
        let mut covered = 0;
        if let Some(opening) = opening {
            covered = opening.id;
            if !send_sse_frame(&tx, &mut encoder, opening.bytes()).await {
                return;
            }
        }
        for frame in replay {
            if !send_sse_frame(&tx, &mut encoder, frame.bytes()).await {
                return;
            }
        }
        let mut heartbeat = tokio::time::interval(std::time::Duration::from_millis(heartbeat_ms()));
        heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                frame = live.recv() => match frame {
                    Ok(frame) if frame.id <= covered => {}
                    Ok(frame) => {
                        if !send_sse_frame(&tx, &mut encoder, frame.bytes()).await {
                            return;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        // The client's chat stream has fallen behind the broadcast. A partial
                        // replay cannot rebuild its transcript, so send a fresh snapshot at the
                        // current log cursor. The client replaces its state rather than guessing
                        // which item deltas disappeared while this socket was backpressured.
                        let opening = chat.snapshot_frame();
                        covered = opening.id;
                        if !send_sse_frame(&tx, &mut encoder, opening.bytes()).await {
                            return;
                        }
                        continue;
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                },
                _ = heartbeat.tick() => {
                    if !send_sse_frame(&tx, &mut encoder, bytes::Bytes::from_static(b"event: heartbeat\ndata: {}\n\n")).await {
                        return;
                    }
                }
            }
        }
    });
    let body = axum::body::Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(rx));
    let mut response = Response::new(body);
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream; charset=utf-8"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache, no-store, no-transform"),
    );
    headers.insert(header::CONNECTION, HeaderValue::from_static("keep-alive"));
    headers.insert(
        header::HeaderName::from_static("x-accel-buffering"),
        HeaderValue::from_static("no"),
    );
    if wants_gzip {
        headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
        headers.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    }
    response
}


/// `GET /api/guests/:harnessId/:nativeId`: the live links of one session.
async fn list_guests(
    State(state): State<AppState>,
    axum::extract::Path((harness_id, native_id)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    Json(json!({ "guests": state.guests().list(Some(&harness_id), Some(&native_id)) }))
        .into_response()
}

/// `POST /api/guests/:harnessId/:nativeId { workspaceId }`: one expiring link.
async fn create_guest(
    State(state): State<AppState>,
    axum::extract::Path((harness_id, native_id)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let body = match read_json_body(req, 8 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(workspace_id) = body.get("workspaceId").and_then(|v| v.as_str()) else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_target",
            "The selected chat's project is required",
            None,
        );
    };
    if native_id.is_empty() || native_id.len() > 512 {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_target",
            "This is not a signed-in native session",
            None,
        );
    }
    let Some(adapter) = state.adapter_for(&harness_id) else {
        return error_response(
            StatusCode::NOT_FOUND,
            "unknown_harness",
            "The selected harness is not available",
            None,
        );
    };
    let _ = adapter;
    let workspace = match state.workspaces().get(workspace_id).await {
        Ok(workspace) => workspace,
        Err(error) => return workspace_refusal(error),
    };
    let Some(chat) = state.chats().live_for(&harness_id, &native_id) else {
        return error_response(
            StatusCode::NOT_FOUND,
            "unknown_session",
            "No open chat holds that session",
            None,
        );
    };
    match state
        .guests()
        .create(&harness_id, &native_id, workspace, &chat.title())
    {
        Ok((guest, token)) => {
            Json(json!({ "guest": guest, "url": format!("/guest/{token}") })).into_response()
        }
        Err(error) => guest_refusal(error),
    }
}

/// `POST /api/guests/redeem { token }`: one browser claims the link.
async fn redeem_guest(State(state): State<AppState>, req: Request) -> Response {
    let trusted = trusted_of(&req);
    let Some(trusted) = trusted else {
        return error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "Internal error",
            None,
        );
    };
    let old_key = state
        .security()
        .guest_browser_key(&trusted.headers, &trusted.trust.authority);
    let body = match read_json_body(req, 8 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let token = body.get("token").and_then(|v| v.as_str()).unwrap_or("");
    match state.guests().redeem(token, old_key.as_deref()) {
        Ok((view, browser_key)) => {
            let cookie = state.security().issue_guest_cookie(
                &trusted.trust.authority,
                trusted.trust.kind == HostKind::Remote,
                &browser_key,
                now_millis(),
            );
            let mut response = Json(json!({ "guest": view })).into_response();
            response.headers_mut().insert(
                header::SET_COOKIE,
                HeaderValue::from_str(&cookie).unwrap_or(HeaderValue::from_static("")),
            );
            response
        }
        Err(error) => guest_refusal(error),
    }
}

/// The guest cookie's browser key, or the 401 a stranger gets.
fn guest_key(state: &AppState, req: &Request) -> Result<String, Response> {
    let trusted = trusted_of(req).ok_or_else(|| {
        error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "Internal error",
            None,
        )
    })?;
    state
        .security()
        .guest_browser_key(&trusted.headers, &trusted.trust.authority)
        .ok_or_else(|| {
            error_response(
                StatusCode::UNAUTHORIZED,
                "guest_required",
                "No active guest session admitted",
                None,
            )
        })
}

/// `GET /api/guest`: the guest's own link as it reads it.
async fn guest_view(State(state): State<AppState>, req: Request) -> Response {
    let key = match guest_key(&state, &req) {
        Ok(key) => key,
        Err(response) => return response,
    };
    match state.guests().session(&key) {
        Ok(view) => Json(view).into_response(),
        Err(error) => guest_refusal(error),
    }
}

/// `GET /api/guest/history`: only the chat's own words, bounded.
async fn guest_history_route(State(state): State<AppState>, req: Request) -> Response {
    let key = match guest_key(&state, &req) {
        Ok(key) => key,
        Err(response) => return response,
    };
    let view = match state.guests().session(&key) {
        Ok(view) => view,
        Err(error) => return guest_refusal(error),
    };
    let (harness,native)=match state.guests().target(&view.id){Ok(target)=>target,Err(error)=>return guest_refusal(error)};
    let live = state.chats().live_for(&harness, native.as_str());
    let items = match &live {
        Some(chat) => chat.with_items(guest_history),
        None => {
            let stored = match (state.adapter_for(&harness), state.guests().workspace_path(&view.id)) {
                (Some(adapter), Some(cwd)) => {
                    let reader = adapter.clone();
                    let cwd = std::path::PathBuf::from(&cwd);
                    let native_id = native.clone();
                    tokio::task::spawn_blocking(move || reader.history(&cwd, &native_id)).await.ok().map(awui_core::envelope::visible_items).unwrap_or_default()
                }
                _ => Vec::new(),
            };
            guest_history(&stored)
        }
    };
    Json(json!({
        "title": view.title,
        "harnessId": view.harness_id,
        "workspaceName": view.workspace_name,
        "history": items,
        "expiresAt": view.expires_at,
    }))
    .into_response()
}

/// `POST /api/guest/messages { text, requestId }`: queued for the owner's review.
async fn offer_guest_message(State(state): State<AppState>, req: Request) -> Response {
    let key = match guest_key(&state, &req) {
        Ok(key) => key,
        Err(response) => return response,
    };
    let body = match read_json_body(req, 16 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(text) = body.get("text").and_then(|v| v.as_str()) else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "Guest needs bounded text and a retry id",
            None,
        );
    };
    let Some(request_id) = body.get("requestId").and_then(|v| v.as_str()) else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "Guest needs bounded text and a retry id",
            None,
        );
    };
    match state.guests().offer(&key, request_id, text) {
        Ok(()) => (
            StatusCode::ACCEPTED,
            Json(json!({ "accepted": "owner_review" })),
        )
            .into_response(),
        Err(error) => guest_refusal(error),
    }
}

/// `POST /api/guests/:id/messages/:messageId/send`: the owner releases one message.
async fn send_guest_message(
    State(state): State<AppState>,
    axum::extract::Path((id, message_id)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let Some(text) = state.guests().claim(&id, &message_id) else {
        return error_response(
            StatusCode::NOT_FOUND,
            "guest_message_missing",
            "No queued guest message to release",
            None,
        );
    };
    let Ok((harness_id, native_id)) = state.guests().target(&id) else {
        return error_response(
            StatusCode::GONE,
            "guest_expired",
            "This invitation has expired",
            None,
        );
    };
    let Some(chat) = state.chats().live_for(&harness_id, &native_id) else {
        state.guests().requeue(&id, &message_id);
        return error_response(
            StatusCode::NOT_FOUND,
            "unknown_session",
            "No open chat holds that session",
            None,
        );
    };
    chat.send_as(&text, Some("guest"));
    state.guests().mark_sent(&id, &message_id);
    Json(json!({ "ok": true })).into_response()
}

/// `POST /api/guests/:id/messages/:messageId/dismiss`: drop it unanswered.
async fn dismiss_guest_message(
    State(state): State<AppState>,
    axum::extract::Path((id, message_id)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    if state.guests().dismiss(&id, &message_id) {
        Json(json!({ "ok": true })).into_response()
    } else {
        error_response(
            StatusCode::NOT_FOUND,
            "guest_message_missing",
            "No queued guest message to dismiss",
            None,
        )
    }
}

/// `DELETE /api/guests/{id}`: revoke the link now.
async fn revoke_guest(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    if state.guests().revoke(&id) {
        Json(json!({ "ok": true })).into_response()
    } else {
        error_response(
            StatusCode::NOT_FOUND,
            "guest_not_found",
            "No active guest invitation is available to revoke",
            None,
        )
    }
}

/// Whether this request is the machine itself, and not a device that merely arrives
/// over loopback (Tailscale Serve): the check every machine-only route makes first.
fn on_this_machine(trusted: Option<&Trusted>) -> bool {
    trusted.is_some_and(|trusted| {
        trusted.trust.local
            && trusted.trust.kind != HostKind::Remote
            && !trusted.headers.contains_key("tailscale-user-login")
    })
}

pub(crate) fn require_this_machine(trusted: Option<&Trusted>, message: &str) -> Option<Response> {
    if on_this_machine(trusted) {
        return None;
    }
    Some(error_response(
        StatusCode::FORBIDDEN,
        "local_only",
        message,
        None,
    ))
}

pub(crate) const MACHINE_CHECKOUT: &str =
    "Changing this machine's git checkout or pull requests needs the machine itself";

/// A feature whose machine-only gate is ported but whose work is not: the local
/// client is told so plainly instead of seeing a route that does not exist.
pub(crate) fn not_ported(what: &str) -> Response {
    error_response(
        StatusCode::NOT_IMPLEMENTED,
        "not_implemented",
        &format!("{what} is not ported to the Rust server yet"),
        None,
    )
}

/// `PUT /api/settings`: validated writes to config.yml. Harness launch fields are machine-only
/// and refused before anything is written, as the TypeScript server does.
async fn put_settings(State(state): State<AppState>, req: Request) -> Response {
    let trusted = trusted_of(&req);
    let body = match object_body(req, 1024 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    if body.as_object().is_some_and(|object| object.keys().any(|key| key.starts_with("voice"))) {
        if let Some(refusal) = require_grant(&state, trusted.as_ref(), "settings.manage")
            .or_else(|| require_this_machine(trusted.as_ref(), "Voice settings can only be changed on the machine running the server"))
        {
            return refusal;
        }
    }
    // Memory capture settings pick an outbound endpoint and its key: this machine only.
    if body.as_object().is_some_and(|object| object.keys().any(|key| key.starts_with("memoryCapture"))) {
        if let Some(refusal) = require_grant(&state, trusted.as_ref(), "settings.manage")
            .or_else(|| require_this_machine(trusted.as_ref(), "Memory capture settings can only be changed on the machine running the server"))
        {
            return refusal;
        }
    }
    let touches_launch = ["harnessLaunch", "harnessInstances", "acpAgents"]
        .iter()
        .any(|key| body.get(*key).is_some());
    if touches_launch
        && let Some(refusal) = require_this_machine(
            trusted.as_ref(),
            "A harness's command, arguments, environment and instances can only be changed on the machine running the server",
        )
    {
        return refusal;
    }
    let Some(file) = awui_core::settings_edit::config_file(state.config().config_dir.as_deref())
    else {
        return error_response(
            StatusCode::CONFLICT,
            "no_settings_folder",
            "This server runs without a settings folder (AWUI_CONFIG_DIR is empty)",
            None,
        );
    };
    let patch = body.as_object().cloned().unwrap_or_default();
    // A device must not shut itself out: a remote session cannot move the server to
    // loopback, drop the host it arrives through, or leave its own login off the list.
    if let Some(lockout) = device_lockout(&state, trusted.as_ref(), &patch) {
        return error_response(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_settings",
            &lockout,
            None,
        );
    }
    if let Err(error) = awui_core::settings_edit::write_patch(&file, &patch) {
        if error.kind == awui_core::settings_edit::SettingsErrorKind::Conflict {
            return error_response(StatusCode::CONFLICT, "settings_conflict", &error.message, None);
        }
        let schema = error.kind == awui_core::settings_edit::SettingsErrorKind::Schema;
        return error_response(
            if schema {
                StatusCode::BAD_REQUEST
            } else {
                StatusCode::UNPROCESSABLE_ENTITY
            },
            if schema {
                "invalid_request"
            } else {
                "invalid_settings"
            },
            &error.message,
            None,
        );
    }
    if patch.get("autoResume").and_then(serde_json::Value::as_bool) == Some(false) { state.resume_intents().clear(); }
    if patch.contains_key("acpAgents") {
        let saved = state.user_config().map(|config| config.config.acp_agents).unwrap_or_default();
        let pending = state.sync_acp_agents(&saved);
        if !pending.is_empty() { state.log(&format!("ACP agents still in use wait for a restart: {}", pending.join(", "))); }
    }
    let values = settings_values(&state);
    // The file has just been rewritten, so the lists are read against what this server
    // started with: a field this save changed says it waits for a restart.
    let (restart_pending, env_overrides) = settings_meta(&state);
    Json(json!({
        "editable": trusted.as_ref().is_some_and(|trusted| trusted.trust.local),
        "writable": true,
        "values": values,
        "restartPending": restart_pending,
        "envOverrides": env_overrides,
        "canRestart": std::env::var_os("INVOCATION_ID").is_some(),
        "harnessDefaultOrder": state.harnesses().iter().map(|row| row.id.clone()).collect::<Vec<_>>(),
        "launchEditable": trusted.as_ref().is_some_and(|t| t.trust.local && t.trust.kind != HostKind::Remote && !t.headers.contains_key("tailscale-user-login")),
    }))
    .into_response()
}

/// `POST /api/settings/acp/detect { commands }`: which of these names this machine can run.
async fn acp_detect(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "settings.manage") {
        return refusal;
    }
    if let Some(refusal) = require_this_machine(
        trusted_of(&req).as_ref(),
        "Detecting this machine's commands can only be done on the machine running the server",
    ) {
        return refusal;
    }
    let body = match read_json_body(req, 16 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(commands) = body.get("commands").and_then(|v| v.as_array()) else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "commands: must be a list of names",
            None,
        );
    };
    if commands.len() > 64 {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "commands: at most 64 names",
            None,
        );
    }
    let mut found = serde_json::Map::new();
    for command in commands {
        let Some(name) = command.as_str() else {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "commands: must be a list of names",
                None,
            );
        };
        found.insert(name.to_string(), json!(command_on_path(name)));
    }
    Json(json!({ "found": found })).into_response()
}

/// Whether a command is an executable file this machine can run (a path is checked
/// as it is; a bare name is looked up on PATH).
#[cfg(windows)]
fn command_on_path(command: &str) -> bool {
    if command.is_empty() || command.len() > 4096 { return false; }
    let given = awui_core::platform::expand_home(command, &awui_core::platform::home_dir());
    awui_core::process::program(&given.to_string_lossy(), None).is_file()
}

#[cfg(not(windows))]
fn command_on_path(command: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let executable = |path: &std::path::Path| {
        std::fs::metadata(path)
            .map(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    };
    if command.is_empty() || command.len() > 4096 {
        return false;
    }
    if command.contains('/') {
        let path = awui_core::platform::expand_home(command, &awui_core::platform::home_dir());
        return executable(&path);
    }
    std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path).any(|dir| {
            let candidate = dir.join(command);
            executable(&candidate)
        })
    })
}

/// `GET /api/model-scores`: the Compare chart's scores; off, nothing is fetched and the answer says so.
async fn model_scores(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let on = awui_core::user_config::read_user_config(state.config().config_dir.as_deref()).is_ok_and(|read| read.and_then(|read| read.config.model_scores) == Some(true));
    Json(if on { state.inner.model_scores.list().await } else { Default::default() }).into_response()
}

/// `GET /api/settings/acp/registry`: the Add dialog's feed (not ported yet).
async fn acp_registry(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "settings.manage") {
        return refusal;
    }
    if let Some(refusal) = require_this_machine(
        trusted_of(&req).as_ref(),
        "The ACP registry can only be read on the machine running the server",
    ) {
        return refusal;
    }
    // The remote catalogue, bounded and cached a day; a failed fetch falls back to a stale
    // cache, then to `offline` with the dialog's static presets.
    Json(crate::acp_registry::load(&state.config().state_dir).await).into_response()
}

/// `GET /api/settings/acp/registry/icons/{id}.svg`: a proxied icon (not ported yet).
async fn acp_registry_icon(
    State(state): State<AppState>,
    axum::extract::Path(file): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "settings.manage") {
        return refusal;
    }
    if let Some(refusal) = require_this_machine(
        trusted_of(&req).as_ref(),
        "ACP registry icons can only be read on the machine running the server",
    ) {
        return refusal;
    }
    let Some(id) = file.strip_suffix(".svg").filter(|id| !id.is_empty() && id.len() <= 64) else {
        return error_response(StatusCode::NOT_FOUND, "no_icon", "No such registry icon", None);
    };
    match crate::acp_registry::icon(&state.config().state_dir, id).await {
        Some((bytes, content_type, csp)) => {
            let mut response = Response::new(axum::body::Body::from(bytes));
            response.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
            response.headers_mut().insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(csp));
            response
        }
        None => error_response(StatusCode::NOT_FOUND, "no_icon", "No such registry icon", None),
    }
}

/// `POST /api/herdr/focus`: switch herdr's pane, on the machine looking at it.
async fn herdr_focus(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let Some(trusted) = trusted_of(&req) else {
        return error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "Internal error",
            None,
        );
    };
    if !trusted.trust.local {
        return error_response(
            StatusCode::FORBIDDEN,
            "local_only",
            "Only this machine can switch herdr's panes",
            None,
        );
    }
    let Some(herdr) = state.herdr() else {
        return error_response(StatusCode::NOT_FOUND, "herdr_off", "The herdr integration is turned off", None);
    };
    let body = match object_body(req, 16 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(pane_id) = body.get("paneId").and_then(Value::as_str).filter(|id| !id.is_empty() && id.chars().count() <= 200) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "paneId: must be a pane id", None);
    };
    match herdr.focus(pane_id).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(error) if error.starts_with("not_running") || error.starts_with("timeout") => {
            error_response(StatusCode::SERVICE_UNAVAILABLE, "herdr_failed", &format!("herdr: {error}"), None)
        }
        Err(error) => error_response(StatusCode::UNPROCESSABLE_ENTITY, "herdr_failed", &format!("herdr: {error}"), None),
    }
}

async fn git_stage(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    git_write_route(state, id, req, GitWrite::Stage).await
}

async fn git_unstage(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    git_write_route(state, id, req, GitWrite::Unstage).await
}

/// The chat's checkpoints, or the reference's refusal: a project that is not a repository, or a
/// server that keeps none, has no timeline to draw.
fn checkpoints_of(state: &AppState, chat: &Chat, write: bool) -> Result<Arc<awui_harness::checkpoints::ChatCheckpoints>, Response> {
    if write && let Some(response) = require_rest_idle(chat) { return Err(response); }
    if write && let Some(session) = chat.session_id() {
        let untracked: Vec<_> = state.side_chats().of(&session).into_iter().filter_map(|record| {
            let live = state.chats().list().into_iter().find(|candidate| candidate.side_id().as_deref() == Some(record.id.as_str()));
            let running = live.as_ref().is_some_and(|side| side.status().is_busy());
            let tools = live.is_some_and(|side| side.with_items(|items| items.iter().any(|item| item["kind"] == "tool")));
            if record.last_status == "running" || running || (!record.read_only && tools) { Some((record.id, record.title)) } else { None }
        }).collect();
        if !untracked.is_empty() {
            let children = untracked.into_iter().map(|(id, title)| json!({"id": id, "title": title})).collect::<Vec<_>>();
            return Err(error_response(StatusCode::CONFLICT, "side_worktree_untracked", "A side chat may have changed files that are not checkpointed. Discard it from the Side chats list in the web app, then try again.", Some(("sideChats", json!(children)))));
        }
    }
    chat.checkpoints.clone().ok_or_else(|| error_response(StatusCode::NOT_FOUND, "no_checkpoints", "This chat keeps no file checkpoints", None))
}

fn checkpoint_failure(error: awui_core::project::ProjectError) -> Response {
    let _ = &error;
    // ts app.ts maps any generic failure from the checkpoint object to this code.
    error_response(StatusCode::UNPROCESSABLE_ENTITY, "checkpoint_failed", &error.message, None)
}

/// `GET /api/chats/{id}/checkpoints`: the file timeline — each prompt's checkpoint.
async fn chat_checkpoints(State(state): State<AppState>, axum::extract::Path(id): axum::extract::Path<String>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let chat = match chat_or_404(&state, &id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    let checkpoints = match checkpoints_of(&state, &chat, false) {
        Ok(checkpoints) => checkpoints,
        Err(response) => return response,
    };
    checkpoints.start().await;
    Json(json!({ "points": checkpoints.points() })).into_response()
}

/// `GET /api/chats/{id}/checkpoints/compare?from=&to=`: what changed between two points.
async fn chat_checkpoints_compare(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let chat = match chat_or_404(&state, &id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    let checkpoints = match checkpoints_of(&state, &chat, false) {
        Ok(checkpoints) => checkpoints,
        Err(response) => return response,
    };
    // Read the query before the first await: a `Request`'s body is `Send` but not `Sync`, so a
    // borrow of it may not live across one, and the handler would stop being a handler.
    fn point(raw: Option<String>) -> Result<Option<u32>, Response> {
        match raw.as_deref() {
            // Both ends are required, as `checkpointCompareSchema` requires them: "now" is the
            // work tree as it is, a turn is a 1-based ordinal.
            None => Err(error_response(StatusCode::BAD_REQUEST, "invalid_request", "from and to are required", None)),
            Some("now") => Ok(None),
            Some(text) => text
                .parse::<u32>()
                .ok()
                .filter(|n| (1..=100_000).contains(n))
                .map(Some)
                .ok_or_else(|| error_response(StatusCode::BAD_REQUEST, "invalid_request", "Not a turn", None)),
        }
    }
    let (from, to) = match (point(query_param(&req, "from")), point(query_param(&req, "to"))) {
        (Ok(from), Ok(to)) => (from, to),
        (Err(response), _) | (_, Err(response)) => return response,
    };
    checkpoints.start().await;
    match checkpoints.compare(from, to).await {
        Ok(comparison) => Json(comparison).into_response(),
        Err(error) => checkpoint_failure(error),
    }
}

/// `GET /api/chats/{id}/checkpoints/{turn}`: what restoring that turn would do.
async fn chat_checkpoint_preview(
    State(state): State<AppState>,
    axum::extract::Path((id, turn)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let chat = match chat_or_404(&state, &id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    let checkpoints = match checkpoints_of(&state, &chat, false) {
        Ok(checkpoints) => checkpoints,
        Err(response) => return response,
    };
    let Some(turn) = turn.parse::<u32>().ok().filter(|turn| *turn >= 1) else {
        return error_response(StatusCode::BAD_REQUEST, "bad_turn", "Not a turn", None);
    };
    checkpoints.start().await;
    match checkpoints.preview(turn).await {
        Ok(preview) => Json(json!({ "files": preview.get("files").cloned().unwrap_or_else(|| json!([])) })).into_response(),
        Err(error) => checkpoint_failure(error),
    }
}

/// A chat that is mid-run cannot have its files put back: the run would keep writing over them.
fn require_rest_idle(chat: &Chat) -> Option<Response> {
    let status = chat.status();
    if status == awui_harness::chats::Status::Idle || status == awui_harness::chats::Status::Error {
        return None;
    }
    Some(error_response(StatusCode::CONFLICT, "busy", "Wait until the agent is idle", None))
}

/// `POST /api/chats/{id}/checkpoints/{turn}/restore`: put `paths` back as they were before it.
async fn chat_checkpoint_restore(
    State(state): State<AppState>,
    axum::extract::Path((id, turn)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let chat = match chat_or_404(&state, &id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    let checkpoints = match checkpoints_of(&state, &chat, true) {
        Ok(checkpoints) => checkpoints,
        Err(response) => return response,
    };
    checkpoints.start().await;
    let Some(turn) = turn.parse::<u32>().ok().filter(|turn| *turn >= 1) else {
        return error_response(StatusCode::BAD_REQUEST, "bad_turn", "Not a turn", None);
    };
    let body = match object_body(req, 24 * 1024 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    if body.get("paths").is_some_and(|paths| paths.as_array().is_none_or(|paths| !(1..=5000).contains(&paths.len()) || paths.iter().any(|path| path.as_str().is_none_or(|text| text.is_empty() || text.encode_utf16().count() > 4096)))) {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "paths: 1-5000 nonempty file paths are required", None);
    }
    let paths: Vec<String> = body
        .get("paths")
        .and_then(|v| v.as_array())
        .map(|list| list.iter().filter_map(|p| p.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    match checkpoints.restore(Some(turn), &paths, None).await {
        Ok(restored) => Json(restored).into_response(),
        Err(error) => checkpoint_failure(error),
    }
}

/// `POST /api/chats/{id}/checkpoints/put-back`: undo a restore, by the tree it answered.
async fn chat_checkpoint_put_back(State(state): State<AppState>, axum::extract::Path(id): axum::extract::Path<String>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let chat = match chat_or_404(&state, &id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    let checkpoints = match checkpoints_of(&state, &chat, true) {
        Ok(checkpoints) => checkpoints,
        Err(response) => return response,
    };
    checkpoints.start().await;
    let body = match object_body(req, 24 * 1024 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    if body.get("paths").is_some_and(|paths| paths.as_array().is_none_or(|paths| !(1..=5000).contains(&paths.len()) || paths.iter().any(|path| path.as_str().is_none_or(|text| text.is_empty() || text.encode_utf16().count() > 4096)))) {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "paths: 1-5000 nonempty file paths are required", None);
    }
    let Some(tree) = body.get("tree").and_then(|v| v.as_str()).filter(|tree| matches!(tree.len(), 40 | 64) && tree.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "tree: a checkpoint is required", None);
    };
    let paths: Option<Vec<String>> = body
        .get("paths")
        .and_then(|v| v.as_array())
        .map(|list| list.iter().filter_map(|p| p.as_str().map(str::to_string)).collect());
    let wanted = match paths {
        Some(paths) => paths,
        None => match checkpoints.preview_tree(tree).await {
            Ok(preview) => preview
                .get("files")
                .and_then(|f| f.as_array())
                .map(|files| files.iter().filter_map(|f| f.get("path").and_then(|p| p.as_str()).map(str::to_string)).collect())
                .unwrap_or_default(),
            Err(error) => return checkpoint_failure(error),
        },
    };
    if wanted.is_empty() {
        return Json(json!({ "files": [], "undo": tree })).into_response();
    }
    match checkpoints.restore(None, &wanted, Some(tree)).await {
        Ok(restored) => Json(restored).into_response(),
        Err(error) => checkpoint_failure(error),
    }
}

/// `GET /api/chats/{id}/tools/{toolId}/agents/{runId}`: one subagent run's transcript, read from
/// the file its harness wrote. The browser names the call and the run, never a path.
async fn subagent_transcript(
    State(state): State<AppState>,
    axum::extract::Path((id, tool_id, run_id)): axum::extract::Path<(String, String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let chat = match chat_or_404(&state, &id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    match chat.subagent_transcript(&tool_id, &run_id) {
        Some((run, items)) => Json(json!({ "run": run, "items": items })).into_response(),
        None => error_response(StatusCode::NOT_FOUND, "no_subagent", "No such subagent in this chat", None),
    }
}

/// The most of a chat's earlier conversation one read answers, in characters of JSON.
const EARLIER_CHARS: usize = 4_000_000;

/// `GET /api/chats/{id}/earlier`: what came before the compaction a transcript starts at, for reading only: the newest
/// of it, up to a bound.
async fn earlier_conversation(State(state): State<AppState>, axum::extract::Path(id): axum::extract::Path<String>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") { return refusal; }
    let chat = match chat_or_404(&state, &id) { Ok(chat) => chat, Err(response) => return response };
    let mut items = chat.earlier();
    let mut room = EARLIER_CHARS;
    let from = items.iter().rposition(|item| { let size = item.to_string().len(); let over = size > room; room = room.saturating_sub(size); over }).map_or(0, |at| at + 1);
    let items = items.split_off(from);
    Json(json!({ "items": items, "truncated": from > 0 })).into_response()
}

/// `PATCH /api/chats/{id}/config`: what the composer may change — a permission mode mid-run, a
/// model, thinking level or agent only at rest. Answers the chat's whole config, as the reference
/// does, so a client never has to merge the patch itself.
pub(crate) async fn patch_chat_config(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let body = match object_body(req, 64 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Ok(chat) = chat_or_404(&state, &id) else {
        return chat_or_404(&state, &id).err().unwrap_or_else(|| {
            error_response(StatusCode::NOT_FOUND, "chat_not_found", "No such chat", None)
        });
    };
    match chat.pick_config(&body) {
        Ok(config) => Json(config).into_response(),
        Err((status, code)) => {
            let message = match code {
                "busy" => "Settings can only change while the agent is idle",
                "config_rejected" => "The harness refused the change",
                "unsupported" => "This harness has no such setting",
                "session_held" => "This session is open in another program: close it there first",
                _ => "The agent could not be started again for this chat",
            };
            error_response(StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST), code, message, None)
        }
    }
}

/// Answer a request a harness raised (an approval, a question).
///
/// The answer is the protocol's own shape (`{kind:"select", value}` or `{kind:"confirm",
/// confirmed}`); the adapter maps it onto its harness's wire, so this route never learns one.
pub(crate) async fn answer_request(
    State(state): State<AppState>,
    axum::extract::Path((id, request_id)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    let trusted = trusted_of(&req);
    if let Some(refusal) = require_grant(&state, trusted.as_ref(), "chat.approve") {
        return refusal;
    }
    let body = match object_body(req, 256 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(answer) = body.get("answer").filter(|answer| answer.is_object()) else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "An answer needs an \"answer\" object",
            None,
        );
    };
    // A denial may explain the correction the agent should make; it belongs to no other answer.
    let denial_reason = match body.get("denialReason") {
        None => None,
        Some(value) => match value.as_str().map(str::trim) {
            Some(reason) if !reason.is_empty() && reason.chars().count() <= 4000 => Some(reason.to_string()),
            _ => {
                return error_response(
                    StatusCode::BAD_REQUEST,
                    "invalid_request",
                    "denialReason: 1-4000 characters are required",
                    None,
                );
            }
        },
    };
    let Some(chat) = state.chats().get(&id) else {
        return error_response(StatusCode::NOT_FOUND, "not_found", "Chat not found", None);
    };
    if request_id.starts_with("dc-") && !request_id.starts_with("dc-pr-") {
        if state.orchestration().is_some()
            && denial_reason.is_none()
            && matches!(chat.pending_requests().iter().find(|request|request.get("id").and_then(Value::as_str)==Some(request_id.as_str())),Some(request) if request.get("kind").and_then(Value::as_str)==Some("confirm"))
            && answer.get("confirmed").and_then(Value::as_bool)==Some(false) {
            return error_response(StatusCode::BAD_REQUEST,"bad_denial_reason","A denied decision needs the person's corrective reason",None);
        }
        if let Some(service)=state.orchestration() {
            match service.answer_decision(&chat,&request_id,&answer,denial_reason.as_deref()).await {
                Ok(true) => return match chat.answer_local(&request_id,answer.clone(),denial_reason.as_deref()){
                    Ok(outcome)=>Json(json!({"outcome":outcome})).into_response(),
                    Err((status,code,message))=>error_response(StatusCode::from_u16(status).unwrap_or(StatusCode::CONFLICT),code,message,None),
                },
                Ok(false)=>{}
                Err(message)=>{
                    let (status,code)=if message.starts_with("invalid_request: "){(StatusCode::BAD_REQUEST,"invalid_request")}else if message.starts_with("store_failed: "){(StatusCode::INTERNAL_SERVER_ERROR,"store_failed")}else if message.starts_with("not_your_decision: "){(StatusCode::CONFLICT,"not_your_decision")}else{(StatusCode::CONFLICT,"request_resolved")};
                    return error_response(status,code,message.split_once(": ").map(|(_,reason)|reason).unwrap_or(&message),None)
                },
            }
        }
    }
    if request_id.starts_with("dc-pr-") {
        if let Some(service)=state.orchestration(){
            if service.pr_answer(&chat,&request_id,&answer).await{
                return match chat.answer_local(&request_id,answer.clone(),denial_reason.as_deref()){Ok(result)=>Json(json!({"outcome":result})).into_response(),Err((status,code,message))=>error_response(StatusCode::from_u16(status).unwrap_or(StatusCode::CONFLICT),code,message,None)};
            }
        }
    }
    if request_id.starts_with("mem-") {
        if let Some(service)=state.orchestration() {
            let handled=service.answer_memory(chat.clone(),&request_id,&answer).await;
            if handled {
                let outcome=chat.answer_local(&request_id,answer.clone(),denial_reason.as_deref());
                return match outcome {
                    Ok(result)=>{let replay=chat.with_items(|items|items.iter().find(|item|item["kind"]=="request"&&item["request"]["id"]==request_id).and_then(|item|item["outcome"].as_str().map(str::to_string))).unwrap_or(result);Json(json!({"outcome":replay})).into_response()},
                    Err((status,code,message))=>error_response(StatusCode::from_u16(status).unwrap_or(StatusCode::CONFLICT),code,message,None),
                };
            }
        }
    }
    if request_id.starts_with(crate::role_proposals::PREFIX) {
        if let Some(service)=state.orchestration() {
            if service.answer_role(&chat,&request_id,&answer).await {
                return match chat.answer_local(&request_id,answer.clone(),denial_reason.as_deref()) {
                    Ok(result)=>{let replay=chat.with_items(|items|items.iter().find(|item|item["kind"]=="request"&&item["request"]["id"]==request_id).and_then(|item|item["outcome"].as_str().map(str::to_string))).unwrap_or(result);Json(json!({"outcome":replay})).into_response()},
                    Err((status,code,message))=>error_response(StatusCode::from_u16(status).unwrap_or(StatusCode::CONFLICT),code,message,None),
                };
            }
        }
    }
    if request_id.starts_with("rtn-") {
        if let Some(service)=state.orchestration() {
            let handled=service.answer_proposal(chat.clone(),&request_id,&answer).await;
            if handled {
                let outcome=chat.answer_local(&request_id,answer.clone(),denial_reason.as_deref());
                return match outcome {
                    Ok(result)=>{let replay=chat.with_items(|items|items.iter().find(|item|item["kind"]=="request"&&item["request"]["id"]==request_id).and_then(|item|item["outcome"].as_str().map(str::to_string))).unwrap_or(result);Json(json!({"outcome":replay})).into_response()},
                    Err((status,code,message))=>error_response(StatusCode::from_u16(status).unwrap_or(StatusCode::CONFLICT),code,message,None),
                };
            }
        }
    }
    match chat.answer(&request_id, answer.clone(), denial_reason.as_deref()) {
        Ok(outcome) => Json(json!({ "outcome": outcome })).into_response(),
        Err((status, code, message)) => {
            error_response(StatusCode::from_u16(status).unwrap_or(StatusCode::CONFLICT), code, message, None)
        }
    }
}

async fn git_commit(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    git_write_route(state, id, req, GitWrite::Commit).await
}

/// The git panel's three writes. Only this machine may change a project's index or history.
#[derive(Clone, Copy, PartialEq)]
enum GitWrite {
    Stage,
    Unstage,
    Commit,
}

fn safe_git_path(raw: &str) -> Option<String> {
    if raw.is_empty() || raw.chars().count() > 4096 || raw.contains('\0') || awui_core::platform::leaves_project(raw) {
        return None;
    }
    if raw.split('/').any(|part| part.is_empty() || part == "." || part == "..") {
        return None;
    }
    Some(raw.to_string())
}

async fn run_git(cwd: &str, args: &[String]) -> Result<(), String> {
    let mut command = tokio::process::Command::from(awui_core::process::command("git", &[]));
    command.current_dir(cwd);
    // The hardened runner: no GIT_* from the server's environment, no hooks, no fsmonitor.
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_CONFIG", "GIT_CONFIG_GLOBAL", "GIT_CONFIG_SYSTEM"] {
        command.env_remove(name);
    }
    command.args(["-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false"]);
    command.args(args);
    command.stdin(std::process::Stdio::null());
    let output = command.output().await.map_err(|error| error.to_string())?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() { "git refused the write".to_string() } else { stderr });
    }
    Ok(())
}

async fn git_write_route(state: AppState, chat_id: String, req: Request, write: GitWrite) -> Response {
    let trusted = trusted_of(&req);
    if let Some(refusal) = require_grant(&state, trusted.as_ref(), "chat.write") {
        return refusal;
    }
    if let Some(refusal) = require_this_machine(trusted.as_ref(), MACHINE_CHECKOUT) {
        return refusal;
    }
    let body = match object_body(req, 256 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let chat = match chat_or_404(&state, &chat_id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    let path = chat.workspace.path.clone();
    let Some(status) = awui_core::git_status::status_of(std::path::Path::new(&path)).await else {
        return error_response(StatusCode::CONFLICT, "not_a_repository", "This project is not in a git repository", None);
    };
    match write {
        GitWrite::Stage | GitWrite::Unstage => {
            let Some(paths) = body.get("paths").and_then(Value::as_array) else {
                return error_response(StatusCode::BAD_REQUEST, "bad_paths", "Name between 1 and 200 files", None);
            };
            if paths.is_empty() || paths.len() > 200 {
                return error_response(StatusCode::BAD_REQUEST, "bad_paths", "Name between 1 and 200 files", None);
            }
            let listed: Vec<String> = paths
                .iter()
                .filter_map(Value::as_str)
                .filter_map(safe_git_path)
                .collect();
            if listed.len() != paths.len() {
                return error_response(StatusCode::BAD_REQUEST, "bad_path", "Paths are relative to the project", None);
            }
            let known: Vec<String> = status
                .get("files")
                .and_then(Value::as_array)
                .map(|files| files.iter().filter_map(|file| file.get("path").and_then(Value::as_str).map(str::to_string)).collect())
                .unwrap_or_default();
            if let Some(missing) = listed.iter().find(|path| !known.contains(path)) {
                return error_response(StatusCode::BAD_REQUEST, "unknown_path", &format!("{missing} is not a changed file"), None);
            }
            let mut args: Vec<String> = vec!["--literal-pathspecs".to_string()];
            if write == GitWrite::Stage {
                args.extend(["add".to_string(), "-A".to_string()]);
            } else {
                let has_head = run_git(&path, &["rev-parse".to_string(), "--verify".to_string(), "--quiet".to_string(), "HEAD".to_string()]).await.is_ok();
                if has_head {
                    args.extend(["restore".to_string(), "--staged".to_string()]);
                } else {
                    args.extend(["rm".to_string(), "--cached".to_string(), "-r".to_string(), "--quiet".to_string()]);
                }
            }
            args.push("--".to_string());
            args.extend(listed);
            if let Err(error) = run_git(&path, &args).await {
                return error_response(StatusCode::UNPROCESSABLE_ENTITY, "git_failed", &error, None);
            }
        }
        GitWrite::Commit => {
            let Some(message) = body.get("message").and_then(Value::as_str).map(str::trim).filter(|text| !text.is_empty()) else {
                return error_response(StatusCode::BAD_REQUEST, "empty_message", "Write a commit message", None);
            };
            let staged = status.get("counts").and_then(|counts| counts.get("staged")).and_then(Value::as_i64).unwrap_or(0);
            if staged == 0 {
                return error_response(StatusCode::CONFLICT, "nothing_staged", "Stage a change before committing", None);
            }
            if let Err(error) = run_git(&path, &["commit".to_string(), "--quiet".to_string(), "-m".to_string(), message.to_string()]).await {
                return error_response(StatusCode::UNPROCESSABLE_ENTITY, "commit_failed", &error, None);
            }
        }
    }
    match awui_core::git_status::status_of(std::path::Path::new(&path)).await {
        Some(fresh) => Json(json!({ "status": fresh })).into_response(),
        None => Json(json!({ "status": null })).into_response(),
    }
}

/// The most steps a chat's chain holds (protocol.ts's `MAX_CHAIN_STEPS`).
const MAX_CHAIN_STEPS: usize = 10;

/// Run a chat's next queued step. Its harness's limits are read first; only a report that could be read changes them.
async fn advance_chain(state: AppState, chat: Arc<Chat>) {
    let view = state.limits().get_rest(state.adapters().into()).await;
    let source = target_display(&state, &chat.harness_id);
    if !view.errors.iter().any(|error| error.starts_with(&source)) {
        chat.set_limited(view.accounts.iter().filter(|account| account["limited"] == true && account["source"] == *source).filter_map(|account| account["id"].as_str().map(str::to_string)).collect());
    }
    let Some((step, rest)) = chat.run_chain() else { return };
    let failed = |reason: &str| chat.chain_failed(std::iter::once(step.clone()).chain(rest.iter().cloned()).collect(), &format!("Could not hand off: {reason}"));
    let Some(_claim) = chat.claim_handoff(true) else { return failed("This chat is being handed off") };
    let response = perform_handoff(&state, &chat, &step, None).await;
    let moved = response.status().is_success();
    let body: Value = axum::body::to_bytes(response.into_body(), usize::MAX).await.ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
    match body["chatId"].as_str().filter(|_| moved).and_then(|id| state.chats().get(id)) {
        Some(fresh) if rest.is_empty() => drop(fresh),
        Some(fresh) => fresh.set_chain(rest, true),
        None => failed(body["error"].as_str().unwrap_or("the other harness did not open")),
    }
}

/// `PUT /api/chats/{id}/chain { steps, resume }`: prompts and handoffs that run after this run settles.
async fn set_chain(State(state): State<AppState>, axum::extract::Path(id): axum::extract::Path<String>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let chat = match chat_or_404(&state, &id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    let body = match object_body(req, 8 * 1024 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let invalid = |why: &str| error_response(StatusCode::BAD_REQUEST, "invalid_request", why, None);
    let Some(steps) = body.get("steps").and_then(Value::as_array) else { return invalid("steps: must be a list") };
    if steps.len() > MAX_CHAIN_STEPS { return invalid("steps: at most 10") }
    let long = |text: &str| text.encode_utf16().count() > awui_harness::handoff::MAX_MESSAGE_CHARS;
    let mut checked = Vec::with_capacity(steps.len());
    for step in steps {
        let mut step = match step["kind"].as_str() {
            Some("send") => {
                let Some(text) = step["text"].as_str().map(str::trim).filter(|text| !text.is_empty() && !long(text)) else { return invalid("steps: a message is empty or too long") };
                json!({ "kind": "send", "text": text })
            }
            Some("handoff") => {
                let Some(harness) = step["harness"].as_str() else { return invalid("steps: a handoff names a harness") };
                let mut step_out = json!({ "kind": "handoff", "harness": harness });
                match &step["prompt"] {
                    Value::Null => {}
                    Value::String(prompt) if !long(prompt) => step_out["prompt"] = json!(prompt),
                    _ => return invalid("steps: a handoff's message is too long"),
                }
                if state.adapter_for(harness).is_none() { return error_response(StatusCode::NOT_FOUND, "unknown_harness", "That harness is not available here", None); }
                if harness == chat.harness_id { return error_response(StatusCode::BAD_REQUEST, "same_harness", "A handoff goes to another harness", None); }
                step_out
            }
            _ => return invalid("steps: kind must be send or handoff"),
        };
        step["id"] = json!(awui_harness::chats::uuid_v4());
        checked.push(step);
    }
    if chat.side_id().is_some() { return error_response(StatusCode::CONFLICT, "side_chat_action", "Not available in a side chat.", None); }
    chat.set_chain(checked, body.get("resume").and_then(Value::as_bool) == Some(true));
    let (chain, paused) = chat.chain();
    Json(json!({ "chain": chain, "paused": paused })).into_response()
}

async fn github_push(State(state): State<AppState>, axum::extract::Path(id): axum::extract::Path<String>, req: Request) -> Response {
    let trusted = trusted_of(&req);
    if let Some(refusal) = require_grant(&state, trusted.as_ref(), "chat.write") {
        return refusal;
    }
    if let Some(refusal) = require_this_machine(trusted.as_ref(), MACHINE_CHECKOUT) {
        return refusal;
    }
    let workspace = match workspace_of(&state, &id).await {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    match state.github().push(&workspace).await {
        Ok(status) => Json(status).into_response(),
        Err(error) => github_refusal(error),
    }
}
async fn github_pr_open(State(state): State<AppState>, axum::extract::Path(id): axum::extract::Path<String>, req: Request) -> Response {
    let trusted = trusted_of(&req);
    if let Some(refusal) = require_grant(&state, trusted.as_ref(), "chat.write") {
        return refusal;
    }
    let body = match object_body(req, 64 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    if let Some(refusal) = require_this_machine(trusted.as_ref(), MACHINE_CHECKOUT) {
        return refusal;
    }
    let workspace = match workspace_of(&state, &id).await {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    let Some((base, title, text)) = github_pr_body(&body) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "base and title are required; base: 1-120, title: 1-200, body: 0-20000 characters", None);
    };
    match state.github().create(&workspace, &base, &title, &text, false).await {
        Ok(created) => (StatusCode::CREATED, Json(created)).into_response(),
        Err(error) => github_refusal(error),
    }
}

/// Stacking a layer targets the PR below's head branch. Nothing pushes unless asked.
async fn pr_stack_create(State(state): State<AppState>, axum::extract::Path(id): axum::extract::Path<String>, req: Request) -> Response {
    let trusted = trusted_of(&req);
    if let Some(refusal) = require_grant(&state, trusted.as_ref(), "chat.write") {
        return refusal;
    }
    let body = match object_body(req, 256 * 1024).await { Ok(body) => body, Err(response) => return response };
    if let Some(refusal) = require_this_machine(trusted.as_ref(), MACHINE_CHECKOUT) {
        return refusal;
    }
    let ws = match workspace_of(&state, &id).await { Ok(ws) => ws, Err(response) => return response };
    let above = match optional_positive_pr(&body, "above") { Ok(value) => value, Err(response) => return response };
    let base = match optional_trimmed(&body, "base", 120) {
        Ok(value) => value,
        Err(response) => return response,
    };
    let Some(title) = body.get("title").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty() && s.encode_utf16().count() <= 200) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "title: 1-200 characters are required", None);
    };
    let Some(text) = body.get("body").map_or(Some(""), Value::as_str).filter(|s| s.encode_utf16().count() <= 20_000) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "body: at most 20000 characters", None);
    };
    if above.is_none() && base.is_none() { return error_response(StatusCode::BAD_REQUEST, "invalid_request", "A stacked pull request needs the PR to stack above, or an explicit base branch", None); }
    let push = boolean_field(&body, "push");
    let result = state.stacks().add_layer(&ws, state.stacks().list(&ws.id).into_iter().next(), above, base, title, text, match push { Ok(push) => push, Err(response) => return response }).await;
    let result = match result { Ok(result) => result, Err(error) => return stack_refusal(error) };
    match state.stacks().view(&ws, &result.stack).await {
        Ok(stack) => (StatusCode::CREATED, Json(json!({ "stack": stack, "layer": result.layer }))).into_response(),
        Err(error) => stack_refusal(error),
    }
}

/// Merge genuinely open layers only. The fresh detail decides what can be touched.
async fn pr_stack_merge(State(state): State<AppState>, axum::extract::Path((id, stack_id)): axum::extract::Path<(String, String)>, req: Request) -> Response {
    let trusted = trusted_of(&req);
    if let Some(refusal) = require_grant(&state, trusted.as_ref(), "chat.write") {
        return refusal;
    }
    let body = match object_body(req, 256 * 1024).await { Ok(body) => body, Err(response) => return response };
    if let Some(refusal) = require_this_machine(trusted.as_ref(), MACHINE_CHECKOUT) {
        return refusal;
    }
    let ws = match workspace_of(&state, &id).await { Ok(ws) => ws, Err(response) => return response };
    let archive = match boolean_field(&body, "archive") { Ok(value) => value, Err(response) => return response };
    let result = match state.stacks().merge(&ws, &stack_id, archive.then_some(state.trees().as_ref())).await { Ok(result) => result, Err(error) => return stack_refusal(error) };
    match state.stacks().view(&ws, &result.stack).await {
        Ok(stack) => Json(json!({ "stack": stack, "mergedThrough": result.merged_through, "refusal": result.refusal, "archiveRefusals": result.archive_refusals })).into_response(),
        Err(error) => stack_refusal(error),
    }
}

/// Only a PR number and a task name travel from the client; the exact head is read here.
async fn worktree_checkout_pr(State(state): State<AppState>, axum::extract::Path(id): axum::extract::Path<String>, req: Request) -> Response {
    let trusted = trusted_of(&req);
    if let Some(refusal) = require_grant(&state, trusted.as_ref(), "workspaces.manage") {
        return refusal;
    }
    let body = match object_body(req, 256 * 1024).await { Ok(body) => body, Err(response) => return response };
    if let Some(refusal) = require_this_machine(trusted.as_ref(), MACHINE_CHECKOUT) {
        return refusal;
    }
    let ws = match workspace_of(&state, &id).await { Ok(ws) => ws, Err(response) => return response };
    let Some(pr) = body.get("pr").and_then(Value::as_u64).filter(|pr| (1..=99_999).contains(pr)).map(|pr| pr as u32) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "pr: an integer from 1 to 99999 is required", None);
    };
    let Some(name) = body.get("name").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty() && s.chars().count() <= 64) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "name: 1-64 characters are required", None);
    };
    let Some(detail) = state.github().detail(&ws, pr).await else {
        return error_response(StatusCode::NOT_FOUND, "bad_pr", &format!("GitHub has no pull request #{pr} in this repository"), None);
    };
    let shared = project_shared(&ws);
    match state.trees().checkout_pr(&ws, name, pr, &detail.head_ref_oid, &shared).await {
        Ok(created) => {
            let mut answer = serde_json::to_value(&created).unwrap_or(Value::Null);
            match state.workspaces().open(&created.info.path).await {
                Ok(opened) => { answer["workspace"] = serde_json::to_value(opened).unwrap_or(Value::Null); (StatusCode::CREATED, Json(answer)).into_response() },
                Err(error) => workspace_refusal(error),
            }
        },
        Err(error) => worktree_refusal(error),
    }
}


/// Run a mutating request with an `Idempotency-Key`, or answer its repeat: a stored
/// answer replayed (with `Idempotent-Replay: true`), a key spent on another request
/// (422), or an answer too big to keep (409).
async fn idempotent_run(
    state: &AppState,
    req: Request,
    next: Next,
    authority: &str,
    local: bool,
) -> Result<Response, Response> {
    let method = req.method().as_str().to_string();
    if !idempotency::mutating(&method) || !req.uri().path().starts_with("/api") {
        return Ok(next.run(req).await);
    }
    // The target's closed command receipt deduplicates a linked retry. Reading a normal HTTP
    // idempotency body here would also reject a legitimate four-image upload before it crosses.
    if req.uri().path().strip_prefix("/api/chats/").and_then(|rest|rest.split('/').next()).is_some_and(|id|state.computers().is_some_and(|computers|computers.remotes.contains(id))) {
        return Ok(next.run(req).await);
    }
    if req.uri().path() == "/api/voice/transcribe" || req.uri().path() == "/api/voice/speak" {
        return Ok(next.run(req).await);
    }
    let Some(key) = req
        .headers()
        .get(idempotency::IDEMPOTENCY_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.trim().to_string())
    else {
        return Ok(next.run(req).await);
    };
    if key.is_empty() {
        return Ok(next.run(req).await);
    }
    if !idempotency::key_ok(&key) {
        return Err(error_response(
            StatusCode::BAD_REQUEST,
            "invalid_idempotency_key",
            "An Idempotency-Key is 8 to 128 letters, digits, or _ . : -",
            None,
        ));
    }
    // An upload's body is the file itself, an event stream is not a command: neither
    // is a JSON body to hash or replay.
    if req.uri().path().starts_with("/api/workspaces/") && req.uri().path().ends_with("/upload") {
        return Ok(next.run(req).await);
    }
    if req.uri().path().starts_with("/api/orchestration/")
        || req
            .headers()
            .get(header::ACCEPT)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.contains("text/event-stream"))
    {
        return Ok(next.run(req).await);
    }
    let (parts, body) = req.into_parts();
    let (parts, read) = match read_limited_parts((parts, body), 8 * 1024 * 1024).await {
        Ok(read) => read,
        Err(response) => return Err(response),
    };
    if read.oversized { return Err(too_large(false)); }
    let bytes = read.bytes;
    let who = if local {
        "local".to_string()
    } else {
        state
            .security()
            .session_id(&parts.headers, authority)
            .unwrap_or_else(|| "remote".to_string())
    };
    let route = format!("{} {}", method, parts.uri.path());
    // The digest is of the body as it arrived: the TypeScript server hashes its parsed
    // body, and JSON.stringify keeps each key's own order, so reordering is a new request.
    let hash = idempotency::digest(&bytes);
    match state.idempotency().begin(&who, &key, &route, &hash) {
        idempotency::Decision::Reused => Err(error_response(
            StatusCode::UNPROCESSABLE_ENTITY,
            "idempotency_key_reused",
            "That Idempotency-Key was used for a different request",
            None,
        )),
        idempotency::Decision::InProgress => {
            state.idempotency().wait_done(&who, &key).await;
            Err(error_response(
                StatusCode::CONFLICT,
                "request_in_progress",
                "That request is still running; wait for its answer instead of sending it again",
                None,
            ))
        }
        idempotency::Decision::NotKept => Err(error_response(
            StatusCode::CONFLICT,
            "idempotency_answer_not_kept",
            "That request already ran, and its answer was too large to replay; the answer cannot be sent twice",
            None,
        )),
        idempotency::Decision::Replay(answer) => {
            let status = StatusCode::from_u16(answer.status).unwrap_or(StatusCode::OK);
            let mut response = Response::new(Body::from(answer.body));
            *response.status_mut() = status;
            if let Ok(value) = HeaderValue::from_str(&answer.content_type) {
                response.headers_mut().insert(header::CONTENT_TYPE, value);
            }
            response.headers_mut().insert(
                header::HeaderName::from_static("idempotent-replay"),
                HeaderValue::from_static("true"),
            );
            Ok(response)
        }
        idempotency::Decision::Run { id } => {
            let request = Request::from_parts(parts, Body::from(bytes));
            let response = next.run(request).await;
            let (parts, body) = response.into_parts();
            let collected = axum::body::to_bytes(body, 32 * 1024 * 1024)
                .await
                .unwrap_or_default();
            let content_type = parts
                .headers
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string();
            if content_type.contains("json") {
                state.idempotency().finish(
                    &id,
                    parts.status.as_u16(),
                    collected.to_vec(),
                    &content_type,
                );
            }
            Ok(Response::from_parts(parts, Body::from(collected)))
        }
    }
}

/// `POST /api/presence { clientId, visible, focused }`: which chat this browser shows.
async fn presence(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    match read_json_body(req, 64 * 1024).await {
        Ok(body) => {
            let Some(client_id) = body.get("clientId").and_then(Value::as_str).filter(|id| !id.is_empty() && id.chars().count() <= 64) else {
                return error_response(StatusCode::BAD_REQUEST, "invalid_request", "clientId: required", None);
            };
            let target = |key: &str| match body.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(id)) if id.chars().count() <= 128 => Ok(Some(id.as_str())),
                _ => Err(()),
            };
            let (chat_id, room_id) = match (target("chatId"), target("roomId")) {
                (Ok(chat), Ok(room)) if chat.is_none() || room.is_none() => (chat, room),
                _ => return error_response(StatusCode::BAD_REQUEST, "invalid_request", "one target at a time", None),
            };
            state.inner.presence.report(
                client_id, chat_id, room_id,
                match body.get("visible").and_then(Value::as_bool) { Some(value) => value, None => return error_response(StatusCode::BAD_REQUEST, "invalid_request", "visible: boolean required", None) },
                match body.get("focused").and_then(Value::as_bool) { Some(value) => value, None => return error_response(StatusCode::BAD_REQUEST, "invalid_request", "focused: boolean required", None) },
                crate::security::now_ms(),
            );
            Json(json!({ "ok": true })).into_response()
        }
        Err(response) => response,
    }
}

/// `POST /api/chats/{id}/fork { through }`: a new session seeded at that turn.
async fn fork_chat(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let chat = match chat_or_404(&state, &id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    let body = match read_json_body(req, 64 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(through) = body
        .get("through")
        .and_then(|v| v.as_u64())
        .filter(|n| *n >= 1)
    else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "through: must be a turn number",
            None,
        );
    };
    if through > 10_000 {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "through: is not a turn this chat has",
            None,
        );
    }
    if chat.side_id().is_some() { return error_response(StatusCode::CONFLICT,"side_chat_action","Not available in a side chat.",None); }
    let Some(adapter) = state.adapter_for(&chat.harness_id) else { return error_response(StatusCode::NOT_FOUND,"unknown_harness","Unknown harness",None) };
    if !adapter.capabilities().supports_fork { return error_response(StatusCode::BAD_REQUEST,"unsupported",&format!("{} sessions cannot be forked",adapter.display_name()),None) }
    let Some(native_id) = chat.session_id().and_then(|session| session.strip_prefix(&format!("{}:",chat.harness_id)).map(str::to_string)) else { return error_response(StatusCode::CONFLICT,"not_started","This chat has no session to fork yet",None) };
    // Forking copies the session file and reads it back: synchronous file work, on a
    // blocking worker, so a large session stalls no other request.
    let forked = {
        let reader = adapter.clone();
        let cwd = std::path::PathBuf::from(&chat.workspace.path);
        let source = native_id.clone();
        match tokio::task::spawn_blocking(move || -> Result<(String, Vec<Value>), String> {
            let forked_id = reader.fork_session(&cwd, &source, through as u32)?;
            let history = reader.history(&cwd, &forked_id);
            Ok((forked_id, history))
        }).await {
            Ok(Ok(pair)) => pair,
            Ok(Err(message)) => return error_response(StatusCode::INTERNAL_SERVER_ERROR,"fork_failed",&message,None),
            Err(_) => return error_response(StatusCode::INTERNAL_SERVER_ERROR,"fork_failed","The fork did not finish",None),
        }
    };
    let (native_id, history) = forked;
    state.chats().carry_mode(&chat, &native_id);
    let forked = state.chats().create_with(adapter.as_ref(),chat.workspace.clone(),Some(&native_id),history);
    (StatusCode::CREATED,Json(forked.snapshot_json())).into_response()
}

/// `POST /api/workspaces/{id}/terminal { cols, rows }`: one real shell in the project.
async fn create_terminal(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "workspaces.manage") {
        return refusal;
    }
    let workspace = match workspace_of(&state, &id).await {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    let body = match object_body(req, 16 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    if crate::computers::remote_terms::wants_remote(&body) {
        return match crate::computers::remote_terms::create(&state, body).await {
            Ok((id, created_at)) => (StatusCode::CREATED, Json(json!({"id":id,"createdAt":created_at}))).into_response(),
            Err(response) => response,
        };
    }
    // The schema is strict and bounded: the terminal's own grid, nothing else.
    let cols = match body.get("cols") {
        None | Some(serde_json::Value::Null) => 100,
        Some(value) => match value.as_u64() {
            Some(cols) if (10..=400).contains(&cols) => cols as u16,
            _ => {
                return error_response(
                    StatusCode::BAD_REQUEST,
                    "invalid_request",
                    "cols: must be 10-400",
                    None,
                );
            }
        },
    };
    let rows = match body.get("rows") {
        None | Some(serde_json::Value::Null) => 30,
        Some(value) => match value.as_u64() {
            Some(rows) if (4..=120).contains(&rows) => rows as u16,
            _ => {
                return error_response(
                    StatusCode::BAD_REQUEST,
                    "invalid_request",
                    "rows: must be 4-120",
                    None,
                );
            }
        },
    };
    if let Some(extra) = body.as_object().and_then(|object| {
        object
            .keys()
            .find(|key| !matches!(key.as_str(), "cols" | "rows"))
    }) {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            &format!("{extra}: is not a terminal setting"),
            None,
        );
    }
    match state
        .terminals()
        .create(&id, std::path::Path::new(&workspace.path), cols, rows)
    {
        Ok(terminal) => (
            StatusCode::CREATED,
            Json(json!({ "id": terminal.id, "createdAt": now_millis() })),
        )
            .into_response(),
        Err(error) => error_response(
            StatusCode::from_u16(error.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            error.code,
            &error.message,
            None,
        ),
    }
}

/// `DELETE /api/workspaces/{id}/terminal/{termId}`: close it and its shell.
async fn close_terminal(
    State(state): State<AppState>,
    axum::extract::Path((_workspace_id, term_id)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "workspaces.manage") {
    if term_id.starts_with("term-") {
        return match crate::computers::remote_terms::close(&state, &term_id).await {
            Ok(()) => Json(json!({"ok":true})).into_response(),
            Err(response) => response,
        };
    }
        return refusal;
    }
    // The path's workspace is not a second key: every terminal id is unique, and the
    // registry's `remove` hangs the shell up even while viewers are attached.
    state.terminals().remove(&term_id);
    Json(json!({ "ok": true })).into_response()
}

async fn remote_write(state: AppState, id: String, req: Request) -> Response {
    let body = match object_body(req, 256 * 1024).await { Ok(body) => body, Err(response) => return response };
    let Some(data) = body.get("data").and_then(serde_json::Value::as_str).map(str::to_string) else { return error_response(StatusCode::BAD_REQUEST, "invalid_request", "data: must be a string", None); };
    match crate::computers::remote_terms::write(&state, &id, data).await { Ok(()) => Json(json!({"ok":true})).into_response(), Err(response) => response }
}

async fn remote_resize(state: AppState, id: String, req: Request) -> Response {
    let body = match object_body(req, 16 * 1024).await { Ok(body) => body, Err(response) => return response };
    let cols = body.get("cols").and_then(serde_json::Value::as_u64);
    let rows = body.get("rows").and_then(serde_json::Value::as_u64);
    let Some((cols, rows)) = cols.zip(rows) else { return error_response(StatusCode::BAD_REQUEST, "invalid_request", "cols and rows are required", None); };
    match crate::computers::remote_terms::resize(&state, &id, cols as u16, rows as u16).await { Ok(()) => Json(json!({"ok":true})).into_response(), Err(response) => response }
}

/// `POST /api/workspaces/{id}/terminal/{termId}/write { data }`: keys and pastes, as bytes.
async fn terminal_write(
    State(state): State<AppState>,
    axum::extract::Path((id, term_id)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "workspaces.manage") {
        return refusal;
    }
    let _ = id;
    if term_id.starts_with("term-") { return remote_write(state, term_id, req).await; }
    let Some(terminal) = state.terminals().get(&term_id) else {
        return error_response(
            StatusCode::NOT_FOUND,
            "terminal_gone",
            "That shell is closed",
            None,
        );
    };
    let body = match object_body(req, 256 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(data) = body.get("data").and_then(|v| v.as_str()) else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "data: must be a string",
            None,
        );
    };
    if data.chars().count() > crate::terminal::WRITE_MAX {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "data: is longer than one write",
            None,
        );
    }
    match terminal.write(data.as_bytes()) {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(error) => error_response(
            StatusCode::from_u16(error.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            error.code,
            &error.message,
            None,
        ),
    }
}

/// `POST /api/workspaces/{id}/terminal/{termId}/resize { cols, rows }`: the client's grid.
async fn terminal_resize(
    State(state): State<AppState>,
    axum::extract::Path((id, term_id)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "workspaces.manage") {
        return refusal;
    }
    let _ = id;
    if term_id.starts_with("term-") { return remote_resize(state, term_id, req).await; }
    let Some(terminal) = state.terminals().get(&term_id) else {
        return error_response(
            StatusCode::NOT_FOUND,
            "terminal_gone",
            "That shell is closed",
            None,
        );
    };
    let body = match object_body(req, 16 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let cols = body.get("cols").and_then(serde_json::Value::as_u64);
    let rows = body.get("rows").and_then(serde_json::Value::as_u64);
    let (Some(cols), Some(rows)) = (cols, rows) else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "cols and rows are required",
            None,
        );
    };
    if !(10..=400).contains(&cols) {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "cols: must be 10-400",
            None,
        );
    }
    if !(4..=120).contains(&rows) {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "rows: must be 4-120",
            None,
        );
    }
    if let Some(extra) = body.as_object().and_then(|object| {
        object
            .keys()
            .find(|key| !matches!(key.as_str(), "cols" | "rows"))
    }) {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            &format!("{extra}: is not a terminal setting"),
            None,
        );
    }
    terminal.resize(cols as u16, rows as u16);
    Json(json!({ "ok": true })).into_response()
}

/// `GET /api/workspaces/{id}/terminal/{termId}/events`: the replay, then the live bytes.
async fn terminal_events(
    State(state): State<AppState>,
    axum::extract::Path((id, term_id)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "workspaces.manage") {
        return refusal;
    }
    let _ = id;
    if term_id.starts_with("term-") {
        let (tx, rx) = tokio::sync::mpsc::channel::<Result<bytes::Bytes, std::io::Error>>(64);
        crate::computers::remote_terms::events(state.clone(), term_id, tx);
        return sse_response(rx);
    }
    let Some(terminal) = state.terminals().get(&term_id) else {
        return error_response(
            StatusCode::NOT_FOUND,
            "terminal_gone",
            "That shell is closed",
            None,
        );
    };
    // The replay and the live receiver are taken together, so output that lands
    // while a client joins is delivered exactly once, before or after the split.
    let (replay, receiver) = terminal.subscribe_with_replay();
    let mut live = TerminalViewer::new(state.terminals().clone(), term_id, receiver);
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<bytes::Bytes, std::io::Error>>(64);
    tokio::spawn(async move {
        // A handle that only watches the response also closes the shell at once
        // when a viewer leaves: the send path would otherwise notice at the next
        // heartbeat.
        let closing = tx.clone();
        let closed = closing.closed();
        tokio::pin!(closed);
        if tx
            .send(Ok(bytes::Bytes::from_static(b"retry: 2000\n\n")))
            .await
            .is_err()
        {
            return;
        }
        // What a reconnecting client missed is marked as replay: its screen starts
        // over, and queries in the replayed bytes are not answered a second time.
        for chunk in replay {
            let frame = format!("event: replay\ndata: {}\n\n", json!({ "text": chunk }));
            if tx.send(Ok(bytes::Bytes::from(frame))).await.is_err() {
                return;
            }
        }
        // An exit that happened before this view joined is delivered from the
        // shell's own record: a broadcast has no backlog for a late receiver.
        if terminal.has_exited() {
            let _ = tx.send(Ok(bytes::Bytes::from(terminal_exit_frame(terminal.exit_code())))).await;
            return;
        }
        let mut heartbeat = tokio::time::interval(std::time::Duration::from_millis(heartbeat_ms()));
        heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                biased;
                event = live.receiver().recv() => match event {
                    Ok(TerminalEvent::Data(bytes)) => {
                        let frame = format!("event: terminal\ndata: {}\n\n", json!({ "text": String::from_utf8_lossy(&bytes) }));
                        if tx.send(Ok(bytes::Bytes::from(frame))).await.is_err() {
                            return;
                        }
                    }
                    Ok(TerminalEvent::Exit(code)) => {
                        let _ = tx.send(Ok(bytes::Bytes::from(terminal_exit_frame(code)))).await;
                        return;
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        // This viewer fell behind the broadcast; the retained replay is
                        // the only complete screen it can still be given.
                        for chunk in terminal.replay_chunks() {
                            let frame = format!("event: replay\ndata: {}\n\n", json!({ "text": chunk }));
                            if tx.send(Ok(bytes::Bytes::from(frame))).await.is_err() {
                                return;
                            }
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                },
                _ = heartbeat.tick() => {
                    // A shell can exit between this view's subscribe and its first
                    // live read; ask the record rather than hanging on a lost event.
                    if terminal.has_exited() {
                        let _ = tx.send(Ok(bytes::Bytes::from(terminal_exit_frame(terminal.exit_code())))).await;
                        return;
                    }
                    if tx.send(Ok(bytes::Bytes::from_static(b"event: heartbeat\ndata: {}\n\n"))).await.is_err() {
                        return;
                    }
                }
                _ = &mut closed => return,
            }
        }
    });
    sse_response(rx)
}

/// The terminal stream's last frame: its exit status, then the response ends.
fn terminal_exit_frame(code: Option<i32>) -> String {
    format!("event: exit\ndata: {}\n\n", json!({ "code": code, "signal": null }))
}

/// A viewer owns its live receiver until the response task ends. Dropping the
/// receiver first lets the registry see whether this was the last viewer.
struct TerminalViewer {
    terminals: Arc<Terminals>,
    id: String,
    receiver: Option<broadcast::Receiver<TerminalEvent>>,
}

impl TerminalViewer {
    fn new(terminals: Arc<Terminals>, id: String, receiver: broadcast::Receiver<TerminalEvent>) -> Self {
        Self { terminals, id, receiver: Some(receiver) }
    }

    fn receiver(&mut self) -> &mut broadcast::Receiver<TerminalEvent> {
        self.receiver.as_mut().expect("viewer still owns its receiver")
    }
}

impl Drop for TerminalViewer {
    fn drop(&mut self) {
        self.receiver.take();
        self.terminals.viewer_gone(&self.id);
    }
}
/// A method the route does not offer: Express answers 404 for these, and the route
/// table knows which ones the server has.
async fn unported_method(State(state): State<AppState>, req: Request) -> Response {
    unported_response(&state, req).await
}

/// A route the server knows but has not ported: its machine-only gate and body
/// validation answer first, so a client sees the same refusals it always did.
async fn unported_response(state: &AppState, req: Request) -> Response {
    let method = req.method().as_str().to_string();
    let path = req.uri().path().to_string();
    let Some(route) = crate::route_table::find(&method, &path) else {
        return error_response(StatusCode::NOT_FOUND, "not_found", "Not found", None);
    };
    let trusted = trusted_of(&req);
    if route.local_only
        && let Some(refusal) = require_this_machine(trusted.as_ref(), MACHINE_CHECKOUT)
    {
        return refusal;
    }
    // The answers a guard gives before any body is read, as the TypeScript routes do.
    match (method.as_str(), path.as_str()) {
        ("POST", "/api/render") => {
            return error_response(StatusCode::FORBIDDEN,"bad_render_token","Not a live chat's render token",None);
        }
        ("POST", "/api/orchestration/call") => {
            return error_response(
                StatusCode::UNAUTHORIZED,
                "bad_orch_token",
                "This call needs a chat's orchestration token",
                None,
            );
        }
        ("POST", "/api/page-guest/redeem") => {
            return error_response(
                StatusCode::GONE,
                "guest_expired",
                "Guest link expired or invalid",
                None,
            );
        }
        ("POST", "/api/workspaces/{id}/upload") => {}
        _ => {}
    }
    if path.starts_with("/api/hooks/") && method == "POST" {
        return error_response(StatusCode::NOT_FOUND, "no_hook", "No such hook", None);
    }
    if let Some(rest) = path.strip_prefix("/api/races/") {
        let parts: Vec<&str> = rest.split('/').collect();
        if parts.len() == 2 && parts[1] == "cleanup" && method == "POST" {
            return error_response(StatusCode::NOT_FOUND, "no_race", "No such race", None);
        }
    }
    if path.starts_with("/api/pages/") && path.ends_with("/guests") && method == "POST" {
        return error_response(
            StatusCode::NOT_FOUND,
            "page_not_pinned",
            "No such pinned page",
            None,
        );
    }
    if path.starts_with("/api/chats/") && path.ends_with("/preview") && method == "POST"
        && let Some(rest)=path.strip_prefix("/api/chats/")
        && let Some((id,render))=rest.split_once("/html-render/")
        && let Some(render_id)=render.strip_suffix("/preview")
        && let Some(chat)=state.chats().get(id)
    {
        if !crate::html_render::is_render_id(render_id)||!chat.with_items(|items|items.iter().any(|item|item["htmlRender"]["id"].as_str()==Some(render_id))){return error_response(StatusCode::NOT_FOUND,"render_missing","That page is not in this chat",None);}
        if crate::html_render::read(&state.config().state_dir,render_id).is_none(){return error_response(StatusCode::NOT_FOUND,"render_missing","That page is no longer in the render store",None);}
        return not_ported("POST /api/chats/{id}/html-render/{renderId}/preview: bounded Chromium capture");
    }
    if route.body {
        let is_json = req
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|v| v.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case("application/json"))
            .unwrap_or(false);
        let bytes = match read_limited(req, 4 * 1024 * 1024).await {
            Ok(body) if body.oversized => return too_large(false),
            Ok(body) => body.bytes,
            Err(response) => return response,
        };
        if is_json && !bytes.is_empty() {
            match serde_json::from_slice::<serde_json::Value>(&bytes) {
                Ok(serde_json::Value::Object(_)) => {}
                Ok(_) => {
                    return error_response(
                        StatusCode::BAD_REQUEST,
                        "invalid_request",
                        "Expected an object body",
                        None,
                    );
                }
                Err(_) => {
                    return error_response(
                        StatusCode::BAD_REQUEST,
                        "bad_request",
                        "Malformed request",
                        None,
                    );
                }
            }
        }
    }
    not_ported(&format!("{method} {path}"))
}

fn board_refusal(error: BoardError) -> Response {
    error_response(
        StatusCode::from_u16(error.status).unwrap_or(StatusCode::BAD_REQUEST),
        error.code,
        &error.message,
        None,
    )
}

fn prompt_refusal(error: PromptError) -> Response {
    error_response(
        StatusCode::from_u16(error.status).unwrap_or(StatusCode::BAD_REQUEST),
        error.code,
        &error.message,
        None,
    )
}

/// `GET /api/bots`: every profile the room editor offers.
async fn list_bots(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    // A bare array, as the reference answers: the page calls `.find` on it, so a wrapper
    // object here throws in the chat view and blanks the whole screen.
    Json(json!(
        state
            .boards()
            .bots()
            .iter()
            .map(bot_view)
            .collect::<Vec<_>>()
    ))
    .into_response()
}

fn bot_view(bot: &crate::boards::BotRecord) -> Value {
    serde_json::to_value(bot).unwrap_or(Value::Null)
}

/// `POST /api/bots { name, harnessId, … }`: a new bot profile.
async fn create_bot(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "boards.manage") {
        return refusal;
    }
    let body = match object_body(req, 64 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(name) = body.get("name").and_then(|v| v.as_str()) else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "name: must be a string",
            None,
        );
    };
    let Some(harness_id) = body.get("harnessId").and_then(|v| v.as_str()) else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "harnessId: must be a string",
            None,
        );
    };
    let patch = body.as_object().cloned().unwrap_or_default();
    match state.boards().create_bot(name, harness_id, &patch) {
        Ok(bot) => (StatusCode::CREATED, Json(bot_view(&bot))).into_response(),
        Err(error) => board_refusal(error),
    }
}

async fn patch_bot(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "boards.manage") {
        return refusal;
    }
    let body = match object_body(req, 64 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let patch = body.as_object().cloned().unwrap_or_default();
    if let Err(error)=state.boards().assert_bot_idle(&id){return board_refusal(error);}
    match state.boards().patch_bot(&id, &patch) {
        Ok(bot) => Json(bot_view(&bot)).into_response(),
        Err(error) => board_refusal(error),
    }
}

/// `GET /api/bots/{id}/revisions`: a bot's earlier versions, newest first.
async fn bot_revisions(State(state): State<AppState>, axum::extract::Path(id): axum::extract::Path<String>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") { return refusal; }
    match state.boards().bot_revisions(&id) {
        Ok(list) => Json(list).into_response(),
        Err(error) => board_refusal(error),
    }
}

/// `POST /api/bots/{id}/revisions/{revision}/restore`: an earlier version back as a new revision; `baseRevision` is
/// the revision the editor shows, so a restore over a newer save is refused like a stale patch.
async fn restore_bot(State(state): State<AppState>, axum::extract::Path((id, revision)): axum::extract::Path<(String, String)>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "boards.manage") { return refusal; }
    let body = match object_body(req, 4 * 1024).await { Ok(body) => body, Err(response) => return response };
    let Ok(revision) = revision.parse::<u32>() else { return error_response(StatusCode::NOT_FOUND, "no_revision", "No such revision", None) };
    if let Err(error) = state.boards().assert_bot_idle(&id) { return board_refusal(error); }
    match state.boards().restore_bot(&id, revision, body.get("baseRevision").and_then(Value::as_u64)) {
        Ok(bot) => Json(bot_view(&bot)).into_response(),
        Err(error) => board_refusal(error),
    }
}

async fn delete_bot(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "boards.manage") {
        return refusal;
    }
    // A bot a room seats is refused: a room must never name a profile that is gone.
    match state.boards().delete_bot(&id) {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(error) => error_response(
            StatusCode::from_u16(error.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            error.code,
            &error.message,
            None,
        ),
    }
}

/// `GET /api/rooms/{id}/history`: the room's own record log, a bounded page at a time.
async fn room_history(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    match state.boards().history(&id) {
        Ok(body) => Json(body).into_response(),
        Err(error) => board_refusal(error),
    }
}

/// `GET /api/rooms/{id}/export`: one room as Markdown, named as a download.
async fn room_export(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let markdown = match state.boards().export(&id) {
        Ok(markdown) => markdown,
        Err(error) => return board_refusal(error),
    };
    let slug = state
        .boards()
        .room(&id)
        .map(|room| {
            let lowered: String = room
                .name
                .to_lowercase()
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                .collect();
            let trimmed = lowered.trim_matches('-').chars().take(40).collect::<String>();
            if trimmed.is_empty() { "room".to_string() } else { trimmed }
        })
        .unwrap_or_else(|| "room".to_string());
    let day = now_millis() / 86_400_000;
    let mut response = markdown.into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/markdown; charset=utf-8"),
    );
    if let Ok(value) = HeaderValue::from_str(&format!(
        "attachment; filename=\"{slug}-{day}.md\""
    )) {
        response.headers_mut().insert(header::CONTENT_DISPOSITION, value);
    }
    response
}

/// `POST /api/rooms/{id}/stop`: end whatever turn the room holds.
async fn room_stop(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "boards.manage") {
        return refusal;
    }
    match state.boards().stop(&id) {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(error) => board_refusal(error),
    }
}

/// `DELETE /api/rooms/{id}/queue/{turnId}`: drop a turn before it starts, and answer the queue.
async fn room_cancel_queued(
    State(state): State<AppState>,
    axum::extract::Path((id, turn_id)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "boards.manage") {
        return refusal;
    }
    match state.boards().cancel_queued(&id, &turn_id) {
        Ok(body) => Json(body).into_response(),
        Err(error) => board_refusal(error),
    }
}

/// Add a bounded enabled membership; the harness must be registered and available.
async fn room_add_member(State(state):State<AppState>,axum::extract::Path(id):axum::extract::Path<String>,req:Request)->Response {
    if let Some(refusal)=require_grant(&state,trusted_of(&req).as_ref(),"boards.manage"){return refusal;}
    let body=match object_body(req,64*1024).await{Ok(body)=>body,Err(response)=>return response};
    let Some(bot_id)=body["botId"].as_str()else{return error_response(StatusCode::BAD_REQUEST,"invalid_request","botId is required",None);};
    let Some(handle)=body["handle"].as_str()else{return error_response(StatusCode::BAD_REQUEST,"invalid_request","handle is required",None);};
    let valid_harness = match state.boards().bot(bot_id).and_then(|bot| state.adapter_for(&bot.harness_id)) {
        Some(adapter) => match tokio::task::spawn_blocking(move || adapter.status().available).await {
            Ok(available) => available,
            Err(_) => return error_response(StatusCode::INTERNAL_SERVER_ERROR,"internal","Internal error",None),
        },
        None => false,
    };
    if !valid_harness {return error_response(StatusCode::UNPROCESSABLE_ENTITY,"harness_unavailable","This bot's harness is unavailable",None);}
    let patch=body.as_object().cloned().unwrap_or_default();
    match state.boards().add_member(&id,bot_id,handle,&patch) {
        Ok(room)=>Json(state.boards().snapshot(&room)).into_response(),
        Err(error)=>board_refusal(error),
    }
}

/// `PATCH /api/rooms/{id}/members/{memberId}`: a seat's consultants and flags.
async fn patch_room_member(State(state): State<AppState>, axum::extract::Path((id, member_id)): axum::extract::Path<(String, String)>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "boards.manage") {
        return refusal;
    }
    let body = match object_body(req, 64 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let patch = body.as_object().cloned().unwrap_or_default();
    match state.boards().patch_member(&id, &member_id, &patch) {
        Ok(snapshot) => Json(snapshot).into_response(),
        Err(error) => board_refusal(error),
    }
}

/// `DELETE /api/rooms/{id}/members/{memberId}`: the seat leaves the room.
async fn room_remove_member(
    State(state): State<AppState>,
    axum::extract::Path((id, member_id)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "boards.manage") {
        return refusal;
    }
    match state.boards().remove_member(&id, &member_id) {
        Ok(body) => Json(body).into_response(),
        Err(error) => board_refusal(error),
    }
}

/// `POST /api/rooms/{id}/members/{memberId}/reset`: a fresh session for that seat.
async fn room_reset_member(
    State(state): State<AppState>,
    axum::extract::Path((id, member_id)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "boards.manage") {
        return refusal;
    }
    match state.boards().reset_member_session(&id, &member_id) {
        Ok(body) => Json(body).into_response(),
        Err(error) => board_refusal(error),
    }
}

async fn list_rooms(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    // The list route answers an array of the same rows the overview stream carries: a row
    // without its `usage` (or status) is one the page cannot draw.
    let rooms: Vec<Value> = state.boards().rooms().iter().map(|room| state.boards().summary(room)).collect();
    Json(rooms).into_response()
}

/// `POST /api/rooms { name, workspaceId, members }`: a room and its opening snapshot.
async fn create_room(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "boards.manage") {
        return refusal;
    }
    let body = match object_body(req, 256 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(name) = body.get("name").and_then(|v| v.as_str()) else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "name: must be a string",
            None,
        );
    };
    let Some(workspace_id) = body.get("workspaceId").and_then(|v| v.as_str()) else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "workspaceId: must be a string",
            None,
        );
    };
    let Some(members) = body.get("members").and_then(|v| v.as_array()) else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "members: must be a list",
            None,
        );
    };
    let mut records = Vec::new();
    for member in members {
        let Some(bot_id) = member.get("botId").and_then(|v| v.as_str()) else {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "members: each needs a botId",
                None,
            );
        };
        if state.boards().bot(bot_id).is_none() {
            return error_response(StatusCode::NOT_FOUND, "no_bot", "No such bot", None);
        }
        let handle = member
            .get("handle")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| {
                state
                    .boards()
                    .bot(bot_id)
                    .map(|bot| bot.name.to_lowercase().replace(' ', "-"))
                    .unwrap_or_else(|| "member".to_string())
            });
        records.push(MemberRecord {
            id: String::new(),
            bot_id: bot_id.to_string(),
            handle,
            rank: member.get("rank").and_then(|v| v.as_i64()).unwrap_or(0),
            can_lead: member
                .get("canLead")
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
            consultable: member
                .get("consultable")
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
            enabled: true, native_session: None, delivered_seq: 0, session_revision: 0,
            consultants: member
                .get("consultants")
                .and_then(|v| v.as_array())
                .map(|list| {
                    list.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
        });
    }
    // The editor picks the lead separately from the add order: the member it names is the
    // one that leads, and nobody else does.
    if let Some(lead) = body.get("leadBotId").and_then(Value::as_str) {
        // `canLead` is eligibility; this field selects the actual lead among eligible members.
        if records.iter().filter(|member| member.bot_id == lead).count() != 1
            || !records.iter().any(|member| member.bot_id == lead && member.can_lead)
        {
            return error_response(StatusCode::BAD_REQUEST, "bad_lead", "Name exactly one eligible member as the lead", None);
        }
    }
    let workspace = match state.workspaces().get(workspace_id).await {
        Ok(workspace) => workspace,
        Err(error) => return workspace_refusal(error),
    };
    let topic = body.get("topic").and_then(|v| v.as_str());
    match state
        .boards()
        .create_room(name, topic, workspace_id, &workspace.name, &workspace.path, &records)
    {
        Ok(mut room) => {
            if let Some(selected) = body.get("leadBotId").and_then(Value::as_str).and_then(|lead| {
                room.members.iter().find(|member| member.bot_id == lead).map(|member| member.id.clone())
            }) {
                room.lead_member_id = Some(selected);
                if let Err(error) = state.boards().write_room(room.clone()) { return board_refusal(error); }
            }
            // A sidebar learns about a new room from the overview stream; without this row
            // the room exists and never appears in the list the editor returns to.
            state.chats().announce_room(state.boards().summary(&room));
            (StatusCode::CREATED, Json(state.boards().snapshot(&room))).into_response()
        }
        Err(error) => board_refusal(error),
    }
}

async fn get_room(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    match state.boards().room(&id) {
        Some(room) => Json(state.boards().snapshot(&room)).into_response(),
        None => error_response(StatusCode::NOT_FOUND, "no_room", "No such room", None),
    }
}

async fn patch_room(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "boards.manage") {
        return refusal;
    }
    let body = match object_body(req, 64 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let patch = body.as_object().cloned().unwrap_or_default();
    match state.boards().patch_room(&id, &patch) {
        Ok(room) => {
            // A rename or an archive is a row change: the list follows it the same way.
            state.chats().announce_room(state.boards().summary(&room));
            Json(state.boards().snapshot(&room)).into_response()
        }
        Err(error) => board_refusal(error),
    }
}

async fn room_usage(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    match state.boards().room(&id) {
        Some(room) => Json(state.boards().snapshot(&room)["usage"].clone()).into_response(),
        None => error_response(StatusCode::NOT_FOUND, "no_room", "No such room", None),
    }
}

/// One room's stream: its snapshot first, then heartbeats until the room's engine lands.
async fn room_events(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let Some(room) = state.boards().room(&id) else {
        return error_response(StatusCode::NOT_FOUND, "no_room", "No such room", None);
    };
    let cursor=last_event_id(&req);
    let snapshot=state.boards().snapshot(&room);
    let (replay,_,can_resume)=state.boards().room_replay(&id,cursor);
    let mut live = state.boards().subscribe_room(&id);
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<bytes::Bytes, std::io::Error>>(64);
    tokio::spawn(async move {
        if !can_resume {
            let first = format!(
                "retry: 2000\n\nevent: room\ndata: {}\n\n",
                json!({ "type": "snapshot", "snapshot": snapshot })
            );
            if tx.send(Ok(bytes::Bytes::from(first))).await.is_err() { return; }
        }
        for event in replay {
            let text=format!("id: {}\nevent: room\ndata: {}\n\n",event["lastEventId"].as_u64().unwrap_or(0),event);
            if tx.send(Ok(bytes::Bytes::from(text))).await.is_err(){return;}
        }
        let mut heartbeat = tokio::time::interval(std::time::Duration::from_millis(heartbeat_ms()));
        heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                frame = live.recv() => match frame {
                    Ok(event) => {
                        let text = format!("id: {}\nevent: room\ndata: {event}\n\n",event["lastEventId"].as_u64().unwrap_or(0));
                        if tx.send(Ok(bytes::Bytes::from(text))).await.is_err() {
                            return;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) | Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                },
                _ = heartbeat.tick() => {
                    if tx.send(Ok(bytes::Bytes::from_static(b"event: heartbeat\ndata: {}\n\n"))).await.is_err() {
                        return;
                    }
                }
            }
        }
    });
    sse_response(rx)
}

/// The overview stream: a snapshot marker when a client has no place to resume,
/// the entries it missed, then every chat's status row as it changes.
async fn overview_events(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let last = last_event_id(&req);
    let (replay, mut live, marker) = state.chats().subscribe_overview(last);
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<bytes::Bytes, std::io::Error>>(64);
    let remote = state.computers().map(|computers| computers.remotes.subscribe_overview());
    let remote_replay = state.computers().map(|computers| computers.remotes.initial_overview()).unwrap_or_default();
    tokio::spawn(async move {
        if tx.send(Ok(bytes::Bytes::from_static(b"retry: 2000\n\n"))).await.is_err() { return; }
        // client reloads the ordinary lists once, rather than applying deltas it never saw.
        // `subscribe_overview` reports that with a nonzero cursor; zero is the newest id.
        if last.is_none() || marker != 0 {
            let first = format!(
                "id: {marker}\nevent: chat\ndata: {}\n\n",
                json!({ "type": "snapshot" })
            );
            if tx.send(Ok(bytes::Bytes::from(first))).await.is_err() {
                return;
            }
            if state.harnesses_just_replaced() {
                let rows = format!("id: {marker}\nevent: chat\ndata: {}\n\n", json!({ "type": "harnesses" }));
                if tx.send(Ok(bytes::Bytes::from(rows))).await.is_err() { return; }
            }
        }
        for frame in replay {
            if tx
                .send(Ok(frame.bytes()))
                .await
                .is_err()
            {
                return;
            }
        }
        let mut heartbeat = tokio::time::interval(std::time::Duration::from_millis(heartbeat_ms()));
        heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut remote = remote;
        let mut remote_seq = marker;
        if last.unwrap_or(0) == 0 {
            for event in remote_replay {
                remote_seq=remote_seq.saturating_add(1);
                let frame=format!("id: {remote_seq}\nevent: chat\ndata: {event}\n\n");
                if tx.send(Ok(bytes::Bytes::from(frame))).await.is_err() { return; }
            }
        }
        loop {
            tokio::select! {
                frame = live.recv() => match frame {
                    Ok(frame) => {
                        if tx.send(Ok(frame.bytes())).await.is_err() {
                            return;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        // The missed metadata is no longer replayable to this socket. Send the
                        // snapshot marker at the current head, as OverviewLog::subscribe does
                        // for an old cursor: the browser reloads the ordinary lists rather than
                        // keeping partial live/asking state. An mpsc send preserves ordering
                        // with the frames this task has already forwarded.
                        let marker = state.chats().overview_head();
                        let snapshot = format!(
                            "id: {marker}\nevent: chat\ndata: {}\n\n",
                            json!({ "type": "snapshot" })
                        );
                        if tx.send(Ok(bytes::Bytes::from(snapshot))).await.is_err() {
                            return;
                        }
                        continue;
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                },
                _ = heartbeat.tick() => {
                    if tx.send(Ok(bytes::Bytes::from_static(b"event: heartbeat\ndata: {}\n\n"))).await.is_err() {
                        return;
                    }
                }
                event = async { match remote.as_mut() { Some(remote) => remote.recv().await, None => std::future::pending().await } } => {
                    match event {
                        Ok(event) => {
                            remote_seq = remote_seq.saturating_add(1);
                            let frame = format!("id: {remote_seq}\nevent: chat\ndata: {event}\n\n");
                            if tx.send(Ok(bytes::Bytes::from(frame))).await.is_err() { return; }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                            remote_seq = remote_seq.saturating_add(1);
                            let frame = format!("id: {remote_seq}\nevent: chat\ndata: {}\n\n", json!({"type":"snapshot"}));
                            if tx.send(Ok(bytes::Bytes::from(frame))).await.is_err() { return; }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => { remote = None; }
                    }
                }
            }
        }
    });
    sse_response(rx)
}

fn sse_response(rx: tokio::sync::mpsc::Receiver<Result<bytes::Bytes, std::io::Error>>) -> Response {
    let body = Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(rx));
    let mut response = Response::new(body);
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream; charset=utf-8"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache, no-store, no-transform"),
    );
    headers.insert(header::CONNECTION, HeaderValue::from_static("keep-alive"));
    headers.insert(
        header::HeaderName::from_static("x-accel-buffering"),
        HeaderValue::from_static("no"),
    );
    response
}

/// The project a workspace route names, or its refusal.
pub(crate) async fn workspace_of(state: &AppState, id: &str) -> Result<WorkspaceInfo, Response> {
    state.workspaces().get(id).await.map_err(workspace_refusal)
}

async fn workspace_files(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let workspace = match workspace_of(&state, &id).await {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    // The mention query narrows the list the way the picker expects: the reference ranks by the
    // name, then the path, then the query's letters in order, and answers the best thirty.
    let query = query_param(&req, "q").unwrap_or_default();
    match awui_core::project::list_files(std::path::Path::new(&workspace.path)).await {
        Ok(files) => Json(json!({ "files": awui_core::project::search_files(&files, &query, 30) })).into_response(),
        Err(error) => error_response(
            StatusCode::from_u16(error.status).unwrap_or(StatusCode::BAD_REQUEST),
            error.code,
            &error.message,
            None,
        ),
    }
}

async fn workspace_file(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let workspace = match workspace_of(&state, &id).await {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    let Some(path) = query_param(&req, "path") else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "path: a file is required",
            None,
        );
    };
    // The viewer's own answer: the size, whether it is binary, the line count and the shown path,
    // as `file-view.ts`'s `viewFile` states them. A client reads `lines` and `size` directly.
    match awui_core::project::view_file(std::path::Path::new(&workspace.path), &path).await {
        Ok(view) => Json(view).into_response(),
        Err(error) => error_response(
            StatusCode::from_u16(error.status).unwrap_or(StatusCode::BAD_REQUEST),
            error.code,
            &error.message,
            None,
        ),
    }
}

async fn workspace_search(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let workspace = match workspace_of(&state, &id).await {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    let Some(query) = query_param(&req, "q").filter(|q| !q.is_empty()) else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "q: a search term is required",
            None,
        );
    };
    match awui_core::project::search(std::path::Path::new(&workspace.path), &query).await {
        Ok(matches) => Json(json!({ "matches": matches })).into_response(),
        Err(error) => error_response(
            StatusCode::from_u16(error.status).unwrap_or(StatusCode::BAD_REQUEST),
            error.code,
            &error.message,
            None,
        ),
    }
}

/// Read a bounded body before returning its size verdict. Returning 413 through axum's
/// `to_bytes(limit)` leaves the rest unread, and Hyper closes that connection while a
/// peer is still writing. Consume a finite declared excess instead, within this bound.
pub(crate) struct ReadBody {
    pub(crate) bytes: Bytes,
    pub(crate) oversized: bool,
}

async fn read_limited_parts(
    (parts, body): (axum::http::request::Parts, Body),
    limit: usize,
) -> Result<(axum::http::request::Parts, ReadBody), Response> {
    let declared = parts
        .headers
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());
    if declared.is_none() && parts.method == axum::http::Method::DELETE {
        // A DELETE names what to stop; the browser sends no body and no length. Reading it as
        // an unknown-length stream refused every Stop with a 413 before this branch.
        return Ok((parts, ReadBody { bytes: Bytes::new(), oversized: false }));
    }
    if !declared.is_some_and(|length| length <= (limit + 16 * 1024 * 1024) as u64) {
        // Unknown or plainly excessive input is never drained without a bound.
        return Err(too_large(true));
    }
    let mut stream = body.into_data_stream();
    let mut retained = Vec::new();
    let mut oversized = false;
    while let Some(chunk) = StreamExt::next(&mut stream).await {
        match chunk {
            Ok(chunk) => {
                if !oversized {
                    oversized = retained.len().saturating_add(chunk.len()) > limit;
                    if !oversized { retained.extend_from_slice(&chunk); }
                }
            }
            Err(_) => return Err(too_large(true)),
        }
    }
    Ok((parts, ReadBody { bytes: Bytes::from(retained), oversized }))
}

pub(crate) async fn read_limited(req: Request, limit: usize) -> Result<ReadBody, Response> {
    let (_parts, read) = read_limited_parts(req.into_parts(), limit).await?;
    Ok(read)
}

fn too_large(close: bool) -> Response {
    let mut response = error_response(StatusCode::PAYLOAD_TOO_LARGE, "bad_request", "Request too large", None);
    if close {
        response.headers_mut().insert(header::CONNECTION, HeaderValue::from_static("close"));
    }
    response
}
/// `POST /api/workspaces/{id}/upload?name=`: one new file, at most 8 MB.
async fn workspace_upload(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let workspace = match workspace_of(&state, &id).await {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    let Some(name) = query_param(&req, "name") else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "name: a file name is required",
            None,
        );
    };
    let body = match read_limited(req, awui_core::project::MAX_UPLOAD_BYTES).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    if body.oversized { return too_large(false); }
    let bytes = body.bytes;
    match awui_core::project::upload(std::path::Path::new(&workspace.path), &name, &bytes).await {
        // `upload` already answers `{ path, bytes }`. Wrapping it again made `path` an object,
        // so a client that builds an `@mention` from it put `@[object Object]` in the draft.
        Ok(stored) => (StatusCode::CREATED, Json(stored)).into_response(),
        Err(error) => error_response(
            StatusCode::from_u16(error.status).unwrap_or(StatusCode::BAD_REQUEST),
            error.code,
            &error.message,
            None,
        ),
    }
}

async fn direnv_allow(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "workspaces.manage") {
        return refusal;
    }
    let workspace = match workspace_of(&state, &id).await {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    // Approving writes the user's own direnv consent (~/.local/share/direnv/allow), the same
    // file `direnv allow` asks for in a terminal, so it takes the grant that manages projects.
    let path = std::path::Path::new(&workspace.path);
    if !awui_core::direnv::state_of(path).blocked {
        return error_response(StatusCode::CONFLICT, "not_blocked", "No blocked .envrc here", None);
    }
    if !awui_core::direnv::allow(path) {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "direnv_failed", "direnv allow did not run", None);
    }
    match workspace_of(&state, &id).await {
        Ok(fresh) => Json(fresh).into_response(),
        Err(response) => response,
    }
}

/// `PUT /api/workspaces/{id}/icon`: a person's pick for a project's icon, the same on every
/// device. Cosmetic, but it changes what every device shows, so it takes the grant that
/// manages projects rather than chat.read.
async fn put_icon(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "workspaces.manage") {
        return refusal;
    }
    let workspace = match workspace_of(&state, &id).await {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    let body = match object_body(req, 16 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    // The pick schema is strict: a key it does not know, a glyph beside a text, or a value
    // outside the picker's choices is a refusal, never silently dropped.
    let fields = body.as_object().cloned().unwrap_or_default();
    let unknown = fields.keys().any(|key| !matches!(key.as_str(), "glyph" | "text" | "hue"));
    let both = fields.contains_key("glyph") && fields.contains_key("text");
    let glyph_bad = fields.get("glyph").is_some_and(|value| {
        value.as_str().is_none_or(|glyph| !crate::project_icons::GLYPHS.contains(&glyph))
    });
    let text_bad = fields.get("text").is_some_and(|value| {
        value.as_str().is_none_or(|text| text.trim().is_empty() || text.chars().count() > 16)
    });
    let hue_bad = fields.get("hue").is_some_and(|value| {
        value.as_u64().is_none_or(|hue| !(1..=6).contains(&hue))
    });
    if unknown || both || glyph_bad || text_bad || hue_bad {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "Not a project icon pick", None);
    }
    let pick = crate::project_icons::Pick::from_json(&body);
    let stored = state.project_icons().set_pick(&workspace.id, pick);
    state.invalidate_sessions();
    let icon = state.project_icons().icon_of(&workspace);
    Json(json!({ "icon": icon, "pick": stored })).into_response()
}

/// `DELETE /api/workspaces/{id}/icon`: drop the pick; the repo's logo or what the folder holds
/// shows again.
async fn delete_icon(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "workspaces.manage") {
        return refusal;
    }
    let workspace = match workspace_of(&state, &id).await {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    state.project_icons().set_pick(&workspace.id, None);
    state.invalidate_sessions();
    Json(json!({ "icon": state.project_icons().icon_of(&workspace) })).into_response()
}

async fn project_config(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let workspace = match workspace_of(&state, &id).await {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    let status = awui_core::project_config::read(std::path::Path::new(&workspace.path)).map(|read| {
        let mut out = json!({
            "file": awui_core::project_config::PROJECT_CONFIG_FILE,
            "hash": read.hash,
            "trusted": state.project_config_trust().is_trusted(&workspace.path, &read.hash),
            "config": read.config,
        });
        if let Some(problem) = read.problem {
            out["problem"] = json!(problem);
        }
        out
    });
    Json(json!({ "config": status })).into_response()
}

/// `POST /api/workspaces/{id}/project-config/trust { hash }`: trust exactly one version.
async fn trust_project_config(State(state): State<AppState>, axum::extract::Path(id): axum::extract::Path<String>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "workspaces.manage") {
        return refusal;
    }
    let workspace = match workspace_of(&state, &id).await {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    let body = match object_body(req, 16 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(hash) = body.get("hash").and_then(Value::as_str).filter(|hash| !hash.is_empty() && hash.chars().count() <= 64) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "hash: is required", None);
    };
    let Some(read) = awui_core::project_config::read(std::path::Path::new(&workspace.path)) else {
        return error_response(StatusCode::NOT_FOUND, "no_config", "This project has no awui.yml", None);
    };
    if read.hash != hash {
        return error_response(StatusCode::CONFLICT, "config_changed", "That file changed since it was shown; read it again before trusting it", None);
    }
    if let Some(problem) = read.problem {
        return error_response(StatusCode::UNPROCESSABLE_ENTITY, "bad_config", &problem, None);
    }
    state.project_config_trust().trust(&workspace.path, &read.hash);
    Json(json!({ "trusted": true, "hash": read.hash })).into_response()
}

async fn project_skills(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    if let Err(response) = workspace_of(&state, &id).await {
        return response;
    }
    error_response(
        StatusCode::NOT_FOUND,
        "no_config",
        "This project has no awui.yml",
        None,
    )
}

async fn workspace_logo(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let workspace = match workspace_of(&state, &id).await {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    // The logo is a raster file the server found at a fixed place inside the project and
    // checked by its first bytes; the browser names only the workspace, never a path.
    let Some(logo) = state.project_icons().logo_of(&workspace.path) else {
        return error_response(StatusCode::NOT_FOUND, "no_logo", "This project has no logo", None);
    };
    let Ok(bytes) = std::fs::read(&logo.file) else {
        return error_response(StatusCode::NOT_FOUND, "no_logo", "This project has no logo", None);
    };
    if bytes.len() as u64 > crate::project_icons::MAX_LOGO_BYTES
        || crate::project_icons::raster_type(&bytes[..bytes.len().min(12)]) != Some(logo.mime)
    {
        return error_response(StatusCode::NOT_FOUND, "no_logo", "This project has no logo", None);
    }
    let mut response = bytes.into_response();
    if let Ok(kind) = HeaderValue::from_str(logo.mime) {
        response.headers_mut().insert(header::CONTENT_TYPE, kind);
    }
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=300"));
    response.headers_mut().insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    response
}

async fn workspace_media(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let workspace = match workspace_of(&state, &id).await {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    let Some(path) = query_param(&req, "path") else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "path: a file is required", None);
    };
    match awui_core::project::read_media(std::path::Path::new(&workspace.path), &path).await {
        Ok((bytes, mime)) => {
            // The type is the one we sniffed, and nosniff keeps the browser from second-guessing it.
            let mut response = bytes.into_response();
            let headers = response.headers_mut();
            if let Ok(value) = axum::http::HeaderValue::from_str(mime) {
                headers.insert(axum::http::header::CONTENT_TYPE, value);
            }
            headers.insert("x-content-type-options", axum::http::HeaderValue::from_static("nosniff"));
            headers.insert("content-disposition", axum::http::HeaderValue::from_static("inline"));
            headers.insert("cache-control", axum::http::HeaderValue::from_static("private, max-age=60"));
            response
        }
        Err(error) => error_response(
            StatusCode::from_u16(error.status).unwrap_or(StatusCode::BAD_REQUEST),
            error.code,
            &error.message,
            None,
        ),
    }
}

/// `GET /api/workspaces/{id}/pr-tour?pr=N&regenerate=false`: the saved guide,
/// whose head is checked on navigation; only regenerate replaces its diff.
async fn pr_tour(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let workspace = match workspace_of(&state, &id).await {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    let Some(pr) = query_param(&req, "pr").and_then(|value| value.parse::<u32>().ok()).filter(|pr| (1..=99_999).contains(pr)) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "pr: a pull request number is required", None);
    };
    let regenerate = match query_param(&req, "regenerate").as_deref() {
        None | Some("false") => false,
        Some("true") => true,
        Some(_) => return error_response(StatusCode::BAD_REQUEST, "invalid_request", "regenerate: expected true or false", None),
    };
    match state.inner.pr_tours.read(&workspace, pr, regenerate).await {
        Ok(guide) => Json(guide).into_response(),
        Err(error) => error_response(StatusCode::from_u16(error.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), error.code, &error.message, None),
    }
}


fn pr_field(body: &Value, name: &str, max: usize) -> Option<String> {
    body.get(name).and_then(Value::as_str).filter(|text| !text.is_empty() && text.encode_utf16().count() <= max).map(str::to_string)
}

fn watch_refusal(error: awui_core::pr_shared::Error) -> Response {
    error_response(StatusCode::from_u16(error.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), error.code, &error.message, None)
}

async fn pr_watches(State(state): State<AppState>, axum::extract::Path(id): axum::extract::Path<String>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let Some(chat) = state.chats().get(&id) else {
        return error_response(StatusCode::NOT_FOUND, "chat_not_found", "No such chat", None);
    };
    Json(json!({ "watches": state.inner.pr_watches.list(chat.session_id().as_deref()) })).into_response()
}

async fn pr_watch(State(state): State<AppState>, axum::extract::Path(id): axum::extract::Path<String>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let Some(chat) = state.chats().get(&id) else {
        return error_response(StatusCode::NOT_FOUND, "chat_not_found", "No such chat", None);
    };
    let body = match object_body(req, 8 * 1024).await { Ok(body) => body, Err(response) => return response };
    let Some(url) = pr_field(&body, "url", 2048) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "url: a GitHub pull-request HTTPS URL is required", None);
    };
    let snapshot = match awui_core::pr_watches::read_pr_snapshot(state.github(), &chat.workspace, &url).await {
        Ok(snapshot) => snapshot,
        Err(error) => return watch_refusal(error),
    };
    match state.inner.pr_watches.add(&chat.workspace, &chat.harness_id, chat.session_id().as_deref(), snapshot).await {
        Ok(watch) => {
            state.ensure_pr_watch_polling();
            (StatusCode::CREATED, Json(json!({ "watch": watch }))).into_response()
        }
        Err(error) => watch_refusal(error),
    }
}

async fn pr_unwatch(State(state): State<AppState>, axum::extract::Path(id): axum::extract::Path<String>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let Some(chat) = state.chats().get(&id) else {
        return error_response(StatusCode::NOT_FOUND, "chat_not_found", "No such chat", None);
    };
    let Some(session) = chat.session_id() else {
        return error_response(StatusCode::NOT_FOUND, "no_watch", "This chat has no session bound to a watch", None);
    };
    let body = match object_body(req, 8 * 1024).await { Ok(body) => body, Err(response) => return response };
    let Some(url) = pr_field(&body, "url", 2048) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "url: a GitHub pull-request HTTPS URL is required", None);
    };
    if awui_core::pr_watches::url_number(&url).is_none() {
        return error_response(StatusCode::BAD_REQUEST, "bad_pr", "Use an HTTPS GitHub pull-request URL that ends in /pull/<number>", None);
    }
    match state.inner.pr_watches.remove(&session, &url).await {
        Ok(removed) => {
            state.ensure_pr_watch_polling();
            Json(json!({ "removed": removed })).into_response()
        }
        Err(error) => watch_refusal(error),
    }
}

/// `POST /api/workspaces/{id}/pr-repair`: a new chat with the failing checks and
/// their quoted logs. Nothing is pushed and no existing chat's session is changed.
async fn pr_repair(State(state): State<AppState>, axum::extract::Path(id): axum::extract::Path<String>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let ws = match workspace_of(&state, &id).await { Ok(ws) => ws, Err(response) => return response };
    let body = match object_body(req, 8 * 1024).await { Ok(body) => body, Err(response) => return response };
    let Some(url) = pr_field(&body, "url", 2048) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "url: a GitHub pull-request HTTPS URL is required", None);
    };
    let snapshot = match awui_core::pr_watches::read_pr_snapshot(state.github(), &ws, &url).await {
        Ok(snapshot) => snapshot,
        Err(error) => return watch_refusal(error),
    };
    let failed: Vec<_> = snapshot.checks.iter().filter(|check| awui_core::pr_watches::failure(&check.state)).cloned().collect();
    if failed.is_empty() {
        return error_response(StatusCode::CONFLICT, "no_repair", "This PR has no reported failing checks right now", None);
    }
    let Some(harness_id) = body.get("harnessId").and_then(Value::as_str).filter(|id| !id.is_empty() && id.encode_utf16().count() <= 64) else {
        return error_response(StatusCode::BAD_REQUEST, "unsupported", "A repair chat must name its owning chat's harness", None);
    };
    let Some(adapter) = state.adapter_for(harness_id) else {
        return error_response(StatusCode::NOT_FOUND, "unknown_harness", "Unknown harness", None);
    };
    let Some(status) = state.harness_now(harness_id).await else {
        return error_response(StatusCode::NOT_FOUND, "unknown_harness", "Unknown harness", None);
    };
    if !status.available {
        return error_response(StatusCode::UNPROCESSABLE_ENTITY, "harness_unavailable", &format!("{} is unavailable{}", adapter.display_name(), status.reason.as_ref().map(|reason| format!(": {reason}")).unwrap_or_default()), None);
    }
    let chat = state.chats().create(adapter.as_ref(), ws.clone());
    let mut logs = Vec::new();
    for check in &failed {
        let Some(run_id) = snapshot.failing_runs.iter().find(|run| run.name == check.name).and_then(|run| run.run_id.as_deref()) else { continue };
        match state.github().run_log(&ws, run_id).await {
            Ok(log) => logs.push(format!("{}\n{}", check.name, awui_core::pr_watches::clip_repair_log(&log))),
            Err(_) => {
                state.chats().remove(&chat.chat_id);
                return error_response(StatusCode::INTERNAL_SERVER_ERROR, "internal", "Internal error", None);
            }
        }
    }
    let evidence = if !logs.is_empty() {
        logs.join("\n\n")
    } else if !snapshot.review_excerpts.is_empty() {
        snapshot.review_excerpts.join("\n")
    } else {
        "No log was available for these failing checks.".to_string()
    };
    let prompt = awui_core::pr_watches::repair_prompt(&snapshot.title, &snapshot.url, &failed, &evidence);
    chat.send_as(&prompt, Some("agent"));
    if !snapshot.failing_runs.is_empty()
        && let Some(session) = chat.session_id()
        && let Err(error) = state.inner.pr_watches.record_repair(&session, &chat.chat_id, &snapshot.url).await
    {
        return watch_refusal(error);
    }
    (StatusCode::CREATED, Json(json!({ "chat": chat.snapshot_json() }))).into_response()
}

async fn deliver_watch(state: &AppState, watch: &awui_core::pr_watches::PrWatch, report: String) -> Result<(), awui_core::pr_shared::Error> {
    let native = watch.native_id.strip_prefix(&format!("{}:", watch.harness_id)).unwrap_or(&watch.native_id);
    let mut chat = state.chats().list().into_iter().find(|chat| chat.session_id().as_deref() == Some(watch.native_id.as_str()));
    if chat.is_none() {
        let ws = state.workspaces().get(&watch.workspace_id).await.map_err(|error| awui_core::pr_shared::Error::new(error.status, error.code, error.message))?;
        let adapter = state.adapter_for(&watch.harness_id).ok_or_else(|| awui_core::pr_shared::Error::new(404, "unknown_harness", "Unknown harness"))?;
        let history = read_history(&adapter, &ws.path, native).await.unwrap_or_default();
        if history.is_empty() && !adapter.replays_on_open() {
            return Err(awui_core::pr_shared::Error::new(404, "session_not_found", "This watched session is no longer available"));
        }
        chat = Some(state.chats().attach_or_create(adapter.as_ref(), ws, native, history, None).0);
    }
    let chat = chat.ok_or_else(|| awui_core::pr_shared::Error::new(404, "session_not_found", "This watched session is no longer available"))?;
    if chat.status() == awui_harness::chats::Status::Running {
        let supports_steer = chat.snapshot()["capabilities"]["supportsSteer"].as_bool() == Some(true);
        let supports_follow_up = chat.snapshot()["capabilities"]["supportsFollowUp"].as_bool() == Some(true);
        let mode = if supports_steer { Some("steer") } else if supports_follow_up { Some("followUp") } else { None };
        let Some(mode) = mode else {
            return Err(awui_core::pr_shared::Error::new(409, "chat_busy", "The owner chat has no queue: retain the activity for a later poll"));
        };
        chat.send_mode(&report, mode).await.map_err(|(status, code)| awui_core::pr_shared::Error::new(status, code, "The owner chat refused the activity"))?;
    } else {
        chat.send_as(&report, Some("agent"));
    }
    Ok(())
}
/// `POST /api/chats/{id}/pr-draft { base }`: collect the branch's evidence before
/// a hidden writer. No writer runs on a harness without read-only opening.
async fn pr_draft(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let Some(chat) = state.chats().get(&id) else {
        return error_response(StatusCode::NOT_FOUND, "chat_not_found", "No such chat", None);
    };
    if chat.side_id().is_some() {
        return error_response(StatusCode::FORBIDDEN, "board_owned", "Draft a pull request from an ordinary chat", None);
    }
    let body = match object_body(req, 8 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(base) = body.get("base").and_then(Value::as_str).map(str::trim).filter(|base| {
        !base.is_empty() && base.encode_utf16().count() <= 120
            && base.bytes().all(|byte| !byte.is_ascii_whitespace() && !matches!(byte, b'~' | b'^' | b':' | b'?' | b'*' | b'[' | b'\\'))
    }) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "base: a valid branch name is required", None);
    };
    let Some(adapter) = state.adapter_for(&chat.harness_id) else {
        return error_response(StatusCode::NOT_FOUND, "unknown_harness", "Unknown harness", None);
    };
    if !adapter.capabilities().supports_read_only_open {
        return error_response(StatusCode::CONFLICT, "writer_unavailable", &format!("{} cannot write a pull request read-only", adapter.display_name()), None);
    }
    let conversation = chat.with_items(awui_core::pr_writer::conversation_notes);
    let context = awui_core::pr_writer::gather_pr_context(state.github(), &chat.workspace, base, conversation).await;
    if context.base.is_none() && context.uncommitted.is_none() && context.conversation.is_none() {
        return error_response(StatusCode::CONFLICT, "nothing_to_describe", &format!("No branch called {base} was found, and there is nothing else to describe"), None);
    }
    let prompt = awui_core::pr_writer::pr_writer_prompt(&context);
    match run_pr_writer(&state, &chat, adapter.as_ref(), &prompt).await {
        Ok((draft, model)) => Json(json!({
            "title": draft.title,
            "body": draft.body,
            "writer": { "harness": adapter.id(), "harnessName": harness_display_name(adapter.id()), "model": model },
            "base": context.base,
            "diffCut": context.diff_cut,
        })).into_response(),
        Err((code, message)) => error_response(StatusCode::BAD_GATEWAY, code, &message, None),
    }
}

/// The pull request writer: the chat's own harness and model, and its TITLE/BODY answer read back.
async fn run_pr_writer(
    state: &AppState,
    source: &Arc<Chat>,
    adapter: &dyn awui_harness::types::Adapter,
    prompt: &str,
) -> Result<(awui_core::pr_writer::PrDraft, Option<String>), (&'static str, String)> {
    let model = source.config_json().get("model").and_then(Value::as_str).map(str::to_string);
    let name = format!("Pull request description · {}", source.workspace.name);
    let (text, model) = run_writer(state, adapter, source.workspace.clone(), model.as_deref(), &name, prompt, std::time::Duration::from_secs(120))
        .await.map_err(|reason| ("writer_failed", reason))?;
    let draft = awui_core::pr_writer::parse_pr_draft(&text)
        .ok_or_else(|| ("writer_failed", format!("{} did not answer with a title and a description", adapter.display_name())))?;
    Ok((draft, model))
}

/// One unattended answer from a fresh, hidden, read-only chat, and the model that wrote it (`runWriter` in the
/// reference): removed from the registry on every terminal path. Err is one sentence.
async fn run_writer(
    state: &AppState,
    adapter: &dyn awui_harness::types::Adapter,
    workspace: awui_core::workspaces::WorkspaceInfo,
    model: Option<&str>,
    session_name: &str,
    prompt: &str,
    timeout: std::time::Duration,
) -> Result<(String, Option<String>), String> {
    let writer = state.chats().create_read_only(adapter, workspace);
    // The person may stop waiting (the web aborts its fetch, a native client drops the connection): axum then drops this
    // future at any await below, and the guard stops and removes the hidden writer, as the TS server's close handler does.
    let _guard = WriterGuard { state: state.clone(), writer: writer.clone(), harness: adapter.id().to_string() };
    writer.hide();
    writer.mark_purpose();
    if let Some(session) = writer.session_id() { hide_writer_session(state, adapter, &session).await; }
    let _ = writer.rename(session_name);
    if let Some(model) = model {
        let _ = writer.set_config(&json!({ "model": model }));
    }
    writer.send_as(prompt, Some("agent"));
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if !writer.pending_requests().is_empty() {
            writer.abort();
            return Err(format!("{} stopped to ask a question", adapter.display_name()));
        }
        if matches!(writer.status(), awui_harness::chats::Status::Idle | awui_harness::chats::Status::Error | awui_harness::chats::Status::Disposed) {
            let (text, error) = writer.with_items(|items| {
                let answer = items.iter().rev().find(|item| item.get("kind").and_then(Value::as_str) == Some("assistant"));
                let said = |field: &str| answer.and_then(|item| item.get(field).and_then(Value::as_str)).map(str::to_string);
                (answer.map(|_| said("text").unwrap_or_default()), said("error"))
            });
            if let Some(error) = error.as_deref() {
                return Err(format!("{} failed to write it: {}", adapter.display_name(), awui_core::pr_shared::prefix(error.lines().next().unwrap_or(""), 120)));
            }
            let text = text.ok_or_else(|| format!("{} failed to write it", adapter.display_name()))?;
            return Ok((text, writer.config_json().get("model").and_then(Value::as_str).map(str::to_string)));
        }
        if std::time::Instant::now() > deadline {
            writer.abort();
            return Err(format!("{} did not finish within {} s", adapter.display_name(), timeout.as_secs()));
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
}

/// Keep a hidden writer's own session out of the person's lists, now and after a restart.
async fn hide_writer_session(state: &AppState, adapter: &dyn awui_harness::types::Adapter, session: &str) {
    if let Some(native_id) = session.strip_prefix(&format!("{}:", adapter.id())).filter(|id| !id.is_empty()) {
        adapter.hide_session(native_id);
        let _ = state.routine_runs().lock().await.hide(session).await;
        state.invalidate_sessions();
    }
}

/// A hidden writer's last step on every path, the dropped request's included: stopped if it still runs, disposed, removed.
struct WriterGuard {
    state: AppState,
    writer: Arc<Chat>,
    harness: String,
}

impl Drop for WriterGuard {
    fn drop(&mut self) {
        if self.writer.status().is_busy() {
            self.writer.abort();
        }
        // A harness that learns its session id only after the first prompt had none to hide at the start.
        let session = self.writer.session_id();
        self.writer.dispose("Writer finished");
        self.state.chats().remove(&self.writer.chat_id);
        if let (Some(session), Some(adapter), Ok(handle)) = (session, self.state.adapter_for(&self.harness), tokio::runtime::Handle::try_current()) {
            let state = self.state.clone();
            handle.spawn(async move { hide_writer_session(&state, adapter.as_ref(), &session).await });
        }
    }
}

/// Who answers the tool-card reader's questions: an API, a named agent, or the chat's own harness and model.
struct CardAsker(std::sync::Weak<Inner>);

impl awui_harness::normalizer::service::ModelAsker for CardAsker {
    fn ask<'a>(&'a self, question: awui_harness::normalizer::service::ModelQuestion) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<awui_harness::normalizer::service::ModelAnswer, String>> + Send + 'a>> {
        Box::pin(async move {
            let Some(inner) = self.0.upgrade() else { return Err("The server is stopping".to_string()) };
            ask_card_model(&AppState { inner }, question).await.map(|(text, model)| awui_harness::normalizer::service::ModelAnswer { text, model })
        })
    }
}

async fn ask_card_model(state: &AppState, question: awui_harness::normalizer::service::ModelQuestion) -> Result<(String, String), String> {
    use awui_harness::normalizer::config::NormalizerBackend;
    let config = question.config;
    if config.backend == NormalizerBackend::OpenaiApi {
        let api = awui_core::book::capture::CaptureConfig { enabled: true, model: config.api_model, base_url: config.api_base_url, api_key: config.keys.api, max_per_hour: 0, ttl_days: 0 };
        return tokio::task::spawn_blocking(move || crate::capture::complete_chat(&api, question.system, &question.prompt, Some(awui_harness::normalizer::reader::extra_for(question.system)), Some(30_000), None))
            .await.map_err(|_| "The model could not be asked".to_string())?
            .map_err(|error| error.message.replace("capture model", "model"));
    }
    let named = config.backend == NormalizerBackend::Agent;
    // The settings' Test has no chat of its own, so it borrows the one last worked in.
    let chat = match question.chat_id.as_deref() {
        Some(id) => state.chats().get(id),
        None => state.chats().list().into_iter()
            .filter(|chat| !chat.is_hidden() && !chat.has_purpose() && chat.side_id().is_none() && chat.status() != awui_harness::chats::Status::Disposed)
            .max_by_key(|chat| chat.last_activity()),
    };
    let harness = if named { config.agent_harness } else {
        chat.as_ref().map(|chat| chat.harness_id.clone()).ok_or("Open a chat first: this source uses its model")?
    };
    let adapter = state.adapter_for(&harness).ok_or_else(|| format!("{harness} is not available here"))?;
    if named && !state.harness_now(&harness).await.is_some_and(|row| row.available) { return Err(format!("{harness} is not available here")); }
    if !adapter.capabilities().supports_read_only_open { return Err(format!("{} cannot write tool cards read-only", adapter.display_name())); }
    let workspace = chat.as_ref().map(|chat| chat.workspace.clone()).or_else(|| state.workspaces().opened().pop()).ok_or("Open a project first")?;
    let model = if named { Some(config.agent_model).filter(|model| !model.is_empty()) } else {
        chat.as_ref().and_then(|chat| chat.config_json().get("model").and_then(Value::as_str).map(str::to_string))
    };
    let prompt = format!("{}\n\n{}", question.system, question.prompt);
    let (text, wrote) = run_writer(state, adapter.as_ref(), workspace, model.as_deref(), "Tool card", &prompt, std::time::Duration::from_secs(90)).await?;
    Ok((text, wrote.unwrap_or_default()))
}

/// `POST /api/workspaces/{id}/worktrees { name, base? }`: a managed checkout under
/// `<project>/.awui/worktrees`, created with git and opened as a workspace.
async fn create_worktree(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "workspaces.manage") {
        return refusal;
    }
    let ws = match state.workspaces().get(&id).await {
        Ok(ws) => ws,
        Err(error) => return workspace_refusal(error),
    };
    let body = match object_body(req, 8 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(name) = body.get("name").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty() && n.chars().count() <= 64) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "name: 1-64 characters are required", None);
    };
    let base = body.get("base").and_then(Value::as_str).unwrap_or("HEAD");
    let setup = match boolean_field(&body, "setup") { Ok(value) => value, Err(response) => return response };
    // Consent and trust precede any create. The config can offer shared paths only.
    let read = awui_core::project_config::read(std::path::Path::new(&ws.path));
    let setup_command = if setup {
        let Some(read) = read.as_ref() else { return error_response(StatusCode::NOT_FOUND, "no_setup", "This project's awui.yml has no setup command", None); };
        if let Some(problem) = read.problem.as_ref() { return error_response(StatusCode::UNPROCESSABLE_ENTITY, "bad_config", problem, None); }
        let Some(command) = read.config.get("setup").and_then(Value::as_str) else { return error_response(StatusCode::NOT_FOUND, "no_setup", "This project's awui.yml has no setup command", None); };
        if !state.project_config_trust().is_trusted(&ws.path, &read.hash) { return error_response(StatusCode::CONFLICT, "untrusted", "Trust this awui.yml before running its setup command", None); }
        Some(command.to_string())
    } else { None };
    let shared = read.as_ref().filter(|read| read.problem.is_none()).map(|read| shared_from(&read.config)).unwrap_or_default();
    let created = match state.trees().create(&ws, name, base, &shared).await { Ok(created) => created, Err(error) => return worktree_refusal(error) };
    let opened = match state.workspaces().open(&created.info.path).await { Ok(opened) => opened, Err(error) => return workspace_refusal(error) };
    let setup_result = match setup_command { Some(command) => Some(run_worktree_setup(&command, &created.info.path).await), None => None };
    let mut answer = serde_json::to_value(created).unwrap_or(Value::Null);
    answer["workspace"] = serde_json::to_value(opened).unwrap_or(Value::Null);
    if let Some(setup) = setup_result { answer["setup"] = setup; }
    (StatusCode::CREATED, Json(answer)).into_response()
}

async fn worktrees(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let ws = match workspace_of(&state, &id).await { Ok(ws) => ws, Err(response) => return response };
    Json(json!({ "worktrees": state.trees().list(&ws).await })).into_response()
}

async fn github_status(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let workspace = match workspace_of(&state, &id).await {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    match state.github().status(&workspace).await {
        Ok(status) => Json(status).into_response(),
        Err(error) => github_refusal(error),
    }
}

async fn github_pr(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let workspace = match workspace_of(&state, &id).await {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    Json(json!({ "pr": state.github().current(&workspace).await })).into_response()
}

async fn github_checks(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let workspace = match workspace_of(&state, &id).await {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    match state.github().checks(&workspace).await {
        Ok(checks) => Json(json!({ "checks": checks })).into_response(),
        Err(error) => github_refusal(error),
    }
}

fn github_refusal(error: awui_core::github::Error) -> Response {
    error_response(StatusCode::from_u16(error.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), error.code, &error.message, None)
}

/// A valid optional PR number; a supplied malformed value is not silently ignored.
fn optional_positive_pr(body: &Value, field: &str) -> Result<Option<u32>, Response> {
    let Some(value) = body.get(field) else { return Ok(None); };
    match value.as_u64().filter(|number| (1..=99_999).contains(number)).map(|number| number as u32) {
        Some(number) => Ok(Some(number)),
        None => Err(error_response(StatusCode::BAD_REQUEST, "invalid_request", &format!("{field}: an integer from 1 to 99999 is required"), None)),
    }
}

/// A defaulted boolean still has to be boolean when supplied (Zod's default, not coercion).
fn boolean_field(body: &Value, field: &str) -> Result<bool, Response> {
    match body.get(field) {
        None => Ok(false),
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err(error_response(StatusCode::BAD_REQUEST, "invalid_request", &format!("{field}: expected a boolean"), None)),
    }
}

/// Optional means absent, not invalid. The route's `above` alternative decides the default.
fn optional_trimmed<'a>(body: &'a Value, field: &str, limit: usize) -> Result<Option<&'a str>, Response> {
    let Some(text) = body.get(field) else { return Ok(None); };
    let Some(text) = text.as_str().map(str::trim).filter(|text| !text.is_empty() && text.encode_utf16().count() <= limit) else {
        return Err(error_response(StatusCode::BAD_REQUEST, "invalid_request", &format!("{field}: 1-{limit} characters are required"), None));
    };
    Ok(Some(text))
}

fn stack_refusal(error: awui_core::stacks::Error) -> Response {
    error_response(StatusCode::from_u16(error.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), error.code, &error.message, None)
}

fn worktree_refusal(error: awui_core::worktrees::Error) -> Response {
    error_response(StatusCode::from_u16(error.status).unwrap_or(StatusCode::UNPROCESSABLE_ENTITY), error.code, &error.message, None)
}

fn shared_from(config: &Value) -> Vec<String> {
    config.get("shared").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
}

fn project_shared(ws: &WorkspaceInfo) -> Vec<String> {
    awui_core::project_config::read(std::path::Path::new(&ws.path)).filter(|read| read.problem.is_none()).map(|read| shared_from(&read.config)).unwrap_or_default()
}

/// The command is trusted before this runs, and runs only in the newly created tree.
async fn run_worktree_setup(command: &str, path: &str) -> Value {
    let started = std::time::Instant::now();
    match tokio::process::Command::from(awui_core::process::shell_line(command)).current_dir(path).output().await {
        Ok(done) => {
            let mut text = String::from_utf8_lossy(&done.stdout).to_string();
            text.push_str(&String::from_utf8_lossy(&done.stderr));
            json!({ "exitCode": done.status.code(), "output": text.chars().take(20_000).collect::<String>(), "truncated": text.chars().count() > 20_000, "timedOut": false, "durationMs": started.elapsed().as_millis() as i64 })
        }
        Err(error) => json!({ "exitCode": Value::Null, "output": error.to_string(), "truncated": false, "timedOut": false, "durationMs": started.elapsed().as_millis() as i64 }),
    }
}

/// JSON fields after `gitHubPrSchema`: trimmed bounded base and title, default empty description.
fn github_pr_body(body: &Value) -> Option<(String, String, String)> {
    let base = body.get("base").and_then(Value::as_str).map(str::trim).filter(|text| !text.is_empty() && text.encode_utf16().count() <= 120)?;
    let title = body.get("title").and_then(Value::as_str).map(str::trim).filter(|text| !text.is_empty() && text.encode_utf16().count() <= 200)?;
    let text = body.get("body").map_or(Some(""), Value::as_str).filter(|text| text.encode_utf16().count() <= 20_000)?;
    Some((base.to_string(), title.to_string(), text.to_string()))
}

async fn pr_stack(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let ws = match workspace_of(&state, &id).await { Ok(ws) => ws, Err(response) => return response };
    let mut stacks = Vec::new();
    for stack in state.stacks().list(&ws.id) {
        match state.stacks().view(&ws, &stack).await { Ok(stack) => stacks.push(stack), Err(error) => return stack_refusal(error) }
    }
    Json(json!({ "stacks": stacks })).into_response()
}

/// A chat's project as its git row reads it: the branch and the changed paths.
async fn chat_git(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let chat = match chat_or_404(&state, &id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    // A project that is not a repository is a reading, not a refusal: the reference answers
    // `status: null` with 200, and the composer draws "no changes" from it. Answering an
    // error here made the page log a failure on every open of a plain folder.
    // `git_status` already answers `{ status: { branch, files, … } }`, so a success is
    // returned as it is rather than wrapped again.
    // The reference's whole status: branch, head, upstream, ahead/behind, each file's two sides,
    // the four counts and the line totals. A client destructures `counts`, so an older, thinner
    // answer crashed the page rather than drawing nothing.
    match awui_core::git_status::status_of(std::path::Path::new(&chat.workspace.path))
        .await
        .map(|status| serde_json::json!({ "status": status }))
        .ok_or(())
    {
        Ok(mut reading) => {
            // The direnv state rides along in the same answer (the composer's direnv row),
            // so the page needs no second fetch for it.
            let direnv = awui_core::process::blocking(|| awui_core::direnv::state_of(std::path::Path::new(&chat.workspace.path)));
            if let Some(object) = reading.as_object_mut() {
                object.insert(
                    "direnv".to_string(),
                    if direnv.is_empty() { Value::Null } else { serde_json::to_value(&direnv).unwrap_or(Value::Null) },
                );
            }
            Json(reading).into_response()
        }
        // A folder that is not a repository is a reading, not a refusal: the reference
        // answers `status: null` with 200, and the composer draws "no changes" from it.
        Err(_) => {
            let direnv = awui_core::process::blocking(|| awui_core::direnv::state_of(std::path::Path::new(&chat.workspace.path)));
            Json(json!({ "status": null, "direnv": if direnv.is_empty() { Value::Null } else { serde_json::to_value(&direnv).unwrap_or(Value::Null) } })).into_response()
        }
    }
}

async fn chat_git_diff(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let chat = match chat_or_404(&state, &id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    let file = query_param(&req, "path").unwrap_or_default();
    if file.is_empty() || file.chars().count() > 4096 || awui_core::platform::leaves_project(&file) || file.split('/').any(|part| part.is_empty() || part == "." || part == "..") {
        return error_response(StatusCode::BAD_REQUEST, "bad_path", "path: a changed file is required", None);
    }
    let side = query_param(&req, "side").unwrap_or_else(|| "unstaged".to_string());
    if !matches!(side.as_str(), "staged" | "unstaged" | "untracked") {
        return error_response(StatusCode::BAD_REQUEST, "bad_path", "side: staged, unstaged or untracked", None);
    }
    let Some(status) = awui_core::git_status::status_of(std::path::Path::new(&chat.workspace.path)).await else {
        return error_response(StatusCode::NOT_FOUND, "not_changed", "That file has no changes now", None);
    };
    let Some(entry) = status.get("files").and_then(|files| files.as_array()).and_then(|files| files.iter().find(|entry| entry.get("path").and_then(|path| path.as_str()) == Some(file.as_str()))).cloned() else {
        return error_response(StatusCode::NOT_FOUND, "not_changed", "That file has no changes now", None);
    };
    let untracked = side == "untracked" && entry.get("unstaged").and_then(|kind| kind.as_str()) == Some("untracked");
    if side == "untracked" && !untracked {
        return error_response(StatusCode::NOT_FOUND, "not_changed", "That file has no changes now", None);
    }
    let root = std::path::PathBuf::from(status.get("root").and_then(|root| root.as_str()).unwrap_or(&chat.workspace.path));
    let mut paths = Vec::from_iter(entry.get("from").and_then(|from| from.as_str()).map(str::to_string));
    paths.push(file.clone());
    let args = if untracked {
        // This reads one listed untracked file against /dev/null, never a client-named arbitrary path.
        vec!["--no-optional-locks".to_string(), "diff".to_string(), "--no-index".to_string(), "--no-color".to_string(), "--no-ext-diff".to_string(), "--".to_string(), "/dev/null".to_string(), file.clone()]
    } else {
        let mut args = vec!["--no-optional-locks".to_string(), "diff".to_string(), "--no-color".to_string(), "--no-ext-diff".to_string(), "-M".to_string()];
        if side == "staged" { args.push("--cached".to_string()); }
        args.push("--".to_string());
        args.extend(paths);
        args
    };
    if untracked {
        match tokio::fs::metadata(root.join(&file)).await {
            Ok(meta) if meta.is_file() && meta.len() <= 512 * 1024 => true,
            Ok(meta) if meta.is_file() => return Json(json!({"diff":null,"note":"Too large to show"})).into_response(),
            _ => return Json(json!({"diff":null,"note":"Not a regular file"})).into_response(),
        };
    }
    let sliced_args: Vec<&str> = args.iter().map(String::as_str).collect();
    match state.github().git(&root, &sliced_args, awui_core::git::Options { ok_exit: &[1], timeout: std::time::Duration::from_secs(15), ..Default::default() }).await {
        Ok(text) => {
            if let Some(diff) = awui_core::unified_diff::parse_unified(&text) { Json(json!({"diff":diff})).into_response() }
            else { Json(json!({"diff":null,"note":if text.lines().any(|line| line.starts_with("Binary files ")) { "Binary file" } else { "No line changes (mode or rename only)" } })).into_response() }
        }
        Err(error) => error_response(StatusCode::UNPROCESSABLE_ENTITY, "git_failed", &error.message, None),
    }
}
/// `POST /api/chats/{id}/review-threads/send { target, mode, stale }`: every open thread of
/// this chat as one prompt. A chat that is busy takes it as a follow-up only while it is
/// running; otherwise the send waits for an idle one, as the reference does.
async fn send_review_threads(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let source = match chat_or_404(&state, &id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    let body = match object_body(req, 64 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let threads = state.review_threads().list(&id);
    let open: Vec<String> = threads
        .iter()
        .filter(|thread| thread.status == "open")
        .map(|thread| thread.id.clone())
        .collect();
    if open.is_empty() {
        return error_response(
            StatusCode::BAD_REQUEST,
            "nothing_to_send",
            "There are no open comments to send",
            None,
        );
    }
    let stale: Vec<String> = body
        .get("stale")
        .and_then(Value::as_array)
        .map(|stale| stale.iter().filter_map(|id| id.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    let prompt = crate::review_threads::batch_prompt(&threads, &stale);
    if prompt.chars().count() > MAX_MESSAGE_CHARS {
        return error_response(
            StatusCode::PAYLOAD_TOO_LARGE,
            "prompt_too_long",
            &format!("Those comments are {} characters; the limit is {MAX_MESSAGE_CHARS}", prompt.chars().count()),
            None,
        );
    }
    let target = match body.get("target") {
        Some(target) if target.get("kind").and_then(Value::as_str) == Some("chat") => {
            let Some(chat_id) = target.get("chatId").and_then(Value::as_str) else {
                return error_response(StatusCode::BAD_REQUEST, "invalid_request", "target.chatId: is required", None);
            };
            let Some(chat) = state.chats().get(chat_id) else {
                return error_response(StatusCode::NOT_FOUND, "chat_not_found", "No such chat", None);
            };
            // A busy chat takes the batch only as a follow-up, and only while it is running:
            // a stopping or compacting one is a wait, not a queue.
            let mode = body.get("mode").and_then(Value::as_str).unwrap_or("normal");
            match chat.status() {
                awui_harness::chats::Status::Idle | awui_harness::chats::Status::Error => {}
                awui_harness::chats::Status::Running if mode == "followUp" => {}
                _ => {
                    return error_response(StatusCode::CONFLICT, "chat_busy", "Wait until the agent is idle", None);
                }
            }
            chat
        }
        _ => {
            // No chat named: a fresh one in the same project, which is what the panel does
            // when nothing else is open.
            let harness = body
                .get("target")
                .and_then(|target| target.get("harnessId"))
                .and_then(Value::as_str)
                .unwrap_or(&source.harness_id)
                .to_string();
            if harness != source.harness_id {
                return error_response(
                    StatusCode::BAD_REQUEST,
                    "unsupported",
                    "This server runs one harness; send the batch to a chat of the same one",
                    None,
                );
            }
            let adapter: std::sync::Arc<dyn awui_harness::types::Adapter> =
                std::sync::Arc::new(FakeAdapter::new(Some(&harness), Some(&harness)));
            state.chats().create(adapter.as_ref(), source.workspace.clone())
        }
    };
    if let Some(session_id) = target.session_id() {
        state.session_marks().note_worked_async(&session_id).await;
    }
    target.send(&prompt);
    state.chats().announce(&target);
    state
        .review_threads()
        .mark_sent(&id, &open, now_millis());
    (
        StatusCode::ACCEPTED,
        Json(json!({
            "accepted": true,
            "targetChatId": target.chat_id,
            "sent": open.len(),
        })),
    )
        .into_response()
}

/// `GET /api/images/{id}`: one picture the transcript holds, by the hash of its bytes.
/// Served with a year's cache and `nosniff`: the id never names different bytes.
pub(crate) async fn image(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let Some(stored) = image_bytes_including_remote(&state,&id).await else {
        return error_response(
            StatusCode::NOT_FOUND,
            "no_image",
            "That image is no longer held; reload the chat",
            None,
        );
    };
    let mut response = stored.bytes.into_response();
    if let Ok(kind) = axum::http::HeaderValue::from_str(&stored.mime_type) {
        response.headers_mut().insert(header::CONTENT_TYPE, kind);
    }
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=31536000, immutable"),
    );
    response.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

async fn image_bytes_including_remote(state:&AppState,id:&str)->Option<awui_core::image_store::StoredImage>{
    if let Some(image)=awui_core::image_store::stored_image(id){return Some(image)}
    let service=state.computers()?.clone();
    let (computer,session)=service.remotes.snapshot_images(id).await?;
    let attachment=service.call::<_,awui_link::protocol::SessionAttachResponse>(&computer,awui_link::protocol::LinkMethod::SessionAttach,&awui_link::protocol::SessionAttachRequest{session_id:session,after_seq:None,stream:None}).await.ok()?;
    for item in &attachment.snapshot.items {crate::computers::remote_chats::remember_materialized_images(item); }
    if let Some(image)=awui_core::image_store::stored_image(id){return Some(image)}
    // A truncated snapshot may omit data; a bounded history read still stays under 8 MiB.
    let history=service.call::<_,awui_link::protocol::SessionHistoryResponse>(&computer,awui_link::protocol::LinkMethod::SessionHistory,&awui_link::protocol::SessionHistoryRequest{session_id:attachment.snapshot.session_id?,tail:false,head_chars:None,tail_chars:None}).await.ok()?;
    for item in &history.snapshot.items {crate::computers::remote_chats::remember_materialized_images(item);}
    awui_core::image_store::stored_image(id)
}

/// `DELETE /api/chats/{id}/handoff`: stop the writer before a target is created.
/// A finished writer, a copy, and a summary from code have nothing to cancel.
async fn cancel_handoff(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    if chat_or_404(&state, &id).is_err() {
        return error_response(StatusCode::NOT_FOUND, "chat_not_found", "No such chat", None);
    }
    let cancel = state
        .inner
        .handoff_writers
        .lock()
        .ok()
        .and_then(|writers| writers.get(&id).cloned());
    if let Some(cancel) = cancel {
        // The waiting request sees the flag, stops its writer, and answers 409 handoff_stopped.
        cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        return (StatusCode::ACCEPTED,Json(json!({ "stopping": true }))).into_response();
    }
    error_response(
        StatusCode::NOT_FOUND,
        "no_handoff_writer",
        "No handoff writer is waiting to be stopped for this chat",
        None,
    )
}

/// `POST /api/chats/{id}/handoff`: a copied native seed, or a bounded summary as the first prompt.
/// The target's capability chooses the default. Only a read-only hidden writer may write a summary.
async fn handoff_chat(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let source = match chat_or_404(&state, &id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    let body = match object_body(req, 32 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(_claim) = source.claim_handoff(false) else {
        return error_response(StatusCode::CONFLICT, "handoff_running", "This chat is being handed off", None);
    };
    perform_handoff(&state, &source, &body, None).await
}

/// How long a handoff's new chat may take to open before its model is chosen anyway, and refused if it still starts.
const OPEN_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

async fn perform_handoff(
    state: &AppState,
    source: &Arc<Chat>,
    body: &Value,
    fallback_offer: Option<&crate::fallbacks::Offer>,
) -> Response {
    let Some(harness) = body.get("harness").and_then(|h| h.as_str()) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "harness: is required", None);
    };
    if harness == source.harness_id
        && (fallback_offer.is_none() || body.get("model").and_then(Value::as_str).is_none()
            || body.get("model").and_then(Value::as_str) == source.config_json()["model"].as_str())
    {
        return error_response(
            StatusCode::BAD_REQUEST,
            "same_harness",
            "That chat is already in this harness",
            None,
        );
    }
    let Some(target) = state.adapter_for(harness) else {
        return error_response(StatusCode::BAD_REQUEST,"unknown_harness","That harness is not available here",None);
    };
    let how = body.get("how").and_then(Value::as_str).map_or_else(||if target.capabilities().supports_handoff{"copy"}else{"summary"},|how|how);
    if !matches!(how,"copy"|"summary") { return error_response(StatusCode::BAD_REQUEST,"invalid_request","how: must be copy or summary",None); }
    let whole = match body.get("whole") {
        None => false,
        Some(Value::Bool(value)) => *value,
        Some(_) => return error_response(StatusCode::BAD_REQUEST,"invalid_request","whole: must be a boolean",None),
    };
    // A copy into a harness that cannot store past turns goes as one record in the first message, like a summary.
    let as_record = how=="copy" && !target.capabilities().supports_handoff;
    if body.get("writer").is_some()&&how!="summary"{return error_response(StatusCode::BAD_REQUEST,"writer_needs_summary","A writer goes only with a summary",None);}
    if body.get("model").and_then(Value::as_str).is_some()&&!target.capabilities().supports_model_selection{return error_response(StatusCode::BAD_REQUEST,"model_unsupported",&format!("{} does not let a model be chosen",target.display_name()),None);}
    if source.side_id().is_some(){return error_response(StatusCode::CONFLICT,"side_chat_action","Not available in a side chat.",None);}
    if source.session_id().is_none(){return error_response(StatusCode::CONFLICT,"not_started","This chat has no session to hand off yet",None);}
    if let Ok(writers)=state.inner.handoff_writers.lock()&&writers.contains_key(&source.chat_id){return error_response(StatusCode::CONFLICT,"handoff_running","This chat is already being handed off",None);}
    let draft=body.get("prompt").and_then(Value::as_str).map(str::trim).filter(|text|!text.is_empty()).map(str::to_string);
    let source_name=target_display(&state,&source.harness_id);
    let project=source.workspace.name.clone();
    // A draft that cannot fit beside the briefing's frame is refused before the source is stopped: the stop cannot be undone.
    if (how=="summary"||as_record) && draft.is_some() {
        let todos=source.snapshot().get("todos").and_then(Value::as_array).cloned().unwrap_or_default();
        if awui_harness::handoff::brief_frame_chars(&source_name,&project,draft.as_deref(),&todos)>awui_harness::handoff::MAX_MESSAGE_CHARS {
            return error_response(StatusCode::PAYLOAD_TOO_LARGE,"message_too_long",&format!("The request leaves no room for the handoff's record ({} characters at most)",awui_harness::handoff::MAX_MESSAGE_CHARS),None);
        }
    }
    if source.status().is_busy(){source.abort_and_wait().await;}
    let snapshot=source.snapshot();
    // The whole conversation goes, with what the harness kept from before a compaction; a chosen turn counts from there.
    let earlier=source.earlier();
    let before=awui_harness::handoff::to_seed(&earlier,None,Vec::new(),None,None,false).count;
    let items=[earlier,source.items()].concat();
    let through=body.get("through").and_then(Value::as_u64).map(|at|at as usize+before);
    let running=matches!(source.status(),awui_harness::chats::Status::Running);
    let todos=snapshot.get("todos").and_then(Value::as_array).cloned().unwrap_or_default();
    // As it is: every turn (a record in the first message counts as whole too, since it is the only way it goes).
    let seed=if how=="copy"&&(whole||as_record){
        awui_harness::handoff::whole_seed(&items,Some(source.title()),todos,through,running,awui_harness::handoff::WHOLE_SEED_CHARS)
    }else{
        awui_harness::handoff::to_seed(&items,Some(source.title()),todos,through,None,running)
    };
    let turns=seed.count;
    if seed.is_empty()&&draft.is_none(){return error_response(StatusCode::BAD_REQUEST,"empty_handoff","There is nothing to hand off yet",None);}
    if body.get("writer").is_some_and(|writer|!writer.is_object()){return error_response(StatusCode::BAD_REQUEST,"invalid_request","writer: must be an object",None);}
    let writer_choice=body.get("writer").and_then(Value::as_object);
    let mut writer_used=None;
    let mut written=None;
    let mut fallback=None;
    let source_prefix=format!("{}:",source.harness_id);
    let source_native=source.session_id().map(|session| session.strip_prefix(&source_prefix).unwrap_or(&session).to_string());
    let lineage = fallback_offer.map(|offer| offer.lineage.clone()).or_else(|| {
        state.handoff_grants().for_chat(&source.chat_id, &source.harness_id, source_native.as_deref()).and_then(|grant| grant.fallback)
    });
    let choose = async |fresh: &Chat| {
        let model = body.get("model").and_then(Value::as_str);
        let thinking = fallback_offer.and_then(|offer| offer.entry.thinking.as_deref());
        if model.is_none() && thinking.is_none() { return Ok(()); }
        fresh.opened(OPEN_WAIT).await;
        if let Some(model) = model {
            let selected = fresh.set_config(&json!({ "model": model }));
            if fallback_offer.is_some() { selected?; }
        }
        if let Some(thinking) = thinking {
            fresh.set_config(&json!({ "thinkingLevel": thinking }))?;
        }
        Ok::<(), (u16, &'static str)>(())
    };

    if how=="summary"&&let Some(choice)=writer_choice{
        let cancel=Arc::new(std::sync::atomic::AtomicBool::new(false));
        if let Ok(mut writers)=state.inner.handoff_writers.lock(){if writers.contains_key(&source.chat_id){return error_response(StatusCode::CONFLICT,"handoff_running","This chat is already being handed off",None);}writers.insert(source.chat_id.clone(),cancel.clone());}

        let selected=choice.get("harness").and_then(Value::as_str).map(str::to_string).unwrap_or_else(||source.harness_id.clone());
        let adapter=state.adapter_for(&selected);
        let mut writer_harness=selected.clone();
        if adapter.is_none_or(|adapter|!adapter.capabilities().supports_read_only_open){
            writer_harness=if source.harness_id!=target.id(){source.harness_id.clone()}else{target.id().to_string()};
            if state.adapter_for(&writer_harness).is_none_or(|adapter|!adapter.capabilities().supports_read_only_open){writer_harness=state.adapters().iter().find(|adapter|adapter.capabilities().supports_read_only_open).map(|adapter|adapter.id().to_string()).unwrap_or(writer_harness);}
        }
        let writer_model=choice.get("model").and_then(Value::as_str).map(str::to_string);
        let outcome=run_handoff_writer(&state,&source,&source_name,&project,&seed,&writer_harness,writer_model.as_deref(),cancel.clone()).await;
        if cancel.load(std::sync::atomic::Ordering::SeqCst) {
            if let Ok(mut writers)=state.inner.handoff_writers.lock(){writers.remove(&source.chat_id);}
            return error_response(StatusCode::CONFLICT,"handoff_stopped","The handoff was stopped; no new chat was made",None);
        }
        if let Ok(mut writers)=state.inner.handoff_writers.lock(){writers.remove(&source.chat_id);}
        match outcome{
            WriterOutcome::Stopped=>return error_response(StatusCode::CONFLICT,"handoff_stopped","The handoff was stopped; no new chat was made",None),
            WriterOutcome::Written(text)=>{writer_used=Some((writer_harness,text.1));written=Some(text.0);}
            WriterOutcome::Failed(reason)=>fallback=Some(reason),
        }
    }
    let fresh: Arc<awui_harness::chats::Chat>;
    let done: &'static str;
    if how=="copy"&&!as_record {
        let native=match target.seed_session(std::path::Path::new(&source.workspace.path),&seed){Ok(native)=>native,Err(error)=>return error_response(StatusCode::BAD_GATEWAY,"handoff_failed",&format!("{} could not take this session: {error}",target.display_name()),None)};
        fresh=state.chats().create_seeded(target.as_ref(),source.workspace.clone(),&native,false);
        if let Err((status, code)) = choose(&fresh).await {
            fresh.dispose("The fallback settings were rejected");
            return error_response(StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY), code, "The fallback settings were rejected", None);
        }
        if target.capabilities().supports_rename&&let Some(title)=&seed.title{let _=fresh.rename(title);}
        let model_name=model_name_of(&fresh);
        record_handoff_grant(state, target.id(), &fresh, source, &source_name, source_native.as_deref(), lineage.clone());
        fresh.note(&handoff_notice(&source_name,turns,"copied",model_name.as_deref(),None,None),None);
        // The draft is the target's first real turn: sent, not just recorded.
        if let Some(draft)=&draft { fresh.send_as(draft, fallback_offer.map(|_| "agent")); }
        done="copied";
    } else {
        let prompt: String;
        let images: Vec<Value>;
        let writer_name: Option<String>;
        if as_record {
            let (text, attachments)=awui_harness::handoff::record_prompt(&seed,&source_name,&project,draft.as_deref());
            prompt=text;images=attachments;done="copied";writer_name=None;
        } else if let Some(text)=written {
            let name=writer_used.as_ref().map(|(harness,_)|target_display(&state,harness)).unwrap_or_else(||target_display(&state,""));
            let model=writer_used.as_ref().and_then(|(_,model)|model.clone());
            prompt=awui_harness::handoff::written_brief(&seed,&text,&source_name,&name,model.as_deref(),&project,draft.as_deref());
            images=Vec::new();done="written";writer_name=Some(name);
        } else {
            let (text, attachments)=awui_harness::handoff::code_brief(&seed,&source_name,&project,draft.as_deref());
            prompt=text;images=attachments;done="summary";writer_name=None;
        }
        if prompt.chars().count()>awui_harness::handoff::MAX_MESSAGE_CHARS{return error_response(StatusCode::PAYLOAD_TOO_LARGE,"message_too_long",&format!("The request leaves no room for the handoff's record ({} characters at most)",awui_harness::handoff::MAX_MESSAGE_CHARS),None);}
        fresh=state.chats().create(target.as_ref(),source.workspace.clone());
        if let Err((status, code)) = choose(&fresh).await {
            fresh.dispose("The fallback settings were rejected");
            return error_response(StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY), code, "The fallback settings were rejected", None);
        }
        if target.capabilities().supports_rename&&let Some(title)=&seed.title{let _=fresh.rename(title);}
        let model_name=model_name_of(&fresh);
        let notice_writer=if done=="written"{writer_name.as_deref().filter(|name|!name.is_empty())}else{None};
        fresh.note(&handoff_notice(&source_name,turns,done,model_name.as_deref(),notice_writer,fallback.as_deref()),None);
        record_handoff_grant(state, target.id(), &fresh, source, &source_name, source_native.as_deref(), lineage.clone());
        fresh.send_with_images(&prompt,images);
        record_handoff_grant(state, target.id(), &fresh, source, &source_name, source_native.as_deref(), lineage.clone());
    }
    let continuation = format!("Continued in {}", target.display_name());
    if let Some(offer) = fallback_offer {
        source.fallback_notice(&offer.id(), &continuation, None, Some(&fresh.chat_id));
    } else {
        source.note(&continuation, Some(&fresh.chat_id));
    }
    let writer_payload=writer_used.map(|(harness,model)|json!({"harness":harness,"model":model}));
    state.chats().announce(&fresh);state.chats().announce(&source);
    if fallback_offer.is_some() {
        return Json(json!({ "chatId": fresh.chat_id })).into_response();
    }
    (StatusCode::CREATED,Json(json!({"chatId":fresh.chat_id,"snapshot":fresh.snapshot_json(),"how":done,"turns":turns,"writer":writer_payload,"fallback":fallback}))).into_response()
}

impl AppState {
    pub(crate) fn store_fallback_offer(&self, chat: &Chat, offer: crate::fallbacks::Offer) {
        let id = offer.id();
        let details = json!({ "target": offer.target, "resetsAt": crate::fallbacks::reset_time(&offer.stop) });
        if let Ok(mut offers) = self.inner.fallback_offers.lock() {
            offers.insert(chat.chat_id.clone(), offer);
        }
        chat.fallback_notice(&id, "Usage limit reached", Some(details), None);
    }
}

pub(crate) async fn move_after_limit(
    state: &AppState, chat: &Arc<Chat>, offer: &crate::fallbacks::Offer,
) -> Response {
    let available = state.catalog_adapters().iter().any(|adapter| adapter.id() == offer.entry.harness);
    if !available {
        return error_response(StatusCode::UNPROCESSABLE_ENTITY, "harness_unavailable", "That harness is unavailable", None);
    }
    let mut body = serde_json::Map::from_iter([
        ("harness".into(), json!(offer.entry.harness)),
        ("prompt".into(), json!(crate::fallbacks::PROMPT)),
        ("how".into(), json!(offer.how.as_str())),
        ("whole".into(), json!(true)),
    ]);
    if let Some(model) = &offer.entry.model { body.insert("model".into(), json!(model)); }
    let response = perform_handoff(state, chat, &Value::Object(body), Some(offer)).await;
    if response.status().is_success() {
        let _ = chat.schedule_continue(None);
    }
    response
}

async fn answer_fallback(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") { return refusal; }
    let chat = match chat_or_404(&state, &id) { Ok(chat) => chat, Err(response) => return response };
    let body = match object_body(req, 4096).await { Ok(body) => body, Err(response) => return response };
    let Some(offer_id) = body.get("id").and_then(Value::as_str).filter(|id| !id.is_empty() && id.len() <= 512) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "id is required", None);
    };
    let Some(action) = body.get("action").and_then(Value::as_str).filter(|action| matches!(*action, "handoff" | "wait") && body.as_object().is_some_and(|body| body.len() == 2)) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "action must be handoff or wait", None);
    };
    let expired = || error_response(StatusCode::CONFLICT, "fallback_expired", "This fallback is no longer available", None);
    let Some(_claim) = chat.claim_handoff(true) else { return expired() };
    let Some(offer) = state.inner.fallback_offers.lock().ok().and_then(|offers| offers.get(&id).cloned()) else { return expired() };
    if offer.id() != offer_id || !crate::fallbacks::current(&chat, &offer.stop) { return expired(); }
    let response = if action == "wait" {
        let Some(at) = crate::fallbacks::wait(&chat, &offer.stop) else {
            return error_response(StatusCode::CONFLICT, "reset_unknown", "The reset time is unknown or has passed", None);
        };
        chat.fallback_notice(offer_id, "Waiting until the usage limit resets.", None, None);
        Json(json!({ "continueAt": at })).into_response()
    } else {
        let moved = move_after_limit(&state, &chat, &offer).await;
        if !moved.status().is_success() { return moved; }
        moved
    };
    if let Ok(mut offers) = state.inner.fallback_offers.lock() { offers.remove(&id); }
    response
}

/// Record where a handed-off chat came from, for its agent's handoff_read.
fn record_handoff_grant(state: &AppState, target_id: &str, moved: &Chat, source: &Chat, source_name: &str, source_native: Option<&str>, fallback: Option<crate::fallbacks::Lineage>) {
    let Some(source_native) = source_native else { return };
    let prefix = format!("{target_id}:");
    let key = moved.session_id().and_then(|session| session.strip_prefix(&prefix).map(|native| format!("{target_id}:{native}"))).unwrap_or_else(|| format!("chat:{}", moved.chat_id));
    state.handoff_grants().add(crate::handoff_grants::HandoffGrant {
        key,
        source_harness: source.harness_id.clone(),
        source_native_id: source_native.to_string(),
        cwd: source.workspace.path.clone(),
        from: source_name.to_string(),
        at: crate::security::now_ms(), source_computer: None, continuation_id: None, fallback,
    });
}

/// A harness's name as a person reads it: the stand-ins carry the reference's own names.
fn harness_display_name(id: &str) -> String {
    match id {
        "fake" => "Fake".to_string(),
        "fake-b" => "Fake B".to_string(),
        other => other.to_string(),
    }
}

/// The reference's own words for what a handoff did, so both chats and every client say it
/// the same way for a copy, a code summary, a writer, and a writer fallback.
fn handoff_notice(
    source: &str,
    turns: usize,
    how: &str,
    model: Option<&str>,
    writer: Option<&str>,
    fallback: Option<&str>,
) -> String {
    let count = format!("{turns} turn{}", if turns == 1 { "" } else { "s" });
    let what = match how {
        "copied" => format!("copied {count}"),
        "written" => format!("summary of {count} written by {}", writer.unwrap_or("a model")),
        _ => format!("summary of {count}"),
    };
    let mut line = format!("Continued from {source} · {what}");
    if let Some(model) = model {
        line.push_str(&format!(" · {model}"));
    }
    if let Some(fallback) = fallback {
        line.push_str(&format!(" · no written summary ({fallback})"));
    }
    line
}

/// The target model's name as a menu says it, else its key.
fn model_name_of(chat: &awui_harness::chats::Chat) -> Option<String> {
    let snapshot = chat.snapshot();
    let key = snapshot.get("config")?.get("model")?.as_str()?;
    snapshot
        .get("config")?
        .get("models")?
        .as_array()?
        .iter()
        .find(|model| model.get("key").and_then(Value::as_str) == Some(key))
        .and_then(|model| model.get("name").and_then(Value::as_str).map(str::to_string))
        .or_else(|| Some(key.to_string()))
}

/// A display name comes from the live adapter, never from a transcript's harness field.
fn target_display(state:&AppState,id:&str)->String{state.adapter_for(id).map_or_else(||harness_display_name(id),|adapter|adapter.display_name().to_string())}

enum WriterOutcome {
    Written((String,Option<String>)),
    Failed(String),
    Stopped,
}

/// Have a harness write a summary of the source chat. The writer is a hidden chat, removed
/// when it answers; a Stop sets its flag and comes back `Stopped`.
async fn run_handoff_writer(
    state: &AppState,
    source: &Arc<awui_harness::chats::Chat>,
    source_name: &str,
    project: &str,
    seed: &awui_harness::handoff::Seed,
    writer_harness: &str,
    writer_model: Option<&str>,
    cancel: Arc<std::sync::atomic::AtomicBool>,
) -> WriterOutcome {
    let Some(adapter) = state.adapter_for(writer_harness) else {
        return WriterOutcome::Failed(format!("{writer_harness} is not available here"));
    };
    if !adapter.capabilities().supports_read_only_open { return WriterOutcome::Failed(format!("{} cannot write a summary read-only",adapter.display_name())); }
    let writer = state.chats().create_read_only(adapter.as_ref(), source.workspace.clone());
    writer.hide();
    writer.mark_purpose();
    if let Some(native)=writer.session_id().and_then(|id|id.strip_prefix(&format!("{}:",writer_harness)).map(str::to_string)){adapter.hide_session(&native);state.invalidate_sessions();}
    if let Some(model) = writer_model && adapter.capabilities().supports_model_selection { let _=writer.set_config(&json!({"model":model})); }
    let writer_seed=awui_harness::handoff::to_seed(&source.whole_items(),seed.title.clone(),seed.todos.clone(),None,Some(awui_harness::handoff::WRITER_RECENT_TURNS),false);
    let prompt = awui_harness::handoff::writer_prompt(&writer_seed,source_name,project);
    writer.send(&prompt);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    loop {
        if cancel.load(std::sync::atomic::Ordering::SeqCst) {
            writer.abort();writer.dispose("Handoff stopped");state.chats().remove(&writer.chat_id);
            return WriterOutcome::Stopped;
        }
        if !writer.pending_requests().is_empty(){
            writer.abort();writer.dispose("The writer asked a question");state.chats().remove(&writer.chat_id);
            return WriterOutcome::Failed(format!("{} stopped to ask a question",adapter.display_name()));
        }
        if matches!(writer.status(),awui_harness::chats::Status::Idle|awui_harness::chats::Status::Error|awui_harness::chats::Status::Disposed) {
            let (text, error) = writer.with_items(|items| {
                let answer = items.iter().rev().find(|item| item.get("kind").and_then(Value::as_str) == Some("assistant"));
                let text = answer.and_then(|item| item.get("text").and_then(Value::as_str)).unwrap_or("").to_string();
                let error = answer.and_then(|item| item.get("error").and_then(Value::as_str)).unwrap_or("").to_string();
                (text, error)
            });
            if let Some(native)=writer.session_id().and_then(|id|id.strip_prefix(&format!("{}:",writer_harness)).map(str::to_string)){adapter.hide_session(&native);state.invalidate_sessions();}
            writer.dispose("Handoff summary written");state.chats().remove(&writer.chat_id);
            return if !error.is_empty() {
                WriterOutcome::Failed(format!("{} failed to write it: {}",adapter.display_name(),error.lines().next().unwrap_or("").chars().take(120).collect::<String>()))
            } else if let Some(problem)=awui_harness::handoff::briefing_problem(&text) {
                WriterOutcome::Failed(problem.to_string())
            } else {
                let model=writer.config_json().get("model").and_then(Value::as_str).map(str::to_string);
                WriterOutcome::Written((awui_harness::handoff::cut_briefing(text.trim()),model))
            };
        }
        if std::time::Instant::now() > deadline {
            writer.abort();writer.dispose("Handoff summary timed out");state.chats().remove(&writer.chat_id);
            return WriterOutcome::Failed(format!("{} did not finish within 120 s",adapter.display_name()));
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
}

/// The refusal shape a paste route sends, from the store that decided it.
fn paste_refusal(error: crate::paste_store::PasteProblem) -> Response {
    error_response(
        StatusCode::from_u16(error.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        error.code,
        &error.message,
        None,
    )
}

/// `POST /api/chats/{id}/pastes { text }`: park a large paste as a file the agent can read.
async fn create_paste(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let chat = match chat_or_404(&state, &id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    let body = match object_body(req, 1100 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(text) = body.get("text").and_then(|text| text.as_str()) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "text: is required", None);
    };
    match crate::paste_store::store_paste(&chat.chat_id, text) {
        Ok(attachment) => (StatusCode::CREATED, Json(attachment)).into_response(),
        Err(error) => paste_refusal(error),
    }
}

/// `DELETE /api/chats/{id}/pastes/{pasteId}`: drop an unsent attachment.
async fn delete_paste(
    State(state): State<AppState>,
    axum::extract::Path((id, paste_id)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let chat = match chat_or_404(&state, &id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    match crate::paste_store::delete_paste(&chat.chat_id, &paste_id) {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(error) => paste_refusal(error),
    }
}

/// The refusal shape a review route sends, from the store that decided it.
fn review_refusal(error: crate::review_threads::ReviewProblem) -> Response {
    error_response(
        StatusCode::from_u16(error.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        error.code,
        &error.message,
        None,
    )
}

/// The anchor and text a create request carries, checked the way the store checks a row.
fn review_create_body(body: &Value) -> Result<(crate::review_threads::ReviewAnchor, String), Response> {
    let Some(anchor) = body.get("anchor") else {
        return Err(error_response(StatusCode::BAD_REQUEST, "invalid_request", "anchor: is required", None));
    };
    let Some(path) = anchor.get("path").and_then(|path| path.as_str()) else {
        return Err(error_response(StatusCode::BAD_REQUEST, "invalid_request", "anchor.path: is required", None));
    };
    let side = anchor.get("side").and_then(|side| side.as_str()).unwrap_or("");
    if !matches!(side, "add" | "del" | "ctx") {
        return Err(error_response(StatusCode::BAD_REQUEST, "invalid_request", "anchor.side: must be add, del or ctx", None));
    }
    if awui_core::platform::leaves_project(path) {
        return Err(error_response(StatusCode::BAD_REQUEST, "invalid_request", "anchor.path: must be inside the project", None));
    }
    let hash = anchor.get("hash").and_then(|hash| hash.as_str()).unwrap_or("");
    if hash.len() != 8 || !hash.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()) {
        return Err(error_response(StatusCode::BAD_REQUEST, "invalid_request", "anchor.hash: must be eight lowercase hex digits", None));
    }
    let line = anchor.get("line").and_then(Value::as_u64).map(|line| line as u32);
    let text = body.get("text").and_then(|text| text.as_str()).unwrap_or("");
    if text.trim().is_empty() {
        return Err(error_response(StatusCode::BAD_REQUEST, "invalid_request", "text: is required", None));
    }
    Ok((
        crate::review_threads::ReviewAnchor {
            path: path.to_string(),
            side: side.to_string(),
            line,
            hash: hash.to_string(),
            text: anchor.get("text").and_then(|text| text.as_str()).unwrap_or("").to_string(),
        },
        text.to_string(),
    ))
}

/// `GET /api/chats/{id}/review-threads`: a chat's comments, newest first.
async fn list_review_threads(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let rows: Vec<Value> = state
        .review_threads()
        .list(&id)
        .iter()
        .map(crate::review_threads::ReviewThread::to_json)
        .collect();
    Json(json!({ "threads": rows })).into_response()
}

/// `POST /api/chats/{id}/review-threads { anchor, text }`: pin a new comment.
async fn create_review_thread(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let body = match object_body(req, 16 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let (anchor, text) = match review_create_body(&body) {
        Ok(parts) => parts,
        Err(response) => return response,
    };
    match state.review_threads().create(&id, anchor, text) {
        Ok(thread) => (
            StatusCode::CREATED,
            Json(thread.to_json()),
        )
            .into_response(),
        Err(error) => review_refusal(error),
    }
}

/// `DELETE /api/chats/{id}/review-threads/{threadId}`: remove a thread and its notes.
async fn delete_review_thread(
    State(state): State<AppState>,
    axum::extract::Path((id, thread_id)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    if state.review_threads().remove(&id, &thread_id) {
        Json(json!({ "ok": true })).into_response()
    } else {
        error_response(StatusCode::NOT_FOUND, "no_thread", "No such comment thread", None)
    }
}

/// `POST /api/chats/{id}/review-threads/{threadId}/notes { text }`: add a comment to a thread.
async fn add_review_note(
    State(state): State<AppState>,
    axum::extract::Path((id, thread_id)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let body = match object_body(req, 16 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let text = body.get("text").and_then(Value::as_str).unwrap_or("");
    if text.trim().is_empty() {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "text: is required", None);
    }
    match state.review_threads().add_note(&id, &thread_id, text.to_string()) {
        Ok(thread) => Json(thread.to_json()).into_response(),
        Err(error) => review_refusal(error),
    }
}

/// `POST /api/chats/{id}/review-threads/{threadId}/status { status }`: resolve or reopen.
async fn set_review_status(
    State(state): State<AppState>,
    axum::extract::Path((id, thread_id)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let body = match object_body(req, 8 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let status = body.get("status").and_then(Value::as_str).unwrap_or("");
    if !matches!(status, "open" | "resolved") {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "status: must be open or resolved", None);
    }
    match state.review_threads().set_status(&id, &thread_id, status) {
        Ok(thread) => Json(thread.to_json()).into_response(),
        Err(error) => review_refusal(error),
    }
}

/// `POST /api/chats/{id}/review-threads/reanchor { moves }`: follow pins to new lines.
async fn reanchor_review_threads(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let body = match object_body(req, 64 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let moves: Vec<(String, u32)> = body
        .get("moves")
        .and_then(Value::as_array)
        .map(|moves| {
            moves
                .iter()
                .filter_map(|entry| {
                    Some((
                        entry.get("id")?.as_str()?.to_string(),
                        u32::try_from(entry.get("line")?.as_u64()?).ok()?,
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    Json(json!({ "moved": state.review_threads().move_pins(&id, &moves) })).into_response()
}

/// `GET /api/chats/{id}/attribution`: which of this chat's edited lines are still in the
/// files, as hashes the review panel compares against what the agent wrote.
async fn chat_attribution(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    match crate::attribution::snapshot(&state, &id).await {
        Some(body) => Json(body).into_response(),
        None => error_response(StatusCode::NOT_FOUND, "chat_not_found", "No such chat", None),
    }
}

async fn chat_link(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let key = req.uri().path().rsplit('/').next().unwrap_or("").to_string();
    // The reference's own shape: letters, digits, and the separators a namespaced session
    // id uses. Anything else is a malformed link, not a missing chat.
    let valid = !key.is_empty()
        && key.len() <= 160
        && key
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | ':' | '+' | '-'));
    if !valid {
        return error_response(StatusCode::BAD_REQUEST, "bad_link", "Not a chat link key", None);
    }
    let sessions: Vec<_> = state.chats().list();
    // A live chat answers to its own id.
    if let Some(chat) = sessions.iter().find(|chat| chat.chat_id == key) {
        return Json(json!({ "chatId": chat.chat_id })).into_response();
    }
    // A namespaced session id names its harness and its native session, which a live chat
    // of that harness may still hold.
    if let Some((harness, native)) = key.split_once(':')
        && !harness.is_empty()
        && !native.is_empty()
        && let Some(chat) = sessions.iter().find(|chat| {
            chat.harness_id == harness
                && chat
                    .session_id()
                    .and_then(|id| id.split_once(':').map(|(_, native)| native.to_string()))
                    .is_some_and(|held| held == native)
        })
    {
        return Json(json!({ "chatId": chat.chat_id })).into_response();
    }
    // Otherwise the key may be a session the list draws: the tab then reopens by session.
    for chat in &sessions {
        let session_id = chat
            .session_id()
            .unwrap_or_else(|| format!("{}:live-{}", chat.harness_id, chat.chat_id));
        if session_id == key {
            return Json(json!({
                "session": {
                    "id": session_id,
                    "harnessId": chat.harness_id,
                    "workspaceId": chat.workspace.id,
                    "title": if chat.title().is_empty() { "New chat".to_string() } else { chat.title() },
                    "liveChatId": chat.chat_id,
                }
            }))
            .into_response();
        }
    }
    error_response(
        StatusCode::NOT_FOUND,
        "unknown_chat",
        "No chat or session answers to that link",
        None,
    )
}

fn harness_by_id(state: &AppState, id: &str) -> Option<HarnessStatus> {
    state.harnesses().into_iter().find(|harness| harness.id == id)
}

async fn harness_status(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    state.harnesses_settled().await;
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    match harness_by_id(&state, &id) {
        Some(harness) => Json(harness).into_response(),
        None => error_response(
            StatusCode::NOT_FOUND,
            "unknown_harness",
            "No such harness",
            None,
        ),
    }
}

async fn harness_models(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    if harness_by_id(&state, &id).is_none() {
        return error_response(
            StatusCode::NOT_FOUND,
            "unknown_harness",
            "No such harness",
            None,
        );
    }
    let Some(workspace_id) = query_param(&req, "workspaceId") else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "workspaceId: a project is required",
            None,
        );
    };
    let workspace = match workspace_of(&state, &workspace_id).await {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    let folder = std::path::Path::new(&workspace.path);
    let refresh = query_param(&req, "refresh").as_deref() == Some("1");
    if let Some(adapter) = state.adapter_for(&id)
        && let Some(mut catalog) = state.inner.model_catalog.get(adapter, folder, refresh).await
    {
        if let Some(fields) = catalog.as_object_mut() {
            fields.insert("defaultPermissionMode".to_string(), Value::Null);
        }
        // The other harnesses' answers for this project, behind this one, so switching harness is instant too.
        state.inner.model_catalog.warm(state.catalog_adapters(), folder);
        return Json(catalog).into_response();
    }
    // The start screen needs the same catalog a fresh chat reads: models, levels, the harness's own
    // default, and the modes a fresh chat may start in. Omitting the last two hides the model name
    // and the permission chip before any child exists, and Create then cannot apply the pick.
    match state.adapter_for(&id) {
        Some(adapter) if adapter.id().starts_with("fake") => Json(json!({
            "models": awui_harness::fake::fake_models(),
            "thinkingLevels": awui_harness::fake::fake_thinking_levels(),
            // The reference fake names its first model and lowest level. The client shows this
            // default only when that model appears in the list above, so keep both in step.
            "defaultModel": { "model": "fake/echo", "thinkingLevel": "low" },
            "permissionModes": [
                { "id": "default", "label": "Ask first", "description": "Asks before edits and commands", "isDefault": true },
                { "id": "acceptEdits", "label": "Accept edits", "description": "Edits files without asking; asks before commands" },
                { "id": "bypass", "label": "Bypass", "description": "Runs everything without asking", "caution": true }
            ],
            "defaultPermissionMode": "default",
        }))
        .into_response(),
        None | Some(_) => Json(json!({ "models": [], "thinkingLevels": [] })).into_response(),
    }
}


async fn harness_check(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    state.harnesses_settled().await;
    // A forced ask spawns the harness's own CLI, so only a settings manager may make it (the reference route takes
    // settings.manage too).
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "settings.manage") {
        return refusal;
    }
    match state.recheck_harness(&id, true).await {
        Some(fresh) => Json(fresh).into_response(),
        None => error_response(StatusCode::NOT_FOUND, "unknown_harness", "No such harness", None),
    }
}

async fn awui_settings(State(state):State<AppState>, req:Request) -> Response {
    if let Some(refusal) = require_grant(&state,trusted_of(&req).as_ref(),"settings.manage") { return refusal }
    let Some(adapter) = state.adapter_for("awui") else { return error_response(StatusCode::NOT_FOUND,"no_awui_harness","The awui harness is not enabled",None) };
    let Some(agent) = adapter.awui_agent_dir() else { return error_response(StatusCode::NOT_FOUND,"no_awui_harness","The awui harness is not enabled",None) };
    let home = state.config().home.clone();
    if req.method() == axum::http::Method::GET { return Json(crate::awui_settings::read_config(&agent,&home).await).into_response() }
    let patch = match read_json_body(req,256 * 1024).await { Ok(body) => body, Err(response) => return response };
    match crate::awui_settings::write_config(&agent,&home,patch).await {
        Ok(snapshot) => Json(snapshot).into_response(),
        Err(error) => error_response(StatusCode::from_u16(error.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),error.code,&error.message,None),
    }
}

async fn chat_branches(State(state):State<AppState>, axum::extract::Path(id):axum::extract::Path<String>, req:Request) -> Response {
    if let Some(refusal) = require_grant(&state,trusted_of(&req).as_ref(),"chat.read") { return refusal }
    let Ok(chat) = chat_or_404(&state,&id) else { return error_response(StatusCode::NOT_FOUND,"chat_not_found","No such chat",None) };
    let Some(adapter) = state.adapter_for(&chat.harness_id) else { return error_response(StatusCode::NOT_FOUND,"unknown_harness","Unknown harness",None) };
    if !adapter.capabilities().supports_branches { return error_response(StatusCode::BAD_REQUEST,"unsupported",&format!("{} sessions keep no branches",adapter.status().display_name),None) }
    // No session yet, or one whose file cannot be read, has no branches: that is an answer, not a refusal.
    let branches = native_session(&chat).and_then(|native_id| adapter.branches(std::path::Path::new(&chat.workspace.path),&native_id)).unwrap_or_default();
    Json(json!({"branches": branches})).into_response()
}

async fn fork_branch(State(state):State<AppState>, axum::extract::Path(id):axum::extract::Path<String>, req:Request) -> Response {
    if let Some(refusal) = require_grant(&state,trusted_of(&req).as_ref(),"chat.write") { return refusal }
    let Ok(chat) = chat_or_404(&state,&id) else { return error_response(StatusCode::NOT_FOUND,"chat_not_found","No such chat",None) };
    let body = match object_body(req,8 * 1024).await { Ok(body) => body,Err(response) => return response };
    let Some(leaf) = body.get("leafId").and_then(Value::as_str).filter(|leaf| (1..=128).contains(&leaf.len()) && leaf.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte,b'-'|b'_'|b'.'))) else { return error_response(StatusCode::BAD_REQUEST,"invalid_request","leafId must identify a branch",None) };
    let Some(adapter) = state.adapter_for(&chat.harness_id) else { return error_response(StatusCode::NOT_FOUND,"unknown_harness","Unknown harness",None) };
    let Some(native_id) = native_session(&chat) else { return error_response(StatusCode::NOT_FOUND,"session_not_found","This chat has no native session yet",None) };
    // Forking a branch copies the session file and reads it back: blocking-worker work.
    let reader = adapter.clone();
    let cwd = std::path::PathBuf::from(&chat.workspace.path);
    let source = native_id.clone();
    let leaf_owned = leaf.to_string();
    let forked = tokio::task::spawn_blocking(move || -> Result<(String, Vec<Value>), String> {
        let forked_id = reader.fork_branch(&cwd, &source, &leaf_owned)?;
        let history = reader.history(&cwd, &forked_id);
        Ok((forked_id, history))
    }).await;
    match forked {
        Ok(Ok((native_id, history))) => {
            state.chats().carry_mode(&chat, &native_id);
            let forked = state.chats().create_with(adapter.as_ref(),chat.workspace.clone(),Some(&native_id),history);
            (StatusCode::CREATED,Json(forked.snapshot_json())).into_response()
        }
        Ok(Err(message)) => error_response(StatusCode::NOT_FOUND,"session_not_found",&message,None),
        Err(_) => error_response(StatusCode::INTERNAL_SERVER_ERROR,"fork_failed","The fork did not finish",None),
    }
}

fn native_session(chat: &Arc<Chat>) -> Option<String> { chat.session_id().and_then(|session| session.strip_prefix(&format!("{}:",chat.harness_id)).map(str::to_string)).filter(|id| !id.is_empty()) }

async fn mcp_inventory(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    // Inventory reads only a bounded, confined user-level file per harness. Secret arguments,
    // environment values and headers never enter the answer.
    let harnesses = state.harnesses().iter().map(|row| awui_cli::mcp_inventory::McpHarnessInput {
        id: row.id.clone(), display_name: row.display_name.clone(), installed: row.available,
    }).collect();
    let report = awui_cli::mcp_inventory::gather(awui_cli::mcp_inventory::McpInventoryInput {
        home: state.inner.options.config.home.clone(), state_dir: Some(state.inner.options.config.state_dir.clone()), harnesses,
    });
    Json(report).into_response()
}

async fn devices(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    error_response(
        StatusCode::NOT_FOUND,
        "no_device_hosts",
        "No device hosts are configured",
        None,
    )
}




/// `PUT /api/chats/{id}/queue`: the whole next steering/follow-up queue.
/// The harness publishes the accepted queue to every viewer, not just this caller.
/// A message's attachments, within bounds before any work is done: no path or reference is trusted.
fn attached_images(body: &Value) -> Result<Vec<Value>, Response> {
    let refuse = |message: &str| error_response(StatusCode::BAD_REQUEST, "invalid_request", message, None);
    let files = match body.get("images") {
        None => return Ok(Vec::new()),
        Some(Value::Array(files)) => files,
        Some(_) => return Err(refuse("images: must be an array")),
    };
    if files.len() > 8 { return Err(refuse("images: at most 8 are accepted")); }
    if files.iter().any(|file| {
        let data = file.get("data").and_then(Value::as_str).unwrap_or_default();
        file.get("mimeType").and_then(Value::as_str).is_none()
            || data.len() < 8
            || data.len() > 20 * 1024 * 1024 / 3 * 4 + 4
            || !data.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=')
    }) {
        return Err(refuse("images: every attachment needs valid base64 and mimeType, at most 20 MiB decoded"));
    }
    Ok(files.clone())
}

/// `POST /api/chats/{id}/rewind { turn, text, images? }`: replace a prompt and what follows it,
/// then send the edited one. A harness without rewind branches instead; the page asks this only
/// when the capability is declared.
async fn rewind_chat(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let chat = match chat_or_404(&state, &id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    // Attachments travel in the body, so the limit is a message's.
    let body = match read_json_body(req, MAX_MESSAGE_BODY).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(text) = body.get("text").and_then(Value::as_str).filter(|text| !text.trim().is_empty() && text.chars().count() <= MAX_MESSAGE_CHARS) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "text: must be 1-100000 characters", None);
    };
    let Some(turn) = body.get("turn").and_then(Value::as_u64) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "turn: is required", None);
    };
    let raw_images = match attached_images(&body) {
        Ok(images) => images,
        Err(response) => return response,
    };
    let (text, images) = match crate::paste_store::prepare_images(&chat.chat_id, text, &raw_images, &chat.config_json()) {
        Ok(prepared) => prepared,
        Err(error) => return paste_refusal(error),
    };
    match chat.rewind(turn, &text, images).await {
        Ok(()) => (StatusCode::ACCEPTED, Json(json!({ "accepted": true }))).into_response(),
        Err((status, code)) => {
            let message = match code {
                "busy" => "Edit only while idle",
                "no_turn" => "No such turn in this chat",
                "rewind_failed" => "The harness could not replace the message",
                _ => "This harness cannot rewind",
            };
            error_response(StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST), code, message, None)
        }
    }
}

/// `POST /api/chats/{id}/run { command, shell? }`: one line from a shell code block, run in
/// the chat's project. A minute, 100 KB of output, and the same shape the page reads.
async fn run_block(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let chat = match chat_or_404(&state, &id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    let body = match read_json_body(req, 8 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(command) = body.get("command").and_then(Value::as_str).map(str::trim).filter(|c| !c.is_empty() && c.chars().count() <= 4000 && !c.contains('\n')) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "command: one line, 1-4000 characters", None);
    };
    let shell = match body.get("shell").and_then(Value::as_str).unwrap_or("bash") {
        shell @ ("bash" | "sh" | "zsh" | "fish") => shell,
        _ => return error_response(StatusCode::BAD_REQUEST, "invalid_request", "shell: must be bash, sh, zsh or fish", None),
    };
    let started = std::time::Instant::now();
    let mut process = tokio::process::Command::from(awui_core::process::fence_shell(shell, command));
    process.current_dir(&chat.workspace.path).kill_on_drop(true).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let child = match process.spawn() {
        Ok(child) => child,
        Err(error) => {
            return Json(json!({
                "exitCode": Value::Null,
                "output": error.to_string(),
                "truncated": false,
                "timedOut": false,
                "durationMs": started.elapsed().as_millis() as u64,
            }))
            .into_response();
        }
    };
    let (exit_code, mut output, timed_out) = match tokio::time::timeout(std::time::Duration::from_secs(60), child.wait_with_output()).await {
        Ok(Ok(done)) => {
            let mut text = String::from_utf8_lossy(&done.stdout).to_string();
            text.push_str(&String::from_utf8_lossy(&done.stderr));
            (done.status.code(), text, false)
        }
        Ok(Err(error)) => (None, error.to_string(), false),
        Err(_) => (None, "Command timed out after 60 s".to_string(), true),
    };
    let truncated = output.chars().count() > 100_000;
    if truncated {
        output = output.chars().take(100_000).collect();
    }
    Json(json!({
        "exitCode": exit_code,
        "output": output,
        "truncated": truncated,
        "timedOut": timed_out,
        "durationMs": started.elapsed().as_millis() as u64,
    }))
    .into_response()
}

/// `POST /api/chats/{id}/compact { instructions? }`: compact the context, as the chip and
/// `/compact` ask. The harness does the work; this answers 202 once it started.
async fn compact_chat(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let chat = match chat_or_404(&state, &id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    let body = match object_body(req, 8 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let instructions = body.get("instructions").and_then(Value::as_str).map(str::to_string);
    let compacted = tokio::task::spawn_blocking(move || chat.compact(instructions.as_deref())).await;
    match compacted.unwrap_or(Err((500, "compact_failed"))) {
        Ok(()) => (StatusCode::ACCEPTED, Json(json!({ "accepted": true }))).into_response(),
        Err((status, code)) => {
            let message = match code {
                "busy" => "Compact only while idle",
                "unsupported" => "Compact is not supported",
                _ => "Compaction could not start",
            };
            error_response(StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST), code, message, None)
        }
    }
}

/// `POST /api/chats/{id}/rename { name }`: the title a person gives a chat. The harness's
/// own session name is not touched; the reducer's title and the sidebar row are.
pub(crate) async fn rename_chat(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let chat = match chat_or_404(&state, &id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    let body = match object_body(req, 4 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(name) = body.get("name").and_then(Value::as_str) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "name: is required", None);
    };
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 200 {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "name: must be 1-200 characters", None);
    }
    if let Err((status, code)) = chat.rename(name) {
        let message = if code == "unsupported" { "Rename is not supported" } else { "This chat cannot be renamed" };
        return error_response(StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST), code, message, None);
    }
    state.chats().announce(&chat);
    Json(json!({ "title": name })).into_response()
}

pub(crate) async fn change_chat_queue(State(state): State<AppState>, axum::extract::Path(id): axum::extract::Path<String>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") { return refusal; }
    let body = match object_body(req, 4 * 1024 * 1024 + 4096).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let strings = |key: &str| -> Option<Vec<String>> {
        let values = body.get(key)?.as_array()?;
        if values.len() > 20 { return None; }
        values.iter().map(|value| value.as_str().filter(|s| !s.is_empty() && s.chars().count() <= MAX_MESSAGE_CHARS).map(str::to_string)).collect()
    };
    let (Some(steering), Some(follow_up)) = (strings("steering"), strings("followUp")) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "steering and followUp must contain at most 20 prompts each", None);
    };
    let chat = match chat_or_404(&state, &id) { Ok(chat) => chat, Err(response) => return response };
    match chat.replace_queue(steering, follow_up) {
        Ok(_) => Json(json!({"accepted":true})).into_response(),
        Err((409, code)) => error_response(StatusCode::CONFLICT, code, "Nothing is queued: the run has ended", None),
        Err((_, code)) => error_response(StatusCode::BAD_REQUEST, code, "This harness cannot change its queue", None),
    }
}
/// `GET /api/sessions/resume-command`: the line a terminal would run to resume it.
async fn sessions_resume_command(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let (Some(harness_id), Some(workspace_id), Some(session_id)) = (
        query_param(&req, "harnessId"),
        query_param(&req, "workspaceId"),
        query_param(&req, "sessionId"),
    ) else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "harnessId, workspaceId and sessionId are required",
            None,
        );
    };
    let Some(adapter) = state.adapter_for(&harness_id) else {
        return error_response(
            StatusCode::NOT_FOUND,
            "unknown_harness",
            "No such harness",
            None,
        );
    };
    if !adapter.capabilities().supports_resume_command {
        return error_response(StatusCode::BAD_REQUEST, "unsupported", "This harness has no resume command", None);
    }
    let workspace = match workspace_of(&state, &workspace_id).await {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    let prefix = format!("{harness_id}:");
    if !session_id.starts_with(&prefix) {
        return error_response(
            StatusCode::BAD_REQUEST,
            "wrong_harness",
            "Session belongs to another harness",
            None,
        );
    }
    let native = session_id.strip_prefix(&prefix).unwrap_or(&session_id);
    // The adapter's own store is the truth: a session it has nothing saved for has no line,
    // and an empty one would resume nothing. A handed-over session still resolves here: the
    // lock is about who writes it, not whether its record exists.
    let Some(argv) = adapter.resume_command(std::path::Path::new(&workspace.path), native) else {
        return error_response(
            StatusCode::NOT_FOUND,
            "not_saved",
            "That session has nothing saved to resume yet",
            None,
        );
    };
    let command = shell_line(&workspace.path, &argv);
    // A live chat on this session is a second writer if a terminal joins it: the client says so.
    let live = state
        .chats()
        .list()
        .into_iter()
        .any(|chat| chat.harness_id == harness_id && chat.has_session(native));
    // A previous handover recorded exactly this line: the session is locked against a resume
    // here until a client says it is reclaiming it.
    let held = state.handovers().has(&session_id);
    let mut answer = json!({ "command": command, "live": live, "harnessId": harness_id });
    if held {
        answer["held"] = json!(true);
    }
    Json(answer).into_response()
}

/// A word needing no quotes: no spaces, globs, expansions, or quotes in any shell
/// (`shellWord` in the reference's shell-line.ts).
fn shell_word(value: &str) -> String {
    let bare = value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '=' | '.' | ',' | '/' | ':' | '@' | '%'));
    if bare {
        value.to_string()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

/// Change to `cwd`, then run the command, as one line to paste (`shellLine`).
fn shell_line(cwd: &str, argv: &[String]) -> String {
    let words = argv.iter().map(|word| shell_word(word)).collect::<Vec<_>>().join(" ");
    format!("cd {} && {words}", shell_word(cwd))
}

/// `POST /api/sessions/handover { harnessId, sessionId, workspaceId }`: record the lock and
/// close this server's live writer, so only one process writes the session.
async fn sessions_handover(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let body = match object_body(req, 16 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let field = |name: &str| body.get(name).and_then(|value| value.as_str()).filter(|text| !text.is_empty());
    let (Some(harness_id), Some(session_id), Some(workspace_id)) = (field("harnessId"), field("sessionId"), field("workspaceId")) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "harnessId, sessionId and workspaceId are required", None);
    };
    let prefix = format!("{harness_id}:");
    let Some(native) = session_id.strip_prefix(&prefix) else {
        return error_response(StatusCode::BAD_REQUEST, "wrong_harness", "Session belongs to another harness", None);
    };
    let Some(adapter) = state.adapter_for(harness_id) else {
        return error_response(StatusCode::NOT_FOUND, "unknown_harness", "No such harness", None);
    };
    if !adapter.capabilities().supports_resume_command {
        return error_response(StatusCode::BAD_REQUEST, "unsupported", "This harness cannot hand a session to its own CLI", None);
    }
    let workspace = match workspace_of(&state, &workspace_id).await {
        Ok(workspace) => workspace,
        Err(error) => return error,
    };
    let Some(argv) = adapter.resume_command(std::path::Path::new(&workspace.path), native) else {
        return error_response(StatusCode::NOT_FOUND, "not_saved", "That session has nothing saved to resume yet", None);
    };
    let command = shell_line(&workspace.path, &argv);
    let live = state
        .chats()
        .list()
        .into_iter()
        .find(|chat| chat.harness_id == harness_id && chat.has_session(native));
    if let Some(chat) = &live {
        let status = chat.status().as_str().to_string();
        if status != "idle" && status != "error" {
            return error_response(StatusCode::CONFLICT, "busy", "Stop the run before handing this session to the terminal", None);
        }
        chat.dispose("Handed to the harness CLI");
        state.chats().remove(&chat.chat_id);
    }
    state.handovers().set(session_id, &command);
    state.invalidate_sessions();
    Json(json!({ "command": command, "live": false })).into_response()
}

/// `POST /api/sessions/reclaim { harnessId, sessionId }`: take the lock back; the line it
/// held comes with the answer, so the client can show what took the session over.
async fn sessions_reclaim(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "workspaces.manage") {
        return refusal;
    }
    let body = match object_body(req, 16 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let field = |name: &str| body.get(name).and_then(|value| value.as_str()).filter(|text| !text.is_empty());
    let (Some(harness_id), Some(session_id)) = (field("harnessId"), field("sessionId")) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "harnessId and sessionId are required", None);
    };
    if state.adapter_for(&harness_id).is_none() {
        return error_response(StatusCode::NOT_FOUND, "unknown_harness", "No such harness", None);
    }
    let prefix = format!("{harness_id}:");
    if !session_id.starts_with(&prefix) {
        return error_response(StatusCode::BAD_REQUEST, "wrong_harness", "Session belongs to another harness", None);
    }
    let native = session_id.strip_prefix(&prefix).unwrap_or(&session_id);
    let live = state
        .chats()
        .list()
        .into_iter()
        .any(|chat| chat.harness_id == harness_id && chat.has_session(native));
    let command = state.handovers().take(&session_id);
    state.invalidate_sessions();
    Json(json!({ "command": command, "live": live })).into_response()
}

async fn list_prompts(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    Json(json!({ "prompts": state.prompts().list() })).into_response()
}

async fn create_prompt(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let body = match object_body(req, 128 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let (Some(name), Some(text)) = (
        body.get("name").and_then(|v| v.as_str()),
        body.get("text").and_then(|v| v.as_str()),
    ) else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "name and text are required",
            None,
        );
    };
    match state.prompts().created(name, text) {
        Ok(prompt) => Json(prompt).into_response(),
        Err(error) => prompt_refusal(error),
    }
}

async fn delete_prompt(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    if state.prompts().remove(&id) {
        Json(json!({ "ok": true })).into_response()
    } else {
        error_response(
            StatusCode::NOT_FOUND,
            "prompt_not_found",
            "No such saved prompt",
            None,
        )
    }
}

/// How far this machine's zone is behind UTC, in minutes — `getTimezoneOffset`'s sign, which is what
/// the usage report's day labels and range start are written against.
fn local_utc_offset_minutes() -> i64 {
    // `chrono` is not a dependency here; a UTC offset can be read from libc for the current instant
    // without one, and a wrong guess only shifts a day label, never a total.
    #[cfg(unix)]
    {
        // SAFETY: `localtime_r` fills a caller-owned struct and reads only the clock; the pointer
        // outlives the call.
        unsafe {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as libc::time_t)
                .unwrap_or(0);
            let mut tm: libc::tm = std::mem::zeroed();
            if libc::localtime_r(&now, &mut tm).is_null() {
                return 0;
            }
            // `tm_gmtoff` is seconds east of UTC; the report wants minutes west.
            -(tm.tm_gmtoff / 60)
        }
    }
    #[cfg(not(unix))]
    {
        0
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// A query value that must be a whole number in `range`, or `default` when it is left out.
fn whole_number(req: &Request, name: &str, default: i64, range: std::ops::RangeInclusive<i64>) -> Result<i64, Response> {
    let Some(text) = query_param(req, name) else { return Ok(default) };
    text.trim().parse::<i64>().ok().filter(|value| range.contains(value)).ok_or_else(|| {
        error_response(StatusCode::BAD_REQUEST, "invalid_request", &format!("{name}: a whole number from {} to {}", range.start(), range.end()), None)
    })
}

/// `GET /api/usage?days=7&tz=-120`: the tokens and cost of every model call the listed sessions made,
/// read from the harnesses' own files and added up by day, harness, model and session. `tz` is
/// `getTimezoneOffset`'s; a native client leaves it out and gets this machine's. `refresh` needs no
/// handling: the kept calls go by each file's own stamp, so a changed session is always read again.
async fn usage(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let days = match whole_number(&req, "days", 30, 1..=365) { Ok(days) => days as u32, Err(refusal) => return refusal };
    let tz_minutes = match whole_number(&req, "tz", local_utc_offset_minutes(), -840..=840) { Ok(tz) => tz, Err(refusal) => return refusal };
    let now = now_ms();
    let since = awui_core::usage_report::range_start(now, days, tz_minutes);
    let (workspaces, calls, coverage) = crate::session_discovery::usage_calls(&state, since).await;
    let workspaces: Vec<Value> = workspaces.iter().map(|workspace| json!({ "id": workspace.id, "name": workspace.name, "path": workspace.path })).collect();
    Json(awui_core::usage_report::build_report(&calls, days, tz_minutes, now, &workspaces, coverage)).into_response()
}

async fn limits(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    // Native queries run on the blocking pool; they read the harness's own account state, never
    // an awui store that could invent token use. A forced refresh waits, a route reader just asks.
    let service = state.limits().clone();
    let adapters = state.adapters().into();
    let result = service.get_refresh(adapters, query_param(&req, "refresh").as_deref() == Some("1")).await;
    Json(json!({ "accounts": result.accounts, "errors": result.errors })).into_response()
}

async fn list_races(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let mut races = Vec::new();
    for record in state.races().all() {
        races.push(race_view(&state, &record).await);
    }
    Json(json!({ "races": races })).into_response()
}

async fn get_race(State(state): State<AppState>, axum::extract::Path(id): axum::extract::Path<String>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    match state.races().get(&id) {
        Some(record) => Json(race_view(&state, &record).await).into_response(),
        None => error_response(StatusCode::NOT_FOUND, "no_race", "No such race", None),
    }
}

/// One comparison as the panel reads it: each member's status, counts, files and answer.
async fn race_view(state: &AppState, record: &crate::races::RaceRecord) -> Value {
    let mut members = Vec::new();
    for member in &record.members {
        let chat = state.chats().get(&member.chat_id);
        let status = crate::races::member_status(chat.as_ref().map(|chat| chat.status().as_str()));
        let (added, removed, files) = crate::races::numstat(&member.path, &member.fork).await;
        let dirty = crate::races::dirty(state.github(), &member.path).await;
        let unmerged = crate::races::unmerged(state.github(), &record.workspace_path, &member.branch, &record.base).await;
        let answer = chat.as_ref().and_then(|chat| chat.with_items(|items| {
            items.iter().rev().find(|item| item.get("kind").and_then(Value::as_str) == Some("assistant"))
                .and_then(|item| item.get("text").and_then(Value::as_str).map(str::to_string))
                .map(|text| text.trim().chars().take(300).collect::<String>())
                .filter(|text| !text.is_empty())
        }));
        let mut row = json!({
            "chatId": member.chat_id,
            "harnessId": member.harness_id,
            "model": member.model,
            "thinkingLevel": member.thinking_level,
            "branch": member.branch,
            "worktree": member.worktree,
            "startedAt": member.started_at,
            "status": status,
            "winner": record.winner.as_ref().is_some_and(|winner| winner.chat_id == member.chat_id),
            "added": added,
            "removed": removed,
            "files": files,
            "dirty": dirty,
            "unmerged": unmerged,
        });
        if let Some(answer) = answer {
            row["answer"] = json!(answer);
        }
        members.push(row);
    }
    json!({
        "id": record.id,
        "workspaceId": record.workspace_id,
        "workspaceName": record.workspace_name,
        "prompt": record.prompt,
        "base": record.base,
        "createdAt": record.created_at,
        "winnerChatId": record.winner.as_ref().map(|winner| winner.chat_id.clone()),
        "cleanedAt": record.cleaned_at,
        "members": members,
    })
}

async fn race_member_diff(State(state): State<AppState>, axum::extract::Path((id, chat_id)): axum::extract::Path<(String, String)>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let Some(record) = state.races().get(&id) else {
        return error_response(StatusCode::NOT_FOUND, "no_race", "No such race", None);
    };
    let Some(member) = record.members.iter().find(|member| member.chat_id == chat_id) else {
        return error_response(StatusCode::NOT_FOUND, "no_member", "That chat is not a member of this race", None);
    };
    let Some(path) = query_param(&req, "path") else {
        return error_response(StatusCode::BAD_REQUEST, "bad_path", "Name a file inside the worktree", None);
    };
    if path.is_empty() || path.chars().count() > 4096 || awui_core::platform::leaves_project(&path) || path.split('/').any(|part| part.is_empty() || part == "." || part == "..") {
        return error_response(StatusCode::BAD_REQUEST, "bad_path", "Paths are relative to the worktree, with no `..`", None);
    }
    let Some(diff) = crate::races::file_diff(&member.path, &member.fork, &path).await else {
        return error_response(StatusCode::NOT_FOUND, "not_changed", "That file has no change against the fork point now", None);
    };
    Json(json!({ "path": path, "diff": diff })).into_response()
}

/// `POST /api/compare { workspaceId, name, prompt, base, choices }`: one prompt in one
/// isolated worktree per run, and the record of the comparison. A run is an agent, a model and a level,
/// and any of them may repeat.
async fn compare_agents(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let body = match object_body(req, 64 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(workspace_id) = body.get("workspaceId").and_then(Value::as_str) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "workspaceId: is required", None);
    };
    let Some(name) = body.get("name").and_then(Value::as_str).map(str::trim).filter(|name| !name.is_empty() && name.chars().count() <= 64) else {
        return error_response(StatusCode::BAD_REQUEST, "bad_name", "The task prefix takes 1-64 characters", None);
    };
    if !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
        return error_response(StatusCode::BAD_REQUEST, "bad_name", "The task prefix takes lowercase letters, digits, and hyphens", None);
    }
    let Some(prompt) = body.get("prompt").and_then(Value::as_str).map(str::trim).filter(|prompt| !prompt.is_empty() && prompt.chars().count() <= 100_000) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "prompt: is required", None);
    };
    let base = body.get("base").and_then(Value::as_str).unwrap_or("HEAD").to_string();
    let Some(choices) = body.get("choices").and_then(Value::as_array).filter(|list| awui_api::COMPARE_RUNS.contains(&list.len())) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "choices: two to eight runs are required", None);
    };
    let parent = match state.workspaces().get(workspace_id).await {
        Ok(parent) => parent,
        Err(error) => return workspace_refusal(error),
    };
    for choice in choices {
        let Some(harness) = choice.get("harnessId").and_then(Value::as_str) else {
            return error_response(StatusCode::BAD_REQUEST, "invalid_request", "Each choice needs a harnessId", None);
        };
        if state.adapter_for(harness).is_none() {
            return error_response(StatusCode::UNPROCESSABLE_ENTITY, "harness_unavailable", "Every chosen harness must be available before a comparison starts", None);
        }
    }
    let mut results = Vec::new();
    let mut members = Vec::new();
    let mut started = Vec::new();
    for (index, choice) in choices.iter().enumerate() {
        let agent = |choice: &Value| choice.get("harnessId").and_then(Value::as_str).unwrap_or("").to_string();
        let harness = agent(choice);
        let harness = harness.as_str();
        let pick = |key: &str| choice.get(key).and_then(Value::as_str).filter(|value| !value.is_empty()).map(str::to_string);
        let (model, thinking_level) = (pick("model"), pick("thinkingLevel"));
        // An agent's second run is `claude-2`: the branch says which it is before anything opens it.
        let nth = choices[..=index].iter().filter(|other| agent(other) == harness).count();
        let mut suffix: String = harness.chars().map(|c| if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' { c } else { '-' }).collect();
        if nth > 1 { suffix.push_str(&format!("-{nth}")); }
        let slug: String = format!("{}-{}", &name[..name.len().min(63_usize.saturating_sub(suffix.len()))], suffix).chars().take(64).collect();
        let tree_id = format!("{slug}-{:04x}", rand::random::<u16>());
        let path = std::path::Path::new(&parent.path).join(".awui").join("worktrees").join(&tree_id);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let branch = format!("awui/{tree_id}");
        let created = tokio::process::Command::from(awui_core::process::command("git", &[]))
            .args(["worktree", "add", "-b", &branch])
            .arg(&path)
            .arg(&base)
            .current_dir(&parent.path)
            .output()
            .await;
        match created {
            Ok(done) if done.status.success() => {}
            Ok(done) => {
                let why = String::from_utf8_lossy(&done.stderr).trim().to_string();
                results.push(json!({ "harnessId": harness, "tree": Value::Null, "workspace": Value::Null, "snapshot": Value::Null, "error": why }));
                continue;
            }
            Err(error) => {
                results.push(json!({ "harnessId": harness, "tree": Value::Null, "workspace": Value::Null, "snapshot": Value::Null, "error": error.to_string() }));
                continue;
            }
        }
        let fork = tokio::process::Command::from(awui_core::process::command("git", &[]))
            .args(["rev-parse", "--verify", "--end-of-options", &format!("{base}^{{commit}}")])
            .current_dir(&parent.path)
            .output()
            .await
            .ok()
            .filter(|done| done.status.success())
            .map(|done| String::from_utf8_lossy(&done.stdout).trim().to_string())
            .unwrap_or_default();
        let opened = match state.workspaces().open(&path.to_string_lossy()).await {
            Ok(opened) => opened,
            Err(error) => {
                results.push(json!({ "harnessId": harness, "tree": Value::Null, "workspace": Value::Null, "snapshot": Value::Null, "error": format!("{:?}", error) }));
                continue;
            }
        };
        let Some(adapter) = state.adapter_for(harness) else { continue };
        let chat = state.chats().create_with(adapter.as_ref(), opened.clone(), None, Vec::new());
        let member = crate::races::RaceMember {
            chat_id: chat.chat_id.clone(),
            worktree_id: tree_id.clone(),
            worktree: tree_id.clone(),
            path: path.to_string_lossy().to_string(),
            branch: branch.clone(),
            harness_id: harness.to_string(),
            model,
            thinking_level,
            started_at: now_ms(),
            fork,
        };
        started.push((results.len(), chat, member));
        results.push(json!({
            "harnessId": harness,
            "tree": { "id": tree_id, "name": name, "branch": branch, "base": base, "path": path.to_string_lossy() },
            "workspace": opened,
            "snapshot": Value::Null,
            "error": Value::Null,
        }));
    }
    // The agents start side by side; each is then put on its own pick before it reads the prompt. A run on another
    // model than the one asked for would be compared as something it is not, so a refused pick is that run's failure.
    for (row, chat, member) in started {
        let mut patch = serde_json::Map::new();
        if let Some(model) = &member.model { patch.insert("model".into(), json!(model)); }
        if let Some(level) = &member.thinking_level { patch.insert("thinkingLevel".into(), json!(level)); }
        if !patch.is_empty() {
            chat.opened(OPEN_WAIT).await;
            if let Err((_, code)) = chat.set_config(&Value::Object(patch)) {
                chat.dispose("The chosen model or thinking level was refused");
                state.chats().remove(&chat.chat_id);
                results[row]["error"] = json!(match code {
                    "busy" => "The agent did not start in time to take the chosen model",
                    "config_rejected" => "The agent refused the chosen model or level",
                    _ => "This agent has no such setting",
                });
                continue;
            }
        }
        chat.send(prompt);
        results[row]["snapshot"] = json!(chat.snapshot_json());
        members.push(crate::races::RaceMember { started_at: now_ms(), ..member });
    }
    let race_id = if members.is_empty() {
        Value::Null
    } else {
        let record = state.races().create(crate::races::RaceRecord {
            id: awui_harness::chats::uuid_v4(),
            workspace_id: parent.id.clone(),
            workspace_path: parent.path.clone(),
            workspace_name: parent.name.clone(),
            prompt: prompt.to_string(),
            base: base.clone(),
            created_at: now_ms(),
            members,
            winner: None,
            cleaned_at: None,
        });
        json!(record.id)
    };
    (StatusCode::CREATED, Json(json!({ "raceId": race_id, "results": results }))).into_response()
}

/// `POST /api/races/{id}/winner { chatId, mode }`: `keep` marks the member and leaves the project untouched; `apply`
/// also writes its changes into a clean checkout, unstaged.
async fn race_winner(State(state): State<AppState>, axum::extract::Path(id): axum::extract::Path<String>, req: Request) -> Response {
    let trusted = trusted_of(&req);
    if let Some(refusal) = require_grant(&state, trusted.as_ref(), "chat.write") {
        return refusal;
    }
    let body = match object_body(req, 16 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(chat_id) = body.get("chatId").and_then(Value::as_str).filter(|id| !id.is_empty() && id.chars().count() <= 128) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "chatId: takes 1-128 characters", None);
    };
    let mode = match body.get("mode") {
        None => "keep",
        Some(mode) => match mode.as_str() {
            Some("keep") => "keep",
            Some("apply") => "apply",
            _ => return error_response(StatusCode::BAD_REQUEST, "invalid_request", "mode: is keep or apply", None),
        },
    };
    // Only `apply` writes: it puts the winner's changes into the checkout, so it is the
    // git panel's write class, not a remote device's call.
    if mode == "apply" && let Some(refusal) = require_this_machine(trusted.as_ref(), MACHINE_CHECKOUT) {
        return refusal;
    }
    let Some(record) = state.races().get(&id) else {
        return error_response(StatusCode::NOT_FOUND, "no_race", "No such comparison; it may have been pruned", None);
    };
    let workspace = match state.workspaces().get(&record.workspace_id).await {
        Ok(workspace) => workspace,
        Err(error) => return workspace_refusal(error),
    };
    let Some(member) = record.members.iter().find(|member| member.chat_id == chat_id) else {
        return error_response(StatusCode::NOT_FOUND, "no_member", "That chat is not in this comparison", None);
    };
    if mode == "apply" {
        let Some(_held) = state.races().hold(&workspace.path) else { return race_busy() };
        if let Err(refused) = crate::races::apply_member(state.github(), &workspace.path, member).await {
            return error_response(StatusCode::from_u16(refused.status).unwrap_or(StatusCode::CONFLICT), refused.code, &refused.message, None);
        }
    }
    let instructions = if mode == "apply" {
        format!("Its changes are in this project's working tree, unstaged. Review them with git diff, then commit what you want; its branch `{}` stays as it was.", member.branch)
    } else {
        format!("Keep `{}` as the winner: merge it by hand, or pick apply to copy its changes into a clean checkout.", member.branch)
    };
    state.races().set_winner(&id, crate::races::RaceWinner { chat_id: chat_id.to_string(), mode: mode.to_string(), at: now_ms() });
    let record = state.races().get(&id).unwrap_or(record);
    Json(json!({ "race": race_view(&state, &record).await, "mode": mode, "applied": mode == "apply", "instructions": instructions })).into_response()
}

fn race_busy() -> Response {
    error_response(StatusCode::CONFLICT, "busy", "This project is already applying or cleaning up a comparison; try again in a moment", None)
}

/// `POST /api/races/{id}/cleanup`: remove the losers git agrees to drop; anything with
/// uncommitted work is kept and said so.
async fn race_cleanup(State(state): State<AppState>, axum::extract::Path(id): axum::extract::Path<String>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    // The record first, as the reference does: a comparison that is gone says so whatever was sent.
    let Some(record) = state.races().get(&id) else {
        return error_response(StatusCode::NOT_FOUND, "no_race", "No such comparison; it may have been pruned", None);
    };
    let body = match object_body(req, 16 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let discard = match body.get("discard") {
        None => Vec::new(),
        Some(Value::Array(rows)) if rows.len() <= 8 => {
            let mut ids = Vec::new();
            for row in rows {
                let Some(chat_id) = row.as_str().filter(|id| !id.is_empty() && id.chars().count() <= 128) else {
                    return error_response(StatusCode::BAD_REQUEST, "invalid_request", "discard: each chat id takes 1-128 characters", None);
                };
                ids.push(chat_id.to_string());
            }
            ids
        }
        Some(Value::Array(_)) => return error_response(StatusCode::BAD_REQUEST, "invalid_request", "discard: at most 8 chat ids are allowed", None),
        _ => return error_response(StatusCode::BAD_REQUEST, "invalid_request", "discard: must be an array", None),
    };
    let winner = record.winner.clone();
    let workspace = match state.workspaces().get(&record.workspace_id).await {
        Ok(workspace) => workspace,
        Err(error) => return workspace_refusal(error),
    };
    let Some(_held) = state.races().hold(&workspace.path) else { return race_busy() };
    let tools = state.github();
    // A missing winner is already forgotten, so the project branch is then the reference.
    let reference = match record.members.iter().find(|member| winner.as_ref().is_some_and(|winner| member.chat_id == winner.chat_id)) {
        Some(winner) => winner.branch.clone(),
        None => {
            let current = tools.git(std::path::Path::new(&workspace.path), &["symbolic-ref", "-q", "--short", "HEAD"], read_detach()).await.unwrap_or_default().trim().to_string();
            if current.is_empty() { "HEAD".to_string() } else { current }
        }
    };
    let mut results = Vec::new();
    let mut gone = Vec::new();
    for member in &record.members {
        if winner.as_ref().is_some_and(|winner| member.chat_id == winner.chat_id) {
            continue;
        }
        if crate::races::member_status(state.chats().get(&member.chat_id).as_ref().map(|chat| chat.status().as_str())) == "running" {
            results.push(json!({ "chatId": member.chat_id, "removed": false, "branchRemoved": false, "reason": "running" }));
            continue;
        }
        if !awui_core::workspaces::is_within(std::path::Path::new(&workspace.path), std::path::Path::new(&member.path)) {
            results.push(json!({ "chatId": member.chat_id, "removed": false, "branchRemoved": false, "reason": "outside_project" }));
            continue;
        }
        if !tokio::fs::metadata(&member.path).await.is_ok_and(|meta| meta.is_dir()) {
            gone.push(member.chat_id.clone());
            results.push(json!({ "chatId": member.chat_id, "removed": true, "branchRemoved": false, "reason": "worktree_gone" }));
            close_race_chat(&state, &member.chat_id, "Its worktree was already gone, so its race chat was closed");
            state.trees().forget(&workspace, &member.worktree_id).await;
            continue;
        }
        if crate::races::dirty(tools, &member.path).await {
            results.push(json!({ "chatId": member.chat_id, "removed": false, "branchRemoved": false, "reason": "uncommitted" }));
            continue;
        }
        // Count HEAD, not only the recorded branch: removing the tree takes whatever is checked out.
        let head = tools.git(std::path::Path::new(&member.path), &["symbolic-ref", "-q", "HEAD"], read_detach()).await.unwrap_or_default();
        if head.trim() != format!("refs/heads/{}", member.branch) {
            results.push(json!({ "chatId": member.chat_id, "removed": false, "branchRemoved": false, "reason": "moved" }));
            continue;
        }
        let discarded = discard.contains(&member.chat_id);
        // Unknown is not zero: a count git cannot give keeps the tree, as an unmerged one does.
        let unmerged = tools.git(std::path::Path::new(&member.path), &["rev-list", "--count", "HEAD", &format!("^{reference}")], read_options()).await.ok().and_then(|count| count.trim().parse::<i64>().ok());
        if !discarded && unmerged.map_or(true, |count| count > 0) {
            results.push(json!({ "chatId": member.chat_id, "removed": false, "branchRemoved": false, "reason": "unmerged" }));
            continue;
        }
        let removed = tools.git(std::path::Path::new(&workspace.path), &["worktree", "remove", "--", &member.path], read_options()).await.is_ok();
        if !removed {
            results.push(json!({ "chatId": member.chat_id, "removed": false, "branchRemoved": false, "reason": "worktree_refused" }));
            continue;
        }
        // Force only a branch the user explicitly discarded; `-d` is the safety check otherwise.
        let branch_removed = tools.git(std::path::Path::new(&workspace.path), &["branch", if discarded { "-D" } else { "-d" }, "--", &member.branch], read_options()).await.is_ok();
        gone.push(member.chat_id.clone());
        results.push(json!({
            "chatId": member.chat_id,
            "removed": true,
            "branchRemoved": branch_removed,
            "reason": if branch_removed { Value::Null } else { json!("branch_kept") },
        }));
        close_race_chat(&state, &member.chat_id, "Its race worktree was removed");
        state.trees().forget(&workspace, &member.worktree_id).await;
    }
    if !gone.is_empty() {
        state.races().drop_members(&id, &gone, now_ms());
    }
    let record = state.races().get(&id).unwrap();
    Json(json!({ "race": race_view(&state, &record).await, "results": results })).into_response()
}

fn close_race_chat(state: &AppState, chat_id: &str, reason: &str) {
    if let Some(chat) = state.chats().get(chat_id) {
        chat.dispose(reason);
        state.chats().remove(chat_id);
    }
}

fn read_options() -> awui_core::git::Options<'static> { awui_core::git::Options { timeout: std::time::Duration::from_secs(20), ..Default::default() } }
fn read_detach() -> awui_core::git::Options<'static> { awui_core::git::Options { ok_exit: &[1], ..read_options() } }


/// `GET /api/push/key`: the VAPID public key a browser subscribes with.
async fn push_key(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    Json(json!({ "key": state.notifier().public_key() })).into_response()
}

async fn push_body(req: Request) -> Result<Value, Response> { read_json_body(req, 16 * 1024).await }
async fn push_subscribe(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") { return refusal; }
    let body = match push_body(req).await { Ok(body) => body, Err(response) => return response };
    let Some(endpoint) = body.get("endpoint").and_then(Value::as_str).filter(|endpoint| endpoint.len() <= 2048) else { return error_response(StatusCode::BAD_REQUEST,"invalid_request","endpoint: a URL of at most 2048 characters is required",None); };
    if let Some(problem) = crate::notify::push_endpoint_problem(endpoint) { return error_response(StatusCode::UNPROCESSABLE_ENTITY, "bad_push_endpoint", problem, None); }
    match state.notifier().subscribe(endpoint) {
        Ok(()) => Json(json!({"ok":true})).into_response(),
        Err(message) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "push_subscription_failed", message, None),
    }
}
async fn push_unsubscribe(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") { return refusal; }
    let body = match push_body(req).await { Ok(body) => body, Err(response) => return response };
    let Some(endpoint) = body.get("endpoint").and_then(Value::as_str).filter(|endpoint| endpoint.len() <= 2048) else { return error_response(StatusCode::BAD_REQUEST,"invalid_request","endpoint: a URL of at most 2048 characters is required",None); };
    match state.notifier().unsubscribe(endpoint) {
        Ok(()) => Json(json!({"ok":true})).into_response(),
        Err(message) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "push_subscription_failed", message, None),
    }
}
async fn push_test(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") { return refusal; }
    let body = match object_body(req, 16 * 1024).await { Ok(body) => body, Err(response) => return response };
    let endpoint = match body.get("endpoint") {
        None => None,
        Some(Value::String(endpoint)) if endpoint.len() <= 2048 => Some(endpoint.as_str()),
        _ => return error_response(StatusCode::BAD_REQUEST, "invalid_request", "endpoint: an optional URL of at most 2048 characters", None),
    };
    match state.notifier().notify(crate::notify::NewNote::done("", None, "awui", "Notifications work on this device"), endpoint) {
        Some(note) => Json(note).into_response(),
        None => error_response(StatusCode::BAD_REQUEST, "bad_push_test", "Cannot record that notification", None),
    }
}

/// `POST /api/settings/restart`: only a supervisor can bring the server back.
async fn restart(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "settings.manage") {
        return refusal;
    }
    error_response(
        StatusCode::CONFLICT,
        "no_supervisor",
        "This server was not started by a supervisor, so it cannot restart itself",
        None,
    )
}

async fn normalizer_test(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "settings.manage") {
        return refusal;
    }
    if state.config().config_dir.is_none() {
        return error_response(StatusCode::NOT_FOUND, "no_settings", "Settings are not available on this server", None);
    }
    let _ = object_body(req, 256 * 1024).await;
    Json(state.normalizer().probe().await).into_response()
        .into_response()
}

/// Delete awui's own record only; deleting a stack never changes a pull request or git.
async fn pr_stack_delete(State(state): State<AppState>, axum::extract::Path((id, stack_id)): axum::extract::Path<(String, String)>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") { return refusal; }
    if let Err(response) = workspace_of(&state, &id).await { return response; }
    match state.stacks().forget(&stack_id).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(error) => stack_refusal(error),
    }
}

async fn worktree_delete(State(state): State<AppState>, axum::extract::Path((id, tree_id)): axum::extract::Path<(String, String)>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "workspaces.manage") { return refusal; }
    let ws = match workspace_of(&state, &id).await { Ok(ws) => ws, Err(response) => return response };
    match state.trees().prune(&ws, &tree_id).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(error) => worktree_refusal(error),
    }
}

/// GitHub must say MERGED before the managed tree's own clean/branch checks run.
async fn worktree_archive(State(state): State<AppState>, axum::extract::Path((id, tree_id)): axum::extract::Path<(String, String)>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "workspaces.manage") { return refusal; }
    let ws = match workspace_of(&state, &id).await { Ok(ws) => ws, Err(response) => return response };
    let no_pr = || error_response(StatusCode::NOT_FOUND, "bad_pr", "GitHub has no pull request like that in this repository", None);
    let Some(pr) = query_param(&req, "pr").and_then(|pr| pr.parse::<u32>().ok()).filter(|pr| *pr > 0) else { return no_pr(); };
    let Some(detail) = state.github().detail(&ws, pr).await else { return no_pr(); };
    if detail.state != "MERGED" { return error_response(StatusCode::CONFLICT, "not_merged", &format!("#{pr} is {}, not MERGED; archive only runs on a merged pull request", detail.state), None); }
    match state.trees().archive_merged(&ws, &tree_id, pr).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(error) => worktree_refusal(error),
    }
}

/// A setup rerun finds its tree only through this project's own records.
async fn worktree_setup(State(state): State<AppState>, axum::extract::Path((id, tree_id)): axum::extract::Path<(String, String)>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "workspaces.manage") { return refusal; }
    let ws = match workspace_of(&state, &id).await { Ok(ws) => ws, Err(response) => return response };
    let read = awui_core::project_config::read(std::path::Path::new(&ws.path));
    if let Some(read) = &read && let Some(problem) = &read.problem { return error_response(StatusCode::UNPROCESSABLE_ENTITY, "bad_config", problem, None); }
    let Some(command) = read.as_ref().and_then(|read| read.config.get("setup")).and_then(Value::as_str) else {
        return error_response(StatusCode::NOT_FOUND, "no_setup", "This project's awui.yml has no setup command", None);
    };
    if let Some(read) = &read && !state.project_config_trust().is_trusted(&ws.path, &read.hash) {
        return error_response(StatusCode::CONFLICT, "untrusted", "Trust this awui.yml before running its setup command", None);
    }
    let Some(tree) = state.trees().list(&ws).await.into_iter().find(|tree| tree.id == tree_id) else {
        return error_response(StatusCode::NOT_FOUND, "unknown_id", "That managed worktree is not in this project", None);
    };
    Json(run_worktree_setup(command, &tree.path).await).into_response()
}

/// Why a patch would shut the saving device out, or None when it would not.
fn device_lockout(
    state: &AppState,
    trusted: Option<&Trusted>,
    patch: &serde_json::Map<String, Value>,
) -> Option<String> {
    let trusted = trusted?;
    if on_this_machine(Some(trusted)) {
        return None;
    }
    let config = state.user_config();
    // A variable the server started with beats config.yml, so changing that key cannot
    // lock anything out; only a value that would really take effect is checked.
    let host_from_env = std::env::var_os("HOST").is_some();
    let hosts_from_env = std::env::var_os("ALLOWED_HOSTS").is_some();
    let users_from_env = std::env::var_os("ALLOWED_TAILSCALE_USERS").is_some();
    let current_host = config.as_ref().and_then(|read| read.config.host.clone());
    let next_host = patch
        .get("host")
        .and_then(|value| value.as_str())
        .map(str::to_string)
        .or(current_host);
    if !host_from_env
        && trusted.trust.kind == HostKind::Lan
        && next_host.as_deref() != Some("0.0.0.0")
    {
        return Some("the server would listen on its own machine only, and this device reaches it over the network; that would lock this device out".to_string());
    }
    if trusted.trust.kind == HostKind::Remote {
        let authority = trusted.trust.authority.clone();
        let hostname = authority.split(':').next().unwrap_or("").to_string();
        let allowed = (!hosts_from_env)
            .then(|| patch.get("allowedHosts"))
            .flatten()
            .and_then(|value| value.as_array())
            .map(|list| {
                list.iter()
                    .filter_map(|value| value.as_str().map(str::to_string))
                    .collect::<Vec<_>>()
            })
            .or_else(|| {
                config
                    .as_ref()
                    .and_then(|read| read.config.allowed_hosts.clone())
            })
            .unwrap_or_default();
        let still_allowed = allowed.iter().any(|entry| {
            if entry.contains(':') {
                *entry == authority
            } else {
                entry.eq_ignore_ascii_case(&hostname)
            }
        });
        if !still_allowed {
            return Some(format!(
                "{hostname} would no longer be an allowed host, and this device comes in through it; that would lock this device out"
            ));
        }
        let users = (!users_from_env)
            .then(|| patch.get("allowedTailscaleUsers"))
            .flatten()
            .and_then(|value| value.as_array())
            .map(|list| {
                list.iter()
                    .filter_map(|value| value.as_str().map(|value| value.to_lowercase()))
                    .collect::<Vec<_>>()
            })
            .or_else(|| {
                config
                    .as_ref()
                    .and_then(|read| read.config.allowed_tailscale_users.clone())
            })
            .unwrap_or_default();
        if !users.is_empty() {
            let login = trusted
                .headers
                .get("tailscale-user-login")
                .and_then(|value| value.to_str().ok())
                .unwrap_or("")
                .to_lowercase();
            if !users.contains(&login) {
                return Some("your Tailscale login would no longer be an allowed user; that would lock this device out".to_string());
            }
        }
    }
    None
}

/// The JSON error body every failed route sends.
pub fn error_response(
    status: StatusCode,
    code: &'static str,
    message: &str,
    extra: Option<(&str, serde_json::Value)>,
) -> Response {
    let mut body = serde_json::Map::new();
    body.insert("error".to_string(), json!(message));
    body.insert("code".to_string(), json!(code));
    if let Some((name, value)) = extra {
        body.insert(name.to_string(), value);
    }
    (status, Json(serde_json::Value::Object(body))).into_response()
}

/// A body that must be a JSON object (every route's schema is one): an array, a
/// string, or a number is the 400 the TypeScript schema answers with.
pub(crate) async fn object_body(req: Request, limit: usize) -> Result<serde_json::Value, Response> {
    let body = read_json_body(req, limit).await?;
    if body.is_null() || body.is_object() {
        return Ok(body);
    }
    Err(error_response(
        StatusCode::BAD_REQUEST,
        "invalid_request",
        "Expected an object body",
        None,
    ))
}

/// A dynamic error code from an existing domain error. Owned answers avoid process-lifetime strings.
pub(crate) fn domain_error_response(status:StatusCode,code:String,message:&str)->Response {
    (status,Json(json!({"error":message,"code":code}))).into_response()
}

/// The stream heartbeat: `AWUI_HEARTBEAT_MS` when the launcher sets it, else 20 s.
fn heartbeat_ms() -> u64 {
    std::env::var("AWUI_HEARTBEAT_MS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|ms| *ms > 0)
        .unwrap_or(20_000)
}

/// Express's JSON parsers: only a JSON body is read, a malformed one is a 400, and
/// a body past the route's limit is a 413.
pub(crate) async fn read_json_body(req: Request, limit: usize) -> Result<serde_json::Value, Response> {
    let is_json = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|v| {
            v.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case("application/json")
        })
        .unwrap_or(false);
    if !is_json {
        return Ok(serde_json::Value::Null);
    }
    let bytes = match read_limited(req, limit).await {
        Ok(body) if body.oversized => return Err(too_large(false)),
        Ok(body) => body.bytes,
        Err(response) => return Err(response),
    };
    if bytes.is_empty() {
        return Ok(serde_json::Value::Null);
    }
    serde_json::from_slice(&bytes).map_err(|_| {
        error_response(
            StatusCode::BAD_REQUEST,
            "bad_request",
            "Malformed request",
            None,
        )
    })
}

/// The cookie-signing secret, created once with mode 0600 and reused (`loadOrCreateSecret`).
pub async fn load_or_create_secret(state_dir: &std::path::Path) -> std::io::Result<Vec<u8>> {
    tokio::fs::create_dir_all(state_dir).await?;
    awui_core::state::set_dir_private(state_dir).await;
    let file = state_dir.join("cookie-secret");
    if let Ok(text) = tokio::fs::read_to_string(&file).await {
        let trimmed = text.trim();
        if trimmed.len() == 64 && trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
            awui_core::state::set_file_private(&file).await;
            return decode_hex(trimmed);
        }
    }
    let secret: [u8; 32] = rand::random();
    let text: String = secret.iter().map(|b| format!("{b:02x}")).collect();
    awui_core::state::write_private(&file, text.as_bytes()).await?;
    Ok(secret.to_vec())
}

fn decode_hex(text: &str) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 2);
    for pair in text.as_bytes().chunks(2) {
        let pair = std::str::from_utf8(pair).map_err(std::io::Error::other)?;
        out.push(u8::from_str_radix(pair, 16).map_err(std::io::Error::other)?);
    }
    Ok(out)
}

/// The sign-in hash for `AUTH_USERNAME`/`AUTH_PASSWORD`, or the stored credentials file.
pub fn login_password(
    config: &ServerConfig,
    secret: &[u8],
) -> Result<Option<Arc<PasswordAuth>>, CredentialError> {
    match &config.login {
        Some(login) => {
            // Salt from the install secret: the same password keeps the same cookie
            // fingerprint, so a restart does not sign every device out.
            let salt = PasswordAuth::login_salt(secret, &login.username);
            Ok(Some(Arc::new(PasswordAuth::from_password_with_salt(
                &login.username,
                &login.password,
                salt,
            ))))
        }
        None => match load_credentials(&config.credentials_file) {
            Ok(creds) => Ok(Some(Arc::new(PasswordAuth::new(creds)?))),
            Err(error) => {
                let remote = config.host.is_lan() || !config.allowed_hosts.is_empty();
                if remote { Err(error) } else { Ok(None) }
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_paths_are_the_ones_a_harness_calls() {
        assert!(public_api_path("/api/health"));
        assert!(public_api_path("/api/login"));
        assert!(public_api_path("/api/hooks/abc"));
        assert!(!public_api_path("/api/bootstrap"));
        assert!(!public_api_path("/api/chats"));
    }

    #[test]
    fn a_terminal_exit_frame_carries_the_code_and_no_signal() {
        assert_eq!(
            terminal_exit_frame(Some(0)),
            "event: exit\ndata: {\"code\":0,\"signal\":null}\n\n"
        );
        assert_eq!(
            terminal_exit_frame(None),
            "event: exit\ndata: {\"code\":null,\"signal\":null}\n\n"
        );
    }

    /// The response task owns its receiver through this guard. If `Drop` asked the
    /// registry before releasing it, the count would include this viewer and the
    /// shell would never be closed: the final assertion is what catches that.
    #[test]
    fn a_viewer_guard_takes_its_shell_when_it_drops() {
        let terminals = Arc::new(Terminals::new());
        let directory = std::env::temp_dir().join(format!(
            "awui-viewer-guard-{}-{}",
            std::process::id(),
            rand::random::<u64>()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let shell = terminals
            .create("w", &directory, 80, 24)
            .expect("a PTY for this test");
        let id = shell.id.clone();
        let (_replay, receiver) = shell.subscribe_with_replay();
        let guard = TerminalViewer::new(Arc::clone(&terminals), id.clone(), receiver);
        drop(guard);
        assert!(
            terminals.get(&id).is_none(),
            "the last viewer's guard hangs the shell up"
        );
        let _ = std::fs::remove_dir_all(directory);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn checkout_reads_are_bounded_and_keep_the_shape() {
        let root = std::env::temp_dir().join(format!("awui-checkout-{}-{}", std::process::id(), rand::random::<u64>()));
        std::fs::create_dir(&root).unwrap();
        let git = std::process::Command::new("git").args(["-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null", "-c", "gc.auto=0", "init", "-q", "-b", "main"]).current_dir(&root).output().unwrap();
        assert!(git.status.success());
        let first = read_checkout(&root).await.unwrap();
        let second = read_checkout(&root).await.unwrap();
        assert_eq!(first, second);
        assert_eq!(first["branch"], "main");
        assert!(first["primary"].as_bool().unwrap());
        let projects = (0..24).map(|index| WorkspaceInfo { id: format!("w{index}"), path: root.to_string_lossy().to_string(), name: index.to_string(), direnv: None }).collect::<Vec<_>>();
        let running = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let peak = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let maximum = peak.clone();
        let result = bounded_checkouts(&projects, move |_| {
            let running = running.clone();
            let maximum = maximum.clone();
            async move {
                let concurrent = running.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                maximum.fetch_max(concurrent, std::sync::atomic::Ordering::SeqCst);
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                running.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                Some(json!({ "repo": "one", "branch": "main", "primary": true }))
            }
        }).await;
        assert_eq!(result.as_object().unwrap().len(), projects.len());
        assert!(peak.load(std::sync::atomic::Ordering::SeqCst) <= CHECKOUT_FANOUT);
        assert!(peak.load(std::sync::atomic::Ordering::SeqCst) > 1);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn a_checkout_past_its_minute_is_still_shown_while_it_is_reread() {
        let entry = CheckoutEntry { root: std::path::PathBuf::from("/x"), id: awui_core::workspaces::workspace_id(std::path::Path::new("/x")), entry: Default::default(), load: Default::default() };
        let long_ago = std::time::Instant::now().checked_sub(std::time::Duration::from_secs(45)).unwrap();
        *entry.entry.lock().await = Some(CachedCheckout { at: long_ago, value: Some(json!("main")) });
        assert_eq!(kept_checkout(&entry, CHECKOUT_TTL).await, None);
        assert_eq!(kept_checkout(&entry, CHECKOUT_STALE).await, Some(Some(json!("main"))));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn checkout_misses_share_one_cached_load() {
        let root = std::env::temp_dir().join(format!("awui-checkout-one-{}-{}", std::process::id(), rand::random::<u64>()));
        let id = awui_core::workspaces::workspace_id(&root);
        let entry = std::sync::Arc::new(CheckoutEntry { root, id, entry: tokio::sync::Mutex::new(None), load: tokio::sync::Mutex::new(()) });
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = tokio::sync::oneshot::channel();
        let loading = entry.clone();
        let counter = calls.clone();
        let task = tokio::spawn(async move {
            fresh_checkout(&loading, |_| async move {
                counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                started_tx.send(()).unwrap();
                release_rx.await.unwrap();
                Some(json!({ "repo": "one", "branch": "main", "primary": true }))
            }).await.unwrap()
        });
        started_rx.await.unwrap();
        let others = (0..4).map(|_| {
            let entry = entry.clone();
            tokio::spawn(async move { fresh_checkout(&entry, |_| async { panic!("a warm wait must not reread") }).await.unwrap() })
        }).collect::<Vec<_>>();
        release_tx.send(()).unwrap();
        let expected = task.await.unwrap();
        for result in others {
            assert_eq!(result.await.unwrap(), expected);
        }
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    }
}

fn epoch_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// One side chat as its parent's rail and its own pane read it, from the live chat when open.
fn side_summary_of(state: &AppState, record: &crate::side_chats::SideChatRecord) -> Value {
    let live = state
        .chats()
        .list()
        .into_iter()
        .find(|chat| chat.side_id().as_deref() == Some(record.id.as_str()));
    let Some(chat) = live else {
        return state.side_chats().summary(record, None);
    };
    let pending = chat.pending_requests().len();
    let status = if pending > 0 {
        "needs_attention"
    } else {
        match chat.status() {
            status if status.is_busy() => "running",
            awui_harness::chats::Status::Error => "error",
            _ => "done",
        }
    };
    let title = if chat.title().is_empty() { record.title.clone() } else { chat.title() };
    let tool = chat.with_items(|items| items.iter().any(|item| item.get("kind").and_then(Value::as_str) == Some("tool")));
    let mut out = state.side_chats().summary(record, Some(&chat.chat_id));
    out["status"] = json!(status);
    out["title"] = json!(title);
    out["toolActivity"] = json!(tool && !record.read_only);
    out["sessionId"] = chat.session_id().map(Value::from).unwrap_or(Value::Null);
    let _ = state.side_chats().note(
        &record.id,
        crate::side_chats::SideNote { status: Some(status), title: Some(&title), tool_activity: Some(tool && !record.read_only), interrupted: Some(false) },
    );
    out
}

/// A parent's side chats, newest use first, as its panel lists them.
fn side_list_of(state: &AppState, parent_session_id: &str) -> Value {
    Value::Array(state.side_chats().of(parent_session_id).iter().map(|record| side_summary_of(state, record)).collect())
}

/// Tell every live parent of this native session what its children look like now.
fn refresh_side_chats(state: &AppState, parent_session_id: &str) {
    let list = side_list_of(state, parent_session_id);
    for chat in state.chats().list() {
        if chat.side_id().is_none() && chat.session_id().as_deref() == Some(parent_session_id) && chat.side_chats_json() != list {
            chat.set_side_chats(list.clone());
            chat.announce_side_chats();
        }
    }
}

/// The live child of one side record, when it is open here.
fn live_side(state: &AppState, side_id: &str) -> Option<Arc<awui_harness::chats::Chat>> {
    state.chats().list().into_iter().find(|chat| chat.side_id().as_deref() == Some(side_id))
}

/// Open (or resume) one recorded side chat: the child chat its pane shows.
async fn resume_side(state: &AppState, record: &crate::side_chats::SideChatRecord) -> Result<Arc<awui_harness::chats::Chat>, Response> {
    if let Some(chat) = live_side(state, &record.id) {
        return Ok(chat);
    }
    let Some(adapter) = state.adapter_for(&record.harness_id) else {
        return Err(error_response(StatusCode::NOT_FOUND, "unknown_harness", "The side chat's harness is not available", None));
    };
    let workspace = match state.workspaces().get(&record.workspace_id).await {
        Ok(workspace) => workspace,
        Err(error) => return Err(workspace_refusal(error)),
    };
    if record.read_only&&!adapter.capabilities().supports_read_only_open {return Err(error_response(StatusCode::CONFLICT,"side_read_only_unavailable",&format!("{} can no longer open a session read-only, so this side chat cannot be reopened safely",adapter.display_name()),None));}
    let prefix = format!("{}:", record.harness_id);
    let Some(native) = record.session_id.strip_prefix(&prefix) else{return Err(error_response(StatusCode::CONFLICT,"side_not_found","That side chat has no saved session to open",None));};
    let chat = if record.session_id.is_empty() {
        state.chats().create_side_read_only(adapter.as_ref(), workspace, None, Vec::new())
    } else {
        let Some(history) = read_history(&adapter, &workspace.path, native).await else {
            return Err(error_response(StatusCode::INTERNAL_SERVER_ERROR, "history_failed", "This side chat's transcript could not be read", None));
        };
        let options = awui_harness::chats::Chats::side_options(adapter.as_ref());
        state.chats().attach_or_create(adapter.as_ref(), workspace, native, history, Some(options)).0
    };
    chat.attach_side(awui_harness::chats::SideMeta {
        id: record.id.clone(),
        parent_session_id: record.parent_session_id.clone(),
        read_only: record.read_only,
        context_mode: record.context_mode.clone(),
        anchor_turn: record.anchor_turn,
        through_turn: record.through_turn,
        inherited_turns: record.inherited_turns,
        created_at: record.created_at,
    });
    if let Some(session) = chat.session_id()
        && state.side_chats().assign_session(&record.id, &session)
    {
        state.invalidate_sessions();
    }
    Ok(chat)
}

/// `GET /api/chats/{id}/side`: this chat's side chats, newest use first (never resumes one).
async fn list_side_chats(State(state): State<AppState>, axum::extract::Path(id): axum::extract::Path<String>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let chat = match chat_or_404(&state, &id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    let list = if chat.side_id().is_some() {
        Value::Array(Vec::new())
    } else {
        chat.session_id().map(|session| side_list_of(&state, &session)).unwrap_or_else(|| Value::Array(Vec::new()))
    };
    Json(json!({ "sideChats": list })).into_response()
}

/// `POST /api/chats/{id}/side {question?, turn?, sideId?, harnessId?, model?, thinkingLevel?, images?, attachments?}`: ask
/// beside this chat, or reopen one. A new question may name who answers it (anything unnamed is the parent's own) and
/// carry what a message carries.
async fn open_side_chat(State(state): State<AppState>, axum::extract::Path(id): axum::extract::Path<String>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let chat = match chat_or_404(&state, &id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    if chat.side_id().is_some() {
        return error_response(StatusCode::CONFLICT, "side_nested", "Side chats cannot start inside a side chat.", None);
    }
    // A question's images travel in the body, so the limit is a message's.
    let body = match object_body(req, MAX_MESSAGE_BODY).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let question = body.get("question").and_then(Value::as_str).filter(|text| !text.trim().is_empty());
    let side_id = body.get("sideId").and_then(Value::as_str).filter(|text| !text.is_empty());
    let turn = body.get("turn").and_then(Value::as_i64);
    for (key, most) in [("harnessId", 64), ("model", 512), ("thinkingLevel", 64)] {
        if body.get(key).is_some_and(|value| !value.as_str().is_some_and(|text| (key == "thinkingLevel" || !text.is_empty()) && text.encode_utf16().count() <= most)) {
            return error_response(StatusCode::BAD_REQUEST, "invalid_request", &format!("{key}: must be 1 to {most} characters"), None);
        }
    }
    let pick = |key: &str| body.get(key).and_then(Value::as_str).map(str::to_string);
    let (picked_harness, picked_model, picked_level) = (pick("harnessId"), pick("model"), pick("thinkingLevel"));
    if question.is_none() {
        if picked_harness.is_some() || picked_model.is_some() || picked_level.is_some() {
            return error_response(StatusCode::BAD_REQUEST, "bad_side_body", "A harness, model or level goes with a new question", None);
        }
        if body.get("images").is_some() || body.get("attachments").is_some() {
            return error_response(StatusCode::BAD_REQUEST, "bad_side_body", "An attachment goes with a new question", None);
        }
        if turn.is_some() {
            return error_response(StatusCode::BAD_REQUEST, "bad_side_body", "A turn needs a question: ask one, or name the side chat to open", None);
        }
        let Some(parent_session) = chat.session_id() else {
            return error_response(StatusCode::CONFLICT, "parent_not_saved", "Try again when the parent session is ready.", None);
        };
        let record = side_id
            .and_then(|side| state.side_chats().get(side))
            .or_else(|| state.side_chats().of(&parent_session).into_iter().next());
        let Some(record) = record.filter(|record| record.parent_session_id == parent_session) else {
            return error_response(
                StatusCode::NOT_FOUND,
                if side_id.is_some() { "side_not_found" } else { "no_side_thread" },
                if side_id.is_some() { "That side chat is not one of this chat's" } else { "No side chat yet. Ask one with /btw <question>." },
                None,
            );
        };
        let child = match resume_side(&state, &record).await {
            Ok(child) => child,
            Err(response) => return response,
        };
        state.side_chats().opened(&record.id);
        refresh_side_chats(&state, &parent_session);
        let summary = side_summary_of(&state, &state.side_chats().get(&record.id).unwrap_or(record.clone()));
        return Json(json!({ "snapshot": child.snapshot_json(), "readOnly": record.read_only, "side": summary, "reused": true })).into_response();
    }
    if side_id.is_some() {
        return error_response(StatusCode::BAD_REQUEST, "bad_side_body", "Ask a question, or open a side chat by its id, not both", None);
    }
    let turns=user_turns(&chat);
    if turns==0{return error_response(StatusCode::BAD_REQUEST,"no_turn","Send a message first.",None);}
    if turn.is_some_and(|turn|turn>turns as i64){return error_response(StatusCode::BAD_REQUEST,"no_turn",&format!("This chat has {turns} turn{}",if turns==1{""}else{"s"}),None);}
    let Some(parent_session) = chat.session_id() else {
        return error_response(StatusCode::CONFLICT, "parent_not_saved", "Try again when the parent session is ready.", None);
    };
    if let Some(problem) = state.side_chats().limit_problem(&parent_session) {
        let message = if problem == "parent" { "This chat already has its newest side chats; discard one to ask another" } else { "The server holds its newest side chats; discard one to ask another" };
        return error_response(StatusCode::CONFLICT, "side_limit", message, None);
    }
    let Some(parent_adapter) = state.adapter_for(&chat.harness_id) else {
        return error_response(StatusCode::NOT_FOUND, "unknown_harness", "The chat's harness is not available", None);
    };
    let workspace = match state.workspaces().get(&chat.workspace.id).await {
        Ok(workspace) => workspace,
        Err(error) => return workspace_refusal(error),
    };
    let foreign = picked_harness.filter(|harness| *harness != chat.harness_id);
    let adapter = match &foreign {
        Some(harness) => match crate::session_discovery::available_adapter(&state, harness).await {
            Ok(adapter) => adapter,
            Err(response) => return response,
        },
        None => parent_adapter.clone(),
    };
    let foreign = foreign.is_some();
    if foreign && let Some(problem) = crate::session_discovery::workspace_problem(&state, adapter.as_ref(), &workspace.path) {
        return error_response(StatusCode::UNPROCESSABLE_ENTITY, "workspace_unsupported", &problem, None);
    }
    if picked_model.is_some() && !adapter.capabilities().supports_model_selection {
        return error_response(StatusCode::BAD_REQUEST, "unsupported", &format!("{} does not let a model be chosen", adapter.display_name()), None);
    }
    if picked_level.is_some() && !adapter.capabilities().supports_thinking_level {
        return error_response(StatusCode::BAD_REQUEST, "unsupported", &format!("{} has no thinking levels", adapter.display_name()), None);
    }
    let question_text = question.unwrap_or("").trim().to_string();
    if question_text.encode_utf16().count() > 2000 {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "question: must be at most 2000 characters", None);
    }
    // Refused before anything is created: a bad picture or a paste that is gone asks nothing. The pastes are this chat's.
    let images = match attached_images(&body) {
        Ok(images) => images,
        Err(response) => return response,
    };
    let asked = match crate::paste_store::check_images(&images).and_then(|()| crate::paste_store::name_pastes(&chat.chat_id, body.get("attachments"), &question_text)) {
        Ok(asked) => asked,
        Err(error) => return paste_refusal(error),
    };
    let read_only = adapter.capabilities().supports_read_only_open;
    let created_at = epoch_ms();
    let record_id = awui_harness::chats::uuid_v4();
    let parent_native=parent_session.strip_prefix(&format!("{}:",chat.harness_id)).unwrap_or("").to_string();
    let mut through_turn=turn.unwrap_or(turns as i64);
    let mut cut = chat.with_items(|items| items.to_vec());
    if let Some(wanted)=turn{
        let mut seen=0;
        let end=cut.iter().position(|item|{if item.get("kind").and_then(Value::as_str)==Some("user")&&item.get("command").and_then(Value::as_bool)!=Some(true){seen+=1;seen==wanted+1}else{false}}).unwrap_or(cut.len());
        cut.truncate(end);
        through_turn=wanted;
    }else if !matches!(chat.status(),awui_harness::chats::Status::Idle|awui_harness::chats::Status::Error){
        let last=cut.iter().rposition(|item|item.get("kind").and_then(Value::as_str)==Some("user"));
        if let Some(last)=last {cut.truncate(last);through_turn=turns.saturating_sub(1) as i64;}
    }
    if through_turn==0{return error_response(StatusCode::BAD_REQUEST,"no_turn","That turn has nothing to ask about",None);}
    let seed=awui_harness::handoff::seed_with_same_harness(&cut,Some(chat.title()),chat.snapshot().get("todos").and_then(Value::as_array).cloned().unwrap_or_default(),None,None,false,!foreign);
    let busy=!matches!(chat.status(),awui_harness::chats::Status::Idle|awui_harness::chats::Status::Error);
    let mode=if !foreign&&adapter.capabilities().supports_fork&&!busy&&!parent_native.is_empty(){"fork"}else if adapter.capabilities().supports_handoff&&!seed.is_empty(){"seed"}else{"brief"};

    let mut actual_mode=mode;
    let mut child=None;
    let mut failure=String::new();
    for (attempt,context_mode) in [mode,if mode=="fork"{"seed"}else{"brief"},"brief"].into_iter().enumerate(){
        if attempt>0&&context_mode==mode{continue;}
        if context_mode=="seed"&&!adapter.capabilities().supports_handoff{continue;}
        let native=if context_mode=="fork"{
            match adapter.fork_session(std::path::Path::new(&workspace.path),&parent_native,through_turn as u32){Ok(native)=>native,Err(error)=>{failure=error;continue;}}
        }else if context_mode=="seed"{
            match adapter.seed_session(std::path::Path::new(&workspace.path),&seed){Ok(native)=>native,Err(error)=>{failure=error;continue;}}
        }else{String::new()};
        let candidate=if native.is_empty(){state.chats().create_side_read_only(adapter.as_ref(),workspace.clone(),None,Vec::new())}else{state.chats().create_seeded(adapter.as_ref(),workspace.clone(),&native,true)};
        actual_mode=context_mode;
        child=Some(candidate);
        break;
    }
    let Some(child)=child else{return error_response(StatusCode::BAD_GATEWAY,"side_start_failed",&format!("{} could not start a side chat: {failure}",adapter.display_name()),None)};

    // What it opened on, before its own first prompt: a seed keeps only some of the parent's turns, so only the chat can count them.
    let inherited_turns=Some(user_turns(&child) as i64);
    child.attach_side(awui_harness::chats::SideMeta {
        id: record_id.clone(),parent_session_id:parent_session.clone(),read_only,context_mode:actual_mode.to_string(),anchor_turn:turn,through_turn,inherited_turns,created_at,
    });
    let record = crate::side_chats::SideChatRecord {
        id: record_id.clone(),parent_session_id:parent_session.clone(),parent_workspace_id:chat.workspace.id.clone(),session_id:child.session_id().unwrap_or_default(),harness_id:adapter.id().to_string(),workspace_id:chat.workspace.id.clone(),title:question_text.chars().take(80).collect(),anchor_turn:turn,through_turn,inherited_turns,context_mode:actual_mode.to_string(),read_only,tool_activity:false,last_status:"running".into(),interrupted:false,created_at,updated_at:created_at,last_opened_at:created_at,
    };
    state.side_chats().add(record.clone());
    state.invalidate_sessions();
    // Another harness knows none of the parent's names, and a picked model brings its own level.
    let config=chat.config_json();let capabilities=adapter.capabilities();let mut patch=serde_json::Map::new();
    let copied=|key:&str|config.get(key).filter(|_|!foreign).cloned();
    if capabilities.supports_model_selection && picked_model.is_none() && let Some(value)=copied("model"){patch.insert("model".into(),value);}
    if capabilities.supports_thinking_level && picked_model.is_none() && picked_level.is_none() && let Some(value)=copied("thinkingLevel"){patch.insert("thinkingLevel".into(),value);}
    if capabilities.supports_agent_selection && let Some(value)=copied("agent"){patch.insert("agent".into(),value);}
    if !patch.is_empty()||picked_model.is_some()||picked_level.is_some()||!images.is_empty(){child.opened(OPEN_WAIT).await;}
    if !patch.is_empty(){let _=child.set_config(&Value::Object(patch));}
    // The person's own pick goes before the question: a refusal is theirs to see, never an answer from another model.
    // One at a time: a level belongs to the model it is set on.
    for (key,value) in [("model",picked_model),("thinkingLevel",picked_level)] {
        let Some(value)=value else{continue};
        if child.set_config(&json!({key:value})).is_err() {
            discard_record(&state,&record);
            return error_response(StatusCode::UNPROCESSABLE_ENTITY,"side_config_rejected",&format!("{} refused that choice: {value}",adapter.display_name()),None);
        }
    }
    let actual_mode=child.side_meta().map(|meta|meta.context_mode).unwrap_or_else(||actual_mode.to_string());
    let digest=if busy&&turn.is_none(){chat.with_items(|items|awui_harness::handoff::side_digest(items.get(cut.len()..).unwrap_or_default(),parent_adapter.display_name()))}else{None};
    let prompt=match (actual_mode.as_str(),&digest){
        ("brief",_)=>awui_harness::handoff::side_brief(&seed,parent_adapter.display_name(),&chat.workspace.name,&asked,digest.as_deref()),
        // The seed carries the settled turns; the question comes with the run in progress when there is one.
        ("seed",Some(digest))=>format!("{digest}\n\n{asked}"),
        _=>asked,
    };
    if images.is_empty() {
        child.send(&prompt);
    } else {
        match crate::paste_store::prepare_images(&child.chat_id,&prompt,&images,&child.config_json()) {
            Ok((prompt,images))=>child.send_with_images(&prompt,images),
            Err(error)=>{
                discard_record(&state,&record);
                return paste_refusal(error);
            }
        }
    }
    let _ = child.rename(&record.title);
    refresh_side_chats(&state, &parent_session);
    let summary = side_summary_of(&state, &state.side_chats().get(&record_id).unwrap_or(record));
    (StatusCode::CREATED, Json(json!({ "snapshot": child.snapshot_json(), "readOnly": read_only, "side": summary, "reused": false }))).into_response()
}

/// The prompts a chat holds as turns: a command the harness answered itself is none.
fn user_turns(chat: &awui_harness::chats::Chat) -> usize {
    chat.with_items(|items| items.iter().filter(|item| item.get("kind").and_then(Value::as_str) == Some("user") && item.get("command").and_then(Value::as_bool) != Some(true)).count())
}

/// Discard one record: close its writer, hide its native session, and tell the parent's viewers.
fn discard_record(state: &AppState, record: &crate::side_chats::SideChatRecord) {
    if let Some(child) = live_side(state, &record.id) {
        child.dispose("Side chat discarded");
        state.chats().remove(&child.chat_id);
    }
    state.side_chats().discard(&record.id);
    state.invalidate_sessions();
    refresh_side_chats(state, &record.parent_session_id);
}

/// `DELETE /api/chats/{id}/side/{sideId}`: discard one of this chat's side chats.
async fn discard_side_chat(State(state): State<AppState>, axum::extract::Path((id, side_id)): axum::extract::Path<(String, String)>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let chat = match chat_or_404(&state, &id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    if chat.side_id().is_some() {
        return error_response(StatusCode::CONFLICT, "side_chat_action", "Not available in a side chat.", None);
    }
    let Some(record) = state.side_chats().get(&side_id) else {
        return error_response(StatusCode::NOT_FOUND, "side_not_found", "That side chat is not one of this chat's", None);
    };
    if chat.session_id().as_deref() != Some(record.parent_session_id.as_str()) {
        return error_response(StatusCode::NOT_FOUND, "side_not_found", "That side chat is not one of this chat's", None);
    }
    discard_record(&state, &record);
    Json(json!({ "discarded": true })).into_response()
}

/// `DELETE /api/chats/{id}/side`: a side chat discarding itself.
async fn discard_side_self(State(state): State<AppState>, axum::extract::Path(id): axum::extract::Path<String>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let chat = match chat_or_404(&state, &id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    let Some(side_id) = chat.side_id() else {
        return error_response(StatusCode::BAD_REQUEST, "not_a_side_chat", "This chat is not a side chat; discard one from the chat it belongs to", None);
    };
    let Some(record) = state.side_chats().get(&side_id) else {
        return error_response(StatusCode::BAD_REQUEST, "not_a_side_chat", "This chat is not a side chat; discard one from the chat it belongs to", None);
    };
    discard_record(&state, &record);
    Json(json!({ "discarded": true })).into_response()
}

// ---- board turns -------------------------------------------------------------------------

fn room_turn_view(id: &str, text: &str, mentions: &[String], direct: &[String], state: &str) -> Value {
    json!({
        "id": id,
        "state": state,
        "text": text,
        "mentions": mentions,
        "directMemberIds": direct,
        "queuedAt": now_ms(),
        "startedAt": if state == "queued" { Value::Null } else { json!(now_ms()) },
        "endedAt": Value::Null,
        "invocationCount": 0,
        "consultCount": 0,
    })
}

/// `POST /api/rooms/{id}/messages { text, mentions, clientId }`: the turn runs asynchronously.
async fn post_room_message(State(state): State<AppState>, axum::extract::Path(id): axum::extract::Path<String>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "boards.manage") {
        return refusal;
    }
    let body = match object_body(req, 256 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(room) = state.boards().room(&id) else {
        return error_response(StatusCode::NOT_FOUND, "no_room", "No such room", None);
    };
    let Some(text) = body.get("text").and_then(Value::as_str).map(str::trim).filter(|text| !text.is_empty()) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "text: must not be empty", None);
    };
    if text.chars().count() > 100_000 {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "text: is too long", None);
    }
    let client=body.get("clientId").and_then(Value::as_str);
    if client.is_some_and(|id|id.is_empty()||id.len()>128){return error_response(StatusCode::BAD_REQUEST,"invalid_request","clientId is 1-128 characters",None);}
    if let Some(client)=client
        && let Some(original)=state.boards().client_retry(&id,client) {
        let queued=if original["state"]=="queued"{state.boards().queue_of(&id)}else{Vec::new()};
        return (StatusCode::ACCEPTED,Json(json!({"turn":original,"queued":queued}))).into_response();
    }
    let mentions: Vec<String> = body.get("mentions").and_then(Value::as_array).map(|list| list.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
    if room.archived {
        return error_response(StatusCode::CONFLICT, "room_archived", "This room is archived; its transcript stays readable", None);
    }
    let mut unique=std::collections::BTreeSet::new();
    if mentions.iter().any(|id|!unique.insert(id.clone())){return error_response(StatusCode::BAD_REQUEST,"duplicate_mentions","A bot can be addressed only once",None);}
    if mentions.len()>room.budgets.max_direct_responders{return error_response(StatusCode::BAD_REQUEST,"too_many_mentions",format!("This room runs at most {} bots per turn",room.budgets.max_direct_responders).as_str(),None);}
    if mentions.iter().any(|id|!room.members.iter().any(|member|member.id==*id||member.handle==*id)){return error_response(StatusCode::BAD_REQUEST,"unknown_member","A mentioned bot is not a member of this room",None);}
    if let Some(member)=room.members.iter().find(|member|!member.enabled&&(mentions.contains(&member.id)||mentions.contains(&member.handle))){return error_response(StatusCode::BAD_REQUEST,"disabled_member",format!("@{} is disabled",member.handle).as_str(),None);}
    // The address list is in rank order; with no mention, the eligible lead answers.
    let mut direct: Vec<(i64, String)> = room
        .members
        .iter()
        .filter(|member| mentions.contains(&member.id) || mentions.contains(&member.handle))
        .map(|member| (member.rank, member.id.clone()))
        .collect();
    if direct.is_empty() {
        let lead = room.lead_member_id.as_ref().and_then(|id|room.members.iter().find(|member|member.id==*id&&member.enabled&&member.can_lead));
        if let Some(lead) = lead {
            direct.push((lead.rank, lead.id.clone()));
        }
    }
    direct.sort_by_key(|(rank, _)| *rank);
    let direct: Vec<String> = direct.into_iter().map(|(_, id)| id).collect();
    if direct.is_empty() {
        return error_response(StatusCode::CONFLICT, "no_lead", "This room has no enabled lead: pick one before sending", None);
    }
    let turn_id = awui_harness::chats::uuid_v4();
    let mut turn = room_turn_view(&turn_id, text, &mentions, &direct, "queued");
    if let Some(client)=client {turn["clientId"]=json!(client);}
    if let Err(error)=state.boards().check_turn_budgets(&id,&direct) {
        return error_response(StatusCode::from_u16(error.status).unwrap_or(StatusCode::TOO_MANY_REQUESTS),error.code,&error.message,None);
    }
    if let Err(error)=state.boards().try_append_records(&id,vec![json!({"kind":"user","id":format!("user-{turn_id}"),"turnId":turn_id,"text":text,"mentions":direct})]){
        return error_response(StatusCode::INTERNAL_SERVER_ERROR,error.code,&error.message,None);
    }
    let (start,queued) = match state.boards().queue_or_start(&id,turn.clone()) {
        Ok(value)=>value,
        Err(error)=>return error_response(StatusCode::from_u16(error.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),error.code,&error.message,None),
    };
    // A turn event names the room's active turn: this one's comes when it starts (`Manager::drive`), never while it queues.
    if !start {
        state.boards().emit_room(&id, json!({ "type": "queue", "queued": queued }));
        return (StatusCode::ACCEPTED, Json(json!({ "turn": turn, "queued": queued }))).into_response();
    }
    let runner = state.clone();
    let room_id = id.clone();
    let started_turn = turn.clone();
    tokio::spawn(async move { crate::boards::manager::Manager::drive(runner,room_id,started_turn).await });
    (StatusCode::ACCEPTED, Json(json!({ "turn": turn, "queued": [] }))).into_response()
}

/// Routine work uses the same room-turn inbox: a validated lead turn is either
/// enqueued behind an active one or started on the existing Board serial scheduler.
pub(crate) async fn post_room_turn(state:&AppState,id:&str,text:&str,direct_member_id:&str,turn_id:&str)->Result<(),axum::response::Response>{
    let direct=vec![direct_member_id.to_string()];
    if text.trim().is_empty()||text.chars().count()>100_000{return Err(error_response(StatusCode::BAD_REQUEST,"invalid_request","text: must not be empty",None))}
    let turn=room_turn_view(turn_id,text,&[],&direct,"queued");
    if let Err(error)=state.boards().check_turn_budgets(id,&direct){
        return Err(error_response(StatusCode::from_u16(error.status).unwrap_or(StatusCode::TOO_MANY_REQUESTS),error.code,&error.message,None))
    }
    if let Err(error)=state.boards().try_append_records(id,vec![json!({"kind":"user","id":format!("user-{turn_id}"),"turnId":turn_id,"text":text,"mentions":direct})]){
        return Err(error_response(StatusCode::INTERNAL_SERVER_ERROR,error.code,&error.message,None))
    }
    let (start,queued)=match state.boards().queue_or_start(id,turn.clone()){
        Ok(value)=>value,
        Err(error)=>return Err(error_response(StatusCode::from_u16(error.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),error.code,&error.message,None)),
    };
    if !start{
        state.boards().emit_room(id,json!({"type":"queue","queued":queued}));
        return Ok(())
    }
    let runner=state.clone();
    let room_id=id.to_string();
    tokio::spawn(async move{crate::boards::manager::Manager::drive(runner,room_id,turn).await});
    Ok(())
}
/// `POST /api/rooms/{id}/requests/{requestId}`: the person answers a bot's approval in its room.
async fn answer_room_request(State(state): State<AppState>, axum::extract::Path((id, request_id)): axum::extract::Path<(String, String)>, req: Request) -> Response {
    let trusted = trusted_of(&req);
    if let Some(refusal) = require_grant(&state, trusted.as_ref(), "chat.approve") {
        return refusal;
    }
    let body = match object_body(req, 256 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(answer) = body.get("answer").filter(|answer| answer.is_object()).cloned() else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "An answer needs an \"answer\" object", None);
    };
    let denial = body.get("denialReason").and_then(Value::as_str).map(str::to_string);
    let (invocation, native) = request_id.split_once(':').unwrap_or(("", request_id.as_str()));
    let (_, _, _, pending, _) = state.boards().runtime_of(&id);
    let Some(row) = pending.iter().find(|row| row.get("id").and_then(Value::as_str) == Some(request_id.as_str())) else {
        return error_response(StatusCode::CONFLICT, "request_resolved", "This request was already answered or cancelled", None);
    };
    let row_invocation = row.get("invocationId").and_then(Value::as_str).unwrap_or("");
    if row_invocation != invocation {
        return error_response(StatusCode::CONFLICT, "request_resolved", "This request was already answered or cancelled", None);
    }
    // The invocation prefix selects this membership's chat. Chat itself uses the native id.
    let Some(chat) = state.boards().session_for_request(&request_id) else {
        return error_response(StatusCode::CONFLICT, "request_resolved", "This request was already answered or cancelled", None);
    };
    match chat.answer(native, answer, denial.as_deref()) {
        Ok(outcome) => {
            if outcome!="Already resolved" {
                state.boards().remove_pending(&id, &request_id, &outcome);
                let (_,active,_,pending,_)=state.boards().runtime_of(&id);
                if pending.is_empty()
                    && let Some(mut turn)=active
                    && turn["state"]=="waiting_for_user" {turn["state"]=json!("running");state.boards().emit_turn(&id,turn);}
            }
            Json(json!({ "ok": true, "outcome": outcome })).into_response()
        }
        Err((status, code, message)) => error_response(StatusCode::from_u16(status).unwrap_or(StatusCode::CONFLICT), code, message, None),
    }
}

/// The document a `form` request is answered in (`src/shared/interaction-form.ts`): the
/// harness's own markup in an opaque-origin frame, plus the one script its nonce permits. The
/// script collects the controls as an HTML form submits them, adds the free-text Other row a
/// choice group gets, and posts the data to the parent with the channel its URL carried.
fn interaction_form_document(html: &str, nonce: &str) -> String {
    format!(
        r#"<!doctype html><html><head><meta charset="utf-8">
<style nonce="{nonce}">
:root{{color-scheme:dark}}html,body{{margin:0;padding:0}}
body{{background:#15171c;color:#e6e8ee;font-family:system-ui,-apple-system,"Segoe UI",sans-serif;font-size:14px;line-height:1.45;padding:10px 12px 12px}}
form{{display:flex;flex-direction:column;gap:8px}}p{{margin:0 0 6px}}
fieldset{{margin:8px 0;padding:8px 10px;border:1px solid #343a46;border-radius:8px}}legend{{padding:0 4px;color:#b5bac7;font-weight:600}}
label{{display:flex;align-items:flex-start;gap:7px;margin:3px 0;cursor:pointer}}
input:not([type=radio]):not([type=checkbox]),select,textarea{{background:#1d2027;color:#e6e8ee;border:1px solid #343a46;border-radius:6px;padding:5px 8px;font:inherit;max-width:100%}}
.awui-other{{display:flex;align-items:center;gap:8px;margin:2px 0 6px 22px;color:#b5bac7}}.awui-other input{{flex:1}}
.awui-actions{{display:flex;align-items:center;justify-content:flex-end;gap:8px;margin-top:10px;padding-top:8px;border-top:1px solid #343a46}}
.awui-actions button{{border:1px solid #343a46;border-radius:6px;padding:6px 14px;font:inherit;font-weight:600;cursor:pointer;background:#242832;color:#e6e8ee}}
.awui-actions button[type=submit]{{background:#5b8cff;border-color:#5b8cff;color:#fff}}
code{{font-family:ui-monospace,SFMono-Regular,Menlo,monospace}}
</style></head><body>
{html}
<script nonce="{nonce}">
(function(){{
var CHANNEL=(function(){{var m=/[#&]awui-channel=([0-9a-f]{{32}})/.exec(location.hash);return m?m[1]:"";}})();
var SUBMIT="awui-interaction-form/submit",CANCEL="awui-interaction-form/cancel",HEIGHT="awui-interaction-form/height";
function post(m){{try{{m.channel=CHANNEL;parent.postMessage(m,"*");}}catch(e){{}}}}
function report(){{var b=document.body,h=document.documentElement;var n=Math.ceil(Math.max(b?b.scrollHeight:0,h?h.scrollHeight:0));if(n>0)post({{method:HEIGHT,height:n}});}}
if(typeof ResizeObserver!=="undefined")new ResizeObserver(report).observe(document.documentElement);
window.addEventListener("load",report);report();
function start(){{
var form=document.querySelector("form");if(!form)return;
var controls=[],byName=new Map(),others=new Map();
function collect(){{controls=[];byName=new Map();for(var i=0;i<form.elements.length;i++){{var el=form.elements[i];if(!el.name||el.disabled)continue;var tag=el.tagName;if(tag!=="INPUT"&&tag!=="SELECT"&&tag!=="TEXTAREA")continue;if(tag==="INPUT"&&/^(button|submit|reset|image|file)$/i.test(el.type))continue;controls.push(el);var list=byName.get(el.name);if(!list){{list=[];byName.set(el.name,list);}}list.push(el);}}}}
function labelText(el){{var l=el.closest&&el.closest("label");var t=l?l.textContent:(el.getAttribute("aria-label")||"");return (t||"").replace(/\s+/g," ").trim();}}
function addOthers(){{
byName.forEach(function(list,name){{var first=list[0];if(first.tagName!=="INPUT")return;var choice=first.type==="radio"||first.type==="checkbox";if(!choice||list.length<2)return;if(list.some(function(el){{return /^\s*other\b/i.test(labelText(el));}}))return;
var wrap=document.createElement("div");wrap.className="awui-other";var label=document.createElement("label");var input=document.createElement("input");input.type="text";input.placeholder="Other (type your own)";input.setAttribute("aria-label","Other answer for "+name);
label.appendChild(document.createTextNode("Other"));label.appendChild(input);wrap.appendChild(label);
var last=list[list.length-1];var anchor=last.closest&&last.closest("label")||last;(anchor.parentNode||form).insertBefore(wrap,anchor.nextSibling);others.set(name,input);}});
}}
function numeric(el){{return el.tagName==="INPUT"&&(el.type==="number"||el.type==="range");}}
function textValue(el){{var t=el.value==null?"":String(el.value);if(numeric(el)&&t.trim()!==""){{var n=Number(t);if(Number.isFinite(n))return n;}}return t;}}
function buildData(){{
var data=Object.create(null);controls.forEach(function(el){{if(el.type==="hidden")data[el.name]=el.value;}});
byName.forEach(function(list,name){{var first=list[0];if(first.type==="hidden")return;
if(first.tagName==="SELECT"){{var s=[];for(var i=0;i<first.selectedOptions.length;i++)s.push(first.selectedOptions[i].value);data[name]=first.multiple&&first.options.length>1?s:(s.length?s[0]:"");return;}}
if(first.tagName==="TEXTAREA"||(first.tagName==="INPUT"&&first.type!=="radio"&&first.type!=="checkbox")){{data[name]=textValue(first);return;}}
var other=others.get(name);var typed=other?other.value.trim():"";
if(first.type==="radio"){{if(typed!==""){{data[name]=typed;return;}}var c=list.find(function(el){{return el.checked;}});if(c)data[name]=c.value;return;}}
var values=list.filter(function(el){{return el.checked;}}).map(function(el){{return el.value;}});
if(list.length>1){{data[name]=typed!==""?values.concat(typed):values;return;}}
if(typed!==""){{data[name]=typed;return;}}if(values.length)data[name]=values[0];}});
return data;}}
collect();addOthers();
var actions=document.createElement("div");actions.className="awui-actions";
var cancel=document.createElement("button");cancel.type="button";cancel.textContent="Cancel";cancel.addEventListener("click",function(){{post({{method:CANCEL}});}});
var submit=document.createElement("button");submit.type="submit";submit.textContent="Submit";actions.appendChild(cancel);actions.appendChild(submit);form.appendChild(actions);
form.addEventListener("submit",function(event){{event.preventDefault();post({{method:SUBMIT,data:buildData()}});}});
}}
if(document.readyState==="loading")document.addEventListener("DOMContentLoaded",start);else start();
}})();
</script></body></html>"#
    )
}

/// The room's namespaced request selects its own chat, which may differ from the active invocation.
async fn room_form_document(State(state): State<AppState>, axum::extract::Path((_id, request_id)): axum::extract::Path<(String, String)>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let Some(native) = request_id.split_once(':').map(|(_, native)| native) else {
        return error_response(StatusCode::NOT_FOUND, "form_gone", "That form is no longer waiting for an answer", None);
    };
    let Some(html) = state.boards().session_for_request(&request_id).and_then(|chat| chat.pending_form(native)) else {
        return error_response(StatusCode::NOT_FOUND, "form_gone", "That form is no longer waiting for an answer", None);
    };
    form_document_response(html)
}

fn form_document_response(html: String) -> Response {
    let nonce: String = rand::random::<[u8; 16]>().iter().map(|byte| format!("{byte:02x}")).collect();
    let mut response = interaction_form_document(&html, &nonce).into_response();
    if let Ok(value) = HeaderValue::from_str(&format!(
        "default-src 'none'; img-src 'self' data:; style-src 'nonce-{nonce}'; script-src 'nonce-{nonce}'; form-action 'none'; base-uri 'none'; frame-ancestors 'self'; sandbox allow-scripts allow-forms"
    )) {
        response.headers_mut().insert(header::CONTENT_SECURITY_POLICY, value);
    }
    response.headers_mut().insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    response.headers_mut().insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8"));
    response
}

/// `GET /api/chats/{id}/requests/{requestId}/form`: the frame a whole-form request is answered in.
async fn chat_form_document(State(state): State<AppState>, axum::extract::Path((id, request_id)): axum::extract::Path<(String, String)>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let chat = match chat_or_404(&state, &id) {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    let Some(html) = chat.pending_form(&request_id) else {
        return error_response(StatusCode::NOT_FOUND, "form_gone", "That form is no longer waiting for an answer", None);
    };
    form_document_response(html)
}
