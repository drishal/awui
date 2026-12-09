//! A frozen list of known ACP invocations, checked against the vendors' CLI/ACP documentation and the ACP
//! Registry on 2026-12-05 (`src/shared/acp-presets.ts`). An invocation selects a program; it never grants
//! permission to install one. Refresh this snapshot only after reviewing the sources, not by downloading
//! the registry at runtime. Environment entries describe names and values, never stored secrets.

use crate::strings::trim_js;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

/// One environment entry of a preset.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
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

/// A documented ACP authentication method for the Advanced select.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcpAuthMethodHint { pub id: String, pub label: String }

/// A reviewed invocation. Its own CLI on PATH comes first; the unversioned npm package is an explicit fallback.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AcpPreset {
    pub id: String,
    pub name: String,
    pub blurb: String,
    pub bin: String,
    pub args: Vec<String>,
    /// npm package for the `npx -y <package>` fallback, if one is published.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub npx: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<Vec<AcpPresetEnv>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sign_in: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install: Option<String>,
    pub docs: String,
    /// The matching ACP Registry id, for its icon, link and "Added" state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry_id: Option<String>,
    /// ACP auth method ids the vendor documents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_methods: Option<Vec<AcpAuthMethodHint>>,
    /// Shown in the Add dialog's first grid before "Show more".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub featured: Option<bool>,
}

fn env(name: &str, label: &str, optional: Option<bool>, value: Option<&str>) -> Vec<AcpPresetEnv> {
    vec![AcpPresetEnv { name: name.into(), label: label.into(), optional, value: value.map(str::to_string) }]
}
fn auth(entries: &[(&str, &str)]) -> Vec<AcpAuthMethodHint> { entries.iter().copied().map(|(id, label)| AcpAuthMethodHint { id: id.into(), label: label.into() }).collect() }

/// The reviewed snapshot, dated at the top of this module.
pub static ACP_PRESETS: LazyLock<Vec<AcpPreset>> = LazyLock::new(|| vec![
    AcpPreset {
        id: "antigravity".into(), name: "Google Antigravity".into(), blurb: "Google's agent through Antigravity CLI".into(),
        bin: "agy".into(), args: vec!["acp".into()],
        env: Some(env("GEMINI_API_KEY", "Gemini API key (only for the API key method)", Some(true), None)),
        sign_in: Some("Run `agy` once and sign in, or run `agy acp --login`".into()),
        install: Some("Install Antigravity CLI from antigravity.google".into()), docs: "https://antigravity.google/docs/cli/acp/".into(),
        registry_id: Some("antigravity-acp".into()), featured: Some(true),
        auth_methods: Some(auth(&[("oauth-personal", "Google account"), ("oauth-business", "Gemini Enterprise"), ("gemini-api-key", "Gemini API key"), ("agent-platform", "Agent Platform (Vertex AI)")])),
        ..Default::default()
    },
    AcpPreset {
        id: "gemini".into(), name: "Gemini CLI".into(), blurb: "Google's terminal coding agent".into(), bin: "gemini".into(), args: vec!["--acp".into()],
        npx: Some("@google/gemini-cli".into()), env: Some(env("GEMINI_API_KEY", "Gemini API key", Some(true), None)),
        sign_in: Some("Run `gemini` once and sign in, or provide a Gemini API key".into()),
        install: Some("Install Gemini CLI with `npm install -g @google/gemini-cli`".into()), docs: "https://geminicli.com/docs/cli/acp-mode/".into(),
        registry_id: Some("gemini".into()), featured: Some(true),
        auth_methods: Some(auth(&[("oauth-personal", "Google account"), ("gemini-api-key", "Gemini API key"), ("vertex-ai", "Vertex AI")])), ..Default::default()
    },
    AcpPreset {
        id: "qwen".into(), name: "Qwen Code".into(), blurb: "Qwen's terminal coding agent".into(), bin: "qwen".into(), args: vec!["--acp".into()],
        npx: Some("@qwen-code/qwen-code".into()), sign_in: Some("Run `qwen` and finish its sign-in".into()),
        install: Some("Install Qwen Code from its official documentation".into()), docs: "https://github.com/QwenLM/qwen-code".into(),
        registry_id: Some("qwen-code".into()), featured: Some(true), ..Default::default()
    },
    AcpPreset {
        id: "goose".into(), name: "Goose".into(), blurb: "Block's open-source coding agent".into(), bin: "goose".into(), args: vec!["acp".into()],
        sign_in: Some("Run `goose` and configure its provider".into()), install: Some("Install Goose from its official installation guide".into()),
        docs: "https://block.github.io/goose/docs/getting-started/installation/".into(), registry_id: Some("goose".into()), featured: Some(true), ..Default::default()
    },
    AcpPreset {
        id: "cline".into(), name: "Cline".into(), blurb: "Cline's terminal coding agent".into(), bin: "cline".into(), args: vec!["--acp".into()],
        npx: Some("cline".into()), sign_in: Some("Run `cline auth` or sign in from the Cline CLI".into()),
        install: Some("Install Cline with `npm install -g cline`".into()), docs: "https://docs.cline.bot/cline-cli/overview".into(), registry_id: Some("cline".into()), ..Default::default()
    },
    AcpPreset {
        id: "kimi".into(), name: "Kimi Code".into(), blurb: "Moonshot AI's terminal coding agent".into(), bin: "kimi".into(), args: vec!["acp".into()],
        npx: Some("@moonshot-ai/kimi-code".into()), sign_in: Some("Run `kimi` and finish its sign-in".into()),
        install: Some("Install Kimi Code from its official guide".into()), docs: "https://www.kimi.com/code/docs/en/kimi-code-cli/guides/ides".into(), registry_id: Some("kimi-code".into()), ..Default::default()
    },
    AcpPreset {
        id: "mistral-vibe".into(), name: "Mistral Vibe".into(), blurb: "Mistral AI's terminal coding agent".into(), bin: "vibe-acp".into(), args: vec![],
        sign_in: Some("Run `vibe` and configure its provider".into()), install: Some("Install Mistral Vibe from its official guide".into()),
        docs: "https://docs.mistral.ai/vibe/code/use-vibe-in-other-ides".into(), registry_id: Some("mistral-vibe".into()), ..Default::default()
    },
    AcpPreset {
        id: "kilo".into(), name: "Kilo".into(), blurb: "Kilo's terminal coding agent".into(), bin: "kilo".into(), args: vec!["acp".into()],
        npx: Some("@kilocode/cli".into()), sign_in: Some("Run `kilo` and finish its provider setup".into()),
        install: Some("Install Kilo from its official CLI guide".into()), docs: "https://kilo.ai/docs/code-with-ai/platforms/cli-reference".into(), registry_id: Some("kilo".into()), ..Default::default()
    },
    AcpPreset {
        id: "copilot".into(), name: "GitHub Copilot".into(), blurb: "GitHub's terminal coding agent".into(), bin: "copilot".into(), args: vec!["--acp".into()],
        npx: Some("@github/copilot".into()), sign_in: Some("Run `copilot` and sign in with GitHub".into()),
        install: Some("Install GitHub Copilot CLI from its official documentation".into()), docs: "https://docs.github.com/en/copilot/concepts/agents/about-copilot-cli".into(),
        registry_id: Some("github-copilot-cli".into()), featured: Some(true), ..Default::default()
    },
    AcpPreset {
        id: "cursor-agent".into(), name: "Cursor".into(), blurb: "Cursor's terminal coding agent".into(), bin: "cursor-agent".into(), args: vec!["acp".into()],
        sign_in: Some("Run `cursor-agent` and finish its sign-in".into()), install: Some("Install Cursor Agent from its official instructions".into()),
        docs: "https://cursor.com/docs/cli/acp".into(), registry_id: Some("cursor".into()), featured: Some(true), ..Default::default()
    },
    AcpPreset {
        id: "kiro".into(), name: "Kiro CLI".into(), blurb: "AWS's terminal coding agent".into(), bin: "kiro-cli".into(), args: vec!["acp".into()],
        sign_in: Some("Run `kiro-cli` and finish its sign-in".into()), install: Some("Install Kiro CLI from its official documentation".into()),
        docs: "https://kiro.dev/docs/cli/reference/commands/".into(), registry_id: Some("kiro".into()), ..Default::default()
    },
    AcpPreset {
        id: "auggie".into(), name: "Auggie".into(), blurb: "Augment Code's terminal coding agent".into(), bin: "auggie".into(), args: vec!["--acp".into()],
        npx: Some("@augmentcode/auggie".into()), env: Some(env("AUGMENT_DISABLE_AUTO_UPDATE", "Disable Auggie automatic updates", None, Some("1"))),
        sign_in: Some("Run `auggie login` and finish its sign-in".into()), install: Some("Install Auggie from its official documentation".into()),
        docs: "https://docs.augmentcode.com/cli/acp/agent".into(), registry_id: Some("auggie".into()), ..Default::default()
    },
    AcpPreset {
        id: "junie".into(), name: "Junie".into(), blurb: "JetBrains' terminal coding agent".into(), bin: "junie".into(), args: vec!["--acp=true".into()],
        sign_in: Some("Run `junie` and finish its sign-in".into()), install: Some("Install Junie CLI from its official instructions".into()),
        docs: "https://junie.jetbrains.com/docs/junie-cli-acp.html".into(), registry_id: Some("junie".into()), ..Default::default()
    },
    AcpPreset {
        id: "muse-code".into(), name: "Muse Code".into(), blurb: "Meta's terminal coding agent".into(), bin: "muse".into(), args: vec!["acp".into()],
        env: Some(env("MUSE_EXPERIMENTAL_ACP", "Turn on Muse's ACP mode", None, Some("on"))),
        sign_in: Some("Run `muse` and finish its sign-in".into()), install: Some("Install Muse Code from its official instructions".into()),
        docs: "https://agentclientprotocol.com/get-started/registry".into(), registry_id: Some("muse-code".into()), ..Default::default()
    },
    // An existing native harness remains preferable. These bridges are last because they add another protocol layer.
    AcpPreset {
        id: "opencode-agent".into(), name: "OpenCode (ACP)".into(), blurb: "OpenCode's native ACP mode".into(), bin: "opencode".into(), args: vec!["acp".into()],
        sign_in: Some("Run `opencode auth login` in a terminal".into()), install: Some("Install OpenCode from its official guide".into()),
        docs: "https://opencode.ai/docs/acp/".into(), registry_id: Some("opencode".into()), featured: Some(true), ..Default::default()
    },
    AcpPreset {
        id: "claude-agent".into(), name: "Claude Code (ACP)".into(), blurb: "Official adapter for the Claude Agent SDK".into(), bin: "claude-agent-acp".into(), args: vec![],
        npx: Some("@agentclientprotocol/claude-agent-acp".into()), sign_in: Some("Sign in with Claude Code in a terminal".into()),
        install: Some("Install Claude Code from its official guide".into()), docs: "https://agentclientprotocol.com/get-started/agents".into(),
        registry_id: Some("claude-acp".into()), featured: Some(true), ..Default::default()
    },
    AcpPreset {
        id: "codex-agent".into(), name: "Codex (ACP)".into(), blurb: "Official adapter for Codex".into(), bin: "codex-acp".into(), args: vec![],
        npx: Some("@agentclientprotocol/codex-acp".into()), sign_in: Some("Sign in with Codex in a terminal".into()),
        install: Some("Install Codex from its official guide".into()), docs: "https://agentclientprotocol.com/get-started/agents".into(),
        registry_id: Some("codex-acp".into()), featured: Some(true), ..Default::default()
    },
    AcpPreset {
        id: "pi-agent".into(), name: "Pi (ACP)".into(), blurb: "ACP adapter for Pi".into(), bin: "pi-acp".into(), args: vec![],
        npx: Some("pi-acp".into()), sign_in: Some("Sign in with Pi in a terminal".into()), install: Some("Install Pi from its official guide".into()),
        docs: "https://github.com/svkozak/pi-acp".into(), registry_id: Some("pi-acp".into()), ..Default::default()
    },
]);

/// The preset a saved row came from: the same program and arguments, else the same program's first preset.
pub fn preset_for_command(command: &str, args: &[String]) -> Option<&'static AcpPreset> {
    let bin = trim_js(command).split(['\\', '/']).last().unwrap_or("");
    ACP_PRESETS.iter().find(|preset| preset.bin == bin && preset.args.join("\n") == args.join("\n"))
        .or_else(|| ACP_PRESETS.iter().find(|preset| preset.bin == bin))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acp_command::{is_acp_agent_id, BUILT_IN_HARNESS_IDS};
    use std::collections::HashSet;

    #[test]
    fn has_only_valid_distinct_ids_and_complete_public_metadata() {
        let mut ids = HashSet::new();
        for preset in ACP_PRESETS.iter() {
            assert!(is_acp_agent_id(&preset.id));
            assert!(!BUILT_IN_HARNESS_IDS.contains(&preset.id.as_str()));
            assert!(ids.insert(&preset.id));
            assert!(!preset.name.is_empty() && !preset.blurb.is_empty());
            assert!(!preset.bin.is_empty() || preset.npx.is_some());
            assert!(preset.docs.starts_with("https://"));
        }
        assert!(!ids.is_empty());
    }

    #[test]
    fn keeps_native_acp_wrappers_last() {
        assert_eq!(ACP_PRESETS.iter().rev().take(4).rev().map(|preset| preset.id.as_str()).collect::<Vec<_>>(), ["opencode-agent", "claude-agent", "codex-agent", "pi-agent"]);
    }

    #[test]
    fn keeps_optional_gemini_key_and_disables_auggie_updates() {
        let gemini = ACP_PRESETS.iter().find(|preset| preset.id == "gemini").unwrap();
        assert_eq!(gemini.env, Some(env("GEMINI_API_KEY", "Gemini API key", Some(true), None)));
        assert_eq!(ACP_PRESETS.iter().find(|preset| preset.id == "auggie").unwrap().env, Some(env("AUGMENT_DISABLE_AUTO_UPDATE", "Disable Auggie automatic updates", None, Some("1"))));
    }

    #[test]
    fn starts_antigravity_through_its_own_cli() {
        let agy = ACP_PRESETS.iter().find(|preset| preset.id == "antigravity").unwrap();
        assert_eq!(agy.bin, "agy");
        assert_eq!(agy.args, vec!["acp"]);
        assert_eq!(agy.registry_id.as_deref(), Some("antigravity-acp"));
        assert!(agy.npx.is_none());
        assert_eq!(agy.auth_methods.as_ref().unwrap().iter().map(|method| method.id.as_str()).collect::<Vec<_>>(), ["oauth-personal", "oauth-business", "gemini-api-key", "agent-platform"]);
        assert_eq!(preset_for_command("/usr/local/bin/agy", &["acp".into()]).unwrap().id, "antigravity");
    }

    #[test]
    fn keeps_muse_flag_and_links_every_preset() {
        assert_eq!(ACP_PRESETS.iter().find(|preset| preset.id == "muse-code").unwrap().env, Some(env("MUSE_EXPERIMENTAL_ACP", "Turn on Muse's ACP mode", None, Some("on"))));
        assert!(ACP_PRESETS.iter().all(|preset| preset.registry_id.is_some()));
        assert!(ACP_PRESETS.iter().filter(|preset| preset.featured == Some(true)).count() >= 6);
    }

    #[test]
    fn leaves_custom_commands_outside_the_presets() {
        assert!(ACP_PRESETS.iter().all(|preset| preset.id != "custom" && !preset.bin.contains(' ')));
    }
}
