//! Which transcript items arrived live and may animate in, ported from `src/web/arrivals.ts`.
//! Every clock is an argument rather than `Date.now`. React context and the one-time mount
//! class are host responsibilities; this state follows the same chat switches and bulk-load rules.

use std::collections::{HashMap, HashSet};

const BULK: usize = 4;
const FRESH_MS: f64 = 1500.0;

/// Per-transcript arrival memory. A new chat starts known and completely quiet.
#[derive(Debug, Default)]
pub struct Arrivals {
    chat: Option<String>,
    known: HashSet<String>,
    fresh: HashMap<String, f64>,
    seen: Option<SeenRevision>,
}

impl Arrivals {
    pub fn new() -> Self { Self::default() }

    /// Observe the transcript before its items mount. `revision` distinguishes a genuinely
    /// new list from the same array reference in React's repeat render. Repeat renders change nothing.
    pub fn update(&mut self, chat: &str, ids: &[String], revision: u64, now: f64) {
        if self.chat.as_deref() == Some(chat) && self.seen.as_ref().is_some_and(|seen| seen.0 == revision) { return; }
        self.seen = Some(SeenRevision(revision, ids.to_vec()));
        self.update_distinct(chat, ids, now);
    }

    /// Observe an owned item list whose identity has not been seen before.
    pub fn update_distinct(&mut self, chat: &str, ids: &[String], now: f64) {
        if self.chat.as_deref() != Some(chat) {
            self.chat = Some(chat.into());
            self.known = ids.iter().cloned().collect();
            self.fresh.clear();
            return;
        }
        let added = ids.iter().filter(|id| !self.known.contains(*id)).cloned().collect::<Vec<_>>();
        self.fresh.retain(|_, at| now - *at < FRESH_MS);
        if added.len() > BULK { self.fresh.clear(); }
        else { for id in &added { self.fresh.insert(id.clone(), now); } }
        self.known.extend(added);
    }

    /// An item is live only within its freshness interval, strictly before its 1500 ms deadline.
    pub fn is_fresh(&self, id: &str, now: f64) -> bool { self.fresh.get(id).is_some_and(|at| now - *at < FRESH_MS) }
}

/// A host-owned list revision and a debugging copy of its ids. Only revision affects update semantics.
#[derive(Debug)]
struct SeenRevision(u64, #[allow(dead_code)] Vec<String>);

#[cfg(test)]
mod tests {
    use super::*;
    fn ids(values: &[&str]) -> Vec<String> { values.iter().map(|value| (*value).into()).collect() }

    #[test]
    fn only_live_items_arrive_not_an_opened_chat_or_bulk_load() {
        let mut a = Arrivals::new();
        a.update_distinct("c1", &ids(&["u1", "a1", "t1"]), 0.0);
        assert!(!a.is_fresh("u1", 0.0));
        a.update_distinct("c1", &ids(&["u1", "a1", "t1", "t2"]), 0.0);
        assert!(a.is_fresh("t2", 0.0));
        assert!(!a.is_fresh("t1", 0.0));
        a.update_distinct("c1", &ids(&["u1", "a1", "t1", "t2", "x1", "x2", "x3", "x4", "x5"]), 0.0);
        assert!(!a.is_fresh("x1", 0.0));
        a.update_distinct("c2", &ids(&["v1", "v2"]), 0.0);
        assert!(!a.is_fresh("v2", 0.0));
        a.update_distinct("c2", &ids(&["v1", "v2", "v3"]), 0.0);
        assert!(a.is_fresh("v3", 0.0));
    }

    #[test]
    fn keeps_an_item_new_for_a_moment_across_repeat_renders_and_later_mounts() {
        let mut a = Arrivals::new();
        let mut revision = 1;
        a.update("c1", &ids(&["u1"]), revision, 0.0);
        revision += 1;
        a.update("c1", &ids(&["u1", "a1"]), revision, 1000.0);
        a.update("c1", &ids(&["u1", "a1"]), revision, 1100.0);
        revision += 1;
        a.update("c1", &ids(&["u1", "a1", "t1"]), revision, 1200.0);
        assert!(a.is_fresh("a1", 1200.0));
        assert!(!a.is_fresh("a1", 2600.0));
    }
}
