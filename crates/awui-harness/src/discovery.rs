//! Read-only CLI discovery for maintenance commands; adapter `status()` remains a cheap
//! capability report. These probes call only a harness's version command or its gateway.
use awui_core::config::{Env, ServerConfig};
use crate::types::HarnessStatus;

/// Add installation facts to `statuses`, which is still the server's configured adapter list.
/// A version probe cannot open an RPC session, run a model, or start a gateway.
pub fn statuses(config: &ServerConfig, env: &Env) -> Vec<HarnessStatus> {
    let mut rows = registry::statuses(config, env, false);
    // At once, as the adapters were asked: one slow command does not hold up the others.
    std::thread::scope(|scope| for row in &mut rows { scope.spawn(move || probe(row, config, env)); });
    rows
}

fn probe(row: &mut HarnessStatus, config: &ServerConfig, env: &Env) {
    if row.id.starts_with("fake") { return; }
    if row.id == "hermes" {
        let home = env.non_empty("HERMES_HOME").map(|home| awui_core::platform::expand_home(home, &config.home)).unwrap_or_else(|| awui_core::platform::hermes_home(&config.home));
        let verdict = crate::hermes_gateway::gateway_verdict(&home);
        if let Some(endpoint) = verdict.endpoint {
            if verdict.attachable {
                row.available = true;
                if endpoint.version.is_some() { row.version = endpoint.version; }
                row.version_detail = endpoint.code_sha.as_deref().map(|sha| format!("gateway {}", sha.chars().take(8).collect::<String>()));
                if verdict.install_code_sha.as_deref().zip(endpoint.code_sha.as_deref()).is_some_and(|(left, right)| left != right) {
                    row.warnings.push("the Hermes gateway is running older code than the install on disk: restart it (`hermes gateway restart`)".into());
                }
            }
        } else if !matches!(verdict.state.as_str(), "absent" | "inaccessible") {
            row.available = false;
            row.reason.clone_from(&verdict.message.or(verdict.detail).or_else(|| Some(format!("gateway {}: {}", verdict.state, verdict.reason_code))));
        } else if !verdict.attachable {
            // Fallback to the version command only when no attachable gateway exists.
            probe_version(row, if row.version.is_some() { None } else { command(config, "hermes") }.as_deref());
        }
        return;
    }
    // An adapter that asked its CLI has the better answer already: a refusal with its reason, or the version.
    if row.available && row.version.is_none() { probe_version(row, command(config, &row.id).as_deref()); }
}

fn command(config: &ServerConfig, id: &str) -> Option<String> {
    config.launch.iter().find(|(name, _)| name == id).and_then(|(_, launch)| launch.command.clone()).or_else(|| {
        // A configured ACP agent is probed with its own command, never a built-in's.
        if let Some(agent) = config.acp_agents.iter().find(|agent| agent.id == id) {
            return Some(agent.command.clone());
        }
        let program = match awui_core::user_config::instance_base_of(id).unwrap_or(id) {
            "pi" | "omp" | "hermes" | "claude" | "codex" | "opencode" | "grok" | "dsh" => Some(id),
            "awui" => Some("pi"),
            _ => None,
        }?;
        Some(program.to_string())
    })
}

fn probe_version(row: &mut HarnessStatus, command: Option<&str>) {
    let Some(command) = command else { row.available = true; row.version.get_or_insert_with(|| "available".into()); return };
    match awui_core::process::bounded(std::path::Path::new(command), &["--version".to_string()], std::time::Duration::from_secs(15)) {
        Ok(output) if output.status.success() => {
            let line = String::from_utf8_lossy(&output.stdout).trim().lines().next().unwrap_or("").to_string();
            if line.is_empty() {
                row.available = false;
                row.reason = Some(format!("{command} --version returned no version"));
            } else {
                row.available = true;
                let (version, detail) = crate::version::label(line.trim_start_matches("omp/"));
                row.version = Some(version);
                row.version_detail = detail;
            }
        }
        Ok(output) => { row.available = false; row.reason = Some(String::from_utf8_lossy(&output.stderr).trim().to_string()); }
        Err(reason) => { row.available = false; row.reason = Some(reason); }
    }
}

use crate::registry;
