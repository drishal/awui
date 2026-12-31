//! Request trust and authentication (`src/server/security.ts`, `src/server/auth.ts`):
//! which Host is this server, whether a request comes from this machine, the
//! password sign-in with its host-bound HttpOnly cookie, the per-address lockout,
//! and the list of sessions signed out before their cookie expired.
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::http::{HeaderMap, StatusCode};
use base64::Engine;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use awui_core::config::{Authority, parse_authority};

use crate::network::{cached_lan_hosts, is_loopback_address};

const LOOPBACK_HOSTS: [&str; 3] = ["127.0.0.1", "localhost", "[::1]"];
const PROXY_HEADERS: [&str; 6] = [
    "tailscale-user-login",
    "tailscale-user-name",
    "x-forwarded-for",
    "x-forwarded-host",
    "x-real-ip",
    "forwarded",
];
const COOKIE_MAX_AGE_MS: i64 = 30 * 24 * 60 * 60 * 1000;
/// A guest link's cookie lives no longer than the link itself (guests.ts's 24-hour TTL).
pub const GUEST_COOKIE_MAX_AGE_MS: i64 = 24 * 60 * 60 * 1000;
const FAIL_DELAY_MS: u64 = 400;
/// Signed-out sessions remembered at once; each is a few dozen bytes.
const MAX_REVOKED: usize = 10_000;

const B64: base64::engine::general_purpose::GeneralPurpose =
    base64::engine::general_purpose::URL_SAFE_NO_PAD;
/// How `npm run set-password` writes the salt and the hash; cookies are the URL-safe kind.
const STORED: base64::engine::general_purpose::GeneralPurpose =
    base64::engine::general_purpose::STANDARD;

/// Which door a request came through, as the Host header names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostKind {
    Loopback,
    Lan,
    Remote,
}

/// The trust decision for one request: where it came from and whether it is this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trust {
    pub kind: HostKind,
    pub authority: String,
    pub local: bool,
}

/// A request the trust gate refuses, with the JSON body the TypeScript server sends.
#[derive(Debug, Clone)]
pub struct TrustRefusal {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: &'static str,
}

impl TrustRefusal {
    fn forbidden(code: &'static str, message: &'static str) -> Self {
        Self {
            status: StatusCode::FORBIDDEN,
            code,
            message,
        }
    }
}

/// A stored scrypt hash (`npm run set-password` writes the same fields).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct StoredCredentials {
    pub v: i64,
    pub username: String,
    pub salt: String,
    pub hash: String,
    #[serde(rename = "N")]
    pub n: u32,
    pub r: u32,
    pub p: u32,
    pub keylen: u32,
}

/// A credentials file the server cannot use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CredentialError(pub String);

impl std::fmt::Display for CredentialError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CredentialError {}

/// `npm run set-password`'s scrypt parameters: N = 2^15, r = 8, p = 1, 64-byte key.
pub const SCRYPT_N: u32 = 1 << 15;
pub const SCRYPT_R: u32 = 8;
pub const SCRYPT_P: u32 = 1;
pub const SCRYPT_KEYLEN: u32 = 64;

fn scrypt_hash(
    password: &str,
    salt: &[u8],
    n: u32,
    r: u32,
    p: u32,
    keylen: u32,
) -> Option<Vec<u8>> {
    let log_n = n.trailing_zeros();
    // The library takes any key length: a damaged file must not leave a key short enough to guess.
    if 1u32 << log_n != n || log_n > u8::MAX as u32 || !(10..=64).contains(&keylen) {
        return None;
    }
    let params = scrypt::Params::new(log_n as u8, r, p).ok()?;
    let mut out = vec![0u8; keylen as usize];
    scrypt::scrypt(password.as_bytes(), salt, &params, &mut out).ok()?;
    Some(out)
}

/// A scrypt hash and the check for it. The fingerprint changes with the password,
/// so a changed password voids every cookie minted under the old one.
#[derive(Debug, Clone)]
pub struct PasswordAuth {
    creds: StoredCredentials,
    fingerprint: String,
}

impl PasswordAuth {
    /// Load the stored hash. A bad file names what to do about it.
    pub fn new(creds: StoredCredentials) -> Result<Self, CredentialError> {
        if creds.v != 1
            || creds.username.is_empty()
            || creds.salt.is_empty()
            || creds.hash.is_empty()
        {
            return Err(CredentialError(
                "Credentials file is malformed; run `npm run set-password` again".to_string(),
            ));
        }
        let fingerprint = {
            let mut digest = Sha256::new();
            digest.update(creds.username.as_bytes());
            digest.update([0u8]);
            digest.update(creds.hash.as_bytes());
            B64.encode(digest.finalize())[..16].to_string()
        };
        Ok(Self { creds, fingerprint })
    }

    /// The hash for a plain password (`AUTH_PASSWORD`), salted at random.
    pub fn from_password(username: &str, password: &str) -> Self {
        let salt: [u8; 16] = rand::random();
        Self::from_password_with_salt(username, password, salt)
    }

    /// The hash for `AUTH_PASSWORD`, with the salt the install secret derives: the
    /// same password keeps the same cookie fingerprint, so a restart does not sign
    /// every device out (a new secret does).
    pub fn from_password_with_salt(username: &str, password: &str, salt: [u8; 16]) -> Self {
        let key = scrypt_hash(password, &salt, SCRYPT_N, SCRYPT_R, SCRYPT_P, SCRYPT_KEYLEN)
            .unwrap_or_default();
        let creds = StoredCredentials {
            v: 1,
            username: username.to_string(),
            salt: STORED.encode(salt),
            hash: STORED.encode(key),
            n: SCRYPT_N,
            r: SCRYPT_R,
            p: SCRYPT_P,
            keylen: SCRYPT_KEYLEN,
        };
        // The hash is always the right length for the defaults, so this cannot fail.
        Self::new(creds).unwrap_or_else(|_| Self {
            creds: StoredCredentials {
                v: 1,
                username: username.to_string(),
                salt: String::new(),
                hash: String::new(),
                n: 1,
                r: 1,
                p: 1,
                keylen: 1,
            },
            fingerprint: String::new(),
        })
    }

    /// The install secret's salt for this username, as the TypeScript server derives it.
    pub fn login_salt(secret: &[u8], username: &str) -> [u8; 16] {
        use hmac::{KeyInit, Mac};
        let mut mac =
            hmac::Hmac::<Sha256>::new_from_slice(secret).expect("hmac accepts any key length");
        mac.update(b"login-salt\0");
        mac.update(username.as_bytes());
        let digest = mac.finalize().into_bytes();
        let mut salt = [0u8; 16];
        salt.copy_from_slice(&digest[..16]);
        salt
    }

    pub fn username(&self) -> &str {
        &self.creds.username
    }

    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    /// The salted hash check, always computing the hash even for a wrong username.
    /// It runs on a blocking thread: one check costs tens of megabytes and
    /// milliseconds, and must not stall the runtime.
    pub async fn verify(&self, username: &str, password: &str) -> bool {
        let creds = self.creds.clone();
        let password = password.to_string();
        let username = username.to_string();
        let computed = tokio::task::spawn_blocking(move || {
            let salt = STORED.decode(creds.salt.as_bytes()).ok()?;
            scrypt_hash(&password, &salt, creds.n, creds.r, creds.p, creds.keylen)
        })
        .await
        .ok()
        .flatten();
        let Some(key) = computed else { return false };
        let expected = STORED.decode(self.creds.hash.as_bytes()).unwrap_or_default();
        let pass_ok: bool =
            key.len() == expected.len() && bool::from(key.as_slice().ct_eq(expected.as_slice()));
        let given = Sha256::digest(username.as_bytes());
        let want = Sha256::digest(self.creds.username.as_bytes());
        pass_ok && bool::from(given.as_slice().ct_eq(want.as_slice()))
    }
}

/// Read a credentials file, making it 0600 when it is not.
pub fn load_credentials(file: &std::path::Path) -> Result<StoredCredentials, CredentialError> {
    let text = std::fs::read_to_string(file).map_err(|_| {
        CredentialError(format!(
            "No credentials at {}. Run `npm run set-password` first.",
            file.display()
        ))
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(file)
            && meta.permissions().mode() & 0o077 != 0
        {
            let _ = std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600));
        }
    }
    let creds: StoredCredentials = serde_json::from_str(&text).map_err(|_| {
        CredentialError(format!(
            "Credentials file {} is not valid JSON",
            file.display()
        ))
    })?;
    Ok(creds)
}

/// Per-address lockout: MAX failures within WINDOW lock that address for WINDOW.
#[derive(Debug)]
pub struct LoginLimiter {
    max: u32,
    window_ms: i64,
    attempts: HashMap<String, Attempts>,
}

#[derive(Debug, Clone, Copy)]
struct Attempts {
    failures: u32,
    first: i64,
    locked_until: i64,
}

impl Default for LoginLimiter {
    fn default() -> Self {
        Self {
            max: 5,
            window_ms: 15 * 60_000,
            attempts: HashMap::new(),
        }
    }
}

impl LoginLimiter {
    pub fn new(max: u32, window_ms: i64) -> Self {
        Self {
            max,
            window_ms,
            attempts: HashMap::new(),
        }
    }

    /// Seconds until the address may try again, or 0.
    pub fn retry_after(&self, who: &str, now: i64) -> i64 {
        match self.attempts.get(who) {
            Some(a) if a.locked_until > now => {
                ((a.locked_until - now) as f64 / 1000.0).ceil() as i64
            }
            _ => 0,
        }
    }

    pub fn fail(&mut self, who: &str, now: i64) {
        let entry = match self.attempts.get(who) {
            Some(a) if now - a.first <= self.window_ms => *a,
            _ => Attempts {
                failures: 0,
                first: now,
                locked_until: 0,
            },
        };
        let failures = entry.failures + 1;
        let locked_until = if failures >= self.max {
            now + self.window_ms
        } else {
            entry.locked_until
        };
        self.attempts.insert(
            who.to_string(),
            Attempts {
                failures,
                first: entry.first,
                locked_until,
            },
        );
        if self.attempts.len() > 10_000 {
            self.attempts
                .retain(|_, a| !(a.locked_until < now && now - a.first > self.window_ms));
        }
    }

    pub fn succeed(&mut self, who: &str) {
        self.attempts.remove(who);
    }
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// The clock a cookie's lifetime and a lockout window are measured on.
pub fn now_millis() -> i64 {
    now_ms()
}

/// What a valid session cookie holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub exp: i64,
    pub id: Option<String>,
    pub invite: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SecurityOptions {
    pub port: u16,
    pub allowed_hosts: Vec<String>,
    pub allowed_tailscale_users: Vec<String>,
    pub secret: Vec<u8>,
    /// Required for any non-local access; absent means local-only.
    pub password: Option<Arc<PasswordAuth>>,
    /// HOST=0.0.0.0: the hostnames this machine is reachable by on the LAN.
    pub lan_hosts: bool,
    /// Where signed-out sessions are remembered until their cookies expire.
    pub revoked_file: Option<PathBuf>,
}

#[derive(Debug)]
pub struct Security {
    cookie_name: String,
    options: SecurityOptions,
    limiter: Mutex<LoginLimiter>,
    /// Signed-out sessions by id, with when their cookie would have expired.
    revoked: Mutex<HashMap<String, i64>>,
}

impl Security {
    pub fn new(options: SecurityOptions) -> Self {
        let cookie_name = format!("awui_{}", options.port);
        let revoked = load_revoked(options.revoked_file.as_deref());
        Self {
            cookie_name,
            options,
            limiter: Mutex::new(LoginLimiter::default()),
            revoked: Mutex::new(revoked),
        }
    }

    pub fn cookie_name(&self) -> &str {
        &self.cookie_name
    }

    pub fn username(&self) -> Option<&str> {
        self.options.password.as_ref().map(|p| p.username())
    }

    pub fn password(&self) -> Option<&Arc<PasswordAuth>> {
        self.options.password.as_ref()
    }

    /// The revoked list, for tests and the logout path.
    pub fn is_revoked(&self, id: &str) -> bool {
        self.revoked
            .lock()
            .map(|held| held.contains_key(id))
            .unwrap_or(false)
    }

    /// Classify a Host header: loopback, a LAN address, an allowed Serve host, or untrusted.
    pub fn classify(&self, host_header: Option<&str>) -> Option<(HostKind, Authority)> {
        let auth = parse_authority(host_header)?;
        if LOOPBACK_HOSTS.contains(&auth.hostname.as_str()) {
            return Some((HostKind::Loopback, auth));
        }
        for entry in &self.options.allowed_hosts {
            let matches = if entry.contains(':') {
                *entry == auth.authority
            } else {
                *entry == auth.hostname
            };
            if matches {
                return Some((HostKind::Remote, auth));
            }
        }
        if self.options.lan_hosts
            && cached_lan_hosts()
                .iter()
                .any(|h| h.eq_ignore_ascii_case(&auth.hostname))
        {
            return Some((HostKind::Lan, auth));
        }
        None
    }

    /// Same machine, direct connection, no proxy in between.
    pub fn is_local(
        &self,
        headers: &HeaderMap,
        peer: Option<std::net::SocketAddr>,
        kind: HostKind,
    ) -> bool {
        if kind != HostKind::Loopback || !is_loopback_address(peer.as_ref()) {
            return false;
        }
        !PROXY_HEADERS.iter().any(|h| headers.contains_key(*h))
    }

    /// Host / Origin / Sec-Fetch-Site / Tailscale identity: every request passes here first.
    pub fn trust(
        &self,
        headers: &HeaderMap,
        peer: Option<std::net::SocketAddr>,
    ) -> Result<Trust, TrustRefusal> {
        let host = self
            .classify(headers.get("host").and_then(|h| h.to_str().ok()))
            .ok_or_else(|| TrustRefusal::forbidden("host_not_allowed", "Host not allowed"))?;
        let (kind, authority) = host;
        if let Some(origin) = headers.get("origin").and_then(|o| o.to_str().ok()) {
            if origin != "null" {
                let origin_authority = origin_authority(origin);
                if origin_authority.as_deref() != Some(authority.authority.as_str()) {
                    return Err(TrustRefusal::forbidden(
                        "origin_not_allowed",
                        "Cross-origin request refused",
                    ));
                }
            } else {
                return Err(TrustRefusal::forbidden(
                    "origin_not_allowed",
                    "Opaque origin refused",
                ));
            }
        }
        if headers.get("sec-fetch-site").and_then(|v| v.to_str().ok()) == Some("cross-site") {
            return Err(TrustRefusal::forbidden(
                "cross_site",
                "Cross-site request refused",
            ));
        }
        let local = self.is_local(headers, peer, kind);
        if !local && self.options.password.is_none() {
            return Err(TrustRefusal::forbidden(
                "remote_disabled",
                "Access from other devices needs a password: run `npm run set-password`",
            ));
        }
        if kind == HostKind::Remote && !self.options.allowed_tailscale_users.is_empty() {
            let login = headers
                .get("tailscale-user-login")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_ascii_lowercase();
            if login.is_empty() || !self.options.allowed_tailscale_users.contains(&login) {
                return Err(TrustRefusal::forbidden(
                    "tailscale_user_denied",
                    "This Tailscale user is not allowed",
                ));
            }
        }
        Ok(Trust {
            kind,
            authority: authority.authority,
            local,
        })
    }

    fn sign(&self, payload: &str) -> String {
        use hmac::{KeyInit, Mac};
        let mut mac = hmac::Hmac::<Sha256>::new_from_slice(&self.options.secret)
            .expect("hmac accepts any key length");
        mac.update(payload.as_bytes());
        B64.encode(mac.finalize().into_bytes())
    }

    /// A session's cookie. `invite` names one invitation the session is bound to: the
    /// cookie carries only that id, so a revocation applies at once.
    pub fn issue_cookie(
        &self,
        authority: &str,
        secure: bool,
        invite: Option<&str>,
        now: i64,
    ) -> String {
        let expiry = now + COOKIE_MAX_AGE_MS;
        let body = format!(
            "{{\"v\":2,\"h\":{},\"iat\":{now},\"exp\":{expiry},\"f\":{},\"n\":{}{}}}",
            serde_json::to_string(authority).unwrap_or_default(),
            serde_json::to_string(
                self.options
                    .password
                    .as_ref()
                    .map(|p| p.fingerprint())
                    .unwrap_or("")
            )
            .unwrap_or_default(),
            serde_json::to_string(&B64.encode(rand::random::<[u8; 12]>())).unwrap_or_default(),
            invite
                .map(|i| format!(",\"g\":{}", serde_json::to_string(i).unwrap_or_default()))
                .unwrap_or_default(),
        );
        let payload = B64.encode(body.as_bytes());
        let value = format!("{}.{}", payload, self.sign(&payload));
        let mut attrs = vec![
            format!("{}={value}", self.cookie_name),
            "Path=/".to_string(),
            "HttpOnly".to_string(),
            "SameSite=Strict".to_string(),
            format!("Max-Age={}", COOKIE_MAX_AGE_MS / 1000),
        ];
        if secure {
            attrs.push("Secure".to_string());
        }
        attrs.join("; ")
    }

    fn read_cookie(&self, headers: &HeaderMap) -> Option<String> {
        let header = headers.get("cookie")?.to_str().ok()?;
        for part in header.split(';') {
            let Some((name, value)) = part.split_once('=') else {
                continue;
            };
            if name.trim() == self.cookie_name {
                return Some(value.trim().to_string());
            }
        }
        None
    }

    /// The request's cookie, when it is a valid session for this authority.
    pub fn session(&self, headers: &HeaderMap, authority: &str, now: i64) -> Option<Session> {
        let password = self.options.password.as_ref()?;
        let value = self.read_cookie(headers)?;
        let (payload, signature) = value.split_once('.')?;
        let given = signature.as_bytes();
        let expected = self.sign(payload);
        if given.len() != expected.len() || !bool::from(given.ct_eq(expected.as_bytes())) {
            return None;
        }
        let decoded = B64.decode(payload.as_bytes()).ok()?;
        let data: serde_json::Value = serde_json::from_slice(&decoded).ok()?;
        // A guest link's cookie is not a session, whatever it otherwise looks like.
        if data.get("k").is_some() {
            return None;
        }
        let exp = data.get("exp")?.as_i64()?;
        if data.get("h")?.as_str()? != authority || exp <= now {
            return None;
        }
        if data.get("f").and_then(|f| f.as_str()).unwrap_or("") != password.fingerprint() {
            return None;
        }
        let id = data
            .get("n")
            .and_then(|n| n.as_str())
            .filter(|n| !n.is_empty())
            .map(str::to_string);
        if let Some(id) = &id
            && self.is_revoked(id)
        {
            return None;
        }
        let invite = data
            .get("g")
            .and_then(|g| g.as_str())
            .filter(|g| g.len() <= 64)
            .map(str::to_string);
        Some(Session { exp, id, invite })
    }

    pub fn has_session(&self, headers: &HeaderMap, authority: &str, now: i64) -> bool {
        self.session(headers, authority, now).is_some()
    }

    /// The request's session id, so state a session keeps is not shared with another device.
    pub fn session_id(&self, headers: &HeaderMap, authority: &str) -> Option<String> {
        self.session(headers, authority, now_ms())
            .and_then(|s| s.id)
    }

    /// The invitation the session was issued for, if any.
    pub fn invite_id(&self, headers: &HeaderMap, authority: &str) -> Option<String> {
        self.session(headers, authority, now_ms())
            .and_then(|s| s.invite)
    }

    /// A guest link's cookie: the same signed shape, marked `k: "guest"`, at the link's
    /// own lifetime. It is never a session.
    pub fn issue_guest_cookie(
        &self,
        authority: &str,
        secure: bool,
        browser_key: &str,
        now: i64,
    ) -> String {
        let expiry = now + GUEST_COOKIE_MAX_AGE_MS;
        let body = format!(
            "{{\"v\":2,\"k\":\"guest\",\"h\":{},\"iat\":{now},\"exp\":{expiry},\"f\":{},\"n\":{},\"g\":{}}}",
            serde_json::to_string(authority).unwrap_or_default(),
            serde_json::to_string(
                self.options
                    .password
                    .as_ref()
                    .map(|p| p.fingerprint())
                    .unwrap_or("")
            )
            .unwrap_or_default(),
            serde_json::to_string(&B64.encode(rand::random::<[u8; 12]>())).unwrap_or_default(),
            serde_json::to_string(browser_key).unwrap_or_default(),
        );
        let payload = B64.encode(body.as_bytes());
        let value = format!("{}.{}", payload, self.sign(&payload));
        let mut attrs = vec![
            format!("{}={value}", self.cookie_name),
            "Path=/".to_string(),
            "HttpOnly".to_string(),
            "SameSite=Strict".to_string(),
            format!("Max-Age={}", GUEST_COOKIE_MAX_AGE_MS / 1000),
        ];
        if secure {
            attrs.push("Secure".to_string());
        }
        attrs.join("; ")
    }

    /// The guest link's browser key, from a cookie that says it is one.
    pub fn guest_browser_key(&self, headers: &HeaderMap, authority: &str) -> Option<String> {
        let value = self.read_cookie(headers)?;
        let (payload, signature) = value.split_once('.')?;
        let expected = self.sign(payload);
        if signature.len() != expected.len()
            || !bool::from(signature.as_bytes().ct_eq(expected.as_bytes()))
        {
            return None;
        }
        let data: serde_json::Value =
            serde_json::from_slice(&B64.decode(payload.as_bytes()).ok()?).ok()?;
        if data.get("k")?.as_str()? != "guest" {
            return None;
        }
        if data.get("h")?.as_str()? != authority || data.get("exp")?.as_i64()? <= now_ms() {
            return None;
        }
        if let Some(password) = self.options.password.as_ref()
            && data.get("f").and_then(|f| f.as_str()).unwrap_or("") != password.fingerprint()
        {
            return None;
        }
        data.get("g")
            .and_then(|g| g.as_str())
            .filter(|g| !g.is_empty() && g.len() <= 64)
            .map(str::to_string)
    }

    /// Seconds a lockout still holds this sign-in, or 0.
    pub fn retry_after(&self, who: &str) -> i64 {
        self.limiter
            .lock()
            .map(|l| l.retry_after(who, now_ms()))
            .unwrap_or(0)
    }

    pub fn record_failure(&self, who: &str) {
        if let Ok(mut limiter) = self.limiter.lock() {
            limiter.fail(who, now_ms());
        }
    }

    pub fn record_success(&self, who: &str) {
        if let Ok(mut limiter) = self.limiter.lock() {
            limiter.succeed(who);
        }
    }

    /// Remember one session as signed out, until its cookie would expire anyway.
    pub fn revoke(&self, id: &str, exp: i64) {
        let snapshot = {
            let Ok(mut revoked) = self.revoked.lock() else {
                return;
            };
            let now = now_ms();
            revoked.retain(|_, e| *e > now);
            while revoked.len() >= MAX_REVOKED {
                let Some(oldest) = revoked.keys().next().cloned() else {
                    break;
                };
                revoked.remove(&oldest);
            }
            revoked.insert(id.to_string(), exp);
            revoked.clone()
        };
        if let Some(file) = &self.options.revoked_file {
            let file = file.clone();
            tokio::spawn(async move {
                let _ = awui_core::state::write_json(&file, &snapshot).await;
            });
        }
    }

    /// What a sign-in logs: a tailnet login behind Serve, else the peer address.
    pub fn login_who(
        headers: &HeaderMap,
        peer: Option<std::net::SocketAddr>,
        kind: HostKind,
    ) -> String {
        if kind == HostKind::Remote {
            let login = headers
                .get("tailscale-user-login")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_ascii_lowercase();
            if !login.is_empty() {
                return format!("tailscale:{login}");
            }
        }
        peer.map(|a| a.ip().to_string())
            .unwrap_or_else(|| "unknown".to_string())
    }
}

fn load_revoked(file: Option<&std::path::Path>) -> HashMap<String, i64> {
    let Some(file) = file else {
        return HashMap::new();
    };
    let Ok(text) = std::fs::read_to_string(file) else {
        return HashMap::new();
    };
    let Ok(data) = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&text) else {
        return HashMap::new();
    };
    let now = now_ms();
    let mut out = HashMap::new();
    for (id, value) in data {
        if let Some(exp) = value.as_i64()
            && exp > now
            && out.len() < MAX_REVOKED
        {
            out.insert(id, exp);
        }
    }
    out
}

/// An Origin header as `host` or `host:port`.
fn origin_authority(origin: &str) -> Option<String> {
    let rest = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
        .unwrap_or(origin);
    let authority_end = rest.find('/').unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() {
        return None;
    }
    parse_authority(Some(authority)).map(|a| a.authority)
}

/// The 400 ms failure delay, so a guesser cannot tell a fast wrong answer from a slow one.
pub fn fail_delay() -> tokio::time::Sleep {
    tokio::time::sleep(std::time::Duration::from_millis(FAIL_DELAY_MS))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn security(password: Option<Arc<PasswordAuth>>) -> Security {
        Security::new(SecurityOptions {
            port: 4783,
            allowed_hosts: vec!["a.ts.net".to_string(), "b.example:8443".to_string()],
            allowed_tailscale_users: Vec::new(),
            secret: vec![7u8; 32],
            password,
            lan_hosts: false,
            revoked_file: None,
        })
    }

    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.append(
                axum::http::HeaderName::from_bytes(name.as_bytes()).unwrap(),
                value.parse().unwrap(),
            );
        }
        map
    }

    #[test]
    fn classifies_hosts_exactly() {
        let s = security(None);
        assert_eq!(
            s.classify(Some("localhost:5173")).unwrap().0,
            HostKind::Loopback
        );
        assert_eq!(
            s.classify(Some("[::1]:4783")).unwrap().0,
            HostKind::Loopback
        );
        assert_eq!(s.classify(Some("a.ts.net")).unwrap().0, HostKind::Remote);
        assert_eq!(
            s.classify(Some("b.example:8443")).unwrap().0,
            HostKind::Remote
        );
        assert!(s.classify(Some("b.example")).is_none());
        assert!(s.classify(Some("127.0.0.1.evil.example")).is_none());
        assert!(s.classify(Some("user@127.0.0.1")).is_none());
    }

    #[test]
    fn proxied_and_remote_peers_are_not_local() {
        let s = security(None);
        let peer = |text: &str| Some(text.parse().unwrap());
        assert!(s.is_local(&headers(&[]), peer("127.0.0.1:5"), HostKind::Loopback));
        assert!(s.is_local(
            &headers(&[]),
            peer("[::ffff:127.0.0.1]:5"),
            HostKind::Loopback
        ));
        assert!(s.is_local(&headers(&[]), peer("[::1]:5"), HostKind::Loopback));
        assert!(!s.is_local(&headers(&[]), peer("192.168.1.9:5"), HostKind::Loopback));
        assert!(!s.is_local(
            &headers(&[("tailscale-user-login", "me@x")]),
            peer("127.0.0.1:5"),
            HostKind::Loopback
        ));
        assert!(!s.is_local(
            &headers(&[("x-forwarded-for", "10.0.0.2")]),
            peer("127.0.0.1:5"),
            HostKind::Loopback
        ));
        assert!(!s.is_local(&headers(&[]), peer("127.0.0.1:5"), HostKind::Lan));
    }

    /// The hash is `crypto.scryptSync`'s, as `npm run set-password` stores it.
    #[tokio::test]
    async fn a_login_stored_by_node_still_signs_in_and_a_short_key_never_does() {
        let mut creds = StoredCredentials {
            v: 1,
            username: "me".into(),
            salt: "MDEyMzQ1Njc4OWFiY2RlZg==".into(),
            hash: "puHF8wsl4P5tR3JANsCleZiOQes+05KY2PoHbUEpMGR7+9gzj60MZ0/CnMFwdHh5wJkb5qDHPZKJKbTihxFR3Q==".into(),
            n: SCRYPT_N,
            r: SCRYPT_R,
            p: SCRYPT_P,
            keylen: SCRYPT_KEYLEN,
        };
        let auth = PasswordAuth::new(creds.clone()).unwrap();
        assert!(auth.verify("me", "correct horse").await);
        assert!(!auth.verify("me", "wrong").await);
        assert!(!auth.verify("you", "correct horse").await);
        creds.hash = STORED.encode(&STORED.decode(&creds.hash).unwrap()[..1]);
        creds.keylen = 1;
        assert!(!PasswordAuth::new(creds).unwrap().verify("me", "correct horse").await);
    }

    #[test]
    fn a_cookie_is_host_bound_and_void_after_a_password_change() {
        let before = Arc::new(PasswordAuth::from_password("me", "pw"));
        let s1 = security(Some(before));
        let cookie = s1.issue_cookie("h:1", false, None, 0);
        let value = cookie.split(';').next().unwrap();
        assert!(cookie.contains("HttpOnly"));
        assert!(cookie.contains("SameSite=Strict"));
        assert!(!cookie.contains("Secure"));
        let held = headers(&[("cookie", value)]);
        assert!(s1.has_session(&held, "h:1", 1));
        assert!(!s1.has_session(&held, "h:2", 1));
        let after = Arc::new(PasswordAuth::from_password("me", "another"));
        let s2 = security(Some(after));
        assert!(!s2.has_session(&held, "h:1", 1));
    }

    #[test]
    fn a_signed_out_session_is_void() {
        let password = Arc::new(PasswordAuth::from_password("me", "pw"));
        let s = security(Some(password));
        let cookie = s.issue_cookie("h:1", false, None, 0);
        let value = cookie.split(';').next().unwrap().to_string();
        let held = headers(&[("cookie", &value)]);
        let session = s.session(&held, "h:1", 1).unwrap();
        let id = session.id.unwrap();
        assert!(s.has_session(&held, "h:1", 1));
        s.revoke(&id, session.exp);
        assert!(!s.has_session(&held, "h:1", 1));
    }

    #[test]
    fn a_lockout_counts_and_expires() {
        let mut limiter = LoginLimiter::new(2, 1000);
        limiter.fail("a", 0);
        assert_eq!(limiter.retry_after("a", 10), 0);
        limiter.fail("a", 10);
        assert!(limiter.retry_after("a", 20) > 0);
        assert_eq!(limiter.retry_after("a", 2000), 0);
    }
}
