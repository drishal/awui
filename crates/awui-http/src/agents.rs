//! Agents: the one concept Team bots, room seats, delegation roles and start-a-chat presets share. The record is
//! the board's bot (`boards::BotRecord` with its `AgentDelegation` fields); this module reads it as a delegation
//! role, and folds the older stores (config.yml's `orchestration.roles` and `agent_profiles`, the state folder's
//! `agent-presets.json`) into it once. config.yml itself is never rewritten: what was folded in is remembered in
//! the board's `agents-imported.json` (`role:<id>`, `profile:<name>`, `preset:<name>`), so a deleted agent stays
//! deleted and a role added to config.yml later is folded in at the next start.
use std::collections::BTreeSet;

use awui_orchestrate::roles::{agent_slug, DelegationRole, RoleLimits, RoleRegistry};
use awui_orchestrate::limits::OrchestrationLimits;
use awui_orchestrate::{Access, HarnessId, Isolation, RoleId};
use serde_json::{json, Map, Value};

use crate::boards::{Board, BotRecord};

/// One agent as a delegation role, or None when its name has no slug or its harness id is not one.
pub fn role_of(bot: &BotRecord) -> Option<DelegationRole> {
    let id = RoleId::parse(agent_slug(&bot.name)).ok()?;
    let agent = &bot.agent;
    let own = !agent.follow_caller.unwrap_or(false);
    let route = [agent.route.as_deref(), Some(bot.role.as_str())].into_iter().flatten().map(str::trim).find(|text| !text.is_empty()).unwrap_or(bot.name.as_str());
    Some(DelegationRole {
        id,
        route: route.to_string(),
        prompt: bot.instructions.clone(),
        access: if agent.access.as_deref() == Some("read-only") { Access::ReadOnly } else { Access::Write },
        isolation: if agent.isolation.as_deref() == Some("worktree") { Isolation::Worktree } else { Isolation::None },
        harness: if own { Some(HarnessId::parse(&bot.harness_id).ok()?) } else { None },
        model: bot.model.clone().filter(|_| own),
        thinking_level: bot.thinking_level.clone().filter(|_| own),
        fallback_harness: agent.fallback_harness.as_deref().and_then(|id| HarnessId::parse(id).ok()),
        limits: RoleLimits { max_per_task: agent.max_per_task, max_concurrent: agent.max_concurrent, max_per_session: agent.max_per_session, max_depth: agent.max_depth },
    })
}

/// Whether a delegating chat in this project (its workspace id) is offered the agent: one naming no projects is offered everywhere.
pub fn offered_in(bot: &BotRecord, workspace_id: &str) -> bool {
    bot.agent.projects.as_ref().is_none_or(|ids| ids.iter().any(|id| id == workspace_id))
}

/// The roles delegation offers: every agent the limits accept (the first of a slug wins; one that breaks a cap is
/// left out rather than refusing every delegation), then the config.yml roles not yet folded in and not shadowed.
pub fn roles(bots: &[BotRecord], legacy: Vec<DelegationRole>, imported: &BTreeSet<String>, limits: &OrchestrationLimits, read_only_harness: impl Fn(&str) -> bool) -> Vec<DelegationRole> {
    let mut out: Vec<DelegationRole> = Vec::new();
    for bot in bots.iter().filter(|bot| !read_only_harness(&bot.harness_id)) {
        let Some(role) = role_of(bot) else { continue };
        if out.iter().any(|seen| seen.id == role.id) || RoleRegistry::new(std::slice::from_ref(&role), limits).is_err() { continue; }
        out.push(role);
    }
    for role in legacy {
        if imported.contains(&format!("role:{}", role.id)) || out.iter().any(|seen| seen.id == role.id) { continue; }
        out.push(role);
    }
    out
}

/// A create body for an agent from one of the older stores.
fn body(fields: &[(&str, Value)]) -> Map<String, Value> {
    fields.iter().filter(|(_, value)| !value.is_null()).map(|(key, value)| (key.to_string(), value.clone())).collect()
}

/// Fold config.yml's roles and shared profiles and the saved presets into agents, once each. `start_harness` seats
/// a role that named no harness (it follows the delegating chat's harness, as it did). Returns the names added.
pub fn import_legacy(board: &Board, roles: &[DelegationRole], profiles: &[awui_core::user_config::AgentProfile], presets: &[Value], start_harness: &str) -> Vec<String> {
    let mut imported = board.imported_agents();
    let before = imported.len();
    let mut added = Vec::new();
    let mut take = |key: String, name: &str, harness: &str, fields: Map<String, Value>, imported: &mut BTreeSet<String>| {
        if imported.contains(&key) { return; }
        let slug = agent_slug(name);
        if !board.bots().iter().any(|bot| agent_slug(&bot.name) == slug) {
            match board.create_bot(name, harness, &fields) {
                Ok(_) => added.push(name.to_string()),
                Err(error) => { eprintln!("awui agents: {name} was not folded in: {}", error.message); return; }
            }
        }
        imported.insert(key);
    };
    for role in roles {
        let mut name = role.id.to_string();
        if let Some(first) = name.get(..1) { name = first.to_uppercase() + &name[1..]; }
        let limits = &role.limits;
        let fields = body(&[
            ("model", json!(role.model)), ("thinkingLevel", json!(role.thinking_level)), ("instructions", json!(role.prompt)),
            ("route", json!(role.route)), ("access", json!(if role.access == Access::ReadOnly { "read-only" } else { "write" })),
            ("isolation", json!(if role.isolation == Isolation::Worktree { "worktree" } else { "none" })),
            ("followCaller", json!(role.harness.is_none())), ("fallbackHarness", json!(role.fallback_harness)),
            ("maxPerTask", json!(limits.max_per_task)), ("maxConcurrent", json!(limits.max_concurrent)), ("maxPerSession", json!(limits.max_per_session)), ("maxDepth", json!(limits.max_depth)),
        ]);
        take(format!("role:{}", role.id), &name, role.harness.as_ref().map_or(start_harness, HarnessId::as_str), fields, &mut imported);
    }
    for profile in profiles {
        let fields = body(&[("model", json!(profile.model)), ("thinkingLevel", json!(profile.thinking)), ("permissionMode", json!(profile.permission_mode)), ("route", json!(profile.note))]);
        take(format!("profile:{}", profile.name), &profile.name, &profile.harness, fields, &mut imported);
    }
    for preset in presets {
        let (Some(name), Some(harness)) = (preset["name"].as_str(), preset["harnessId"].as_str()) else { continue };
        let fields = body(&[("model", preset["model"].clone()), ("thinkingLevel", preset["thinkingLevel"].clone()), ("permissionMode", preset["permissionMode"].clone())]);
        take(format!("preset:{name}"), name, harness, fields, &mut imported);
    }
    if imported.len() != before && let Err(error) = board.mark_imported(&imported) { eprintln!("awui agents: {}", error.message); }
    added
}

/// Tern's presets (`/api/presets`) are agents that are only a seat: no instructions, no route, in no room. The first
/// twelve of them are the view, as many as Tern keeps, so a list Tern writes back can only ever drop what it was shown.
pub const PRESET_VIEW: usize = 12;

fn bare(bot: &BotRecord, seated: &BTreeSet<String>) -> bool {
    bot.instructions.trim().is_empty() && bot.agent.route.as_deref().is_none_or(|route| route.trim().is_empty()) && !seated.contains(&bot.id)
}

fn seated(board: &Board) -> BTreeSet<String> { board.rooms().iter().flat_map(|room| room.members.iter().map(|member| member.bot_id.clone())).collect() }

/// The presets as Tern reads them.
pub fn presets(board: &Board) -> Vec<Value> {
    let seated = seated(board);
    board.bots().iter().filter(|bot| bare(bot, &seated)).take(PRESET_VIEW).map(|bot| {
        let mut preset = json!({ "name": bot.name, "harnessId": bot.harness_id });
        for (key, value) in [("model", &bot.model), ("thinkingLevel", &bot.thinking_level), ("permissionMode", &bot.permission_mode)] {
            if let Some(value) = value { preset[key] = json!(value); }
        }
        preset
    }).collect()
}

/// Tern's whole list, written as agents: each name is created or brought up to date (a bare agent may change harness,
/// as a preset could; any other agent keeps its own), and a preset that was in the view and is gone is deleted.
pub fn replace_presets(board: &Board, list: &[Value]) -> Result<Vec<Value>, crate::boards::BoardError> {
    let seated = seated(board);
    let view: Vec<BotRecord> = board.bots().into_iter().filter(|bot| bare(bot, &seated)).take(PRESET_VIEW).collect();
    for preset in list {
        let (Some(name), Some(harness)) = (preset["name"].as_str(), preset["harnessId"].as_str()) else { continue };
        let seat = Map::from_iter(["model", "thinkingLevel", "permissionMode"].map(|key| (key.to_string(), preset.get(key).cloned().unwrap_or(Value::Null))));
        match board.bots().into_iter().find(|bot| bot.name.eq_ignore_ascii_case(name)) {
            Some(bot) if bot.harness_id == harness => { board.patch_bot(&bot.id, &seat)?; }
            Some(bot) if view.iter().any(|shown| shown.id == bot.id) => { board.delete_bot(&bot.id)?; board.create_bot(name, harness, &seat)?; }
            Some(_) => {}
            None => { board.create_bot(name, harness, &seat)?; }
        }
    }
    for gone in view.iter().filter(|shown| !list.iter().any(|preset| preset["name"].as_str().is_some_and(|name| name.eq_ignore_ascii_case(&shown.name)))) {
        board.delete_bot(&gone.id)?;
    }
    Ok(presets(board))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_naming_projects_is_offered_only_there_and_bad_ids_are_refused() {
        let board = Board::open(None);
        let everywhere = board.create_bot("Scout", "fake", &Map::new()).unwrap();
        let scoped = board.create_bot("Fixer", "fake", json!({"projects": ["here"]}).as_object().unwrap()).unwrap();
        assert!(offered_in(&everywhere, "anywhere"));
        assert!(offered_in(&scoped, "here") && !offered_in(&scoped, "there"));
        assert!(board.create_bot("Bad", "fake", json!({"projects": [""]}).as_object().unwrap()).is_err());
        assert!(board.create_bot("Bad", "fake", json!({"projects": "here"}).as_object().unwrap()).is_err());
        // An empty list clears the scope rather than offering it nowhere.
        let cleared = board.create_bot("Oracle", "fake", json!({"projects": []}).as_object().unwrap()).unwrap();
        assert_eq!(cleared.agent.projects, None);
    }

    fn role(id: &str, harness: Option<&str>) -> DelegationRole {
        serde_json::from_value(json!({ "id": id, "route": format!("Use {id}"), "prompt": "Cite lines.", "access": "read-only", "harness": harness, "maxConcurrent": 2 })).unwrap()
    }

    #[test]
    fn config_roles_profiles_and_presets_become_agents_once_and_read_back_as_the_same_roles() {
        let board = Board::open(None);
        let profile = awui_core::user_config::AgentProfile { name: "Reviewer".into(), harness: "claude".into(), model: Some("haiku".into()), thinking: None, permission_mode: None, note: Some("Second opinions".into()) };
        let presets = [json!({ "name": "Quick", "harnessId": "pi", "model": "acme/flash" })];
        let added = import_legacy(&board, &[role("explorer", None), role("oracle", Some("codex"))], &[profile.clone()], &presets, "pi");
        assert_eq!(added, ["Explorer", "Oracle", "Reviewer", "Quick"]);
        let explorer = board.bots().into_iter().find(|bot| bot.name == "Explorer").unwrap();
        assert_eq!((explorer.harness_id.as_str(), explorer.agent.follow_caller), ("pi", Some(true)));
        let limits = OrchestrationLimits::default();
        let roles = roles(&board.bots(), vec![role("explorer", None)], &board.imported_agents(), &limits, |_| false);
        let explorer = roles.iter().find(|role| role.id.as_str() == "explorer").unwrap();
        assert_eq!((explorer.harness.clone(), explorer.access, explorer.limits.max_concurrent, explorer.prompt.as_str()), (None, Access::ReadOnly, Some(2), "Cite lines."));
        let oracle = roles.iter().find(|role| role.id.as_str() == "oracle").unwrap();
        assert_eq!(oracle.harness.as_ref().map(HarnessId::as_str), Some("codex"));
        assert_eq!(roles.iter().find(|role| role.id.as_str() == "reviewer").map(|role| role.route.as_str()), Some("Second opinions"));
        // Nothing is folded in twice, and the in-memory board keeps no marker, so the shadowed config role is not listed twice either.
        assert!(import_legacy(&board, &[role("explorer", None)], &[profile], &presets, "pi").is_empty());
        assert_eq!(roles.iter().filter(|role| role.id.as_str() == "explorer").count(), 1);
    }

    #[test]
    fn presets_are_bare_agents_and_a_preset_list_never_drops_an_agent_it_was_not_shown() {
        let board = Board::open(None);
        board.create_bot("Atlas", "claude", &body(&[("instructions", json!("Review."))])).unwrap();
        board.create_bot("Quick", "pi", &body(&[("model", json!("acme/flash"))])).unwrap();
        assert_eq!(presets(&board), [json!({ "name": "Quick", "harnessId": "pi", "model": "acme/flash" })]);
        let after = replace_presets(&board, &[json!({ "name": "Deep", "harnessId": "codex", "thinkingLevel": "high" }), json!({ "name": "atlas", "harnessId": "codex" })]).unwrap();
        assert_eq!(after, [json!({ "name": "Deep", "harnessId": "codex", "thinkingLevel": "high" })], "Quick was dropped; Atlas is more than a seat");
        let atlas = board.bots().into_iter().find(|bot| bot.name == "Atlas").unwrap();
        assert_eq!((atlas.harness_id.as_str(), atlas.instructions.as_str()), ("claude", "Review."));
    }

    #[test]
    fn a_folded_in_role_that_was_deleted_stays_deleted() {
        let dir = std::env::temp_dir().join(format!("awui-agents-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let board = Board::open(Some(dir.join("boards.json")));
        import_legacy(&board, &[role("explorer", None)], &[], &[], "pi");
        let id = board.bots()[0].id.clone();
        board.delete_bot(&id).unwrap();
        assert!(import_legacy(&board, &[role("explorer", None)], &[], &[], "pi").is_empty());
        let roles = roles(&board.bots(), vec![role("explorer", None)], &board.imported_agents(), &OrchestrationLimits::default(), |_| false);
        assert!(roles.is_empty(), "{roles:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
