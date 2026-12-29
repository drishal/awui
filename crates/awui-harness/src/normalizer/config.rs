//! config.yml's `normalizer:` block resolved with its defaults. Environment variables win
//! over the two provider keys they name. Nothing that reaches a client receives the resolved keys.
//! The source defaults to the chat's own model, which already reads every output it is asked about; a file
//! from before that source existed names an endpoint and keeps its own server.

use std::fmt;

use serde::{Deserialize, Serialize};

use awui_core::config::Env;
use awui_core::user_config::NormalizerFileConfig;

/// A backend id, rather than a model name. The same ids cross settings and tool decisions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NormalizerBackend {
    /// The model of the chat the call is in, then another agent's, then any OpenAI-compatible API.
    Chat,
    Agent,
    OpenaiApi,
    LocalClefFlash,
    CommandCodeJev,
    Jev,
    WorkersAiClefFlash,
}

impl NormalizerBackend {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Agent => "agent",
            Self::OpenaiApi => "openai-api",
            Self::LocalClefFlash => "local-clef-flash",
            Self::CommandCodeJev => "command-code-jev",
            Self::Jev => "jev",
            Self::WorkersAiClefFlash => "workers-ai-clef-flash",
        }
    }

    pub fn of(id: &str) -> Option<Self> {
        Some(match id {
            "chat" => Self::Chat,
            "agent" => Self::Agent,
            "openai-api" => Self::OpenaiApi,
            "local-clef-flash" => Self::LocalClefFlash,
            "command-code-jev" => Self::CommandCodeJev,
            "jev" => Self::Jev,
            "workers-ai-clef-flash" => Self::WorkersAiClefFlash,
            _ => return None,
        })
    }

    /// A chat model writes the facts itself; the others are decision services, which answer closed questions.
    pub fn is_model(self) -> bool { matches!(self, Self::Chat | Self::Agent | Self::OpenaiApi) }
}

impl Default for NormalizerBackend {
    fn default() -> Self {
        Self::Chat
    }
}

impl fmt::Display for NormalizerBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

pub const DEFAULT_JEV_BASE_URL: &str = "https://api.typesafe.ai/v1/systemone";
pub const DEFAULT_JEV_MODEL: &str = "jev-latest";
pub const DEFAULT_MIN_CHOICE: f64 = 0.7;
pub const DEFAULT_MIN_NOUL: f64 = 0.7;
/// The decision model asked for when none is named, on your own server and on Workers AI.
pub const DEFAULT_DECISION_MODEL: &str = "clef-flash";
pub const DEFAULT_REQUESTS_PER_HOUR: u32 = 30;

/// The resolved secrets. They remain server-side even in a diagnostic representation.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct NormalizerKeys {
    pub jev: Option<String>,
    pub command_code: Option<String>,
    pub cloudflare: Option<String>,
    pub api: Option<String>,
}

impl fmt::Debug for NormalizerKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NormalizerKeys")
            .field("jev_set", &self.jev.is_some())
            .field("command_code_set", &self.command_code.is_some())
            .field("cloudflare_set", &self.cloudflare.is_some())
            .field("api_set", &self.api.is_some())
            .finish()
    }
}

/// The settings used for each decision. Read again after every settings save; no restart is needed.
#[derive(Clone, Default, PartialEq)]
pub struct NormalizerConfig {
    pub enabled: bool,
    pub backend: NormalizerBackend,
    pub endpoint: String,
    pub jev_base_url: String,
    pub jev_model: String,
    pub cloudflare_account_id: String,
    pub decision_model: String,
    pub agent_harness: String,
    pub agent_model: String,
    pub api_base_url: String,
    pub api_model: String,
    pub live_progress: bool,
    pub requests_per_hour: u32,
    pub min_choice: f64,
    pub min_noul: f64,
    pub cache: bool,
    /// None means the selected backend's own default (400/2500/1000 ms).
    pub timeout_ms: Option<u64>,
    /// Reserved for a schema-constrained extractor; it gates nothing today.
    pub allow_free_text: bool,
    pub keys: NormalizerKeys,
}

impl fmt::Debug for NormalizerConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NormalizerConfig")
            .field("enabled", &self.enabled)
            .field("backend", &self.backend)
            .field("endpoint", &self.endpoint)
            .field("jev_base_url", &self.jev_base_url)
            .field("jev_model", &self.jev_model)
            .field("decision_model", &self.decision_model)
            .field("agent_harness", &self.agent_harness)
            .field("agent_model", &self.agent_model)
            .field("api_base_url", &self.api_base_url)
            .field("api_model", &self.api_model)
            .field("live_progress", &self.live_progress)
            .field("requests_per_hour", &self.requests_per_hour)
            .field("min_choice", &self.min_choice)
            .field("min_noul", &self.min_noul)
            .field("cache", &self.cache)
            .field("timeout_ms", &self.timeout_ms)
            .finish_non_exhaustive()
    }
}

fn text(value: Option<&str>) -> String {
    value.map(str::trim).unwrap_or("").to_string()
}

fn secret(value: String) -> Option<String> {
    (!value.is_empty()).then_some(value)
}

/// Resolve a file block under the supplied environment, with no process-global reads in tests.
pub fn normalizer_config_of(file: Option<&NormalizerFileConfig>, env: &Env) -> NormalizerConfig {
    let file = file.cloned().unwrap_or_default();
    let jev_base_url = text(file.jev_base_url.as_deref());
    let jev_model = text(file.jev_model.as_deref());
    let env_jev = text(env.get("TYPESAFE_API_KEY"));
    let env_command = text(env.get("CMD_API_KEY"));
    let file_jev = text(file.jev_api_key.as_deref());
    let file_command = text(file.command_code_api_key.as_deref());
    let endpoint = text(file.endpoint.as_deref());
    NormalizerConfig {
        enabled: file.enabled == Some(true),
        backend: file.backend.as_deref().and_then(NormalizerBackend::of).unwrap_or(if endpoint.is_empty() { NormalizerBackend::default() } else { NormalizerBackend::LocalClefFlash }),
        endpoint,
        jev_base_url: if jev_base_url.is_empty() { DEFAULT_JEV_BASE_URL.to_string() } else { jev_base_url },
        jev_model: if jev_model.is_empty() { DEFAULT_JEV_MODEL.to_string() } else { jev_model },
        cloudflare_account_id: text(file.cloudflare_account_id.as_deref()),
        decision_model: text(file.decision_model.as_deref()),
        agent_harness: text(file.agent_harness.as_deref()),
        agent_model: text(file.agent_model.as_deref()),
        api_base_url: text(file.api_base_url.as_deref()),
        api_model: text(file.api_model.as_deref()),
        live_progress: file.live_progress == Some(true),
        requests_per_hour: file.requests_per_hour.unwrap_or(DEFAULT_REQUESTS_PER_HOUR),
        min_choice: file.min_choice_probability.unwrap_or(DEFAULT_MIN_CHOICE),
        min_noul: file.min_noul.unwrap_or(DEFAULT_MIN_NOUL),
        cache: file.cache.unwrap_or(true),
        timeout_ms: file.timeout_ms.and_then(|timeout| u64::try_from(timeout).ok()),
        allow_free_text: file.allow_free_text == Some(true),
        keys: NormalizerKeys {
            jev: secret(if env_jev.is_empty() { file_jev } else { env_jev }),
            command_code: secret(if env_command.is_empty() { file_command } else { env_command }),
            cloudflare: secret(text(file.cloudflare_api_token.as_deref())),
            api: secret(text(file.api_key.as_deref())),
        },
    }
}

/// The same resolved values without any key: `/api/settings` uses these flags only.
pub fn normalizer_public_values(config: &NormalizerConfig) -> serde_json::Value {
    serde_json::json!({
        "normalizerEnabled": config.enabled,
        "normalizerBackend": config.backend,
        "normalizerEndpoint": config.endpoint,
        "normalizerJevBaseUrl": config.jev_base_url,
        "normalizerJevModel": config.jev_model,
        "normalizerCloudflareAccountId": config.cloudflare_account_id,
        "normalizerDecisionModel": config.decision_model,
        "normalizerAgentHarness": config.agent_harness,
        "normalizerAgentModel": config.agent_model,
        "normalizerApiBaseUrl": config.api_base_url,
        "normalizerApiModel": config.api_model,
        "normalizerLiveProgress": config.live_progress,
        "normalizerRequestsPerHour": config.requests_per_hour,
        "normalizerMinChoiceProbability": config.min_choice,
        "normalizerMinNoul": config.min_noul,
        "normalizerCache": config.cache,
        "normalizerTimeoutMs": config.timeout_ms,
        "normalizerAllowFreeText": config.allow_free_text,
        "hasJevKey": config.keys.jev.is_some(),
        "hasCommandCodeKey": config.keys.command_code.is_some(),
        "hasCloudflareToken": config.keys.cloudflare.is_some(),
        "hasNormalizerApiKey": config.keys.api.is_some(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_by_default_with_the_chats_own_model() {
        let config = normalizer_config_of(None, &Env::default());
        assert!(!config.enabled);
        assert_eq!(config.backend, NormalizerBackend::Chat);
        assert_eq!(config.requests_per_hour, 30);
        assert!(!config.live_progress);
        assert_eq!(config.endpoint, "");
        assert_eq!(config.min_choice, 0.7);
        assert_eq!(config.min_noul, 0.7);
        assert!(config.cache);
        assert_eq!(config.timeout_ms, None);
        assert!(config.keys.jev.is_none());
        assert!(config.keys.command_code.is_none());
        assert!(config.keys.cloudflare.is_none());
        assert_eq!(normalizer_public_values(&config)["normalizerBackend"], "chat");
        // A file from before the chat models named only an address.
        let older = NormalizerFileConfig { endpoint: Some("http://127.0.0.1:8000/v1/systemone".into()), ..Default::default() };
        assert_eq!(normalizer_config_of(Some(&older), &Env::default()).backend, NormalizerBackend::LocalClefFlash);
    }

    #[test]
    fn trims_text_applies_defaults_and_lets_environment_keys_win() {
        let file = NormalizerFileConfig {
            enabled: Some(true),
            backend: Some("jev".to_string()),
            jev_base_url: Some("   ".to_string()),
            jev_model: Some(" jev-pinned ".to_string()),
            cloudflare_api_token: Some(" cf-file-key ".to_string()),
            jev_api_key: Some("jev-file-key".to_string()),
            api_key: Some("api-file-key".to_string()),
            command_code_api_key: Some("cmd-file-key".to_string()),
            min_noul: Some(0.8),
            ..Default::default()
        };
        let env = Env::from_pairs(&[("TYPESAFE_API_KEY", " jev-env-key "), ("CMD_API_KEY", " cmd-env-key ")]);
        let config = normalizer_config_of(Some(&file), &env);
        assert!(config.enabled);
        assert_eq!(config.backend, NormalizerBackend::Jev);
        assert_eq!(config.jev_base_url, DEFAULT_JEV_BASE_URL);
        assert_eq!(config.jev_model, "jev-pinned");
        assert_eq!(config.min_noul, 0.8);
        assert_eq!(config.keys.jev.as_deref(), Some("jev-env-key"));
        assert_eq!(config.keys.command_code.as_deref(), Some("cmd-env-key"));
        assert_eq!(config.keys.cloudflare.as_deref(), Some("cf-file-key"));

        // Keys are write-only even in diagnostics and in the public settings projection.
        for secret in ["jev-env-key", "cmd-env-key", "cf-file-key", "api-file-key"] {
            assert!(!format!("{config:?}").contains(secret));
            assert!(!normalizer_public_values(&config).to_string().contains(secret));
        }
        assert_eq!(normalizer_public_values(&config)["hasJevKey"], true);
        assert_eq!(normalizer_public_values(&config)["hasCommandCodeKey"], true);
        assert_eq!(normalizer_public_values(&config)["hasCloudflareToken"], true);
        assert_eq!(normalizer_public_values(&config)["hasNormalizerApiKey"], true);
    }

    #[test]
    fn empty_environment_values_fall_back_to_a_stored_key() {
        let file = NormalizerFileConfig { command_code_api_key: Some("stored-key".to_string()), ..Default::default() };
        let config = normalizer_config_of(Some(&file), &Env::from_pairs(&[("CMD_API_KEY", "  ")]));
        assert_eq!(config.keys.command_code.as_deref(), Some("stored-key"));
        let nobody = normalizer_config_of(None, &Env::from_pairs(&[("CMD_API_KEY", "")]));
        assert!(nobody.keys.command_code.is_none());
    }
}
