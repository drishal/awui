//! Server-specific test-stand-in selection; the shared harness factory owns discovery.
use awui_core::config::{Env, ServerConfig};
use std::sync::Arc;

pub fn adapters(config: &ServerConfig, env: &Env) -> (Vec<Arc<dyn awui_harness::types::Adapter>>, Vec<String>) {
    let mut adapters: Vec<Arc<dyn awui_harness::types::Adapter>> = Vec::new();
    let harness_ids = config.harnesses.clone();
    for id in &config.harnesses {
        if id == "fake-awui" {
            #[cfg(test)]
            { adapters.push(Arc::new(awui_harness::fake::FakeAdapter::new(Some("awui"), Some("Awui")))); }
            #[cfg(not(test))]
            { if let Some(adapter) = awui_harness::registry::build("awui", config, env) { adapters.push(adapter); } }
        } else if id.starts_with("fake") {
            // The id is stable; the reference's two stand-ins are "Fake" and "Fake B" wherever a person reads them.
            let name = match id.as_str() {
                "fake" => "Fake",
                "fake-b" => "Fake B",
                other => other,
            };
            adapters.push(Arc::new(awui_harness::fake::FakeAdapter::new(Some(id), Some(name))));
        } else if let Some(adapter) = awui_harness::registry::build(id, config, env) {
            adapters.push(adapter);
        }
    }
    (adapters, harness_ids)
}