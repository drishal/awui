//! Launch bounds, independent of the process or transport that enforces them.
//! Global limits cover every task. Role limits narrow the graph, concurrency, and root
//! session quotas. Retried and continued work keeps its original launch accounting.

use serde::{Deserialize, Serialize};

pub use crate::model_policy::{allowed_model_alternatives, model_allowed, model_refusal, model_rule_matches, ModelPolicy};
use crate::roles::DelegationRole;

pub const DEFAULT_TASK_WALL_CLOCK_MS: u64 = 2_700_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OrchestrationLimits {
    pub enabled: bool,
    pub max_children_per_chat: u32,
    pub max_tasks_per_chat: u32,
    pub max_live_tasks: u32,
    pub max_depth: u32,
    pub task_wall_clock_ms: u64,
    pub wake_parents: bool,
    pub max_wakes_per_hour: u32,
    pub calls_per_minute: u32,
    pub daily_bot_cost_max: Option<f64>,
    pub daily_bot_invocations_max: Option<u64>,
    pub allowed_models: Option<Vec<String>>,
    pub denied_models: Option<Vec<String>>,
    pub pr_tools: PrTools,
}
impl Default for OrchestrationLimits {
    fn default() -> Self {
        Self {
            enabled: true, max_children_per_chat: 4, max_tasks_per_chat: 32, max_live_tasks: 12, max_depth: 2,
            task_wall_clock_ms: DEFAULT_TASK_WALL_CLOCK_MS, wake_parents: true, max_wakes_per_hour: 20, calls_per_minute: 60,
            daily_bot_cost_max: None, daily_bot_invocations_max: None, allowed_models: None, denied_models: None, pr_tools: PrTools::Ask,
        }
    }
}
impl OrchestrationLimits {
    pub fn model_policy(&self) -> ModelPolicy { ModelPolicy { allowed_models: self.allowed_models.clone(), denied_models: self.denied_models.clone() } }
    pub fn role_depth(&self, role: Option<&DelegationRole>) -> u32 {
        // Role depth counts launches below the selected child, not its absolute graph depth.
        role.and_then(|role| role.limits.max_depth).map_or(self.max_depth, |depth| depth.saturating_add(1)).min(self.max_depth)
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PrTools { #[default] Ask, Auto }

/// The operation decides quota use, not the endpoint or tool name it arrived through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchOperation { Launch, Retry, Continuation }
impl LaunchOperation { pub fn counts_as_launch(self) -> bool { self == Self::Launch } }

/// Stable caller-supplied counts; this crate never guesses at runtime identities.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RoleCounts {
    pub graph_launches: u32,
    pub session_launches: u32,
    pub graph_live: u32,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LaunchCounts {
    pub depth: u32,
    pub live_tasks: u32,
    pub parent_live: u32,
    pub parent_launches: u32,
    pub role: RoleCounts,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{code}: {reason}")]
pub struct LimitRefusal { pub code: &'static str, pub reason: String }
impl LimitRefusal {
    fn new(code: &'static str, reason: impl Into<String>) -> Self { Self { code, reason: reason.into() } }
}

/// Check one admission against every applicable cap without changing any state.
pub fn admit(limits: &OrchestrationLimits, role: Option<&DelegationRole>, operation: LaunchOperation, counts: LaunchCounts) -> Result<(), LimitRefusal> {
    let depth = limits.role_depth(role);
    if counts.depth > depth {
        return Err(LimitRefusal::new("max_depth", format!("Delegation depth {} exceeds the maximum {depth}{}", counts.depth, role.map_or(String::new(), |role| format!(" for role {}", role.id)))));
    }
    if !operation.counts_as_launch() { return Ok(()); }
    if !limits.enabled { return Err(LimitRefusal::new("orch_off", "Delegation is off in config.yml")); }
    if counts.live_tasks >= limits.max_live_tasks {
        return Err(LimitRefusal::new("too_many_tasks", format!("{} tasks are already live, the maximum {}", counts.live_tasks, limits.max_live_tasks)));
    }
    if counts.parent_live >= limits.max_children_per_chat {
        return Err(LimitRefusal::new("too_many_tasks", format!("This chat already has {} live children, the maximum {}", counts.parent_live, limits.max_children_per_chat)));
    }
    if counts.parent_launches >= limits.max_tasks_per_chat {
        return Err(LimitRefusal::new("too_many_tasks", format!("This chat has already launched {} tasks, the maximum {}", counts.parent_launches, limits.max_tasks_per_chat)));
    }
    if let Some(role) = role {
        if counts.role.graph_launches >= role.limits.max_per_task.unwrap_or(u32::MAX) {
            return Err(LimitRefusal::new("too_many_tasks", format!("Role {} has reached maxPerTask {} in this delegation graph", role.id, role.limits.max_per_task.unwrap_or(0))));
        }
        if counts.role.session_launches >= role.limits.max_per_session.unwrap_or(u32::MAX) {
            return Err(LimitRefusal::new("too_many_tasks", format!("Role {} has reached maxPerSession {} in this root session", role.id, role.limits.max_per_session.unwrap_or(0))));
        }
        if counts.role.graph_live >= role.limits.max_concurrent.unwrap_or(u32::MAX) {
            return Err(LimitRefusal::new("too_many_tasks", format!("Role {} has reached maxConcurrent {} in this delegation graph", role.id, role.limits.max_concurrent.unwrap_or(0))));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roles::{DelegationRole, RoleLimits};

    fn role() -> DelegationRole {
        crate::roles::RoleConfig { id: crate::types::RoleId::parse("reviewer").expect("role id"), route: "Check concrete changes.".into(), harness: None, model: None, thinking_level: None, access: crate::types::Access::Write, isolation: crate::types::Isolation::None, fallback_harness: None, prompt: String::new(), limits: RoleLimits { max_per_task: Some(2), max_concurrent: Some(1), max_per_session: Some(3), max_depth: Some(1) } }
    }
    fn counts() -> LaunchCounts { LaunchCounts { depth: 1, live_tasks: 3, parent_live: 1, parent_launches: 2, role: RoleCounts { graph_launches: 1, session_launches: 2, graph_live: 0 } } }

    #[test]
    fn typescript_defaults_and_camel_case_limits_round_trip() {
        let json = r#"{"enabled":true,"maxChildrenPerChat":4,"maxTasksPerChat":32,"maxLiveTasks":12,"maxDepth":2,"taskWallClockMs":2700000,"wakeParents":true,"maxWakesPerHour":20,"callsPerMinute":60,"dailyBotCostMax":null,"dailyBotInvocationsMax":null,"prTools":"ask"}"#;
        let decoded: OrchestrationLimits = serde_json::from_str(json).expect("TS defaults fixture");
        assert_eq!(decoded, OrchestrationLimits::default());
        assert_eq!(serde_json::to_value(decoded).expect("limits JSON")["maxChildrenPerChat"], 4);
    }

    #[test]
    fn global_and_role_quota_matrix() {
        let cases = [
            ("within all caps", LaunchCounts { depth: 1, live_tasks: 2, parent_live: 0, parent_launches: 1, role: RoleCounts { graph_launches: 0, session_launches: 1, graph_live: 0 } }, None),
            ("depth", LaunchCounts { depth: 3, ..counts() }, Some("max_depth")),
            ("global live", LaunchCounts { live_tasks: 12, ..counts() }, Some("too_many_tasks")),
            ("parent live", LaunchCounts { parent_live: 4, ..counts() }, Some("too_many_tasks")),
            ("parent lifetime", LaunchCounts { parent_launches: 32, ..counts() }, Some("too_many_tasks")),
            ("graph", LaunchCounts { role: RoleCounts { graph_launches: 2, ..counts().role }, ..counts() }, Some("too_many_tasks")),
            ("root session", LaunchCounts { role: RoleCounts { session_launches: 3, ..counts().role }, ..counts() }, Some("too_many_tasks")),
            ("role live", LaunchCounts { role: RoleCounts { graph_live: 1, ..counts().role }, ..counts() }, Some("too_many_tasks")),
        ];
        for (name, counts, expected) in cases {
            let result = admit(&OrchestrationLimits::default(), Some(&role()), LaunchOperation::Launch, counts);
            assert_eq!(result.as_ref().err().map(|error| error.code), expected, "{name}: {result:?}");
        }
    }

    #[test]
    fn retries_and_continuations_are_not_launches() {
        let full = LaunchCounts { depth: 1, live_tasks: 12, parent_live: 4, parent_launches: 32, role: RoleCounts { graph_launches: 2, session_launches: 3, graph_live: 1 } };
        for operation in [LaunchOperation::Retry, LaunchOperation::Continuation] {
            assert!(admit(&OrchestrationLimits::default(), Some(&role()), operation, full).is_ok(), "{operation:?}");
        }
        assert!(admit(&OrchestrationLimits::default(), Some(&role()), LaunchOperation::Launch, full).is_err());
        assert!(admit(&OrchestrationLimits::default(), Some(&role()), LaunchOperation::Continuation, LaunchCounts { depth: 3, ..full }).is_err());
    }

    #[test]
    fn zero_role_depth_allows_the_first_child_but_never_its_children() {
        let outer = OrchestrationLimits { max_live_tasks: 64, max_tasks_per_chat: 500, ..Default::default() };
        let role = DelegationRole { limits: RoleLimits { max_depth: Some(0), ..role().limits }, ..role() };
        assert!(admit(&outer, Some(&role), LaunchOperation::Launch, LaunchCounts { depth: 1, ..counts() }).is_ok());
        assert_eq!(admit(&outer, Some(&role), LaunchOperation::Launch, LaunchCounts { depth: 2, ..counts() }).expect_err("no descendants").code, "max_depth");
    }

    #[test]
    fn role_depth_cannot_restore_a_global_depth_allowed_elsewhere() {
        assert!(admit(&OrchestrationLimits { max_depth: 1, ..Default::default() }, Some(&DelegationRole { limits: RoleLimits { max_depth: Some(4), ..role().limits }, ..role() }), LaunchOperation::Launch, LaunchCounts { depth: 2, ..counts() }).is_err());
    }
}
