//! Pure bookkeeping for the later task-host surface: the replay ring a reconnecting
//! peer resyncs from, the `attach` ring items it catches up with, and open-key
//! idempotency so a duplicate open returns the peer's first task, never a new id.
//! No async, no RPC, no session, no locks: callers own every channel and store.

use std::collections::HashMap;

/// Per-ring caps, shared by every ring in this module.
pub const RING_MAX_EVENTS: usize = 2000;
pub const RING_MAX_BYTES: usize = 8 * 1024 * 1024;

/// One replayable event: its sequence number and its payload, stored as bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RingEvent {
    pub seq: u64,
    pub payload: Vec<u8>,
}

/// A reconnect resync: the events from `after_seq + 1` on, and what the peer must
/// discard when the ring already moved past it (`gap` set, `events` empty).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replay {
    pub events: Vec<RingEvent>,
    /// Set when `after_seq + 1` falls before the oldest retained seq.
    pub gap: bool,
}

/// A bounded event replay ring.
#[derive(Debug, Default, Clone)]
pub struct ReplayBuffer {
    events: Vec<RingEvent>,
    /// Total payload bytes currently retained.
    bytes: usize,
    next_seq: u64,
}

impl ReplayBuffer {
    pub fn new() -> Self {
        Self { events: Vec::new(), bytes: 0, next_seq: 0 }
    }

    /// Record one event under the ring's next sequence number.
    /// A payload past the ring's byte cap is live-emitted only: never stored,
    /// but it still consumes a sequence number.
    pub fn record(&mut self, payload: Vec<u8>) -> u64 {
        let seq = self.next_seq;
        self.next_seq += 1;
        if payload.len() > RING_MAX_BYTES {
            return seq;
        }
        self.bytes += payload.len();
        self.events.push(RingEvent { seq, payload });
        // Evict after the push: the ring then steadies at exactly the event cap.
        while self.events.len() > RING_MAX_EVENTS || self.bytes > RING_MAX_BYTES {
            match self.events.first() {
                Some(oldest) => {
                    self.bytes -= oldest.payload.len();
                    self.events.remove(0);
                }
                None => break,
            }
        }
        seq
    }

    /// The next sequence number a `record` will hand out.
    pub fn next_seq(&self) -> u64 {
        self.next_seq
    }

    /// Events to replay after a peer last saw `after_seq` (inclusive on their side).
    pub fn replay(&self, after_seq: u64) -> Replay {
        let Some(oldest) = self.events.first() else {
            // An empty ring: nothing to replay. A peer's old seq at or above the
            // current next seq is already current; anything else is a gap.
            return Replay { events: Vec::new(), gap: after_seq + 1 < self.next_seq };
        };
        let gap = after_seq + 1 < oldest.seq;
        if gap {
            return Replay { events: Vec::new(), gap: true };
        }
        let events = self.events.iter().filter(|event| event.seq > after_seq).cloned().collect();
        Replay { events, gap: false }
    }
}

/// One attach-stream ring item: an `attach` catch-up row, ordered by its ring seq.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachItem {
    pub seq: u64,
    pub payload: Vec<u8>,
}

/// The attach ring for one link: attach items live here so a reconnecting peer
/// receives the same bounded catch-up the main replay ring gives.
#[derive(Debug, Default, Clone)]
pub struct AttachRing {
    items: Vec<AttachItem>,
    bytes: usize,
    next_seq: u64,
}

impl AttachRing {
    pub fn new() -> Self {
        Self { items: Vec::new(), bytes: 0, next_seq: 0 }
    }

    /// Append one attach item. A payload past the cap is live-emitted only.
    pub fn push(&mut self, payload: Vec<u8>) -> u64 {
        let seq = self.next_seq;
        self.next_seq += 1;
        if payload.len() > RING_MAX_BYTES {
            return seq;
        }
        self.bytes += payload.len();
        self.items.push(AttachItem { seq, payload });
        while self.items.len() > RING_MAX_EVENTS || self.bytes > RING_MAX_BYTES {
            match self.items.first() {
                Some(oldest) => {
                    self.bytes -= oldest.payload.len();
                    self.items.remove(0);
                }
                None => break,
            }
        }
        seq
    }

    /// The next sequence number a `push` will hand out.
    pub fn next_seq(&self) -> u64 {
        self.next_seq
    }

    /// Items after `after_seq` (inclusive on the peer's side), bounded like `replay`.
    pub fn replay(&self, after_seq: u64) -> Vec<AttachItem> {
        let Some(oldest) = self.items.first() else {
            return Vec::new();
        };
        if after_seq + 1 < oldest.seq {
            return Vec::new();
        }
        self.items.iter().filter(|item| item.seq > after_seq).cloned().collect()
    }
}

/// A task id handed out by `open`, scoped to its owning node.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TaskKey {
    pub node_id: String,
    pub task_id: String,
}

/// What `open` returned for one client request id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenResult {
    pub key: TaskKey,
    /// True when the (node id, client request id) pair had an open already:
    /// the peer gets its first task id back, never a new one.
    pub duplicate: bool,
}

/// Open-key idempotency per node: a duplicate `(node id, client request id)`
/// returns the first task id. A per-node cap on requested live tasks refuses a
/// new open once the node holds the cap.
#[derive(Debug, Default)]
pub struct OpenRegistry {
    /// (node id + client request id) -> the first task id it opened.
    opened: HashMap<String, u64>,
    /// Live task count per node id.
    live: HashMap<String, u64>,
    live_cap: u64,
}

impl OpenRegistry {
    pub fn new(live_cap: u64) -> Self {
        Self { opened: HashMap::new(), live: HashMap::new(), live_cap }
    }

    /// The composite open key: node id plus client request id.
    fn key(node_id: &str, client_request_id: &str) -> String {
        format!("{node_id}\u{0}{client_request_id}")
    }

    /// Open (or re-open) a task for `node_id`. `empty` marks the key as seen
    /// without creating a task: an idempotent no-op that still counts as opened.
    pub fn open(&mut self, node_id: &str, client_request_id: &str, empty: bool) -> Result<OpenResult, &'static str> {
        let key = Self::key(node_id, client_request_id);
        if let Some(&task_id) = self.opened.get(&key) {
            return Ok(OpenResult { key: TaskKey { node_id: node_id.to_string(), task_id: task_id.to_string() }, duplicate: true });
        }
        if empty {
            self.opened.insert(key, 0);
            return Ok(OpenResult { key: TaskKey { node_id: node_id.to_string(), task_id: "0".to_string() }, duplicate: false });
        }
        let live = self.live.entry(node_id.to_string()).or_insert(0);
        if *live >= self.live_cap {
            return Err("node holds its live-task cap");
        }
        *live += 1;
        let task_id = *live;
        self.opened.insert(key, task_id);
        Ok(OpenResult { key: TaskKey { node_id: node_id.to_string(), task_id: task_id.to_string() }, duplicate: false })
    }

    /// The node's current live-task count.
    pub fn live(&self, node_id: &str) -> u64 {
        self.live.get(node_id).copied().unwrap_or(0)
    }
}

/// A link's subscribed task ids, kept as data: a set the later planner/chat
/// surfaces read, never a planner itself.
#[derive(Debug, Default, Clone)]
pub struct LinkSubscriptions {
    subscribed: std::collections::HashSet<String>,
}

impl LinkSubscriptions {
    pub fn new() -> Self {
        Self { subscribed: std::collections::HashSet::new() }
    }

    pub fn subscribe(&mut self, task_id: &str) -> bool {
        self.subscribed.insert(task_id.to_string())
    }

    pub fn unsubscribe(&mut self, task_id: &str) -> bool {
        self.subscribed.remove(task_id)
    }

    pub fn is_subscribed(&self, task_id: &str) -> bool {
        self.subscribed.contains(task_id)
    }

    pub fn len(&self) -> usize {
        self.subscribed.len()
    }

    pub fn is_empty(&self) -> bool {
        self.subscribed.is_empty()
    }
}

/// A recorded count payload kept as supplied, so a listing keeps its shape, plus
/// the ring indices a peer replays from. Retrieval is by named remote task of the
/// owning node; an unknown pairing is `not_found`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordEntry {
    pub node_id: String,
    pub task_id: String,
    /// The count payload's JSON, kept byte-for-byte as supplied.
    pub counts_json: String,
    pub ring_seq: u64,
    pub attach_seq: u64,
}

#[derive(Debug, Default)]
pub struct RecordStore {
    entries: Vec<RecordEntry>,
}

impl RecordStore {
    pub fn new() -> Self {
        Self { entries: Vec::new() }
    }

    /// Keep one record exactly as supplied; the store reorders nothing.
    pub fn record(&mut self, entry: RecordEntry) {
        self.entries.push(entry);
    }

    /// The record for a named remote task of its owning node, else `None`.
    pub fn retrieve(&self, node_id: &str, task_id: &str) -> Option<&RecordEntry> {
        self.entries.iter().rev().find(|entry| entry.node_id == node_id && entry.task_id == task_id)
    }

    /// Every stored record, oldest first.
    pub fn list(&self) -> &[RecordEntry] {
        &self.entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_discards_oldest_on_event_cap() {
        let mut ring = ReplayBuffer::new();
        for i in 0..(RING_MAX_EVENTS as u64) + 10 {
            ring.record(format!("e{i}").into_bytes());
        }
        assert_eq!(ring.next_seq(), (RING_MAX_EVENTS as u64) + 10);
        // Peer last saw seq 9: the ring's oldest retained seq is 10, no gap.
        let replay = ring.replay(9);
        assert!(!replay.gap);
        assert_eq!(replay.events.len(), RING_MAX_EVENTS);
        assert_eq!(replay.events[0].seq, 10);
        assert_eq!(replay.events.last().unwrap().seq, (RING_MAX_EVENTS as u64) + 9);
        // Peer last saw seq 0: seqs 1..9 left the ring, a gap.
        let gapped = ring.replay(0);
        assert!(gapped.gap);
        assert!(gapped.events.is_empty());
    }

    #[test]
    fn ring_discards_oldest_on_byte_cap() {
        let mut ring = ReplayBuffer::new();
        // 2000 events of 5 KiB each is ~10 MiB, past the 8 MiB cap, so the ring
        // holds fewer than the event cap and discards the oldest instead.
        let payload = vec![b'x'; 5 * 1024];
        for _i in 0..2000u64 {
            ring.record(payload.clone());
        }
        let replay = ring.replay(361);
        assert!(!replay.gap);
        assert!(replay.events.len() < RING_MAX_EVENTS);
        let total: usize = replay.events.iter().map(|event| event.payload.len()).sum();
        assert!(total <= RING_MAX_BYTES);
        assert_eq!(replay.events[0].seq, 362);
        assert_eq!(replay.events.last().unwrap().seq, 1999);
    }

    #[test]
    fn replay_gap_when_after_seq_before_oldest() {
        let mut ring = ReplayBuffer::new();
        // 2 005 events of ~20 bytes: the 2 000-event cap evicts the first five,
        // so the oldest retained seq is 5.
        for i in 0..(RING_MAX_EVENTS as u64) + 5 {
            ring.record(format!("e{i}").into_bytes());
        }
        // A peer that last saw seq 3 sits below the oldest retained seq: a gap.
        let replay = ring.replay(3);
        assert!(replay.gap);
        assert!(replay.events.is_empty());
        // A peer inside the retained window replays normally.
        let fresh = ring.replay(4);
        assert!(!fresh.gap);
        assert_eq!(fresh.events.len(), RING_MAX_EVENTS);
        assert_eq!(fresh.events[0].seq, 5);
    }

    #[test]
    fn oversized_payload_is_live_emitted_only() {
        let mut ring = ReplayBuffer::new();
        let big = vec![b'y'; RING_MAX_BYTES + 1];
        let seq = ring.record(big);
        assert_eq!(seq, 0);
        // The ring stays empty: the payload was never stored.
        let replay = ring.replay(0);
        assert!(!replay.gap);
        assert!(replay.events.is_empty());
        // An empty ring reports no gap for an old seq at or above the current seq.
        let fresh = ring.replay(1);
        assert!(!fresh.gap);
        assert!(fresh.events.is_empty());
    }

    #[test]
    fn duplicate_open_returns_first_task_id() {
        let mut registry = OpenRegistry::new(2);
        let first = registry.open("node-a", "req-1", false).unwrap();
        assert!(!first.duplicate);
        assert_eq!(first.key.task_id, "1");
        let again = registry.open("node-a", "req-1", false).unwrap();
        assert!(again.duplicate);
        assert_eq!(again.key.task_id, "1");
        // The duplicate consumed no live capacity.
        assert_eq!(registry.live("node-a"), 1);
        // The per-node live cap refuses a third new task.
        let second = registry.open("node-a", "req-2", false).unwrap();
        assert_eq!(second.key.task_id, "2");
        let third = registry.open("node-a", "req-3", false);
        assert!(third.is_err());
        // A different node holds its own count.
        let other = registry.open("node-b", "req-1", false).unwrap();
        assert_eq!(other.key.task_id, "1");
    }

    #[test]
    fn retrieve_uses_owning_node_and_named_task() {
        let mut store = RecordStore::new();
        store.record(RecordEntry {
            node_id: "node-a".into(),
            task_id: "t1".into(),
            counts_json: r#"{"calls":2}"#.into(),
            ring_seq: 3,
            attach_seq: 1,
        });
        store.record(RecordEntry {
            node_id: "node-b".into(),
            task_id: "t1".into(),
            counts_json: r#"{"calls":9}"#.into(),
            ring_seq: 7,
            attach_seq: 2,
        });
        // Same task id under another node stays distinct.
        let entry = store.retrieve("node-b", "t1").unwrap();
        assert_eq!(entry.counts_json, r#"{"calls":9}"#);
        assert_eq!(entry.ring_seq, 7);
        // An unknown pairing is not found.
        assert!(store.retrieve("node-c", "t1").is_none());
        assert_eq!(store.list().len(), 2);
    }
}
