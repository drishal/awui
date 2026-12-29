//! The decision cache: an identical failure is asked about once, not on every run.
//! Its digest includes backend, model, both thresholds, tool, candidates and a stable
//! fingerprint of the sent output. Only the decision is stored, never the output or request.
//! At most 2,000 entries live in memory, least-recently-used first, and they expire after 7 days.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{ToolDecision, config::NormalizerBackend, redact::CandidatePair};

const TTL_MS: i64 = 7 * 24 * 60 * 60_000;
const MAX_ENTRIES: usize = 2_000;
const SAVE_DELAY: Duration = Duration::from_secs(1);

/// What one call was decided to be: the row's new family, and why.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedDecision {
    pub tool_kind: String,
    pub decided: ToolDecision,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Entry {
    #[serde(flatten)]
    decision: CachedDecision,
    at: i64,
}

/// A decision's identity: changing any part asks the backend again.
pub struct DecisionKeyParts {
    pub backend: NormalizerBackend,
    pub model: String,
    pub min_choice: f64,
    pub min_noul: f64,
    pub tool_name: String,
    pub candidates: Vec<CandidatePair>,
    pub output: String,
}

/// The output's stable shape: last 40 non-empty lines, ASCII digits blanked and
/// whitespace collapsed. Changed run counts collide; different assertion words do not.
pub fn tail_fingerprint(output: &str) -> String {
    let lines: Vec<&str> = output.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    lines[lines.len().saturating_sub(40)..]
        .iter()
        .map(|line| line.chars().map(|c| if c.is_ascii_digit() { '#' } else { c }).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
        // The reference collapses newlines too: this is an ASCII-whitespace split, not
        // Rust's Unicode split_whitespace, and its digest has been checked against node.
        .split(|c: char| c == ' ' || c == '\t' || c == '\r' || c == '\n' || c == '\u{000b}' || c == '\u{000c}')
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn decision_key(parts: &DecisionKeyParts) -> String {
    let candidates: Vec<(&str, &Value)> = parts.candidates.iter().map(|candidate| (candidate.key.as_str(), &candidate.value)).collect();
    let material = [
        parts.backend.as_str().to_string(),
        parts.model.clone(),
        parts.min_choice.to_string(),
        parts.min_noul.to_string(),
        parts.tool_name.clone(),
        serde_json::to_string(&candidates).unwrap_or_else(|_| "[]".to_string()),
        tail_fingerprint(&parts.output),
    ]
    .join("\n");
    let digest = Sha256::digest(material.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[derive(Default)]
struct State {
    entries: VecDeque<(String, Entry)>,
    hits: u64,
    misses: u64,
}

/// Cache state is shared by decisions in flight. File writes are coalesced for one second,
/// and a server with no state folder simply keeps the same bounded cache in memory.
pub struct DecisionCache {
    file: Option<PathBuf>,
    now: Arc<dyn Fn() -> i64 + Send + Sync>,
    state: Mutex<State>,
    loaded: Mutex<bool>,
    ready_lock: tokio::sync::Mutex<()>,
    saving: tokio::sync::Mutex<()>,
    save_pending: AtomicBool,
}

impl DecisionCache {
    pub fn new(file: Option<PathBuf>, now: Arc<dyn Fn() -> i64 + Send + Sync>) -> Self {
        Self {
            file,
            now,
            state: Mutex::new(State::default()),
            loaded: Mutex::new(false),
            ready_lock: tokio::sync::Mutex::new(()),
            saving: tokio::sync::Mutex::new(()),
            save_pending: AtomicBool::new(false),
        }
    }

    pub fn system_time() -> i64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map(|time| time.as_millis() as i64).unwrap_or(0)
    }

    pub fn hits(&self) -> u64 {
        self.state.lock().map(|state| state.hits).unwrap_or(0)
    }

    pub fn misses(&self) -> u64 {
        self.state.lock().map(|state| state.misses).unwrap_or(0)
    }

    fn now(&self) -> i64 {
        (self.now)()
    }

    /// Read saved decisions once. A decision made while the file loads simply misses, as in TS.
    pub async fn ready(&self) {
        let _held = self.ready_lock.lock().await;
        if self.loaded.lock().map(|loaded| *loaded).unwrap_or(true) {
            return;
        }
        if let Some(file) = &self.file {
            let saved = tokio::fs::read_to_string(file).await.ok().and_then(|text| serde_json::from_str::<Value>(&text).ok());
            if let Some(saved) = saved
                && let Some(entries) = saved.get("entries").and_then(Value::as_object)
            {
                let now = self.now();
                let mut state = self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                for (key, raw) in entries {
                    if let Some(entry) = entry_of(raw, now) {
                        state.entries.push_back((key.clone(), entry));
                        while state.entries.len() > MAX_ENTRIES {
                            state.entries.pop_front();
                        }
                    }
                }
            }
        }
        if let Ok(mut loaded) = self.loaded.lock() {
            *loaded = true;
        }
    }

    pub fn get(&self, key: &str) -> Option<CachedDecision> {
        let mut state = self.state.lock().ok()?;
        let Some(index) = state.entries.iter().position(|(candidate, _)| candidate == key) else {
            state.misses += 1;
            return None;
        };
        if self.now() - state.entries[index].1.at >= TTL_MS {
            state.entries.remove(index);
            state.misses += 1;
            return None;
        }
        let (key, entry) = state.entries.remove(index)?;
        let decision = entry.decision.clone();
        // Reinsertion is LRU: a hit moves this key behind every less recently used one.
        state.entries.push_back((key, entry));
        state.hits += 1;
        Some(decision)
    }

    pub fn set(self: &Arc<Self>, key: String, decision: CachedDecision) {
        if let Ok(mut state) = self.state.lock() {
            if let Some(index) = state.entries.iter().position(|(candidate, _)| candidate == &key) {
                state.entries.remove(index);
            }
            state.entries.push_back((key, Entry { decision, at: self.now() }));
            while state.entries.len() > MAX_ENTRIES {
                state.entries.pop_front();
            }
        }
        self.schedule_save();
    }

    fn schedule_save(self: &Arc<Self>) {
        if self.file.is_none() || self.save_pending.swap(true, Ordering::SeqCst) {
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            self.save_pending.store(false, Ordering::SeqCst);
            return;
        };
        let cache = Arc::clone(self);
        runtime.spawn(async move {
            tokio::time::sleep(SAVE_DELAY).await;
            cache.save_pending.store(false, Ordering::SeqCst);
            cache.flush().await;
        });
    }

    /// Write the decisions now. Save failures stay quiet; losing a cache never loses a tool row.
    pub async fn flush(&self) {
        self.save_pending.store(false, Ordering::SeqCst);
        let _held = self.saving.lock().await;
        let Some(file) = &self.file else { return };
        let entries: BTreeMap<String, Entry> = self.state.lock().map(|state| state.entries.iter().cloned().collect()).unwrap_or_default();
        let body = serde_json::json!({"version":1,"entries":entries});
        let _ = awui_core::state::write_json(file, &body).await;
    }
}

/// One saved entry, or None for an old, expired or hand-edited malformed record.
fn entry_of(raw: &Value, now: i64) -> Option<Entry> {
    let entry: Entry = serde_json::from_value(raw.clone()).ok()?;
    if ["test", "command", "other"].contains(&entry.decision.tool_kind.as_str()) && entry.decision.decided.probability.is_some_and(f64::is_finite) && now - entry.at < TTL_MS { Some(entry) } else { None }
}


#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn decision(kind: &str) -> CachedDecision {
        CachedDecision {
            tool_kind: kind.to_string(),
            decided: ToolDecision { by: NormalizerBackend::CommandCodeJev, probability: Some(0.94), field: Some("kind".to_string()), at: 123, ..Default::default() },
        }
    }

    fn clock(at: &Arc<std::sync::atomic::AtomicI64>) -> Arc<dyn Fn() -> i64 + Send + Sync> {
        let at = at.clone();
        Arc::new(move || at.load(Ordering::SeqCst))
    }

    #[test]
    fn fingerprint_uses_the_last_forty_nonempty_lines_and_ignores_counts() {
        let first = (1..=45).map(|n| format!("run {n}\n  failed {n}: expected 2 got 3 ")).collect::<Vec<_>>().join("\n");
        let second = first.replace("failed 6: expected 2 got 3", "failed 96: expected 2 got 3");
        assert_eq!(tail_fingerprint(&first), tail_fingerprint(&second));
        // Separators disappear and every digit becomes '#': the stable shape has 40 identical
        // lines here, while an input with different assertion words keeps its own words.
        assert_eq!(tail_fingerprint("2 failed\n2 passed"), "# failed # passed");
        let bounded = (0..45).map(|n| if n == 0 { "unexpected words\n".to_string() } else { format!("run {n}\n") }).collect::<Vec<_>>().join("\n");
        assert_eq!(tail_fingerprint(&bounded), tail_fingerprint(&bounded.replacen("unexpected words", "", 1)));
        assert_eq!(tail_fingerprint("2 failed\n2 passed"), "# failed # passed");
        assert!(tail_fingerprint(&first).starts_with("run ##"));
        assert_ne!(tail_fingerprint("failure 1"), tail_fingerprint("different 1"));
    }

    #[test]
    fn digest_covers_thresholds_tools_candidates_and_the_sent_output() {
        let parts = DecisionKeyParts {
            backend: NormalizerBackend::CommandCodeJev,
            model: "jev".to_string(),
            min_choice: 0.7,
            min_noul: 0.7,
            tool_name: "bash".to_string(),
            candidates: vec![CandidatePair { key: "runner".to_string(), value: json!("vitest") }],
            output: "2 failed\n2 passed".to_string(),
        };
        let key = decision_key(&parts);
        assert_eq!(key.len(), 64);
        assert_eq!(key, decision_key(&DecisionKeyParts {
            backend: parts.backend,
            model: parts.model.clone(),
            min_choice: parts.min_choice,
            min_noul: parts.min_noul,
            tool_name: parts.tool_name.clone(),
            candidates: parts.candidates.clone(),
            output: "9 failed\n9 passed".to_string(),
        }));
        let changed = DecisionKeyParts {
            backend: parts.backend,
            model: parts.model.clone(),
            min_choice: 0.8,
            min_noul: parts.min_noul,
            tool_name: parts.tool_name.clone(),
            candidates: parts.candidates.clone(),
            output: parts.output.clone(),
        };
        assert_ne!(key, decision_key(&changed));
    }

    #[tokio::test]
    async fn expires_lru_and_never_saves_output() {
        let at = Arc::new(std::sync::atomic::AtomicI64::new(1_000));
        static NEXT_FILE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let file = std::env::temp_dir().join(format!("awui-normalizer-cache-{}-{}.json", std::process::id(), NEXT_FILE.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
        struct TestFile(std::path::PathBuf);
        impl Drop for TestFile { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
        let file = TestFile(file);
        let file = file.0.clone();
        let cache = Arc::new(DecisionCache::new(Some(file.clone()), clock(&at)));
        cache.set("one".to_string(), decision("test"));
        assert_eq!(cache.get("one").unwrap().tool_kind, "test");
        assert_eq!(cache.hits(), 1);
        assert!(cache.get("missing").is_none());
        assert_eq!(cache.misses(), 1);
        at.store(1_000 + TTL_MS, Ordering::SeqCst);
        assert!(cache.get("one").is_none());
        at.store(1_000, Ordering::SeqCst);
        for n in 0..=MAX_ENTRIES {
            cache.set(format!("key-{n}"), decision("command"));
        }
        assert_eq!(cache.state.lock().unwrap().entries.len(), MAX_ENTRIES);
        assert!(cache.state.lock().unwrap().entries.front().is_some_and(|(key, _)| key == "key-1"));
        cache.flush().await;
        let saved = std::fs::read_to_string(&file).unwrap();
        assert!(saved.contains("toolKind"));
        assert!(!saved.contains("2 failed"));
        assert!(!saved.contains("output"));
        let loaded = DecisionCache::new(Some(file.clone()), clock(&at));
        loaded.ready().await;
        assert_eq!(loaded.state.lock().unwrap().entries.len(), MAX_ENTRIES);
        drop(file);
    }

    #[test]
    fn malformed_or_expired_saved_entries_are_ignored() {
        let at = 1_000;
        assert!(entry_of(&json!({"toolKind":"test","at":at,"decided":{"by":"command-code-jev","probability":0.9,"at":at}}), at).is_some());
        assert!(entry_of(&json!({"toolKind":"test","at":at-TTL_MS,"decided":{"by":"command-code-jev","probability":0.9,"at":at}}), at).is_none());
        assert!(entry_of(&json!({"toolKind":"test","at":at,"decided":{"by":"command-code-jev","probability":"sure","at":at}}), at).is_none());
        assert!(entry_of(&json!({"toolKind":"edit","at":at,"decided":{"by":"command-code-jev","probability":0.9,"at":at}}), at).is_none());
    }
}
