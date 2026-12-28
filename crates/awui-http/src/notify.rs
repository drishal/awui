//! Device notes and Web Push (`src/server/notify.ts`). A push wakes a worker
//! without chat content; the worker fetches the note itself with its own cookie.
//! Only the browser vendors' HTTPS endpoints are contacted. Tests inject transport.
use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use base64::Engine;
use p256::ecdsa::{Signature, SigningKey, signature::Signer};
use p256::elliptic_curve::Generate as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const MAX_NOTES: usize = 50;
const MAX_SUBSCRIPTIONS: usize = 500;
const MAX_ENDPOINT_CHARS: usize = 2048;
const MAX_NOTE_CHARS: usize = 4096;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub id: String,
    pub at: i64,
    pub kind: String,
    pub chat_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
    pub session_id: Option<String>,
    pub title: String,
    pub body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval: Option<Value>,
}

#[derive(Debug, Clone)]
pub struct NewNote {
    pub kind: String,
    pub chat_id: String,
    pub room_id: Option<String>,
    pub session_id: Option<String>,
    pub title: String,
    pub body: String,
    pub approval: Option<Value>,
}

impl NewNote {
    pub fn new(kind: &str, chat_id: &str, session_id: Option<String>, title: &str, body: &str) -> Self {
        Self { kind: kind.to_string(), chat_id: chat_id.to_string(), room_id: None, session_id, title: title.to_string(), body: body.to_string(), approval: None }
    }
    pub fn done(chat_id: &str, session_id: Option<String>, title: &str, body: &str) -> Self { Self::new("done", chat_id, session_id, title, body) }
    pub fn for_room(kind: &str, room_id: &str, title: &str, body: &str) -> Self {
        Self { kind: kind.to_string(), chat_id: String::new(), room_id: Some(room_id.to_string()), session_id: None, title: title.to_string(), body: body.to_string(), approval: None }
    }
    fn clean(self, id: String, at: i64) -> Option<Note> {
        if !["done", "ask", "error", "mesh"].contains(&self.kind.as_str()) { return None; }
        Some(Note {
            id, at, kind: self.kind, chat_id: bounded(&self.chat_id, 200),
            room_id: self.room_id.filter(|id| !id.is_empty()).map(|id| bounded(&id, 200)),
            session_id: self.session_id.filter(|id| !id.trim().is_empty()).map(|id| bounded(&id, 200)),
            title: bounded(&self.title, MAX_NOTE_CHARS), body: bounded(&self.body, MAX_NOTE_CHARS),
            approval: self.approval.and_then(approval_of),
        })
    }
}

fn bounded(value: &str, cap: usize) -> String { value.chars().take(cap).collect() }
fn now_ms() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|span| span.as_millis() as i64).unwrap_or(0) }
fn b64(bytes: impl AsRef<[u8]>) -> String { base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes) }

/// The answers the composer's own Approve and Deny buttons would send.
pub fn approval_answers(request: &Value) -> Option<(Value, Value)> {
    match request.get("kind")?.as_str()? {
        "confirm" => Some((json!({"kind":"confirm","confirmed":true}), json!({"kind":"confirm","confirmed":false}))),
        "select" => {
            let options = request.get("options")?.as_array()?;
            if options.len() != 2 { return None; }
            let approve = options.iter().find(|value| value.as_str().is_some_and(|text| text.eq_ignore_ascii_case("approve")))?.as_str()?;
            let deny = options.iter().find(|value| value.as_str().is_some_and(|text| text.eq_ignore_ascii_case("deny")))?.as_str()?;
            Some((json!({"kind":"select","value":approve}), json!({"kind":"select","value":deny})))
        }
        _ => None,
    }
}

pub fn approval_note(kind: &str, chat_id: &str, session_id: Option<String>, title: &str, body: &str, request: &Value) -> Option<NewNote> {
    let (approve, deny) = approval_answers(request)?;
    let (answer, _) = (kind, ());
    if answer != "ask" && answer != "error" { return None; }
    Some(NewNote {
        kind: kind.to_string(), chat_id: chat_id.to_string(), room_id: None, session_id, title: title.to_string(), body: body.to_string(),
        approval: Some(json!({"requestId": request.get("id")?.as_str()?, "approve": approve, "deny": deny})),
    })
}

/// A room answer is routed by room id, never to a hidden bot's chat id.
pub fn room_note(kind: &str, room_id: &str, title: &str, body: &str, request: Option<&Value>) -> Option<NewNote> {
    let (approve, deny) = match request { Some(request) => approval_answers(request)?, None => return Some(NewNote::for_room(kind, room_id, title, body)) };
    Some(NewNote {
        kind: kind.to_string(), chat_id: String::new(), room_id: Some(room_id.to_string()), session_id: None, title: title.to_string(), body: body.to_string(),
        approval: Some(json!({"requestId": request?.get("id")?.as_str()?, "approve": approve, "deny": deny})),
    })
}

fn is_answer(answer: &Value) -> bool {
    match answer.get("kind").and_then(Value::as_str) {
        Some("confirm") => answer.get("confirmed").and_then(Value::as_bool).is_some(),
        Some("select") => answer.get("value").and_then(Value::as_str).is_some(),
        _ => false,
    }
}
fn approval_of(value: Value) -> Option<Value> {
    let object = value.as_object()?;
    let request_id = object.get("requestId")?.as_str().filter(|id| !id.is_empty())?;
    let approve = object.get("approve")?;
    let deny = object.get("deny")?;
    (is_answer(approve) && is_answer(deny)).then(|| json!({"requestId": request_id, "approve": approve, "deny": deny}))
}

pub fn push_endpoint_problem(endpoint: &str) -> Option<&'static str> {
    if endpoint.len() > MAX_ENDPOINT_CHARS { return Some("Not a URL"); }
    let Ok(url) = url::Url::parse(endpoint) else { return Some("Not a URL") };
    if url.scheme() != "https" { return Some("Push endpoints are HTTPS"); }
    let Some(host) = url.host_str() else { return Some("Not a URL") };
    let known = host == "fcm.googleapis.com" || host == "updates.push.services.mozilla.com"
        || host == "push.apple.com" || host.ends_with(".push.apple.com")
        || host == "notify.windows.com" || host.ends_with(".notify.windows.com");
    (!known).then_some("Not a known browser push service")
}

struct VapIdKey { signing: Arc<SigningKey>, jwk: Value }
impl VapIdKey {
    fn generate() -> Self {
        let signing = SigningKey::generate();
        let point = signing.verifying_key().to_sec1_point(false);
        let jwk = json!({
            "kty":"EC", "crv":"P-256", "d":b64(signing.to_bytes()),
            "x":b64(point.x().expect("an uncompressed P-256 point")),
            "y":b64(point.y().expect("an uncompressed P-256 point")),
        });
        Self { signing: Arc::new(signing), jwk }
    }
    fn open(file: &Path) -> Self {
        let decoded = std::fs::read_to_string(file).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok());
        decoded.as_ref().and_then(Self::from_jwk).unwrap_or_else(Self::generate)
    }
    fn from_jwk(jwk: &Value) -> Option<Self> {
        if jwk.get("kty")?.as_str()? != "EC" || jwk.get("crv")?.as_str()? != "P-256" { return None; }
        let decode = |field: &str| jwk.get(field)?.as_str().and_then(|text| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(text).ok());
        let signing = SigningKey::from_slice(&decode("d")?).ok()?;
        let coordinate = |field: &str| p256::FieldBytes::try_from(decode(field)?.as_slice()).ok();
        let point = p256::Sec1Point::from_affine_coordinates(&coordinate("x")?, &coordinate("y")?, false);
        (signing.verifying_key().to_sec1_point(false) == point).then_some(Self { signing: Arc::new(signing), jwk: jwk.clone() })
    }
    fn public_key(&self) -> String { b64(self.signing.verifying_key().to_sec1_point(false).as_bytes()) }
}

fn write_json_now(file: &Path, value: &Value) -> std::io::Result<()> {
    if let Some(parent) = file.parent() { std::fs::create_dir_all(parent)?; }
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    #[cfg(unix)]
    {
        use std::io::Write as _;
        use std::os::unix::fs::OpenOptionsExt as _;
        let mut out = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
        out.write_all(&serde_json::to_vec(value).map_err(std::io::Error::other)?)?;
        out.flush()?;
    }
    #[cfg(not(unix))]
    std::fs::write(&tmp, serde_json::to_vec(value).map_err(std::io::Error::other)?)?;
    std::fs::rename(&tmp, file)
}

pub trait PushTransport: Send + Sync {
    fn push(&self, endpoint: String, headers: BTreeMap<String, String>) -> Pin<Box<dyn Future<Output = Result<u16, String>> + Send>>;
}
pub struct UreqPush;
impl PushTransport for UreqPush {
    fn push(&self, endpoint: String, headers: BTreeMap<String, String>) -> Pin<Box<dyn Future<Output = Result<u16, String>> + Send>> {
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                let agent: ureq::Agent = ureq::Agent::config_builder().proxy(None).max_redirects(0).timeout_global(Some(std::time::Duration::from_secs(20))).build().into();
                let mut request = agent.post(&endpoint);
                for (name, value) in headers { request = request.header(&name, &value); }
                match request.send(Vec::<u8>::new()) {
                    Ok(reply) => Ok(reply.status().as_u16()),
                    Err(error) => Err(error.to_string()),
                }
            }).await.map_err(|error| error.to_string())?
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Subscription { endpoint: String, added_at: Option<i64> }
struct Inner {
    key: VapIdKey, notes: Mutex<Vec<Note>>, subscriptions: Mutex<Vec<Subscription>>,
    file: Option<PathBuf>, transport: Arc<dyn PushTransport>, counter: std::sync::atomic::AtomicU64,
    log: Arc<dyn Fn(&str) + Send + Sync>,
}

/// The application's one recent-note window and subscription store.
#[derive(Clone)]
pub struct Notifier { inner: Arc<Inner> }
impl Notifier {
    pub fn open(state_dir: &Path) -> Self { Self::with_transport(state_dir, Arc::new(UreqPush), Arc::new(|message| eprintln!("awui: {message}"))) }
    pub fn with_transport(state_dir: &Path, transport: Arc<dyn PushTransport>, log: Arc<dyn Fn(&str) + Send + Sync>) -> Self {
        let mut seen = std::collections::HashSet::new();
        let subscriptions = std::fs::read_to_string(state_dir.join("push-subscriptions.json")).ok()
            .and_then(|text| serde_json::from_str::<Vec<Subscription>>(&text).ok()).unwrap_or_default().into_iter()
            .filter(|sub| push_endpoint_problem(&sub.endpoint).is_none() && seen.insert(sub.endpoint.clone())).take(MAX_SUBSCRIPTIONS).collect();
        let this = Self { inner: Arc::new(Inner {
            key: VapIdKey::open(&state_dir.join("vapid.json")), notes: Mutex::new(Vec::new()), subscriptions: Mutex::new(subscriptions),
            file: Some(state_dir.join("push-subscriptions.json")), transport, counter: std::sync::atomic::AtomicU64::new(0), log,
        }) };
        if let Err(error) = write_json_now(&state_dir.join("vapid.json"), &this.inner.key.jwk) { (this.inner.log)(&format!("could not save the push key: {error}")); }
        this
    }
    pub fn in_memory(transport: Arc<dyn PushTransport>) -> Self {
        Self { inner: Arc::new(Inner {
            key: VapIdKey::generate(), notes: Mutex::new(Vec::new()), subscriptions: Mutex::new(Vec::new()), file: None,
            transport, counter: std::sync::atomic::AtomicU64::new(0), log: Arc::new(|_| {}),
        }) }
    }
    pub fn public_key(&self) -> String { self.inner.key.public_key() }
    pub fn notes_since(&self, since: i64) -> Vec<Note> { self.inner.notes.lock().map(|notes| notes.iter().filter(|note| note.at > since).cloned().collect()).unwrap_or_default() }
    pub fn subscribe(&self, endpoint: &str) -> Result<(), &'static str> {
        if let Some(problem) = push_endpoint_problem(endpoint) { return Err(problem); }
        let mut subscriptions = self.inner.subscriptions.lock().map_err(|_| "Push subscriptions are unavailable")?;
        if subscriptions.iter().any(|sub| sub.endpoint == endpoint) { return Ok(()); }
        if subscriptions.len() >= MAX_SUBSCRIPTIONS { return Err("At most 500 push subscriptions"); }
        subscriptions.push(Subscription { endpoint: endpoint.to_string(), added_at: Some(now_ms()) });
        drop(subscriptions);
        self.persist()
    }
    pub fn unsubscribe(&self, endpoint: &str) -> Result<(), &'static str> {
        let mut subscriptions = self.inner.subscriptions.lock().map_err(|_| "Push subscriptions are unavailable")?;
        let changed = { let len = subscriptions.len(); subscriptions.retain(|sub| sub.endpoint != endpoint); subscriptions.len() != len };
        drop(subscriptions);
        if changed { self.persist()?; }
        Ok(())
    }
    fn persist(&self) -> Result<(), &'static str> {
        let Some(file) = &self.inner.file else { return Ok(()) };
        let subscriptions = self.inner.subscriptions.lock().map_err(|_| "Push subscriptions are unavailable")?;
        write_json_now(file, &serde_json::to_value(&*subscriptions).map_err(|_| "Push subscriptions could not be written")?).map_err(|_| "Push subscriptions could not be written")
    }
    pub fn notify(&self, note: NewNote, only: Option<&str>) -> Option<Note> {
        let at = now_ms();
        let count = self.inner.counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        let note = note.clean(format!("{:x}-{count}", at as u64), at)?;
        if let Ok(mut notes) = self.inner.notes.lock() {
            notes.push(note.clone());
            let extra = notes.len().saturating_sub(MAX_NOTES);
            if extra > 0 { notes.drain(..extra); }
        }
        let endpoints: Vec<String> = self.inner.subscriptions.lock().map(|subscriptions| subscriptions.iter().map(|sub| sub.endpoint.clone()).collect()).unwrap_or_default();
        for endpoint in endpoints.into_iter().filter(|endpoint| only.is_none_or(|only| only == endpoint)) { self.spawn_push(endpoint); }
        Some(note)
    }
    pub fn spawn_push(&self, endpoint: String) {
        let authorization = match self.vapid_authorization(&endpoint, now_ms()) {
            Ok(authorization) => authorization, Err(error) => { (self.inner.log)(error); return; }
        };
        let headers = BTreeMap::from([
            ("Authorization".to_string(), authorization), ("TTL".to_string(), "3600".to_string()),
            ("Urgency".to_string(), "high".to_string()), ("Content-Length".to_string(), "0".to_string()),
        ]);
        let Ok(handle) = tokio::runtime::Handle::try_current() else { return };
        let this = self.clone(); let log = self.inner.log.clone();
        handle.spawn(async move {
            let host = url::Url::parse(&endpoint).ok().and_then(|url| url.host_str().map(str::to_string)).unwrap_or_else(|| "push service".to_string());
            match this.inner.transport.push(endpoint.clone(), headers).await {
                Ok(404 | 410) => { let _ = this.unsubscribe(&endpoint); }
                Ok(status) if status >= 400 => log(&format!("push to {host} failed: HTTP {status}")),
                Ok(_) => {}, Err(error) => log(&format!("push to {host} failed: {error}")),
            }
        });
    }
    pub fn vapid_authorization(&self, endpoint: &str, now: i64) -> Result<String, &'static str> {
        if push_endpoint_problem(endpoint).is_some() { return Err("Not a known browser push service"); }
        let url = url::Url::parse(endpoint).map_err(|_| "Not a URL")?;
        let encode = |value: Value| b64(serde_json::to_vec(&value).unwrap_or_default());
        let header = encode(json!({"typ":"JWT","alg":"ES256"}));
        let claims = encode(json!({"aud":url.origin().ascii_serialization(),"exp":now.div_euclid(1000)+12*3600,"sub":"mailto:awui@localhost"}));
        let signing = format!("{header}.{claims}");
        let signature: Signature = self.inner.key.signing.sign(signing.as_bytes());
        Ok(format!("vapid t={signing}.{}, k={}", b64(signature.to_bytes()), self.public_key()))
    }
}

// HTTP registration lives beside the store so this route does not contribute a
// second notification state or a competing subscription file.
use axum::Json;
use axum::extract::{Request, State};
use axum::response::{IntoResponse, Response};
use axum::Router;
use crate::app::AppState;

pub(crate) fn routes() -> Router<AppState> { Router::new().route("/api/notifications", axum::routing::get(notifications)) }
async fn notifications(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.read") { return refusal; }
    let since = req.uri().query().and_then(|query| query.split('&').find_map(|piece| piece.strip_prefix("since=")).filter(|text| !text.is_empty() && text.len() <= 15 && text.bytes().all(|byte| byte.is_ascii_digit())).and_then(|text| text.parse::<i64>().ok()));
    let now = now_ms();
    Json(json!({"notes":state.notifier().notes_since(since.unwrap_or(now-120_000)),"now":now})).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::{VerifyingKey, signature::Verifier};

    #[derive(Default)]
    struct Transport { calls: Arc<Mutex<Vec<(String, BTreeMap<String, String>)>>> }
    impl PushTransport for Transport {
        fn push(&self, endpoint: String, headers: BTreeMap<String, String>) -> Pin<Box<dyn Future<Output = Result<u16, String>> + Send>> {
            self.calls.lock().unwrap().push((endpoint.clone(), headers));
            Box::pin(async move { if endpoint.ends_with("gone") { Ok(410) } else { Ok(201) } })
        }
    }

    #[test]
    fn only_browser_https_push_endpoints_are_accepted() {
        for endpoint in ["https://fcm.googleapis.com/fcm/send/abc123", "https://updates.push.services.mozilla.com/wpush/v2/x", "https://web.push.apple.com/x"] {
            assert_eq!(push_endpoint_problem(endpoint), None);
        }
        assert_eq!(push_endpoint_problem("http://fcm.googleapis.com/x"), Some("Push endpoints are HTTPS"));
        for endpoint in ["https://127.0.0.1/x", "https://fcm.googleapis.com.evil.example/x"] {
            assert!(push_endpoint_problem(endpoint).unwrap().contains("push service"));
        }
        assert_eq!(push_endpoint_problem("not a url"), Some("Not a URL"));
    }

    #[test]
    fn vapid_verifies_with_the_advertised_key_and_audience() {
        let notifier = Notifier::in_memory(Arc::new(Transport::default()));
        let text = notifier.vapid_authorization("https://fcm.googleapis.com/fcm/send/abc123", 1_791_388_800_000).unwrap();
        let (token, key) = text.strip_prefix("vapid t=").unwrap().split_once(", k=").unwrap();
        let mut parts = token.split('.');
        let header = parts.next().unwrap(); let claims = parts.next().unwrap(); let signature = parts.next().unwrap();
        assert!(parts.next().is_none());
        let public = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(key).unwrap();
        assert_eq!(public.len(), 65);
        let key = VerifyingKey::from_sec1_bytes(&public).unwrap();
        let signature = Signature::from_slice(&base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(signature).unwrap()).unwrap();
        key.verify(format!("{header}.{claims}").as_bytes(), &signature).unwrap();
        let claims: Value = serde_json::from_slice(&base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(claims).unwrap()).unwrap();
        assert_eq!(claims["aud"], "https://fcm.googleapis.com");
        assert_eq!(claims["exp"], 1_791_388_800 + 12 * 3600);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn empty_pushes_reach_each_device_and_gone_subscriptions_are_removed() {
        let transport = Arc::new(Transport::default());
        let dir = std::env::temp_dir().join(format!("awui-notify-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        let notifier = Notifier::with_transport(&dir, transport.clone(), Arc::new(|_| {}));
        notifier.subscribe("https://fcm.googleapis.com/fcm/send/abc123").unwrap();
        notifier.subscribe("https://fcm.googleapis.com/fcm/send/gone").unwrap();
        let note = notifier.notify(NewNote::done("c1", None, "Fix", "Done"), None).unwrap();
        for _ in 0..100 { if transport.calls.lock().unwrap().len() == 2 && notifier.inner.subscriptions.lock().unwrap().len() == 1 { break; } tokio::time::sleep(std::time::Duration::from_millis(10)).await; }
        let calls = transport.calls.lock().unwrap().clone();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].1["Content-Length"], "0");
        assert_eq!(calls[0].1["TTL"], "3600");
        assert_eq!(calls[0].1["Urgency"], "high");
        assert!(calls[0].1["Authorization"].starts_with("vapid t="));
        drop(calls);
        assert_eq!(notifier.inner.subscriptions.lock().unwrap().len(), 1);
        assert_eq!(notifier.notes_since(note.at - 1), vec![note.clone()]);
        assert!(notifier.notes_since(note.at).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn approval_and_room_notes_carry_their_routes_own_answers() {
        let confirm = json!({"id":"q1", "kind":"confirm", "title":"Run it?", "createdAt":0});
        let (approve, deny) = approval_answers(&confirm).unwrap();
        assert_eq!(approve, json!({"kind":"confirm", "confirmed":true}));
        assert_eq!(deny, json!({"kind":"confirm", "confirmed":false}));
        let note = room_note("ask", "r1", "webui", "@lead asks: Run it?", Some(&confirm)).unwrap();
        assert_eq!(note.chat_id, "");
        assert_eq!(note.approval.unwrap(), json!({"requestId":"q1", "approve":approve, "deny":deny}));
        assert!(room_note("done", "r1", "webui", "done", None).unwrap().approval.is_none());
    }
}
