//! Live settings effects. Idle ACP adapters may follow a saved list; a live
//! chat keeps its current adapter as the only writer of its native session.
use awui_core::config::ServerConfig;
use awui_harness::types::Adapter;
use std::sync::Arc;

/// Apply a saved ACP list without stopping an agent a chat is using.
/// Returned busy ids still wait for a restart; additions apply immediately.
pub fn sync_acp_agents(config: &ServerConfig, adapters: &mut Vec<Arc<dyn Adapter>>, saved: &[awui_core::user_config::AcpAgentDef]) -> Vec<String> {
    let mut pending = Vec::new();
    adapters.retain(|adapter| {
        if !adapter.is_acp() { return true; }
        let next = saved.iter().find(|agent| agent.id == adapter.id());
        if next.is_some_and(|agent| adapter.same_acp_agent(agent) == Some(true)) { return true; }
        if adapter.acp_idle() == Some(false) {
            pending.push(adapter.id().to_string());
            return true;
        }
        false
    });
    for agent in saved {
        if adapters.iter().any(|adapter| adapter.id() == agent.id) { continue; }
        let adapter: Arc<dyn Adapter> = Arc::new(awui_harness::acp::AcpAdapter::from_agent(agent, &config.home, &config.state_dir));
        adapter.bind_state_dir(&config.state_dir);
        adapters.push(adapter);
    }
    pending
}
