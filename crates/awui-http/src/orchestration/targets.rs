//! Project-scoped delegation choices from the same catalog and settings as the start screen.
use super::*;
use awui_orchestrate::targets::{HarnessRow, ProfileRow, ProjectRow, Targets, ordered_models};

fn ids(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            item.as_str()
                .or_else(|| item["key"].as_str())
                .or_else(|| item["id"].as_str())
        })
        .map(String::from)
        .collect()
}

impl OrchestrationService {
    pub(crate) fn configure_targets(
        &self,
        app: impl Fn() -> Option<crate::app::AppState> + Send + Sync + 'static,
    ) {
        let _ = self.inner.app.set(Box::new(app));
    }

    pub(super) async fn targets(
        &self,
        caller: &CallContext,
        project: Option<&str>,
    ) -> Result<Targets, OrchestrationError> {
        let state = self.inner.app.get().and_then(|get| get());
        let mut targets = Targets::default();
        let mut folder = PathBuf::from(&caller.workspace_path);
        let mut settings = awui_core::user_config::UserConfig::default();
        let mut statuses = Vec::new();
        if let Some(state) = &state {
            statuses = state.harnesses_settled().await;
            settings = state
                .user_config()
                .map(|read| read.config)
                .unwrap_or_default();
            if !caller.link_origin && caller.depth == 0 {
                targets.projects = state
                    .workspaces()
                    .opened()
                    .into_iter()
                    .map(|w| ProjectRow {
                        id: w.id,
                        name: w.name,
                        path: w.path,
                    })
                    .collect();
                targets.name_projects = true;
                if let Some(id) = project {
                    folder = state
                        .workspaces()
                        .get(id)
                        .await
                        .map_err(|e| OrchestrationError::new("unknown_project", e.message))?
                        .path
                        .into();
                }
            } else if project.is_some() {
                return Err(OrchestrationError::new(
                    "workspace_unsupported",
                    "Delegated work stays in its assigned project",
                ));
            }
            let bots = state.boards().bots();
            let owner = self
                .inner
                .host
                .chats
                .get(caller.chat_id.as_str())
                .and_then(|chat| chat.bot_identity());
            let preferred = bots
                .iter()
                .find(|bot| owner.as_ref().is_some_and(|(id, _, _)| id == &bot.id))
                .map(|bot| bot.preferred_bot_ids.clone())
                .unwrap_or_default();
            for bot in bots {
                let Ok(harness_id) = HarnessId::parse(&bot.harness_id) else {
                    continue;
                };
                if self
                    .local_adapters()
                    .iter()
                    .any(|a| a.id() == bot.harness_id && a.capabilities().read_only_harness)
                {
                    continue;
                }
                targets.profiles.push(ProfileRow {
                    preferred: preferred.contains(&bot.id),
                    id: bot.id,
                    name: bot.name,
                    harness_id,
                    model: bot.model,
                    thinking_level: bot.thinking_level,
                    permission_mode: bot.permission_mode,
                    role: Some(bot.role),
                    note: None,
                    instructions: bot.instructions,
                });
            }
            targets.profiles.sort_by_key(|bot| {
                preferred
                    .iter()
                    .position(|id| id == &bot.id)
                    .unwrap_or(usize::MAX)
            });
            for profile in settings.agent_profiles {
                let Ok(harness_id) = HarnessId::parse(&profile.harness) else {
                    continue;
                };
                targets.profiles.push(ProfileRow {
                    id: format!("shared:{}", profile.name),
                    name: profile.name,
                    harness_id,
                    model: profile.model,
                    thinking_level: profile.thinking,
                    permission_mode: profile.permission_mode,
                    role: None,
                    note: profile.note,
                    preferred: false,
                    instructions: String::new(),
                });
            }
            for preset in state.agent_presets() {
                let field = |key: &str| preset[key].as_str().map(str::to_owned);
                let Some(name) = field("name") else { continue };
                let Some(harness_id) = field("harnessId").and_then(|id| HarnessId::parse(id).ok())
                else {
                    continue;
                };
                targets.profiles.push(ProfileRow {
                    id: format!("preset:{name}"),
                    name,
                    harness_id,
                    model: field("model"),
                    thinking_level: field("thinkingLevel"),
                    permission_mode: field("permissionMode"),
                    role: None,
                    note: None,
                    preferred: false,
                    instructions: String::new(),
                });
            }
        }
        let off = &settings.harnesses_off;
        let folders = [folder];
        let (state, statuses, folders, prefs) =
            (state.as_ref(), &statuses, &folders, &settings.models);
        let enabled = self.local_adapters().iter().filter(|adapter| {
            !adapter.capabilities().read_only_harness && !off.iter().any(|id| id == adapter.id())
        });
        let rows = enabled.map(|adapter| async move {
            let id = HarnessId::parse(adapter.id()).ok()?;
            let status = statuses.iter().find(|s|s.id==adapter.id());
            let available = status.is_none_or(|s|s.available);
            let catalog = if adapter.id().starts_with("fake") {
                json!({"models":awui_harness::fake::fake_models(),"thinkingLevels":awui_harness::fake::fake_thinking_levels(),"permissionModes":["default","acceptEdits","bypass"],"defaultModel":{"model":"fake/echo"}})
            } else if let Some(state) = state.filter(|_|available) {
                state.model_catalog().across(adapter.clone(), folders, crate::computers::local_host::MODELS_WAIT).await.into_iter().next().unwrap_or_default()
            } else {Value::Null};
            let default_model = catalog["defaultModel"]["model"].as_str().or_else(||catalog["defaultModel"].as_str()).map(String::from);
            let pref = prefs.get(adapter.id()).cloned().unwrap_or_default();
            let mut models = ids(&catalog["models"]);
            // ACP sessions sometimes learn the keys after the cold project probe returned an empty list.
            if models.is_empty() && available && let Some(chat) = self.inner.host.chats.get(caller.chat_id.as_str())
                && chat.harness_id == adapter.id() && Path::new(&chat.workspace.path)==folders[0] {
                models = ids(&chat.config_json()["models"]);
            }
            let custom = pref.custom.iter().map(|m|m.key.clone()).collect::<Vec<_>>();
            for key in pref.custom.into_iter().map(|custom|custom.key).chain(default_model.clone()) {
                if !models.contains(&key) {models.push(key);}
            }
            let mut seen = HashSet::new();
            models.retain(|key|seen.insert(key.clone()));
            let (hidden,models) = models.into_iter().partition(|key|pref.hidden.contains(key));
            let default_model = default_model.filter(|model|!pref.hidden.contains(model));
            let first = default_model.iter().chain(&pref.favorites).chain(&custom).cloned().collect::<Vec<_>>();
            Some(HarnessRow {id,name:adapter.display_name().into(),available,reason:status.and_then(|s|s.reason.clone()),default_model,
                models:ordered_models(models,&first),hidden,thinking_levels:ids(&catalog["thinkingLevels"]),
                permission_modes:match adapter.id() {
                    "omp" | "grok" => Some(vec!["yolo".into()]),
                    _ => adapter.capabilities().supports_permission_mode.then(||ids(&catalog["permissionModes"]))
                }})
        });
        targets.harnesses = futures::future::join_all(rows)
            .await
            .into_iter()
            .flatten()
            .collect();
        if state.is_some() && targets.harnesses.is_empty() {
            return Err(OrchestrationError::new(
                "no_harness",
                "No writable harness is enabled for delegation",
            ));
        }
        Ok(targets)
    }
}
