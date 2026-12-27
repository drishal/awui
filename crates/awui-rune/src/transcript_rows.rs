//! The live chat as Rune's index-built lazy virtual rows (`El::virtual_rows`).
//!
//! A prompt, its run, plan, answer and file summary are separate rows, and a run with replies in it is a lazy
//! list of its own (`chat_ui::run_rows`): one agent run can hold hundreds of calls, and as a single row every
//! fold frame, scroll step and key press built and laid out all of them. Layout calls the builder only for rows in the mounted window, so a commit
//! costs one key call per turn plus the rows it mounts, however long the chat is: the old
//! eager column built all 2 000 turns' elements every frame. `El::virtual_row_estimates`
//! supplies the doc-named heuristic per-part estimates (`estimates.rs`: "such as text-length
//! estimates in a chat transcript"), which never clear a measured row's height, so a
//! streaming settle or a drifted estimate never jumps a scrolled-up reader.
//!
//! Every addressable identity is stable and unique:
//! - the outer virtual row key is the part's own eager name (`turn-{id}`, `proc-{p.id}`,
//!   `ans-{id}`, …), the key Rune windows by, renames each mounted row's root to, and what
//!   `Tx::scroll_into_view_in("transcript", ..)` reaches while the row is offscreen — one name
//!   for every jumper (find, the sticky pill, the rail ticks, composer retry), on and offscreen;
//! - the inside of the row keeps the familiar eager names (`turn-{id}`, `proc-{p.id}`,
//!   `ans-{id}`, `files-{id}`, `call-{c.id}`, `thought-{id}`, …), so find in chat, the sticky
//!   rail, the dock's work rows and the JSON/output sheets address real mounted nodes exactly
//!   as they did before.
//!
//! A turn's parts are read from the real turns (a binary search over per-turn start indices,
//! no vector), and the index→turn mapping is checked in tests to stay unique and total.
use std::borrow::Cow;
use std::collections::{HashSet, hash_map::DefaultHasher};
use std::hash::{Hash, Hasher};

use awui_view::turns::{ChatItem, ToolItem};
use rune::{GrowthSpec, col, el};

use crate::model::{AgentRun, BackgroundJob, DiffKind, JobKind, JobStatus, Notice, Process, Status, Step, ToolCall, Turn};
use crate::State;

/// The complete parts a turn may own. `Tail` is scroll clearance, not transcript content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part { Prompt, Process, Pages, Plan, Answer, WorkAfter, Errors, Files, After, Tail }

impl Part {
    /// The inside name the part's card draws under, unchanged from the eager column.
    pub(crate) fn inner_key(self, turn: &Turn) -> String {
        match self {
            Part::Prompt => format!("turn-{}", turn.id),
            Part::Process => turn.process.as_ref().map_or_else(|| format!("turn-work-{}", turn.id), |p| format!("proc-{}", p.id)),
            Part::Pages => format!("pages-{}", turn.id),
            Part::Plan => format!("plan-{}", turn.id),
            Part::Answer => format!("ans-{}", turn.id),
            Part::WorkAfter => turn.work_after.as_ref().map_or_else(|| format!("turn-work-after-{}", turn.id), |p| format!("proc-{}", p.id)),
            Part::Errors => format!("errors-{}", turn.id),
            Part::Files => format!("files-{}", turn.id),
            Part::After => format!("after-{}", turn.id),
            Part::Tail => "transcript-tail".into(),
        }
    }
}

/// Where each row of the transcript is: which turn and part an index names. Rune asks for every row's key and cold
/// height when a chat opens or is re-keyed, so this stays two borrowed slices and nothing worked out.
#[derive(Clone, Copy)]
pub struct RowIndex<'a> {
    pub turns: &'a [Turn],
    /// Each turn's first row index, then one past the last row (`TurnLedger::starts`).
    pub starts: &'a [u32],
}

/// A source projection for a mounted row: its place, and every version its memo reads.
#[derive(Clone)]
pub struct TranscriptRows<'a> {
    pub index: RowIndex<'a>,
    /// The record's own items by turn: a call's row draws its time, script and state from them (`tool_body::call_item`).
    pub source: &'a [awui_view::turns::Turn],
    /// Each turn's content revision (`TurnLedger`); a mounted row's memo version reads it.
    pub revisions: &'a [u64],
    /// The fold keys this chat has open (`ScrollMemory`), for row memo versions.
    pub folds: &'a HashSet<String>,
    /// The folds a press is bouncing (`fold_give`): a phase change moves the row's glides.
    pub gives: &'a crate::fold_give::Gives,
    /// The chat's identity epoch: a replaced record or a reorder re-keys every row.
    pub keys_version: u64,
    /// The find bar's own epoch (`find_ui::version`): the query, its open state, and the current occurrence. A row
    /// paints its own matches, so this is the only part of find a mounted row's memo reads.
    pub find: u64,
    /// A usage-limit card's busy/error state, so its own version never waits for another transcript edit.
    pub fallback_version: u64,
    /// The wall clock a usage-limit card counts down from.
    pub now: f64,
    /// The picture store's own epoch (`image_store::Store::version`): a prompt's or a call's
    /// thumbnail appears when its decode lands, so a row that draws pictures reads it too.
    pub images_version: u64,
    /// The code actions' own epoch: the device wrap choice and the last copy's feedback, which a
    /// row draws as its Wrap toggle's name/face and its Copy buttons' check swap.
    pub code_actions: u64,
    /// The turn whose end-Retry was pressed: its answer row stands the button down, so the memo
    /// version must see the press (and the later clear) exactly as it sees the turn's content.
    pub retry_sent: Option<&'a str>,
    /// The second-opinion list's epoch: an answer row draws its turn's opinion cards, so the
    /// memo must rebuild when the list changes underneath it.
    pub opinions_version: u64,
    /// The agent-page pictures' epoch (`render_ui::version`), read only by the rows that draw them.
    pub pages_version: u64,
    /// Read-aloud state: whether the server can speak and which reply is playing, so the answer's
    /// speaker button (inside the memoized row) swaps its face when a reading starts or stops.
    pub read_aloud_version: u64,
}

impl<'a> RowIndex<'a> {
    /// Rows in the whole transcript: one per present part, plus the tail row.
    pub fn row_count(&self) -> usize {
        self.starts.last().copied().unwrap_or(0) as usize + 1
    }

    /// Which turn and part logical row `index` holds. The last row is the tail.
    pub(crate) fn row(&self, index: usize) -> Option<(usize, Part)> {
        let last = self.starts.last().copied()? as usize;
        if index == last { return Some((self.turns.len(), Part::Tail)); }
        if index >= last { return None; }
        let turn = self.starts.partition_point(|start| (*start as usize) <= index).checked_sub(1)?;
        let at = index - self.starts.get(turn)?.to_owned() as usize;
        let part = if at == 0 { Part::Prompt } else { part_at(&self.turns[turn], at - 1)? };
        Some((turn, part))
    }

    /// Rune's outer row key for index `i`: the part's own eager name. Rune renames each mounted
    /// row's root to it (the source wins over any builder key), so a mounted card and an
    /// offscreen jump share one name, and a turn id appearing once keeps every part's key unique.
    pub(crate) fn key_at(&self, index: usize) -> Cow<'a, str> {
        match self.row(index) {
            Some((turn_index, part)) => match part {
                Part::Tail => Cow::Borrowed("transcript-tail"),
                _ => Cow::Owned(part.inner_key(&self.turns[turn_index])),
            },
            None => Cow::Borrowed("transcript-out-of-range"),
        }
    }

    /// The heuristic cold estimate for index `i` (`El::virtual_row_estimates`): weights only,
    /// never a promise. Under-estimating just mounts a few extra rows; Rune sanitizes the rest.
    pub(crate) fn estimate_at(&self, index: usize) -> f32 {
        match self.row(index) {
            // The tail row holds no turn: its row() turn index is one past the turns.
            Some((turn, part)) if part != Part::Tail => estimate_of(&self.turns[turn], part),
            _ => 8.0,
        }
    }
}

impl TranscriptRows<'_> {
    /// A mounted row's memo version: this turn's content revision over the chat's key epoch, plus the disclosure state of
    /// A mounted row's memo version: this turn's content revision over the chat's key epoch, plus the disclosure state of
    /// exactly the folds the row draws ([Folds]). A fold moving in the turn's run is nothing to its answer or its prompt.
    /// A run drawn in stretches is a virtual list of its own: its outer row versions only its structure, while each
    /// stretch row versions its own content (stretch_version).
    pub(crate) fn row_version(&self, turn_index: usize, part: Part) -> u64 {
        let turn = &self.index.turns[turn_index];
        let process = match part { Part::Process => turn.process.as_ref(), Part::WorkAfter => turn.work_after.as_ref(), _ => None };
        if let (Some(process), Part::Process | Part::WorkAfter) = (process, part) {
            if drawn_in_stretches(turn, process) {
                return self.process_structure_version(turn, process) ^ self.keys_version.rotate_left(42) ^ u64::from(self.gives.landing());
            }
        }
        let folds = match (process, part) {
            (Some(process), _) => {
                let mut folds = Folds::new(self);
                folds.fold(&["proc-", &process.id]);
                folds.steps(&process.steps);
                folds.finish()
            }
            // The turn's foot notices open and dismiss like steps do.
            (None, Part::Errors | Part::After) => {
                let mut folds = Folds::new(self);
                let notices = if part == Part::Errors { &turn.errors } else { &turn.after };
                for notice in notices {
                    folds.notice(&notice.id);
                    if notice.fallback.is_some() { std::hash::Hash::hash(&awui_view::fallback::card(notice, self.now), &mut folds.hasher); }
                }
                folds.finish()
            }
            _ => 0,
        };
        let retry_bits = u64::from(part == Part::Answer && self.retry_sent == Some(turn.id.as_str()));
        let pages_bits = if part == Part::Pages { self.pages_version } else { 0 };
        let clock_bits = process.map_or(0, |process| self.clock(&process.steps));
        pages_bits.rotate_left(17) ^ clock_bits.rotate_left(27) ^ self.shared_version(turn_index) ^ folds.rotate_left(21) ^ retry_bits.rotate_left(59)
    }

    /// The structural word of a run drawn in stretches: which step kinds and reply ids shape its rows, and whether it is
    /// live. A word or a tool's output does not move it; a new step, a reply or settling does.
    fn process_structure_version(&self, turn: &Turn, process: &Process) -> u64 {
        let mut hasher = DefaultHasher::new();
        crate::chat_ui::is_preamble(turn).hash(&mut hasher);
        process.id.hash(&mut hasher);
        process.live.hash(&mut hasher);
        process.steps.len().hash(&mut hasher);
        for step in &process.steps {
            step_tag(step).hash(&mut hasher);
            if let Step::Reply { id, .. } = step { id.hash(&mut hasher); }
        }
        hasher.finish()
    }

    /// The memo version of one stretch of a run (chat_ui::run_rows): its own steps' content, the folds of its own
    /// steps, its clock, how its card's growth glides while a fold is driven or a row arrives (fold_give::growth),
    /// and the epochs outside the turn that its rows paint. Another stretch's words or a reply's text never version it.
    pub(crate) fn stretch_version(&self, turn_index: usize, process: &Process, stretch: &crate::chat_ui::Stretch) -> u64 {
        let steps = process.steps.get(stretch.steps.clone()).unwrap_or(&[]);
        let turn = self.index.turns.get(turn_index);
        let mut content = DefaultHasher::new();
        stretch.key.hash(&mut content);
        stretch.n.hash(&mut content);
        stretch.live().hash(&mut content);
        stretch.steps.start.hash(&mut content);
        stretch.steps.end.hash(&mut content);
        process.id.hash(&mut content);
        process.live.hash(&mut content);
        let card = stretch.fold().is_some();
        if card && (stretch.n == 0 || stretch.live()) { process.label.hash(&mut content); }
        if card && stretch.n == 0 {
            let (mut added, mut removed) = (0u32, 0u32);
            if let Some(turn) = turn {
                for file in &turn.files {
                    added = added.saturating_add(file.added);
                    removed = removed.saturating_add(file.removed);
                }
            }
            added.hash(&mut content);
            removed.hash(&mut content);
        }
        steps.len().hash(&mut content);
        for step in steps { hash_step(&mut content, step); }
        self.hash_raw_calls(&mut content, turn, stretch.steps.start, steps);
        let content = content.finish();
        let mut folds = Folds::new(self);
        folds.fold(&[&stretch.key]);
        folds.steps(steps);
        self.clock(steps).rotate_left(27) ^ content ^ self.external_version() ^ folds.finish().rotate_left(21) ^ u64::from(self.gives.landing())
    }

    /// What a stretch's calls draw from the record's own items, which a `ToolCall` does not carry: a corrected time
    /// changes no word of the call. Items and steps run in the same order, so each look starts where the last one ended.
    fn hash_raw_calls(&self, hasher: &mut impl Hasher, turn: Option<&Turn>, start: usize, steps: &[Step]) {
        let Some(source) = turn.and_then(|turn| self.source.iter().find(|source| source.id == turn.id)) else { return };
        let count = source.process.len() + source.work_after.len();
        let item_at = |at: usize| source.process.get(at).or_else(|| source.work_after.get(at - source.process.len()));
        let mut next = start.min(count.saturating_sub(1));
        for step in steps {
            let Step::Tool(call) = step else { continue };
            let found = (next..count).chain(0..next).find(|at| matches!(item_at(*at), Some(ChatItem::Tool(item)) if item.id == call.id));
            let Some(at) = found else { continue };
            if let Some(ChatItem::Tool(item)) = item_at(at) { hash_raw_call(hasher, item); }
            next = (at + 1).min(count.saturating_sub(1));
        }
    }

    /// The epochs outside a turn that any mounted row may paint: the chat's re-key, find's marks, pictures, code
    /// actions, opinions and read-aloud state. Rotating keeps them independent words.
    fn external_version(&self) -> u64 {
        self.keys_version.rotate_left(42) ^ self.fallback_version.rotate_left(47) ^ self.find.rotate_left(11) ^ self.images_version.rotate_left(31) ^ self.code_actions.rotate_left(53) ^ self.opinions_version.rotate_left(7) ^ self.read_aloud_version.rotate_left(61)
    }

    /// What every ordinary row of a turn reads: its content's revision and the epochs of what rows draw from outside their turn.
    fn shared_version(&self, turn_index: usize) -> u64 {
        let base = self.revisions.get(turn_index).copied().unwrap_or(0);
        base ^ self.external_version()
    }

    /// The second it is, for a row whose steps hold an opened running call: its stopwatch is drawn there. Any other row
    /// is not versioned by a status-clock tick.
    fn clock(&self, steps: &[Step]) -> u64 {
        if ticking(self.folds, steps) { (crate::wall_ms() / 1000.0) as u64 } else { 0 }
    }
}

/// Whether a run is drawn as the lazy list of its stretches (chat_ui::run_rows), not as one card.
fn drawn_in_stretches(turn: &Turn, process: &Process) -> bool {
    !crate::chat_ui::is_preamble(turn) && process.steps.iter().any(|step| matches!(step, Step::Reply { .. }))
}

/// The variant tag of a step, so the run's structure version sees a new step or changed shape
/// without hashing its words.
fn step_tag(step: &Step) -> u8 {
    match step {
        Step::Agents { .. } => 0,
        Step::Tool(_) => 1,
        Step::Thought { .. } => 2,
        Step::Reply { .. } => 3,
        Step::Text { .. } => 4,
        Step::Waiting { .. } => 5,
        Step::Settled { .. } => 6,
        Step::Notice(_) => 7,
    }
}

/// Everything one step draws: what a stretch's memo version hashes, so only a stretch whose own
/// step content changed rebuilds.
fn hash_step(hasher: &mut impl Hasher, step: &Step) {
    step_tag(step).hash(hasher);
    match step {
        Step::Agents { id, title, runs, jobs } => {
            id.hash(hasher);
            title.hash(hasher);
            runs.len().hash(hasher);
            for run in runs { hash_agent_run(hasher, run); }
            jobs.len().hash(hasher);
            for job in jobs { hash_job(hasher, job); }
        }
        Step::Tool(call) => hash_tool_call(hasher, call),
        Step::Thought { id, text, took, streaming } => {
            id.hash(hasher);
            text.hash(hasher);
            took.hash(hasher);
            streaming.hash(hasher);
        }
        Step::Reply { id, text, streaming } => {
            id.hash(hasher);
            text.hash(hasher);
            streaming.hash(hasher);
        }
        Step::Text { id, text } => {
            id.hash(hasher);
            text.hash(hasher);
        }
        Step::Waiting { id, text, kind_word, subject, detail } => {
            id.hash(hasher);
            text.hash(hasher);
            kind_word.hash(hasher);
            subject.hash(hasher);
            detail.hash(hasher);
        }
        Step::Settled { id, text, kind_word, title, outcome, detail, approved } => {
            id.hash(hasher);
            text.hash(hasher);
            kind_word.hash(hasher);
            title.hash(hasher);
            outcome.hash(hasher);
            detail.hash(hasher);
            approved.hash(hasher);
        }
        Step::Notice(notice) => hash_notice(hasher, notice),
    }
}

fn hash_tool_call(hasher: &mut impl Hasher, call: &ToolCall) {
    call.id.hash(hasher);
    call.kind.hash(hasher);
    call.monogram.hash(hasher);
    call.verb.hash(hasher);
    call.target.hash(hasher);
    call.tail.hash(hasher);
    call.fact.hash(hasher);
    (match call.status { Status::Running => 0u8, Status::Done => 1, Status::Failed => 2 }).hash(hasher);
    call.diff.len().hash(hasher);
    for row in &call.diff {
        (match row.kind { DiffKind::Add => 0u8, DiffKind::Remove => 1, DiffKind::Context => 2, DiffKind::Hunk => 3 }).hash(hasher);
        row.old.hash(hasher);
        row.new.hash(hasher);
        row.text.hash(hasher);
    }
    call.jobs.len().hash(hasher);
    for job in &call.jobs { hash_job(hasher, job); }
    call.output.hash(hasher);
    call.error.hash(hasher);
}

/// The parts of a record's item its row and opened body draw. Its output and diff are the `ToolCall`'s, hashed there.
fn hash_raw_call(hasher: &mut impl Hasher, item: &ToolItem) {
    item.at.map(f64::to_bits).hash(hasher);
    item.ended_at.map(f64::to_bits).hash(hasher);
    item.status.hash(hasher);
    item.name.hash(hasher);
    item.category.hash(hasher);
    item.summary.hash(hasher);
    item.args.hash(hasher);
    item.paths.hash(hasher);
    item.truncated.hash(hasher);
    item.plan.hash(hasher);
    item.html_render.as_ref().map(|page| &page.id).hash(hasher);
    item.extra.hash(hasher);
}

fn hash_job(hasher: &mut impl Hasher, job: &BackgroundJob) {
    job.id.hash(hasher);
    (match job.kind { JobKind::Shell => 0u8, JobKind::Task => 1 }).hash(hasher);
    (match job.status { JobStatus::Running => 0u8, JobStatus::Done => 1, JobStatus::Failed => 2, JobStatus::Stopped => 3 }).hash(hasher);
    job.label.hash(hasher);
    job.title.hash(hasher);
    job.started_at.hash(hasher);
    job.ended_at.hash(hasher);
    job.duration_ms.hash(hasher);
    job.exit_code.hash(hasher);
    job.output.hash(hasher);
}

fn hash_agent_run(hasher: &mut impl Hasher, run: &AgentRun) {
    run.name.hash(hasher);
    run.task.hash(hasher);
    run.meta.hash(hasher);
    run.done.hash(hasher);
    match &run.computer {
        Some((name, link)) => {
            true.hash(hasher);
            name.hash(hasher);
            (match link { awui_view::computers::RunLink::Live => 0u8, awui_view::computers::RunLink::Waiting => 1, awui_view::computers::RunLink::Lost => 2 }).hash(hasher);
        }
        None => false.hash(hasher),
    }
}

fn hash_notice(hasher: &mut impl Hasher, notice: &Notice) {
    notice.id.hash(hasher);
    match &notice.fallback {
        Some(offer) => {
            true.hash(hasher);
            offer.target.hash(hasher);
            offer.resets_at.hash(hasher);
        }
        None => false.hash(hasher),
    }
    notice.level.hash(hasher);
    notice.text.hash(hasher);
    notice.title.hash(hasher);
    notice.detail.hash(hasher);
    notice.detail_markdown.hash(hasher);
    notice.chat_id.hash(hasher);
    notice.budget_bot.hash(hasher);
    notice.budget_room.hash(hasher);
    notice.bring_back.hash(hasher);
    notice.earlier.hash(hasher);
}

/// Which part follows the prompt: run, pages, plan, answer, edit summary, in row order. The prompt
/// itself is always row `start`; `index` counts the parts after it.
pub(crate) fn part_at(turn: &Turn, index: usize) -> Option<Part> {
    let mut at = 0usize;
    for (part, yes) in [
        (Part::Process, turn.process.is_some()),
        (Part::Pages, !turn.pages.is_empty()),
        (Part::Plan, turn.plan.is_some()),
        (Part::Answer, !turn.answer.is_empty()),
        (Part::WorkAfter, turn.work_after.is_some()),
        (Part::Errors, !turn.errors.is_empty()),
        (Part::Files, !turn.files.is_empty() && !turn.running),
        (Part::After, !turn.after.is_empty()),
    ] {
        if !yes { continue; }
        if at == index { return Some(part); }
        at += 1;
    }
    None
}

/// How many rows a turn draws (without the tail).
pub(crate) fn part_count(turn: &Turn) -> usize {
    usize::from(turn.process.is_some())
        + usize::from(!turn.pages.is_empty())
        + usize::from(turn.plan.is_some())
        + usize::from(!turn.answer.is_empty())
        + usize::from(turn.work_after.is_some())
        + usize::from(!turn.errors.is_empty())
        + usize::from(!turn.files.is_empty() && !turn.running)
        + usize::from(!turn.after.is_empty())
        + 1
}

/// Cold weight only: the estimate never truncates or promises real content height.
fn estimate_of(turn: &Turn, part: Part) -> f32 {
    match part {
        Part::Prompt => 64.0 + (turn.prompt.lines().count().min(6) as f32) * 22.0,
        Part::Process => {
            let p = turn.process.as_ref();
            40.0 + p.map_or(0.0, |p| p.steps.len().min(12) as f32 * 33.0)
        }
        Part::Pages => turn.pages.iter().map(|page| 60.0 + awui_view::rendered_page::empty_frame_height(page.height, page.heights.as_deref(), awui_view::rendered_page::COLUMN_WIDTH) as f32).sum(),
        Part::Plan => 120.0,
        Part::Answer => 40.0 + (turn.answer.lines().count().min(24) as f32) * 20.0,
        Part::WorkAfter => {
            let p = turn.work_after.as_ref();
            40.0 + p.map_or(0.0, |p| p.steps.len().min(12) as f32 * 33.0)
        }
        Part::Errors => 20.0 + turn.errors.len().min(8) as f32 * 30.0,
        Part::Files => 38.0 + turn.files.len().min(8) as f32 * 33.0,
        Part::After => 24.0 + turn.after.len().min(8) as f32 * 30.0,
        Part::Tail => 8.0,
    }
}

/// Whether a turn holds an opened call that is still going: the only kind that draws a stopwatch for the clock to move.
pub(crate) fn has_ticking_call(folds: &HashSet<String>, turn: &Turn) -> bool {
    turn.process.iter().chain(turn.work_after.iter()).any(|process| ticking(folds, &process.steps))
}

fn ticking(folds: &HashSet<String>, steps: &[Step]) -> bool {
    steps.iter().any(|step| matches!(step, Step::Tool(call) if call.status == crate::model::Status::Running && folds.contains(&format!("call-{}", call.id))))
}

/// The disclosure state of the folds a row draws, hashed in the order it draws them, so a sidebar fold or another row's
/// card never versions it. Every mounted row asks on every view, a keypress in the composer included, so the names are
/// written into one buffer rather than allocated: a run of 160 calls spent a quarter of each frame formatting them.
struct Folds<'a> {
    open: &'a HashSet<String>,
    gives: &'a crate::fold_give::Gives,
    /// Whether any fold is driven at all: with none, no name is looked up for its phase.
    driven: bool,
    hasher: std::collections::hash_map::DefaultHasher,
    name: String,
}

impl<'a> Folds<'a> {
    fn new(rows: &TranscriptRows<'a>) -> Self {
        Self { open: rows.folds, gives: rows.gives, driven: rows.gives.active(), hasher: Default::default(), name: String::with_capacity(96) }
    }

    /// Whether the fold named by `parts` is open.
    fn open(&mut self, parts: &[&str]) {
        self.name.clear();
        parts.iter().for_each(|part| self.name.push_str(part));
        std::hash::Hash::hash(&self.open.contains(&self.name), &mut self.hasher);
    }

    /// Whether it is open, and where a press has it.
    fn moves(&mut self, parts: &[&str]) {
        self.open(parts);
        if self.driven { std::hash::Hash::hash(&self.gives.phase(&self.name), &mut self.hasher); }
    }

    /// A card's own fold: its openness and its `-shut` marker, as the card draws it (a click on a live fold shuts it), and
    /// whether it shows more than its last steps.
    fn fold(&mut self, key: &[&str]) {
        self.moves(key);
        for more in ["-shut", "-all"] {
            self.name.clear();
            key.iter().for_each(|part| self.name.push_str(part));
            self.name.push_str(more);
            std::hash::Hash::hash(&self.open.contains(&self.name), &mut self.hasher);
        }
    }

    fn notice(&mut self, id: &str) {
        self.moves(&["notice-", id]);
        self.open(&["notice-off-", id]);
    }

    fn steps(&mut self, steps: &[Step]) {
        // The ones still landing (`arrivals`) move the row once a frame.
        std::hash::Hash::hash(&self.gives.arrivals.phase(steps), &mut self.hasher);
        for step in steps {
            match step {
                Step::Tool(call) => {
                    self.moves(&["call-", &call.id]);
                    // A diff body's 400-line fold (`diff_ui.rs`), a script body's calls and source folds (`script_ui.rs`), and
                    // the zen skin's hover-lit segment and chevron (`tool.rs`): each rebuilds the row.
                    for fold in ["diff-", "script-calls-", "script-source-", "zen-hover-"] { self.open(&[fold, &call.id]); }
                    std::hash::Hash::hash(&call.has_body(), &mut self.hasher);
                }
                Step::Thought { id, .. } => {
                    self.moves(&["thought-", id]);
                    self.open(&["zen-hover-thought-", id]);
                }
                Step::Waiting { id, .. } | Step::Settled { id, .. } => self.moves(&["request-", id]),
                Step::Agents { id, runs, .. } => {
                    self.moves(&["agents-", id]);
                    // A run's own disclosure (`agents.rs`): opening it rebuilds the row.
                    for i in 0..runs.len() { self.moves(&["run-", id, "-", &i.to_string()]); }
                }
                Step::Notice(notice) => self.notice(&notice.id),
                _ => {}
            }
        }
    }

    fn finish(&self) -> u64 { std::hash::Hasher::finish(&self.hasher) }
}

/// The tail row's height: the dock's measured height plus the list's own 8 px, so the last
/// line can always be scrolled clear of the floating composer (the legacy path's reserve).
fn tail_h() -> f32 {
    rune::memo::layout_with("dock", |r| r[3]).unwrap_or(crate::ui::DOCK_H_GUESS) + 8.0
}

/// Construct the lazy-source column for the existing `real_transcript` scroller. Rune owns the
/// column's child list; the composer reservation and the scroller's key stay unchanged. Both
/// closures get the window's state, so they capture nothing borrowed: each rebuilds the
/// projection from the window's `State` (the SDK's own rule for `El::virtual_rows`).
pub(crate) fn element(s: &State) -> rune::El {
    let projection = s.transcript_rows();
    let (count, keys_version) = (projection.index.row_count(), projection.keys_version);
    // The stack must present row heights on the folds' clock, not its streaming pace: the
    // default spec capped height changes at 690pt/s, so text below a folding card crawled
    // long after the fold edge landed. Rows arrive whole (below) and this spring is near-
    // instant, so a row's presented height tracks its measured height frame for frame.
    col().key("turns").w_full().max_w(crate::ui::chat_col(s)).gap(26.0).growth(GrowthSpec { spring: rune::Spring::new(0.08, 0.0), edge: rune::edge::FEATHER })
        .virtual_rows(count, 96.0,
            |s: &State, i| s.row_index().key_at(i),
            |s: &State, i| {
                let source = s.transcript_rows();
                let Some((turn_index, part)) = source.index.row(i) else { return el() };
                if part == Part::Tail {
                    // While the harness compacts, the web's live line stands at the thread's end,
                    // above the dock clearance the tail row reserves (`CompactionLive`).
                    let tail = el().key("transcript-tail").w_full().h(tail_h());
                    return if s.compacting {
                        col().key("transcript-tail-wrap").w_full().child(crate::chat_ui::compaction_live(s)).child(tail)
                    } else {
                        tail
                    };
                }
                let Some(turn) = source.index.turns.get(turn_index) else { return el() };
                let version = source.row_version(turn_index, part);
                let key = part.inner_key(turn);
                // Memo rows already carry their key: the row's outer node draws `key`, and the
                // subtree inside it is exactly the eager card every surface already addresses.
                let row = rune::memo(format!("transcript-part-{:?}-{}", part, turn.id), version, || {
                    crate::chat_ui::part(s, turn_index, turn, part).key(key)
                }).arrives_whole();
                // While a pressed fold moves (`fold_give`), its card's own height is the motion: every row
                // lands on its layout at once, so the rows below ride the fold's edge as the web's reflow.
                if s.gives.landing() { row.fold_glide(rune::Spring::NONE) } else { row }
            })
        .virtual_rows_version(keys_version)
        .virtual_row_estimates(|s: &State, i| {
            if i + 1 == s.row_index().row_count() { tail_h() } else { s.row_index().estimate_at(i) }
        })
        .virtual_row_estimates_version(keys_version)
        .virtual_overscan(0.5, 0.25)
        .on_visible_rows(crate::render_ui::seen)
}

/// A 2 000-turn demo transcript the `long-history` scene and the runtime tests draw: every even
/// turn carries a run with one read call, so mixed Process/Answer rows window like a live chat.
/// The drawn turns are the fixture (labels, not harness facts) — no record stands behind them.
pub(crate) fn long_history() -> Vec<Turn> {
    (0..2000)
        .map(|i| Turn {
            id: format!("u{i}"),
            prompt: format!("Question {i}"),
            time: "now".into(),
            process: (i % 2 == 0).then(|| crate::model::Process {
                id: format!("p{i}"),
                label: "Worked".into(),
                live: false,
                steps: vec![crate::model::Step::Tool(
                    crate::model::ToolCall::new(&format!("t{i}"), crate::model::Kind::Read, "Read", "README.md")
                        .output("The complete retained output"),
                )],
            }),
            work_after: None, pages: Vec::new(), model_switch: None,
            answer: format!("Full answer {i}"),
            plan: None,
            files: Vec::new(),
            running: false, answer_streaming: false, prompt_source: None, answer_error: None, ending: None,
                errors: Vec::new(), after: Vec::new(),
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod testing {
    use crate::model::Turn;

    /// A turn like a live chat's: the long-history fixture's shape at one index.
    pub(crate) fn turn(i: usize) -> Turn {
        super::long_history().swap_remove(i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_thousand_turns_keep_complete_content_and_unique_row_addresses() {
        let turns = long_history();
        let ledger = crate::scroll_memory::TurnLedger::receive(&turns);
        let revisions = vec![1u64; 2000];
        let folds = std::collections::HashSet::new();
        let rows = TranscriptRows { index: RowIndex { turns: &turns, starts: &ledger.starts }, source: &[], revisions: &revisions, folds: &folds, gives: &crate::fold_give::Gives::default(), keys_version: 0, find: 0, fallback_version: 0, now: 0.0, images_version: 0, code_actions: 0, retry_sent: None, opinions_version: 0, pages_version: 0, read_aloud_version: 0 };
        assert_eq!(rows.index.row_count(), 5001, "five thousand parts plus the tail");

        // Every even turn is [Prompt, Process, Answer]; every odd one [Prompt, Answer].
        let cases = [
            (0, 0, Part::Prompt), (1, 0, Part::Process), (2, 0, Part::Answer),
            (3, 1, Part::Prompt), (4, 1, Part::Answer),
            (4995, 1998, Part::Prompt), (4996, 1998, Part::Process), (4997, 1998, Part::Answer),
            (4998, 1999, Part::Prompt), (4999, 1999, Part::Answer),
        ];
        for (at, index, part) in cases {
            assert_eq!(rows.index.row(at), Some((index, part)), "row {at}");
        }
        assert_eq!(rows.index.row(4999), Some((1999, Part::Answer)));
        assert_eq!(rows.index.row(5000), Some((2000, Part::Tail)));
        assert_eq!(rows.index.row(5001), None, "past the tail is out of range");

        // Every row key is unique: one `virtual-{turn.id}-{variant}` per part.
        let mut keys = std::collections::HashSet::new();
        for i in 0..rows.index.row_count() {
            assert!(keys.insert(rows.index.key_at(i).into_owned()), "row {i} key repeats");
        }
        assert_eq!(keys.len(), rows.index.row_count());

        // The outer key is the part's own eager name: a jumper reaches an offscreen row by the
        // same name the mounted card's root carries, and the name stays one of the card shapes.
        for (turn_index, turn) in turns.iter().enumerate() {
            // `part_at` indexes the parts after the prompt, one fewer than `part_count`
            // (whose +1 is the prompt's own row), so the last order would be missing.
            for order in 0..part_count(turn) - 1 {
                let part = part_at(turn, order).unwrap();
                let at = rows.index.starts[turn_index] as usize + 1 + order;
                let inner = part.inner_key(turn);
                assert!(inner.starts_with("turn-") || inner.starts_with("proc-") || inner.starts_with("plan-")
                    || inner.starts_with("ans-") || inner.starts_with("files-"), "inside name {inner}");
                assert_eq!(rows.index.key_at(at), inner.as_str(), "row {at} keys by its card");
            }
        }

        // Content is never duplicated or sliced: the row borrows the real turns.
        assert_eq!(turns[1998].answer, "Full answer 1998");
        assert_eq!(turns[1998].process.as_ref().unwrap().steps.len(), 1, "the whole run remains one virtual row");
    }

    #[test]
    fn a_turns_row_version_changes_only_with_its_own_content_and_disclosure() {
        let turns: Vec<_> = (0..3).map(testing::turn).collect();
        let ledger = crate::scroll_memory::TurnLedger::receive(&turns);
        let mut revisions = vec![7u64; 3];
        let folds = std::collections::HashSet::new();
        let rows = TranscriptRows { index: RowIndex { turns: &turns, starts: &ledger.starts }, source: &[], revisions: &revisions, folds: &folds, gives: &crate::fold_give::Gives::default(), keys_version: 3, find: 0, fallback_version: 0, now: 0.0, images_version: 0, code_actions: 0, retry_sent: None, opinions_version: 0, pages_version: 0, read_aloud_version: 0 };
        let before = rows.row_version(1, Part::Answer);

        // An unrelated turn's revision does not version this row.
        revisions[0] = 8;
        let rows = TranscriptRows { index: RowIndex { turns: &turns, starts: &ledger.starts }, source: &[], revisions: &revisions, folds: &folds, gives: &crate::fold_give::Gives::default(), keys_version: 3, find: 0, fallback_version: 0, now: 0.0, images_version: 0, code_actions: 0, retry_sent: None, opinions_version: 0, pages_version: 0, read_aloud_version: 0 };
        assert_eq!(rows.row_version(1, Part::Answer), before);

        // This turn's revision does.
        revisions[1] = 9;
        let rows = TranscriptRows { index: RowIndex { turns: &turns, starts: &ledger.starts }, source: &[], revisions: &revisions, folds: &folds, gives: &crate::fold_give::Gives::default(), keys_version: 3, find: 0, fallback_version: 0, now: 0.0, images_version: 0, code_actions: 0, retry_sent: None, opinions_version: 0, pages_version: 0, read_aloud_version: 0 };
        assert_ne!(rows.row_version(1, Part::Answer), before);

        // The chat's identity epoch versions every row.
        let rows = TranscriptRows { index: RowIndex { turns: &turns, starts: &ledger.starts }, source: &[], revisions: &revisions, folds: &folds, gives: &crate::fold_give::Gives::default(), keys_version: 4, find: 0, fallback_version: 0, now: 0.0, images_version: 0, code_actions: 0, retry_sent: None, opinions_version: 0, pages_version: 0, read_aloud_version: 0 };
        let changed = TranscriptRows { fallback_version: 1, ..rows };
        assert_ne!(changed.row_version(1, Part::After), before, "a card's fallback error/busy epoch redraws it");
        let rows = changed;
        let unchanged = TranscriptRows { fallback_version: 1, ..rows };
        assert_eq!(unchanged.row_version(1, Part::After), rows.row_version(1, Part::After));
        assert_ne!(rows.row_version(1, Part::Answer), before);
    }

    #[test]
    fn a_large_open_run_mounts_only_its_tail_until_asked() {
        let steps: Vec<_> = (0..200).map(|i| crate::model::Step::Tool(
            crate::model::ToolCall::new(&format!("t{i}"), crate::model::Kind::Read, "Read", "README.md"),
        )).collect();
        let turn = crate::model::Turn {
            id: "u1".into(), prompt: "go".into(), time: "9:40".into(), answer: "done".into(),
            process: Some(crate::model::Process { id: "p1".into(), label: "Worked".into(), steps, live: false }),
            work_after: None, pages: Vec::new(), model_switch: None,
            files: Vec::new(), plan: None, running: false, answer_streaming: false, prompt_source: None, answer_error: None, ending: None,
                errors: Vec::new(), after: Vec::new(),
        };
        let turns = vec![turn];
        let mut s = crate::State::new();
        s.ledger.merge(&mut s.turns_drawn, &turns);
        s.turns = turns;
        s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "long-run", serde_json::json!({
            "chatId": "long-run", "harnessId": "fake", "status": "idle", "title": "long run",
            "items": [], "pending": [], "capabilities": {},
            "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
        })));
        s.open.insert("proc-p1".into());
        s.player.no_stream = true;
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        let mounted = rt.elements().into_iter().filter(|e| e.key.as_deref().is_some_and(|key| key.strip_prefix("call-t").is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit())))).count();
        assert!(mounted <= 40, "an open 200-call run mounted {mounted} rows");
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("proc-p1-more")), "the rest are one control away");
    }

    #[test]
    fn an_opened_run_unfurls_instead_of_cutting() {
        // Twelve steps keep the open card inside the 800px window: taller, its bottom is
        // below the fold, where a shutting glide lands at once by design (fold_limit).
        let steps: Vec<_> = (0..12).map(|i| crate::model::Step::Tool(
            crate::model::ToolCall::new(&format!("t{i}"), crate::model::Kind::Read, "Read", "README.md"),
        )).collect();
        let turn = crate::model::Turn {
            id: "u1".into(), prompt: "go".into(), time: "9:40".into(), answer: "done".into(),
            process: Some(crate::model::Process { id: "p1".into(), label: "Worked".into(), steps, live: false }),
            work_after: None, pages: Vec::new(), model_switch: None,
            files: Vec::new(), plan: None, running: false, answer_streaming: false, prompt_source: None, answer_error: None, ending: None,
                errors: Vec::new(), after: Vec::new(),
        };
        let turns = vec![turn];
        let mut s = crate::State::new();
        s.ledger.merge(&mut s.turns_drawn, &turns);
        s.turns = turns;
        s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "unfurl", serde_json::json!({
            "chatId": "unfurl", "harnessId": "fake", "status": "idle", "title": "unfurl",
            "items": [], "pending": [], "capabilities": {},
            "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
        })));
        s.player.no_stream = true;
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        let height = |rt: &rune::Runtime<_>| rt.elements().into_iter().find(|e| e.key.as_deref() == Some("proc-p1")).map(|e| e.rect[3]).unwrap();
        let closed = height(&rt);
        rt.update(|s, _tx| { s.open.insert("proc-p1".into()); });
        rt.frame(1.0 / 120.0);
        for _ in 0..6 { rt.frame(1.0 / 120.0); }
        let mid = height(&rt);
        for _ in 0..120 { rt.frame(1.0 / 120.0); }
        let open = height(&rt);
        assert!(open > closed + 200.0, "the run opens: {closed} -> {open}");
        assert!(mid > closed && mid < open, "the card glides rather than cuts: {closed} -> {mid} -> {open}");
        rt.update(|s, _tx| { s.toggle("proc-p1"); });
        for _ in 0..6 { rt.frame(1.0 / 120.0); }
        let mid_close = height(&rt);
        for _ in 0..140 { rt.frame(1.0 / 120.0); }
        let shut = height(&rt);
        assert!(shut < mid_close && mid_close < open, "the card glides shut, not snaps: {open} -> {mid_close} -> {shut}");
    }

    #[test]
    fn a_tool_call_unfurls_with_the_same_style_as_its_card() {
        let mut call = crate::model::ToolCall::new("t0", crate::model::Kind::Read, "Read", "README.md");
        call.output = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight".into();
        let turn = crate::model::Turn {
            id: "u1".into(), prompt: "go".into(), time: "9:40".into(), answer: "done".into(),
            process: Some(crate::model::Process { id: "p1".into(), label: "Worked".into(), steps: vec![crate::model::Step::Tool(call)], live: false }),
            work_after: None, pages: Vec::new(), model_switch: None,
            files: Vec::new(), plan: None, running: false, answer_streaming: false, prompt_source: None, answer_error: None, ending: None,
                errors: Vec::new(), after: Vec::new(),
        };
        let turns = vec![turn];
        let mut s = crate::State::new();
        s.ledger.merge(&mut s.turns_drawn, &turns);
        s.turns = turns;
        s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "call-unfurl", serde_json::json!({
            "chatId": "call-unfurl", "harnessId": "fake", "status": "idle", "title": "call-unfurl",
            "items": [], "pending": [], "capabilities": {},
            "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
        })));
        s.player.no_stream = true;
        s.open.insert("proc-p1".into());
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        for _ in 0..140 { rt.frame(1.0 / 120.0); }
        let height = |rt: &rune::Runtime<_>, key: &str| rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).map(|e| e.rect[3]).unwrap();
        let closed = height(&rt, "call-t0");
        rt.update(|s, _tx| { s.open.insert("call-t0".into()); });
        rt.frame(1.0 / 120.0);
        for _ in 0..6 { rt.frame(1.0 / 120.0); }
        let mid = height(&rt, "call-t0");
        for _ in 0..120 { rt.frame(1.0 / 120.0); }
        let open = height(&rt, "call-t0");
        assert!(open > closed + 20.0, "the call opens: {closed} -> {open}");
        assert!(mid > closed && mid < open, "the call glides rather than cuts: {closed} -> {mid} -> {open}");
    }

    #[test]
    fn folds_settle_on_the_webs_clock() {
        // The web unfurls a body on its spring (main travel done by ~0.12 s of the 0.38 s curve)
        // and shuts it in 260 ms. A fold here must land on the same clock: no streaming-cap crawl
        // (the steps stack paced call rows at its velocity limit before the row carried the glide).
        fn settle(heights: &[f32]) -> usize {
            let target = *heights.last().unwrap();
            (0..heights.len()).find(|&at| heights[at..].iter().all(|h| (h - target).abs() <= 0.5)).unwrap_or(heights.len())
        }
        let mut call = crate::model::ToolCall::new("t0", crate::model::Kind::Read, "Read", "README.md");
        call.output = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight".into();
        let mut steps: Vec<_> = (0..6).map(|i| crate::model::Step::Tool(
            crate::model::ToolCall::new(&format!("t{i}"), crate::model::Kind::Read, "Read", "README.md"),
        )).collect();
        steps[0] = crate::model::Step::Tool(call);
        let turn = crate::model::Turn {
            id: "u1".into(), prompt: "go".into(), time: "9:40".into(), answer: "done".into(),
            process: Some(crate::model::Process { id: "p1".into(), label: "Worked".into(), steps, live: false }),
            work_after: None, pages: Vec::new(), model_switch: None,
            files: Vec::new(), plan: None, running: false, answer_streaming: false, prompt_source: None, answer_error: None, ending: None,
                errors: Vec::new(), after: Vec::new(),
        };
        let turns = vec![turn];
        let mut s = crate::State::new();
        s.ledger.merge(&mut s.turns_drawn, &turns);
        s.turns = turns;
        s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "measure", serde_json::json!({
            "chatId": "measure", "harnessId": "fake", "status": "idle", "title": "measure",
            "items": [], "pending": [], "capabilities": {},
            "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
        })));
        s.player.no_stream = true;
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        for _ in 0..30 { rt.frame(1.0 / 120.0); }
        let h = |rt: &rune::Runtime<_>, key: &str| rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).map(|e| e.rect[3]).unwrap_or(-1.0);
        let y = |rt: &rune::Runtime<_>, key: &str| rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).map(|e| e.rect[1]).unwrap_or(-1.0);
        rt.update(|s, _tx| { s.open.insert("proc-p1".into()); });
        rt.frame(1.0 / 120.0);
        let mut open = Vec::new();
        let mut ans_y = Vec::new();
        for _ in 0..48 { rt.frame(1.0 / 120.0); open.push(h(&rt, "proc-p1")); ans_y.push(y(&rt, "ans-u1")); }
        assert!(settle(&open) <= 19, "the card opens on the web's clock: settled at frame {}", settle(&open));
        assert!(settle(&ans_y) <= 19, "the answer below the card lands with the fold edge, not at the row stack's streaming cap: settled at frame {}", settle(&ans_y));
        rt.update(|s, _tx| { s.toggle("proc-p1"); });
        rt.frame(1.0 / 120.0);
        let shut: Vec<f32> = (0..48).map(|_| { rt.frame(1.0 / 120.0); h(&rt, "proc-p1") }).collect();
        assert!(settle(&shut) <= 32, "the card shuts inside the web's 260 ms: settled at frame {}", settle(&shut));
        rt.update(|s, _tx| { s.open.insert("proc-p1".into()); });
        for _ in 0..48 { rt.frame(1.0 / 120.0); }
        rt.update(|s, _tx| { s.open.insert("call-t0".into()); });
        rt.frame(1.0 / 120.0);
        let mut call = Vec::new();
        let mut below_y = Vec::new();
        for _ in 0..48 { rt.frame(1.0 / 120.0); call.push(h(&rt, "call-t0")); below_y.push(y(&rt, "call-t1")); }
        assert!(settle(&call) <= 19, "a call row opens on the web's clock, not the steps stack's streaming cap: settled at frame {}", settle(&call));
        assert!(settle(&below_y) <= 19, "the row below a call lands with the fold edge: settled at frame {}", settle(&below_y));
    }

    #[test]
    fn a_long_thought_unfolds_on_the_spring_not_the_streaming_cap() {
        // A ~2.3k px thought unfolded at the steps stack's velocity cap (960pt/s) for over
        // two seconds when only the row carried the glide: the wrapper inside it, a plain
        // child of the row, was paced by the row's own stack. Both glides now spring in
        // parallel, so even a tall fold lands inside the web's 0.38 s.
        let long = "The nix eval failed due to something odd with the fsmonitor socket, so count from the lock file instead. ".repeat(160);
        let steps = vec![
            crate::model::Step::Thought { id: "t-long-thought".into(), text: long, took: None, streaming: false },
            crate::model::Step::Tool(crate::model::ToolCall::new("t1", crate::model::Kind::Read, "Read", "README.md")),
        ];
        let turn = crate::model::Turn {
            id: "u1".into(), prompt: "go".into(), time: "9:40".into(), answer: "done".into(),
            process: Some(crate::model::Process { id: "p1".into(), label: "Worked".into(), steps, live: false }),
            work_after: None, pages: Vec::new(), model_switch: None,
            files: Vec::new(), plan: None, running: false, answer_streaming: false, prompt_source: None, answer_error: None, ending: None,
                errors: Vec::new(), after: Vec::new(),
        };
        let turns = vec![turn];
        let mut s = crate::State::new();
        s.ledger.merge(&mut s.turns_drawn, &turns);
        s.turns = turns;
        s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "measure", serde_json::json!({
            "chatId": "measure", "harnessId": "fake", "status": "idle", "title": "measure",
            "items": [], "pending": [], "capabilities": {},
            "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
        })));
        s.player.no_stream = true;
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        for _ in 0..30 { rt.frame(1.0 / 120.0); }
        rt.update(|s, _tx| { s.open.insert("proc-p1".into()); });
        for _ in 0..48 { rt.frame(1.0 / 120.0); }
        let h = |rt: &rune::Runtime<_>, key: &str| rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).map(|e| e.rect[3]).unwrap_or(-1.0);
        rt.update(|s, _tx| { s.open.insert("thought-t-long-thought".into()); });
        let mut heights = Vec::new();
        for _ in 0..48 {
            rt.frame(1.0 / 120.0);
            heights.push(h(&rt, "thought-t-long-thought"));
        }
        let settle = heights.iter().rposition(|v| (*v - heights[47]).abs() > 0.5).map(|i| i + 1).unwrap_or(heights.len());
        assert!(heights[47] > 300.0 && heights[47] < 500.0, "the body caps at the web's 360px inside its own scroll: final {}", heights[47]);
        assert!(settle <= 24, "a long thought opens on the spring, not the cap crawl: settled at frame {settle}");
        rt.update(|s, _tx| { s.toggle("thought-t-long-thought"); });
        let mut shut = Vec::new();
        for _ in 0..48 { rt.frame(1.0 / 120.0); shut.push(h(&rt, "thought-t-long-thought")); }
        let shut_settle = shut.iter().rposition(|v| (*v - shut[47]).abs() > 0.5).map(|i| i + 1).unwrap_or(shut.len());
        assert!(shut[47] < 60.0, "folded shut again: final {}", shut[47]);
        assert!(shut_settle <= 32, "folding down lands inside the web's 260ms shut: settled at frame {shut_settle}");
    }

    #[test]
    fn a_two_thousand_turn_chat_mounts_a_window_and_jumps_by_its_turn_key() {
        let turns = long_history();
        let mut s = crate::State::new();
        s.ledger.merge(&mut s.turns_drawn, &turns);
        s.turns = turns;
        s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "long-history", serde_json::json!({
            "chatId": "long-history", "harnessId": "fake", "status": "idle", "title": "long history",
            "items": [], "pending": [], "capabilities": {},
            "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
        })));
        s.player.no_stream = true;
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        for _ in 0..240 { rt.frame(1.0 / 120.0); }

        // Distinct outer row keys mounted under the transcript column: only the window's rows
        // exist as elements at all (a row outside has no layout, text or scene nodes).
        // A row root's path ends at its key under the `turns` column; its children carry one
        // more component, so only component-free remainders are row roots.
        let row_keys = |rt: &rune::Runtime<_>| -> Vec<String> {
            let mut keys: Vec<String> = rt.elements().into_iter()
                .filter_map(|e| {
                    let rest = e.path.split("/turns/").nth(1)?;
                    (!rest.contains('/')).then(|| rest.to_owned())
                })
                .collect();
            keys.sort_unstable();
            keys.dedup();
            keys
        };
        let mounted = row_keys(&rt);
        assert!(!mounted.is_empty() && mounted.len() <= 48, "mounted {} rows", mounted.len());
        assert!(mounted.iter().any(|k| k == "ans-u1999"), "the tail's answer mounts: {mounted:?}");
        assert!(!mounted.iter().any(|k| k == "turn-u10"), "the top stays unbuilt: {mounted:?}");

        // Jump by the inner name every jumper speaks (find, the sticky pill, the rail ticks):
        // an offscreen row mounts from its estimates and lands from its measured layout.
        rt.update(|_s, tx| tx.scroll_into_view_in("transcript", "turn-u10".to_string()));
        for _ in 0..10 { rt.frame(1.0 / 120.0); }
        let mounted = row_keys(&rt);
        assert!(mounted.iter().any(|k| k == "turn-u10"), "the jumped row mounts: {mounted:?}");
        assert!(mounted.iter().any(|k| k == "proc-p10"), "the jumped turn's run mounts with it: {mounted:?}");
        assert!(mounted.iter().any(|k| k == "ans-u10"), "the jumped turn's answer mounts: {mounted:?}");

        // The mounted rows draw the record's own content, never an estimate's stand-in.
        let texts: Vec<String> = rt.elements().into_iter().filter_map(|e| e.text).collect();
        assert!(texts.iter().any(|t| t.contains("Question 10")), "the prompt draws its text");
        assert!(texts.iter().any(|t| t.contains("Full answer 10")), "the answer draws its text");
        let steps = rt.state.turns[10].process.as_ref().map(|p| p.steps.len()).unwrap_or(0);
        assert_eq!(steps, 1, "the whole run remains one virtual row");

        // Reading the middle: the prompt that has scrolled out is named at the top, its rail mark is the long one,
        // and the rail builds only the marks it shows.
        rt.update(|_s, tx| tx.scroll_key_to("ans-u1000", 0.0));
        for _ in 0..240 { rt.frame(1.0 / 120.0); }
        let paths: Vec<String> = rt.elements().into_iter().map(|e| e.path).collect();
        assert!(paths.iter().any(|p| p.ends_with("/sticky-prompt-u1000")), "the middle of a chat keeps its prompt bar");
        let current: Vec<String> = rt.elements().into_iter().filter(|e| e.path.contains("/rail-tick-") && e.rect[2] > 15.0).map(|e| e.path).collect();
        assert!(current.iter().all(|p| p.ends_with("rail-tick-1000")), "{current:?}");
        let marks = paths.iter().filter(|p| p.contains("/rail-tick-")).count();
        assert!((1..=120).contains(&marks), "{marks} rail marks");
    }
}

