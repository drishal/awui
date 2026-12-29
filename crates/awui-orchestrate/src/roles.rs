//! A configured delegation role is a compact route, a child contract, and a launch budget.
//! The model catalogue and read-only capability are supplied by the server: this module
//! neither probes harnesses nor decides that an unsupported child is safe to write.

use serde::{Deserialize, Serialize};

use crate::{
    limits::{model_allowed, model_refusal, OrchestrationLimits},
    types::{Access, HarnessId, Isolation, RoleId},
};

pub const READ_ONLY_BRIEF: &str = "Report in under ~300 lines; cite file:line; no edits.";
pub const DEFAULT_DELEGATION_RULE: &str = "In awui chats, use delegate_task as the default for any subagent work. Use the harness's own subagent tool only when the person asked for it by name.";
pub const PUSH_FIRST_REPORT_RULE: &str = "Its report comes to you by itself when it finishes: end your turn now unless you have other work.";
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RoleRoute { #[default] Awui, Native }
/// Only one tool-choice contract enters a prompt.
pub fn delegation_rule(route: RoleRoute) -> &'static str {
    match route {
        RoleRoute::Native => "Use your own subagent tool for a quick read-only lookup on your own model. Use delegate_task when the work needs a different harness or model, its own worktree or write scope, should count against the team's budget and review, must outlive this turn, or a person should be able to open it as a chat.",
        RoleRoute::Awui => DEFAULT_DELEGATION_RULE,
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RoleLimits {
    pub max_per_task: Option<u32>,
    pub max_concurrent: Option<u32>,
    pub max_per_session: Option<u32>,
    pub max_depth: Option<u32>,
}

/// An agent's role id: its name in lowercase, with every run of other characters one dash, so "Rust reviewer"
/// is `rust-reviewer` and a role id already in that shape names itself.
pub fn agent_slug(name: &str) -> String {
    let mut slug = String::new();
    for c in name.trim().chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() { slug.push(c); } else if !slug.is_empty() && !slug.ends_with('-') { slug.push('-'); }
    }
    slug.trim_end_matches('-').chars().take(64).collect()
}

/// The subset UI and YAML may configure, as opposed to the execution-only request below.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RoleConfig {
    pub id: RoleId,
    pub route: String,
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub access: Access,
    #[serde(default)]
    pub isolation: Isolation,
    #[serde(default)]
    pub harness: Option<HarnessId>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub thinking_level: Option<String>,
    #[serde(default)]
    pub fallback_harness: Option<HarnessId>,
    #[serde(flatten)]
    pub limits: RoleLimits,
}

/// A fully resolved role; the alias makes call sites name what they accept.
pub type DelegationRole = RoleConfig;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("role {role}: {reason}")]
pub struct RoleError { pub role: String, pub reason: String }
impl RoleError {
    fn new(role: impl Into<String>, reason: impl Into<String>) -> Self { Self { role: role.into(), reason: reason.into() } }
}

/// Structural rules run at config load without contacting a model server.
pub fn validate_role(role: &DelegationRole, outer: &OrchestrationLimits) -> Result<(), RoleError> {
    let id = role.id.as_str();
    let slug = !id.is_empty() && id.len() <= 64 && id.bytes().next().is_some_and(|first| first.is_ascii_lowercase()) && id.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
    if !slug { return Err(RoleError::new(id, "id must start with a lowercase letter and contain only lowercase letters, digits, and dashes")); }
    if role.route.trim().is_empty() { return Err(RoleError::new(id, "route must not be empty")); }
    if role.route.chars().count() > 2_000 { return Err(RoleError::new(id, "route must be at most 2000 characters")); }
    if role.prompt.chars().count() > 16_000 { return Err(RoleError::new(id, "prompt must be at most 16000 characters")); }
    // A key as the harness's own catalogue spells it: Pi's `provider/model`, Codex's bare `gpt-6-luna`. Launch checks the catalogue.
    if role.model.as_ref().is_some_and(|model| model.trim().is_empty() || model.chars().count() > 512 || model.chars().any(char::is_whitespace)) {
        return Err(RoleError::new(id, "model must be a nonempty model key without spaces"));
    }
    if role.thinking_level.as_ref().is_some_and(|level| level.trim().is_empty() || level.chars().count() > 64) {
        return Err(RoleError::new(id, "thinkingLevel must be 1-64 characters"));
    }
    if role.limits.max_per_task == Some(0) || role.limits.max_concurrent == Some(0) || role.limits.max_per_session == Some(0) {
        return Err(RoleError::new(id, "launch, concurrency, and session limits must be at least 1"));
    }
    // A role can narrow per-chat lifetime/concurrency and global depth/live tasks,
    // never use its route to widen those outer budgets.
    for (name, value, cap) in [("maxDepth", role.limits.max_depth, outer.max_depth), ("maxPerTask", role.limits.max_per_task, outer.max_live_tasks), ("maxConcurrent", role.limits.max_concurrent, outer.max_live_tasks), ("maxPerSession", role.limits.max_per_session, outer.max_tasks_per_chat)] {
        if value.is_some_and(|value| value > cap) { return Err(RoleError::new(id, format!("{name} must not exceed the outer bound {cap}"))); }
    }
    if role.limits.max_per_task.zip(role.limits.max_per_session).is_some_and(|(per_task, per_session)| per_task > per_session) {
        return Err(RoleError::new(id, "maxPerTask must not exceed maxPerSession"));
    }
    if role.limits.max_concurrent.zip(role.limits.max_per_task).is_some_and(|(concurrent, per_task)| concurrent > per_task) {
        return Err(RoleError::new(id, "maxConcurrent must not exceed maxPerTask"));
    }
    let policy = outer.model_policy();
    if let Some(harness) = &role.harness && !model_allowed(&policy, harness.as_str(), role.model.as_deref()) {
        return Err(RoleError::new(id, model_refusal(&policy, harness.as_str(), role.model.as_deref(), Some("its configured target"))));
    }
    if let Some(harness) = &role.fallback_harness && !model_allowed(&policy, harness.as_str(), None) {
        return Err(RoleError::new(id, model_refusal(&policy, harness.as_str(), None, Some("its fallback harness"))));
    }
    Ok(())
}

/// Validate every role before replacing the live config. An error is a single actionable line.
pub fn validate_roles(roles: &[DelegationRole], outer: &OrchestrationLimits) -> Result<(), RoleError> {
    for (index, role) in roles.iter().enumerate() {
        if roles[..index].iter().any(|other| other.id == role.id) { return Err(RoleError::new(role_label(Some(role)), "id is already defined")); }
        validate_role(role, outer)?;
    }
    Ok(())
}

/// A model id known to the harness. The harness itself owns defaults and availability.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelEntry { pub harness: HarnessId, pub id: String }
pub trait ModelCatalogue {
    fn contains(&self, harness: &HarnessId, model: &str) -> bool;
    fn valid_ids(&self, harness: &HarnessId) -> Vec<String>;
}
impl ModelCatalogue for [ModelEntry] {
    fn contains(&self, harness: &HarnessId, model: &str) -> bool { self.iter().any(|entry| entry.harness == *harness && entry.id == model) }
    fn valid_ids(&self, harness: &HarnessId) -> Vec<String> { self.iter().filter(|entry| entry.harness == *harness).map(|entry| entry.id.clone()).collect() }
}
impl ModelCatalogue for Vec<ModelEntry> {
    fn contains(&self, harness: &HarnessId, model: &str) -> bool { ModelCatalogue::contains(self.as_slice(), harness, model) }
    fn valid_ids(&self, harness: &HarnessId) -> Vec<String> { ModelCatalogue::valid_ids(self.as_slice(), harness) }
}
impl<T: ModelCatalogue + ?Sized> ModelCatalogue for &T {
    fn contains(&self, harness: &HarnessId, model: &str) -> bool { (**self).contains(harness, model) }
    fn valid_ids(&self, harness: &HarnessId) -> Vec<String> { (**self).valid_ids(harness) }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchRequest {
    pub role: Option<RoleId>,
    pub brief: String,
    pub harness: Option<HarnessId>,
    pub model: Option<String>,
    pub thinking_level: Option<String>,
    pub access: Option<Access>,
    pub isolation: Option<Isolation>,
    /// Isolation belongs to O3's managed checkout allocation, not a mere YAML field.
    pub primary_harness_available: bool,
    pub fallback_harness_available: bool,
}
impl LaunchRequest {
    pub fn role(brief: impl Into<String>, role: &DelegationRole) -> Self {
        Self { role: Some(role.id.clone()), brief: brief.into(), harness: None, model: None, thinking_level: None, access: None, isolation: None, primary_harness_available: true, fallback_harness_available: true }
    }
}

/// What the lifecycle turns into an ordinary child-chat open. `fallback_harness`
/// reports a selected degradation; it is never used to evade a model restriction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchSpec {
    pub role: RoleId,
    pub brief: String,
    pub harness: HarnessId,
    pub model: Option<String>,
    pub thinking_level: Option<String>,
    pub access: Access,
    pub isolation: Isolation,
    pub fallback_harness: Option<HarnessId>,
}

/// A role supply and target policy that produces one defensible launch specification.
pub struct RoleRegistry<'a> {
    roles: &'a [DelegationRole],
    outer: &'a OrchestrationLimits,
}
impl<'a> RoleRegistry<'a> {
    pub fn new(roles: &'a [DelegationRole], outer: &'a OrchestrationLimits) -> Result<Self, RoleError> {
        validate_roles(roles, outer)?;
        Ok(Self { roles, outer })
    }
    pub fn routes(&self) -> Vec<String> { self.roles.iter().map(|role| format!("{}: {}", role.id, role.route)).collect() }
    pub fn resolve(
        &self,
        request: LaunchRequest,
        catalogue: &(impl ModelCatalogue + ?Sized),
        caller: &LaunchSpec,
        supports_read_only: impl Fn(&HarnessId) -> bool,
    ) -> Result<LaunchSpec, RoleError> {
        resolve_or_direct(self.roles, self.outer, request, catalogue, caller, &supports_read_only)
    }
}

fn resolve_or_direct(
    roles: &[DelegationRole],
    outer: &OrchestrationLimits,
    request: LaunchRequest,
    catalogue: &(impl ModelCatalogue + ?Sized),
    caller: &LaunchSpec,
    supports_read_only: &dyn Fn(&HarnessId) -> bool,
) -> Result<LaunchSpec, RoleError> {
    if request.brief.trim().is_empty() { return Err(RoleError::new(request.role.as_ref().map_or("direct", RoleId::as_str), "brief must not be empty")); }
    // Without named roles in the config, `role` is what the tool says it is: a label for the task list ("review").
    // Beside an explicit harness or model an unknown name stays that label too (the council's `review`); alone it is a typo.
    let named = request.harness.is_some() || request.model.is_some() || request.thinking_level.is_some();
    let role = request.role.as_ref().filter(|id| !roles.is_empty() && (!named || roles.iter().any(|role| role.id == **id))).map(|id| {
        roles.iter().find(|role| role.id == *id).ok_or_else(|| RoleError::new(id.as_str(), format!("unknown role. Valid role ids: {}", roles.iter().map(|role| role.id.to_string()).collect::<Vec<_>>().join(", "))))
    }).transpose()?;
    // Roles sit beside direct harness/model choices: saving an explorer must not stop "ask Codex Astra" from working.
    let selected = role.is_some();
    if selected && (request.harness.is_some() || request.model.is_some() || request.thinking_level.is_some() || request.access.is_some() || request.isolation.is_some()) {
        return Err(RoleError::new(role_label(role), "a role cannot be combined with harness, model, thinkingLevel, access, or isolation overrides"));
    }
    let harness = role.and_then(|role| role.harness.clone()).or_else(|| request.harness.clone()).unwrap_or_else(|| caller.harness.clone());
    let inherits = harness == caller.harness;
    let (model, thinking_level) = match (role, inherits) {
        (Some(role), true) => (role.model.clone().or_else(|| caller.model.clone()), role.thinking_level.clone().or_else(|| caller.thinking_level.clone())),
        (Some(role), false) => (role.model.clone(), role.thinking_level.clone()),
        (None, _) => (request.model.clone().or_else(|| caller.model.clone()), request.thinking_level.clone().or_else(|| caller.thinking_level.clone())),
    };
    let mut spec = LaunchSpec {
        role: role.map_or_else(|| caller.role.clone(), |role| role.id.clone()), harness, model, thinking_level,
        access: role.map_or_else(|| request.access.unwrap_or(caller.access), |role| role.access), isolation: role.map_or_else(|| request.isolation.unwrap_or(caller.isolation), |role| role.isolation),
        fallback_harness: None,
        brief: String::new(),
    };
    if request.primary_harness_available && spec.access == Access::ReadOnly && !supports_read_only(&spec.harness) {
        return Err(RoleError::new(role_label(role), format!("read-only access was requested, but harness {} does not declare supportsReadOnlyOpen", spec.harness)));
    }
    if !request.primary_harness_available {
        let fallback = role.and_then(|role| role.fallback_harness.as_ref()).filter(|fallback| request.fallback_harness_available && (spec.access == Access::Write || supports_read_only(fallback)));
        if let Some(fallback) = fallback {
            // An alternate is another default seat, not a license to carry an incompatible model.
            spec.fallback_harness = Some(fallback.clone());
            if fallback != &spec.harness { spec.harness = fallback.clone(); spec.model = None; }
        } else if !request.primary_harness_available {
            return Err(RoleError::new(role_label(role), format!("harness {} is unavailable{}", spec.harness, role.and_then(|role| role.fallback_harness.as_ref()).map_or(String::new(), |fallback| format!("; fallback {fallback} does not support read-only access or is unavailable")))));
        } else {
            return Err(RoleError::new(role_label(role), format!("read-only access was requested, but harness {} does not declare supportsReadOnlyOpen", spec.harness)));
        }
    }
    if let Some(model) = &spec.model && !catalogue.contains(&spec.harness, model) {
        return Err(RoleError::new(role_label(role), format!("Model {}/{} is not in its catalogue. Valid ids for {}: {}", spec.harness, model, spec.harness, display_ids(catalogue.valid_ids(&spec.harness)))));
    }
    let policy = outer.model_policy();
    if !model_allowed(&policy, spec.harness.as_str(), spec.model.as_deref()) {
        return Err(RoleError::new(role_label(role), model_refusal(&policy, spec.harness.as_str(), spec.model.as_deref(), Some("the selected role"))));
    }
    spec.brief = if selected {
        let mut parts = Vec::new();
        if role.is_some_and(|role| !role.prompt.trim().is_empty()) { parts.push(role.map_or("", |role| role.prompt.trim())); }
        if spec.access == Access::ReadOnly { parts.push(READ_ONLY_BRIEF); }
        parts.push(request.brief.trim());
        parts.join("\n\n")
    } else if spec.access == Access::ReadOnly { format!("{READ_ONLY_BRIEF}\n\n{}", request.brief.trim()) } else { request.brief.trim().to_string() };
    Ok(spec)
}
fn display_ids(mut ids: Vec<String>) -> String {
    if ids.is_empty() { return "(none)".into(); }
    ids.sort();
    if ids.len() > 32 { ids.truncate(32); ids.push("…".into()); }
    ids.join(", ")
}

/// A standalone helper for config-load validation and explicit direct-launch resolution.
pub fn resolve_role(role: &DelegationRole, request: LaunchRequest, outer: &OrchestrationLimits, catalogue: &(impl ModelCatalogue + ?Sized), caller: &LaunchSpec, supports_read_only: impl Fn(&HarnessId) -> bool) -> Result<LaunchSpec, RoleError> {
    resolve_or_direct(std::slice::from_ref(role), outer, request, catalogue, caller, &supports_read_only)
}

fn role_label(role: Option<&DelegationRole>) -> &str { role.map_or("direct", |role| role.id.as_str()) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_name_slugs_to_its_role_id() {
        assert_eq!(agent_slug("Rust reviewer"), "rust-reviewer");
        assert_eq!(agent_slug("  Explorer!! v2 "), "explorer-v2");
        assert_eq!(agent_slug("fixer"), "fixer");
        assert_eq!(agent_slug("日本"), "");
    }

    fn fixture() -> DelegationRole {
        RoleConfig { id: RoleId::parse("explorer").expect("id"), route: "Read-only inventories across many files.".into(), prompt: "Report facts and unknowns.".into(), access: Access::ReadOnly, isolation: Isolation::None, harness: Some(HarnessId::parse("pi").expect("harness")), model: Some("acme/good".into()), thinking_level: Some("low".into()), fallback_harness: None, limits: RoleLimits { max_per_task: Some(4), max_concurrent: Some(2), max_per_session: Some(12), max_depth: Some(1) } }
    }
    fn catalogue() -> Vec<ModelEntry> { vec![ModelEntry { harness: HarnessId::parse("pi").expect("pi"), id: "acme/good".into() }] }
    fn caller() -> LaunchSpec {
        LaunchSpec { role: RoleId::parse("general").expect("caller role"), brief: String::new(), harness: HarnessId::parse("pi").expect("pi"), model: Some("acme/good".into()), thinking_level: None, access: Access::Write, isolation: Isolation::None, fallback_harness: None }
    }

    #[test]
    fn role_yaml_shape_round_trips_against_the_phase_b_fixture() {
        let json = serde_json::json!({ "id": "explorer", "route": "Read-only lookups and inventories across many files.", "prompt": "Read only. Report concisely with file:line citations.", "access": "read-only", "isolation": "none", "harness": "pi", "model": "opencode-go/deepseek-v4.1-flash", "thinkingLevel": "low", "fallbackHarness": "claude", "maxPerTask": 6, "maxConcurrent": 3, "maxPerSession": 20, "maxDepth": 1 });
        let decoded: DelegationRole = serde_json::from_value(json.clone()).expect("role fixture");
        assert_eq!(serde_json::to_value(decoded).expect("encoded"), json);
    }

    #[test]
    fn role_refusals_happen_at_load_with_one_line_reasons() {
        let invalid = [
            ("bad model", DelegationRole { model: Some("garbled spaces".into()), ..fixture() }, "model"),
            ("depth", DelegationRole { limits: RoleLimits { max_depth: Some(3), ..fixture().limits }, ..fixture() }, "maxDepth"),
            ("global live", DelegationRole { limits: RoleLimits { max_concurrent: Some(13), ..fixture().limits }, ..fixture() }, "maxConcurrent"),
            ("graph launch outer cap", DelegationRole { limits: RoleLimits { max_per_task: Some(13), max_per_session: Some(32), ..fixture().limits }, ..fixture() }, "maxPerTask"),
            ("session", DelegationRole { limits: RoleLimits { max_per_session: Some(33), ..fixture().limits }, ..fixture() }, "maxPerSession"),
            ("zero", DelegationRole { limits: RoleLimits { max_concurrent: Some(0), ..fixture().limits }, ..fixture() }, "at least 1"),
        ];
        for (name, role, phrase) in invalid {
            let error = validate_role(&role, &OrchestrationLimits { max_tasks_per_chat: 32, ..Default::default() }).expect_err(name);
            assert!(error.to_string().contains(phrase), "{name}: {error}");
            assert!(!error.to_string().contains('\n'));
        }
        assert!(validate_roles(&[fixture(), fixture()], &OrchestrationLimits::default()).expect_err("duplicate").to_string().contains("already defined"));
    }

    #[test]
    fn outer_allowlist_wins_over_a_role() {
        let outer = OrchestrationLimits { allowed_models: Some(vec!["pi/acme/allowed/**".into()]), ..Default::default() };
        assert!(validate_role(&fixture(), &outer).expect_err("role outside allowlist").to_string().contains("Allowed alternatives: pi/acme/allowed/**"));
    }

    #[test]
    fn delegate_role_applies_the_brief_and_validates_the_catalogue() {
        let effective = DelegationRole { model: Some("acme/good".into()), ..fixture() };
        let roles = [effective];
        let outer = OrchestrationLimits::default();
        let models = catalogue();
        let caller = caller();
        let registry = RoleRegistry::new(&roles, &outer).expect("validate fixture");
        let spec = registry.resolve(LaunchRequest::role("Inventory ids.", &fixture()), &models, &caller, |_| true).expect("resolved launch");
        assert_eq!(spec.harness.as_str(), "pi");
        assert_eq!(spec.model.as_deref(), Some("acme/good"));
        assert_eq!(spec.access, Access::ReadOnly);
        assert_eq!(spec.brief, "Report facts and unknowns.\n\nReport in under ~300 lines; cite file:line; no edits.\n\nInventory ids.");
        let invalid = DelegationRole { model: Some("acme/missing".into()), ..fixture() };
        let invalid_roles = [invalid.clone()];
        let invalid_registry = RoleRegistry::new(&invalid_roles, &outer).expect("the config belongs to the caller, not the catalogue");
        let error = invalid_registry.resolve(LaunchRequest::role("Try a wrong model.", &invalid), &models, &caller, |_| true).expect_err("invalid model");
        assert_eq!(error.to_string(), "role explorer: Model pi/acme/missing is not in its catalogue. Valid ids for pi: acme/good");
    }

    #[test]
    fn unsupported_read_only_is_never_silently_writable() {
        let roles = [fixture()];
        let outer = OrchestrationLimits::default();
        let models = catalogue();
        let caller = caller();
        let registry = RoleRegistry::new(&roles, &outer).expect("validate");
        let error = registry.resolve(LaunchRequest::role("Read inventory.", &fixture()), &models, &caller, |_| false).expect_err("unsafe read-only");
        assert!(error.to_string().contains("does not declare supportsReadOnlyOpen"));
        let delegated = DelegationRole { fallback_harness: Some(HarnessId::parse("omp").expect("omp")), ..fixture() };
        let delegated_roles = [delegated.clone()];
        let registry = RoleRegistry::new(&delegated_roles, &outer).expect("validate");
        assert!(registry.resolve(LaunchRequest::role("No capability fallback.", &delegated), &models, &caller, |harness| harness.as_str() == "omp").is_err(), "a fallback cannot hide an available harness's missing read-only capability");
        let unavailable = LaunchRequest { primary_harness_available: false, ..LaunchRequest::role("Primary unavailable.", &delegated) };
        let result = registry.resolve(unavailable, &models, &caller, |_| true).expect("safe fallback on unavailability");
        assert_eq!(result.fallback_harness.as_ref().map(HarnessId::as_str), Some("omp"));
    }

    #[test]
    fn a_different_role_harness_uses_its_own_model_and_level_defaults() {
        let role = DelegationRole { harness: Some(HarnessId::parse("omp").expect("omp")), model: None, thinking_level: None, ..fixture() };
        let roles = [role.clone()];
        let outer = OrchestrationLimits::default();
        let registry = RoleRegistry::new(&roles, &outer).expect("valid config");
        let caller = caller();
        let spec = registry.resolve(LaunchRequest::role("Use the role's seat.", &role), &Vec::<ModelEntry>::new(), &caller, |_| true).expect("resolved");
        assert_eq!(spec.harness.as_str(), "omp");
        assert_eq!(spec.model, None);
        assert_eq!(spec.thinking_level, None);
    }

    #[test]
    fn direct_calls_inherit_or_select_a_valid_model_and_list_valid_ids() {
        let outer = OrchestrationLimits::default();
        let registry = RoleRegistry::new(&[], &outer).expect("empty registry");
        let mut request = LaunchRequest::role("Check without a role.", &fixture());
        request.role = None;
        let caller = caller();
        request.brief = "Check directly.".into();
        let models = catalogue();
        let spec = registry.resolve(request, &models, &caller, |_| true).expect("direct call");
        assert_eq!(spec.harness.as_str(), "pi");
        assert_eq!(spec.model.as_deref(), Some("acme/good"));
        let rejected = LaunchRequest { role: None, brief: "Unknown.".into(), harness: None, model: Some("acme/missing".into()), thinking_level: None, access: None, isolation: None, primary_harness_available: true, fallback_harness_available: true };
        let error = registry.resolve(rejected, &models, &caller, |_| true).expect_err("explicit unknown model");
        assert!(error.to_string().contains("Valid ids for pi: acme/good"), "{error}");
        request_none_override_is_left_out_of_execution();
    }

    #[test]
    fn a_role_is_only_a_label_until_the_config_names_roles() {
        let outer = OrchestrationLimits::default();
        let labelled = || LaunchRequest { role: Some(RoleId::parse("review").expect("label")), harness: Some(HarnessId::parse("pi").expect("pi")), brief: "Review only.".into(), ..LaunchRequest::role("", &fixture()) };
        let registry = RoleRegistry::new(&[], &outer).expect("empty registry");
        let spec = registry.resolve(labelled(), &catalogue(), &caller(), |_| true).expect("a label needs no config");
        assert_eq!((spec.brief.as_str(), spec.access, spec.model.as_deref()), ("Review only.", Access::Write, Some("acme/good")));
        let roles = [DelegationRole { model: Some("acme/good".into()), ..fixture() }];
        let registry = RoleRegistry::new(&roles, &outer).expect("one role");
        let spec = registry.resolve(labelled(), &catalogue(), &caller(), |_| true).expect("a label beside a harness stays a label");
        assert_eq!(spec.harness.as_str(), "pi");
        let typo = LaunchRequest { harness: None, ..labelled() };
        let error = registry.resolve(typo, &catalogue(), &caller(), |_| true).expect_err("a name nobody configured, alone");
        assert!(error.to_string().contains("Valid role ids: explorer"), "{error}");
    }

    #[test]
    fn saved_roles_leave_direct_delegation_working() {
        let outer = OrchestrationLimits::default();
        let roles = [DelegationRole { model: Some("acme/good".into()), ..fixture() }];
        let registry = RoleRegistry::new(&roles, &outer).expect("one role");
        let direct = LaunchRequest { role: None, brief: "Ask Codex.".into(), harness: Some(HarnessId::parse("codex").expect("codex")), model: Some("gpt-6-luna".into()), thinking_level: None, access: None, isolation: None, primary_harness_available: true, fallback_harness_available: true };
        let models = vec![ModelEntry { harness: HarnessId::parse("codex").expect("codex"), id: "gpt-6-luna".into() }];
        let spec = registry.resolve(direct, &models, &caller(), |_| true).expect("direct beside a role");
        assert_eq!((spec.harness.as_str(), spec.model.as_deref()), ("codex", Some("gpt-6-luna")));
        // A Codex key has no provider slash; a role may still name it.
        validate_role(&DelegationRole { harness: Some(HarnessId::parse("codex").expect("codex")), model: Some("gpt-6.3-astra".into()), ..fixture() }, &outer).expect("bare model key");
        assert!(validate_role(&DelegationRole { model: Some("two words".into()), ..fixture() }, &outer).is_err());
    }

    fn request_none_override_is_left_out_of_execution() {
        let role = fixture();
        let mut request = LaunchRequest::role("No contradictory fields.", &role);
        request.access = Some(Access::Write);
        assert!(resolve_role(&role, request, &OrchestrationLimits::default(), &catalogue(), &caller(), |_| true).is_err());
    }
}
