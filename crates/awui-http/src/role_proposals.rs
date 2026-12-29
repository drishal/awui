//! `role_propose`: a chat's agent asks to save, change or remove an agent's delegation role (or add the starters), the
//! person answers one card, and only that answer writes the agent (`agents.rs`: a role is an agent, the Team bot record).
//! The change is checked by the role validator when asked and applied to the agents as they are when the person answers,
//! so an edit made in Settings or Team meanwhile is never lost. A card still waiting is kept in the state folder
//! (`orchestration/role-proposals.json`) and raised again when its session reopens, so a restart does not lose it.
//! Only a chat the person started may ask: a delegated child, a bot's or room's chat, or a hidden one is refused, so a
//! worker's output cannot install standing instructions without the person seeing the card in their own chat.
//! Two things ride along. A role with `scope: "chat"` is made at once, with no card: it is offered to that chat alone
//! (`orchestration/chat-roles.json`), and grants nothing a direct `delegate_task` does not. A recipe (`plan_workers`
//! action `recipe`) is asked for on the same card, since every later chat may draft from it.
use std::{collections::HashMap, path::PathBuf, sync::Arc};

use awui_harness::chats::Chat;
use crate::shelf::Shelf;
use awui_orchestrate::{recipes::Recipe, lifecycle::OrchestrationError, limits::OrchestrationLimits, roles::{DelegationRole, ModelCatalogue}, targets::Targets, tools::ToolOutput, HarnessId};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use tokio::sync::{Mutex, Notify};

/// A role card's request id. awui mints it, so the answer route can tell it from a question the harness asked.
pub const PREFIX: &str = "role-";
const MAX_WAIT_MS: u64 = 300_000;
/// Waiting cards kept across a restart; the oldest go first past it.
const MAX_KEPT: usize = 32;
/// Roles kept for chats alone: a handful for each, and the oldest go first past the total.
const MAX_CHAT_ROLES: usize = 8;
const MAX_ALL_CHAT_ROLES: usize = 200;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "lowercase")]
enum Change { Save { id: String, fields: Map<String, Value> }, Remove(String), Starters, Recipe(Recipe) }

/// A role made for one chat, found again by its session after a restart.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChatRole { chat_id: String, session_id: Option<String>, role: Value }
impl ChatRole {
    fn of(&self, chat: &str, session: Option<&str>) -> bool { self.chat_id == chat || (session.is_some() && self.session_id.as_deref() == session) }
}

#[derive(Clone, Debug, PartialEq)]
enum Outcome { Pending, Done(String), Declined, Failed(String) }

/// What a waiting card needs to be raised again and answered after a restart: its chat by session, the change, the card.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Card { chat_id: String, session_id: Option<String>, harness: String, change: Change, title: String, message: String, options: Vec<String>, created_at: i64 }

struct Proposal { card: Card, outcome: Outcome }

impl Proposal {
    fn owned_by(&self, chat: &Chat) -> bool { self.card.chat_id == chat.chat_id || (self.card.session_id.is_some() && self.card.session_id == chat.session_id()) }
}

#[derive(Clone, Default)]
pub struct RoleProposals { proposals: Arc<Mutex<HashMap<String, Proposal>>>, wake: Arc<Notify>, file: Option<PathBuf>, chat_roles: Arc<std::sync::Mutex<Vec<ChatRole>>> }

fn error(code: &str, message: impl Into<String>) -> OrchestrationError { OrchestrationError::new(code, message.into()) }
fn now() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.as_millis() as i64) }

/// The roles as the Settings writer takes them: unset fields left out rather than written as null.
pub fn roles_document(roles: &[DelegationRole]) -> Vec<Value> {
    roles.iter().filter_map(|role| serde_json::to_value(role).ok()).map(|mut role| {
        if let Some(fields) = role.as_object_mut() { fields.retain(|key, value| !value.is_null() && !(key == "prompt" && value == "")); }
        role
    }).collect()
}

fn change_of(arguments: &Value) -> Result<Change, OrchestrationError> {
    let action = arguments.get("action").and_then(Value::as_str).unwrap_or("save");
    if action == "starters" { return Ok(Change::Starters) }
    let id = arguments.get("id").and_then(Value::as_str).map(str::trim).filter(|id| !id.is_empty()).ok_or_else(|| error("invalid_request", "id is required"))?.to_string();
    match action {
        "remove" => Ok(Change::Remove(id)),
        "save" => {
            let mut fields = Map::new();
            for key in ["route", "prompt", "harness", "model", "thinkingLevel", "access", "isolation"] {
                if let Some(value) = arguments.get(key).filter(|value| !value.is_null()) {
                    let text = value.as_str().ok_or_else(|| error("invalid_request", format!("{key} must be a string")))?.trim();
                    fields.insert(key.into(), if text.is_empty() { Value::Null } else { Value::String(text.into()) });
                }
            }
            Ok(Change::Save { id, fields })
        }
        other => Err(error("invalid_request", format!("action must be save, remove or starters, not {other}"))),
    }
}

/// The roles after one change, checked by the Settings schema and the execution validator.
fn apply(change: &Change, mut roles: Vec<Value>, limits: &OrchestrationLimits) -> Result<Vec<Value>, String> {
    let at = |roles: &[Value], id: &str| roles.iter().position(|role| role["id"] == id);
    match change {
        Change::Save { id, fields } => {
            let role = match at(&roles, id) {
                Some(index) => &mut roles[index],
                None => {
                    if fields.get("route").is_none_or(Value::is_null) { return Err(format!("{id} is a new role, so it needs a route: when to use it")) }
                    roles.push(json!({ "id": id, "access": "read-only", "isolation": "none" }));
                    roles.last_mut().expect("pushed")
                }
            };
            let entry = role.as_object_mut().expect("a role is an object");
            // A new harness makes the old model meaningless: it belonged to the other catalogue.
            if fields.contains_key("harness") && !fields.contains_key("model") { entry.remove("model"); }
            for (key, value) in fields {
                if value.is_null() { entry.remove(key); } else { entry.insert(key.clone(), value.clone()); }
            }
        }
        Change::Remove(id) => { let index = at(&roles, id).ok_or_else(|| format!("there is no role called {id}"))?; roles.remove(index); }
        Change::Starters => {
            let missing = awui_api::starter_roles().into_iter().filter(|starter| at(&roles, &starter.id).is_none()).collect::<Vec<_>>();
            if missing.is_empty() { return Err("explorer, oracle, designer and fixer are all saved already".into()) }
            roles.extend(missing.iter().filter_map(|role| serde_json::to_value(role).ok()));
        }
        Change::Recipe(_) => return Err("a recipe is not a role".into()),
    }
    let roles = awui_api::delegation_roles_patch(&Value::Array(roles))?;
    let parsed = serde_json::from_value::<Vec<DelegationRole>>(Value::Array(roles.clone())).map_err(|error| error.to_string())?;
    awui_orchestrate::roles::validate_roles(&parsed, limits).map_err(|error| error.to_string())?;
    Ok(roles)
}

/// An agent's name for a role id: `rust-reviewer` is "Rust reviewer", whose slug is the id again.
fn agent_name(id: &str) -> String {
    let words = id.replace('-', " ");
    let mut chars = words.chars();
    chars.next().map_or(String::new(), |first| first.to_uppercase().chain(chars).collect())
}

/// Write one role (as `apply` left it) to its agent: patch the agent of that slug, or create one. A role without a
/// harness follows the delegating chat's harness and is seated on the asking chat's. An agent keeps its harness.
fn upsert(board: &crate::boards::Board, role: &Value, caller_harness: &str) -> Result<(), String> {
    let id = role["id"].as_str().unwrap_or_default();
    let harness = role["harness"].as_str();
    let text = |key: &str| role.get(key).cloned().unwrap_or(Value::Null);
    let patch = Map::from_iter([
        ("route".to_string(), text("route")), ("instructions".to_string(), json!(role["prompt"].as_str().unwrap_or(""))),
        ("model".to_string(), text("model")), ("thinkingLevel".to_string(), text("thinkingLevel")),
        ("access".to_string(), json!(role["access"].as_str().unwrap_or("read-only"))), ("isolation".to_string(), json!(role["isolation"].as_str().unwrap_or("none"))),
        ("followCaller".to_string(), json!(harness.is_none())),
    ]);
    match board.bots().into_iter().find(|bot| awui_orchestrate::roles::agent_slug(&bot.name) == id) {
        Some(bot) => {
            if let Some(harness) = harness && harness != bot.harness_id { return Err(format!("{} runs on {}, and an agent keeps its harness; propose a new name for one on {harness}", bot.name, bot.harness_id)) }
            board.assert_bot_idle(&bot.id).and_then(|_| board.patch_bot(&bot.id, &patch)).map(|_| ()).map_err(|error| error.message)
        }
        None => board.create_bot(&agent_name(id), harness.unwrap_or(caller_harness), &patch).map(|_| ()).map_err(|error| error.message),
    }
}

/// Carry out an approved change on the agents.
fn write(change: &Change, after: &[Value], board: &crate::boards::Board, caller_harness: &str) -> Result<(), String> {
    let role = |id: &str| after.iter().find(|role| role["id"] == id);
    match change {
        Change::Save { id, .. } => upsert(board, role(id).ok_or("the role vanished")?, caller_harness),
        Change::Remove(id) => match board.bots().into_iter().find(|bot| awui_orchestrate::roles::agent_slug(&bot.name) == *id) {
            Some(bot) => board.delete_bot(&bot.id).map_err(|error| error.message),
            None => Err(format!("{id} is a config.yml role that is not an agent; remove it there")),
        },
        Change::Starters => {
            for starter in awui_api::starter_roles() {
                if let Some(role) = role(starter.id.as_str()) && !board.bots().iter().any(|bot| awui_orchestrate::roles::agent_slug(&bot.name) == starter.id.as_str()) { upsert(board, role, caller_harness)?; }
            }
            Ok(())
        }
        Change::Recipe(_) => Err("a recipe is not a role".into()),
    }
}

/// One role in the words Settings uses, every instruction shown in full.
fn line(role: &Value) -> String {
    let target = match (role["harness"].as_str(), role["model"].as_str()) {
        (Some(harness), Some(model)) => format!("{harness} · {model}"),
        (Some(harness), None) => format!("{harness} · its default model"),
        _ => "the delegating chat's own harness".into(),
    };
    let access = if role["access"] == "write" { if role["isolation"] == "worktree" { "writes in its own worktree" } else { "writes" } } else { "read-only" };
    let prompt = role["prompt"].as_str().map_or(String::new(), |prompt| format!("\nInstructions: {prompt}"));
    format!("{}: {target}, {access}\nWhen: {}{prompt}", role["id"].as_str().unwrap_or(""), role["route"].as_str().unwrap_or(""))
}

/// What the card says: its title, the change, and the answers.
fn card(change: &Change, before: &[Value], after: &[Value]) -> (String, String, Vec<String>) {
    match change {
        Change::Recipe(recipe) => {
            let steps = recipe.tasks.iter().enumerate().map(|(at, task)| {
                let who = task.role.as_deref().or(task.harness.as_deref()).map_or(String::new(), |who| format!(" · {who}"));
                let after = if task.depends_on.is_empty() { String::new() } else { format!(" · after {}", task.depends_on.join(", ")) };
                format!("{}. {}{who}{after}\n{}", at + 1, task.title.as_deref().unwrap_or(&task.id), task.prompt)
            }).collect::<Vec<_>>();
            (format!("Save the {} recipe?", recipe.title), format!("Any chat's agent can draft this plan again; drafting starts nothing.\n\n{}", steps.join("\n\n")), vec!["Save".into(), "Decline".into()])
        }
        Change::Save { id, .. } => {
            let role = after.iter().find(|role| role["id"] == id.as_str()).cloned().unwrap_or(Value::Null);
            (format!("Save the {id} role?"), line(&role), vec!["Save".into(), "Decline".into()])
        }
        Change::Remove(id) => (format!("Remove the {id} role?"), "Delegations already running keep going; new ones can no longer pick it.".into(), vec!["Remove".into(), "Decline".into()]),
        Change::Starters => {
            let added = after.iter().filter(|role| !before.iter().any(|old| old["id"] == role["id"])).map(line).collect::<Vec<_>>();
            ("Add the starter roles?".into(), added.join("\n\n"), vec!["Add".into(), "Decline".into()])
        }
    }
}

impl RoleProposals {
    /// The proposals kept in `file`, every one still waiting. A missing or unreadable file starts empty.
    pub fn open(file: PathBuf) -> Self {
        let kept: HashMap<String, Card> = std::fs::read_to_string(&file).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
        let proposals = kept.into_iter().map(|(id, card)| (id, Proposal { card, outcome: Outcome::Pending })).collect();
        let chat_roles = std::fs::read_to_string(file.with_file_name("chat-roles.json")).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
        Self { proposals: Arc::new(Mutex::new(proposals)), wake: Arc::default(), file: Some(file), chat_roles: Arc::new(std::sync::Mutex::new(chat_roles)) }
    }

    /// The roles made for this chat alone.
    pub fn of_chat(&self, chat: &str, session: Option<&str>) -> Vec<DelegationRole> { self.chat_documents(chat, session).into_iter().filter_map(|role| serde_json::from_value(role).ok()).collect() }
    fn chat_documents(&self, chat: &str, session: Option<&str>) -> Vec<Value> {
        let mut held = self.chat_roles.lock().unwrap_or_else(|error| error.into_inner());
        // The harness names its session after the first turn began; the file must carry it or a restart loses the role.
        let mut named = false;
        for row in held.iter_mut().filter(|row| row.chat_id == chat && row.session_id.is_none() && session.is_some()) { row.session_id = session.map(str::to_string); named = true; }
        if named && let Err(problem) = self.keep_chat_roles(&held) { eprintln!("awui chat roles: {problem}"); }
        held.iter().filter(|row| row.of(chat, session)).map(|row| row.role.clone()).collect()
    }
    fn keep_chat_roles(&self, rows: &[ChatRole]) -> std::io::Result<()> { self.file.as_ref().map_or(Ok(()), |file| awui_core::state::write_json_sync(&file.with_file_name("chat-roles.json"), rows)) }
    /// This chat's roles after a change to them.
    fn set_chat_roles(&self, chat: &Chat, roles: Vec<Value>) -> Result<(), String> {
        let session = chat.session_id();
        let mut held = self.chat_roles.lock().unwrap_or_else(|error| error.into_inner());
        let mut next: Vec<ChatRole> = held.iter().filter(|row| !row.of(&chat.chat_id, session.as_deref())).cloned().collect();
        next.extend(roles.into_iter().map(|role| ChatRole { chat_id: chat.chat_id.clone(), session_id: session.clone(), role }));
        if next.len() > MAX_ALL_CHAT_ROLES { next.drain(..next.len() - MAX_ALL_CHAT_ROLES); }
        self.keep_chat_roles(&next).map_err(|error| error.to_string())?;
        *held = next;
        Ok(())
    }

    /// Write the waiting cards, newest `MAX_KEPT`; answered ones live only until their tool call hears the outcome.
    fn keep(&self, proposals: &HashMap<String, Proposal>) {
        let Some(file) = &self.file else { return };
        let mut waiting: Vec<(&String, &Card)> = proposals.iter().filter(|(_, proposal)| proposal.outcome == Outcome::Pending).map(|(id, proposal)| (id, &proposal.card)).collect();
        waiting.sort_by_key(|(_, card)| std::cmp::Reverse(card.created_at));
        let kept: HashMap<&String, &Card> = waiting.into_iter().take(MAX_KEPT).collect();
        if let Err(problem) = awui_core::state::write_json_sync(file, &kept) { eprintln!("awui role proposals: {problem}"); }
    }

    /// Raise again the cards still waiting on this chat's session, after a restart or a reopen.
    pub async fn restore(&self, chat: &Arc<Chat>) {
        let mut proposals = self.proposals.lock().await;
        for (id, proposal) in proposals.iter_mut().filter(|(_, proposal)| proposal.outcome == Outcome::Pending) {
            if !proposal.owned_by(chat) || chat.pending_requests().iter().any(|request| request["id"] == id.as_str()) { continue }
            proposal.card.chat_id = chat.chat_id.clone();
            let card = &proposal.card;
            chat.publish_orchestration_event(awui_harness::types::HarnessEvent::Request(awui_harness::types::InteractionRequest { id: id.clone(), kind: "select".into(), title: card.title.clone(), message: Some(card.message.clone()), options: Some(card.options.clone()), option_details: None, secret: None, created_at: card.created_at }));
        }
    }

    /// Check the change now (so the agent hears a refusal at once), raise the card, and wait for the person's answer.
    pub async fn propose(&self, chat: Arc<Chat>, arguments: Value, roles: &[DelegationRole], limits: &OrchestrationLimits, targets: &Targets, depth: u32) -> Result<ToolOutput, OrchestrationError> {
        if depth > 0 || chat.lineage().is_some() || chat.bot_identity().is_some() || chat.is_hidden() {
            return Err(error("not_top_level", "Only a chat the person started can propose a role; report the role you would want instead"));
        }
        let mut change = change_of(&arguments)?;
        let for_chat = match arguments.get("scope").and_then(Value::as_str) { None | Some("everywhere") => false, Some("chat") => true, Some(other) => return Err(error("invalid_request", format!("scope must be chat or everywhere, not {other}"))) };
        if let Change::Save { fields, .. } = &change {
            let harness = fields.get("harness").and_then(Value::as_str);
            if let Some(harness) = harness && targets.harness(harness).is_none() { return Err(error("unknown_harness", format!("No harness called {harness}. Call list_profiles for harness ids."))) }
            if let Some(model) = fields.get("model").and_then(Value::as_str) {
                let harness = harness.ok_or_else(|| error("invalid_request", "Name the harness the model belongs to"))?;
                let id = HarnessId::parse(harness).map_err(|problem| error("invalid_request", problem.to_string()))?;
                if !targets.contains(&id, model) { return Err(error("unknown_model", format!("{harness} has no model {model}. Call list_profiles with harness {harness} for its keys."))) }
            }
        }
        let before = roles_document(roles);
        let chat_only = self.chat_documents(&chat.chat_id, chat.session_id().as_deref());
        let own = |id: &str| chat_only.iter().find(|role| role["id"] == id).filter(|_| !before.iter().any(|role| role["id"] == id));
        // A role of this chat alone comes and goes without a card; only one meant for every chat is the person's to approve.
        let removes_own = matches!(&change, Change::Remove(id) if own(id).is_some());
        if for_chat || removes_own {
            if let Change::Save { id, .. } | Change::Remove(id) = &change && before.iter().any(|role| role["id"] == id.as_str()) { return Err(error("invalid_role", format!("{id} is a saved agent already; use another id for this chat's own, or leave scope out to change the saved one"))) }
            if change == Change::Starters { return Err(error("invalid_request", "The starters are saved for every chat; leave scope out")) }
            let after = apply(&change, chat_only.clone(), limits).map_err(|reason| error("invalid_role", reason))?;
            if after.len() > MAX_CHAT_ROLES { return Err(error("invalid_role", format!("A chat keeps at most {MAX_CHAT_ROLES} roles of its own; remove one first"))) }
            let text = match &change {
                Change::Save { id, .. } => format!("Made the {id} role for this chat only.\n{}\ndelegate_task with role {id} runs it. If the person wants it kept, call role_propose with id {id} and no scope.", after.iter().find(|role| role["id"] == id.as_str()).map(line).unwrap_or_default()),
                Change::Remove(id) => format!("Took the {id} role out of this chat."),
                _ => String::new(),
            };
            self.set_chat_roles(&chat, after).map_err(|reason| error("store_failed", reason))?;
            return Ok(ToolOutput { text, data: json!({ "state": if removes_own { "removed" } else { "chat" } }), truncated: false });
        }
        // Keeping one of the chat's own roles: what it says already, then what this call changes.
        if let Change::Save { id, fields } = &mut change && let Some(role) = own(id).and_then(Value::as_object) {
            let mut whole: Map<String, Value> = role.iter().filter(|(key, _)| *key != "id").map(|(key, value)| (key.clone(), value.clone())).collect();
            if fields.contains_key("harness") && !fields.contains_key("model") { whole.remove("model"); }
            whole.extend(std::mem::take(fields));
            *fields = whole;
        }
        let after = apply(&change, before.clone(), limits).map_err(|reason| error("invalid_role", reason))?;
        self.ask(chat, change, &before, &after, &arguments).await
    }

    /// Ask to keep a worker plan as a recipe, on the same card a role is asked for on.
    pub async fn propose_recipe(&self, chat: Arc<Chat>, arguments: Value, depth: u32, recipes: &Shelf<Recipe>) -> Result<ToolOutput, OrchestrationError> {
        if depth > 0 || chat.lineage().is_some() || chat.bot_identity().is_some() || chat.is_hidden() { return Err(error("not_top_level", "Only a chat the person started can propose a recipe")); }
        let tasks = serde_json::from_value(arguments.get("tasks").cloned().unwrap_or(Value::Null)).map_err(|problem| error("invalid_request", format!("tasks: {problem}")))?;
        let recipe = Recipe::new(arguments.get("title").and_then(Value::as_str).unwrap_or(""), tasks, arguments.get("maxParallel").and_then(Value::as_u64).unwrap_or(1) as usize).map_err(|problem| error(problem.code, problem.message))?;
        if recipes.list().len() >= crate::shelf::MAX_KEPT && !recipes.list().iter().any(|kept| kept.id == recipe.id) { return Err(error("invalid_request", format!("{} recipes are saved already; the person can delete one in Settings → Agents", crate::shelf::MAX_KEPT))) }
        self.ask(chat, Change::Recipe(recipe), &[], &[], &arguments).await
    }

    /// Raise the card and wait for the person's answer.
    async fn ask(&self, chat: Arc<Chat>, change: Change, before: &[Value], after: &[Value], arguments: &Value) -> Result<ToolOutput, OrchestrationError> {
        let place = if matches!(change, Change::Recipe(_)) { "Settings → Agents and list_profiles" } else { "Settings → Agents, Team and list_profiles" };
        let id = format!("{PREFIX}{}", &awui_harness::chats::uuid_v4().replace('-', "")[..16]);
        let (title, message, options) = card(&change, before, after);
        let created_at = now();
        {
            let mut proposals = self.proposals.lock().await;
            proposals.insert(id.clone(), Proposal { card: Card { chat_id: chat.chat_id.clone(), session_id: chat.session_id(), harness: chat.harness_id.clone(), change, title: title.clone(), message: message.clone(), options: options.clone(), created_at }, outcome: Outcome::Pending });
            self.keep(&proposals);
        }
        chat.publish_orchestration_event(awui_harness::types::HarnessEvent::Request(awui_harness::types::InteractionRequest { id: id.clone(), kind: "select".into(), title: title.clone(), message: Some(message), options: Some(options), option_details: None, secret: None, created_at }));
        let wait = arguments.get("waitMs").and_then(Value::as_u64).unwrap_or(MAX_WAIT_MS).min(MAX_WAIT_MS);
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(wait);
        loop {
            let notified = self.wake.notified();
            match self.proposals.lock().await.get(&id).map(|proposal| proposal.outcome.clone()) {
                Some(Outcome::Done(words)) => return Ok(ToolOutput { text: format!("{words}. It is in {place} now."), data: json!({ "proposalId": id, "state": "saved" }), truncated: false }),
                Some(Outcome::Declined) => return Ok(ToolOutput { text: "The person declined; nothing changed.".into(), data: json!({ "proposalId": id, "state": "declined" }), truncated: false }),
                Some(Outcome::Failed(reason)) => return Ok(ToolOutput { text: format!("The person said yes, but it could not be saved: {reason}. Nothing changed."), data: json!({ "proposalId": id, "state": "failed" }), truncated: false }),
                _ => {}
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return Ok(ToolOutput { text: format!("Still waiting for the person to answer the card (“{title}”). They answer it in this chat; nothing changes before they do."), data: json!({ "proposalId": id, "state": "pending" }), truncated: false });
            }
        }
    }

    /// The person's answer to a role card. Returns false for a card this does not own, so the route answers it as usual.
    pub async fn answer(&self, chat: &Chat, request_id: &str, answer: &Value, roles: &[DelegationRole], limits: &OrchestrationLimits, board: Option<&crate::boards::Board>, recipes: &Shelf<Recipe>) -> bool {
        if !request_id.starts_with(PREFIX) || !chat.pending_requests().iter().any(|request| request["id"] == request_id) { return false }
        let mut proposals = self.proposals.lock().await;
        let Some(proposal) = proposals.get_mut(request_id).filter(|proposal| proposal.owned_by(chat) && proposal.outcome == Outcome::Pending) else {
            drop(proposals);
            chat.settle_orchestration_request(request_id, "Expired: ask again");
            return true;
        };
        let choice = answer.get("value").and_then(Value::as_str);
        let words = if answer["kind"] != "select" || !matches!(choice, Some("Save" | "Remove" | "Add")) {
            proposal.outcome = Outcome::Declined;
            "Declined".to_string()
        } else {
            let saved = if let Change::Recipe(recipe) = &proposal.card.change { recipes.put(recipe.clone()) } else { apply(&proposal.card.change, roles_document(roles), limits).and_then(|after| write(&proposal.card.change, &after, board.ok_or("this server keeps no agents")?, &proposal.card.harness)) };
            match saved {
                Ok(()) => {
                    let done = match &proposal.card.change { Change::Save { id, .. } => format!("Saved the {id} role"), Change::Remove(id) => format!("Removed the {id} role"), Change::Starters => "Added the starter roles".into(), Change::Recipe(recipe) => format!("Saved the {} recipe", recipe.title) };
                    // The saved agent stands in for the chat's own role of that name from here on.
                    if let Change::Save { id, .. } = &proposal.card.change {
                        let left = self.chat_documents(&chat.chat_id, chat.session_id().as_deref()).into_iter().filter(|role| role["id"] != id.as_str()).collect();
                        if let Err(problem) = self.set_chat_roles(chat, left) { eprintln!("awui chat roles: {problem}"); }
                    }
                    proposal.outcome = Outcome::Done(done.clone());
                    done
                }
                Err(reason) => {
                    proposal.outcome = Outcome::Failed(reason.clone());
                    format!("Not saved: {reason}")
                }
            }
        };
        self.keep(&proposals);
        drop(proposals);
        chat.settle_orchestration_request(request_id, &words);
        self.wake.notify_waiters();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roles() -> Vec<Value> { vec![json!({"id":"designer","route":"Review screens.","access":"read-only","isolation":"none","harness":"claude","model":"haiku"})] }

    #[test]
    fn a_save_changes_only_the_fields_named_and_a_new_harness_drops_the_old_model() {
        let limits = OrchestrationLimits::default();
        let change = change_of(&json!({"id":"designer","harness":"codex"})).unwrap();
        let after = apply(&change, roles(), &limits).unwrap();
        assert_eq!(after[0]["route"], "Review screens.");
        assert_eq!(after[0]["harness"], "codex");
        assert!(after[0].get("model").is_none());
        let change = change_of(&json!({"id":"oracle","route":"Hard calls.","harness":"codex","model":"gpt-6.3-astra"})).unwrap();
        let after = apply(&change, roles(), &limits).unwrap();
        assert_eq!((after[1]["model"].as_str(), after[1]["access"].as_str()), (Some("gpt-6.3-astra"), Some("read-only")));
    }

    #[test]
    fn a_waiting_card_survives_a_restart_and_an_answered_one_does_not() {
        let file = std::env::temp_dir().join(format!("awui-role-proposals-{}.json", rand::random::<u64>()));
        let store = RoleProposals::open(file.clone());
        let card = |created_at| Card { chat_id: "chat".into(), session_id: Some("native".into()), harness: "fake".into(), change: Change::Remove("scout".into()), title: "Remove the scout role?".into(), message: "m".into(), options: vec!["Remove".into(), "Decline".into()], created_at };
        let mut proposals = HashMap::new();
        proposals.insert("role-a".to_string(), Proposal { card: card(1), outcome: Outcome::Pending });
        proposals.insert("role-b".to_string(), Proposal { card: card(2), outcome: Outcome::Declined });
        store.keep(&proposals);
        let reopened = RoleProposals::open(file.clone());
        let kept = reopened.proposals.try_lock().unwrap();
        assert_eq!(kept.keys().collect::<Vec<_>>(), vec!["role-a"]);
        assert_eq!(kept["role-a"].card, card(1));
        assert_eq!(kept["role-a"].outcome, Outcome::Pending);
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn refusals_name_the_reason() {
        let limits = OrchestrationLimits::default();
        assert!(apply(&change_of(&json!({"id":"new"})).unwrap(), roles(), &limits).unwrap_err().contains("needs a route"));
        assert!(apply(&Change::Remove("ghost".into()), roles(), &limits).unwrap_err().contains("no role called ghost"));
        assert!(apply(&change_of(&json!({"id":"Bad Id","route":"x"})).unwrap(), roles(), &limits).is_err());
        assert!(change_of(&json!({"action":"rename","id":"x"})).is_err());
    }

    #[test]
    fn starters_fill_only_free_ids_and_say_everything_on_the_card() {
        let limits = OrchestrationLimits::default();
        let after = apply(&Change::Starters, roles(), &limits).unwrap();
        assert_eq!(after.iter().map(|role| role["id"].as_str().unwrap()).collect::<Vec<_>>(), ["designer", "explorer", "oracle", "fixer"]);
        assert_eq!(after[0]["harness"], "claude", "an existing role is never overwritten");
        let (title, message, options) = card(&Change::Starters, &roles(), &after);
        assert_eq!(title, "Add the starter roles?");
        assert!(message.contains("fixer: the delegating chat's own harness, writes in its own worktree"), "{message}");
        assert!(!message.contains("designer"), "only what it adds: {message}");
        assert_eq!(options, ["Add", "Decline"]);
        assert!(apply(&Change::Starters, after, &limits).is_err());
    }
}
