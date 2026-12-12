//! Server-specific test-stand-in selection; the shared harness factory owns discovery and the list.
use awui_core::config::{Env, ServerConfig};
use std::sync::Arc;

/// awui-serve's own unit tests run `fake-awui` as a fake; everything else is the shared list.
pub fn adapters(config: &ServerConfig, env: &Env) -> (Vec<Arc<dyn awui_harness::types::Adapter>>, Vec<String>) {
    #[cfg(test)]
    {
        let adapters = config.harnesses.iter().filter_map(|id| {
            if id == "fake-awui" { Some(Arc::new(awui_harness::fake::FakeAdapter::new(Some("awui"), Some("Awui"))) as Arc<dyn awui_harness::types::Adapter>) }
            else { awui_harness::registry::adapter_for(id, config, env) }
        }).collect();
        (adapters, config.harnesses.clone())
    }
    #[cfg(not(test))]
    { awui_harness::registry::adapters(config, env) }
}
