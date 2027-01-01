//! The raw dictation route and its memory-only providers. Keep wire behavior in step with voice.ts.
use std::{path::{Path, PathBuf}, process::Stdio, time::Duration};

use awui_api::{SpeakVoiceRequest, TranscribeVoiceQuery, VoiceMode, VoiceProvider, VoiceTranscript, VOICE_MAX_BYTES, VOICE_MAX_SECONDS, VOICE_SPEAK_MAX_CHARS};
use awui_core::user_config::{VoiceFileConfig, valid_voice_language};
use axum::{Json, extract::{Request, State}, http::{StatusCode, header}, response::{IntoResponse, Response}};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::app::{AppState, error_response, require_grant, trusted_of};

const MAX_REPLY: usize = 256 * 1024;
type VoiceError = (StatusCode, &'static str, &'static str);
const UNSUPPORTED: VoiceError = (StatusCode::UNSUPPORTED_MEDIA_TYPE, "unsupported_audio", "Unsupported audio type");
const INVALID: VoiceError = (StatusCode::BAD_REQUEST, "invalid_request", "Invalid recording request");
const TOO_LONG: VoiceError = (StatusCode::UNPROCESSABLE_ENTITY, "recording_too_long", "Recordings can be up to 5 minutes");
const TOO_LARGE: VoiceError = (StatusCode::PAYLOAD_TOO_LARGE, "audio_too_large", "Recordings can be up to 12 MB");
const EMPTY: VoiceError = (StatusCode::BAD_REQUEST, "empty_audio", "The recording is empty");
const FAILED: VoiceError = (StatusCode::BAD_GATEWAY, "voice_failed", "The transcription provider could not transcribe the recording");
const REJECTED: VoiceError = (StatusCode::BAD_GATEWAY, "voice_failed", "The transcription provider rejected the recording");
const UNCONFIGURED: VoiceError = (StatusCode::CONFLICT, "voice_not_configured", "Configure a transcription provider in Settings → Voice");
const SPEAK_OFF: VoiceError = (StatusCode::CONFLICT, "voice_off", "Reading aloud is not set up");
const SPEAK_FAILED: VoiceError = (StatusCode::BAD_GATEWAY, "voice_failed", "The speech provider could not read this aloud");
const SPEAK_MAX_BYTES: usize = 16 * 1024 * 1024;

fn audio_format(mime: &str) -> Option<(&'static str, &'static str)> {
    match mime {
        "audio/webm" => Some(("webm", "matroska")),
        "audio/ogg" => Some(("ogg", "ogg")),
        "audio/wav" => Some(("wav", "wav")),
        "audio/mp4" => Some(("mp4", "mov")),
        "audio/mpeg" => Some(("mp3", "mp3")),
        _ => None,
    }
}

fn executable(name: &str) -> Option<PathBuf> {
    let name = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|dir| !dir.as_os_str().is_empty())
        .filter_map(|dir| std::path::absolute(dir.join(&name)).ok())
        .find(|file| {
            let Ok(meta) = file.metadata() else { return false; };
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if meta.permissions().mode() & 0o111 == 0 { return false; }
            }
            meta.is_file()
        })
}

enum Provider {
    OpenAi,
    Whisper { cli: PathBuf, ffmpeg: PathBuf },
}

fn resolve(voice: &VoiceFileConfig) -> Option<Provider> {
    match voice.provider? {
        VoiceProvider::OpenaiCompatible if !voice.endpoint.is_empty() && !voice.model.is_empty() => Some(Provider::OpenAi),
        VoiceProvider::WhisperCli if Path::new(&voice.whisper_model).is_absolute() => {
            Some(Provider::Whisper { cli: executable("whisper-cli")?, ffmpeg: executable("ffmpeg")? })
        }
        _ => None,
    }
}

pub(crate) fn config(state: &AppState) -> Option<VoiceFileConfig> {
    // Fail closed on an invalid live file rather than sending audio to an old destination.
    awui_core::user_config::read_user_config(state.config().config_dir.as_deref()).ok().flatten()?.config.voice
}

pub(crate) fn voice_mode(voice: Option<&VoiceFileConfig>) -> Option<VoiceMode> {
    let voice = voice?;
    resolve(voice).map(|_| voice.shortcut_mode)
}

/// Reading aloud needs the OpenAI-compatible provider, an endpoint and a speak model.
pub(crate) fn speaks(voice: Option<&VoiceFileConfig>) -> bool {
    voice.is_some_and(|voice| {
        voice.provider == Some(VoiceProvider::OpenaiCompatible) && !voice.endpoint.is_empty() && !voice.speak_model.is_empty()
    })
}

fn query(req: &Request) -> Result<TranscribeVoiceQuery, VoiceError> {
    let mut mime = Vec::new();
    let mut duration = Vec::new();
    let mut language = Vec::new();
    let mut extra = false;
    for (key, value) in url::form_urlencoded::parse(req.uri().query().unwrap_or_default().as_bytes()) {
        match key.as_ref() {
            "mime" => mime.push(value),
            "durationMs" => duration.push(value),
            "language" => language.push(value),
            _ => extra = true,
        }
    }
    let [mime] = mime.as_slice() else { return Err(UNSUPPORTED); };
    let content_type = req.headers().get(header::CONTENT_TYPE).and_then(|header| header.to_str().ok()).unwrap_or_default();
    let container = content_type.split(';').next().unwrap_or_default().trim();
    if audio_format(mime).is_none() || !container.eq_ignore_ascii_case(mime) {
        return Err(UNSUPPORTED);
    }
    let duration_ms = match duration.as_slice() {
        [] => None,
        [value] if !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()) => {
            let value = value.trim_start_matches('0');
            if value.is_empty() { return Err(INVALID); }
            let value = value.parse::<u32>().map_err(|_| TOO_LONG)?;
            if value > VOICE_MAX_SECONDS * 1000 { return Err(TOO_LONG); }
            Some(value)
        }
        _ => return Err(INVALID),
    };
    let language = match language.as_slice() {
        [] => None,
        [value] if valid_voice_language(value.trim()) => Some(value.trim().to_string()),
        _ => return Err(INVALID),
    };
    if extra { return Err(INVALID); }
    Ok(TranscribeVoiceQuery { mime: mime.to_string(), duration_ms, language })
}

pub(crate) async fn transcribe(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    match transcribe_request(&state, req).await {
        Ok(result) => Json(result).into_response(),
        Err((status, code, message)) => error_response(status, code, message, None),
    }
}

const SPEAK_TYPES: [&str; 5] = ["audio/mpeg", "audio/wav", "audio/x-wav", "audio/ogg", "audio/aac"];

pub(crate) async fn speak(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    match speak_request(&state, req).await {
        Ok((audio, content_type)) => {
            let mut response = Response::new(axum::body::Body::from(audio));
            if let Ok(value) = header::HeaderValue::from_str(&content_type) {
                response.headers_mut().insert(header::CONTENT_TYPE, value);
            }
            response.headers_mut().insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-store"));
            response
        }
        Err((status, code, message)) => error_response(status, code, message, None),
    }
}

async fn speak_request(state: &AppState, req: Request) -> Result<(Vec<u8>, String), VoiceError> {
    let is_json = req.headers().get(header::CONTENT_TYPE).and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case("application/json"));
    let bytes = if is_json {
        let body = crate::app::read_limited(req, 1024 * 1024).await.map_err(|_| (StatusCode::PAYLOAD_TOO_LARGE, "bad_request", "Request too large"))?;
        if body.oversized { return Err((StatusCode::PAYLOAD_TOO_LARGE, "bad_request", "Request too large")); }
        body.bytes.to_vec()
    } else {
        Vec::new()
    };
    let request: SpeakVoiceRequest = if is_json && !bytes.is_empty() {
        let body: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| (StatusCode::BAD_REQUEST, "bad_request", "Malformed request"))?;
        serde_json::from_value(body).map_err(|_| (StatusCode::BAD_REQUEST, "invalid_request", "Expected a JSON object with a text"))?
    } else {
        SpeakVoiceRequest { text: String::new(), format: None }
    };
    let text = speak_text(&request)?;
    let voice = config(state).filter(|voice| speaks(Some(voice))).ok_or(SPEAK_OFF)?;
    let format = request.format.unwrap_or(awui_api::SpeakFormat::Mp3);
    tokio::task::spawn_blocking(move || speak_openai(&voice, &text, format)).await.map_err(|_| SPEAK_FAILED)?
}

/// The schema's rules for a spoken reply: trimmed text of 1 to 4000 characters.
fn speak_text(request: &SpeakVoiceRequest) -> Result<String, VoiceError> {
    let text = request.text.trim();
    if text.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "invalid_request", "String must contain at least 1 character(s)"));
    }
    if text.encode_utf16().count() > VOICE_SPEAK_MAX_CHARS {
        return Err((StatusCode::BAD_REQUEST, "invalid_request", "String must contain at most 4000 character(s)"));
    }
    Ok(text.to_owned())
}

async fn transcribe_request(state: &AppState, req: Request) -> Result<VoiceTranscript, VoiceError> {
    let query = query(&req)?;
    if req.headers().get(header::CONTENT_ENCODING).is_some_and(|header| !header.as_bytes().eq_ignore_ascii_case(b"identity")) {
        return Err(UNSUPPORTED);
    }
    let audio = if req.headers().contains_key(header::CONTENT_LENGTH) {
        let body = crate::app::read_limited(req, VOICE_MAX_BYTES).await.map_err(|_| TOO_LARGE)?;
        if body.oversized { return Err(TOO_LARGE); }
        body.bytes
    } else {
        axum::body::to_bytes(req.into_body(), VOICE_MAX_BYTES).await.map_err(|_| TOO_LARGE)?
    };
    if audio.is_empty() { return Err(EMPTY); }
    let voice = config(state).ok_or(UNCONFIGURED)?;
    let provider = resolve(&voice).ok_or(UNCONFIGURED)?;
    let (ext, demuxer) = audio_format(&query.mime).ok_or(UNSUPPORTED)?;
    let (text, provider) = match provider {
        Provider::OpenAi => (
            tokio::task::spawn_blocking(move || openai_transcript(&voice, &query, &audio, ext)).await.map_err(|_| FAILED)??,
            VoiceProvider::OpenaiCompatible,
        ),
        Provider::Whisper { cli, ffmpeg } => (
            tokio::time::timeout(Duration::from_secs(120), whisper_transcript(&voice, &query, &audio, &cli, &ffmpeg, demuxer))
                .await.map_err(|_| FAILED)??,
            VoiceProvider::WhisperCli,
        ),
    };
    let trimmed = text.trim();
    let text = if trimmed.chars().count() > 20_000 {
        trimmed.chars().take(19_999).chain(std::iter::once('…')).collect()
    } else {
        trimmed.to_owned()
    };
    Ok(VoiceTranscript { text, provider })
}

fn speak_openai(voice: &VoiceFileConfig, input: &str, format: awui_api::SpeakFormat) -> Result<(Vec<u8>, String), VoiceError> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(60)))
        .build().into();
    let endpoint = format!("{}/audio/speech", voice.endpoint.trim_end_matches('/'));
    let body = serde_json::json!({
        "model": voice.speak_model,
        "voice": voice.speak_voice.as_deref().unwrap_or("alloy"),
        "input": input,
        "response_format": format.as_str(),
    }).to_string();
    let mut request = agent.post(&endpoint).header("content-type", "application/json");
    if !voice.api_key.is_empty() { request = request.header("authorization", &format!("Bearer {}", voice.api_key)); }
    let mut response = request.send(body.as_bytes()).map_err(|_| SPEAK_FAILED)?;
    let content_type = response.headers().get(header::CONTENT_TYPE).and_then(|value| value.to_str().ok())
        .unwrap_or_default().trim().to_ascii_lowercase();
    if !response.status().is_success() || !SPEAK_TYPES.iter().any(|allowed| content_type.starts_with(allowed)) {
        return Err(SPEAK_FAILED);
    }
    let audio = response.body_mut().with_config().limit(SPEAK_MAX_BYTES as u64).read_to_vec().map_err(|_| SPEAK_FAILED)?;
    Ok((audio, content_type.split(';').next().unwrap_or("audio/mpeg").trim().to_string()))
}

fn openai_transcript(voice: &VoiceFileConfig, query: &TranscribeVoiceQuery, audio: &[u8], ext: &str) -> Result<String, VoiceError> {
    let boundary = format!("awui-{:032x}", rand::random::<u128>());
    let language = query.language.as_deref().or(voice.language.as_deref()).unwrap_or("auto");
    let mut body = Vec::with_capacity(audio.len() + 4096);
    for (key, value) in [("model", voice.model.as_str()), ("response_format", "json"), ("language", language)] {
        if key == "language" && value == "auto" { continue; }
        body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{key}\"\r\n\r\n{value}\r\n").as_bytes());
    }
    body.extend_from_slice(format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"recording.{ext}\"\r\nContent-Type: {}\r\n\r\n",
        query.mime
    ).as_bytes());
    body.extend_from_slice(audio);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(45)))
        .build().into();
    let endpoint = format!("{}/audio/transcriptions", voice.endpoint.trim_end_matches('/'));
    let mut request = agent.post(&endpoint).header("content-type", &format!("multipart/form-data; boundary={boundary}"));
    if !voice.api_key.is_empty() { request = request.header("authorization", &format!("Bearer {}", voice.api_key)); }
    let mut response = request.send(body).map_err(|_| FAILED)?;
    if !response.status().is_success() { return Err(REJECTED); }
    let response = response.body_mut().with_config().limit(MAX_REPLY as u64).read_to_string().map_err(|_| FAILED)?;
    let mut response = serde_json::from_str::<std::collections::BTreeMap<String, serde_json::Value>>(&response).map_err(|_| FAILED)?;
    match response.remove("text") {
        Some(serde_json::Value::String(text)) if !voice.api_key.is_empty() => Ok(text.replace(&voice.api_key, "[redacted]")),
        Some(serde_json::Value::String(text)) => Ok(text),
        _ => Err(FAILED),
    }
}

async fn whisper_transcript(
    voice: &VoiceFileConfig, query: &TranscribeVoiceQuery, audio: &[u8], cli: &Path, ffmpeg: &Path, demuxer: &str,
) -> Result<String, VoiceError> {
    let max_seconds = VOICE_MAX_SECONDS.to_string();
    let pcm = audio_command(ffmpeg, &[
        "-nostdin", "-hide_banner", "-loglevel", "error", "-protocol_whitelist", "pipe",
        "-f", demuxer, "-i", "pipe:0", "-map", "0:a:0", "-t", &max_seconds, "-ac", "1", "-ar", "16000",
        "-c:a", "pcm_s16le", "-f", "s16le", "pipe:1",
    ], audio, 32_000 * VOICE_MAX_SECONDS as usize).await?;
    let wav = wav_for_whisper(pcm)?;
    let language = query.language.as_deref().or(voice.language.as_deref()).unwrap_or("auto");
    let language = language.split('-').next().unwrap_or("auto");
    let text = audio_command(cli, &["-m", &voice.whisper_model, "-f", "-", "-l", language, "-nt", "-np"], &wav, MAX_REPLY).await?;
    Ok(String::from_utf8_lossy(&text).into_owned())
}

/// The CLI sizes its decoded buffers from the WAV frame count, so give stdin a concrete length.
fn wav_for_whisper(pcm: Vec<u8>) -> Result<Vec<u8>, VoiceError> {
    if pcm.is_empty() || pcm.len() % 2 != 0 { return Err(FAILED); }
    let size = pcm.len() as u32;
    let mut wav = Vec::with_capacity(44 + pcm.len());
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + size).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // Mono
    wav.extend_from_slice(&16_000u32.to_le_bytes());
    wav.extend_from_slice(&32_000u32.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&size.to_le_bytes());
    wav.extend(pcm);
    Ok(wav)
}

async fn audio_command(path: &Path, args: &[&str], audio: &[u8], limit: usize) -> Result<Vec<u8>, VoiceError> {
    let mut command = tokio::process::Command::new(path);
    awui_core::process::hide_async_window(&mut command);
    let mut child = command.args(args).kill_on_drop(true)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|_| FAILED)?;
    let mut stdin = child.stdin.take().ok_or(FAILED)?;
    let mut stdout = child.stdout.take().ok_or(FAILED)?.take((limit + 1) as u64);
    let mut bytes = Vec::new();
    let (_, _) = tokio::try_join!(
        async move { stdin.write_all(audio).await.map_err(|_| FAILED) },
        async { stdout.read_to_end(&mut bytes).await.map_err(|_| FAILED) },
    )?;
    if bytes.len() > limit || !child.wait().await.map_err(|_| FAILED)?.success() {
        return Err(FAILED);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, body::Body, routing::post};

    #[test]
    fn validates_raw_audio_query() {
        fn parse(params: &str, mime: &str) -> Result<TranscribeVoiceQuery, VoiceError> {
            let request = Request::builder().uri(format!("/api/voice/transcribe?{params}"))
                .header(header::CONTENT_TYPE, mime).body(Body::empty()).unwrap();
            query(&request)
        }
        let params = "mime=audio%2Fwebm";
        let parsed = parse(&format!("{params}&durationMs=300000&language=pt-BR"), "audio/webm;codecs=opus").unwrap();
        assert_eq!(parsed.duration_ms, Some(300_000));
        assert_eq!(parsed.language.as_deref(), Some("pt-BR"));
        assert_eq!(parse(&format!("{params}&durationMs=300001"), "audio/webm"), Err(TOO_LONG));
        assert_eq!(parse(&format!("{params}&mime=audio%2Fwebm"), "audio/webm"), Err(UNSUPPORTED));
        assert_eq!(parse(params, "audio/mp4"), Err(UNSUPPORTED));
        assert_eq!(parse(&format!("{params}&language=123"), "audio/webm"), Err(INVALID));
        assert_eq!(parse(&format!("{params}&unknown=x"), "audio/webm"), Err(INVALID));
    }

    #[tokio::test]
    async fn sends_bounded_multipart_and_masks_a_reflected_key() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/v1", listener.local_addr().unwrap());
        let router = Router::new().route("/v1/audio/transcriptions", post(|req: Request| async move {
            assert_eq!(req.headers()[header::AUTHORIZATION], "Bearer fixture-key");
            assert!(req.headers()[header::CONTENT_TYPE].to_str().unwrap().starts_with("multipart/form-data; boundary="));
            let body = axum::body::to_bytes(req.into_body(), 4096).await.unwrap();
            let body = std::str::from_utf8(&body).unwrap();
            for part in ["name=\"model\"\r\n\r\nfixture-model", "name=\"language\"\r\n\r\nen",
                "name=\"response_format\"\r\n\r\njson", "filename=\"recording.webm\"", "\r\n\r\nfixture-audio\r\n"] {
                assert!(body.contains(part), "{part}");
            }
            Json(serde_json::json!({"text": "Transcript fixture-key"}))
        }));
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let answer = tokio::task::spawn_blocking(move || {
            let config = VoiceFileConfig {
                endpoint, model: "fixture-model".into(), api_key: "fixture-key".into(), ..Default::default()
            };
            let query = TranscribeVoiceQuery { mime: "audio/webm".into(), duration_ms: None, language: Some("en".into()) };
            openai_transcript(&config, &query, b"fixture-audio", "webm")
        }).await.unwrap();
        server.abort();
        assert_eq!(answer, Ok("Transcript [redacted]".to_string()));
    }

    #[tokio::test]
    async fn speaks_json_to_the_endpoint_with_the_allowed_type_and_key() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/v1", listener.local_addr().unwrap());
        let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let router = Router::new()
            .route("/v1/audio/speech", post(move |req: Request| { let count = count.clone(); async move {
                assert_eq!(req.headers()[header::AUTHORIZATION], "Bearer fixture-key");
                assert!(req.headers()[header::CONTENT_TYPE].to_str().unwrap().starts_with("application/json"));
                let body = axum::body::to_bytes(req.into_body(), 4096).await.unwrap();
                let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
                assert_eq!(body["model"], "tts-1");
                assert_eq!(body["input"], "Read this.");
                let wanted = if count.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 { "mp3" } else { "wav" };
                assert_eq!(body["response_format"], wanted);
                assert_eq!(body["voice"], "nova");
                ([(header::CONTENT_TYPE, "audio/wav; charset=binary")], b"RIFF-audio".to_vec())
            } }))
            .route("/v1/html/audio/speech", post(|| async { ([(header::CONTENT_TYPE, "text/html")], b"<p>no</p>".to_vec()) }))
            .route("/v1/fail/audio/speech", post(|| async { (StatusCode::INTERNAL_SERVER_ERROR, b"provider body".to_vec()) }));
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let config = VoiceFileConfig {
            endpoint, model: "whisper".into(), provider: Some(VoiceProvider::OpenaiCompatible),
            speak_model: "tts-1".into(), speak_voice: Some("nova".into()),
            api_key: "fixture-key".into(), ..Default::default()
        };
        assert!(speaks(Some(&config)));
        let voice = config.clone();
        let answer = tokio::task::spawn_blocking(move || speak_openai(&voice, "Read this.", awui_api::SpeakFormat::Mp3)).await.unwrap();
        assert_eq!(answer, Ok((b"RIFF-audio".to_vec(), "audio/wav".to_string())));
        let wav_voice = config.clone();
        let wav = tokio::task::spawn_blocking(move || speak_openai(&wav_voice, "Read this.", awui_api::SpeakFormat::Wav)).await.unwrap();
        assert_eq!(wav, Ok((b"RIFF-audio".to_vec(), "audio/wav".to_string())));
        assert_eq!(awui_api::SpeakFormat::Wav.as_str(), "wav");
        let html = VoiceFileConfig { endpoint: format!("{}/html", config.endpoint), ..config.clone() };
        let answer = tokio::task::spawn_blocking(move || speak_openai(&html, "Read this.", awui_api::SpeakFormat::Mp3)).await.unwrap();
        assert_eq!(answer, Err(SPEAK_FAILED));
        let failed = VoiceFileConfig { endpoint: format!("{}/fail", config.endpoint), ..config };
        let answer = tokio::task::spawn_blocking(move || speak_openai(&failed, "Read this.", awui_api::SpeakFormat::Mp3)).await.unwrap();
        assert_eq!(answer, Err(SPEAK_FAILED));
        server.abort();
        let mut not_set = VoiceFileConfig { speak_model: "tts-1".into(), endpoint: "http://127.0.0.1:1/v1".into(), ..Default::default() };
        assert!(!speaks(Some(&not_set)), "the provider must be openai-compatible");
        not_set.provider = Some(VoiceProvider::WhisperCli);
        assert!(!speaks(Some(&not_set)));
        not_set.provider = Some(VoiceProvider::OpenaiCompatible);
        not_set.endpoint.clear();
        assert!(!speaks(Some(&not_set)));
        not_set.endpoint = "http://127.0.0.1:1/v1".into();
        not_set.speak_model.clear();
        assert!(!speaks(Some(&not_set)));
    }

    #[test]
    fn spoken_text_is_trimmed_and_bounded_like_the_schema() {
        let ok = speak_text(&SpeakVoiceRequest { text: "  hello  ".into(), format: None }).unwrap();
        assert_eq!(ok, "hello");
        assert_eq!(speak_text(&SpeakVoiceRequest { text: "   ".into(), format: None }).unwrap_err().1, "invalid_request");
        let long = "x".repeat(VOICE_SPEAK_MAX_CHARS + 1);
        assert_eq!(speak_text(&SpeakVoiceRequest { text: long, format: None }).unwrap_err().2, "String must contain at most 4000 character(s)");
        let wav: SpeakVoiceRequest = serde_json::from_str(r#"{"text":"x","format":"wav"}"#).unwrap();
        assert_eq!(wav.format, Some(awui_api::SpeakFormat::Wav));
        assert!(serde_json::from_str::<SpeakVoiceRequest>(r#"{"text":"x","format":"ogg"}"#).is_err());
        assert!(serde_json::from_str::<SpeakVoiceRequest>(r#"{"text":"x","extra":true}"#).is_err());
        assert!(speak_text(&SpeakVoiceRequest { text: "x".repeat(VOICE_SPEAK_MAX_CHARS), format: None }).is_ok());
    }
}
