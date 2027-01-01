//! One adapter per configured harness, including a built-in started again under its own id.
//! Instances use the base adapter unchanged apart from identity and launch. A shared account
//! folder stays listed but cannot open a second writer. Maintenance uses the same discovery.
use std::path::{Path, PathBuf};
use std::sync::Arc;

use awui_core::config::{Env, ServerConfig};
use awui_core::user_config::{HarnessInstance, instance_folder_var};
use crate::acp::AcpAdapter;
use crate::claude::ClaudeAdapter;
use crate::codex::CodexAdapter;
use crate::hermes::HermesAdapter;
use crate::dsh::DshAdapter;
use crate::grok::GrokAdapter;
use crate::opencode::OpenCodeAdapter;
use crate::pi::PiAdapter;
use crate::types::{Adapter, HarnessEvent, LiveChat};


/// Diagnostics read through the server's actual adapters, including Hermes gateway discovery.
pub fn statuses(config: &ServerConfig, env: &Env, fake_awui: bool) -> Vec<crate::types::HarnessStatus> {
    let mut adapters: Vec<Arc<dyn Adapter>> = Vec::new();
    for id in &config.harnesses {
        if id == "fake-awui" {
            if fake_awui { adapters.push(Arc::new(crate::fake::FakeAdapter::new(Some("awui"), Some("Awui")))); }
            else { adapters.extend(build("awui", config, env)); }
        } else if id.starts_with("fake") {
            adapters.push(Arc::new(crate::fake::FakeAdapter::new(Some(id), Some(id))));
        } else { adapters.extend(build(id, config, env)); }
    }
    for agent in &config.acp_agents {
        if !config.harnesses.contains(&agent.id) { adapters.push(Arc::new(AcpAdapter::from_agent(agent, &config.home, &config.state_dir))); }
    }
    // Each asks its own program, so they ask at once: the list takes as long as its slowest CLI, not all of them.
    std::thread::scope(|scope| {
        let asking: Vec<_> = adapters.iter().map(|adapter| scope.spawn(move || adapter.discover())).collect();
        asking.into_iter().zip(&adapters).map(|(row, adapter)| row.join().unwrap_or_else(|_| adapter.provisional_status())).collect()
    })
}

/// The adapters a server (or an in-process mesh worker) runs, one per configured id, and the ids
/// themselves. The `fake*` ids are the deterministic stand-ins named as a person reads them, and
/// `fake-awui` is the real Awui harness here; only awui-serve's own unit tests replace that one.
pub fn adapters(config: &ServerConfig, env: &Env) -> (Vec<Arc<dyn Adapter>>, Vec<String>) {
    let adapters = config.harnesses.iter().filter_map(|id| adapter_for(id, config, env)).collect();
    (adapters, config.harnesses.clone())
}

/// One configured id's adapter, as `adapters` builds it.
pub fn adapter_for(id: &str, config: &ServerConfig, env: &Env) -> Option<Arc<dyn Adapter>> {
    if id == "fake-awui" { return build("awui", config, env); }
    if id.starts_with("fake") {
        // The id is stable; the reference's two stand-ins are "Fake" and "Fake B" wherever a person reads them.
        let name = match id { "fake" => "Fake", "fake-b" => "Fake B", other => other };
        return Some(Arc::new(crate::fake::FakeAdapter::new(Some(id), Some(name))));
    }
    build(id, config, env)
}

pub fn build(id: &str, config: &awui_core::config::ServerConfig, env: &Env) -> Option<Arc<dyn Adapter>> {
    let instance = config.instances.iter().find(|instance| instance.id == id);
    let base = instance.map(|entry| entry.of.as_str()).unwrap_or(id);
    let launch = config.launch.iter().find(|(name, _)| name == id).map(|(_, launch)| launch);
    let mut adapter: Arc<dyn Adapter> = match base {
        "pi" | "omp" => Arc::new(PiAdapter::with_launch(base,launch)),
        "awui" => Arc::new(PiAdapter::awui(&config.state_dir,config.launch.iter().find(|(name,_)| name == "pi").and_then(|(_,launch)| launch.command.as_deref()))),
        "hermes" => Arc::new(HermesAdapter::with_launch_in(launch, &config.home, env.get("HERMES_HOME"))),
        "claude" => Arc::new(ClaudeAdapter::with_launch(launch)),
        "codex" => Arc::new(CodexAdapter::with_launch(launch)),
        "grok" => Arc::new(GrokAdapter::with_launch(launch,config.home.clone(),config.state_dir.clone())),
        "dsh" => {
            let command = launch.and_then(|launch| launch.command.clone()).unwrap_or_else(|| "dsh".into());
            let env = launch.map(|launch| launch.env.0.clone()).unwrap_or_default();
            Arc::new(DshAdapter::new(config.home.clone(), command, launch.map(|launch| launch.args.clone()).unwrap_or_default(), env, config.state_dir.clone()))
        },
        "opencode" => Arc::new(OpenCodeAdapter::with_launch(launch)),
        _ => {
            if instance.is_some() { return None }
            let agent = config.acp_agents.iter().find(|agent| agent.id == id)?;
            Arc::new(AcpAdapter::from_agent(agent, &config.home, &config.state_dir))
        }
    };
    if let Some(instance) = instance {
        adapter = Arc::new(Instance { adapter, id: instance.id.clone(), name: instance.name.clone(), refusal: folder_refusal(instance, config, env) });
    }
    Some(adapter)
}

fn folder_refusal(instance: &HarnessInstance, config: &awui_core::config::ServerConfig, env: &Env) -> Option<String> {
    let mut owners: std::collections::HashMap<PathBuf, String> = std::collections::HashMap::new();
    for id in config.harnesses.iter().take_while(|id| **id != instance.id) {
        let base = config.instances.iter().find(|entry| &entry.id == id).map(|entry| entry.of.as_str()).unwrap_or(id);
        if instance_folder_var(base).is_none() { continue; }
        // Only an earlier registered harness owns its folder. A colliding instance keeps its adapter but never opens a chat.
        // A harness not selected is not in this map, as in the reference registry.
        let owner = config.instances.iter().find(|entry| &entry.id == id).map(|entry| entry.name.clone()).unwrap_or_else(|| display_name(base).to_string());
        owners.entry(folder_of(id, base, config, env)).or_insert(owner);
    }
    owners.get(&folder_of(&instance.id, &instance.of, config, env)).map(|owner| {
        let var = instance_folder_var(&instance.of).expect("instance bases have a folder variable");
        format!("Shares its folder with {owner}: set {var} to a folder of its own (its gear in Settings → Agents), so its sessions and sign-in are its own.")
    })
}

fn folder_of(id: &str, base: &str, config: &awui_core::config::ServerConfig, env: &Env) -> PathBuf {
    let var = instance_folder_var(base).expect("instance bases have a folder variable");
    let chosen = config.launch.iter().find(|(name, _)| name == id).and_then(|(_, launch)| launch.env.0.iter().find(|(name, _)| name == var)).map(|(_, value)| value.clone()).or_else(|| env.get(var).map(str::to_string));
    chosen.as_deref().map(|dir| absolute(dir, &config.home)).unwrap_or_else(|| config.home.join(match base {
        "pi" => ".pi/agent", "omp" => ".omp/agent", "claude" => ".claude", "codex" => ".codex", "grok" => ".grok", _ => ".dsh",
    }))
}

fn absolute(dir: &str, home: &Path) -> PathBuf {
    let path = awui_core::platform::expand_home(dir, home);
    if path.is_absolute() { path } else { std::path::absolute(path).unwrap_or_else(|_| PathBuf::from(dir)) }
}

fn display_name(id: &str) -> &'static str {
    match id {
        "pi" => "Pi", "omp" => "omp", "hermes" => "Hermes", "claude" => "Claude Code", "codex" => "Codex", "opencode" => "OpenCode", "grok" => "Grok Build", "dsh" => "DeepSeek Harness", "awui" => "Awui", _ => "Agent",
    }
}

/// An instance has a sign-in of its own, so its limits stand beside its base's: every adapter names
/// the account after itself, and the store keeps one row per name.
pub fn own_limits(mut account: serde_json::Value, id: &str, name: &str) -> serde_json::Value {
    if awui_core::user_config::instance_base_of(id).is_some() && account.is_object() {
        account["id"] = id.into();
        account["source"] = name.into();
    }
    account
}

struct Instance {
    adapter: Arc<dyn Adapter>,
    id: String,
    name: String,
    refusal: Option<String>,
}

impl Instance {
    fn named(&self, mut status: crate::types::HarnessStatus) -> crate::types::HarnessStatus {
        status.id = self.id.clone();
        status.display_name = self.name.clone();
        status.base_id = awui_core::user_config::instance_base_of(&self.id).map(str::to_string);
        status.available = status.available && self.refusal.is_none();
        status.reason = self.refusal.clone().or(status.reason);
        status
    }
}

impl Adapter for Instance {
    fn id(&self) -> &str { &self.id }
    fn display_name(&self) -> &str { &self.name }
    fn capabilities(&self) -> crate::types::Capabilities { self.adapter.capabilities() }
    // Honest availability comes from the base adapter's own discovery (a version probe,
    // a gateway verdict), not a blanket true: an unavailable claude stays unavailable as
    // an instance. The folder refusal still decides whether a chat may open.
    fn status(&self) -> crate::types::HarnessStatus { self.named(self.adapter.status()) }
    fn discover(&self) -> crate::types::HarnessStatus { self.named(self.adapter.discover()) }
    fn provisional_status(&self) -> crate::types::HarnessStatus {
        // Availability still comes from the base adapter once its probe settles; the
        // folder refusal is already known locally and must not wait for that probe.
        let mut status = self.adapter.provisional_status();
        status.id = self.id.clone();
        status.display_name = self.name.clone();
        status.base_id = awui_core::user_config::instance_base_of(&self.id).map(str::to_string);
        status.available = status.available && self.refusal.is_none();
        status.reason = self.refusal.clone().or(status.reason);
        status
    }
    fn bind_state_dir(&self, dir: &std::path::Path) { self.adapter.bind_state_dir(dir); }
    fn awui_agent_dir(&self) -> Option<PathBuf> { self.adapter.awui_agent_dir() }
    fn recent_sessions(&self, roots: &[PathBuf], limit: usize) -> Vec<crate::types::SessionRow> {
        if self.refusal.is_some() { Vec::new() } else { self.adapter.recent_sessions(roots, limit) }
    }
    fn sidebar_sessions(&self, roots: &[PathBuf], limit: usize) -> Vec<crate::types::SessionRow> {
        if self.refusal.is_some() { Vec::new() } else { self.adapter.sidebar_sessions(roots, limit) }
    }
    fn bind_listing_changed(&self, hook: crate::listing_cache::ListingChanged) { self.adapter.bind_listing_changed(hook); }
    fn hidden_session_ids(&self) -> std::collections::BTreeSet<String> { self.adapter.hidden_session_ids() }
    fn hide_session(&self, id: &str) { self.adapter.hide_session(id); }
    fn replays_on_open(&self) -> bool { self.adapter.replays_on_open() }
    fn held_elsewhere(&self, native_id: &str) -> Result<bool, String> {
        if self.refusal.is_some() { return Err("the harness shares its agent folder with another configured harness".into()) }
        self.adapter.held_elsewhere(native_id)
    }
    fn history(&self, cwd: &Path, native_id: &str) -> Vec<serde_json::Value> {
        if self.refusal.is_some() { Vec::new() } else { self.adapter.history(cwd, native_id) }
    }
    fn earlier(&self, cwd: &Path, native_id: &str, at: Option<i64>) -> Vec<serde_json::Value> {
        if self.refusal.is_some() { Vec::new() } else { self.adapter.earlier(cwd, native_id, at) }
    }
    fn search_history(&self, cwd: &Path, native_id: &str) -> Vec<serde_json::Value> {
        if self.refusal.is_some() { Vec::new() } else { self.adapter.search_history(cwd, native_id) }
    }
    fn search_shared(&self, cwd: &Path, native_id: &str) -> Option<std::sync::Arc<Vec<serde_json::Value>>> {
        if self.refusal.is_some() { None } else { self.adapter.search_shared(cwd, native_id) }
    }
    fn search_stamp(&self, cwd: &Path, native_id: &str) -> Option<String> {
        if self.refusal.is_some() { None } else { self.adapter.search_stamp(cwd, native_id) }
    }
    fn session_row(&self, cwd: &Path, native_id: &str) -> Option<crate::types::SessionRow> {
        if self.refusal.is_some() { None } else { self.adapter.session_row(cwd, native_id) }
    }
    fn transcript_shared(&self, cwd: &Path, native_id: &str) -> Option<std::sync::Arc<Vec<serde_json::Value>>> {
        if self.refusal.is_some() { None } else { self.adapter.transcript_shared(cwd, native_id) }
    }
    fn stored_title(&self, cwd: &Path, native_id: &str) -> Option<String> {
        if self.refusal.is_some() { None } else { self.adapter.stored_title(cwd, native_id) }
    }
    fn resume_command(&self, cwd: &Path, native_id: &str) -> Option<Vec<String>> {
        if self.refusal.is_some() { None } else { self.adapter.resume_command(cwd, native_id) }
    }
    fn project_catalog(&self, cwd: &Path) -> Option<serde_json::Value> {
        if self.refusal.is_some() { None } else { self.adapter.project_catalog(cwd) }
    }
    fn native_usage(&self, cwd: &Path, native_id: &str) -> Vec<crate::types::UsageEntry> {
        if self.refusal.is_some() { Vec::new() } else { self.adapter.native_usage(cwd, native_id) }
    }
    fn usage_limits(&self) -> Option<serde_json::Value> {
        if self.refusal.is_some() { None } else { self.adapter.usage_limits().map(|account| own_limits(account, &self.id, &self.name)) }
    }
    fn accounts(&self, cwd: &Path) -> Option<Vec<serde_json::Value>> {
        if self.refusal.is_some() { None } else { self.adapter.accounts(cwd) }
    }
    fn seed_session(&self, cwd: &Path, seed: &crate::handoff::Seed) -> Result<String, String> {
        match &self.refusal { Some(reason) => Err(reason.clone()), None => self.adapter.seed_session(cwd, seed) }
    }
    fn supports_idle_resume(&self) -> bool { self.adapter.supports_idle_resume() }
    fn shutdown_shared(&self) { self.adapter.shutdown_shared() }
    fn forget_models(&self) { self.adapter.forget_models() }
    fn default_model(&self, cwd: &Path) -> Option<serde_json::Value> {
        if self.refusal.is_some() { None } else { self.adapter.default_model(cwd) }
    }
    fn fork_session(&self, cwd: &Path, native_id: &str, through_turns: u32) -> Result<String,String> { self.adapter.fork_session(cwd,native_id,through_turns) }
    fn branches(&self, cwd: &Path, native_id: &str) -> Option<Vec<serde_json::Value>> { self.adapter.branches(cwd,native_id) }
    fn fork_branch(&self, cwd: &Path, native_id: &str, leaf_id: &str) -> Result<String,String> { self.adapter.fork_branch(cwd,native_id,leaf_id) }
    fn open_options(&self, cwd: &Path) -> crate::types::OpenChat { self.adapter.open_options(cwd) }
    fn open(&self, resume: Option<&str>, cwd: &Path, options: crate::types::OpenChat) -> (Box<dyn LiveChat>, tokio::sync::mpsc::UnboundedReceiver<HarnessEvent>) {
        if self.refusal.is_some() {
            let (sender, events) = tokio::sync::mpsc::unbounded_channel();
            let reason = self.refusal.clone().expect("refused instances have a reason");
            let _ = sender.send(HarnessEvent::Notice { level: crate::types::NoticeLevel::Error, text: reason.clone() });
            let _ = sender.send(HarnessEvent::Settled);
            return (Box::new(crate::types::DeadChat { message: reason, events: sender }), events);
        }
        self.adapter.open(resume,cwd,options)
    }
}

// The list awui-serve and `awui peer serve-stdio` share: the stand-ins keep their reference names.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fake_ids_are_named_stand_ins_and_the_ids_come_back_in_order() {
        let root = std::env::temp_dir().join(format!("awui-registry-{}", std::process::id()));
        let env = Env::from_pairs(&[("HOME", &root.to_string_lossy()), ("AWUI_CONFIG_DIR", ""), ("AWUI_STATE_DIR", &root.join("state").to_string_lossy()), ("AWUI_HARNESSES", "fake,fake-b,fake-x")]);
        let config = awui_core::config::load_config(&env, None).unwrap();
        let (adapters, ids) = adapters(&config, &env);
        assert_eq!(ids, ["fake", "fake-b", "fake-x"]);
        let named: Vec<(String, String)> = adapters.iter().map(|adapter| (adapter.id().to_string(), adapter.status().display_name)).collect();
        assert_eq!(named, [("fake".to_string(), "Fake".to_string()), ("fake-b".into(), "Fake B".into()), ("fake-x".into(), "fake-x".into())]);
        assert!(adapter_for("no-such-harness", &config, &env).is_none());
    }

    #[test]
    fn an_instance_answers_what_its_base_answers_and_its_limits_are_its_own() {
        let base: Arc<dyn Adapter> = Arc::new(crate::fake::FakeAdapter::new(None, None));
        let instance = Instance { adapter: base.clone(), id: "claude-work".into(), name: "Work".into(), refusal: None };
        let here = Path::new("/");
        assert_eq!(instance.supports_idle_resume(), base.supports_idle_resume());
        assert!(base.supports_idle_resume() && base.accounts(here).is_some(), "the stand-in answers both, so this test can fail");
        assert_eq!(instance.accounts(here), base.accounts(here));
        let account = serde_json::json!({ "id": "claude", "source": "Claude Code", "windows": [] });
        assert_eq!(own_limits(account.clone(), "claude-work", "Work"), serde_json::json!({ "id": "claude-work", "source": "Work", "windows": [] }));
        assert_eq!(own_limits(account.clone(), "claude", "Claude Code"), account);
    }
}
