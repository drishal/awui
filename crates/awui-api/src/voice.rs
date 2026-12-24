use serde::{Deserialize, Serialize};

pub const VOICE_MAX_BYTES: usize = 12 * 1024 * 1024;
pub const VOICE_MAX_SECONDS: u32 = 300;
pub const VOICE_SPEAK_MAX_CHARS: usize = 4000;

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

/// The audio container a reading asks the speech provider for; absent means `mp3`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SpeakFormat {
    Mp3,
    Wav,
}

impl SpeakFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mp3 => "mp3",
            Self::Wav => "wav",
        }
    }
}

/// The spoken text a reply sends to `POST /api/voice/speak`; the schema also refuses unknown fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpeakVoiceRequest {
    pub text: String,
    #[serde(default)]
    pub format: Option<SpeakFormat>,
}
