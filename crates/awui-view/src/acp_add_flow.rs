//! The Add an ACP agent dialog's rules, without React (`src/web/acp-add-flow.ts`, ported): the draft a
//! reviewed preset or a registry entry starts from, the environment rows a draft edits, and the row it
//! becomes. Everything here is checked by tests, so the flow's decisions do not live inside the component
//! that draws them.

use crate::acp_agent_rows::AcpAgentRow;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Harness ids awui ships (`src/shared/acp-command.ts`'s `BUILT_IN_HARNESS_IDS`), and therefore cannot give
/// to an ACP agent.
pub const BUILT_IN_HARNESS_IDS: [&str; 11] = ["pi", "omp", "hermes", "claude", "codex", "opencode", "grok", "dsh", "awui", "fake", "fake-b"];

/// One environment line the dialog edits (`AcpEnvRow`). A preset's own words stay with it as `label`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpEnvRow {
    pub name: String,
    pub value: String,
    /// The preset's words for this name: a secret's purpose, or why a fixed value is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// A secret the person may leave empty; an empty value keeps what the server stores.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub optional: Option<bool>,
    /// A non-secret value the invocation needs, shown in clear text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixed: Option<bool>,
}

/// What the dialog collects before it becomes a settings row (`AcpDraft`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpDraft {
    pub name: String,
    pub id: String,
    pub command: String,
    pub args: String,
    pub env: Vec<AcpEnvRow>,
    pub auth_method: String,
}

/// A reviewed invocation (`src/shared/acp-presets.ts`'s `AcpPreset`), only the fields the flow reads.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AcpPreset {
    pub id: String,
    pub name: String,
    pub bin: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// npm package for the `npx -y <package>` fallback, if one is published.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub npx: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<Vec<AcpPresetEnv>>,
}

/// One environment entry of a preset (`AcpPresetEnv`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AcpPresetEnv {
    pub name: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub optional: Option<bool>,
    /// A fixed non-secret value supplied as part of the invocation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

/// One agent the registry lists (`AcpRegistryAgent`), only the fields the flow reads.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AcpRegistryAgent {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub version: String,
    /// How this server would start it; absent when the entry makes nothing for this platform.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch: Option<AcpRegistryLaunch>,
}

/// The launch a registry entry makes (`AcpRegistryLaunch`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AcpRegistryLaunch {
    #[serde(default)]
    pub kind: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// The fixed, non-secret values the entry carries.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

/// `^[a-z0-9][a-z0-9-]{0,31}$` (`ACP_AGENT_ID`), as the config reader spells it.
pub fn is_acp_agent_id(id: &str) -> bool {
    let units: Vec<u16> = id.encode_utf16().collect();
    if units.is_empty() || units.len() > 32 {
        return false;
    }
    let bytes = id.as_bytes();
    let first_ok = bytes.first().is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    first_ok && bytes.iter().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

/// A blank draft, for "Enter manually" and "Local ACP command" (`emptyDraft`).
pub fn empty_draft() -> AcpDraft {
    AcpDraft::default()
}

/// The environment string as rows, a blank string as no rows (`envRowsOf`).
pub fn env_rows_of(env: &str) -> Vec<AcpEnvRow> {
    if env.is_empty() {
        return Vec::new();
    }
    env.split('\n').map(|line| match line.find('=') {
        Some(at) => AcpEnvRow { name: line[..at].to_string(), value: line[at + 1..].to_string(), ..Default::default() },
        None => AcpEnvRow { name: line.to_string(), value: String::new(), ..Default::default() },
    }).collect()
}

/// The rows as the settings row's one string: `NAME=value` per line (`envTextOf`).
pub fn env_text_of(rows: &[AcpEnvRow]) -> String {
    rows.iter().map(|row| format!("{}={}", row.name, row.value)).collect::<Vec<_>>().join("\n")
}

/// A preset's environment entries: a fixed value in clear text, an optional secret blank and masked (`presetEnvRows`).
pub fn preset_env_rows(preset: &AcpPreset) -> Vec<AcpEnvRow> {
    preset.env.as_ref().map(|entries| entries.iter().map(|entry| match &entry.value {
        Some(value) => AcpEnvRow { name: entry.name.clone(), value: value.clone(), label: Some(entry.label.clone()), fixed: Some(true), optional: None },
        None => AcpEnvRow { name: entry.name.clone(), value: String::new(), label: Some(entry.label.clone()), optional: Some(true), fixed: None },
    }).collect()).unwrap_or_default()
}

/// A unique config.yml id from the executable (`src/shared/acp-command.ts`'s `slugFor`): the display name
/// does not change its command. Suffixes run "-2" through "-1000".
pub fn slug_for(command: &str, name: &str, taken: &BTreeMap<String, bool>) -> Option<String> {
    let raw = command.split(['\\', '/']).last().unwrap_or(name);
    let folded: String = raw
        .to_lowercase()
        .chars()
        .map(|ch| if ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-' { ch } else { '-' })
        .collect();
    let trimmed = folded.trim_matches('-');
    let cut: String = trimmed.chars().take(32).collect();
    let base_cut = cut.trim_end_matches('-').to_string();
    let base = if base_cut.is_empty() { "agent".to_string() } else { base_cut };
    let available = |id: &str| is_acp_agent_id(id) && !BUILT_IN_HARNESS_IDS.contains(&id) && !taken.contains_key(id);
    if available(&base) {
        return Some(base);
    }
    for suffix in 2..=1000u32 {
        let ending = format!("-{suffix}");
        let keep = 32usize.saturating_sub(ending.len());
        let head: String = base.chars().take(keep).collect();
        let head = head.trim_end_matches('-');
        let id = format!("{head}{ending}");
        if available(&id) {
            return Some(id);
        }
    }
    None
}

/// The reviewed id when it is free and valid, else a unique slug of it: never the program's bare name (`preferredId`).
fn preferred_id(preferred: &str, name: &str, taken: &BTreeMap<String, bool>) -> Option<String> {
    let free = is_acp_agent_id(preferred) && !BUILT_IN_HARNESS_IDS.contains(&preferred) && !taken.contains_key(preferred);
    if free {
        return Some(preferred.to_string());
    }
    slug_for(preferred, name, taken)
}

/// A preset's draft from its reviewed command, name and environment (`draftFromPreset`).
pub fn draft_from_preset(preset: &AcpPreset, taken: &BTreeMap<String, bool>) -> Option<AcpDraft> {
    Some(AcpDraft {
        name: preset.name.clone(),
        id: preferred_id(&preset.id, &preset.name, taken)?,
        command: preset.bin.clone(),
        args: preset.args.join("\n"),
        env: preset_env_rows(preset),
        auth_method: String::new(),
    })
}

/// A registry entry's draft; an entry that makes no launch for this platform has none (`draftFromRegistry`).
pub fn draft_from_registry(agent: &AcpRegistryAgent, taken: &BTreeMap<String, bool>) -> Option<AcpDraft> {
    let launch = agent.launch.as_ref()?;
    Some(AcpDraft {
        name: agent.name.clone(),
        id: preferred_id(&agent.id, &agent.name, taken)?,
        command: launch.command.clone(),
        args: launch.args.join("\n"),
        env: launch.env.iter().map(|(name, value)| AcpEnvRow { name: name.clone(), value: value.clone(), fixed: Some(true), ..Default::default() }).collect(),
        auth_method: String::new(),
    })
}

/// The settings row the dialog adds, in the shape every other row takes (`draftToRow`).
pub fn draft_to_row(draft: &AcpDraft) -> AcpAgentRow {
    AcpAgentRow {
        id: draft.id.trim().to_string(),
        name: draft.name.trim().to_string(),
        command: draft.command.clone(),
        args: draft.args.clone(),
        env: env_text_of(&draft.env),
        auth_method: draft.auth_method.clone(),
    }
}

/// Why an id cannot be used, in the field's words; `None` when it is free (`idProblem`).
pub fn id_problem(id: &str, taken: &BTreeMap<String, bool>) -> Option<String> {
    let value = id.trim();
    if value.is_empty() {
        return Some("Enter an id".into());
    }
    if !is_acp_agent_id(value) {
        return Some("Use up to 32 lowercase letters, digits and dashes".into());
    }
    if BUILT_IN_HARNESS_IDS.contains(&value) {
        return Some("That id belongs to a built-in harness".into());
    }
    if taken.contains_key(value) {
        return Some("Another agent already uses that id".into());
    }
    None
}

/// Whether the preset's program (or its npm runner) is on this machine (`presetFound`).
pub fn preset_found(preset: &AcpPreset, found: &BTreeMap<String, bool>) -> bool {
    found.get(&preset.bin).copied().unwrap_or(false)
        || preset.npx.is_some() && found.get("npx").copied().unwrap_or(false)
}

/// Whether the preset's program is known to be missing: an answer not back yet is not "Not found" (`presetMissing`).
pub fn preset_missing(preset: &AcpPreset, found: &BTreeMap<String, bool>) -> bool {
    if found.get(&preset.bin).copied() != Some(false) {
        return false;
    }
    preset.npx.is_none() || found.get("npx").copied() == Some(false)
}

/// The built-in harness mark a bundled preset's program stands for, when it is one awui ships (`presetBuiltInMark`).
pub fn preset_built_in_mark(preset: &AcpPreset) -> Option<&'static str> {
    match preset.id.as_str() {
        "opencode-agent" => Some("opencode"),
        "claude-agent" => Some("claude"),
        "codex-agent" => Some("codex"),
        "pi-agent" => Some("pi"),
        _ => None,
    }
}

/// One or two letters for a tile with no icon: a rounded square with a neutral fill (`monogramOf`).
pub fn monogram_of(name: &str) -> String {
    let words: Vec<&str> = name.trim_matches(char::is_whitespace).split_whitespace().filter(|word| !word.is_empty()).collect();
    let letters: String = words.iter().take(2).filter_map(|word| word.chars().next()).collect();
    if letters.is_empty() {
        return "?".into();
    }
    letters.to_uppercase()
}

/// Whether a saved row was already added from this exact launch (its own icon and name are not compared) (`rowHasLaunch`).
pub fn row_has_launch(row: &AcpAgentRow, command: &str, args: &[String]) -> bool {
    let row_args: Vec<&str> = if row.args.trim().is_empty() { Vec::new() } else { row.args.split('\n').collect() };
    row.command.trim() == command && row_args.join("\n") == args.join("\n")
}

/// Whether the list already holds this preset: its id, or the same launch saved under another id (`presetAdded`).
pub fn preset_added(preset: &AcpPreset, existing: &[AcpAgentRow]) -> bool {
    existing.iter().any(|row| row.id.trim() == preset.id || row_has_launch(row, &preset.bin, &preset.args))
}

/// The value the unit tests' unused import would read: `Value` is re-exported for the golden test's arg decode.
#[allow(dead_code)]
pub type JsonValue = Value;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn taken(entries: &[&str]) -> BTreeMap<String, bool> {
        entries.iter().map(|entry| (entry.to_string(), true)).collect()
    }

    /// The found map `presetMissing` reads: an answer is `true` or `false`, never marked.
    fn found(entries: &[(&str, bool)]) -> BTreeMap<String, bool> {
        entries.iter().map(|(entry, answer)| (entry.to_string(), *answer)).collect()
    }

    fn preset(id: &str, name: &str, bin: &str, args: &[&str], npx: Option<&str>, env: Option<Vec<AcpPresetEnv>>) -> AcpPreset {
        AcpPreset { id: id.into(), name: name.into(), bin: bin.into(), args: args.iter().map(|a| a.to_string()).collect(), npx: npx.map(str::to_string), env }
    }

    #[test]
    fn reads_and_writes_the_environment_string_a_blank_value_included() {
        assert!(env_rows_of("").is_empty());
        let rows = env_rows_of("A=1\nB=\nC");
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].name, "A");
        assert_eq!(rows[0].value, "1");
        assert_eq!(rows[1].value, "");
        assert_eq!(rows[2].name, "C");
        assert_eq!(env_text_of(&[]), "");
        assert_eq!(env_text_of(&[AcpEnvRow { name: "A".into(), value: "1".into(), ..Default::default() }, AcpEnvRow { name: "B".into(), value: "".into(), ..Default::default() }]), "A=1\nB=");
        assert_eq!(env_text_of(&env_rows_of("X=a=b")), "X=a=b");
    }

    #[test]
    fn starts_a_preset_s_draft_from_its_reviewed_command_name_and_environment() {
        let p = preset("gemini", "Gemini CLI", "gemini", &["--acp"], Some("@google/gemini-cli"), Some(vec![AcpPresetEnv { name: "GEMINI_API_KEY".into(), label: "Gemini API key".into(), optional: Some(true), value: None }]));
        let draft = draft_from_preset(&p, &BTreeMap::new()).unwrap();
        assert_eq!(draft.name, "Gemini CLI");
        assert_eq!(draft.id, "gemini");
        assert_eq!(draft.command, "gemini");
        assert_eq!(draft.args, "--acp");
        assert_eq!(draft.auth_method, "");
        // A secret to fill in, never a value to store.
        assert_eq!(draft.env, vec![AcpEnvRow { name: "GEMINI_API_KEY".into(), value: "".into(), label: Some("Gemini API key".into()), optional: Some(true), fixed: None }]);
    }

    #[test]
    fn keeps_a_preset_s_fixed_non_secret_value() {
        let p = preset("auggie", "Auggie", "auggie", &["--acp"], Some("@augmentcode/auggie"), Some(vec![AcpPresetEnv { name: "AUGMENT_DISABLE_AUTO_UPDATE".into(), label: "Disable Auggie automatic updates".into(), value: Some("1".into()), optional: None }]));
        let draft = draft_from_preset(&p, &BTreeMap::new()).unwrap();
        assert_eq!(draft.env, vec![AcpEnvRow { name: "AUGMENT_DISABLE_AUTO_UPDATE".into(), value: "1".into(), label: Some("Disable Auggie automatic updates".into()), fixed: Some(true), optional: None }]);
    }

    #[test]
    fn names_a_preset_after_its_reviewed_id_and_only_slugs_that_id_on_a_clash() {
        let agy = preset("antigravity", "Google Antigravity", "agy", &["acp"], None, None);
        let claude = preset("claude-agent", "Claude Code (ACP)", "claude-agent-acp", &[], None, None);
        let gemini = preset("gemini", "Gemini CLI", "gemini", &["--acp"], None, None);
        assert_eq!(draft_from_preset(&agy, &BTreeMap::new()).unwrap().id, "antigravity");
        assert_eq!(draft_from_preset(&claude, &BTreeMap::new()).unwrap().id, "claude-agent");
        assert_eq!(draft_from_preset(&gemini, &taken(&["gemini"])).unwrap().id, "gemini-2");
        assert_eq!(draft_from_preset(&agy, &taken(&["antigravity"])).unwrap().id, "antigravity-2");
    }

    #[test]
    fn starts_a_registry_entry_s_draft_from_its_launch() {
        let mut env = BTreeMap::new();
        env.insert("FAST_AGENT_MODEL".to_string(), "codexplan".to_string());
        let agent = AcpRegistryAgent {
            id: "fast-agent".into(),
            name: "fast-agent".into(),
            description: "An agent".into(),
            version: "1.0.0".into(),
            launch: Some(AcpRegistryLaunch { kind: "uvx".into(), command: "uvx".into(), args: vec!["fast-agent-acp==0.10.66".into(), "-x".into()], env }),
        };
        let draft = draft_from_registry(&agent, &BTreeMap::new()).unwrap();
        assert_eq!(draft.name, "fast-agent");
        assert_eq!(draft.id, "fast-agent");
        assert_eq!(draft.command, "uvx");
        assert_eq!(draft.args, "fast-agent-acp==0.10.66\n-x");
        assert_eq!(draft.env, vec![AcpEnvRow { name: "FAST_AGENT_MODEL".into(), value: "codexplan".into(), fixed: Some(true), ..Default::default() }]);
        // An entry that makes no launch for this platform has none.
        let no_launch = AcpRegistryAgent { id: "x".into(), name: "x".into(), ..Default::default() };
        assert!(draft_from_registry(&no_launch, &BTreeMap::new()).is_none());
    }

    #[test]
    fn names_a_registry_draft_after_the_registry_s_id_not_the_runner() {
        let agent = AcpRegistryAgent {
            id: "agoragentic-acp".into(),
            name: "Agoragentic".into(),
            ..Default::default()
        };
        let with_launch = AcpRegistryAgent { launch: Some(AcpRegistryLaunch { kind: "npx".into(), command: "npx".into(), ..Default::default() }), ..agent.clone() };
        assert_eq!(draft_from_registry(&with_launch, &BTreeMap::new()).unwrap().id, "agoragentic-acp");
        let clash = draft_from_registry(&with_launch, &taken(&["agoragentic-acp"])).unwrap().id;
        assert_eq!(clash, "agoragentic-acp-2");
    }

    #[test]
    fn turns_a_draft_into_the_settings_row_every_other_row_takes() {
        let row = draft_to_row(&AcpDraft {
            name: "  Amp  ".into(),
            id: " amp-acp ".into(),
            command: "amp-acp".into(),
            args: "--acp".into(),
            env: vec![AcpEnvRow { name: "A".into(), value: "1".into(), ..Default::default() }, AcpEnvRow { name: "B".into(), value: "".into(), ..Default::default() }],
            auth_method: "".into(),
        });
        assert_eq!(row, AcpAgentRow { id: "amp-acp".into(), name: "Amp".into(), command: "amp-acp".into(), args: "--acp".into(), env: "A=1\nB=".into(), auth_method: "".into() });
    }

    #[test]
    fn refuses_an_id_that_is_empty_malformed_a_built_in_s_or_already_saved() {
        assert!(id_problem("", &BTreeMap::new()).unwrap().contains("Enter"));
        assert!(id_problem("Amp Agent", &BTreeMap::new()).unwrap().contains("lowercase"));
        assert!(id_problem("claude", &BTreeMap::new()).unwrap().contains("built-in"));
        assert!(id_problem("gemini", &taken(&["gemini"])).unwrap().contains("already"));
        assert!(id_problem("amp-acp", &BTreeMap::new()).is_none());
    }

    #[test]
    fn says_a_preset_s_program_is_missing_only_once_the_answer_is_back() {
        let gemini = preset("gemini", "Gemini CLI", "gemini", &["--acp"], Some("pkg"), None);
        let goose = preset("goose", "Goose", "goose", &["acp"], None, None);
        assert!(!preset_missing(&gemini, &BTreeMap::new()));
        assert!(!preset_missing(&gemini, &found(&[("gemini", false)])));
        assert!(preset_missing(&gemini, &found(&[("gemini", false), ("npx", false)])));
        assert!(!preset_missing(&gemini, &found(&[("gemini", false), ("npx", true)])));
        assert!(preset_missing(&goose, &found(&[("goose", false)])));
    }

    #[test]
    fn marks_the_presets_that_stand_for_a_built_in_harness_and_letters_the_rest() {
        assert_eq!(preset_built_in_mark(&preset("claude-agent", "Claude", "x", &[], None, None)), Some("claude"));
        assert_eq!(preset_built_in_mark(&preset("opencode-agent", "OpenCode", "x", &[], None, None)), Some("opencode"));
        assert_eq!(preset_built_in_mark(&preset("gemini", "Gemini", "x", &[], None, None)), None);
        assert_eq!(monogram_of("Google Antigravity"), "GA");
        assert_eq!(monogram_of("fast-agent"), "F");
        assert_eq!(monogram_of("  "), "?");
    }

    #[test]
    fn matches_a_saved_row_by_its_launch_with_no_arguments_said_either_way() {
        let row = AcpAgentRow { id: "amp-acp".into(), name: "Amp".into(), command: "amp-acp".into(), args: "".into(), env: "".into(), auth_method: "".into() };
        assert!(row_has_launch(&row, "amp-acp", &[]));
        assert!(!row_has_launch(&row, "amp-acp", &["--acp".to_string()]));
        let with_args = AcpAgentRow { args: "--acp".into(), ..row };
        assert!(row_has_launch(&with_args, "amp-acp", &["--acp".to_string()]));
    }

    #[test]
    fn says_a_preset_is_already_in_the_list_by_its_id_or_by_the_same_launch() {
        let row = |id: &str, command: &str, args: &str| AcpAgentRow { id: id.into(), name: id.into(), command: command.into(), args: args.into(), env: "".into(), auth_method: "".into() };
        let antigravity = preset("antigravity", "Google Antigravity", "agy", &["acp"], None, None);
        let gemini = preset("gemini", "Gemini CLI", "gemini", &["--acp"], None, None);
        assert!(preset_added(&antigravity, &[row("antigravity", "agy", "acp")]));
        assert!(preset_added(&antigravity, &[row("antigravity-2", "agy", "acp")]));
        assert!(!preset_added(&antigravity, &[row("gemini", "gemini", "--acp")]));
        assert!(!preset_added(&gemini, &[]));
    }

    #[test]
    fn reads_a_registry_agent_from_the_protocol_shape() {
        let agent: AcpRegistryAgent = serde_json::from_value(json!({
            "id": "amp-acp", "name": "Amp", "description": "An agent", "version": "1.0.0",
        })).unwrap();
        assert_eq!(agent.id, "amp-acp");
        assert!(agent.launch.is_none());
    }
}
