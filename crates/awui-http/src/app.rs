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
use serde_json::json;

use awui_core::config::ServerConfig;
use awui_core::pressure::SharedPressure;
use awui_core::theme::{BootTheme, Polarity, ThemeInfo, ThemeStore, boot_theme_of};
use awui_core::user_config::{ReadUserConfig, UserConfig, read_user_config, theme_choice};

use crate::assets::{WebAssets, build_id_of};
use crate::compress::{CompressionCache, compressible, negotiate};
use crate::invites::{GRANTS, InviteStore, is_grant};
use crate::security::{
    CredentialError, HostKind, PasswordAuth, Security, SecurityOptions, Trust, fail_delay,
    load_credentials, now_millis,
};
use crate::static_web::static_response;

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
    pub log: Arc<dyn Fn(&str) + Send + Sync>,
}

struct Inner {
    options: AppOptions,
    invites: InviteStore,
    security: Arc<Security>,
    compression: CompressionCache,
    build: String,
    pressure: SharedPressure,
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
    pub fn new(options: AppOptions, invites: InviteStore) -> Self {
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
        Self {
            inner: Arc::new(Inner {
                options,
                invites,
                security,
                compression: CompressionCache::new(),
                build,
                pressure: SharedPressure::new(),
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
pub fn build_app(options: AppOptions, invites: InviteStore) -> (Router, AppState) {
    let state = AppState::new(options, invites);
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
        .route("/api/settings", get(get_settings))
        .route("/api/theme", get(api_theme))
        .route("/theme.css", get(theme_css));
    let router = Router::new()
        .merge(api)
        .fallback(fallback)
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
    req.extensions_mut().insert(Trusted { trust, headers });
    let mut response = next.run(req).await;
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

/// The headers helmet sets, plus the Date express always sends.
async fn helmet(req: Request, next: Next) -> Response {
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
    for (name, value) in FIXED {
        headers.insert(
            header::HeaderName::from_static(name),
            HeaderValue::from_static(value),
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
        return error_response(StatusCode::NOT_FOUND, "not_found", "Not found", None);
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
        "harnesses": [],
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
    let body = match read_json_body(req, 64 * 1024).await {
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
pub fn login_password(config: &ServerConfig) -> Result<Option<Arc<PasswordAuth>>, CredentialError> {
    match &config.login {
        Some(login) => Ok(Some(Arc::new(PasswordAuth::from_password(
            &login.username,
            &login.password,
        )))),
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
