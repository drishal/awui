//! The optional normalizer asks about settled calls that the built-in parsers could
//! not place: `command` / `other` with non-empty output. Every failure leaves the row unchanged
//! and records only its class. It has two kinds of source.
//!
//! A chat model (this chat's own, another agent's, an OpenAI-compatible API's) reads an output that looks
//! like a result and writes the row's facts, which reader.rs checks against the output; asked for live
//! progress, it names a running job's line shapes once and awui reads the rest. Those requests are slow and
//! cost real tokens, so they go one at a time under an hourly limit. awui-http asks them (`ModelAsker`).
//!
//! A decision service answers a closed question: nothing is published until both the Noul and the chosen
//! option's own probability clear their gates. Confidence is recorded but never used as a gate. They are:
//! your own server over plain HTTP (400 ms), Command Code Jev and configurable Jev (2500 ms), and
//! Workers AI (1000 ms), each with its own URL, key and model.
//! A transport is injected here so tests never hit a network. awui-http runs the real ureq
//! blocking call through spawn_blocking with the timeout in TransportRequest.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::cache::{CachedDecision, DecisionCache, DecisionKeyParts, decision_key};
use super::config::{DEFAULT_DECISION_MODEL, NormalizerBackend, NormalizerConfig};
use super::reader::{PROGRESS_SYSTEM, ProgressRules, READ_SYSTEM, Reading, looks_like_result, read_answer, read_rules};
use super::redact::{EgressIdentity, build_egress_state, candidate_pairs, redact_for_egress, relativize_for_egress, scrubbed_item};
use super::systemone::{BackendCall, NoulCriteria, SystemOneAnswer, SystemOneQuestion, SystemOneReply, build_system_one_request, read_system_one_reply, reply_error_of};
use super::{ToolDecision, ToolDecisionPatch};

const CALLS_PER_MINUTE: usize = 20;
const CALLS_PER_RUN: usize = 200;
pub const MAX_REPLY_CHARS: usize = 256 * 1024;
const MAX_BUDGET_CHATS: usize = 500;
const MAX_NAMED_FAILURES: usize = 8;
/// Commands whose progress lines are already known, so a build run again asks nothing.
const MAX_KNOWN_RULES: usize = 100;
const HOUR_MS: i64 = 3_600_000;

/// The narrow transport contract. Its fields may contain tool output and a key;
/// implementations and tests must never place them in logs or status messages.
#[derive(Clone)]
pub struct TransportRequest {
    /// Backend identity for the transport's URL scheme guard, never part of the JSON body.
    pub backend: NormalizerBackend,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub body: String,
    pub timeout_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransportResponse {
    pub status: u16,
    pub body: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportError {
    Timeout,
    Other,
    TooLarge,
}

pub trait NormalizerTransport: Send + Sync {
    fn post<'a>(&'a self, request: TransportRequest) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<TransportResponse, TransportError>> + Send + 'a>>;
}

/// One question for a chat model. The config says which: the chat's own, a named agent's, or an API's.
pub struct ModelQuestion {
    pub config: NormalizerConfig,
    /// The chat it is about; None for the settings' Test, which has none.
    pub chat_id: Option<String>,
    pub system: &'static str,
    pub prompt: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelAnswer {
    pub text: String,
    pub model: String,
}

/// Who puts a question to a chat model; Err is one sentence for the settings' Test.
pub trait ModelAsker: Send + Sync {
    fn ask<'a>(&'a self, question: ModelQuestion) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<ModelAnswer, String>> + Send + 'a>>;
}

/// Where a call is being decided: path prefixes for redaction and the budget's run identity.
#[derive(Debug, Clone)]
pub struct DecisionContext {
    pub chat_id: String,
    pub harness: String,
    pub workspace: String,
    pub run_started_at: Option<i64>,
}

/// The same wire shape as NormalizerStatus, without exposing a key or a provider body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NormalizerStatus {
    pub backend: String,
    pub last_error: Option<String>,
    pub cache_hits: u64,
    pub cache_misses: u64,
    pub decisions: u64,
    pub spent_input_tokens: u64,
}

/// The same wire shape as the settings Test's NormalizerProbe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NormalizerProbe {
    pub ok: bool,
    pub backend: String,
    pub model: String,
    pub latency_ms: i64,
    pub input_tokens: u64,
    pub answers_seen: Vec<String>,
    pub error: Option<String>,
    pub status: NormalizerStatus,
}

fn questions() -> BTreeMap<String, SystemOneQuestion> {
    BTreeMap::from([
        (
            "show_test_card".to_string(),
            SystemOneQuestion::Noul {
                instructions: "Should this tool output be shown as a test-run card rather than a plain command row?".to_string(),
                criteria: NoulCriteria {
                    yes: "The output is a test runner's report of tests that ran, with pass or fail results.".to_string(),
                    no: "The output is a build, a lint, an install, or a command that ran no tests.".to_string(),
                },
            },
        ),
        (
            "kind".to_string(),
            SystemOneQuestion::Choice {
                instructions: "What kind of tool call produced this output?".to_string(),
                criteria: BTreeMap::from([
                    ("test".to_string(), "A test runner reporting per-test results".to_string()),
                    ("command".to_string(), "A shell command that is not a test run".to_string()),
                    ("other".to_string(), "Neither of the above".to_string()),
                ]),
            },
        ),
    ])
}

fn named_failures(item: &Value) -> Vec<String> {
    let mut names = Vec::new();
    for candidate in item.get("candidates").and_then(Value::as_array).into_iter().flatten() {
        if candidate.get("key").and_then(Value::as_str) != Some("failing_test") {
            continue;
        }
        let Some(value) = candidate.get("value").filter(|value| value.is_string() || value.is_number()) else { continue };
        let name = match value {
            Value::String(text) => text.clone(),
            number => number.to_string(),
        };
        if name.is_empty() || names.contains(&name) {
            continue;
        }
        names.push(name);
        if names.len() >= MAX_NAMED_FAILURES {
            break;
        }
    }
    names
}

/// Two questions always; a failing-test Choice only when at least two sniffer candidates
/// give the model a closed set to choose among. It cannot invent a test name accepted by the gate.
pub fn questions_for(item: &Value) -> BTreeMap<String, SystemOneQuestion> {
    let mut questions = questions();
    let named = named_failures(item);
    if named.len() < 2 {
        return questions;
    }
    let mut evidence = BTreeMap::new();
    for candidate in item.get("candidates").and_then(Value::as_array).into_iter().flatten() {
        if candidate.get("key").and_then(Value::as_str) != Some("failing_test") {
            continue;
        }
        let Some(value) = candidate.get("value") else { continue };
        let name = match value { Value::String(text) => text.clone(), Value::Number(number) => number.to_string(), _ => continue };
        let line = candidate.get("evidence").and_then(Value::as_str).and_then(|text| text.lines().next()).unwrap_or("").trim();
        if !line.is_empty() {
            evidence.entry(name).or_insert_with(|| line.chars().take(160).collect::<String>());
        }
    }
    questions.insert(
        "failing_test".to_string(),
        SystemOneQuestion::Choice {
            instructions: "Which test does this output identify as the failing test to name on the card?".to_string(),
            criteria: named.into_iter().map(|name| {
                let criterion = evidence.get(&name).cloned().unwrap_or_else(|| "A failing test this output names".to_string());
                (name, criterion)
            }).collect(),
        },
    );
    questions
}

/// Only a fallback family with output is open to an answer. A family the harness or
/// sniffers settled is never sent, nor is a running or blank result.
pub fn eligible_for_decision(item: &Value) -> bool {
    if item.get("kind").and_then(Value::as_str) != Some("tool") || item.get("status").and_then(Value::as_str) == Some("running") {
        return false;
    }
    let family = item.get("toolKind").and_then(Value::as_str).or_else(|| item.get("category").and_then(Value::as_str));
    matches!(family, Some("command" | "other")) && item.get("output").and_then(Value::as_str).is_some_and(|output| !output.trim().is_empty())
}

fn encode_uri_component(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Where one decision service's request goes: URL, model, key, timeout and whether it is remote. None for a
/// chat model, or without its key or address.
pub fn backend_plan(config: &NormalizerConfig) -> Option<BackendCall> {
    let timeout = config.timeout_ms;
    let call = |url: String, model: String, key: Option<String>, default: u64, remote: bool| BackendCall { backend: config.backend, url, model, key, timeout_ms: timeout.unwrap_or(default), remote };
    let model = if config.decision_model.is_empty() { DEFAULT_DECISION_MODEL } else { config.decision_model.as_str() };
    match config.backend {
        NormalizerBackend::Chat | NormalizerBackend::Agent | NormalizerBackend::OpenaiApi => None,
        NormalizerBackend::LocalClefFlash => {
            if config.endpoint.is_empty() { return None; }
            Some(call(config.endpoint.clone(), model.to_string(), None, 400, false))
        }
        NormalizerBackend::CommandCodeJev => {
            if config.keys.command_code.is_none() { return None; }
            Some(call("https://api.commandcode.ai/provider/v1/systemone".to_string(), "typesafe/jev-1.14.0".to_string(), config.keys.command_code.clone(), 2500, true))
        }
        NormalizerBackend::Jev => {
            if config.keys.jev.is_none() { return None; }
            Some(call(config.jev_base_url.clone(), config.jev_model.clone(), config.keys.jev.clone(), 2500, true))
        }
        NormalizerBackend::WorkersAiClefFlash => {
            if config.keys.cloudflare.is_none() || config.cloudflare_account_id.is_empty() { return None; }
            let account = encode_uri_component(&config.cloudflare_account_id);
            let path = if model.starts_with('@') { model.to_string() } else { format!("@cf/cloudflare/{model}") };
            Some(call(format!("https://api.cloudflare.com/client/v4/accounts/{account}/ai/run/{path}"), model.to_string(), config.keys.cloudflare.clone(), 1000, true))
        }
    }
}

/// Why the selected source cannot be used yet, in the words the settings Test shows; None when it can.
pub fn unusable_reason(config: &NormalizerConfig) -> Option<String> {
    if backend_plan(config).is_some() { return None; }
    match config.backend {
        NormalizerBackend::CommandCodeJev => Some("Command Code has no key: set it in Settings → Tool cards, or set CMD_API_KEY for the server.".into()),
        NormalizerBackend::Jev => Some("Jev has no key: set it in Settings → Tool cards, or set TYPESAFE_API_KEY for the server.".into()),
        NormalizerBackend::WorkersAiClefFlash => Some("Workers AI needs an account id and an API token: set both in Settings → Tool cards.".into()),
        named => awui_core::user_config::normalizer_unnamed(named.as_str(), &config.endpoint, &config.agent_harness, (&config.api_base_url, &config.api_model)),
    }
}

#[derive(Debug, Clone)]
struct Budget {
    window_start: i64,
    window_count: usize,
    run: Option<i64>,
    run_count: usize,
}

#[derive(Default)]
struct Counters {
    budgets: HashMap<String, Budget>,
    spent_input_tokens: u64,
    decisions: u64,
    last_error: Option<String>,
    /// When each chat-model request of the last hour went out.
    asks: Vec<i64>,
    known_rules: HashMap<String, ProgressRules>,
}

/// Dependencies are resolved at each decision, so a saved config needs no restart.
/// A missing configuration is inert: no request is even built.
pub struct NormalizerService {
    config: Arc<dyn Fn() -> Option<NormalizerConfig> + Send + Sync>,
    home: Arc<dyn Fn() -> String + Send + Sync>,
    transport: Arc<dyn NormalizerTransport>,
    cache: Arc<DecisionCache>,
    now: Arc<dyn Fn() -> i64 + Send + Sync>,
    counters: Mutex<Counters>,
    /// Set once the server can open a chat; without it a chat model cannot be asked.
    asker: OnceLock<Arc<dyn ModelAsker>>,
    /// The one chat-model request being answered; the next waits its turn.
    asking: tokio::sync::Mutex<()>,
}

impl NormalizerService {
    pub fn new(
        config: Arc<dyn Fn() -> Option<NormalizerConfig> + Send + Sync>,
        home: Arc<dyn Fn() -> String + Send + Sync>,
        transport: Arc<dyn NormalizerTransport>,
        cache_file: Option<PathBuf>,
        now: Arc<dyn Fn() -> i64 + Send + Sync>,
    ) -> Self {
        Self { config, home, transport, cache: Arc::new(DecisionCache::new(cache_file, now.clone())), now, counters: Mutex::new(Counters::default()), asker: OnceLock::new(), asking: tokio::sync::Mutex::new(()) }
    }

    pub fn set_asker(&self, asker: Arc<dyn ModelAsker>) { let _ = self.asker.set(asker); }

    fn now(&self) -> i64 {
        (self.now)()
    }

    fn config(&self) -> Option<NormalizerConfig> {
        // Loading a broken config yields no decision rather than panicking in a chat's event fold.
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (self.config)())).ok().flatten()
    }

    /// Decide one settled call. The caller has already drawn and streamed its row before awaiting
    /// this method, so a later patch can re-put the row as it then stands.
    pub async fn decide(&self, item: &Value, where_: &DecisionContext) -> Option<ToolDecisionPatch> {
        let config = self.config()?;
        if !config.enabled {
            return None;
        }
        if !eligible_for_decision(item) {
            return None;
        }
        if config.backend.is_model() {
            return self.read(item, where_, config).await;
        }
        let call = backend_plan(&config)?;
        if !self.may_spend(where_) {
            return None;
        }
        // Scrubbed before anything is built from it: the questions quote the proposals too.
        let scrubbed = call.remote.then(|| scrubbed_item(item));
        let item = scrubbed.as_ref().unwrap_or(item);
        let pairs = candidate_pairs(item);
        let home = (self.home)();
        let identity = EgressIdentity { harness: &where_.harness, workspace: &where_.workspace, home: &home };
        let (state, sent) = build_egress_state(item, &identity, call.remote);
        let key = decision_key(&DecisionKeyParts {
            backend: call.backend,
            model: call.model.clone(),
            min_choice: config.min_choice,
            min_noul: config.min_noul,
            tool_name: item.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
            candidates: pairs,
            output: sent,
        });
        if config.cache {
            self.cache.ready().await;
            if let Some(cached) = self.cache.get(&key) {
                self.decision_made();
                return Some(ToolDecisionPatch { tool_kind: cached.tool_kind, decided: cached.decided });
            }
        }
        let reply = self.send(&call, state, questions_for(item)).await?;
        self.spent(reply.usage.input_tokens);
        let patch = self.gate(&reply, &config, &call)?;
        if config.cache {
            self.cache.set(key, CachedDecision { tool_kind: patch.tool_kind.clone(), decided: patch.decided.clone() });
        }
        self.decision_made();
        Some(patch)
    }

    /// A chat model's reading of one call, when the output looks like a result no parser here knows.
    async fn read(&self, item: &Value, where_: &DecisionContext, config: NormalizerConfig) -> Option<ToolDecisionPatch> {
        let output = item.get("output").and_then(Value::as_str).unwrap_or("");
        if !looks_like_result(output) || has_facts(item) { return None; }
        let home = (self.home)();
        let (state, sent) = build_egress_state(item, &EgressIdentity { harness: &where_.harness, workspace: &where_.workspace, home: &home }, true);
        let by = config.backend;
        let said = self.ask_model(config, Some(&where_.chat_id), READ_SYSTEM, state.to_string()).await?;
        let Some(reading) = read_answer(&said.text, &sent) else {
            self.error("the model's answer did not match the output");
            return None;
        };
        let Reading::Facts(answer) = reading else { return None };
        self.decision_made();
        let family = item.get("toolKind").or_else(|| item.get("category")).and_then(Value::as_str).unwrap_or("command");
        Some(ToolDecisionPatch {
            tool_kind: if answer.test { "test" } else { family }.to_string(),
            decided: ToolDecision { by, facts: Some(answer.facts), error: answer.error, failed: answer.failed.then_some(true), at: self.now(), ..Default::default() },
        })
    }

    /// Whether a running job may be asked about at all: the caller looks once a second.
    pub fn learns_progress(&self) -> bool { self.config().is_some_and(|config| config.enabled && config.live_progress && config.backend.is_model()) }

    /// How a running job writes its progress, read once by the chat model: None when that is off, or no line says.
    pub async fn progress_rules(&self, label: &str, output: &str, chat_id: &str, workspace: &str) -> Option<ProgressRules> {
        let config = self.config().filter(|config| config.enabled && config.live_progress && config.backend.is_model())?;
        // The same command run again, whatever number (a port, a shard) differs in it.
        let command = regex::Regex::new("[0-9]+").ok()?.replace_all(label, "#").into_owned();
        if let Some(known) = self.counters.lock().ok()?.known_rules.get(&command) { return Some(known.clone()); }
        let home = (self.home)();
        let clean = |text: &str| relativize_for_egress(&redact_for_egress(text), &home, workspace);
        let shown = clean(output);
        let said = self.ask_model(config, Some(chat_id), PROGRESS_SYSTEM, json!({ "command": clean(label), "output": shown }).to_string()).await?;
        let rules = read_rules(&said.text, &shown)?;
        if let Ok(mut counters) = self.counters.lock() {
            if counters.known_rules.len() >= MAX_KNOWN_RULES { counters.known_rules.clear(); }
            counters.known_rules.insert(command, rules.clone());
        }
        self.decision_made();
        Some(rules)
    }

    /// One chat-model request, after the one before it and inside the hourly limit; every failure is one sentence in the status.
    async fn ask_model(&self, config: NormalizerConfig, chat_id: Option<&str>, system: &'static str, prompt: String) -> Option<ModelAnswer> {
        if let Some(reason) = unusable_reason(&config) {
            self.error(&reason);
            return None;
        }
        let Some(asker) = self.asker.get() else {
            self.error("no agent can be asked here");
            return None;
        };
        if !self.may_ask(config.requests_per_hour) {
            self.error(&format!("the limit of {} requests an hour is reached", config.requests_per_hour));
            return None;
        }
        let _turn = self.asking.lock().await;
        match asker.ask(ModelQuestion { config, chat_id: chat_id.map(str::to_string), system, prompt }).await {
            Ok(answer) => { self.error(""); Some(answer) }
            Err(reason) => { self.error(&reason); None }
        }
    }

    fn may_ask(&self, limit: u32) -> bool {
        let now = self.now();
        let Ok(mut counters) = self.counters.lock() else { return false };
        counters.asks.retain(|at| now - at < HOUR_MS);
        if counters.asks.len() >= limit as usize { return false; }
        counters.asks.push(now);
        true
    }

    fn decision_made(&self) {
        let mut counters = self.counters.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        counters.decisions += 1;
    }

    fn spent(&self, input_tokens: u64) {
        let mut counters = self.counters.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        counters.spent_input_tokens += input_tokens;
    }

    /// Both thresholds are required. The failing-test pick has its own threshold: below it
    /// the ordinary sniffer count remains, with no model-invented name attached.
    fn gate(&self, reply: &SystemOneReply, config: &NormalizerConfig, call: &BackendCall) -> Option<ToolDecisionPatch> {
        let Some(SystemOneAnswer::Noul { noul }) = reply.answers.get("show_test_card") else { return None };
        if *noul < config.min_noul {
            return None;
        }
        let Some(SystemOneAnswer::Choice { choice, probabilities, confidence }) = reply.answers.get("kind") else { return None };
        if !["test", "command", "other"].contains(&choice.as_str()) {
            return None;
        }
        let probability = *probabilities.get(choice)?;
        if probability < config.min_choice {
            return None;
        }
        let mut picks = BTreeMap::new();
        if let Some(SystemOneAnswer::Choice { choice, probabilities, .. }) = reply.answers.get("failing_test") {
            let pick = probabilities.get(choice).copied();
            if pick.is_some_and(|probability| probability >= config.min_choice) {
                picks.insert("failing_test".to_string(), choice.clone());
            }
        }
        Some(ToolDecisionPatch {
            tool_kind: choice.clone(),
            decided: ToolDecision {
                by: call.backend,
                probability: Some(probability),
                confidence: *confidence,
                field: Some("kind".to_string()),
                picks: (!picks.is_empty()).then_some(picks),
                at: self.now(),
                ..Default::default()
            },
        })
    }

    /// One bounded request. HTTP refusal bodies are read only for the browser-signature class;
    /// no response body ever lands in status or in a diagnostic string.
    async fn send(&self, call: &BackendCall, state: Value, questions: BTreeMap<String, SystemOneQuestion>) -> Option<SystemOneReply> {
        let built = build_system_one_request(call, state, questions);
        let body = match serde_json::to_string(&built.body) {
            Ok(body) => body,
            Err(_) => {
                self.error("the request did not complete");
                return None;
            }
        };
        let response = self.transport.post(TransportRequest { backend: call.backend, url: built.url, headers: built.headers, body, timeout_ms: call.timeout_ms }).await;
        let text = match response {
            Ok(response) if !(200..300).contains(&response.status) => {
                self.error(&reply_error_of(response.status, &response.body.chars().take(4096).collect::<String>()));
                return None;
            }
            Ok(response) => response.body,
            Err(TransportError::Timeout) => {
                self.error(&format!("no answer within {} ms", call.timeout_ms));
                return None;
            }
            Err(TransportError::TooLarge) => {
                self.error("the reply was too large");
                return None;
            }
            Err(TransportError::Other) => {
                self.error("the request did not complete");
                return None;
            }
        };
        if text.chars().count() > MAX_REPLY_CHARS {
            self.error("the reply was too large");
            return None;
        }
        let reply = serde_json::from_str::<Value>(&text).ok().and_then(|json| read_system_one_reply(&json));
        let Some(reply) = reply else {
            self.error("the reply carried no answers");
            return None;
        };
        self.error("");
        Some(reply)
    }

    fn error(&self, error: &str) {
        if let Ok(mut counters) = self.counters.lock() {
            counters.last_error = (!error.is_empty()).then(|| error.to_string());
        }
    }

    /// The settings Test sends a fixed two-line example, never a stored tool call.
    pub async fn probe(&self) -> NormalizerProbe {
        let config = self.config();
        let Some(config) = config.filter(|config| config.enabled) else {
            return self.probe_answer(false, "disabled", "", 0, 0, Vec::new(), Some("Model-assisted tool cards are off.".to_string()));
        };
        let item = json!({
            "kind":"tool", "id":"probe", "name":"Bash", "args":"", "status":"done",
            "output":"Test Files  1 passed (1)\n     Tests  3 passed (3)", "truncated":false,
            "category":"command", "summary":"npm run test", "paths":[]
        });
        let state = json!({
            "harness":"probe", "tool":"Bash", "command":"npm run test", "ended":"done", "truncated":false,
            "output":item["output"], "sniffer_candidates":[]
        });
        let started = self.now();
        if config.backend.is_model() {
            let backend = config.backend;
            let said = self.ask_model(config, None, READ_SYSTEM, state.to_string()).await;
            let facts = match said.as_ref().and_then(|said| read_answer(&said.text, item["output"].as_str().unwrap_or(""))) { Some(Reading::Facts(answer)) => answer.facts, _ => Vec::new() };
            if said.is_some() && facts.is_empty() { self.error("the model answered, but not with the facts the example holds"); }
            let error = facts.is_empty().then(|| self.status().last_error.unwrap_or_else(|| "no answer".to_string()));
            return self.probe_answer(error.is_none(), backend.as_str(), said.as_ref().map_or("", |said| &said.model), self.now() - started, 0, facts, error);
        }
        let Some(call) = backend_plan(&config) else {
            return self.probe_answer(false, config.backend.as_str(), "", 0, 0, Vec::new(), unusable_reason(&config));
        };
        let reply = self.send(&call, state, questions_for(&item)).await;
        let latency_ms = self.now() - started;
        let Some(reply) = reply else {
            let error = self.status().last_error.unwrap_or_else(|| "no answer".to_string());
            return self.probe_answer(false, call.backend.as_str(), "", latency_ms, 0, Vec::new(), Some(error));
        };
        self.spent(reply.usage.input_tokens);
        let ids = reply.answer_ids();
        self.probe_answer(true, call.backend.as_str(), if reply.model.is_empty() { &call.model } else { &reply.model }, latency_ms, reply.usage.input_tokens, ids, None)
    }

    fn probe_answer(&self, ok: bool, backend: &str, model: &str, latency_ms: i64, input_tokens: u64, answers_seen: Vec<String>, error: Option<String>) -> NormalizerProbe {
        NormalizerProbe { ok, backend: backend.to_string(), model: model.to_string(), latency_ms, input_tokens, answers_seen, error, status: self.status() }
    }

    pub fn status(&self) -> NormalizerStatus {
        let config = self.config();
        let backend = match config {
            Some(config) if config.enabled => if unusable_reason(&config).is_none() { config.backend.to_string() } else { "unusable".to_string() },
            _ => "disabled".to_string(),
        };
        let counters = self.counters.lock().ok();
        NormalizerStatus {
            backend,
            last_error: counters.as_ref().and_then(|counters| counters.last_error.clone()),
            cache_hits: self.cache.hits(),
            cache_misses: self.cache.misses(),
            decisions: counters.as_ref().map_or(0, |counters| counters.decisions),
            spent_input_tokens: counters.as_ref().map_or(0, |counters| counters.spent_input_tokens),
        }
    }

    /// The budget is consumed before a cache lookup, as in the reference: 20 requests
    /// allowed per chat-minute and 200 per run even when one is later answered from cache.
    fn may_spend(&self, where_: &DecisionContext) -> bool {
        let now = self.now();
        let Ok(mut counters) = self.counters.lock() else { return false };
        if counters.budgets.len() > MAX_BUDGET_CHATS {
            counters.budgets.clear();
        }
        let budget = counters.budgets.entry(where_.chat_id.clone()).or_insert(Budget { window_start: now, window_count: 0, run: None, run_count: 0 });
        if now - budget.window_start >= 60_000 {
            budget.window_start = now;
            budget.window_count = 0;
        }
        if budget.run != where_.run_started_at {
            budget.run = where_.run_started_at;
            budget.run_count = 0;
        }
        if budget.window_count >= CALLS_PER_MINUTE || budget.run_count >= CALLS_PER_RUN {
            return false;
        }
        budget.window_count += 1;
        budget.run_count += 1;
        true
    }
}

/// Whether the built-in parsers already say something about this call: then a chat model has nothing to add.
fn has_facts(item: &Value) -> bool {
    let text = |key: &str| item.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let mut row = awui_view::turns::ToolItem::new(&text("id"), &text("name"), &text("category"));
    row.args = text("args");
    row.status = text("status");
    row.output = text("output");
    row.truncated = item.get("truncated").and_then(Value::as_bool).unwrap_or(false);
    !awui_view::output_facts::tool_facts(&row).facts.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use crate::normalizer::config::{DEFAULT_JEV_BASE_URL, DEFAULT_JEV_MODEL};
    use crate::normalizer::redact::utf16_prefix;

    const TEST_OUTPUT: &str = "Running 2 tests using 1 worker\n  1) [chromium] › e2e/checkout.spec.ts:42:5 › checkout › pays with a saved card\n     Error: expect(received).toBe(expected)";
    const HOME: &str = "/home/dev";

    #[derive(Default)]
    struct Stub {
        calls: AtomicUsize,
        bodies: Mutex<Vec<String>>,
        answer: Mutex<Option<Result<TransportResponse, TransportError>>>,
    }

    impl NormalizerTransport for Stub {
        fn post<'a>(&'a self, request: TransportRequest) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<TransportResponse, TransportError>> + Send + 'a>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.bodies.lock().unwrap().push(request.body);
            Box::pin(async move { self.answer.lock().unwrap().clone().unwrap_or_else(|| Ok(TransportResponse { status: 200, body: body(BTreeMap::new()).to_string() })) })
        }
    }

    fn config() -> NormalizerConfig {
        NormalizerConfig {
            enabled: true,
            backend: NormalizerBackend::CommandCodeJev,
            endpoint: "".to_string(),
            jev_base_url: DEFAULT_JEV_BASE_URL.to_string(),
            jev_model: DEFAULT_JEV_MODEL.to_string(),
            requests_per_hour: 2,
            min_choice: 0.7,
            min_noul: 0.7,
            keys: super::super::config::NormalizerKeys { command_code: Some("cmd-test-key".to_string()), ..Default::default() },
            ..Default::default()
        }
    }

    fn item() -> Value {
        json!({
            "kind":"tool", "id":"t:1", "name":"Bash", "args":"", "status":"error", "output":TEST_OUTPUT,
            "truncated":false, "category":"command", "toolKind":"command", "summary":"npx playwright test e2e/checkout.spec.ts", "paths":[]
        })
    }

    fn where_() -> DecisionContext {
        DecisionContext { chat_id: "chat-1".to_string(), harness: "claude".to_string(), workspace: "/home/dev/proj".to_string(), run_started_at: Some(1) }
    }

    fn body(answers: BTreeMap<String, Value>) -> Value {
        let mut answers = answers;
        answers.entry("show_test_card".to_string()).or_insert(json!({"type":"noul","noul":0.9}));
        answers.entry("kind".to_string()).or_insert(json!({"type":"choice","choice":"test","confidence":0.91,"probabilities":{"test":0.94,"command":0.04,"other":0.02}}));
        json!({"model":"typesafe/jev-1.14.0","answers":answers,"usage":{"input_tokens":900,"output_tokens":10}})
    }

    fn answer(json: Value) -> Result<TransportResponse, TransportError> {
        Ok(TransportResponse { status: 200, body: json.to_string() })
    }

    fn service(config: &NormalizerConfig, transport: Arc<Stub>) -> NormalizerService {
        let config = config.clone();
        NormalizerService::new(Arc::new(move || Some(config.clone())), Arc::new(|| HOME.to_string()), transport, None, Arc::new(|| 1_000))
    }


    #[test]
    fn resolves_every_backend_with_its_own_defaults_and_a_timeout_override() {
        assert_eq!(backend_plan(&config()).map(|call| (call.url, call.model, call.timeout_ms, call.remote)), Some(("https://api.commandcode.ai/provider/v1/systemone".to_string(), "typesafe/jev-1.14.0".to_string(), 2500, true)));
        let mut plain = config();
        plain.backend = NormalizerBackend::Jev;
        plain.keys.jev = Some("jev-key".to_string());
        assert_eq!(backend_plan(&plain).map(|call| (call.url, call.model, call.timeout_ms)), Some((DEFAULT_JEV_BASE_URL.to_string(), "jev-latest".to_string(), 2500)));
        let mut workers = config();
        workers.backend = NormalizerBackend::WorkersAiClefFlash;
        workers.cloudflare_account_id = "abc 123".to_string();
        workers.keys.cloudflare = Some("cf-token".to_string());
        assert_eq!(backend_plan(&workers).map(|call| (call.url, call.model, call.timeout_ms)), Some(("https://api.cloudflare.com/client/v4/accounts/abc%20123/ai/run/@cf/cloudflare/clef-flash".to_string(), "clef-flash".to_string(), 1000)));
        let mut local = config();
        local.backend = NormalizerBackend::LocalClefFlash;
        local.endpoint = "http://127.0.0.1:8000/v1/systemone".to_string();
        let call = backend_plan(&local).unwrap();
        assert_eq!((call.url, call.model, call.timeout_ms, call.remote, call.key), ("http://127.0.0.1:8000/v1/systemone".to_string(), "clef-flash".to_string(), 400, false, None));
        local.timeout_ms = Some(900);
        assert_eq!(backend_plan(&local).map(|call| call.timeout_ms), Some(900));
        local.endpoint.clear();
        assert!(backend_plan(&local).is_none());
        assert!(unusable_reason(&local).unwrap().contains("no address"));
        let no_key = NormalizerConfig { keys: Default::default(), ..config() };
        assert!(backend_plan(&no_key).is_none());
        assert!(unusable_reason(&no_key).unwrap().contains("CMD_API_KEY"));
        assert_eq!(unusable_reason(&plain), None);
        assert!(unusable_reason(&NormalizerConfig { keys: Default::default(), ..plain }).unwrap().contains("TYPESAFE_API_KEY"));
        // Any model of either service, by its own name.
        workers.decision_model = "@cf/other/judge".to_string();
        assert!(backend_plan(&workers).unwrap().url.ends_with("/ai/run/@cf/other/judge"));
        workers.cloudflare_account_id.clear();
        assert!(backend_plan(&workers).is_none());
    }

    #[tokio::test]
    async fn disabled_or_unusable_configs_never_call_the_transport() {
        let stub = Arc::new(Stub::default());
        for mut config in [config(), config(), config()] {
            config.enabled = false;
            assert!(service(&config, stub.clone()).decide(&item(), &where_()).await.is_none());
            config.enabled = true;
            config.backend = NormalizerBackend::LocalClefFlash;
            config.endpoint.clear();
            assert!(service(&config, stub.clone()).decide(&item(), &where_()).await.is_none());
            assert_eq!(service(&config, stub.clone()).status().backend, "unusable");
            assert_eq!(service(&NormalizerConfig { enabled: false, ..config.clone() }, stub.clone()).status().backend, "disabled");
        }
        assert_eq!(stub.calls.load(Ordering::SeqCst), 0);
        assert!(NormalizerService::new(Arc::new(|| None), Arc::new(|| HOME.to_string()), stub.clone(), None, Arc::new(|| 1)).decide(&item(), &where_()).await.is_none());
        assert_eq!(stub.calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn eligibility_only_includes_settled_fallback_calls_with_output() {
        assert!(eligible_for_decision(&item()));
        let mut other = item();
        other["category"] = json!("other");
        other["toolKind"] = json!("other");
        assert!(eligible_for_decision(&other));
        other.as_object_mut().unwrap().remove("toolKind");
        assert!(eligible_for_decision(&other));
        for kind in ["test", "plan", "todo", "job", "render", "ask", "read", "edit", "write", "search", "web", "agent", "mcp:awui"] {
            other["toolKind"] = json!(kind);
            assert!(!eligible_for_decision(&other));
        }
        other.as_object_mut().unwrap().remove("toolKind");
        other["category"] = json!("edit");
        assert!(!eligible_for_decision(&other));
        other["category"] = json!("command");
        other["status"] = json!("running");
        assert!(!eligible_for_decision(&other));
        other["status"] = json!("done");
        other["output"] = json!("  \n ");
        assert!(!eligible_for_decision(&other));
    }

    #[tokio::test]
    async fn the_gate_requires_both_probabilities_and_records_confidence_not_as_the_gate() {
        let stub = Arc::new(Stub::default());
        let patch = service(&config(), stub).decide(&item(), &where_()).await.unwrap();
        assert_eq!(patch.tool_kind, "test");
        assert_eq!(patch.decided.by, NormalizerBackend::CommandCodeJev);
        assert_eq!(patch.decided.probability, Some(0.94));
        assert_eq!(patch.decided.field.as_deref(), Some("kind"));
        assert_eq!(patch.decided.at, 1_000);
        for answers in [
            BTreeMap::from([("show_test_card".to_string(), json!({"type":"noul","noul":0.55}))]),
            BTreeMap::from([("show_test_card".to_string(), json!({"type":"noul","noul":0.28}))]),
            BTreeMap::from([("kind".to_string(), json!({"type":"choice","choice":"test","probabilities":{"test":0.5,"command":0.4,"other":0.1}}))]),
            BTreeMap::from([("kind".to_string(), json!({"type":"choice","choice":"plan","probabilities":{"plan":0.99}}))]),
        ] {
            let stub = Arc::new(Stub::default());
            *stub.answer.lock().unwrap() = Some(answer(body(answers)));
            assert!(service(&config(), stub).decide(&item(), &where_()).await.is_none());
        }
        let stub = Arc::new(Stub::default());
        *stub.answer.lock().unwrap() = Some(answer(body(BTreeMap::from([("kind".to_string(), json!({"type":"choice","choice":"test","confidence":0.04,"probabilities":{"test":0.52,"command":0.44,"other":0.04}}))]))));
        let patch = service(&NormalizerConfig { min_choice: 0.5, ..config() }, stub).decide(&item(), &where_()).await.unwrap();
        assert_eq!(patch.decided.probability, Some(0.52));
        assert_eq!(patch.decided.confidence, Some(0.04));
    }

    fn named() -> Value {
        let mut item = item();
        item["candidates"] = json!([
            {"key":"failing_test","value":"checkout › pays with a saved card","source":"sniffer","evidence":"1) checkout › pays with a saved card\nlonger evidence"},
            {"key":"failing_test","value":"checkout › retries a declined card","source":"sniffer","evidence":"2) checkout › retries a declined card"}
        ]);
        item
    }

    #[test]
    fn the_failing_test_is_a_closed_choice_only_when_two_names_exist() {
        let questions = questions_for(&named());
        assert_eq!(questions.keys().collect::<Vec<_>>(), vec!["failing_test", "kind", "show_test_card"]);
        let Some(SystemOneQuestion::Choice { criteria, .. }) = questions.get("failing_test") else { panic!() };
        assert!(criteria["checkout › pays with a saved card"].contains("1)"));
        assert!(criteria.contains_key("checkout › retries a declined card"));
        let mut one = named();
        one["candidates"] = json!([one["candidates"][0].clone()]);
        assert!(!questions_for(&one).contains_key("failing_test"));
        assert!(!questions_for(&item()).contains_key("failing_test"));
    }

    #[tokio::test]
    async fn a_failing_test_pick_also_has_to_clear_the_choice_gate() {
        let mut failing = json!({"type":"choice","choice":"checkout › pays with a saved card","probabilities":{"checkout › pays with a saved card":0.81,"checkout › retries a declined card":0.19}});
        let stub = Arc::new(Stub::default());
        *stub.answer.lock().unwrap() = Some(answer(body(BTreeMap::from([("failing_test".to_string(), failing.clone())]))));
        let patch = service(&config(), stub).decide(&named(), &where_()).await.unwrap();
        assert_eq!(patch.decided.picks.as_ref().and_then(|picks| picks.get("failing_test")).map(String::as_str), Some("checkout › pays with a saved card"));
        failing["probabilities"]["checkout › pays with a saved card"] = json!(0.52);
        let stub = Arc::new(Stub::default());
        *stub.answer.lock().unwrap() = Some(answer(body(BTreeMap::from([("failing_test".to_string(), failing)]))));
        let patch = service(&config(), stub).decide(&named(), &where_()).await.unwrap();
        assert!(patch.decided.picks.is_none());
    }

    #[tokio::test]
    async fn identical_calls_hit_cache_and_changed_thresholds_or_output_ask_again() {
        let stub = Arc::new(Stub::default());
        let thresholds = Arc::new(Mutex::new((0.7, 0.7)));
        let thresholds_for_config = thresholds.clone();
        let resolver = move || {
            let (min_choice, min_noul) = *thresholds_for_config.lock().unwrap();
            Some(NormalizerConfig { min_choice, min_noul, cache: true, ..crate::normalizer::service::tests::config() })
        };
        let service = NormalizerService::new(Arc::new(resolver), Arc::new(|| HOME.to_string()), stub.clone(), None, Arc::new(|| 1_000));
        let first = service.decide(&item(), &where_()).await;
        let second = service.decide(&item(), &where_()).await;
        assert_eq!(first, second);
        assert_eq!(stub.calls.load(Ordering::SeqCst), 1);
        assert_eq!(service.status().cache_hits, 1);
        assert_eq!(service.status().cache_misses, 1);
        *thresholds.lock().unwrap() = (0.8, 0.8);
        service.decide(&item(), &where_()).await;
        assert_eq!(stub.calls.load(Ordering::SeqCst), 2);
        let different = json!({"kind":"tool","name":"Bash","status":"error","category":"command","toolKind":"command","output":format!("{TEST_OUTPUT}\n  2) another failure"),"summary":""});
        service.decide(&different, &where_()).await;
        assert_eq!(stub.calls.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn timeout_and_http_refusal_keep_the_row_and_name_only_the_class() {
        let stub = Arc::new(Stub::default());
        *stub.answer.lock().unwrap() = Some(Err(TransportError::Timeout));
        let config = NormalizerConfig { timeout_ms: Some(100), ..config() };
        let svc = service(&config, stub.clone());
        assert!(svc.decide(&item(), &where_()).await.is_none());
        assert_eq!(svc.status().last_error.as_deref(), Some("no answer within 100 ms"));
        *stub.answer.lock().unwrap() = Some(Ok(TransportResponse { status: 403, body: json!({"errors":[{"code":1010,"message":"browser_signature_banned"}]}).to_string() }));
        let svc = service(&crate::normalizer::service::tests::config(), stub);
        assert!(svc.decide(&item(), &where_()).await.is_none());
        assert!(svc.status().last_error.as_deref().is_some_and(|error| error.contains("User-Agent")));
        assert_eq!(svc.status().decisions, 0);
    }

    #[tokio::test]
    async fn budget_allows_twenty_requests_per_chat_minute() {
        let stub = Arc::new(Stub::default());
        let svc = service(&config(), stub.clone());
        for n in 0..20 {
            let mut item = item();
            item["output"] = json!(format!("run {n}: 2 failed"));
            assert!(svc.decide(&item, &where_()).await.is_some());
        }
        let mut item = item();
        item["output"] = json!("run 20: 2 failed");
        assert!(svc.decide(&item, &where_()).await.is_none());
        assert_eq!(stub.calls.load(Ordering::SeqCst), 20);
    }

    #[tokio::test]
    async fn probe_sends_only_the_canned_example_and_reports_usage() {
        let stub = Arc::new(Stub::default());
        let probe = service(&config(), stub.clone()).probe().await;
        assert!(probe.ok);
        assert_eq!(probe.backend, "command-code-jev");
        assert_eq!(probe.model, "typesafe/jev-1.14.0");
        assert_eq!(probe.input_tokens, 900);
        assert_eq!(probe.answers_seen, vec!["show_test_card", "kind"]);
        assert_eq!(probe.status.spent_input_tokens, 900);
        let body = stub.bodies.lock().unwrap().join("\n");
        assert!(body.contains("npm run test"));
        assert!(!body.contains("playwright"));
        let off = service(&NormalizerConfig { enabled: false, ..config() }, stub.clone()).probe().await;
        assert_eq!(off.backend, "disabled");
        let unusable = service(&NormalizerConfig { backend: NormalizerBackend::LocalClefFlash, endpoint: "".to_string(), ..config() }, stub.clone()).probe().await;
        assert!(!unusable.ok);
        assert!(unusable.error.as_deref().is_some_and(|error| error.contains("no address")));
        assert_eq!(unusable.status.backend, "unusable");
        assert_eq!(stub.calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_large_reply_is_refused_before_json_parsing() {
        let stub = Arc::new(Stub::default());
        *stub.answer.lock().unwrap() = Some(Ok(TransportResponse { status: 200, body: "x".repeat(MAX_REPLY_CHARS + 1) }));
        let svc = service(&config(), stub);
        assert!(svc.decide(&item(), &where_()).await.is_none());
        assert_eq!(svc.status().last_error.as_deref(), Some("the reply was too large"));
        assert_eq!(utf16_prefix("😀", 1), "�");
    }

    /// A chat model that always says the same, and remembers what it was asked.
    #[derive(Default)]
    struct Said(Mutex<Vec<(Option<String>, String)>>, String);

    impl ModelAsker for Said {
        fn ask<'a>(&'a self, question: ModelQuestion) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<ModelAnswer, String>> + Send + 'a>> {
            self.0.lock().unwrap().push((question.chat_id, format!("{}\n{}", question.system, question.prompt)));
            Box::pin(async { Ok(ModelAnswer { text: self.1.clone(), model: "m".into() }) })
        }
    }

    fn odd() -> Value {
        json!({ "kind":"tool", "id":"t:2", "name":"Bash", "args":"", "status":"error", "truncated":false, "category":"command", "toolKind":"command", "paths":[],
            "summary":"API_TOKEN=hunter2hunter2 ./verify.sh", "output":"suite smoke\n3 scenarios ok, 1 broken\nbroken: checkout pays with a card" })
    }

    #[tokio::test]
    async fn a_chat_model_writes_the_facts_within_an_hourly_limit_and_never_sees_a_secret() {
        let said = Arc::new(Said(Mutex::default(), r#"{"kind":"test","facts":["3 scenarios ok","1 broken"],"failing":"checkout pays with a card","failed":true}"#.into()));
        let config = NormalizerConfig { backend: NormalizerBackend::Chat, ..config() };
        let svc = service(&config, Arc::new(Stub::default()));
        assert!(svc.decide(&odd(), &where_()).await.is_none(), "nobody to ask yet");
        svc.set_asker(said.clone());
        let patch = svc.decide(&odd(), &where_()).await.unwrap();
        assert_eq!(patch.tool_kind, "test");
        assert_eq!(serde_json::to_value(&patch.decided).unwrap(), json!({ "by":"chat", "facts":["3 scenarios ok","1 broken"], "error":"checkout pays with a card", "failed":true, "at":1_000 }));
        let mut plain = odd();
        plain["output"] = json!("a.ts\nb.ts");
        assert!(svc.decide(&plain, &where_()).await.is_none(), "nothing counted, nothing asked");
        plain["output"] = json!("Test Files  1 passed (1)\n     Tests  3 passed (3)");
        assert!(svc.decide(&plain, &where_()).await.is_none(), "a built-in parser already reads this");
        {
            let asked = said.0.lock().unwrap();
            assert_eq!(asked.len(), 1);
            assert_eq!(asked[0].0.as_deref(), Some("chat-1"));
            assert!(!asked[0].1.contains("hunter2"));
        }
        assert!(svc.decide(&odd(), &where_()).await.is_some());
        assert!(svc.decide(&odd(), &where_()).await.is_none());
        assert_eq!(svc.status().last_error.as_deref(), Some("the limit of 2 requests an hour is reached"));
    }

    #[tokio::test]
    async fn a_jobs_progress_lines_are_asked_about_once_per_command() {
        let said = Arc::new(Said(Mutex::default(), r#"{"unit":"files","rules":["Linked {done} of {total} files"]}"#.into()));
        let mut config = NormalizerConfig { backend: NormalizerBackend::Chat, ..config() };
        let output = "Linked 1 of 9 files\nLinked 2 of 9 files";
        let off = service(&config, Arc::new(Stub::default()));
        off.set_asker(said.clone());
        assert!(!off.learns_progress());
        assert!(off.progress_rules("./link.sh --port 4801", output, "chat-1", "/w").await.is_none());
        config.live_progress = true;
        let svc = service(&config, Arc::new(Stub::default()));
        svc.set_asker(said.clone());
        assert!(svc.learns_progress());
        for port in [4801, 80] {
            let rules = svc.progress_rules(&format!("./link.sh --port {port}"), output, "chat-1", "/w").await.unwrap();
            let read = crate::normalizer::reader::progress_by_rules(&rules, "Linked 7 of 9 files").unwrap();
            assert_eq!((read.done, read.total, read.unit.as_deref()), (7.0, 9.0, Some("files")));
        }
        assert_eq!(said.0.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn the_test_of_a_chat_model_checks_its_answer_against_the_example() {
        for (text, ok) in [(r#"{"kind":"test","facts":["3 passed"]}"#, true), (r#"{"kind":"test","facts":["7 passed"]}"#, false)] {
            let svc = service(&NormalizerConfig { backend: NormalizerBackend::Chat, ..config() }, Arc::new(Stub::default()));
            svc.set_asker(Arc::new(Said(Mutex::default(), text.into())));
            let probe = svc.probe().await;
            assert_eq!((probe.ok, probe.model.as_str(), probe.answers_seen.len()), (ok, "m", usize::from(ok)));
            assert_eq!(probe.error.is_none(), ok);
        }
    }
}
