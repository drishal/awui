//! The bounded Chromium driver behind `POST /api/render/action` and the html-render
//! preview. The driver speaks CDP through `chromiumoxide`: the server launches one real
//! installed Chromium (Playwright's, Chrome, or Edge) directly, so no Node process and no
//! page-tool bridge runs beside it. Chromium semantics — one fixed in-memory origin, every
//! other request aborted, memory-only contexts, bounded selectors, no caller script, no
//! remote cookie state — live here, matching `src/server/render-preview.ts` and
//! `render-browser.ts`.
//!
//! One shared browser holds at most 16 page contexts (the oldest is evicted), and actions
//! on one chat/render page run one at a time. A preview is a private browser closed when
//! its run ends; the shared browser closes once nothing has used it for a minute. Every
//! page is a fresh browser context: no cookies, storage or profile survives it, and each
//! request is paused before the network. Only the exact `http://preview.awui/` document is
//! fulfilled from memory (with the render CSP); every other URL — including a redirect or
//! a same-origin subresource — is failed with `Aborted`, so a stored page cannot reach this
//! machine or the network. The CDP socket is the only child a run starts, its environment
//! is rebuilt from a short allowlist (never the chat's `AWUI_*` tokens), and every wait is
//! bounded: a hung page cannot leak a browser, and a missing Chromium degrades to TS's
//! `browser_missing` (503) instead of hanging.
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex, OnceLock};
use std::time::Duration;

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use chromiumoxide::Browser;
use chromiumoxide::cdp::browser_protocol::browser::{BrowserContextId, CloseParams};
use chromiumoxide::cdp::browser_protocol::emulation::SetDeviceMetricsOverrideParams;
use chromiumoxide::cdp::browser_protocol::fetch::{EventRequestPaused, FailRequestParams, FulfillRequestParams, HeaderEntry};
use chromiumoxide::cdp::browser_protocol::input::InsertTextParams;
use chromiumoxide::cdp::browser_protocol::network::ErrorReason;
use chromiumoxide::cdp::browser_protocol::page::CaptureScreenshotFormat;
use chromiumoxide::cdp::browser_protocol::target::{CreateBrowserContextParams, CreateTargetParams};
use chromiumoxide::cdp::js_protocol::runtime::{EvaluateParams, EventConsoleApiCalled, EventExceptionThrown, RemoteObject};
use chromiumoxide::error::CdpError;
use chromiumoxide::handler::HandlerConfig;
use chromiumoxide::handler::viewport::Viewport;
use chromiumoxide::page::{Page, ScreenshotParams};
use futures::StreamExt as _;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, ChildStderr, Command};
use tokio::task::AbortHandle;

use awui_core::html_render;

/// The one origin a preview serves; the driver accepts no other URL, ever.
const PREVIEW_URL: &str = "http://preview.awui/";
/// The CSP the render route serves the live document with, reused for every page.
const CSP: &str = "default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'; script-src 'unsafe-inline'; frame-ancestors 'self'; sandbox allow-scripts allow-forms";
/// The preview viewport, the tool card's aspect (render-preview.ts).
const PREVIEW_WIDTH: u32 = 1280;
const PREVIEW_HEIGHT: u32 = 900;
/// Bounds the whole preview: navigation and screenshot after launch (one clock).
const PREVIEW_TIMEOUT: Duration = Duration::from_millis(8_000);
/// One action's bound (render-browser.ts's ACTION_TIMEOUT); a close gets the same.
const ACTION_TIMEOUT: Duration = Duration::from_millis(6_000);
/// A browser launch's own bound; the preview/action deadline still bounds the whole call.
const LAUNCH_TIMEOUT: Duration = Duration::from_millis(10_000);
/// How long the shared browser stays up with nothing on it (render-browser.ts's IDLE_CLOSE_MS).
const IDLE_CLOSE: Duration = Duration::from_secs(60);
/// Pages one server keeps live; the oldest context is closed when a new one would pass this.
const MAX_LIVE_PAGES: usize = 16;
/// Console lines a page keeps, and how long one line may be, for an action and a preview.
const ACTION_CONSOLE_LINES: usize = 16;
const ACTION_CONSOLE_LINE: usize = 250;
const PREVIEW_CONSOLE_LINES: usize = 20;
const PREVIEW_CONSOLE_LINE: usize = 1_000;
/// A URL line a Chromium process may print while launching, and a bound on the tail kept.
const LAUNCH_TAIL_LINES: usize = 40;
/// The theme variables a preview injects; the same names the frame hands a live page.
const THEME_KEYS: [&str; 19] = ["--font-sans","--font-mono","--bg","--surface","--surface-2","--border","--text","--text-2","--muted","--accent","--accent-fg","--accent-hover","--link","--danger","--warn","--ok","--info","--orange","--thinking"];
/// The bootstrap's own theme method and fragment (shared/html-render.ts).
const THEME_MESSAGE: &str = "awui-html-render/theme";
const THEME_FRAGMENT: &str = "awui-theme";

/// Why a preview or action did not run. Each maps to TS's own status and error code.
#[derive(Debug)]
pub struct DriverError {
    pub code: &'static str,
    pub status: axum::http::StatusCode,
    pub message: String,
}

impl DriverError {
    fn new(code: &'static str, status: axum::http::StatusCode, message: impl Into<String>) -> Self {
        Self { code, status, message: message.into() }
    }
    fn one_line(text: &str, max: usize) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect()
    }
    /// A missing Chromium or an absent Playwright install: TS's 503 `browser_missing`.
    fn browser_missing(message: impl Into<String>) -> Self {
        Self::new("browser_missing", axum::http::StatusCode::SERVICE_UNAVAILABLE, message)
    }
    fn timeout(message: impl Into<String>) -> Self {
        Self::new("timeout", axum::http::StatusCode::UNPROCESSABLE_ENTITY, message)
    }
    fn failed(message: impl AsRef<str>) -> Self {
        Self::new("failed", axum::http::StatusCode::UNPROCESSABLE_ENTITY, Self::one_line(message.as_ref(), 500))
    }
    /// An action's domain refusal (ambiguous selector, navigation, editability…): TS's 422.
    fn action(code: &'static str, message: impl AsRef<str>) -> Self {
        let status = match code {
            "browser_missing" => axum::http::StatusCode::SERVICE_UNAVAILABLE,
            _ => axum::http::StatusCode::UNPROCESSABLE_ENTITY,
        };
        Self::new(code, status, Self::one_line(message.as_ref(), 500))
    }
}

/// A finished preview: the PNG bytes base64'd, what the page printed, and the viewport.
pub struct Preview {
    pub image_base64: String,
    pub console: Vec<String>,
    pub width: u32,
    pub height: u32,
}

/// An action's report as the route answers it (an image stays base64 until remember_image).
pub struct ActionReport {
    pub elements: Vec<Value>,
    pub console: Vec<String>,
    pub image_base64: Option<String>,
}

/// A caller's action, already validated by `render_routes`' schema and ownership checks.
pub struct ActionRequest<'a> {
    pub chat_id: &'a str,
    pub render_id: &'a str,
    pub input: &'a Value,
    pub html: &'a str,
}

// --- One browser process, its CDP handler, and the child it must reap ---

struct BrowserHandle {
    browser: Arc<Browser>,
    /// False once the CDP handler ended, so a dead browser is never handed to a page.
    alive: Arc<AtomicBool>,
    handler: AbortHandle,
    child: Child,
    profile: PathBuf,
}

impl Drop for BrowserHandle {
    fn drop(&mut self) {
        // The child is kill_on_drop; the profile is ours (Chromium only ever saw this one).
        // A killed browser's helper processes can hold a directory for a moment longer, so a
        // failed first removal gets a short detached retry instead of leaving the profile.
        let path = std::mem::take(&mut self.profile);
        if std::fs::remove_dir_all(&path).is_ok() {
            return;
        }
        std::thread::spawn(move || {
            for _ in 0..20 {
                std::thread::sleep(Duration::from_millis(100));
                if std::fs::remove_dir_all(&path).is_ok() {
                    return;
                }
            }
        });
    }
}

/// A page this server keeps live for one chat/render key.
struct LivePage {
    context: BrowserContextId,
    page: Page,
    logs: Arc<StdMutex<Vec<String>>>,
    /// The interception and console readers; they must stop with the page.
    tasks: Vec<AbortHandle>,
}

impl Drop for LivePage {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

#[derive(Default)]
struct Shared {
    browser: Option<BrowserHandle>,
    pages: HashMap<String, Arc<LivePage>>,
    /// Opening order, so the oldest page is the one evicted at MAX_LIVE_PAGES.
    order: VecDeque<String>,
    /// One async lane per chat/render key: actions never interleave on a page.
    lanes: HashMap<String, Arc<tokio::sync::Mutex<()>>>,
    /// Bumped by every page use; an idle timer only closes the browser it was armed for.
    idle: u64,
}

fn shared() -> std::sync::MutexGuard<'static, Shared> {
    static SHARED: OnceLock<StdMutex<Shared>> = OnceLock::new();
    SHARED.get_or_init(|| StdMutex::new(Shared::default())).lock().unwrap_or_else(|poison| poison.into_inner())
}

fn launch_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

/// Whether the shared action browser is up (diagnostics and tests). A preview's private
/// browser is not counted: it exists only for the duration of one request.
static BROWSER_UP: AtomicBool = AtomicBool::new(false);

fn browser_arc() -> Option<Arc<Browser>> {
    let mut state = shared();
    let alive = state.browser.as_ref().is_some_and(|handle| handle.alive.load(Ordering::SeqCst));
    if alive {
        return state.browser.as_ref().map(|handle| Arc::clone(&handle.browser));
    }
    let dead = state.browser.take();
    drop(state);
    BROWSER_UP.store(false, Ordering::SeqCst);
    if let Some(handle) = dead {
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move { stop_browser(handle).await });
        }
    }
    None
}

fn bump_idle() {
    let mut state = shared();
    state.idle = state.idle.wrapping_add(1);
}

/// The browser executable: `AWUI_BROWSER` wins, then Playwright's installed browsers, then
/// a browser on PATH or a well-known OS location. `AWUI_BROWSER` naming a missing file is
/// a hard refusal, never a silent fallback to another browser.
pub fn discover_browser() -> Result<PathBuf, DriverError> {
    if let Some(explicit) = std::env::var_os("AWUI_BROWSER") {
        let path = PathBuf::from(explicit);
        if path.is_file() {
            return Ok(path);
        }
        return Err(DriverError::browser_missing(format!("HTML preview is unavailable: AWUI_BROWSER does not name an installed Chromium ({})", path.display())));
    }
    if let Some(root) = std::env::var_os("PLAYWRIGHT_BROWSERS_PATH") {
        if let Some(found) = playwright_root(Path::new(&root)) {
            return Ok(found);
        }
    }
    if let Some(found) = path_browser() {
        return Ok(found);
    }
    if let Some(found) = known_os_browser() {
        return Ok(found);
    }
    Err(DriverError::browser_missing("HTML preview is unavailable: no Chromium-family browser was found on the server (install Chromium, Chrome, Brave or Edge, or set AWUI_BROWSER to its executable)"))
}

/// Whether a preview can run at all here (TS's `previewBrowserInstalled`).
pub fn chromium_installed() -> bool {
    discover_browser().is_ok()
}

/// The newest Playwright Chromium (or headless shell) under a `PLAYWRIGHT_BROWSERS_PATH`.
fn playwright_root(root: &Path) -> Option<PathBuf> {
    let mut versions: Vec<(u64, PathBuf)> = std::fs::read_dir(root).ok()?.flatten().filter_map(|entry| {
        let name = entry.file_name().to_string_lossy().to_string();
        let number = name.strip_prefix("chromium-").or_else(|| name.strip_prefix("chromium_headless_shell-"))?.parse::<u64>().ok()?;
        Some((number, entry.path()))
    }).collect();
    versions.sort_by_key(|(number, _)| *number);
    let mut shells = versions.clone();
    for (_, dir) in versions.into_iter().rev() {
        for relative in ["chrome-linux64/chrome","chrome-linux/chrome","chrome-mac/Chromium.app/Contents/MacOS/Chromium","chrome-win/chrome.exe"] {
            let candidate = dir.join(relative);
            if candidate.is_file() { return Some(candidate) }
        }
    }
    // A headless-shell-only install still renders the same page; use it before giving up.
    shells.sort_by_key(|(number, _)| *number);
    for (_, dir) in shells.into_iter().rev() {
        for relative in ["chrome-headless-shell-linux64/chrome-headless-shell","chrome-headless-shell-mac-x64/chrome-headless-shell","chrome-headless-shell-win64/chrome-headless-shell.exe"] {
            let candidate = dir.join(relative);
            if candidate.is_file() { return Some(candidate) }
        }
    }
    None
}

/// Every Chromium-family program a person may already have, plain Chromium builds first. They all speak the same DevTools
/// protocol and run here headless on a throwaway profile, so the person's own browser and its data are never touched.
const BROWSER_NAMES: [&str; 20] = [
    "google-chrome","google-chrome-stable","chromium","chromium-browser","chrome","ungoogled-chromium","google-chrome-beta","google-chrome-unstable",
    "brave","brave-browser","brave-origin","brave-origin-stable","brave-origin-beta","brave-origin-nightly","brave-browser-beta","brave-browser-nightly",
    "microsoft-edge","microsoft-edge-stable","vivaldi","helium",
];

fn path_browser() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    BROWSER_NAMES.iter().find_map(|name| {
        std::env::split_paths(&path).map(|dir| dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX))).find(|candidate| candidate.is_file())
    })
}

fn known_os_browser() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    let candidates = ["/Applications/Google Chrome.app/Contents/MacOS/Google Chrome","/Applications/Chromium.app/Contents/MacOS/Chromium"];
    #[cfg(windows)]
    let candidates = [r"C:\Program Files\Google\Chrome\Application\chrome.exe",r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",r"C:\Program Files\Microsoft\Edge\Application\msedge.exe"];
    #[cfg(all(unix, not(target_os = "macos")))]
    let candidates = ["/usr/bin/google-chrome","/usr/bin/google-chrome-stable","/usr/bin/chromium","/usr/bin/chromium-browser","/snap/bin/chromium","/opt/google/chrome/chrome"];
    candidates.iter().map(PathBuf::from).find(|candidate| candidate.is_file())
}

/// The environment a Chromium child receives. It is cleared first, then rebuilt from
/// ordinary system names only: a chat's `AWUI_*` token, credentials, or a harness's
/// inherited settings never reach the browser.
fn browser_env(profile: &Path) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    use std::ffi::OsString;
    let home = profile.to_path_buf();
    let mut names: Vec<(&str, OsString)> = vec![
        ("HOME", home.clone().into_os_string()),
        ("USERPROFILE", home.clone().into_os_string()),
        ("TMPDIR", home.join("tmp").into_os_string()),
        ("TEMP", home.join("tmp").into_os_string()),
        ("TMP", home.join("tmp").into_os_string()),
        ("XDG_CONFIG_HOME", home.join("config").into_os_string()),
        ("XDG_CACHE_HOME", home.join("cache").into_os_string()),
        ("XDG_DATA_HOME", home.join("data").into_os_string()),
        ("LANG", OsString::from("C.UTF-8")),
        ("LC_ALL", OsString::from("C.UTF-8")),
    ];
    for name in ["PATH","LD_LIBRARY_PATH","FONTCONFIG_PATH","FONTCONFIG_FILE","XDG_DATA_DIRS","SystemRoot","WINDIR","ProgramData","LOCALAPPDATA","TZ","DISPLAY","WAYLAND_DISPLAY","XAUTHORITY"] {
        if let Some(value) = std::env::var_os(name) {
            names.push((name, value));
        }
    }
    names.into_iter().map(|(name, value)| (OsString::from(name), value)).collect()
}

fn chromium_args(profile: &Path) -> Vec<String> {
    let mut args = vec![
        "--headless".to_string(),
        "--hide-scrollbars".to_string(),
        "--mute-audio".to_string(),
        "--no-first-run".to_string(),
        "--no-default-browser-check".to_string(),
        // Playwright's own default: its Nix/container launches do not rely on suid sandboxing.
        "--no-sandbox".to_string(),
        "--disable-setuid-sandbox".to_string(),
        "--disable-background-networking".to_string(),
        "--disable-background-timer-throttling".to_string(),
        "--disable-backgrounding-occluded-windows".to_string(),
        "--disable-breakpad".to_string(),
        "--disable-client-side-phishing-detection".to_string(),
        "--disable-component-extensions-with-background-pages".to_string(),
        "--disable-component-update".to_string(),
        "--disable-default-apps".to_string(),
        "--disable-dev-shm-usage".to_string(),
        "--disable-extensions".to_string(),
        "--disable-features=TranslateUI,WebRtcHideLocalIpsWithMdns".to_string(),
        "--disable-hang-monitor".to_string(),
        "--disable-ipc-flooding-protection".to_string(),
        "--disable-prompt-on-repost".to_string(),
        "--disable-renderer-backgrounding".to_string(),
        "--disable-sync".to_string(),
        "--block-service-workers".to_string(),
        "--force-color-profile=srgb".to_string(),
        "--metrics-recording-only".to_string(),
        "--password-store=basic".to_string(),
        "--use-mock-keychain".to_string(),
        "--force-webrtc-ip-handling-policy=disable_non_proxied_udp".to_string(),
        // WebRTC is not an HTTP request, so the request blocker cannot see it. No name may
        // resolve at all: interception is the normal path, this is the backstop.
        "--host-resolver-rules=MAP * ~NOTFOUND".to_string(),
        format!("--window-size={PREVIEW_WIDTH},{PREVIEW_HEIGHT}"),
        "--remote-debugging-port=0".to_string(),
        format!("--user-data-dir={}", profile.display()),
        "about:blank".to_string(),
    ];
    // A bounded argv: a caller never supplies a flag, and the profile is the only path.
    args.truncate(40);
    args
}

/// The most of a socket's path a system temp folder may take. Chromium puts its lock socket inside the profile's own
/// `tmp`, some 80 bytes further down, and aborts at launch when the whole path passes the system's ~104 byte limit.
#[cfg(unix)]
const TEMP_ROOT_BYTES: usize = 22;

/// Where a profile is made: the system temp folder, or `/tmp` when that one's path is too long for Chromium's socket
/// (a CI runner's, macOS's `/var/folders/…`).
fn profile_root(temp: PathBuf) -> PathBuf {
    #[cfg(unix)]
    if temp.as_os_str().len() > TEMP_ROOT_BYTES && Path::new("/tmp").is_dir() { return PathBuf::from("/tmp") }
    temp
}

/// A fresh private profile under the system temp directory, removed with the browser.
fn make_profile() -> Result<PathBuf, DriverError> {
    let profile = profile_root(std::env::temp_dir()).join(format!("awui-chromium-{:016x}", rand::random::<u64>()));
    std::fs::create_dir_all(&profile).map_err(|error| DriverError::failed(format!("Unable to create the Chromium profile: {error}")))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&profile, std::fs::Permissions::from_mode(0o700)).map_err(|error| DriverError::failed(format!("Unable to secure the Chromium profile: {error}")))?;
    }
    for sub in ["tmp","config","cache","data"] {
        let _ = std::fs::create_dir_all(profile.join(sub));
    }
    Ok(profile)
}

/// Launch the installed Chromium, read its DevTools endpoint from stderr, and connect the
/// CDP handler. Every failure path kills and reaps the child; no browser outlives a bound.
async fn launch_browser(launch_limit: Duration) -> Result<BrowserHandle, DriverError> {
    let executable = discover_browser()?;
    let profile = make_profile()?;
    let mut command = Command::new(&executable);
    awui_core::process::hide_async_window(&mut command);
    command
        .args(chromium_args(&profile))
        // Not the profile: Chromium's cwd would pin the directory and defeat teardown.
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .env_clear()
        .kill_on_drop(true);
    for (name, value) in browser_env(&profile) {
        command.env(name, value);
    }
    // Its own process group: some packages (Brave's) start the browser from a shell script that waits for it instead of
    // becoming it, so stopping the child alone would leave the browser behind. `end_group` stops the whole group.
    #[cfg(unix)]
    command.process_group(0);
    #[cfg(target_os = "linux")]
    unsafe {
        // Chromium is our child for the server's whole life. If the server dies without
        // running teardown, the kernel kills the browser with it; no browser may outlive
        // its owner. `pre_exec` runs after fork and before exec, so only async-signal-safe
        // work (one prctl call) is here.
        command.pre_exec(|| {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    // The signal above follows the thread that started the child, so that thread must be one that never ends.
    let runtime = tokio::runtime::Handle::current();
    let started = awui_core::process::on_spawner(move || {
        let _entered = runtime.enter();
        command.spawn()
    });
    let mut child = match started {
        Ok(child) => child,
        Err(error) => {
            let _ = std::fs::remove_dir_all(&profile);
            let message = format!("HTML preview is unavailable: Chromium could not start ({}): {error}", executable.display());
            return Err(match error.kind() {
                std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied => DriverError::browser_missing(message),
                _ => DriverError::failed(message),
            });
        }
    };
    let Some(stderr) = child.stderr.take() else {
        end_group(&child);
        let _ = child.kill().await;
        let _ = child.wait().await;
        let _ = std::fs::remove_dir_all(&profile);
        return Err(DriverError::failed("Chromium did not provide a stderr channel"));
    };
    let (endpoint, reader, _tail) = match read_endpoint(stderr, launch_limit).await {
        Ok(found) => found,
        Err((message, tail)) => {
            end_group(&child);
            let _ = child.kill().await;
            let _ = child.wait().await;
            let _ = std::fs::remove_dir_all(&profile);
            return Err(DriverError::failed(format!("{message}{}", tail_suffix(&tail))));
        }
    };
    // Chromium keeps writing diagnostics for its whole life; drain them so the pipe never blocks.
    let _ = tokio::spawn(async move {
        let mut reader = reader;
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
        }
    });
    let config = HandlerConfig {
        ignore_https_errors: false,
        ignore_invalid_messages: true,
        viewport: Some(Viewport { width: PREVIEW_WIDTH, height: PREVIEW_HEIGHT, device_scale_factor: Some(1.0), emulating_mobile: false, is_landscape: false, has_touch: false }),
        context_ids: Vec::new(),
        request_timeout: launch_limit.max(ACTION_TIMEOUT),
        request_intercept: true,
        cache_enabled: false,
    };
    match chromiumoxide::Browser::connect_with_config(endpoint.clone(), config).await {
        Ok((browser, handler)) => {
            let alive = Arc::new(AtomicBool::new(true));
            let task_alive = Arc::clone(&alive);
            let task = tokio::spawn(async move {
                let mut handler = handler;
                while let Some(event) = handler.next().await {
                    if event.is_err() { break }
                }
                task_alive.store(false, Ordering::SeqCst);
            });
            Ok(BrowserHandle { browser: Arc::new(browser), alive, handler: task.abort_handle(), child, profile })
        }
        Err(error) => {
            end_group(&child);
            let _ = child.kill().await;
            let _ = child.wait().await;
            let _ = std::fs::remove_dir_all(&profile);
            Err(DriverError::failed(format!("Chromium's DevTools endpoint could not be reached: {error}")))
        }
    }
}

/// Read stderr until the DevTools websocket line appears; return the URL, the reader to
/// keep draining, and the last lines (for a bounded cause when the process exits first).
async fn read_endpoint(stderr: ChildStderr, limit: Duration) -> Result<(String, BufReader<ChildStderr>, Vec<String>), (String, Vec<String>)> {
    let mut reader = BufReader::new(stderr);
    let mut tail: Vec<String> = Vec::new();
    let read = async {
        let mut line = String::new();
        loop {
            line.clear();
            let taken = reader.read_line(&mut line).await.map_err(|error| error.to_string())?;
            if taken == 0 {
                return Err("Chromium exited before its DevTools endpoint appeared".to_string());
            }
            if let Some(at) = line.find("DevTools listening on ") {
                return Ok(line[at + "DevTools listening on ".len()..].trim().to_string());
            }
            if tail.len() < LAUNCH_TAIL_LINES {
                let trimmed = line.trim();
                if !trimmed.is_empty() { tail.push(trimmed.to_string()) }
            }
        }
    };
    match tokio::time::timeout(limit, read).await {
        Ok(Ok(endpoint)) => Ok((endpoint, reader, tail)),
        Ok(Err(message)) => Err((message, tail)),
        Err(_) => Err((format!("Chromium did not report its DevTools endpoint within {}s", limit.as_secs_f32()), tail)),
    }
}

fn tail_suffix(tail: &[String]) -> String {
    // A crash prints its reason first and a stack trace after it: the reason is the line worth reading.
    if let Some(fatal) = tail.iter().find(|line| line.contains(":FATAL:")) { return format!(" ({})", DriverError::one_line(fatal, 400)) }
    let last = tail.iter().rev().take(3).cloned().collect::<Vec<_>>();
    if last.is_empty() { return String::new() }
    let joined = last.into_iter().rev().collect::<Vec<_>>().join("; ");
    format!(" (last output: {})", DriverError::one_line(&joined, 400))
}

/// Stop a private or shared browser: close over CDP, abort the reader, kill and reap the
/// child, and remove its profile. Each step is bounded so teardown never hangs.
/// Kill everything in a browser's own process group. Only while the child is not yet reaped: after that its number may
/// belong to another program.
fn end_group(child: &Child) {
    #[cfg(unix)]
    if let Some(pid) = child.id() {
        unsafe { libc::kill(-(pid as libc::pid_t), libc::SIGKILL); }
    }
    #[cfg(not(unix))]
    let _ = child;
}

async fn stop_browser(mut handle: BrowserHandle) {
    handle.alive.store(false, Ordering::SeqCst);
    let _ = tokio::time::timeout(Duration::from_secs(1), handle.browser.execute(CloseParams::default())).await;
    handle.handler.abort();
    end_group(&handle.child);
    let _ = tokio::time::timeout(Duration::from_secs(2), async {
        let _ = handle.child.kill().await;
        let _ = handle.child.wait().await;
    }).await;
}

// --- The shared action browser: launch on first use, idle close after a minute ---

async fn ensure_shared_browser() -> Result<Arc<Browser>, DriverError> {
    if let Some(browser) = browser_arc() {
        return Ok(browser);
    }
    let _guard = launch_lock().lock().await;
    if let Some(browser) = browser_arc() {
        return Ok(browser);
    }
    let handle = launch_browser(ACTION_TIMEOUT).await.map_err(|error| DriverError::action("browser_execution_failed", error.message))?;
    let browser = Arc::clone(&handle.browser);
    {
        let mut state = shared();
        state.browser = Some(handle);
        state.idle = state.idle.wrapping_add(1);
    }
    BROWSER_UP.store(true, Ordering::SeqCst);
    Ok(browser)
}

/// Arm the minute-long idle close when no page is live. The epoch disarms a timer the
/// moment any other page use bumps it, so a live context is never cut off mid-action.
fn arm_idle() {
    let epoch = {
        let mut state = shared();
        if !state.pages.is_empty() || state.browser.is_none() {
            return;
        }
        state.idle = state.idle.wrapping_add(1);
        state.idle
    };
    let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
    runtime.spawn(async move {
        tokio::time::sleep(IDLE_CLOSE).await;
        let handle = {
            let mut state = shared();
            if state.idle != epoch || !state.pages.is_empty() {
                return;
            }
            state.idle = state.idle.wrapping_add(1);
            state.browser.take()
        };
        if let Some(handle) = handle {
            BROWSER_UP.store(false, Ordering::SeqCst);
            stop_browser(handle).await;
        }
    });
}

fn page_for(key: &str) -> Option<Arc<LivePage>> {
    shared().pages.get(key).cloned()
}

async fn lane_for(key: &str) -> Arc<tokio::sync::Mutex<()>> {
    let mut state = shared();
    Arc::clone(state.lanes.entry(key.to_string()).or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))))
}

/// Dispose one page's context and take it out of the maps; the shared browser stays for
/// any other page. An absent page is a no-op, so close is idempotent.
async fn close_key(key: &str) {
    let page = {
        let mut state = shared();
        state.order.retain(|held| held != key);
        state.pages.remove(key)
    };
    if let Some(page) = page {
        if let Some(browser) = browser_arc() {
            let _ = tokio::time::timeout(ACTION_TIMEOUT, browser.dispose_browser_context(page.context.clone())).await;
        }
    }
    arm_idle();
}

/// Open (or reuse) the one page for a key, serving only its stored HTML from the fixed
/// origin. A fresh context per page means no cookie, storage or profile is shared.
async fn open_page(key: &str, html: &str, theme: Option<&Value>) -> Result<Arc<LivePage>, DriverError> {
    bump_idle();
    if let Some(page) = page_for(key) {
        return Ok(page);
    }
    let browser = ensure_shared_browser().await?;
    let context = browser.create_browser_context(CreateBrowserContextParams::builder().build()).await.map_err(|error| {
        DriverError::action("browser_execution_failed", format!("Unable to create the action context: {error}"))
    })?;
    let opened = open_context_page(&browser, context.clone(), html, theme).await;
    let live = match opened {
        Ok(live) => Arc::new(live),
        Err(error) => {
            let _ = tokio::time::timeout(ACTION_TIMEOUT, browser.dispose_browser_context(context)).await;
            arm_idle();
            return Err(error);
        }
    };
    let mut evicted = None;
    {
        let mut state = shared();
        state.pages.insert(key.to_string(), Arc::clone(&live));
        state.order.push_back(key.to_string());
        state.idle = state.idle.wrapping_add(1);
        while state.order.len() > MAX_LIVE_PAGES {
            let Some(oldest) = state.order.pop_front() else { break };
            if oldest != key {
                if let Some(page) = state.pages.remove(&oldest) {
                    state.lanes.remove(&oldest);
                    evicted = Some(page);
                    break;
                }
            }
        }
    }
    if let Some(page) = evicted {
        let _ = tokio::time::timeout(ACTION_TIMEOUT, browser.dispose_browser_context(page.context.clone())).await;
    }
    Ok(live)
}

/// The CDP side of opening one page: event listeners first (so no request can slip past),
/// the stored document intercepted at the fixed origin, and the theme fragment when the
/// action will read the themed page.
async fn open_context_page(browser: &Browser, context: BrowserContextId, html: &str, theme: Option<&Value>) -> Result<LivePage, DriverError> {
    let params = CreateTargetParams::builder().url("about:blank").browser_context_id(context.clone()).build().map_err(|error| {
        DriverError::action("browser_execution_failed", format!("Unable to create the action page: {error}"))
    })?;
    let page = browser.new_page(params).await.map_err(|error| {
        DriverError::action("browser_execution_failed", format!("Unable to create the action page: {error}"))
    })?;
    let logs = Arc::new(StdMutex::new(Vec::new()));
    let mut tasks = Vec::new();
    tasks.push(spawn_console_reader(&page, Arc::clone(&logs)).await?);
    tasks.push(spawn_error_reader(&page, Arc::clone(&logs)).await?);
    tasks.push(spawn_interception(&page, html.to_string()).await?);
    let url = match theme {
        Some(theme) if theme.as_object().is_some_and(|theme| !theme.is_empty()) => format!("{PREVIEW_URL}{}", theme_fragment(theme)),
        _ => PREVIEW_URL.to_string(),
    };
    page.goto(url.as_str()).await.map_err(page_execution_error)?;
    wait_ready(&page, true).await?;
    Ok(LivePage { context, page, logs, tasks })
}

async fn spawn_console_reader(page: &Page, logs: Arc<StdMutex<Vec<String>>>) -> Result<AbortHandle, DriverError> {
    let mut events = page.event_listener::<EventConsoleApiCalled>().await.map_err(page_execution_error)?;
    Ok(tokio::spawn(async move {
        while let Some(event) = events.next().await {
            push_log(&logs, console_text(&event.args), ACTION_CONSOLE_LINES, ACTION_CONSOLE_LINE);
        }
    }).abort_handle())
}

async fn spawn_error_reader(page: &Page, logs: Arc<StdMutex<Vec<String>>>) -> Result<AbortHandle, DriverError> {
    let mut events = page.event_listener::<EventExceptionThrown>().await.map_err(page_execution_error)?;
    Ok(tokio::spawn(async move {
        while let Some(event) = events.next().await {
            let details = &event.exception_details;
            let text = details.exception.as_ref().and_then(|object| object.description.clone()).unwrap_or_else(|| details.text.clone());
            push_log(&logs, text, ACTION_CONSOLE_LINES, ACTION_CONSOLE_LINE);
        }
    }).abort_handle())
}

/// The only content source: exact-origin requests are fulfilled from memory, everything
/// else (a subresource, a form, a popup, a redirect) is aborted before the network.
async fn spawn_interception(page: &Page, html: String) -> Result<AbortHandle, DriverError> {
    let page = page.clone();
    let mut events = page.event_listener::<EventRequestPaused>().await.map_err(page_execution_error)?;
    Ok(tokio::spawn(async move {
        while let Some(event) = events.next().await {
            if serves_url(&event.request.url) {
                let command = FulfillRequestParams::builder()
                    .request_id(event.request_id.clone())
                    .response_code(200i64)
                    .response_header(HeaderEntry::new("Content-Type", "text/html; charset=utf-8"))
                    .response_header(HeaderEntry::new("Content-Security-Policy", CSP))
                    .response_header(HeaderEntry::new("X-Content-Type-Options", "nosniff"))
                    .body(BASE64_STANDARD.encode(html.as_bytes()))
                    .build();
                if let Ok(command) = command {
                    let _ = page.execute(command).await;
                }
            } else {
                let _ = page.execute(FailRequestParams::new(event.request_id.clone(), ErrorReason::Aborted)).await;
            }
        }
    }).abort_handle())
}

/// The exact fixed origin is the only URL this driver serves; `/secret`, a fragment-only
/// path or a remote URL all take the abort path.
fn serves_url(url: &str) -> bool {
    url == PREVIEW_URL
}

fn push_log(logs: &StdMutex<Vec<String>>, text: String, cap: usize, line_max: usize) {
    let line = DriverError::one_line(&text, line_max);
    if line.is_empty() {
        return;
    }
    if let Ok(mut logs) = logs.lock() {
        if logs.len() < cap {
            logs.push(line);
        }
    }
}

fn console_text(args: &[RemoteObject]) -> String {
    args.iter().map(|argument| {
        argument.value.as_ref().map(|value| match value {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        }).or_else(|| argument.description.clone()).or_else(|| argument.unserializable_value.as_ref().map(|value| value.as_ref().to_string())).unwrap_or_default()
    }).collect::<Vec<_>>().join(" ")
}

fn page_execution_error(error: CdpError) -> DriverError {
    DriverError::action("browser_execution_failed", error.to_string())
}

/// A JS refusal our own fixed script threw as `AWUI_ERR:<code>:<message>`; anything else
/// is a real browser execution failure (an invalid selector, a dead context, a timeout).
fn script_error(error: CdpError) -> DriverError {
    if let CdpError::JavascriptException(details) = &error {
        let text = details.exception.as_ref().and_then(|object| object.description.clone()).unwrap_or_else(|| details.text.clone());
        if let Some((_, rest)) = text.split_once("AWUI_ERR:") {
            if let Some((code, message)) = rest.split_once(':') {
                let code = match code {
                    "selector_ambiguous" => "selector_ambiguous",
                    "navigation_blocked" => "navigation_blocked",
                    "not_editable" => "not_editable",
                    "invalid_input" => "invalid_input",
                    _ => "browser_execution_failed",
                };
                return DriverError::action(code, message);
            }
        }
        return DriverError::action("browser_execution_failed", text);
    }
    page_execution_error(error)
}

/// Wait for the page's own parse: `interactive` is Playwright's domcontentloaded, `complete`
/// is the load a preview waits out. A loop that never yields is caught by the outer deadline.
async fn wait_ready(page: &Page, interactive_is_enough: bool) -> Result<(), DriverError> {
    let prefix = format!("{PREVIEW_URL}#");
    loop {
        let state: Value = page.evaluate_expression("({ href: location.href, ready: document.readyState })").await.map_err(script_error)?.into_value().map_err(|error| DriverError::action("browser_execution_failed", error.to_string()))?;
        let href = state["href"].as_str().unwrap_or("");
        // The previous about:blank context also reports "complete"; the fixed origin is
        // what proves the fulfilled document is the one whose parse we are waiting on.
        if href == PREVIEW_URL || href.starts_with(&prefix) {
            let ready = state["ready"].as_str().unwrap_or("");
            if ready == "complete" || (interactive_is_enough && ready == "interactive") {
                return Ok(());
            }
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

// --- The fixed scripts: DOM reads and bounded control manipulation, never page-supplied ---

async fn current_elements(page: &Page, selector: Option<&str>) -> Result<Vec<Value>, DriverError> {
    let selector = selector.unwrap_or("button, a[role='button'], input, textarea, select,[role='button'],[role='textbox']");
    let expression = format!(
        "(() => {{ const nodes = Array.from(document.querySelectorAll({selector})); return nodes.slice(0,40).map((node) => {{ const tag = node.tagName.toLowerCase(); const name = tag === 'input' ? (node.getAttribute('id') || node.getAttribute('name') || node.value) : tag === 'textarea' ? (node.value || node.id || node.getAttribute('name')) : (node.getAttribute('aria-label') || (node.textContent || '').replace(/\\s+/g, ' ').trim().slice(0, 80) || node.id || tag); return {{ role: node.getAttribute('role') || tag, label: typeof name === 'string' ? name.slice(0, 200) : '(unnamed control)', selector: node.id ? '#' + node.id : tag }}; }}); }})()",
        selector = serde_json::to_string(selector).unwrap_or_else(|_| "\"*\"".into())
    );
    let elements: Vec<Value> = page.evaluate_expression(expression.as_str()).await.map_err(script_error)?.into_value().map_err(|error| DriverError::action("browser_execution_failed", error.to_string()))?;
    Ok(elements.into_iter().take(40).collect())
}

async fn click_point(page: &Page, selector: &str) -> Result<(f64, f64), DriverError> {
    let expression = format!(
        "(() => {{ const nodes = Array.from(document.querySelectorAll({selector})); if (nodes.length !== 1) throw new Error('AWUI_ERR:selector_ambiguous:That selector must match exactly one actionable control in this page'); const node = nodes[0]; const href = node.getAttribute('href'); if (href !== null && href !== '') throw new Error('AWUI_ERR:navigation_blocked:Links that navigate away from this agent\\'s preview are not supported; request only a control local to this page'); node.scrollIntoView({{ block: 'center', inline: 'center' }}); const style = getComputedStyle(node); const rect = node.getBoundingClientRect(); if (rect.width <= 0 || rect.height <= 0 || style.visibility === 'hidden' || style.display === 'none') throw new Error('AWUI_ERR:browser_execution_failed:The control is not visible'); return {{ x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 }}; }})()",
        selector = serde_json::to_string(selector).unwrap_or_else(|_| "\"\"".into())
    );
    let point: Value = page.evaluate_expression(expression.as_str()).await.map_err(script_error)?.into_value().map_err(|error| DriverError::action("browser_execution_failed", error.to_string()))?;
    let x = point["x"].as_f64().unwrap_or(0.0);
    let y = point["y"].as_f64().unwrap_or(0.0);
    Ok((x, y))
}

async fn fill_prepare(page: &Page, selector: &str) -> Result<String, DriverError> {
    let expression = format!(
        "(() => {{ const nodes = Array.from(document.querySelectorAll({selector})); if (nodes.length !== 1) throw new Error('AWUI_ERR:selector_ambiguous:That selector must match exactly one editable input'); const node = nodes[0]; const tag = node.tagName.toLowerCase(); const editable = ['input','textarea','select'].includes(tag) || node.getAttribute('contenteditable') === 'true' || node.getAttribute('iscontenteditable') === 'true'; if (!editable) throw new Error('AWUI_ERR:not_editable:This control is not a standard input, select, editable textarea or contenteditable element'); node.focus(); if (tag === 'select') return 'select'; if (node.getAttribute('contenteditable') === 'true' || node.getAttribute('iscontenteditable') === 'true') {{ const range = document.createRange(); range.selectNodeContents(node); const selection = getSelection(); selection.removeAllRanges(); selection.addRange(range); return 'text'; }} if (typeof node.select === 'function') node.select(); else if (typeof node.setSelectionRange === 'function') {{ try {{ node.setSelectionRange(0, node.value.length); }} catch (error) {{}} }} return 'text'; }})()",
        selector = serde_json::to_string(selector).unwrap_or_else(|_| "\"\"".into())
    );
    let kind: String = page.evaluate_expression(expression.as_str()).await.map_err(script_error)?.into_value().map_err(|error| DriverError::action("browser_execution_failed", error.to_string()))?;
    Ok(kind)
}

async fn choose_option(page: &Page, selector: &str, value: &str) -> Result<(), DriverError> {
    let expression = format!(
        "(() => {{ const node = document.querySelector({selector}); if (!node) throw new Error('AWUI_ERR:selector_ambiguous:That selector must match exactly one editable input'); const option = Array.from(node.options).find((option) => option.label === {value}); if (!option) throw new Error('AWUI_ERR:invalid_input:No option has that label; the field did not change'); node.value = option.value; node.dispatchEvent(new Event('input', {{ bubbles: true }})); node.dispatchEvent(new Event('change', {{ bubbles: true }})); return true; }})()",
        selector = serde_json::to_string(selector).unwrap_or_else(|_| "\"\"".into()),
        value = serde_json::to_string(value).unwrap_or_else(|_| "\"\"".into())
    );
    page.evaluate_expression(expression.as_str()).await.map_err(script_error)?;
    Ok(())
}

async fn scroll_by(page: &Page, amount: i64) -> Result<(), DriverError> {
    page.evaluate_expression(format!("(() => {{ globalThis.scrollBy(0, {amount}); return true; }})()").as_str()).await.map_err(script_error)?;
    Ok(())
}

/// The validated theme as the frame's own message event; no caller-supplied script.
async fn apply_theme(page: &Page, theme: &Value) -> Result<(), DriverError> {
    let data = serde_json::to_string(theme).unwrap_or_else(|_| "{}".into());
    let expression = format!("(() => {{ globalThis.dispatchEvent(new globalThis.MessageEvent('message', {{ data: {{ method: {}, theme: {data} }} }})); return true; }})()", serde_json::to_string(THEME_MESSAGE).unwrap_or_else(|_| "\"\"".into()));
    page.evaluate_expression(expression.as_str()).await.map_err(script_error)?;
    Ok(())
}

async fn screenshot(page: &Page) -> Result<String, DriverError> {
    let params = ScreenshotParams::builder().format(CaptureScreenshotFormat::Png).build();
    let bytes = page.screenshot(params).await.map_err(page_execution_error)?;
    Ok(BASE64_STANDARD.encode(bytes))
}

/// `encodeURIComponent`'s safe set, used for the theme fragment the bootstrap reads.
fn theme_fragment(theme: &Value) -> String {
    let json = serde_json::to_string(theme).unwrap_or_else(|_| "{}".into());
    let mut encoded = String::with_capacity(json.len());
    for byte in json.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')') {
            encoded.push(byte as char);
        } else {
            encoded.push('%');
            encoded.push_str(&format!("{byte:02X}"));
        }
    }
    format!("#{THEME_FRAGMENT}={encoded}")
}

/// The preview's `:root` rule, sanitized exactly as render-preview.ts's themeVariableCss.
fn theme_variable_css(theme: &Value, appearance: &str) -> String {
    let mut rules = Vec::new();
    for key in THEME_KEYS {
        let Some(raw) = theme.get(key).and_then(Value::as_str).filter(|value| !value.is_empty() && value.len() <= 1000) else { continue };
        let value = raw.chars().filter(|character| !matches!(character, ';' | '{' | '}' | '<' | '>')).collect::<String>();
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        rules.push(format!("{key}:{value};"));
        if rules.len() >= 20 {
            break;
        }
    }
    format!(":root{{color-scheme:{};{}}}", if appearance == "light" { "light" } else { "dark" }, rules.join(""))
}

async fn inject_style(page: &Page, css: &str) -> Result<(), DriverError> {
    let expression = format!(
        "(() => {{ const style = document.createElement('style'); style.textContent = {}; (document.head || document.documentElement).appendChild(style); return true; }})()",
        serde_json::to_string(css).unwrap_or_else(|_| "\"\"".into())
    );
    page.evaluate_expression(expression.as_str()).await.map_err(script_error)?;
    Ok(())
}

// --- Public surface consumed by the routes ---

/// A capture of the whole page as a client's own frame would show it: the frame's width in CSS pixels and the screen's
/// pixel ratio. The desktop client has no web view, so this picture is how it draws the page.
#[derive(Clone, Copy, Debug)]
pub struct Fit { pub width: u32, pub scale: f64 }

/// The page heights a fitted capture keeps to, the same range a web frame has (`HTML_RENDER_MIN_HEIGHT`/`MAX`).
const FIT_HEIGHTS: std::ops::RangeInclusive<f64> = 80.0..=2000.0;
/// The window a fitted page first lays out in, before its own height is read.
const FIT_START_HEIGHT: u32 = 150;

/// Render one stored page to a PNG, in a private browser closed when the run ends. Without a `fit` it is a fixed
/// desktop window.
pub async fn preview(_state_dir: &Path, html: &str, theme: &Value, appearance: &str, fit: Option<Fit>) -> Result<Preview, DriverError> {
    if html.trim().is_empty() {
        return Err(DriverError::failed("HTML preview needs a document"));
    }
    let handle = launch_browser(LAUNCH_TIMEOUT).await?;
    let result = tokio::time::timeout(PREVIEW_TIMEOUT, render_preview(&handle.browser, html, theme, appearance, fit)).await;
    stop_browser(handle).await;
    match result {
        Ok(Ok(preview)) => Ok(preview),
        Ok(Err(error)) => Err(error),
        Err(_) => Err(DriverError::timeout("HTML preview did not finish within 8s")),
    }
}

async fn render_preview(browser: &Browser, html: &str, theme: &Value, appearance: &str, fit: Option<Fit>) -> Result<Preview, DriverError> {
    let context = browser.create_browser_context(CreateBrowserContextParams::builder().build()).await.map_err(page_execution_error)?;
    let params = CreateTargetParams::builder().url("about:blank").browser_context_id(context.clone()).build().map_err(|error| DriverError::failed(error.to_string()))?;
    let page = browser.new_page(params).await.map_err(page_execution_error)?;
    let logs = Arc::new(StdMutex::new(Vec::new()));
    let mut tasks = Vec::new();
    tasks.push(spawn_preview_console(&page, Arc::clone(&logs)).await?);
    tasks.push(spawn_preview_errors(&page, Arc::clone(&logs)).await?);
    tasks.push(spawn_interception(&page, html.to_string()).await?);
    if let Some(fit) = fit { size_window(&page, fit, FIT_START_HEIGHT).await?; }
    // The fragment is what the live frame gives the page's bootstrap, so the capture starts from the same base styles
    // (the theme's background and font), not a browser's white page.
    let payload = serde_json::json!({ "appearance": if appearance == "light" { "light" } else { "dark" }, "variables": theme });
    page.goto(format!("{PREVIEW_URL}{}", theme_fragment(&payload))).await.map_err(page_execution_error)?;
    wait_ready(&page, false).await?;
    inject_style(&page, &theme_variable_css(theme, appearance)).await?;
    let (mut width, mut height) = (PREVIEW_WIDTH, PREVIEW_HEIGHT);
    if let Some(fit) = fit {
        let content = page.evaluate_expression("Math.max(document.body ? document.body.scrollHeight : 0, document.documentElement.scrollHeight)").await.map_err(script_error)?.into_value::<f64>().unwrap_or(0.0);
        (width, height) = (fit.width, content.ceil().clamp(*FIT_HEIGHTS.start(), *FIT_HEIGHTS.end()) as u32);
        size_window(&page, fit, height).await?;
        // Two frames: the resize, then whatever the page draws in answer to it (a chart on its canvas); and a moment for
        // an entrance animation, so the picture is not of a page still fading in.
        let settled = "new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(() => done(true), 350))))";
        let settled = EvaluateParams::builder().expression(settled).await_promise(true).return_by_value(true).build().map_err(DriverError::failed)?;
        page.evaluate_expression(settled).await.map_err(script_error)?;
    }
    let image_base64 = screenshot(&page).await?;
    for task in tasks {
        task.abort();
    }
    Ok(Preview { image_base64, console: logs.lock().map(|logs| logs.clone()).unwrap_or_default(), width, height })
}

/// Give the page a window of the frame's width and this height, in the client's own pixel ratio.
async fn size_window(page: &Page, fit: Fit, height: u32) -> Result<(), DriverError> {
    page.execute(SetDeviceMetricsOverrideParams::new(i64::from(fit.width), i64::from(height), fit.scale, false)).await.map_err(page_execution_error)?;
    Ok(())
}

async fn spawn_preview_console(page: &Page, logs: Arc<StdMutex<Vec<String>>>) -> Result<AbortHandle, DriverError> {
    let mut events = page.event_listener::<EventConsoleApiCalled>().await.map_err(page_execution_error)?;
    Ok(tokio::spawn(async move {
        while let Some(event) = events.next().await {
            push_log(&logs, console_text(&event.args), PREVIEW_CONSOLE_LINES, PREVIEW_CONSOLE_LINE);
        }
    }).abort_handle())
}

async fn spawn_preview_errors(page: &Page, logs: Arc<StdMutex<Vec<String>>>) -> Result<AbortHandle, DriverError> {
    let mut events = page.event_listener::<EventExceptionThrown>().await.map_err(page_execution_error)?;
    Ok(tokio::spawn(async move {
        while let Some(event) = events.next().await {
            let details = &event.exception_details;
            let text = details.exception.as_ref().and_then(|object| object.description.clone()).unwrap_or_else(|| details.text.clone());
            push_log(&logs, text, PREVIEW_CONSOLE_LINES, PREVIEW_CONSOLE_LINE);
        }
    }).abort_handle())
}

/// Perform one page action, serialized per chat/render page.
pub async fn action(_state_dir: &Path, request: ActionRequest<'_>) -> Result<ActionReport, DriverError> {
    let key = format!("{}:{}", request.chat_id, request.render_id);
    let lane = lane_for(&key).await;
    let _guard = lane.lock().await;
    let action = request.input.get("action").and_then(Value::as_str).unwrap_or("");
    let themed = matches!(action, "snapshot" | "screenshot");
    let theme = request.input.get("theme").filter(|_| themed);
    let work = async {
        let live = open_page(&key, request.html, request.input.get("theme").filter(|_| themed)).await?;
        if themed {
            if let Some(theme) = theme {
                if theme.as_object().is_some_and(|theme| !theme.is_empty()) {
                    apply_theme(&live.page, theme).await?;
                }
            }
        }
        let elements = execute(&live.page, request.input).await?;
        let console = live.logs.lock().map(|logs| logs.clone()).unwrap_or_default();
        let image_base64 = if action == "screenshot" { Some(screenshot(&live.page).await?) } else { None };
        Ok::<ActionReport, DriverError>(ActionReport { elements, console, image_base64 })
    };
    match tokio::time::timeout(ACTION_TIMEOUT, work).await {
        Ok(result) => result,
        Err(_) => {
            // The page may be looping in a script; never hand the next action a corrupt lane.
            close_key(&key).await;
            Err(DriverError::timeout("The page action did not finish within its 6s deadline"))
        }
    }
}

async fn execute(page: &Page, input: &Value) -> Result<Vec<Value>, DriverError> {
    let action = input.get("action").and_then(Value::as_str).unwrap_or("");
    match action {
        "snapshot" => current_elements(page, input.get("selector").and_then(Value::as_str)).await,
        "click" => {
            let selector = input.get("selector").and_then(Value::as_str).unwrap_or("");
            let (x, y) = click_point(page, selector).await?;
            page.click(chromiumoxide::layout::Point::new(x, y)).await.map_err(script_error)?;
            current_elements(page, None).await
        }
        "fill" => {
            let selector = input.get("selector").and_then(Value::as_str).unwrap_or("");
            let value = input.get("value").and_then(Value::as_str).unwrap_or("");
            let kind = fill_prepare(page, selector).await?;
            if kind == "select" {
                choose_option(page, selector, value).await?;
            } else {
                page.execute(InsertTextParams::new(value)).await.map_err(script_error)?;
            }
            current_elements(page, None).await
        }
        "scroll" => {
            scroll_by(page, input.get("amount").and_then(Value::as_i64).unwrap_or(0)).await?;
            current_elements(page, None).await
        }
        _ => current_elements(page, None).await,
    }
}

/// The route-facing `close`: dispose this page's context, keep the shared browser. An
/// absent browser means no page was ever opened, so closing is acknowledged idempotently.
pub async fn close_page(_state_dir: &Path, chat_id: &str, render_id: &str) -> Result<(), DriverError> {
    let key = format!("{chat_id}:{render_id}");
    let lane = lane_for(&key).await;
    let guard = lane.lock().await;
    close_key(&key).await;
    shared().lanes.remove(&key);
    drop(guard);
    arm_idle();
    Ok(())
}

/// Close every live page a chat held. Called from `Chats`' dispose hook; no answer is
/// needed, and an absent browser means nothing was live.
pub fn close_chat_pages(chat_id: &str) {
    let prefix = format!("{chat_id}:");
    let keys: Vec<String> = {
        let state = shared();
        state.pages.keys().chain(state.lanes.keys()).filter(|key| key.starts_with(&prefix)).cloned().collect()
    };
    if keys.is_empty() {
        return;
    }
    let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
    runtime.spawn(async move {
        for key in keys {
            let lane = lane_for(&key).await;
            let guard = lane.lock().await;
            close_key(&key).await;
            shared().lanes.remove(&key);
            drop(guard);
        }
        arm_idle();
    });
}

/// Whether the shared action browser is held right now (tests and diagnostics).
pub fn browser_running() -> bool {
    BROWSER_UP.load(Ordering::SeqCst)
}

/// The shared browser's process id, for a test that checks the process it actually started.
pub fn browser_process_id() -> Option<u32> {
    shared().browser.as_ref().and_then(|handle| handle.child.id())
}

/// Shut the shared browser down and fail anything in flight; used by tests and teardown.
pub fn shutdown() {
    let handle = {
        let mut state = shared();
        state.idle = state.idle.wrapping_add(1);
        state.lanes.clear();
        state.order.clear();
        state.pages.clear();
        state.browser.take()
    };
    BROWSER_UP.store(false, Ordering::SeqCst);
    let Some(mut handle) = handle else { return };
    handle.alive.store(false, Ordering::SeqCst);
    handle.handler.abort();
    // SIGKILL is synchronous, so a test that calls shutdown sees a dead process at once;
    // the spawn only reaps and removes the profile. If the runtime is already gone, the
    // handle's kill_on_drop and Drop still stop the child and remove the profile.
    end_group(&handle.child);
    let _ = handle.child.start_kill();
    if let Ok(runtime) = tokio::runtime::Handle::try_current() {
        runtime.spawn(async move {
            let _ = handle.child.wait().await;
            drop(handle);
        });
    }
}

/// Keep a screenshot in the bounded image store, which decodes and hashes the bytes.
pub fn remember_png(base64: &str) -> Option<Value> {
    awui_core::image_store::remember_image("image/png", base64)
}

/// Read a stored page back; the store's own MAX_BYTES bound is the oversized-page refusal.
pub fn read_page(state_dir: &Path, render_id: &str) -> Option<String> {
    html_render::read(state_dir, render_id)
}

pub fn preview_origin() -> &'static str {
    PREVIEW_URL
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[cfg(unix)]
    #[test]
    fn a_long_temp_folder_leaves_room_for_chromiums_lock_socket() {
        for temp in ["/tmp", "/home/runner/work/_temp", "/var/folders/zz/zyxvpxvq6csfxvn_n0000000000000/T"] {
            let socket = profile_root(PathBuf::from(temp)).join(format!("awui-chromium-{:016x}", u64::MAX)).join("tmp/org.chromium.Chromium.XXXXXX/SingletonSocket");
            assert!(socket.as_os_str().len() < 104, "{}", socket.display());
        }
        assert_eq!(profile_root(PathBuf::from("/run/tmp")), PathBuf::from("/run/tmp"));
    }

    #[test]
    fn a_crash_is_told_by_its_reason_not_its_stack() {
        let tail = ["[1:1:FATAL:x.cc:1] Socket path too long".to_string(), "#0 0x1".into(), "#1 0x2".into(), "#2 0x3".into(), "[end of stack trace]".into()];
        assert!(tail_suffix(&tail).contains("Socket path too long"));
        assert!(!tail_suffix(&tail).contains("stack trace"));
    }

    #[test]
    fn error_codes_match_the_typescript_golden() {
        assert_eq!(DriverError::browser_missing("x").status, axum::http::StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(DriverError::browser_missing("x").code, "browser_missing");
        assert_eq!(DriverError::timeout("x").code, "timeout");
        assert_eq!(DriverError::timeout("x").status, axum::http::StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(DriverError::action("navigation_blocked", "x").code, "navigation_blocked");
        assert_eq!(DriverError::action("selector_ambiguous", "x").status, axum::http::StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[test]
    fn the_preview_theme_is_sanitized_like_the_golden() {
        let css = theme_variable_css(&json!({"--bg": "#202020;body{display:none}", "--text": "red", "--unknown": "nope"}), "dark");
        assert!(css.starts_with(":root{color-scheme:dark;"));
        assert!(css.contains("--bg:#202020bodydisplay:none;"), "{css}");
        assert!(css.contains("--text:red;"));
        assert!(!css.contains("--unknown"));
    }

    #[test]
    fn only_the_exact_fixed_origin_is_served() {
        assert!(serves_url(PREVIEW_URL));
        assert!(!serves_url("http://preview.awui/secret"));
        assert!(!serves_url("http://preview.awui"));
        assert!(!serves_url("https://example.com/"));
        assert!(!serves_url("data:text/html,x"));
    }

    #[test]
    fn a_theme_fragment_is_percent_encoded_and_only_the_bootstrap() {
        let fragment = theme_fragment(&json!({"--bg": "#fff"}));
        assert!(fragment.starts_with("#awui-theme="));
        assert!(!fragment.contains(' '));
        assert!(preview_origin() == "http://preview.awui/");
    }

    #[test]
    fn a_missing_explicit_browser_is_refused_before_any_spawn() {
        let previous = std::env::var("AWUI_BROWSER").ok();
        unsafe { std::env::set_var("AWUI_BROWSER", "/nonexistent/awui-no-chromium") };
        assert!(discover_browser().is_err());
        assert!(!chromium_installed());
        match previous {
            Some(value) => unsafe { std::env::set_var("AWUI_BROWSER", value) },
            None => unsafe { std::env::remove_var("AWUI_BROWSER") },
        }
    }

    #[test]
    fn the_child_environment_never_carries_a_chat_token() {
        let profile = std::env::temp_dir().join("awui-render-env-test");
        let names: Vec<String> = browser_env(&profile).into_iter().map(|(name, _)| name.to_string_lossy().to_string()).collect();
        assert!(!names.iter().any(|name| name.starts_with("AWUI_")));
        assert!(!names.iter().any(|name| name.contains("TOKEN") || name.contains("SECRET") || name.contains("KEY")));
        assert!(names.iter().any(|name| name == "HOME"));
        let args = chromium_args(&profile);
        assert!(args.iter().any(|arg| arg == "--remote-debugging-port=0"));
        assert!(!args.iter().any(|arg| arg.contains("awui-render-token")));
    }
}
