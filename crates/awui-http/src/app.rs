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

use awui_core::config::ServerConfig;
use awui_core::pressure::SharedPressure;
use awui_core::theme::{BootTheme, Polarity, ThemeInfo, ThemeStore, boot_theme_of};
use awui_core::user_config::{ReadUserConfig, UserConfig, read_user_config, theme_choice};
use awui_core::workspaces::{WorkspaceInfo, Workspaces};

use awui_harness::chats::{Chat, Chats};
use awui_harness::fake::FakeAdapter;
use awui_harness::types::HarnessStatus;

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
    pub adapter: Option<FakeAdapter>,
    pub log: Arc<dyn Fn(&str) + Send + Sync>,
}

struct Inner {
    options: AppOptions,
    terminals: Arc<Terminals>,
    invites: InviteStore,
    guests: GuestStore,
    boards: Board,
    prompts: SavedPrompts,
    security: Arc<Security>,
    compression: CompressionCache,
    build: String,
    pressure: SharedPressure,
    idempotency: Idempotency,
}

/// The router's shared state.
#[derive(Clone)]
pub struct AppState {
    inner: Arc<Inner>,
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
        boards: Board,
        prompts: SavedPrompts,
    ) -> Self {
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
        let terminals = options.terminals.clone();
        Self {
            inner: Arc::new(Inner {
                options,
                terminals,
                invites,
                guests,
                boards,
                prompts,
                security,
                compression: CompressionCache::new(),
                build,
                pressure: SharedPressure::new(),
                idempotency: Idempotency::new(),
            }),
        }
    }

    /// The build id: a short hash of the served index.html. "dev" when nothing is built.
    pub fn build(&self) -> &str {
        &self.inner.build
    }

    pub fn web(&self) -> &WebAssets {
        &self.inner.options.web
    }

    pub fn security(&self) -> &Arc<Security> {
        &self.inner.security
    }

    pub fn config(&self) -> &ServerConfig {
        &self.inner.options.config
    }

    pub fn compression(&self) -> &CompressionCache {
        &self.inner.compression
    }

    pub fn pressure(&self) -> &SharedPressure {
        &self.inner.pressure
    }

    pub fn idempotency(&self) -> &Idempotency {
        &self.inner.idempotency
    }

    pub fn log(&self, message: &str) {
        (self.inner.options.log)(message);
    }

    /// config.yml as it is now; a file broken since startup keeps the last good answer.
    pub fn user_config(&self) -> Option<ReadUserConfig> {
        let dir = self.inner.options.config.config_dir.as_deref();
        match read_user_config(dir) {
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

    pub fn boards(&self) -> &Board {
        &self.inner.boards
    }

    pub fn prompts(&self) -> &SavedPrompts {
        &self.inner.prompts
    }

    pub fn workspaces(&self) -> &Arc<Workspaces> {
        &self.inner.options.workspaces
    }

    pub fn chats(&self) -> &Arc<Chats> {
        &self.inner.options.chats
    }

    pub fn terminals(&self) -> &Arc<Terminals> {
        &self.inner.terminals
    }

    pub fn harnesses(&self) -> &[HarnessStatus] {
        &self.inner.options.harnesses
    }

    pub fn adapter(&self) -> Option<&FakeAdapter> {
        self.inner.options.adapter.as_ref()
    }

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
    let api = Router::new()
        .route("/api/health", get(health))
        .route("/api/login", post(login))
        .route("/api/logout", post(logout))
        .route("/api/bootstrap", get(bootstrap))
        .route("/api/invites", get(list_invites).post(create_invite))
        .route(
            "/api/invites/{id}",
            axum::routing::patch(update_invite).delete(remove_invite),
        )
        .route("/api/settings", get(get_settings).put(put_settings))
        .route("/api/bots", get(list_bots).post(create_bot))
        .route(
            "/api/bots/{id}",
            axum::routing::patch(patch_bot).delete(delete_bot),
        )
        .route("/api/rooms", get(list_rooms).post(create_room))
        .route("/api/rooms/{id}", get(get_room).patch(patch_room))
        .route("/api/rooms/{id}/usage", get(room_usage))
        .route("/api/rooms/{id}/events", get(room_events))
        .route("/api/workspaces/{id}/files", get(workspace_files))
        .route("/api/workspaces/{id}/file", get(workspace_file))
        .route("/api/workspaces/{id}/search", get(workspace_search))
        .route("/api/workspaces/{id}/upload", post(workspace_upload))
        .route("/api/workspaces/{id}/direnv-allow", post(direnv_allow))
        .route(
            "/api/workspaces/{id}/icon",
            axum::routing::delete(delete_icon),
        )
        .route("/api/workspaces/{id}/project-config", get(project_config))
        .route("/api/workspaces/{id}/project-skills", get(project_skills))
        .route("/api/workspaces/{id}/logo", get(workspace_logo))
        .route("/api/workspaces/{id}/media", get(workspace_media))
        .route("/api/workspaces/{id}/pr-tour", get(pr_tour))
        .route("/api/workspaces/{id}/worktrees", get(worktrees))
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
        .route("/api/harnesses/{id}/sessions", get(harness_sessions))
        .route("/api/harnesses/{id}/check", post(harness_check))
        .route("/api/harness-marks/{file}", get(harness_mark))
        .route("/api/awui/settings", get(awui_settings).put(awui_settings))
        .route("/api/mcp/inventory", get(mcp_inventory))
        .route("/api/devices", get(devices))
        .route("/api/sessions/search", get(sessions_search))
        .route("/api/sessions/browse", get(sessions_browse))
        .route("/api/sessions/preview", get(sessions_preview))
        .route("/api/sessions/resume-command", get(sessions_resume_command))
        .route("/api/sessions/handover", post(not_portable))
        .route("/api/sessions/reclaim", post(not_portable))
        .route("/api/prompts", get(list_prompts).post(create_prompt))
        .route("/api/prompts/{id}", axum::routing::delete(delete_prompt))
        .route("/api/themes", get(list_themes))
        .route("/api/themes/{id}/file", get(theme_file))
        .route("/api/themes/{id}", axum::routing::delete(delete_theme))
        .route("/api/usage", get(usage))
        .route("/api/limits", get(limits))
        .route("/api/orchestration/prompts", get(orchestration_prompts))
        .route("/api/races", get(list_races))
        .route("/api/races/{id}", get(get_race))
        .route(
            "/api/races/{id}/members/{chatId}/diff",
            get(race_member_diff),
        )
        .route("/api/presets", get(presets))
        .route("/api/push/key", get(push_key))
        .route("/api/settings/restart", post(restart))
        .route("/api/settings/normalizer/test", post(normalizer_test))
        .route(
            "/api/settings/harness-marks/{id}",
            axum::routing::delete(harness_mark_settings).put(harness_mark_settings),
        )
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
        .route("/api/chats/{id}/tasks/{taskId}/review", post(task_review))
        .route("/api/races/{id}/winner", post(race_winner))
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
        .route("/api/chats/{id}", get(get_chat))
        .route("/api/chats/{id}/events", get(chat_events))
        .route("/api/presence", post(presence))
        .route("/api/chats/{id}/messages", post(send_message))
        .route("/api/chats/{id}/fork", post(fork_chat))
        .route("/api/workspaces/{id}/terminal", post(create_terminal))
        .route(
            "/api/workspaces/{id}/terminal/{termId}/write",
            post(terminal_write),
        )
        .route(
            "/api/workspaces/{id}/terminal/{termId}/events",
            get(terminal_events),
        )
        .route(
            "/api/workspaces/{id}/terminal/{termId}",
            axum::routing::delete(close_terminal),
        )
        .route("/api/chats/{id}/abort", post(abort_chat))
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
        .route("/theme.css", get(theme_css));
    let router = Router::new()
        .merge(api)
        .fallback(fallback)
        .method_not_allowed_fallback(unported_method)
        .with_state(state.clone())
        .layer(middleware::from_fn_with_state(state.clone(), gate))
        .layer(middleware::from_fn(helmet))
        .layer(middleware::from_fn_with_state(state.clone(), compress_api));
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
            | "/api/page-guest/redeem"
            | "/api/guests/redeem"
            | "/api/guest"
            | "/api/guest/history"
            | "/api/guest/messages"
    ) || path.starts_with("/api/hooks/")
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
            "default-src 'self';script-src 'self';style-src 'self';img-src 'self' data:;font-src 'self';connect-src 'self';object-src 'none';base-uri 'none';form-action 'self';frame-ancestors 'none'",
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
        .get(&key, encoding, Arc::new(collected.to_vec()), false)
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
            let body = Body::from(Bytes::from(compressed.as_ref().to_vec()));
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
fn require_grant(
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

fn trusted_of(req: &Request) -> Option<Trusted> {
    req.extensions().get::<Trusted>().cloned()
}

/// `GET /api/bootstrap`: everything a page needs before its first paint.
async fn bootstrap(State(state): State<AppState>, req: Request) -> Response {
    let Some(trusted) = trusted_of(&req) else {
        return error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "Internal error",
            None,
        );
    };
    let config = state.user_config();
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
        "harnesses": state.harnesses(),
        "roots": state.config().workspace_roots.iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>(),
        "home": state.config().home.to_string_lossy(),
        "theme": serde_json::Value::Object(theme_json),
        "ui": ui,
        "breakdown": { "tests": DEFAULT_TESTS, "generated": DEFAULT_GENERATED },
        "agentProfiles": [],
        "startHarness": null,
        "pairing": { "urls": pairing },
        "limits": { "maxMessageChars": MAX_MESSAGE_CHARS },
        "features": { "sideChats": true },
    });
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
        "density": c.density,
        "sidebarStyle": c.sidebar_style,
        "toolStyle": c.tool_style,
        "statusPlace": c.status_place,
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
    Json(json!({
        "editable": trusted.as_ref().is_some_and(|t| t.trust.local),
        "writable": state.config().config_dir.is_some(),
        "values": values,
        "restartPending": [],
        "envOverrides": [],
        "canRestart": std::env::var_os("INVOCATION_ID").is_some(),
        "launchEditable": launch_editable,
    }))
    .into_response()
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
    json!({
        "port": ports,
        "host": host,
        "username": username,
        "hasPassword": has_password,
        "workspaceRoots": roots,
        "allowedHosts": hosts,
        "allowedTailscaleUsers": users,
        "theme": theme,
        "themeScheme": c.theme_scheme,
        "textScale": c.text_scale,
        "chatWidth": c.chat_width,
        "density": c.density,
        "sidebarStyle": c.sidebar_style,
        "toolStyle": c.tool_style,
        "statusPlace": c.status_place,
        "font": c.font,
        "autocollapseSidebar": c.autocollapse_sidebar.unwrap_or(true),
        "showStatusBar": c.show_status_bar.unwrap_or(false),
        "herdr": herdr_enabled(&c),
        "desktopBackground": c.desktop_background.unwrap_or(true),
        "orchestrationEnabled": true,
        "orchestrationAllowedModels": [],
        "orchestrationDeniedModels": [],
        "acpAgents": [],
        "harnessLaunch": [],
        "harnessInstances": [],
        "modelPrefs": {},
        "agentProfiles": [],
        "harnessOrder": [],
        "harnessesOff": [],
        "harnessCheckMinutes": 0,
        "normalizerEnabled": false,
        "normalizerBackend": "local-clef-flash",
        "normalizerEndpoint": "",
        "normalizerJevBaseUrl": "",
        "normalizerJevModel": "",
        "normalizerCloudflareAccountId": "",
        "normalizerMinChoiceProbability": 0,
        "normalizerMinNoul": 0,
        "normalizerCache": true,
        "normalizerTimeoutMs": 0,
        "normalizerAllowFreeText": false,
        "hasJevKey": false,
        "hasCommandCodeKey": false,
        "hasCloudflareToken": false,
    })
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

fn workspace_refusal(error: awui_core::workspaces::WorkspaceError) -> Response {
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

/// `GET /api/harnesses`: every harness's row, in the person's order.
async fn list_harnesses(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    Json(state.harnesses()).into_response()
}

/// `GET /api/sessions`: every live chat as a sidebar row, by project.
async fn list_sessions(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let mut projects: Vec<WorkspaceInfo> = Vec::new();
    let mut sessions: Vec<serde_json::Value> = Vec::new();
    for chat in state.chats().list() {
        let snapshot = chat.snapshot();
        if snapshot["status"] == "disposed" {
            continue;
        }
        let workspace = chat.workspace.clone();
        if !projects.iter().any(|project| project.id == workspace.id) {
            projects.push(workspace.clone());
        }
        let session_id = chat
            .session_id()
            .unwrap_or_else(|| format!("{}:live-{}", chat.harness_id, chat.chat_id));
        sessions.push(json!({
            "id": session_id,
            "harnessId": chat.harness_id,
            "title": if chat.title().is_empty() { "New chat".to_string() } else { chat.title() },
            "updatedAt": chrono_now_iso(),
            "liveChatId": chat.chat_id,
            "status": snapshot["status"],
            "workspaceId": workspace.id,
        }));
    }
    sessions.sort_by(|a, b| {
        b["updatedAt"]
            .as_str()
            .unwrap_or("")
            .cmp(a["updatedAt"].as_str().unwrap_or(""))
    });
    Json(json!({
        "workspaces": projects,
        "sessions": sessions,
        "errors": [],
        "checkouts": {},
        "orders": {},
        "icons": {},
    }))
    .into_response()
}

fn chrono_now_iso() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as i64;
    let days = secs.div_euclid(86_400);
    let time = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.000Z",
        time / 3600,
        (time % 3600) / 60,
        time % 60
    )
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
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
fn query_param(req: &Request, name: &str) -> Option<String> {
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
    let Some(adapter) = state.adapter().filter(|adapter| adapter.id == harness_id) else {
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
    let chat = state.chats().create(adapter, workspace);
    (StatusCode::CREATED, Json(chat.snapshot())).into_response()
}

/// The chat a route names, or the 404 its client draws.
fn chat_or_404(state: &AppState, id: &str) -> Result<Arc<Chat>, Response> {
    state.chats().get(id).ok_or_else(|| {
        error_response(
            StatusCode::NOT_FOUND,
            "chat_not_found",
            "No such chat",
            None,
        )
    })
}

/// `GET /api/chats/{id}`: the whole chat as the page draws it.
async fn get_chat(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    match chat_or_404(&state, &id) {
        Ok(chat) => Json(chat.snapshot()).into_response(),
        Err(response) => response,
    }
}

/// `POST /api/chats/{id}/messages { text }`: accepted, then streamed.
async fn send_message(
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
    let body = match read_json_body(req, MAX_MESSAGE_CHARS * 4 + 4096).await {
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
    let mode = body
        .get("mode")
        .and_then(|v| v.as_str())
        .unwrap_or("normal")
        .to_string();
    chat.send(text);
    (
        StatusCode::ACCEPTED,
        Json(json!({ "accepted": true, "mode": mode })),
    )
        .into_response()
}

/// `POST /api/chats/{id}/abort`: stop the run.
async fn abort_chat(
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

/// One chat's stream: a `retry`, the replay, then live frames and heartbeats.
async fn chat_events(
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
    let last = last_event_id(&req);
    // Without a place to resume from, the stream opens with the whole chat: a client
    // never has to guess what it missed.
    let opening = if last.is_none() {
        let log_id = chat.snapshot()["lastEventId"].as_u64().unwrap_or(0);
        Some(format!(
            "id: {log_id}\nevent: chat\ndata: {}\n\n",
            json!({ "type": "snapshot", "snapshot": chat.snapshot() })
        ))
    } else {
        None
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
    let (replay, mut live) = chat.subscribe(last);
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<bytes::Bytes, std::io::Error>>(64);
    tokio::spawn(async move {
        // One gzip stream for the whole response: each frame is flushed as it is made.
        let mut encoder = wants_gzip
            .then(|| flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::new(4)));
        let send = {
            let tx = tx.clone();
            move |encoder: &mut Option<flate2::write::GzEncoder<Vec<u8>>>, frame: bytes::Bytes| {
                let tx = tx.clone();
                match encoder {
                    Some(encoder) => {
                        use std::io::Write;
                        if encoder.write_all(&frame).is_err() {
                            return false;
                        }
                        let _ = encoder.flush();
                        let out = std::mem::take(encoder.get_mut());
                        tx.try_send(Ok(bytes::Bytes::from(out))).is_ok()
                    }
                    None => tx.try_send(Ok(frame)).is_ok(),
                }
            }
        };
        if !send(&mut encoder, bytes::Bytes::from_static(b"retry: 2000\n\n")) {
            return;
        }
        if let Some(opening) = opening
            && !send(&mut encoder, bytes::Bytes::from(opening))
        {
            return;
        }
        for frame in replay {
            if !send(&mut encoder, bytes::Bytes::from(frame_text(&frame))) {
                return;
            }
        }
        let mut heartbeat = tokio::time::interval(std::time::Duration::from_millis(heartbeat_ms()));
        heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                frame = live.recv() => match frame {
                    Ok(frame) => {
                        if !send(&mut encoder, bytes::Bytes::from(frame_text(&frame))) {
                            return;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                },
                _ = heartbeat.tick() => {
                    if !send(&mut encoder, bytes::Bytes::from_static(b"event: heartbeat\ndata: {}\n\n")) {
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

fn frame_text(frame: &awui_harness::chats::Frame) -> String {
    format!("id: {}\nevent: chat\ndata: {}\n\n", frame.id, frame.data())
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
    let Some(adapter) = state.adapter().filter(|adapter| adapter.id == harness_id) else {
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
    let items = state
        .chats()
        .live_for(
            &view.harness_id,
            state
                .guests()
                .target(&view.id)
                .map(|(_, native)| native)
                .unwrap_or_default()
                .as_str(),
        )
        .map(|chat| {
            chat.snapshot()["items"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .unwrap_or_default();
    Json(json!({
        "title": view.title,
        "harnessId": view.harness_id,
        "workspaceName": view.workspace_name,
        "history": guest_history(&items),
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

fn require_this_machine(trusted: Option<&Trusted>, message: &str) -> Option<Response> {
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

const MACHINE_CHECKOUT: &str =
    "Changing this machine's git checkout or pull requests needs the machine itself";

/// A feature whose machine-only gate is ported but whose work is not: the local
/// client is told so plainly instead of seeing a route that does not exist.
fn not_ported(what: &str) -> Response {
    error_response(
        StatusCode::NOT_IMPLEMENTED,
        "not_implemented",
        &format!("{what} is not ported to the Rust server yet"),
        None,
    )
}

fn chat_of(state: &AppState, id: &str) -> Result<Arc<Chat>, Response> {
    chat_or_404(state, id)
}

/// `PUT /api/settings`: a save waits on the settings writer (not ported yet); the
/// harness launch fields are machine-only and refused first, as the TypeScript server does.
async fn put_settings(State(state): State<AppState>, req: Request) -> Response {
    let trusted = trusted_of(&req);
    let body = match object_body(req, 1024 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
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
    let values = settings_values(&state);
    Json(json!({
        "editable": trusted.as_ref().is_some_and(|trusted| trusted.trust.local),
        "writable": true,
        "values": values,
        "restartPending": [],
        "envOverrides": [],
        "canRestart": std::env::var_os("INVOCATION_ID").is_some(),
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
    not_ported("The ACP registry")
}

/// `GET /api/settings/acp/registry/icons/{id}.svg`: a proxied icon (not ported yet).
async fn acp_registry_icon(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "settings.manage") {
        return refusal;
    }
    if let Some(refusal) = require_this_machine(
        trusted_of(&req).as_ref(),
        "ACP registry icons can only be read on the machine running the server",
    ) {
        return refusal;
    }
    not_ported("ACP registry icons")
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
    // The integration has no stand-in in this server yet: it is off, exactly as with AWUI_HERDR=0.
    error_response(
        StatusCode::NOT_FOUND,
        "herdr_off",
        "The herdr integration is turned off",
        None,
    )
}

async fn git_stage(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    git_machine_route(&state, &id, req, "Staging files").await
}

async fn git_unstage(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    git_machine_route(&state, &id, req, "Unstaging files").await
}

async fn git_commit(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    git_machine_route(&state, &id, req, "Committing").await
}

/// Every git write: the body's shape, then this machine only, then the work itself.
async fn git_machine_route(state: &AppState, chat_id: &str, req: Request, what: &str) -> Response {
    let trusted = trusted_of(&req);
    if let Some(refusal) = require_grant(state, trusted.as_ref(), "chat.write") {
        return refusal;
    }
    if let Err(response) = object_body(req, 256 * 1024).await {
        return response;
    }
    if let Some(refusal) = require_this_machine(trusted.as_ref(), MACHINE_CHECKOUT) {
        return refusal;
    }
    if let Err(response) = chat_of(state, chat_id) {
        return response;
    }
    not_ported(what)
}

async fn task_review(
    State(state): State<AppState>,
    axum::extract::Path((id, _task)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    let trusted = trusted_of(&req);
    if let Some(refusal) = require_grant(&state, trusted.as_ref(), "chat.write") {
        return refusal;
    }
    if let Err(response) = object_body(req, 256 * 1024).await {
        return response;
    }
    if let Some(refusal) = require_this_machine(trusted.as_ref(), MACHINE_CHECKOUT) {
        return refusal;
    }
    if let Err(response) = chat_of(&state, &id) {
        return response;
    }
    not_ported("Reviewing a delegated task")
}

async fn race_winner(State(state): State<AppState>, req: Request) -> Response {
    let trusted = trusted_of(&req);
    if let Some(refusal) = require_grant(&state, trusted.as_ref(), "chat.write") {
        return refusal;
    }
    if let Err(response) = object_body(req, 256 * 1024).await {
        return response;
    }
    if let Some(refusal) = require_this_machine(trusted.as_ref(), MACHINE_CHECKOUT) {
        return refusal;
    }
    not_ported("Picking a race's winner")
}

async fn github_push(State(state): State<AppState>, req: Request) -> Response {
    let trusted = trusted_of(&req);
    if let Some(refusal) = require_grant(&state, trusted.as_ref(), "chat.write") {
        return refusal;
    }
    if let Err(response) = object_body(req, 256 * 1024).await {
        return response;
    }
    if let Some(refusal) = require_this_machine(trusted.as_ref(), MACHINE_CHECKOUT) {
        return refusal;
    }
    not_ported("Pushing a branch")
}

async fn github_pr_open(State(state): State<AppState>, req: Request) -> Response {
    let trusted = trusted_of(&req);
    if let Some(refusal) = require_grant(&state, trusted.as_ref(), "chat.write") {
        return refusal;
    }
    if let Err(response) = object_body(req, 256 * 1024).await {
        return response;
    }
    if let Some(refusal) = require_this_machine(trusted.as_ref(), MACHINE_CHECKOUT) {
        return refusal;
    }
    not_ported("Opening a pull request")
}

async fn pr_stack_create(State(state): State<AppState>, req: Request) -> Response {
    let trusted = trusted_of(&req);
    if let Some(refusal) = require_grant(&state, trusted.as_ref(), "chat.write") {
        return refusal;
    }
    if let Err(response) = object_body(req, 256 * 1024).await {
        return response;
    }
    if let Some(refusal) = require_this_machine(trusted.as_ref(), MACHINE_CHECKOUT) {
        return refusal;
    }
    not_ported("Stacking pull requests")
}

async fn pr_stack_merge(State(state): State<AppState>, req: Request) -> Response {
    let trusted = trusted_of(&req);
    if let Some(refusal) = require_grant(&state, trusted.as_ref(), "chat.write") {
        return refusal;
    }
    if let Err(response) = object_body(req, 256 * 1024).await {
        return response;
    }
    if let Some(refusal) = require_this_machine(trusted.as_ref(), MACHINE_CHECKOUT) {
        return refusal;
    }
    not_ported("Merging a pull-request stack")
}

async fn worktree_checkout_pr(State(state): State<AppState>, req: Request) -> Response {
    let trusted = trusted_of(&req);
    if let Some(refusal) = require_grant(&state, trusted.as_ref(), "workspaces.manage") {
        return refusal;
    }
    if let Err(response) = object_body(req, 256 * 1024).await {
        return response;
    }
    if let Some(refusal) = require_this_machine(trusted.as_ref(), MACHINE_CHECKOUT) {
        return refusal;
    }
    not_ported("Checking out a pull request")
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
    let bytes = match axum::body::to_bytes(body, 8 * 1024 * 1024).await {
        Ok(bytes) => bytes,
        Err(_) => {
            return Err(error_response(
                StatusCode::PAYLOAD_TOO_LARGE,
                "bad_request",
                "Request too large",
                None,
            ));
        }
    };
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
        Ok(body) if body.is_object() => Json(json!({ "ok": true })).into_response(),
        Ok(_) => error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "Expected an object body",
            None,
        ),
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
    let forked = state.chats().fork(&chat, through as u32);
    (StatusCode::CREATED, Json(forked.snapshot())).into_response()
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
    // The schema is strict and bounded: the terminal's own grid, nothing else.
    let cols = match body.get("cols") {
        None | Some(serde_json::Value::Null) => 80,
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
        None | Some(serde_json::Value::Null) => 24,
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
            Json(
                json!({ "id": terminal.id, "createdAt": now_millis(), "cols": cols, "rows": rows }),
            ),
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
    axum::extract::Path((id, term_id)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "workspaces.manage") {
        return refusal;
    }
    let _ = id;
    if let Some(terminal) = state.terminals().get(&term_id) {
        terminal.close();
        state.terminals().remove(&term_id);
    }
    Json(json!({ "ok": true })).into_response()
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
    let Some(terminal) = state.terminals().get(&term_id) else {
        return error_response(
            StatusCode::NOT_FOUND,
            "terminal_gone",
            "That shell is closed",
            None,
        );
    };
    let replay = terminal.replay_chunks();
    let exited = terminal.has_exited().then(|| terminal.exit_code());
    let mut live = terminal.subscribe();
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<bytes::Bytes, std::io::Error>>(64);
    tokio::spawn(async move {
        if tx
            .send(Ok(bytes::Bytes::from_static(
                b"retry: 2000

",
            )))
            .await
            .is_err()
        {
            return;
        }
        for chunk in replay {
            let frame = format!("event: replay\ndata: {}\n\n", json!({ "text": chunk }));
            if tx.send(Ok(bytes::Bytes::from(frame))).await.is_err() {
                return;
            }
        }
        if let Some(code) = exited {
            let frame = format!(
                "event: exit\ndata: {}\n\n",
                json!({ "code": code, "signal": null })
            );
            let _ = tx.send(Ok(bytes::Bytes::from(frame))).await;
            return;
        }
        let mut heartbeat = tokio::time::interval(std::time::Duration::from_millis(heartbeat_ms()));
        heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                event = live.recv() => match event {
                    Ok(TerminalEvent::Data(bytes)) => {
                        let frame = format!("event: data\ndata: {}\n\n", json!({ "text": String::from_utf8_lossy(&bytes) }));
                        if tx.send(Ok(bytes::Bytes::from(frame))).await.is_err() {
                            return;
                        }
                    }
                    Ok(TerminalEvent::Exit(code)) => {
                        let frame = format!("event: exit\ndata: {}\n\n", json!({ "code": code, "signal": null }));
                        let _ = tx.send(Ok(bytes::Bytes::from(frame))).await;
                        return;
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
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

/// A method the route does not offer: Express answers 404 for these, and the route
/// table knows which ones the server has.
async fn unported_method(State(state): State<AppState>, req: Request) -> Response {
    unported_response(&state, req).await
}

/// A route the server knows but has not ported: its machine-only gate and body
/// validation answer first, so a client sees the same refusals it always did.
async fn unported_response(_state: &AppState, req: Request) -> Response {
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
        ("POST", "/api/render") | ("POST", "/api/render/action") => {
            return error_response(
                StatusCode::FORBIDDEN,
                "bad_render_token",
                "A render call needs this chat's token",
                None,
            );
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
    if path.starts_with("/api/mesh/") && method == "POST" {
        return error_response(
            StatusCode::CONFLICT,
            "mesh_off",
            "The mesh is turned off",
            None,
        );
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
    if path.starts_with("/api/chats/") && path.ends_with("/preview") && method == "POST" {
        return error_response(
            StatusCode::NOT_FOUND,
            "render_missing",
            "No such rendered page",
            None,
        );
    }
    if path.starts_with("/api/workspaces/") && path.ends_with("/upload") && method == "POST" {
        // A raw upload's own bound: the file itself, at most 8 MB.
        let (_parts, body) = req.into_parts();
        return match axum::body::to_bytes(body, 8 * 1024 * 1024).await {
            Ok(_) => not_ported("Uploading a file"),
            Err(_) => error_response(
                StatusCode::PAYLOAD_TOO_LARGE,
                "bad_request",
                "Request too large",
                None,
            ),
        };
    }
    if route.body {
        let (parts, body) = req.into_parts();
        let bytes = match axum::body::to_bytes(body, 4 * 1024 * 1024).await {
            Ok(bytes) => bytes,
            Err(_) => {
                return error_response(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "bad_request",
                    "Request too large",
                    None,
                );
            }
        };
        let is_json = parts
            .headers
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
    Json(json!({ "bots": state.boards().bots().iter().map(bot_view).collect::<Vec<_>>() }))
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
    match state.boards().patch_bot(&id, &patch) {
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
    if state.boards().remove_bot(&id) {
        Json(json!({ "ok": true })).into_response()
    } else {
        error_response(StatusCode::NOT_FOUND, "no_bot", "No such bot", None)
    }
}

async fn list_rooms(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    // The list route answers an array, as the TypeScript server does.
    let rooms: Vec<Value> = state
        .boards()
        .rooms()
        .iter()
        .map(|room| json!({ "id": room.id, "name": room.name, "topic": room.topic, "archived": room.archived, "workspaceId": room.workspace_id, "workspaceName": room.workspace_name, "memberCount": room.members.len() }))
        .collect();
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
                .unwrap_or(false),
            consultable: member
                .get("consultable")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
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
    let workspace = match state.workspaces().get(workspace_id).await {
        Ok(workspace) => workspace,
        Err(error) => return workspace_refusal(error),
    };
    let topic = body.get("topic").and_then(|v| v.as_str());
    match state
        .boards()
        .create_room(name, topic, workspace_id, &workspace.name, &records)
    {
        Ok(room) => (StatusCode::CREATED, Json(state.boards().snapshot(&room))).into_response(),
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
        Ok(room) => Json(state.boards().snapshot(&room)).into_response(),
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
    let snapshot = state.boards().snapshot(&room);
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<bytes::Bytes, std::io::Error>>(8);
    tokio::spawn(async move {
        let first = format!(
            "retry: 2000\n\nevent: room\ndata: {}\n\n",
            json!({ "type": "snapshot", "snapshot": snapshot })
        );
        if tx.send(Ok(bytes::Bytes::from(first))).await.is_err() {
            return;
        }
        let mut heartbeat = tokio::time::interval(std::time::Duration::from_millis(heartbeat_ms()));
        heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            heartbeat.tick().await;
            if tx
                .send(Ok(bytes::Bytes::from_static(
                    b"event: heartbeat\ndata: {}\n\n",
                )))
                .await
                .is_err()
            {
                return;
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
    tokio::spawn(async move {
        if tx
            .send(Ok(bytes::Bytes::from_static(b"retry: 2000\n\n")))
            .await
            .is_err()
        {
            return;
        }
        if last.is_none() {
            let first = format!(
                "id: {marker}\nevent: chat\ndata: {}\n\n",
                json!({ "type": "snapshot" })
            );
            if tx.send(Ok(bytes::Bytes::from(first))).await.is_err() {
                return;
            }
        }
        for frame in replay {
            if tx
                .send(Ok(bytes::Bytes::from(frame_text(&frame))))
                .await
                .is_err()
            {
                return;
            }
        }
        let mut heartbeat = tokio::time::interval(std::time::Duration::from_millis(heartbeat_ms()));
        heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                frame = live.recv() => match frame {
                    Ok(frame) => {
                        if tx.send(Ok(bytes::Bytes::from(frame_text(&frame)))).await.is_err() {
                            return;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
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
async fn workspace_of(state: &AppState, id: &str) -> Result<WorkspaceInfo, Response> {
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
    match awui_core::project::list_files(std::path::Path::new(&workspace.path)).await {
        Ok(files) => Json(json!({ "files": files })).into_response(),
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
    match awui_core::project::read_file(std::path::Path::new(&workspace.path), &path).await {
        Ok(text) => Json(json!({ "path": path, "text": text, "truncated": false })).into_response(),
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
    let bytes =
        match axum::body::to_bytes(req.into_body(), awui_core::project::MAX_UPLOAD_BYTES).await {
            Ok(bytes) => bytes,
            Err(_) => {
                return error_response(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "bad_request",
                    "Request too large",
                    None,
                );
            }
        };
    match awui_core::project::upload(std::path::Path::new(&workspace.path), &name, &bytes).await {
        Ok(path) => (StatusCode::CREATED, Json(json!({ "path": path }))).into_response(),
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
    if let Err(response) = workspace_of(&state, &id).await {
        return response;
    }
    // A project's .envrc is not evaluated by this port yet: nothing is ever blocked.
    error_response(
        StatusCode::CONFLICT,
        "not_blocked",
        "No blocked .envrc here",
        None,
    )
}

async fn delete_icon(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "workspaces.manage") {
        return refusal;
    }
    if let Err(response) = workspace_of(&state, &id).await {
        return response;
    }
    Json(json!({ "ok": true })).into_response()
}

async fn project_config(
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
    // No project has a checked-in awui.yml in this port yet.
    Json(json!({ "config": null, "status": "none", "trusted": false })).into_response()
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
    if let Err(response) = workspace_of(&state, &id).await {
        return response;
    }
    error_response(
        StatusCode::NOT_FOUND,
        "no_logo",
        "This project has no logo",
        None,
    )
}

async fn workspace_media(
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
        StatusCode::BAD_REQUEST,
        "invalid_request",
        "path: a project file is required",
        None,
    )
}

async fn pr_tour(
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
        StatusCode::BAD_REQUEST,
        "invalid_request",
        "pr: a pull request number is required",
        None,
    )
}

async fn worktrees(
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
    Json(json!({ "worktrees": [] })).into_response()
}

async fn github_status(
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
    Json(json!({ "repo": null, "branch": null, "pr": null, "checks": [], "available": false }))
        .into_response()
}

async fn github_pr(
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
    Json(json!({ "pr": null })).into_response()
}

async fn pr_stack(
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
    Json(json!({ "stacks": [] })).into_response()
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
    match awui_core::project::git_status(std::path::Path::new(&chat.workspace.path)).await {
        Ok(status) => Json(status).into_response(),
        Err(error) => error_response(
            StatusCode::from_u16(error.status).unwrap_or(StatusCode::BAD_REQUEST),
            error.code,
            &error.message,
            None,
        ),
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
    if let Err(response) = chat_or_404(&state, &id) {
        return response;
    }
    error_response(
        StatusCode::BAD_REQUEST,
        "bad_path",
        "path: a changed file is required",
        None,
    )
}

async fn chat_link(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    error_response(StatusCode::NOT_FOUND, "unknown_chat", "No such chat", None)
}

fn harness_by_id<'a>(state: &'a AppState, id: &str) -> Option<&'a HarnessStatus> {
    state.harnesses().iter().find(|harness| harness.id == id)
}

async fn harness_status(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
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
    if let Err(response) = workspace_of(&state, &workspace_id).await {
        return response;
    }
    Json(json!({ "models": [], "thinkingLevels": [] })).into_response()
}

async fn harness_sessions(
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
    // The fake adapter's sessions are the live chats it holds.
    let sessions: Vec<Value> = state
        .chats()
        .list()
        .iter()
        .filter(|chat| chat.harness_id == id)
        .map(|chat| json!({ "id": chat.session_id(), "title": chat.title(), "liveChatId": chat.chat_id }))
        .collect();
    Json(json!({ "sessions": sessions })).into_response()
}

async fn harness_check(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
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

async fn harness_mark(State(_state): State<AppState>, req: Request) -> Response {
    let _ = req;
    error_response(
        StatusCode::NOT_FOUND,
        "no_mark",
        "No uploaded mark for that harness",
        None,
    )
}

async fn awui_settings(State(_state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&_state, trusted_of(&req).as_ref(), "settings.manage") {
        return refusal;
    }
    error_response(
        StatusCode::NOT_FOUND,
        "no_awui_harness",
        "The Awui harness is not available here",
        None,
    )
}

async fn mcp_inventory(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let harnesses: Vec<Value> = state.harnesses().iter().map(|harness| json!({ "id": harness.id, "displayName": harness.display_name, "installed": harness.available })).collect();
    Json(json!({ "harnesses": harnesses, "servers": [] })).into_response()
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

/// `GET /api/sessions/search?q=`: the live chats, matched on their own words.
async fn sessions_search(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let Some(query) = query_param(&req, "q").filter(|q| !q.trim().is_empty()) else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "q: a search term is required",
            None,
        );
    };
    let needle = query.to_lowercase();
    let mut results = Vec::new();
    for chat in state.chats().list() {
        let snapshot = chat.snapshot();
        let items = snapshot["items"].as_array().cloned().unwrap_or_default();
        if chat.title().to_lowercase().contains(&needle)
            || items.iter().any(|item| {
                item.get("text")
                    .and_then(|t| t.as_str())
                    .is_some_and(|text| text.to_lowercase().contains(&needle))
            })
        {
            results.push(json!({
                "chatId": chat.chat_id,
                "sessionId": chat.session_id(),
                "harnessId": chat.harness_id,
                "title": chat.title(),
                "workspaceId": chat.workspace.id,
            }));
        }
    }
    Json(json!({ "results": results })).into_response()
}

/// `GET /api/sessions/browse`: the saved sessions the sidebar can open.
async fn sessions_browse(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let sessions: Vec<Value> = state
        .chats()
        .list()
        .iter()
        .map(|chat| json!({ "id": chat.session_id(), "harnessId": chat.harness_id, "title": chat.title(), "workspaceId": chat.workspace.id }))
        .collect();
    Json(json!({ "sessions": sessions })).into_response()
}

/// `GET /api/sessions/preview`: one session's last answer, read without starting anything.
async fn sessions_preview(State(state): State<AppState>, req: Request) -> Response {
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
    if harness_by_id(&state, &harness_id).is_none() {
        return error_response(
            StatusCode::NOT_FOUND,
            "unknown_harness",
            "No such harness",
            None,
        );
    }
    if let Err(response) = workspace_of(&state, &workspace_id).await {
        return response;
    }
    let native = session_id
        .split_once(':')
        .map(|(_, native)| native)
        .unwrap_or(session_id.as_str());
    let Some(chat) = state.chats().live_for(&harness_id, native) else {
        return error_response(
            StatusCode::NOT_FOUND,
            "unknown_session",
            "No open chat holds that session",
            None,
        );
    };
    let snapshot = chat.snapshot();
    let answer = snapshot["items"]
        .as_array()
        .and_then(|items| items.iter().rev().find(|item| item["kind"] == "assistant"))
        .and_then(|item| item.get("text"))
        .and_then(|text| text.as_str())
        .unwrap_or("")
        .to_string();
    Json(json!({ "title": chat.title(), "answer": answer, "harnessId": harness_id }))
        .into_response()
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
    let Some(harness) = harness_by_id(&state, &harness_id) else {
        return error_response(
            StatusCode::NOT_FOUND,
            "unknown_harness",
            "No such harness",
            None,
        );
    };
    let workspace = match workspace_of(&state, &workspace_id).await {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    let native = session_id
        .split_once(':')
        .map(|(_, native)| native)
        .unwrap_or(session_id.as_str());
    let command = format!(
        "{} --resume {} --cwd {}",
        harness.id,
        native,
        shell_quote(&workspace.path)
    );
    Json(json!({ "command": command, "harnessId": harness_id })).into_response()
}

fn shell_quote(value: &str) -> String {
    if value.chars().all(|c| {
        c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | ':' | '@' | '+' | '=')
    }) {
        return value.to_string();
    }
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// A route whose work needs a session this port cannot open yet (handover, reclaim).
async fn not_portable(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let body = match object_body(req, 64 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    // Both name the session they act on; an empty body is the 400 the schema gives.
    if !body.is_object() || (body.get("sessionId").is_none() && body.get("chatId").is_none()) {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "sessionId: a session is required",
            None,
        );
    }
    not_ported("Handing a session to a terminal")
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

/// `GET /api/themes`: the library's list and what config.yml selects.
async fn list_themes(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let config = state.user_config();
    let selected = config
        .as_ref()
        .and_then(|read| read.config.theme_scheme.clone());
    Json(json!({ "themes": [], "selected": selected, "writable": state.config().config_dir.is_some(), "max": 100 })).into_response()
}

async fn theme_file(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    error_response(StatusCode::NOT_FOUND, "no_theme", "No such theme", None)
}

async fn delete_theme(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "settings.manage") {
        return refusal;
    }
    error_response(StatusCode::NOT_FOUND, "no_theme", "No such theme", None)
}

/// `GET /api/usage?days=7`: calls and tokens per day, across the chats this server watched.
async fn usage(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let days = query_param(&req, "days")
        .and_then(|d| d.parse::<u32>().ok())
        .filter(|d| (1..=90).contains(d))
        .unwrap_or(30);
    let chats = state.chats().list().len();
    Json(json!({
        "days": days,
        "calls": 0,
        "chats": chats,
        "harnesses": [],
        "models": [],
        "totals": { "input": 0, "cachedInput": 0, "cacheWrite": 0, "output": 0, "cost": null },
        "byDay": [],
    }))
    .into_response()
}

async fn limits(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    Json(json!({ "accounts": [], "limited": [] })).into_response()
}

async fn list_races(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    Json(json!({ "races": [] })).into_response()
}

async fn get_race(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    error_response(StatusCode::NOT_FOUND, "no_race", "No such race", None)
}

async fn race_member_diff(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    error_response(StatusCode::NOT_FOUND, "no_race", "No such race", None)
}

async fn presets(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    Json(json!({ "presets": [] })).into_response()
}

/// `GET /api/push/key`: the VAPID public key a browser subscribes with (not ported yet).
async fn push_key(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    Json(json!({ "key": null })).into_response()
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
    let _ = object_body(req, 256 * 1024).await;
    // The decision model is off in this port: a test answers that plainly.
    Json(json!({ "ok": false, "error": "The tool-card normalizer is not ported yet" }))
        .into_response()
}

async fn harness_mark_settings(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "settings.manage") {
        return refusal;
    }
    error_response(
        StatusCode::NOT_FOUND,
        "unknown_acp_agent",
        "No such ACP agent",
        None,
    )
}

async fn pr_stack_delete(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    error_response(
        StatusCode::NOT_FOUND,
        "no_stack",
        "No such pull-request stack",
        None,
    )
}

async fn worktree_delete(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "workspaces.manage") {
        return refusal;
    }
    error_response(
        StatusCode::NOT_FOUND,
        "unknown_id",
        "No such worktree",
        None,
    )
}

async fn worktree_archive(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "workspaces.manage") {
        return refusal;
    }
    error_response(
        StatusCode::NOT_FOUND,
        "bad_pr",
        "No pull request for that worktree",
        None,
    )
}

async fn worktree_setup(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "workspaces.manage") {
        return refusal;
    }
    error_response(
        StatusCode::NOT_FOUND,
        "no_setup",
        "This project has no setup command",
        None,
    )
}

/// `GET /api/orchestration/prompts`: the catalogue a harness child reads with its own token.
async fn orchestration_prompts(State(_state): State<AppState>, req: Request) -> Response {
    let _ = req;
    error_response(
        StatusCode::UNAUTHORIZED,
        "bad_orch_token",
        "This call needs a chat's orchestration token",
        None,
    )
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
async fn object_body(req: Request, limit: usize) -> Result<serde_json::Value, Response> {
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
async fn read_json_body(req: Request, limit: usize) -> Result<serde_json::Value, Response> {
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
    let bytes = match axum::body::to_bytes(req.into_body(), limit).await {
        Ok(bytes) => bytes,
        Err(_) => {
            return Err(error_response(
                StatusCode::PAYLOAD_TOO_LARGE,
                "bad_request",
                "Request too large",
                None,
            ));
        }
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
}
