//! Idempotent mutating requests (`src/server/idempotency.ts`): a client's retry
//! receipt. The first request runs and its answer is replayed for the same key;
//! the same key with another body or route is a mistake. Per process and in memory
//! on purpose: a restart forgets, so the window is short (ten minutes) and the
//! store bounded (1000 answers of 64 KB at most).
use std::collections::HashMap;
use std::sync::Mutex;
use tokio::sync::Notify;

use sha2::{Digest, Sha256};

/// The request header; the same name clients send.
pub const IDEMPOTENCY_HEADER: &str = "idempotency-key";
/// How long an answer may be replayed.
pub const TTL_MS: i64 = 10 * 60 * 1000;
/// How many answers are remembered at once; the oldest leaves first.
pub const MAX_ENTRIES: usize = 1000;
/// An answer larger than this is not remembered (the request still ran, once).
pub const MAX_BODY_BYTES: usize = 64 * 1024;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// A key is the client's own word: long enough to be random, short enough to store.
pub fn key_ok(key: &str) -> bool {
    (8..=128).contains(&key.len())
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '-'))
}

/// Only these have an effect to duplicate.
pub fn mutating(method: &str) -> bool {
    matches!(method, "POST" | "PUT" | "PATCH" | "DELETE")
}

/// The body's digest, so the same key with another body is caught.
pub fn digest(body: &[u8]) -> String {
    Sha256::digest(body)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// What a repeat gets back.
#[derive(Debug, Clone)]
pub struct Answer {
    pub status: u16,
    pub body: Vec<u8>,
    pub content_type: String,
}

#[derive(Debug)]
struct Entry {
    route: String,
    hash: String,
    at: i64,
    answer: Option<Answer>,
    /// The request ran and its answer was too big to keep: a repeat is refused, never run again.
    dropped: bool,
    /// False while the first request still runs: a repeat waits for it, then 409s.
    done: bool,
    /// Insertion order, so the oldest leaves first even when clock readings tie.
    seq: u64,
    wake: std::sync::Arc<Notify>,
}

/// The answers this process remembers.
#[derive(Debug, Default)]
pub struct Idempotency {
    entries: Mutex<HashMap<String, Entry>>,
    next_seq: Mutex<u64>,
}

/// What a request with a key should do next.
#[derive(Debug)]
pub enum Decision {
    /// Run it, then store this key's answer.
    Run { id: String },
    /// A stored answer for the same route and body.
    Replay(Answer),
    /// The key was spent on another route or body.
    Reused,
    /// The answer was too big to keep: 409, never run again.
    NotKept,
    /// The first request with this key is still running: a repeat waits, then 409s.
    InProgress,
}

/// How long a repeat waits for a request that is still running.
pub const WAIT_MS: u64 = 30_000;

impl Idempotency {
    pub fn new() -> Self {
        Self::default()
    }

    /// Look one key up, sweeping expired entries first.
    pub fn begin(&self, who: &str, key: &str, route: &str, hash: &str) -> Decision {
        let Ok(mut entries) = self.entries.lock() else {
            return Decision::Run { id: String::new() };
        };
        let now = now_ms();
        entries.retain(|_, entry| now - entry.at <= TTL_MS);
        let id = format!("{who}\u{0}{key}");
        let seq = self
            .next_seq
            .lock()
            .map(|mut next| {
                *next += 1;
                *next
            })
            .unwrap_or(0);
        if let Some(seen) = entries.get(&id) {
            if seen.route != route || seen.hash != hash {
                return Decision::Reused;
            }
            if seen.dropped {
                return Decision::NotKept;
            }
            if let Some(answer) = &seen.answer {
                return Decision::Replay(answer.clone());
            }
            // A request still running: a repeat waits for it instead of running beside it.
            return Decision::InProgress;
        }
        // Make room before the insert: the oldest answer leaves first, by the order it
        // was stored in (clock readings can tie).
        while entries.len() >= MAX_ENTRIES {
            let Some(oldest) = entries
                .iter()
                .min_by_key(|(_, entry)| entry.seq)
                .map(|(id, _)| id.clone())
            else {
                break;
            };
            entries.remove(&oldest);
        }
        entries.insert(
            id.clone(),
            Entry {
                route: route.to_string(),
                hash: hash.to_string(),
                at: now,
                answer: None,
                dropped: false,
                done: false,
                seq,
                wake: std::sync::Arc::new(Notify::new()),
            },
        );
        Decision::Run { id }
    }

    /// Keep the answer a run produced; an answer above 64 KB is dropped, not remembered.
    pub fn finish(&self, id: &str, status: u16, body: Vec<u8>, content_type: &str) {
        if id.is_empty() {
            return;
        }
        let Ok(mut entries) = self.entries.lock() else {
            return;
        };
        let Some(entry) = entries.get_mut(id) else {
            return;
        };
        entry.done = true;
        entry.wake.notify_waiters();
        if status >= 500 {
            // The request ran and failed; the same key may try again.
            entries.remove(id);
            return;
        }
        if body.len() > MAX_BODY_BYTES {
            entry.dropped = true;
            return;
        }
        entry.answer = Some(Answer {
            status,
            body,
            content_type: content_type.to_string(),
        });
    }

    /// Wait for a first request with this key to finish, at most `WAIT_MS`.
    pub async fn wait_done(&self, who: &str, key: &str) {
        let id = format!("{who}\u{0}{key}");
        let wake = self
            .entries
            .lock()
            .ok()
            .and_then(|entries| entries.get(&id).map(|entry| entry.wake.clone()));
        if let Some(wake) = wake {
            let _ =
                tokio::time::timeout(std::time::Duration::from_millis(WAIT_MS), wake.notified())
                    .await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_replays_and_a_changed_body_is_refused() {
        let store = Idempotency::new();
        let route = "POST /api/chats";
        let first = store.begin("local", "contract.create", route, "abc");
        let Decision::Run { id } = first else {
            panic!("first run")
        };
        store.finish(&id, 201, b"{\"chatId\":\"x\"}".to_vec(), "application/json");
        match store.begin("local", "contract.create", route, "abc") {
            Decision::Replay(answer) => assert_eq!(answer.status, 201),
            other => panic!("expected a replay, got {other:?}"),
        }
        assert!(matches!(
            store.begin("local", "contract.create", route, "other"),
            Decision::Reused
        ));
        assert!(matches!(
            store.begin("local", "contract.create", "POST /api/presence", "abc"),
            Decision::Reused
        ));
    }

    #[test]
    fn a_big_answer_is_not_kept() {
        let store = Idempotency::new();
        let Decision::Run { id } =
            store.begin("local", "contract.big", "POST /api/chats/x/fork", "h")
        else {
            panic!("run")
        };
        store.finish(&id, 201, vec![b'x'; MAX_BODY_BYTES + 1], "application/json");
        assert!(matches!(
            store.begin("local", "contract.big", "POST /api/chats/x/fork", "h"),
            Decision::NotKept
        ));
    }

    #[test]
    fn a_key_shape_is_checked() {
        assert!(key_ok("contract.create"));
        assert!(!key_ok("short"));
        assert!(!key_ok("has space in it"));
    }
}
