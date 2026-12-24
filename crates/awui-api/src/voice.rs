use serde::{Deserialize, Serialize};

pub const VOICE_MAX_BYTES: usize = 12 * 1024 * 1024;
pub const VOICE_MAX_SECONDS: u32 = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum VoiceProvider {
    OpenaiCompatible,
    WhisperCli,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VoiceMode {
    #[default]
    Hold,
    Toggle,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TranscribeVoiceQuery {
    pub mime: String,
    pub duration_ms: Option<u32>,
    pub language: Option<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceTranscript {
    pub text: String,
    pub provider: VoiceProvider,
}
