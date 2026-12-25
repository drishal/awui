//! Index and disclosure memory for the virtual transcript, scoped by chat.
//!
//! The real `State` is split-borrowed by every UI surface, so this module holds only the
//! transcript's own bookkeeping: which row index each turn starts at (`TurnLedger`, pure),
//! the chat's content epoch, and per-chat scroll intent (`ScrollMemory`), so switching chats
//! cannot leave the previous chat's jump target fighting the next transcript's streaming.
//!
//! The per-turn content revision lives in `TurnLedger`, compared with the renderable content
//! the way the web's turn rules read it (`fold::Folded`): text, running state, files, plan and
//! disclosed process shapes. A live record replacing a prior one re-keys every row through
//! `keys_version`; appended turns only add keys (`virtual_rows_append_only`).

use crate::model::Turn;

/// Pure row bookkeeping: each turn's first row index, then one past the last row.
///
/// `starts[t]` is the row index of turn `t`'s prompt; `starts[n]` (the pushed tail) is one past
/// the whole transcript's last row. `revisions[t]` is turn `t`'s content revision: bumped only
/// when turn `t`'s renderable content changed, so a mounted row's memo version reads exactly
/// one slot instead of re-hashing thousands of texts.
#[derive(Debug, Default)]
pub struct TurnLedger {
    /// Each turn's identity (`Turn::id`), so a reorder is detected without comparing content.
    pub identities: Vec<String>,
    /// Each turn's content revision, parallel to `identities`.
    pub revisions: Vec<u64>,
    /// Each turn's first row index, then one past the last row.
    pub starts: Vec<u32>,
    /// Bumped when the list was replaced or reordered (a re-key of every row).
    pub epoch: u64,
    /// Bumped once per changed turn, so revisions stay distinct across turns.
    serial: u64,
}

impl TurnLedger {
    /// Receives the next snapshot: appended turns only get new keys, changed turns bump their
    /// own revision, and a replaced or reordered record bumps the epoch and resets revisions.
    #[cfg(test)]
    pub fn receive(turns: &[Turn]) -> TurnLedger {
        let mut ledger = TurnLedger::default();
        ledger.merge(&mut Vec::new(), turns);
        ledger
    }

    /// Merges `next` over `previous` (the turns currently drawn, parallel to the last merge).
    pub fn merge(&mut self, previous: &mut Vec<Turn>, next: &[Turn]) { self.merge_from(previous, next, 0) }

    /// The same, for a list whose turns before `fresh` are the ones already drawn (`Folded::fresh_from`).
    pub fn merge_from(&mut self, previous: &mut Vec<Turn>, next: &[Turn], fresh: usize) {
        let fresh = fresh.min(previous.len()).min(self.identities.len()).min(next.len());
        // A prefix of the next snapshot's ids: the existing rows keep their keys in order and
        // the extra rows append (the promise `El::virtual_rows_append_only` relies on). A
        // changed id, a shorter list or a reorder breaks the prefix and re-keys every row.
        let same_source = self.identities.len() <= next.len()
            && self.identities.iter().zip(next).skip(fresh).all(|(id, turn)| id == &turn.id);
        if !same_source {
            self.epoch = self.epoch.wrapping_add(1);
            self.serial = self.serial.wrapping_add(1);
            self.revisions.clear();
            self.revisions.extend((0..next.len()).map(|_| self.serial));
        } else {
            for (i, turn) in next.iter().enumerate().skip(fresh) {
                if previous.get(i).is_none_or(|old| !same_turn(old, turn)) {
                    self.serial = self.serial.wrapping_add(1);
                    if let Some(slot) = self.revisions.get_mut(i) { *slot = self.serial; }
                }
            }
            // Appended turns get fresh revisions of their own.
            if self.revisions.len() < next.len() {
                self.revisions.extend((self.revisions.len()..next.len()).map(|_| {
                    self.serial = self.serial.wrapping_add(1);
                    self.serial
                }));
            }
        }
        self.identities.truncate(fresh);
        self.identities.extend(next[fresh..].iter().map(|turn| turn.id.clone()));
        let mut at = self.starts.get(fresh).copied().unwrap_or(0);
        self.starts.truncate(fresh);
        self.starts.extend(next[fresh..].iter().map(|turn| {
            let start = at;
            at = at.saturating_add(crate::transcript_rows::part_count(turn) as u32);
            start
        }));
        self.starts.push(at);
        previous.truncate(fresh);
        previous.extend(next[fresh..].iter().cloned());
    }

    /// This chat's outer key version: the epoch alone, since separate per-turn revisions carry
    /// content deltas. A bump re-keys every row (a replaced or reordered record).
    pub fn keys_version(&self) -> u64 {
        self.epoch
    }

    /// Repaint the same record after appearance changes its type scale or density.
    pub fn invalidate(&mut self) {
        self.serial = self.serial.wrapping_add(1);
        for revision in &mut self.revisions { *revision = self.serial; }
        self.epoch = self.epoch.wrapping_add(1);
    }
    pub fn as_slice(&self) -> &[u64] {
        &self.revisions
    }
}

/// Whether two turns draw the same content, the way the web's turn rules read it: text, running
/// state, files, plan, and the disclosed process shapes a mounted card draws.
pub(crate) fn same_turn(a: &Turn, b: &Turn) -> bool {
    a.id == b.id
        && a.prompt == b.prompt
        && a.answer == b.answer
        && a.running == b.running
        && a.files.len() == b.files.len()
        && a.files.iter().zip(&b.files).all(|(a, b)| a.dir == b.dir && a.name == b.name && a.added == b.added && a.removed == b.removed)
        && a.plan.as_ref().map(|p| (&p.title, &p.items)) == b.plan.as_ref().map(|p| (&p.title, &p.items))
        && same_process(a.process.as_ref(), b.process.as_ref())
        && same_process(a.work_after.as_ref(), b.work_after.as_ref())
        && same_notices(&a.after, &b.after)
        && same_notices(&a.errors, &b.errors)
}

fn same_notices(a: &[crate::model::Notice], b: &[crate::model::Notice]) -> bool {
    a.iter().map(|n| (&n.id, &n.level, &n.text, &n.fallback)).eq(b.iter().map(|n| (&n.id, &n.level, &n.text, &n.fallback)))
}

fn same_process(a: Option<&crate::model::Process>, b: Option<&crate::model::Process>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            a.id == b.id
                && a.label == b.label
                && a.live == b.live
                && a.steps.len() == b.steps.len()
                && a.steps.iter().zip(&b.steps).all(|(a, b)| match (a, b) {
                    (crate::model::Step::Tool(a), crate::model::Step::Tool(b)) => same_tool(a, b),
                    (crate::model::Step::Thought { id: ai, text: at, took: ak, streaming: as_ }, crate::model::Step::Thought { id: bi, text: bt, took: bk, streaming: bs }) => ai == bi && at == bt && ak == bk && as_ == bs,
                    (crate::model::Step::Waiting { id: ai, kind_word: ak, subject: asu, detail: ad, .. }, crate::model::Step::Waiting { id: bi, kind_word: bk, subject: bsu, detail: bd, .. }) => ai == bi && ak == bk && asu == bsu && ad == bd,
                    (crate::model::Step::Settled { id: ai, text: _atx, kind_word: ak, title: at, outcome: ao, detail: ad, approved: aa }, crate::model::Step::Settled { id: bi, text: _btx, kind_word: bk, title: bt, outcome: bo, detail: bd, approved: ba }) => ai == bi && ak == bk && at == bt && ao == bo && ad == bd && aa == ba,
                    (crate::model::Step::Agents { id: ai, title: at, runs: ar, jobs: aj }, crate::model::Step::Agents { id: bi, title: bt, runs: br, jobs: bj }) => ai == bi && at == bt && aj == bj && same_agents(ar, br),
                    (crate::model::Step::Reply { id: ai, text: at, streaming: as_ }, crate::model::Step::Reply { id: bi, text: bt, streaming: bs }) => ai == bi && at == bt && as_ == bs,
                    (crate::model::Step::Text { id: ai, text: at }, crate::model::Step::Text { id: bi, text: bt }) => ai == bi && at == bt,
                    _ => false,
                })
        }
        _ => false,
    }
}

fn same_tool(a: &crate::model::ToolCall, b: &crate::model::ToolCall) -> bool {
    a.id == b.id
        && a.kind == b.kind
        && a.monogram == b.monogram
        && a.verb == b.verb
        && a.target == b.target
        && a.tail == b.tail
        && a.fact == b.fact
        && a.status == b.status
        && a.diff == b.diff
        && a.output == b.output
        && a.error == b.error
        && a.jobs == b.jobs
}

fn same_agents(a: &[crate::model::AgentRun], b: &[crate::model::AgentRun]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| a.name == b.name && a.task == b.task && a.meta == b.meta && a.done == b.done && a.computer == b.computer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcript_rows::testing::turn;

    #[test]
    fn appended_turns_only_get_new_keys_and_changed_turns_bump_their_own_revision() {
        let turns: Vec<_> = (0..4).map(turn).collect();
        let mut previous = Vec::new();
        let mut ledger = TurnLedger::default();
        ledger.merge(&mut previous, &turns[..2]);
        let first_epoch = ledger.epoch;
        let revisions: Vec<u64> = ledger.as_slice().to_vec();

        // Appending two turns keeps the old keys and revisions, and does not bump the epoch.
        ledger.merge(&mut previous, &turns);
        assert_eq!(ledger.epoch, first_epoch, "an append is not a replacement");
        assert_eq!(&ledger.as_slice()[..2], &revisions[..], "old revisions carry over");
        assert_eq!(ledger.starts[..2], [0, crate::transcript_rows::part_count(&turns[0]) as u32]);

        // Appended turns get fresh revisions: greater than every revision assigned before the
        // append, and increasing among themselves (the serial is monotonic).
        let appended: Vec<u64> = ledger.as_slice().to_vec();
        assert!(appended[2] > revisions[1] && appended[3] > appended[2], "a new turn gets a fresh revision");

        // Changing turn 1's answer bumps only its own revision.
        let mut changed = turns.clone();
        changed[1].answer.push('!');
        ledger.merge(&mut previous, &changed);
        assert_eq!(ledger.epoch, first_epoch);
        assert_eq!(ledger.as_slice()[0], revisions[0], "turn 0 is untouched");
        assert_ne!(ledger.as_slice()[1], revisions[1], "turn 1 changed");
        assert_eq!(ledger.as_slice()[2], appended[2], "turn 2 is untouched");
        assert_eq!(ledger.as_slice()[3], appended[3], "turn 3 is untouched");
        assert!(ledger.as_slice()[1] > appended[3], "the changed turn's revision is newer than every earlier one");
    }

    #[test]
    fn a_usage_limit_offer_rebuilds_the_after_notice_when_it_arrives_and_clears() {
        let mut turns = vec![turn(0)];
        let mut previous = Vec::new();
        let mut ledger = TurnLedger::default();
        ledger.merge(&mut previous, &turns);
        let first = ledger.as_slice()[0];
        turns[0].after.push(crate::model::Notice {
            id: "fallback:1".into(), level: "info".into(), text: "Usage limit reached".into(), title: None, detail: None, detail_markdown: false, chat_id: None,
            budget_bot: None, budget_room: None, bring_back: false, earlier: false,
            fallback: Some(awui_client::FallbackOffer { target: "Claude".into(), resets_at: Some(4102444800000) }),
        });
        ledger.merge(&mut previous, &turns);
        let offered = ledger.as_slice()[0];
        assert_ne!(first, offered, "the plain row is not kept when an offer arrives");
        turns[0].after[0].fallback = None;
        ledger.merge(&mut previous, &turns);
        assert_ne!(offered, ledger.as_slice()[0], "clearing it rebuilds the ordinary notice too");
    }

    #[test]
    fn a_replaced_record_rekeys_every_row() {
        let turns: Vec<_> = (0..3).map(turn).collect();
        let mut previous = Vec::new();
        let mut ledger = TurnLedger::default();
        ledger.merge(&mut previous, &turns);
        let epoch = ledger.epoch;

        // A different snapshot (a newly selected session) is a replacement.
        let other: Vec<_> = (10..13).map(turn).collect();
        ledger.merge(&mut previous, &other);
        assert_ne!(ledger.epoch, epoch, "a replaced record bumps the epoch");
        assert_eq!(ledger.identities, vec!["u10".to_string(), "u11".to_string(), "u12".to_string()]);

        // The same ids in a different order is a reorder: also a re-key.
        let reordered = vec![turns[2].clone(), turns[0].clone(), turns[1].clone()];
        let epoch = ledger.epoch;
        ledger.merge(&mut previous, &reordered);
        assert_ne!(ledger.epoch, epoch, "a reorder re-keys every row");
    }
}
