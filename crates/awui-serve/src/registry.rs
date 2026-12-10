//! Server-specific test-stand-in selection; the shared harness factory owns discovery.
use awui_core::config::{Env, ServerConfig};
use std::sync::Arc;

pub fn adapters(config: &ServerConfig, env: &Env) -> (Vec<Arc<dyn awui_harness::types::Adapter>>, Vec<String>) {
    let mut adapters: Vec<Arc<dyn awui_harness::types::Adapter>> = Vec::new();
    let mut harness_ids = config.harnesses.clone();
    for id in &config.harnesses {
        if id == "fake-awui" {
            #[cfg(test)]
            { adapters.push(Arc::new(awui_harness::fake::FakeAdapter::new(Some("awui"), Some("Awui")))); }
            #[cfg(not(test))]
            { if let Some(adapter) = awui_harness::registry::build("awui", config, env) { adapters.push(adapter); } }
        } else if id.starts_with("fake") {
            adapters.push(Arc::new(awui_harness::fake::FakeAdapter::new(Some(id), Some(id))));
        } else if let Some(adapter) = awui_harness::registry::build(id, config, env) {
            adapters.push(adapter);
        }
    }
    for agent in &config.acp_agents {
        adapters.push(Arc::new(awui_harness::acp::AcpAdapter::from_agent(agent, &config.home, &config.state_dir)));
        if !harness_ids.contains(&agent.id) { harness_ids.push(agent.id.clone()); }
    }
    (adapters, harness_ids)
}