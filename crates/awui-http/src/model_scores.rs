//! The Compare chart's scores (config.yml's `model_scores`, off by default): Stencil's public model catalogue, fetched only
//! while the setting is on and somebody opens Compare, at most once a day, and kept in the state folder. Nothing about the
//! person or their chats is sent. The reference is `src/server/model-scores.ts`; the file on disk is the same one.

use awui_api::{ModelScore, ModelScoresResponse};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MODEL_SCORES_URL: &str = "https://catalog.stencil.so/models.json.zstd";
const FRESH_MS: u64 = 24 * 60 * 60 * 1000;
/// A catalogue that could not be read is not asked again for this long.
const RETRY: Duration = Duration::from_secs(10 * 60);
/// It is about 260 KB packed and 4 MB unpacked now.
const MAX_PACKED: usize = 4 * 1024 * 1024;
const MAX_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Kept { fetched_at: u64, models: Vec<ModelScore> }

pub struct ModelScores {
    file: PathBuf,
    /// When the catalogue was last asked for; held while asking, so there is one download at a time.
    tried: Arc<tokio::sync::Mutex<Option<Instant>>>,
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn kept(file: &std::path::Path) -> Option<Kept> {
    serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()
}

impl ModelScores {
    pub fn open(state_dir: &std::path::Path) -> ModelScores {
        ModelScores { file: state_dir.join("model-scores.json"), tried: Arc::default() }
    }

    /// The scores at once from the kept copy, however old, with a new one read behind it; the first ask waits for the
    /// download.
    pub async fn list(&self) -> ModelScoresResponse {
        let old = kept(&self.file);
        if old.as_ref().is_some_and(|k| now_ms().saturating_sub(k.fetched_at) < FRESH_MS) {
            return ModelScoresResponse { enabled: true, models: old.map(|k| k.models).unwrap_or_default() };
        }
        // Its own task: a client that closes Compare does not cut the download it started.
        let refresh = tokio::spawn(refresh(self.file.clone(), self.tried.clone()));
        let models = match old { Some(old) => old.models, None => refresh.await.ok().flatten().unwrap_or_default() };
        ModelScoresResponse { enabled: true, models }
    }
}

async fn refresh(file: PathBuf, tried: Arc<tokio::sync::Mutex<Option<Instant>>>) -> Option<Vec<ModelScore>> {
    let mut tried = tried.lock().await;
    // Another ask read it while this one waited its turn.
    if let Some(kept) = kept(&file).filter(|k| now_ms().saturating_sub(k.fetched_at) < FRESH_MS) { return Some(kept.models) }
    if tried.is_some_and(|at| at.elapsed() < RETRY) { return None }
    *tried = Some(Instant::now());
    let packed = download().await?;
    let models = tokio::task::spawn_blocking(move || scores_of(&packed)).await.ok().flatten()?;
    let _ = awui_core::state::write_json(&file, &Kept { fetched_at: now_ms(), models: models.clone() }).await;
    Some(models)
}

/// The scored models of a packed catalogue, unpacked no further than its bound.
fn scores_of(packed: &[u8]) -> Option<Vec<ModelScore>> {
    let mut text = String::new();
    zstd::stream::read::Decoder::new(packed).ok()?.take(MAX_BYTES).read_to_string(&mut text).ok()?;
    let models = awui_view::model_frontier::catalogue_scores(&serde_json::from_str(&text).ok()?);
    (!models.is_empty()).then_some(models)
}

async fn download() -> Option<Vec<u8>> {
    let output = tokio::process::Command::from(awui_core::process::command("curl", &[]))
        .args(["-sSfL", "--proto", "=https", "--max-redirs", "3", "--max-time", "20", "--max-filesize", &MAX_PACKED.to_string(), "--", MODEL_SCORES_URL])
        .kill_on_drop(true)
        .output()
        .await
        .ok()?;
    (output.status.success() && output.stdout.len() <= MAX_PACKED).then_some(output.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_packed_catalogue_becomes_its_scored_models_and_anything_else_nothing() {
        let text = r#"{"a":{"models":{"x/claude-opus-5.6":{"name":"Claude Opus 5.6","int":65,"cost":{"input":4,"output":20}},"plain":{"name":"Plain"}}}}"#;
        let models = scores_of(&zstd::encode_all(text.as_bytes(), 3).unwrap()).unwrap();
        assert_eq!(models, [ModelScore { key: "claude-opus-5-6".into(), name: "Claude Opus 5.6".into(), score: 65.0, price: 8.0 }]);
        assert!(scores_of(b"not packed").is_none());
        assert!(scores_of(&zstd::encode_all(&b"{}"[..], 3).unwrap()).is_none(), "a catalogue without scores never replaces a good copy");
    }

    #[tokio::test]
    async fn a_copy_under_a_day_old_answers_without_the_network() {
        let dir = std::env::temp_dir().join(format!("awui-model-scores-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let models = vec![ModelScore { key: "m".into(), name: "M".into(), score: 50.0, price: 1.0 }];
        std::fs::write(dir.join("model-scores.json"), serde_json::to_string(&Kept { fetched_at: now_ms() - 1000, models: models.clone() }).unwrap()).unwrap();
        let scores = ModelScores::open(&dir);
        assert_eq!(scores.list().await, ModelScoresResponse { enabled: true, models });
        assert!(scores.tried.lock().await.is_none(), "nothing was asked for");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
