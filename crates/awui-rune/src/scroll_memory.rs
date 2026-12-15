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
use std::collections::HashMap;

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
    pub fn receive(turns: &[Turn]) -> TurnLedger {
        let mut ledger = TurnLedger::default();
        ledger.merge(&mut Vec::new(), turns);
        ledger
    }

    /// Merges `next` over `previous` (the turns currently drawn, parallel to the last merge).
    pub fn merge(&mut self, previous: &mut Vec<Turn>, next: &[Turn]) {
        // A prefix of the next snapshot's ids: the existing rows keep their keys in order and
        // the extra rows append (the promise `El::virtual_rows_append_only` relies on). A
        // changed id, a shorter list or a reorder breaks the prefix and re-keys every row.
        let same_source = self.identities.len() <= next.len()
            && self.identities.iter().zip(next).all(|(id, turn)| id == &turn.id);
        if !same_source {
            self.epoch = self.epoch.wrapping_add(1);
            self.serial = self.serial.wrapping_add(1);
            self.revisions.clear();
            self.revisions.extend((0..next.len()).map(|_| self.serial));
        } else {
            for (i, turn) in next.iter().enumerate() {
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
        self.identities.clear();
        self.identities.extend(next.iter().map(|turn| turn.id.clone()));
        self.starts.clear();
        let mut at = 0u32;
        self.starts.extend(next.iter().map(|turn| {
            let start = at;
            at = at.saturating_add(crate::transcript_rows::part_count(turn) as u32);
            start
        }));
        self.starts.push(at);
        previous.clear();
        previous.extend(next.iter().cloned());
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

/// One chat's scroll intent and the row its reader was anchored to. No pixel offset into a
/// different chat's content: a jump names a row key, and Rune's estimates place it from the
/// first frame (`Tx::scroll_into_view_in`), clamped to real content.
#[derive(Debug, Default)]
pub struct ChatMemory {
    /// The last navigation target's row key, taken once Rune acknowledges it. A streaming
    /// arrival never re-sends it (the scroll request would fight the new content).
    pub jump: Option<String>,
    /// Whether the reader is pinned to the end (`ScrollSpec::stick_bottom` owns the pin
    /// itself; this only remembers whether a jump left it).
    pub at_end: bool,
    /// Bumped when a choice or target changes. An appended turn alone does not.
    pub revision: u64,
}

impl ChatMemory {
    /// Record a navigation intent: the target row key, and that the reader left the end.
    pub fn jump_to(&mut self, key: String) {
        self.jump = Some(key);
        self.at_end = false;
        self.bump();
    }

    /// Forget a one-off target after Rune acknowledges it.
    pub fn take_jump(&mut self) -> Option<String> {
        let out = self.jump.take();
        if out.is_some() { self.bump(); }
        out
    }

    pub fn bump(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }
}

/// One book per chat id. A new chat starts fresh; a replaced chat id drops the old book, so
/// switching tabs cannot leave the previous chat's jump target fighting this transcript.
#[derive(Debug, Default)]
pub struct ScrollMemory {
    chats: HashMap<String, ChatMemory>,
    current: Option<String>,
}

impl ScrollMemory {
    /// Select the chat whose transcript is open. A new selection starts a fresh memory.
    pub fn select(&mut self, chat: &str) {
        if self.current.as_deref() != Some(chat) {
            self.current = Some(chat.to_string());
        }
    }

    /// The selected chat's memory, or a fresh one (allocated on first use).
    pub fn current_mut(&mut self) -> &mut ChatMemory {
        let id = self.current.clone().unwrap_or_else(|| "current".into());
        self.chats.entry(id).or_default()
    }

    pub fn current(&self) -> Option<&ChatMemory> {
        self.current.as_ref().and_then(|id| self.chats.get(id))
    }

    /// Drop every book but the current one, called when the transcript closes.
    pub fn forget_others(&mut self) {
        let keep = self.current.clone();
        self.chats.retain(|id, _| Some(id) == keep.as_ref());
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

    #[test]
    fn scroll_intent_is_scoped_per_chat_and_taken_once() {
        let mut memory = ScrollMemory::default();
        memory.select("chat-a");
        memory.current_mut().jump_to("virtual-u1-Prompt-1".into());
        assert!(memory.current().is_some_and(|m| m.jump.as_deref() == Some("virtual-u1-Prompt-1")));
        memory.select("chat-b");
        assert!(memory.current().is_none_or(|m| m.jump.is_none()), "another chat starts fresh");
        memory.select("chat-a");
        assert_eq!(memory.current_mut().take_jump().as_deref(), Some("virtual-u1-Prompt-1"));
        assert!(memory.current().is_some_and(|m| m.jump.is_none()), "a target is taken once");
        memory.forget_others();
        assert_eq!(memory.current().map(|_| ()), Some(()), "the selected book survives");
    }
}
