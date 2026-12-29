//! What a chat may hand work to: each harness this server runs with its models and permission modes, the saved bots and
//! shared profiles, and the projects. The server fills the rows; choosing among them is here, so a name an agent spells
//! a little differently still lands, and one nothing answers to is refused with the names that would.

use serde::Serialize;

use crate::{HarnessId, lifecycle::OrchestrationError, roles::ModelCatalogue};

/// How many models of one harness a listing names. Some know three hundred; any other is still accepted by its id.
pub const LISTED_MODELS: usize = 64;
const NEAREST_MODELS: usize = 12;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessRow {
    pub id: HarnessId,
    pub name: String,
    pub available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub default_model: Option<String>,
    /// Every model it may run, the ones worth naming first. Empty when it has not said: then any id is let through.
    #[serde(skip)]
    pub models: Vec<String>,
    /// Models the person hid from their menus: never listed, still accepted.
    #[serde(skip)]
    pub hidden: Vec<String>,
    pub thinking_levels: Vec<String>,
    /// None when it has no such setting, empty when it has one and has not said which.
    pub permission_modes: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileRow {
    /// A bot id, `shared:<name>` or `preset:<name>`.
    pub id: String,
    pub name: String,
    pub harness_id: HarnessId,
    pub model: Option<String>,
    pub thinking_level: Option<String>,
    pub permission_mode: Option<String>,
    pub role: Option<String>,
    pub note: Option<String>,
    pub preferred: bool,
    #[serde(skip)]
    pub instructions: String,
}
impl ProfileRow {
    pub fn bot(&self) -> Option<&str> {
        (!self.id.starts_with("shared:") && !self.id.starts_with("preset:")).then_some(self.id.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProjectRow {
    pub id: String,
    pub name: String,
    #[serde(skip)]
    pub path: String,
}

/// Without any harness row nothing was looked up, and a choice is passed on as it was asked.
#[derive(Debug, Clone, Default)]
pub struct Targets {
    pub harnesses: Vec<HarnessRow>,
    pub profiles: Vec<ProfileRow>,
    pub projects: Vec<ProjectRow>,
    /// The caller cannot browse folders, so a listing names the projects it may pass.
    pub name_projects: bool,
}

/// What a caller named, in its own words.
#[derive(Debug, Clone, Copy, Default)]
pub struct Ask<'a> {
    pub harness: Option<&'a str>,
    pub profile: Option<&'a str>,
    pub model: Option<&'a str>,
    pub thinking_level: Option<&'a str>,
    pub permission_mode: Option<&'a str>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub harness: HarnessId,
    pub model: Option<String>,
    pub thinking_level: Option<String>,
    pub permission_mode: Option<String>,
    pub profile: Option<ProfileRow>,
}

fn refused(code: &'static str, message: String) -> OrchestrationError {
    OrchestrationError::new(code, message)
}
fn listed(values: &[String]) -> String {
    if values.is_empty() { "none".into() } else { values.join(", ") }
}
fn last_part(model: &str) -> &str {
    model.rsplit('/').next().unwrap_or(model)
}
fn words(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_string).collect()
}

impl HarnessRow {
    fn known(&self) -> impl Iterator<Item = &String> {
        self.models.iter().chain(&self.hidden)
    }
    fn silent(&self) -> bool {
        self.models.is_empty() && self.hidden.is_empty()
    }

    /// The id this harness knows a model by, or why there is none.
    pub fn model(&self, wanted: &str) -> Result<String, OrchestrationError> {
        let own = format!("{}/", self.id);
        let bare = wanted.strip_prefix(&own).unwrap_or(wanted);
        if wanted.trim().is_empty() {
            return Err(refused("unknown_model", "Provide a model key or omit model for the default".into()));
        }
        if self.silent() {
            return Ok(wanted.to_string());
        }
        for wanted in [wanted, bare] {
            if let Some(found) =
                self.known().find(|model| *model == wanted).or_else(|| self.known().find(|model| model.eq_ignore_ascii_case(wanted)))
            {
                return Ok(found.clone());
            }
        }
        // `gpt-6.3` for `openai/gpt-6.3`, or the other way round: only when one of the two names no provider.
        let same = self
            .known()
            .filter(|model| (!bare.contains('/') || !model.contains('/')) && last_part(model).eq_ignore_ascii_case(last_part(bare)))
            .cloned()
            .collect::<Vec<_>>();
        match same.as_slice() {
            [only] => Ok(only.clone()),
            [] => Err(refused(
                "unknown_model",
                format!(
                    "{} has no model \"{wanted}\". Closest of its {}: {}",
                    self.name,
                    self.known().count(),
                    self.nearest(bare).join(", ")
                ),
            )),
            several => Err(refused(
                "unknown_model",
                format!("{} has \"{wanted}\" from more than one provider; name one: {}", self.name, listed(several)),
            )),
        }
    }
    fn nearest(&self, wanted: &str) -> Vec<String> {
        let wanted = words(wanted);
        let mut scored = self
            .models
            .iter()
            .map(|model| {
                let has = words(model);
                (wanted.iter().filter(|word| has.contains(word)).count(), model)
            })
            .collect::<Vec<_>>();
        // A stable sort: equally close ones keep the listing's order.
        scored.sort_by(|a, b| b.0.cmp(&a.0));
        let close = scored.iter().filter(|(shared, _)| *shared > 0).count();
        scored
            .into_iter()
            .take(if close == 0 { NEAREST_MODELS } else { close.min(NEAREST_MODELS) })
            .map(|(_, model)| model.clone())
            .collect()
    }
    fn mode(&self, wanted: &str) -> Result<String, OrchestrationError> {
        let Some(modes) = &self.permission_modes else {
            return Err(refused("unknown_mode", format!("{} has no permission modes; leave permissionMode out", self.name)));
        };
        if modes.is_empty() {
            return Ok(wanted.to_string());
        }
        modes
            .iter()
            .find(|mode| mode.eq_ignore_ascii_case(wanted))
            .cloned()
            .ok_or_else(|| refused("unknown_mode", format!("{} has no permission mode \"{wanted}\". It has: {}", self.name, listed(modes))))
    }
    fn line(&self) -> String {
        let mut parts = vec![format!("- harness:{}", self.id), self.name.clone()];
        if !self.available {
            parts.push(format!("unavailable{}", self.reason.as_deref().map_or(String::new(), |reason| format!(" ({reason})"))));
        }
        parts.push(self.default_model.as_ref().map_or("its own default model".into(), |model| format!("default {model}")));
        if !self.models.is_empty() {
            let more = self.models.len().saturating_sub(LISTED_MODELS);
            parts.push(format!(
                "models: {}{}",
                self.models[..self.models.len() - more].join(", "),
                if more > 0 { format!(" (+{more} more)") } else { String::new() }
            ));
        }
        if self.silent() && self.available {
            parts.push("no model list yet, omit model for the default".into());
        }
        if !self.thinking_levels.is_empty() {
            parts.push(format!("thinking: {}", self.thinking_levels.join(", ")));
        }
        if let Some(modes) = self.permission_modes.as_ref().filter(|modes| !modes.is_empty()) {
            parts.push(format!("modes: {}", modes.join(", ")));
        }
        parts.join(" · ")
    }
}

/// A harness's models in the order worth reading: `first` (its default, the person's favourites), then one of each
/// provider in turn, so a long list never ends before a provider is named.
pub fn ordered_models(models: Vec<String>, first: &[String]) -> Vec<String> {
    let (mut out, rest): (Vec<_>, Vec<_>) = models.into_iter().partition(|model| first.contains(model));
    out.sort_by_key(|model| first.iter().position(|id| id == model));
    let mut providers: Vec<(String, std::collections::VecDeque<String>)> = Vec::new();
    for model in rest {
        let provider = model.split_once('/').map_or("", |(provider, _)| provider).to_string();
        match providers.iter_mut().find(|(name, _)| *name == provider) {
            Some((_, held)) => held.push_back(model),
            None => providers.push((provider, [model].into())),
        }
    }
    while !providers.is_empty() {
        out.extend(providers.iter_mut().filter_map(|(_, held)| held.pop_front()));
        providers.retain(|(_, held)| !held.is_empty());
    }
    out
}

impl Targets {
    /// The harness a name means: its id, `harness:<id>` as the listing writes it, or its display name.
    pub fn harness(&self, name: &str) -> Option<&HarnessRow> {
        let name = name.trim();
        let name = name.strip_prefix("harness:").unwrap_or(name);
        self.harnesses
            .iter()
            .find(|row| row.id.as_str() == name)
            .or_else(|| self.harnesses.iter().find(|row| row.id.as_str().eq_ignore_ascii_case(name) || row.name.eq_ignore_ascii_case(name)))
    }
    pub fn profile(&self, name: &str) -> Option<&ProfileRow> {
        let name = name.trim();
        self.profiles.iter().find(|row| row.id == name).or_else(|| {
            let mut matching = self.profiles.iter().filter(|row| row.name.eq_ignore_ascii_case(name) || row.id.eq_ignore_ascii_case(name));
            let first = matching.next()?;
            matching.next().is_none().then_some(first)
        })
    }
    pub fn project(&self, id: &str) -> Result<&ProjectRow, OrchestrationError> {
        self.projects.iter().find(|row| row.id == id).ok_or_else(|| {
            refused(
                "unknown_project",
                format!(
                    "No open project has the id {id}. Open ones: {}",
                    listed(&self.projects.iter().map(|row| format!("{} ({})", row.id, row.name)).collect::<Vec<_>>())
                ),
            )
        })
    }
    fn names(&self) -> String {
        listed(&self.harnesses.iter().map(|row| row.id.to_string()).collect::<Vec<_>>())
    }

    /// Settle who does the work. Nothing the caller asked for is dropped: what cannot be met is refused, with what can.
    pub fn choose(&self, caller: &HarnessId, ask: Ask<'_>) -> Result<Choice, OrchestrationError> {
        // The listing names harnesses beside profiles, so one is taken for the other often enough to allow it.
        let (profile, named) = match ask.profile {
            Some(name) => match (self.profile(name), self.harness(name)) {
                (Some(profile), _) => (Some(profile.clone()), None),
                (None, Some(_)) => (None, Some(name)),
                (None, None) => {
                    return Err(refused(
                        "unknown_profile",
                        format!(
                            "No profile called \"{name}\". Profiles: {}. Harnesses: {}",
                            listed(&self.profiles.iter().map(|row| row.id.clone()).collect::<Vec<_>>()),
                            self.names()
                        ),
                    ));
                }
            },
            None => (None, None),
        };
        if let (Some(harness), Some(named)) = (ask.harness, named)
            && self.harness(harness).map(|row| &row.id) != self.harness(named).map(|row| &row.id)
        {
            return Err(refused(
                "invalid_request",
                format!("profile names the harness {named} and harness names {harness}; pass one of the two"),
            ));
        }
        let wanted = ask.harness.or(named);
        let row = match (wanted, &profile) {
            (Some(name), _) if self.harnesses.is_empty() => {
                let harness = HarnessId::parse(name.strip_prefix("harness:").unwrap_or(name))
                    .map_err(|error| refused("invalid_request", error.to_string()))?;
                return Ok(Choice {
                    harness,
                    model: ask.model.map(str::to_string),
                    thinking_level: ask.thinking_level.map(str::to_string),
                    permission_mode: ask.permission_mode.map(str::to_string),
                    profile,
                });
            }
            (Some(name), _) => Some(self.harness(name).ok_or_else(|| {
                refused("unknown_harness", format!("No harness called \"{name}\" is on in this awui. Harnesses: {}", self.names()))
            })?),
            (None, Some(profile)) => self.harness(profile.harness_id.as_str()),
            (None, None) => self.harness(caller.as_str()),
        };
        let harness = row
            .map(|row| row.id.clone())
            .or_else(|| profile.as_ref().map(|profile| profile.harness_id.clone()))
            .unwrap_or_else(|| caller.clone());
        if let Some(profile) = profile.as_ref().filter(|profile| profile.harness_id != harness) {
            return Err(refused(
                "invalid_request",
                format!("Profile {} runs on {}, not {harness}; name one of the two", profile.name, profile.harness_id),
            ));
        }
        if row.is_none() && !self.harnesses.is_empty() {
            return Err(refused(
                "harness_unavailable",
                format!("{harness} cannot take delegated work here. Name one of: {}", self.names()),
            ));
        }
        let model = ask.model.map(str::to_string).or_else(|| profile.as_ref().and_then(|profile| profile.model.clone()));
        let mode = ask.permission_mode.map(str::to_string).or_else(|| profile.as_ref().and_then(|profile| profile.permission_mode.clone()));
        let thinking_level =
            ask.thinking_level.map(str::to_string).or_else(|| profile.as_ref().and_then(|profile| profile.thinking_level.clone()));
        let Some(row) = row else {
            return Ok(Choice { harness, model, thinking_level, permission_mode: mode, profile });
        };
        if !row.available {
            return Err(refused(
                "harness_unavailable",
                format!(
                    "{} is not available here{}",
                    row.name,
                    row.reason.as_deref().map_or(String::new(), |reason| format!(": {reason}"))
                ),
            ));
        }
        let model = model
            .map(|model| {
                row.model(&model).map_err(|mut error| {
                    let elsewhere = self
                        .harnesses
                        .iter()
                        .filter(|other| other.id != row.id && !other.silent() && other.available)
                        .filter_map(|other| Some(format!("harness \"{}\" with model \"{}\"", other.id, other.model(&model).ok()?)))
                        .take(4)
                        .collect::<Vec<_>>();
                    if !elsewhere.is_empty() {
                        error.message.push_str(&format!(". Offered elsewhere: {}", elsewhere.join(", ")));
                    }
                    error
                })
            })
            .transpose()?;
        let permission_mode = mode.map(|mode| row.mode(&mode)).transpose()?;
        Ok(Choice { harness, model, thinking_level, permission_mode, profile })
    }

    /// One line each, profiles first, as `list_profiles` prints them.
    pub fn lines(&self) -> Vec<String> {
        let profiles = self.profiles.iter().map(|row| {
            let mut parts = vec![format!("- {}", row.id), row.name.clone(), row.harness_id.to_string()];
            if row.preferred {
                parts.push("preferred".into());
            }
            for part in [&row.model, &row.role, &row.note].into_iter().flatten().filter(|part| !part.is_empty()) {
                parts.push(crate::first_line(part, 200).unwrap_or_default());
            }
            if !self.harness(row.harness_id.as_str()).is_some_and(|harness| harness.available) {
                parts.push("unavailable".into());
            }
            parts.join(" · ")
        });
        profiles.chain(self.harnesses.iter().map(HarnessRow::line)).collect()
    }
    /// `lines`, less the profiles a saved role already lists: an agent is a role and a profile at once, listed once.
    pub fn lines_except(&self, roles: &[crate::roles::DelegationRole]) -> Vec<String> {
        let listed = |row: &ProfileRow| row.bot().is_some() && roles.iter().any(|role| role.id.as_str() == crate::roles::agent_slug(&row.name));
        let shown = Self { profiles: self.profiles.iter().filter(|row| !listed(row)).cloned().collect(), ..self.clone() };
        shown.lines()
    }
    pub fn data(&self) -> serde_json::Value {
        let harnesses = self
            .harnesses
            .iter()
            .map(|row| {
                let mut value = serde_json::to_value(row).unwrap_or_default();
                value["models"] = serde_json::json!(row.models.iter().take(LISTED_MODELS).collect::<Vec<_>>());
                value["truncated"] = serde_json::json!(row.models.len() > LISTED_MODELS);
                value["modelCount"] = serde_json::json!(row.models.len());
                value
            })
            .collect::<Vec<_>>();
        serde_json::json!({ "profiles": self.profiles, "harnesses": harnesses })
    }
}

/// A role's configured model is checked against the same lists; a harness that has not said is not held against it.
impl ModelCatalogue for Targets {
    fn contains(&self, harness: &HarnessId, model: &str) -> bool {
        self.harness(harness.as_str()).is_none_or(|row| row.silent() || row.known().any(|known| known == model))
    }
    fn valid_ids(&self, harness: &HarnessId) -> Vec<String> {
        self.harness(harness.as_str()).map(|row| row.known().cloned().collect()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, name: &str, models: &[&str]) -> HarnessRow {
        HarnessRow {
            id: id.parse().unwrap(),
            name: name.into(),
            available: true,
            reason: None,
            default_model: None,
            models: models.iter().map(|model| model.to_string()).collect(),
            hidden: Vec::new(),
            thinking_levels: Vec::new(),
            permission_modes: None,
        }
    }
    fn targets() -> Targets {
        let mut claude = row("claude", "Claude Code", &["opus", "haiku"]);
        claude.permission_modes = Some(vec!["default".into(), "bypassPermissions".into()]);
        let mut codex = row("codex", "Codex", &["gpt-6-luna"]);
        codex.hidden = vec!["gpt-6.3-astra".into()];
        let mut gone = row("grok", "Grok Build", &["grok-4"]);
        (gone.available, gone.reason) = (false, Some("grok was not found".into()));
        let pi = row("pi", "Pi", &["openai/gpt-6-luna", "azure/gpt-6-luna", "deepseek/deepseek-v4.1-flash"]);
        let bot = ProfileRow {
            id: "b1".into(),
            name: "Reviewer".into(),
            harness_id: "codex".parse().unwrap(),
            model: Some("gpt-6-luna".into()),
            thinking_level: Some("high".into()),
            permission_mode: None,
            role: None,
            note: None,
            preferred: false,
            instructions: "Be strict.".into(),
        };
        let shared = ProfileRow {
            id: "shared:Quick".into(),
            name: "Quick".into(),
            harness_id: "claude".parse().unwrap(),
            model: Some("haiku".into()),
            thinking_level: None,
            permission_mode: Some("bypassPermissions".into()),
            role: None,
            note: Some("small jobs".into()),
            preferred: false,
            instructions: String::new(),
        };
        Targets { harnesses: vec![claude, codex, gone, pi], profiles: vec![bot, shared], ..Default::default() }
    }
    fn choose(ask: Ask<'_>) -> Result<(String, Option<String>), String> {
        targets()
            .choose(&"claude".parse().unwrap(), ask)
            .map(|choice| (choice.harness.to_string(), choice.model))
            .map_err(|error| format!("{} {}", error.code, error.message))
    }

    #[test]
    fn a_harness_answers_to_its_id_its_listed_name_and_its_display_name() {
        for name in ["codex", "harness:codex", "Codex", "CODEX"] {
            assert_eq!(choose(Ask { harness: Some(name), ..Ask::default() }).unwrap().0, "codex");
            assert_eq!(choose(Ask { profile: Some(name), ..Ask::default() }).unwrap().0, "codex");
        }
        assert_eq!(choose(Ask::default()).unwrap(), ("claude".into(), None));
        assert!(choose(Ask { harness: Some("cursor"), ..Ask::default() }).unwrap_err().contains("Harnesses: claude, codex, grok, pi"));
        assert!(choose(Ask { harness: Some("grok"), ..Ask::default() }).unwrap_err().contains("grok was not found"));
    }

    #[test]
    fn a_model_is_found_by_the_ways_agents_spell_it() {
        for (harness, wanted, found) in [
            ("codex", "gpt-6.3-astra", "gpt-6.3-astra"),
            ("codex", "codex/GPT-6-Luna", "gpt-6-luna"),
            ("codex", "openai/gpt-6-luna", "gpt-6-luna"),
            ("pi", "deepseek-v4.1-flash", "deepseek/deepseek-v4.1-flash"),
        ] {
            assert_eq!(choose(Ask { harness: Some(harness), model: Some(wanted), ..Ask::default() }).unwrap().1.as_deref(), Some(found));
        }
        assert!(
            choose(Ask { harness: Some("pi"), model: Some("gpt-6-luna"), ..Ask::default() })
                .unwrap_err()
                .contains("openai/gpt-6-luna, azure/gpt-6-luna")
        );
        // Another provider's copy is another model: it is offered, never taken.
        assert!(
            choose(Ask { harness: Some("pi"), model: Some("openrouter/deepseek-v4.1-flash"), ..Ask::default() })
                .unwrap_err()
                .contains("deepseek/deepseek-v4.1-flash")
        );
        let elsewhere = choose(Ask { model: Some("gpt-6.3-astra"), ..Ask::default() }).unwrap_err();
        assert!(elsewhere.contains("harness \"codex\" with model \"gpt-6.3-astra\""), "{elsewhere}");
    }

    #[test]
    fn a_profile_brings_its_own_settings_and_what_is_named_beside_it_wins() {
        let choice = targets()
            .choose(&"claude".parse().unwrap(), Ask { profile: Some("reviewer"), thinking_level: Some("low"), ..Ask::default() })
            .unwrap();
        assert_eq!(
            (choice.harness.as_str(), choice.model.as_deref(), choice.thinking_level.as_deref()),
            ("codex", Some("gpt-6-luna"), Some("low"))
        );
        assert_eq!(choice.profile.unwrap().bot(), Some("b1"));
        let quick = targets().choose(&"pi".parse().unwrap(), Ask { profile: Some("quick"), ..Ask::default() }).unwrap();
        assert_eq!(
            (quick.harness.as_str(), quick.permission_mode.as_deref(), quick.profile.as_ref().unwrap().bot()),
            ("claude", Some("bypassPermissions"), None)
        );
        assert!(
            choose(Ask { profile: Some("reviewer"), harness: Some("claude"), ..Ask::default() }).unwrap_err().contains("runs on codex")
        );
        assert!(choose(Ask { profile: Some("nobody"), ..Ask::default() }).unwrap_err().starts_with("unknown_profile"));
        assert!(choose(Ask { permission_mode: Some("yolo"), ..Ask::default() }).unwrap_err().contains("default, bypassPermissions"));
        assert!(
            choose(Ask { harness: Some("pi"), permission_mode: Some("yolo"), ..Ask::default() })
                .unwrap_err()
                .contains("no permission modes")
        );
    }

    #[test]
    fn a_long_list_names_every_provider_before_a_second_model_of_one() {
        let ordered = ordered_models(["a/1", "a/2", "b/1", "a/3", "c"].map(String::from).to_vec(), &["a/3".into()]);
        assert_eq!(ordered, ["a/3", "a/1", "b/1", "c", "a/2"]);
        let mut many = row("pi", "Pi", &[]);
        many.models = (0..70).map(|at| format!("m{at}")).collect();
        assert!(many.line().contains("m63 (+6 more)"));
        assert!(!many.line().contains("m64"));
    }
}
