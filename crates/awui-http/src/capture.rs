//! The capture model client (src/server/book/model.ts) and the automatic-capture queue
//! (src/server/book/capture-queue.ts): one bounded OpenAI-compatible POST to
//! `<base_url>/chat/completions`, serial per chat and at most two at once in the server,
//! the hourly cap counted after the wait, and one expiry pass per project per server start.
//! Every failure is a sentence in the status, never a broken chat. No key, URL query or
//! response body ever leaves in an error.
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use awui_core::book::capture::{
    capture_config_of, capture_prompt, capture_unavailable_reason, digest_title, expired_digests, first_user_text, promote_prompt, promotion_chapters, read_capture,
    read_promotion, related_notes, short_sid, strip_thinking, transcript_of, worth_capturing, CaptureConfig, CapturePromptInput, CAPTURE_MAX_ANSWER_BYTES,
    CAPTURE_MAX_TOKENS, CAPTURE_RETRY_DELAY_MS, CAPTURE_TIMEOUT_MAX_MS, CAPTURE_TIMEOUT_MS,
};
use awui_core::book::privacy::looks_secret;
use awui_core::book::service::{BookService, BookShared};
use awui_core::book::store::CaptureJournal;
use awui_core::book::text::today;
use serde_json::{json, Value};

/// The per-call timeout; tests shorten it.
const DEFAULT_TIMEOUT_MS: u64 = CAPTURE_TIMEOUT_MS;
/// Delay before the one retry on 429/5xx; tests shorten it.
const DEFAULT_RETRY_DELAY_MS: u64 = CAPTURE_RETRY_DELAY_MS;

/// A model client failure: one plain sentence with no key, URL query or body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureModelError {
    pub message: String,
    pub timed_out: bool,
    pub aborted: bool,
}

/// One capture attempt's recorded outcome (`MemoryCaptureLast` in src/shared/memory.ts).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureLast {
    pub at: i64,
    pub model: String,
    pub outcome: &'static str,
    pub notes: usize,
    pub bullets: usize,
    pub detail: Option<String>,
}
impl CaptureLast {
    pub fn to_json(&self) -> Value {
        let mut out = json!({"at": self.at, "model": self.model, "outcome": self.outcome, "notes": self.notes, "bullets": self.bullets});
        if let Some(detail) = &self.detail { out["detail"] = json!(detail); }
        out
    }
}

/// The status route's capture block: availability, the hourly count, and the last outcome. No key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureStatus {
    pub available: bool,
    pub reason: Option<String>,
    pub used_this_hour: usize,
    pub last: Option<CaptureLast>,
}
impl CaptureStatus {
    pub fn to_json(&self) -> Value {
        let mut out = json!({"available": self.available, "usedThisHour": self.used_this_hour});
        if let Some(reason) = &self.reason { out["reason"] = json!(reason); }
        if let Some(last) = &self.last { out["last"] = last.to_json(); }
        out
    }
}

/// One POST to `<base>/chat/completions`, with one retry on 429 or 5xx after a short delay.
/// Runs on a blocking thread; the ureq agent never follows redirects and reads a bounded body.
pub fn complete_capture(config: &CaptureConfig, system: &str, prompt: &str, timeout_ms: Option<u64>, retry_delay_ms: Option<u64>) -> Result<(String, String), CaptureModelError> {
    if let Some(problem) = awui_core::book::capture::base_url_problem(&config.base_url) {
        return Err(CaptureModelError { message: problem, timed_out: false, aborted: false });
    }
    complete_chat(config, system, prompt, None, timeout_ms, retry_delay_ms)
}

/// The POST alone, for a caller that has checked the address by its own rule. `extra` is more fields for the body; a server
/// that refuses them (400, 422) is asked once more with the model and the words alone.
pub fn complete_chat(config: &CaptureConfig, system: &str, prompt: &str, extra: Option<Value>, timeout_ms: Option<u64>, retry_delay_ms: Option<u64>) -> Result<(String, String), CaptureModelError> {
    let base = config.base_url.trim_end_matches('/').to_string();
    let timeout_ms = timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS).clamp(1, CAPTURE_TIMEOUT_MAX_MS);
    let retry_delay = Duration::from_millis(retry_delay_ms.unwrap_or(DEFAULT_RETRY_DELAY_MS));
    let model = if config.model.is_empty() { "default".to_string() } else { config.model.clone() };
    let messages = json!([
        {"role": "system", "content": system},
        {"role": "user", "content": prompt},
    ]);
    let mut asked = json!({
        "model": model,
        "temperature": 0,
        // A runaway generation must end: capture output is a few hundred tokens.
        "max_tokens": CAPTURE_MAX_TOKENS,
        "messages": messages,
    });
    let extended = extra.is_some();
    if let (Some(asked), Some(Value::Object(extra))) = (asked.as_object_mut(), extra) { asked.extend(extra); }
    let mut body = asked.to_string();
    let endpoint = format!("{base}/chat/completions");
    let attempt = |body: &str| -> Result<Option<(String, u16)>, CaptureModelError> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_millis(timeout_ms)))
            .timeout_connect(Some(Duration::from_millis(timeout_ms)))
            .timeout_recv_response(Some(Duration::from_millis(timeout_ms)))
            .timeout_recv_body(Some(Duration::from_millis(timeout_ms)))
            .build().into();
        let mut request = agent.post(&endpoint).header("content-type", "application/json");
        if let Some(key) = &config.api_key { request = request.header("authorization", &format!("Bearer {key}")); }
        let mut response = match request.send(body.as_bytes()) {
            Ok(response) => response,
            Err(ureq::Error::Timeout(_)) => return Err(CaptureModelError { message: "The capture model did not answer in time.".into(), timed_out: true, aborted: false }),
            Err(_) => return Err(CaptureModelError { message: "The capture model could not be reached.".into(), timed_out: false, aborted: false }),
        };
        let status = response.status().as_u16();
        if (300..400).contains(&status) {
            return Err(CaptureModelError { message: "The capture model's endpoint redirected, which is refused.".into(), timed_out: false, aborted: false });
        }
        let raw = match response.body_mut().with_config().limit(CAPTURE_MAX_ANSWER_BYTES as u64).read_to_string() {
            Ok(raw) => raw,
            Err(ureq::Error::BodyExceedsLimit(_)) => return Err(CaptureModelError { message: "The capture model's answer was too large.".into(), timed_out: true, aborted: false }),
            Err(ureq::Error::Timeout(_)) => return Err(CaptureModelError { message: "The capture model did not answer in time.".into(), timed_out: true, aborted: false }),
            Err(_) => return Err(CaptureModelError { message: "The capture model's answer could not be read.".into(), timed_out: false, aborted: false }),
        };
        if !(200..300).contains(&status) {
            return Ok(Some((String::new(), status)));
        }
        let parsed: Value = if raw.is_empty() { Value::Null } else {
            serde_json::from_str(&raw).map_err(|_| CaptureModelError { message: "The capture model's answer was not valid JSON.".into(), timed_out: false, aborted: false })?
        };
        let content = parsed.get("choices").and_then(|c| c.get(0)).and_then(|c| c.get("message")).and_then(|m| m.get("content")).and_then(Value::as_str).unwrap_or("");
        let text = strip_thinking(content);
        if text.is_empty() {
            return Err(CaptureModelError { message: "The capture model returned an empty answer.".into(), timed_out: false, aborted: false });
        }
        Ok(Some((text, status)))
    };
    for attempt_index in 0..2 {
        let (text, status) = attempt(&body)?.unwrap_or(("".into(), 0));
        if status == 429 || status >= 500 {
            if attempt_index == 0 {
                std::thread::sleep(retry_delay);
                continue;
            }
            return Err(CaptureModelError { message: format!("The capture model answered HTTP {status}."), timed_out: false, aborted: false });
        }
        if attempt_index == 0 && extended && (status == 400 || status == 422) {
            // A hosted model may refuse the extra fields, a temperature or `max_tokens`; this body is the one they all take.
            body = json!({ "model": model, "messages": messages }).to_string();
            continue;
        }
        // A refused key or an unknown model is a failure to report, not an answer with nothing in it.
        if status >= 400 {
            return Err(CaptureModelError { message: format!("The capture model answered HTTP {status}."), timed_out: false, aborted: false });
        }
        return Ok((text, model));
    }
    Err(CaptureModelError { message: "The capture model did not answer.".into(), timed_out: false, aborted: false })
}

/// The chat a settled run belongs to, as far as capture reads it.
pub struct SettledWork {
    pub chat_id: String,
    pub cwd: String,
    pub items: Vec<Value>,
    pub title: String,
    pub sid: Option<String>,
    pub secret_values: Vec<String>,
}

/// What the capture queue is told about config and the world: the app's live config reader, env and secret check.
pub struct CaptureQueueOptions {
    pub user_config: Arc<dyn Fn() -> Option<awui_core::user_config::UserConfig> + Send + Sync>,
    pub env: awui_core::config::Env,
    pub home: std::path::PathBuf,
    pub state_dir: std::path::PathBuf,
    pub shared: Arc<BookShared>,
    pub timeout_ms: Option<u64>,
    pub retry_delay_ms: Option<u64>,
    pub log: Option<Arc<dyn Fn(&str) + Send + Sync>>,
}

/// After a chat settles, send only the new turns of its run to the configured model and apply
/// the notes and digest through BookStore. Serial per chat, at most two at once in the server.
pub struct CaptureQueue {
    options: CaptureQueueOptions,
    limiter: tokio::sync::Semaphore,
    chains: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    marks: Mutex<HashMap<String, String>>,
    calls: Mutex<std::collections::VecDeque<Instant>>,
    expired: Mutex<HashSet<String>>,
    last: Mutex<Option<CaptureLast>>,
    disposed: std::sync::atomic::AtomicBool,
    /// Handle of the last storage write, for tests that check when it is done.
    tasks: Mutex<Vec<tokio::task::JoinHandle<()>>>,
}

fn now_ms() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0) }

impl CaptureQueue {
    pub fn new(options: CaptureQueueOptions) -> Arc<Self> {
        Arc::new(Self {
            options,
            limiter: tokio::sync::Semaphore::new(2),
            chains: Mutex::new(HashMap::new()),
            marks: Mutex::new(HashMap::new()),
            calls: Mutex::new(std::collections::VecDeque::new()),
            expired: Mutex::new(HashSet::new()),
            last: Mutex::new(None),
            disposed: std::sync::atomic::AtomicBool::new(false),
            tasks: Mutex::new(Vec::new()),
        })
    }

    pub fn is_disposed(&self) -> bool { self.disposed.load(std::sync::atomic::Ordering::SeqCst) }

    fn config(&self) -> CaptureConfig {
        capture_config_of((self.options.user_config)().and_then(|c| c.memory).and_then(|m| m.capture).as_ref(), &self.options.env)
    }

    fn book(&self) -> BookService {
        // Built the same way book_routes::book_service builds it, from the live config.
        let config = awui_core::book::service::MemoryConfig::from_user((self.options.user_config)().as_ref());
        BookService {
            config: awui_core::book::service::ServiceConfig {
                memory: config,
                home: self.options.home.clone(),
                state_dir: self.options.state_dir.clone(),
                env_pi_memory_dir: self.options.env.get("PI_MEMORY_DIR").map(str::to_string),
                env_pi_coding_agent_dir: self.options.env.get("PI_CODING_AGENT_DIR").map(str::to_string),
            },
            shared: Arc::clone(&self.options.shared),
        }
    }

    fn memory_on(&self) -> bool {
        awui_core::book::service::MemoryConfig::from_user((self.options.user_config)().as_ref()).enabled
    }

    fn prune_calls(&self, calls: &mut std::collections::VecDeque<Instant>) {
        while calls.front().is_some_and(|at| at.elapsed() >= Duration::from_secs(3_600)) { calls.pop_front(); }
    }

    /// Take one call from the hourly budget; false when it is used up.
    fn spend(&self, config: &CaptureConfig) -> bool {
        let mut calls = self.calls.lock().unwrap_or_else(|e| e.into_inner());
        self.prune_calls(&mut calls);
        if calls.len() >= config.max_per_hour as usize { return false; }
        calls.push_back(Instant::now());
        true
    }

    /// The status route's capture block: availability, the hourly count, and the last outcome. No key.
    pub fn status(&self) -> CaptureStatus {
        let memory_on = self.memory_on();
        let config = self.config();
        let reason = if self.is_disposed() { Some("The server is shutting down.".to_string()) } else { capture_unavailable_reason(&config, memory_on) };
        let mut calls = self.calls.lock().unwrap_or_else(|e| e.into_inner());
        self.prune_calls(&mut calls);
        let used = calls.len();
        drop(calls);
        CaptureStatus { available: reason.is_none(), reason, used_this_hour: used, last: self.last.lock().unwrap_or_else(|e| e.into_inner()).clone() }
    }

    fn record(&self, entry: CaptureLast) { *self.last.lock().unwrap_or_else(|e| e.into_inner()) = Some(entry); }
    fn skip(&self, model: &str, detail: &str) { self.record(CaptureLast { at: now_ms(), model: model.into(), outcome: "skipped", notes: 0, bullets: 0, detail: Some(detail.into()) }); }
    fn fail(&self, model: &str, detail: &str) { self.record(CaptureLast { at: now_ms(), model: model.into(), outcome: "failed", notes: 0, bullets: 0, detail: Some(detail.into()) }); }

    /// Tell the queue a chat went from running to idle; the work runs in the background.
    pub fn note_settled(self: &Arc<Self>, work: SettledWork) {
        if self.is_disposed() { return; }
        let memory_on = self.memory_on();
        let config = self.config();
        if capture_unavailable_reason(&config, memory_on).is_some() { return; }
        let book = self.book();
        let project = book.project_for(&work.cwd);
        self.expire_once(&project);
        let sid = work.sid.as_deref().map(short_sid);
        let title = if work.title.is_empty() { let first = first_user_text(&work.items); if first.is_empty() { "session".into() } else { first } } else { work.title.clone() };
        let work = SettledWork { title, sid, ..work };
        let previous = {
            let mut chains = self.chains.lock().unwrap_or_else(|e| e.into_inner());
            let chain = chains.entry(work.chat_id.clone()).or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))).clone();
            (chain, work.chat_id.clone())
        };
        let (chain, chat_id) = previous;
        let queue = Arc::clone(self);
        let handle = tokio::spawn(async move {
            let _guard = chain.lock().await;
            queue.run_capture(work).await;
            let mut chains = queue.chains.lock().unwrap_or_else(|e| e.into_inner());
            if chains.len() > 1000 { chains.retain(|_, value| Arc::strong_count(value) > 1); }
            let _ = &chat_id;
        });
        self.track(handle);
    }

    /// Keep a handle for `drain`, letting go of the finished ones.
    fn track(&self, handle: tokio::task::JoinHandle<()>) {
        let mut tasks = self.tasks.lock().unwrap_or_else(|e| e.into_inner());
        tasks.retain(|task| !task.is_finished());
        tasks.push(handle);
    }

    /// Wait for all spawned capture work to finish (tests).
    pub async fn drain(&self) {
        loop {
            let handles: Vec<_> = self.tasks.lock().unwrap_or_else(|e| e.into_inner()).drain(..).collect();
            if handles.is_empty() { break; }
            for handle in handles { let _ = handle.await; }
        }
    }

    fn new_items(&self, work: &SettledWork) -> Vec<Value> {
        let mut marks = self.marks.lock().unwrap_or_else(|e| e.into_inner());
        let mark = marks.get(&work.chat_id).cloned();
        let at = mark.and_then(|mark| work.items.iter().position(|item| item.get("id").and_then(Value::as_str) == Some(mark.as_str())));
        let start = match at {
            Some(index) => index + 1,
            None => work.items.iter().rposition(|item| item.get("kind").and_then(Value::as_str) == Some("user") && item.get("interjected").and_then(Value::as_bool) != Some(true)).unwrap_or(0),
        };
        let slice: Vec<Value> = work.items.iter().skip(start).cloned().collect();
        if let Some(last) = slice.last().and_then(|item| item.get("id").and_then(Value::as_str)) {
            if marks.len() > 1000 && !marks.contains_key(&work.chat_id) { if let Some(key) = marks.keys().next().cloned() { marks.remove(&key); } }
            marks.insert(work.chat_id.clone(), last.to_string());
        }
        slice
    }

    async fn run_capture(self: &Arc<Self>, work: SettledWork) {
        if self.is_disposed() { return; }
        // Read the config again inside the serial chain: the caller may have changed it while queued.
        let mut memory_on = self.memory_on();
        let mut config = self.config();
        if capture_unavailable_reason(&config, memory_on).is_some() { return; }
        let items = self.new_items(&work);
        if items.is_empty() { return; }
        let transcript = transcript_of(&items);
        let plan = worth_capturing(&transcript);
        if !plan.capture {
            self.skip(&config.model, "The run was only an acknowledgement, so there was nothing to capture.");
            return;
        }
        let known_secret = crate::orchestration::holds_known_secret(&transcript.text, &work.secret_values);
        if looks_secret(&transcript.text) || config.api_key.as_ref().is_some_and(|key| transcript.text.contains(key.as_str())) || known_secret {
            self.skip(&config.model, "The transcript looks like a credential, so nothing was sent.");
            return;
        }
        let _permit = self.limiter.acquire().await.expect("capture limiter");
        if self.is_disposed() { return; }
        // Counted after the wait, so chats that queued together cannot pass the cap together.
        if !self.spend(&config) {
            self.skip(&config.model, &format!("The hourly capture limit ({}) was reached.", config.max_per_hour));
            return;
        }
        let counted = config.clone();
        let book = self.book();
        let Some((store, project)) = book.capture_access(&work.cwd) else { return; };
        let journal_on = !project.is_empty() && work.sid.is_some();
        let digest: Vec<String> = if journal_on { store.book.journal(&project).into_iter().find(|entry| work.sid.as_deref() == Some(entry.sid.as_str())).map(|entry| entry.bullets).unwrap_or_default() } else { Vec::new() };
        let chapters = if plan.notes { awui_core::book::capture::capture_chapters(&store.book, &project) } else { Vec::new() };
        let related = if plan.notes { related_notes(&store.book, &transcript.text, &project) } else { Vec::new() };
        let (system, prompt) = capture_prompt(&CapturePromptInput { transcript: &transcript.text, project: &project, date: None, notes_on: plan.notes, journal_on, chapters: &chapters, related: &related, digest: &digest, max_bullets: None });
        let timeout = self.options.timeout_ms;
        let retry = self.options.retry_delay_ms;
        let answer = {
            let config = config.clone();
            tokio::task::spawn_blocking(move || complete_capture(&config, &system, &prompt, timeout, retry)).await
        };
        let answer = match answer {
            Ok(Ok(answer)) => answer,
            Ok(Err(error)) => {
                if !error.aborted && !self.is_disposed() { self.fail(&counted.model, &error.message); }
                return;
            }
            Err(_) => { self.fail(&counted.model, "The capture model task failed."); return; }
        };
        if self.is_disposed() { return; }
        // Check again that memory and capture are still on before writing anything.
        memory_on = self.memory_on();
        config = self.config();
        if capture_unavailable_reason(&config, memory_on).is_some() {
            self.skip(&counted.model, "Memory capture was turned off while the model was answering, so nothing was written.");
            return;
        }
        let book = self.book();
        let Some((mut store, project_after)) = book.capture_access(&work.cwd) else { return; };
        let project_for_block = project_after.clone();
        let journal_on_after = !project_after.is_empty() && work.sid.is_some();
        let read = read_capture(&answer.0, plan.notes, journal_on_after, &transcript.text, Some(&digest), None);
        let journal_bullets: Option<Vec<String>> = read.journal.clone();
        let journal_owned: Option<(String, String, String, Vec<String>)> = match (&journal_bullets, &work.sid, project_after.is_empty()) {
            (Some(bullets), Some(sid), false) => Some((sid.clone(), digest_title(&work.title), today(), bullets.clone())),
            _ => None,
        };
        let date = today();
        let applied = {
            let ops = read.ops.clone();
            tokio::task::spawn_blocking(move || {
                let journal = journal_owned.as_ref().map(|(sid, title, date, bullets)| CaptureJournal { sid, title, date, bullets });
                store.apply_capture(&project_for_block, &ops, journal, Some(&date))
            }).await
        };
        let written = match applied { Ok(Ok(written)) => written, Ok(Err(error)) => { self.fail(&counted.model, &error.message); return; } Err(_) => { self.fail(&counted.model, "The memory book task failed."); return; } };
        let notes = written.applied.iter().filter(|a| a.ok).count();
        let bullets = written.journal_bullets;
        if notes > 0 || bullets > 0 {
            self.record(CaptureLast { at: now_ms(), model: answer.1, outcome: "saved", notes, bullets, detail: None });
        } else {
            self.record(CaptureLast { at: now_ms(), model: answer.1, outcome: "nothing", notes: 0, bullets: 0, detail: None });
        }
        self.expire_once(&project_after);
    }

    /// Expire one project's old journal digests, once per server start: promote lasting facts, then drop the rest.
    /// Only while capture is on and usable: memory alone must never delete digests the person's own Pi wrote.
    pub fn expire_once(self: &Arc<Self>, project: &str) {
        if project.is_empty() || self.is_disposed() { return; }
        {
            let expired = self.expired.lock().unwrap_or_else(|e| e.into_inner());
            if expired.contains(project) { return; }
        }
        if capture_unavailable_reason(&self.config(), self.memory_on()).is_some() { return; }
        self.expired.lock().unwrap_or_else(|e| e.into_inner()).insert(project.to_string());
        let this = Arc::clone(self);
        let project = project.to_string();
        let handle = tokio::spawn(async move {
            if let Err(error) = this.expire_project(&project).await
                && let Some(log) = &this.options.log { log(&format!("memory expiry: {error}")); }
        });
        self.track(handle);
    }

    /// One expiry pass. A failed promotion keeps the digests for the next start.
    async fn expire_project(self: &Arc<Self>, project: &str) -> Result<(), String> {
        let config = self.config();
        let book = self.book();
        let Some(store) = book.capture_store() else { return Ok(()) };
        if config.ttl_days == 0 { return Ok(()); }
        let now = SystemTime::now();
        let due = expired_digests(&store.book.journal(project), |entry| entry.date.clone(), config.ttl_days, now);
        if due.is_empty() || !self.spend(&config) { return Ok(()); }
        let chapters = promotion_chapters(&store.book, project);
        let (system, prompt) = promote_prompt(&chapters, &due);
        let timeout = self.options.timeout_ms;
        let retry = self.options.retry_delay_ms;
        let answer = {
            let config = config.clone();
            tokio::task::spawn_blocking(move || complete_capture(&config, &system, &prompt, timeout, retry)).await
        };
        let answer = answer.map_err(|error| error.to_string())?.map_err(|error| error.message)?;
        if self.is_disposed() || capture_unavailable_reason(&self.config(), self.memory_on()).is_some() { return Ok(()); }
        let book = self.book();
        let Some(mut store2) = book.capture_store() else { return Ok(()) };
        let date = today();
        let ops = read_promotion(&answer.0)?;
        let ttl = config.ttl_days;
        let now_secs = now;
        let project_owned = project.to_string();
        tokio::task::spawn_blocking(move || -> Result<(), String> {
            let applied = store2.apply_capture(&project_owned, &ops, None, Some(&date)).map_err(|error| error.message)?;
            if applied.applied.iter().any(|a| !a.ok && a.note != "already recorded") { return Err("journal promotion incomplete; retained for retry".into()); }
            let expired = store2.expire_journal(&project_owned, ttl, now_secs, Some(&due)).map_err(|error| error.message)?;
            if expired.conflict { return Err("journal changed during promotion; retained for retry".into()); }
            Ok(())
        }).await.map_err(|error| error.to_string())?
    }

    /// Stop starting new work and writing answers (server shutdown). A POST already under way ends with its own timeout.
    pub fn dispose(&self) {
        self.disposed.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};

    use super::*;

    #[test]
    fn a_server_that_refuses_the_extra_fields_is_asked_again_with_the_words_alone() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || ["400 Bad Request", "200 OK"].map(|status| {
            let (mut socket, _) = listener.accept().unwrap();
            let (mut seen, mut part) = (Vec::new(), [0; 4096]);
            let body = loop {
                let count = socket.read(&mut part).unwrap();
                seen.extend_from_slice(&part[..count]);
                let text = String::from_utf8_lossy(&seen).into_owned();
                if let Some((_, body)) = text.split_once("\r\n\r\n") && let Ok(body) = serde_json::from_str::<Value>(body) { break body; }
            };
            let answer = r#"{"choices":[{"message":{"content":"yes"}}]}"#;
            write!(socket, "HTTP/1.1 {status}\r\ncontent-type: application/json\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{answer}", answer.len()).unwrap();
            body
        }));
        let config = CaptureConfig { enabled: true, model: "tiny".into(), base_url, api_key: None, max_per_hour: 0, ttl_days: 0 };
        let said = complete_chat(&config, "s", "p", Some(json!({ "reasoning_effort": "none" })), Some(5_000), Some(1)).unwrap();
        assert_eq!(said.0, "yes");
        let [first, second] = server.join().unwrap();
        assert_eq!((&first["reasoning_effort"], &first["temperature"]), (&json!("none"), &json!(0)));
        assert_eq!(second, json!({ "model": "tiny", "messages": [{ "role": "system", "content": "s" }, { "role": "user", "content": "p" }] }));
    }
}
