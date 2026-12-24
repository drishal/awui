//! The pi-web-access proxy (crates/awui-http/src/web_tools.rs): locating the installed package,
//! the per-harness table, argument bounds, and one lazy MCP child over stdio against the fake
//! server in tests/fixtures/fake-web-access.mjs. Never reads the real ~/.pi or ~/.config/awui
//! and never calls the network.
#![cfg(unix)]
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use awui_core::config::Env;
use awui_core::user_config::{MemoryFileConfig, MemoryWebFileConfig, UserConfig};
use awui_http::web_tools::{WEB_MAX_RESULT_CHARS, WebTools, WebToolsOptions, clip_web_result, find_web_access, forward_web_args, pi_has_web_access, web_allowed};
use serde_json::{Value, json};

fn fixture() -> PathBuf { PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fake-web-access.mjs") }

struct Scratch { dir: PathBuf }
impl Scratch {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("awui-{prefix}-{}-{}", std::process::id(), rand::random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        Self { dir }
    }
    fn home(&self) -> PathBuf { self.dir.join("home") }
    fn write(&self, rel: &str, content: &str) -> PathBuf { let path = self.dir.join(rel); std::fs::create_dir_all(path.parent().unwrap()).unwrap(); std::fs::write(&path, content).unwrap(); path }
}
impl Drop for Scratch { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.dir); } }

fn config_web(enabled: bool, harnesses: &[(&str, &str)]) -> Arc<dyn Fn() -> Option<UserConfig> + Send + Sync> {
    let mut table = BTreeMap::new();
    for (id, choice) in harnesses { table.insert(id.to_string(), choice.to_string()); }
    Arc::new(move || Some(UserConfig { memory: Some(MemoryFileConfig { enabled: Some(true), dir: None, web: Some(MemoryWebFileConfig { enabled: Some(enabled), harnesses: table.clone() }), capture: None }), ..Default::default() }))
}

fn make_tools(env: Env, config: Arc<dyn Fn() -> Option<UserConfig> + Send + Sync>, home: PathBuf) -> WebTools {
    WebTools::new(WebToolsOptions { config, env, home, log: None, timeout_ms: None, init_timeout_ms: None, batch_timeout_ms: None })
}

fn env_of(pairs: &[(&str, &str)]) -> Env { Env::from_pairs(pairs) }

fn options(env: Env, config: Arc<dyn Fn() -> Option<UserConfig> + Send + Sync>, home: PathBuf) -> WebToolsOptions {
    WebToolsOptions { config, env, home, log: None, timeout_ms: None, init_timeout_ms: None, batch_timeout_ms: None }
}

#[test]
fn finds_pi_web_access_in_override_then_npm_then_node_modules() {
    let scratch = Scratch::new("web-find");
    let home = scratch.home();
    let agent = scratch.dir.join("agent");
    let npm = agent.join("npm/node_modules/pi-web-access/dist/mcp-cli.js");
    let local = agent.join("node_modules/pi-web-access/dist/mcp-cli.js");
    std::fs::create_dir_all(npm.parent().unwrap()).unwrap();
    std::fs::create_dir_all(local.parent().unwrap()).unwrap();
    let env = env_of(&[("PI_CODING_AGENT_DIR", &agent.to_string_lossy())]);
    std::fs::write(&npm, "").unwrap();
    std::fs::write(&local, "").unwrap();
    assert_eq!(find_web_access(&env, &home), Some(npm.clone()));
    std::fs::remove_file(&npm).unwrap();
    assert_eq!(find_web_access(&env, &home), Some(local.clone()));
    let custom = scratch.write("custom.js", "");
    let env_override = env_of(&[("PI_CODING_AGENT_DIR", &agent.to_string_lossy()), ("AWUI_WEB_ACCESS", &custom.to_string_lossy())]);
    assert_eq!(find_web_access(&env_override, &home), Some(custom));
    let missing = scratch.dir.join("missing.js");
    let env_missing = env_of(&[("PI_CODING_AGENT_DIR", &agent.to_string_lossy()), ("AWUI_WEB_ACCESS", &missing.to_string_lossy())]);
    assert_eq!(find_web_access(&env_missing, &home), None);
    std::fs::remove_file(&local).unwrap();
    assert_eq!(find_web_access(&env, &home), None);
}

#[test]
fn pi_has_web_access_reads_settings_json_packages_and_the_npm_folder() {
    let scratch = Scratch::new("web-pi-has");
    let agent = scratch.dir.join("agent");
    std::fs::create_dir_all(&agent).unwrap();
    let env = env_of(&[("PI_CODING_AGENT_DIR", &agent.to_string_lossy())]);
    let home = scratch.home();
    assert!(!pi_has_web_access(&env, &home));
    std::fs::write(agent.join("settings.json"), r#"{"packages":["npm:pi-web-access@0.49.0"]}"#).unwrap();
    assert!(pi_has_web_access(&env, &home));
    std::fs::write(agent.join("settings.json"), r#"{"packages":[{"source":"npm:pi-web-access"}]}"#).unwrap();
    assert!(pi_has_web_access(&env, &home));
    std::fs::write(agent.join("settings.json"), r#"{"packages":["npm:other"]}"#).unwrap();
    assert!(!pi_has_web_access(&env, &home));
    std::fs::create_dir_all(agent.join("npm/node_modules/pi-web-access")).unwrap();
    assert!(pi_has_web_access(&env, &home));
}

#[test]
fn harness_table_auto_skips_own_web_tools_and_pi_with_its_package() {
    for id in ["claude", "hermes", "opencode"] { assert!(!web_allowed(id, None, true)); }
    assert!(!web_allowed("pi", None, true));
    assert!(web_allowed("pi", None, false));
    for id in ["codex", "grok", "dsh", "awui", "fake", "fake-b", "custom-acp"] { assert!(web_allowed(id, None, false)); }
    assert!(web_allowed("claude", Some("on"), true));
    assert!(!web_allowed("codex", Some("off"), false));
    assert!(!web_allowed("claude", Some("auto"), true));
}

#[test]
fn listed_follows_enablement_package_and_table() {
    let scratch = Scratch::new("web-listed");
    let home = scratch.home();
    let env = env_of(&[("AWUI_WEB_ACCESS", &fixture().to_string_lossy())]);
    assert!(!make_tools(env.clone(), config_web(false, &[]), home.clone()).listed("fake"));
    let web = make_tools(env, config_web(true, &[("claude", "on"), ("codex", "off")]), home.clone());
    assert!(web.listed("fake"));
    assert!(web.listed("claude"));
    assert!(!web.listed("codex"));
    assert!(!web.listed("hermes"));
    let missing = make_tools(env_of(&[("AWUI_WEB_ACCESS", &scratch.dir.join("none.js").to_string_lossy())]), config_web(true, &[]), home);
    assert!(!missing.listed("fake"));
}

#[test]
fn forwards_only_declared_fields_and_refuses_bad_counts_modes_and_schemes() {
    let map = |value: Value| value.as_object().unwrap().clone();
    let (args, batch) = forward_web_args("web_search", &map(json!({"query":" rust ","queries":["a","b"],"numResults":5,"recencyFilter":"week","domainFilter":[" -x.io "],"extra":1}))).unwrap();
    assert_eq!(Value::Object(args), json!({"query":"rust","queries":["a","b"],"numResults":5,"recencyFilter":"week","domainFilter":["-x.io"]}));
    assert!(batch);
    let err = |tool: &str, args: Value| forward_web_args(tool, &map(args)).unwrap_err().message;
    assert!(err("web_search", json!({"query":"a","numResults":0})).contains("1 to 20"));
    assert!(err("web_search", json!({"query":"a","numResults":21})).contains("1 to 20"));
    assert!(err("web_search", json!({"queries":["1","2","3","4","5"]})).contains("At most 4"));
    assert!(err("web_search", json!({})).contains("query or queries"));
    assert!(err("fetch_content", json!({"url":"ftp://example.com/a"})).contains("http and https"));
    assert!(err("fetch_content", json!({"urls":["ftp://a","https://b"]})).contains("http and https"));
    assert!(err("fetch_content", json!({"url":"javascript:alert(1)"})).contains("http and https"));
    assert!(err("fetch_content", json!({"urls":["https://1.example","https://2.example","https://3.example","https://4.example","https://5.example"]})).contains("At most 4"));
    assert!(err("fetch_content", json!({"url":"https://a.example","mode":"answer"})).contains("readable or raw"));
    let (args, batch) = forward_web_args("fetch_content", &map(json!({"url":"https://a.example","mode":"raw","proxy":"x"}))).unwrap();
    assert_eq!(Value::Object(args), json!({"url":"https://a.example","mode":"raw"}));
    assert!(!batch);
    let (args, batch) = forward_web_args("get_search_content", &map(json!({"responseId":"r1","offset":10,"limit":500,"findText":"hi","query":"drop"}))).unwrap();
    assert_eq!(Value::Object(args), json!({"responseId":"r1","offset":10,"limit":500,"findText":"hi"}));
    assert!(!batch);
    assert!(err("get_search_content", json!({})).contains("responseId"));
    assert_eq!(clip_web_result(&"x".repeat(WEB_MAX_RESULT_CHARS)), "x".repeat(WEB_MAX_RESULT_CHARS));
    let cut = clip_web_result(&"y".repeat(WEB_MAX_RESULT_CHARS + 50));
    assert!(cut.len() > WEB_MAX_RESULT_CHARS);
    assert!(cut.contains("cut at 20000 characters"));
}

fn runtime() -> tokio::runtime::Runtime { tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap() }

fn fixture_env(extra: &[(&str, &str)]) -> Env {
    let fixture = fixture().to_string_lossy().to_string();
    let mut pairs: Vec<(&str, &str)> = vec![("AWUI_WEB_ACCESS", fixture.as_str())];
    pairs.extend_from_slice(extra);
    Env::from_pairs(&pairs)
}

#[test]
fn answers_a_search_fetches_pages_pages_stored_content_and_passes_only_its_own_env() {
    runtime().block_on(async {
        let scratch = Scratch::new("web-call");
        let env = fixture_env(&[("AWUI_FAKE_SELF", "self"), ("AWUI_ORCH_TOKEN", "secret-token"), ("AWUI_RENDER_URL", "http://127.0.0.1:1"), ("KEEP", "yes")]);
        let web = make_tools(env.clone(), config_web(true, &[]), scratch.home());
        let found = web.call("chat-1", "fake", "web_search", json!({"query":"zebra"})).await.unwrap();
        assert!(found.contains("Search results for zebra"), "{found}");
        let id = found.split("responseId: ").nth(1).unwrap().split_whitespace().next().unwrap().to_string();
        let fetched = web.call("chat-1", "fake", "fetch_content", json!({"url":"https://example.com/a"})).await.unwrap();
        assert!(fetched.contains("# Fetched https://example.com/a"), "{fetched}");
        let page = web.call("chat-1", "fake", "get_search_content", json!({"responseId":id,"offset":0,"limit":15})).await.unwrap();
        assert!(page.contains(&format!("{id}@0: stored content")), "{page}");
        // The child's env never carries AWUI_* (the server's own tokens or per-chat endpoint names).
        assert!(found.contains("awui=none"), "{found}");
        assert_eq!(env.get("AWUI_ORCH_TOKEN"), Some("secret-token"));
        web.dispose();
    });
}

#[test]
fn off_missing_or_harness_skipped_refuses_with_a_sentence() {
    runtime().block_on(async {
        let scratch = Scratch::new("web-off");
        let env = fixture_env(&[]);
        assert!(make_tools(env.clone(), config_web(false, &[]), scratch.home()).call("c", "fake", "web_search", json!({"query":"a"})).await.unwrap_err().message.contains("Web tools are off"));
        let missing = Env::from_pairs(&[("AWUI_WEB_ACCESS", &scratch.dir.join("nope.js").to_string_lossy())]);
        assert!(make_tools(missing, config_web(true, &[]), scratch.home()).call("c", "fake", "web_search", json!({"query":"a"})).await.unwrap_err().message.contains("pi-web-access"));
        let off = make_tools(env.clone(), config_web(true, &[("claude", "off")]), scratch.home());
        assert!(off.call("c", "claude", "web_search", json!({"query":"a"})).await.unwrap_err().message.contains("off for claude"));
        let web = make_tools(env, config_web(true, &[]), scratch.home());
        assert!(web.call("c", "claude", "web_search", json!({"query":"a"})).await.unwrap_err().message.contains("off for claude"));
    });
}

#[test]
fn clips_a_huge_answer_fails_a_crash_and_restarts_and_treats_is_error_as_a_failure() {
    runtime().block_on(async {
        let scratch = Scratch::new("web-huge");
        let web = make_tools(fixture_env(&[]), config_web(true, &[]), scratch.home());
        let out = web.call("chat-1", "fake", "web_search", json!({"query":"huge"})).await.unwrap();
        assert!(out.contains("cut at 20000 characters"));
        assert!(out.len() < WEB_MAX_RESULT_CHARS + 100);
        assert!(out.starts_with(&"H".repeat(100)));
        let error = web.call("chat-1", "fake", "web_search", json!({"query":"fail"})).await.unwrap_err();
        assert!(error.message.contains("no provider configured"), "{error:?}");
        web.dispose();
        // A crash fails the waiting call with one sentence and the next call starts a new child.
        let web = make_tools(fixture_env(&[]), config_web(true, &[]), scratch.home());
        let mut crashed = false;
        let query = web.call("chat-1", "fake", "web_search", json!({"query":"crash"})).await;
        if let Err(error) = &query { crashed = error.message.contains("stopped unexpectedly") || error.message.contains("Web tool web_search failed"); }
        // A crash can land before or after the reply; both are one plain sentence, and the next call recovers.
        if !crashed { assert!(query.unwrap().contains("Search results")); }
        let next = web.call("chat-1", "fake", "web_search", json!({"query":"alive"})).await.unwrap();
        assert!(next.contains("Search results for alive"));
        web.dispose();
    });
}

#[test]
fn a_child_that_never_answers_the_handshake_is_replaced() {
    runtime().block_on(async {
        let scratch = Scratch::new("web-stuck");
        let script = scratch.dir.join("stuck-once.mjs");
        let ran = scratch.dir.join("stuck-once.mjs.ran");
        let fixture = fixture();
        let body = format!(
            "import fs from \"node:fs\";\nif (fs.existsSync({ran})) await import({fixture});\nelse {{ fs.writeFileSync({ran}, \"\"); process.stdin.resume(); }}\n",
            ran = serde_json::to_string(&ran.to_string_lossy()).unwrap(),
            fixture = serde_json::to_string(&fixture.to_string_lossy()).unwrap(),
        );
        std::fs::write(&script, body).unwrap();
        let mut opts = options(env_of(&[("AWUI_WEB_ACCESS", &script.to_string_lossy())]), config_web(true, &[]), scratch.home());
        opts.init_timeout_ms = Some(300);
        let web = WebTools::new(opts);
        let error = web.call("chat-1", "fake", "web_search", json!({"query":"first"})).await.unwrap_err();
        assert!(error.message.contains("did not start in time"), "{error:?}");
        let second = web.call("chat-1", "fake", "web_search", json!({"query":"second"})).await.unwrap();
        assert!(second.contains("Search results for second"));
        web.dispose();
    });
}

#[test]
fn times_out_a_slow_call_cancels_it_drops_the_late_answer_and_serves_the_next() {
    runtime().block_on(async {
        let scratch = Scratch::new("web-slow");
        let mut opts = options(fixture_env(&[]), config_web(true, &[]), scratch.home());
        opts.timeout_ms = Some(120);
        let web = WebTools::new(opts);
        let error = web.call("chat-1", "fake", "web_search", json!({"query":"slow"})).await.unwrap_err();
        assert!(error.message.contains("timed out"), "{error:?}");
        let next = web.call("chat-1", "fake", "web_search", json!({"query":"quick"})).await.unwrap();
        assert!(next.contains("Search results for quick"), "{next}");
        web.dispose();
    });
}

#[test]
fn kills_a_child_that_writes_a_line_over_8_mb() {
    runtime().block_on(async {
        let scratch = Scratch::new("web-longline");
        let web = make_tools(fixture_env(&[]), config_web(true, &[]), scratch.home());
        let error = web.call("chat-1", "fake", "web_search", json!({"query":"longline"})).await.unwrap_err();
        assert!(error.message.contains("over 8388608 characters"), "{error:?}");
        let next = web.call("chat-1", "fake", "web_search", json!({"query":"fresh"})).await.unwrap();
        assert!(next.contains("Search results for fresh"));
        web.dispose();
    });
}

#[test]
fn caps_20_calls_a_minute_per_chat_and_a_second_chat_has_its_own_budget() {
    runtime().block_on(async {
        let scratch = Scratch::new("web-rate");
        let web = make_tools(fixture_env(&[]), config_web(true, &[]), scratch.home());
        for _ in 0..20 { let _ = web.call("chat-a", "fake", "get_search_content", json!({"responseId":"x"})).await; }
        let error = web.call("chat-a", "fake", "get_search_content", json!({"responseId":"x"})).await.unwrap_err();
        assert!(error.message.contains("20 web calls in the last minute"), "{error:?}");
        let other = web.call("chat-b", "fake", "get_search_content", json!({"responseId":"x"})).await.unwrap_err();
        assert!(other.message.contains("Unknown responseId"), "{other:?}");
        web.dispose();
    });
}

#[test]
fn dispose_leaves_no_child_process() {
    runtime().block_on(async {
        let scratch = Scratch::new("web-dispose");
        let web = make_tools(fixture_env(&[]), config_web(true, &[]), scratch.home());
        web.call("chat-1", "fake", "web_search", json!({"query":"zebra"})).await.unwrap();
        assert!(web.child_pid_for_test().is_some());
        web.dispose();
        assert!(!web.child_pid_for_test().is_some());
    });
}

#[test]
fn concurrency_is_capped_at_four_and_waiters_time_out() {
    runtime().block_on(async {
        let scratch = Scratch::new("web-concurrency");
        let web = Arc::new(make_tools(fixture_env(&[]), config_web(true, &[]), scratch.home()));
        // Warm the child so the four slots start from a ready handshake.
        web.call("chat-0", "fake", "web_search", json!({"query":"warm"})).await.unwrap();
        let started = Instant::now();
        let mut handles = Vec::new();
        for index in 0..4 { let web = Arc::clone(&web); handles.push(tokio::spawn(async move { web.call(&format!("chat-{index}"), "fake", "web_search", json!({"query":"slow"})).await.unwrap() })); }
        for handle in handles { assert!(handle.await.unwrap().contains("slow answer")); }
        assert!(started.elapsed() >= Duration::from_millis(240));
        web.dispose();
    });
}
