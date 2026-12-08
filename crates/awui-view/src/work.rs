//! The remaining Active work relationships, worded like `ContextPanel.tsx`.
//!
//! This pure view model mirrors the web's `taskReadout`, `sideChatReadout` and `contextCards`.
//! It performs no I/O and grants no action. A target tells the native client what to open; the
//! server's own read/write routes remain the authority. Unknown protocol words retain their raw
//! data in the DTO but fall back to a neutral drawable status rather than claiming an outcome.

use awui_client::{DelegatedOutcome, DelegatedState, DelegatedTask, Race, RaceMemberStatus, ReviewThread, ReviewThreadStatus, SecondOpinion, SideChat, SideChatStatus};

/// Number of rows `contextCards` shows before a section's own screen takes over.
pub const CARD_ROWS: usize = 8;
/// Review comments use the same selector's twelve-row bound.
pub const REVIEW_ROWS: usize = 12;

/// The tone beside every status word, from the web's `StatusTone`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusTone {
    Working,
    Waiting,
    Done,
    Quiet,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatusReadout {
    pub tone: StatusTone,
    pub word: &'static str,
}

const fn readout(tone: StatusTone, word: &'static str) -> StatusReadout { StatusReadout { tone, word } }

/// A task's outcome, not the protocol's `result_available`, decides its final word.
pub fn task_readout(task: &DelegatedTask) -> StatusReadout {
    match task.state {
        Some(DelegatedState::Working) => readout(StatusTone::Working, "Working"),
        Some(DelegatedState::WaitingForUser) => readout(StatusTone::Waiting, "Waiting for you"),
        Some(DelegatedState::WaitingForChildren) => readout(StatusTone::Waiting, "Waiting"),
        Some(DelegatedState::ResultAvailable) => match task.outcome {
            Some(DelegatedOutcome::Failed) => readout(StatusTone::Failed, "Failed"),
            Some(DelegatedOutcome::Cancelled) => readout(StatusTone::Quiet, "Cancelled"),
            Some(DelegatedOutcome::Interrupted) => readout(StatusTone::Quiet, "Interrupted"),
            // The web's default arm also covers done, null, or a not-yet-known outcome.
            _ => readout(StatusTone::Done, "Done"),
        },
        None | Some(DelegatedState::Other(_)) => readout(StatusTone::Quiet, "Unknown"),
    }
}

pub fn side_chat_readout(status: Option<&SideChatStatus>) -> StatusReadout {
    match status {
        Some(SideChatStatus::Running) => readout(StatusTone::Working, "Running"),
        Some(SideChatStatus::Done) => readout(StatusTone::Done, "Done"),
        Some(SideChatStatus::Error) => readout(StatusTone::Failed, "Error"),
        Some(SideChatStatus::NeedsAttention) => readout(StatusTone::Waiting, "Needs attention"),
        None | Some(SideChatStatus::Other(_)) => readout(StatusTone::Quiet, "Unknown"),
    }
}

/// The rail's attention rule: finished or failed side chats remain readable, but do not badge.
pub fn side_chat_wants_attention(side: &SideChat) -> bool {
    matches!(side.status, Some(SideChatStatus::Running | SideChatStatus::NeedsAttention))
}

/// Unresolved comparisons in this workspace, used by the folded rail's badge.
pub fn race_count(races: &[Race], workspace_id: &str) -> usize {
    races.iter().filter(|race| race.workspace_id == workspace_id && race.winner_chat_id.is_none()).count()
}

/// What the row opens. No target starts a run, answers a request, or changes a review.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkTarget {
    /// A delegation record while it has no live child chat id. This target never cancels a task.
    Task(String),
    /// An ordinary child chat's full transcript.
    Chat(String),
    /// A durable side-chat id, reopened through its parent (never confused with its live chat id).
    SideChat(String),
    /// A race record's detail screen.
    Race(String),
    /// A review thread's location in the current chat's diffs.
    Review(String),
}

/// The common row language: a title, a smaller meta line, a word and a tone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkRow {
    pub id: String,
    pub title: String,
    pub meta: String,
    pub readout: StatusReadout,
    pub target: WorkTarget,
    /// A task's stable identity, including while its target is a task record.
    pub task_id: Option<String>,
    /// Delegated tasks retain the child id separately: the panel's target is the child transcript.
    pub child_chat_id: Option<String>,
    /// ContextPanel's actual caveat, not the older terminal selector's different wording.
    pub note: Option<String>,
    /// The harness id when one exists; it selects colour only, never another server call.
    pub harness_id: Option<String>,
}

impl WorkRow {
    fn new(id: impl Into<String>, title: String, meta: String, readout: StatusReadout, target: WorkTarget) -> Self {
        Self { id: id.into(), title, meta, readout, target, task_id: None, child_chat_id: None, note: None, harness_id: None }
    }
}

/// One complete card, including its count and whether it asks for attention.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkSection {
    pub id: &'static str,
    pub label: &'static str,
    pub count: usize,
    pub attention: bool,
    pub rows: Vec<WorkRow>,
}

impl WorkSection {
    fn new(id: &'static str, label: &'static str, count: usize, attention: bool, rows: Vec<WorkRow>) -> Self {
        Self { id, label, count, attention, rows }
    }
}

pub fn delegated_task_row(task: &DelegatedTask) -> WorkRow {
    let title = if task.title.is_empty() { task.id.clone() } else { task.title.clone() };
    let harness = if task.harness_id.is_empty() { "delegated" } else { task.harness_id.as_str() };
    let mut row = WorkRow::new(task.id.clone(), title, format!("Agent · {harness}"), task_readout(task), task.child_chat_id.clone().filter(|id| !id.is_empty()).map_or_else(|| WorkTarget::Task(task.id.clone()), WorkTarget::Chat));
    row.task_id = Some(task.id.clone());
    row.child_chat_id = task.child_chat_id.clone();
    if task.reviewable && matches!(task.state, Some(DelegatedState::ResultAvailable)) {
        row.note = Some("Worktree review actions live with the task on the composer/status stack.".into());
    }
    if !task.harness_id.is_empty() {
        row.harness_id = Some(task.harness_id.clone());
    }
    row
}

pub fn delegated_work(tasks: &[DelegatedTask]) -> Option<WorkSection> {
    (!tasks.is_empty()).then(|| {
        // Unlike the bounded cards, the web keeps every server-bounded delegated task in this card.
        WorkSection::new("tasks", "Delegated work", tasks.len(), tasks.iter().any(|task| !matches!(task.state, Some(DelegatedState::ResultAvailable))), tasks.iter().map(delegated_task_row).collect())
    })
}

pub fn side_chat_row(side: &SideChat) -> WorkRow {
    let title = if side.title.is_empty() { "Side chat" } else { side.title.as_str() };
    let meta = if side.interrupted {
        "Stopped when awui restarted."
    } else if side.read_only {
        "Read-only"
    } else {
        "Prompt-only"
    };
    WorkRow::new(side.id.clone(), title.into(), meta.into(), side_chat_readout(side.status.as_ref()), WorkTarget::SideChat(side.id.clone()))
}

pub fn side_chats(sides: &[SideChat]) -> Option<WorkSection> {
    (!sides.is_empty()).then(|| {
        let attention = sides.iter().any(side_chat_wants_attention);
        WorkSection::new("sideChats", "Side chats", sides.len(), attention, sides.iter().take(CARD_ROWS).map(side_chat_row).collect())
    })
}

pub fn race_row(race: &Race) -> WorkRow {
    let title = if race.prompt.is_empty() { "Comparison" } else { race.prompt.as_str() };
    let readout = if race.winner_chat_id.is_some() {
        readout(StatusTone::Done, "Chosen")
    } else if race.members.iter().any(|member| matches!(member.status, Some(RaceMemberStatus::Running))) {
        readout(StatusTone::Working, "Working")
    } else {
        readout(StatusTone::Waiting, "Awaiting review")
    };
    let meta = format!("{} {}", race.members.len(), if race.members.len() == 1 { "chat" } else { "chats" });
    WorkRow::new(race.id.clone(), title.into(), meta, readout, WorkTarget::Race(race.id.clone()))
}

/// Only the current chat's comparisons appear, in the server's newest-first order.
pub fn races(races: &[Race], workspace_id: &str) -> Option<WorkSection> {
    let rows: Vec<WorkRow> = races.iter().filter(|race| race.workspace_id == workspace_id).take(CARD_ROWS).map(race_row).collect();
    (!rows.is_empty()).then(|| {
        let count = races.iter().filter(|race| race.workspace_id == workspace_id).count();
        WorkSection::new("races", "Comparisons and races", count, false, rows)
    })
}

pub fn opinion_row(opinion: &SecondOpinion) -> WorkRow {
    let title = if opinion.ask.is_empty() { format!("Second opinion from turn {}", opinion.turn) } else { opinion.ask.clone() };
    let replied = opinion.report.as_deref().is_some_and(|report| !report.is_empty());
    let readout = readout(if replied { StatusTone::Done } else { StatusTone::Working }, if replied { "Replied" } else { "Working" });
    WorkRow::new(opinion.id.clone(), title, format!("Asked {}", opinion.to), readout, WorkTarget::Chat(opinion.chat_id.clone()))
}

pub fn second_opinions(opinions: &[SecondOpinion]) -> Option<WorkSection> {
    (!opinions.is_empty()).then(|| WorkSection::new("opinions", "Second opinions", opinions.len(), false, opinions.iter().map(opinion_row).collect()))
}

pub fn review_row(thread: &ReviewThread) -> WorkRow {
    let location = thread.anchor.line.map_or_else(|| "?".into(), |line| line.to_string());
    let open = matches!(thread.status, Some(ReviewThreadStatus::Open));
    let readout = readout(if open { StatusTone::Waiting } else { StatusTone::Quiet }, if open { "Open" } else { "Resolved" });
    let meta = thread.notes.first().map_or("Comment thread", |note| note.text.as_str());
    WorkRow::new(thread.id.clone(), format!("{}:{location}", thread.anchor.path), meta.into(), readout, WorkTarget::Review(thread.id.clone()))
}

pub fn review_threads(threads: &[ReviewThread]) -> Option<WorkSection> {
    (!threads.is_empty()).then(|| WorkSection::new("review", "Review comments", threads.len(), false, threads.iter().take(REVIEW_ROWS).map(review_row).collect()))
}

/// The five remote-backed sections in ContextPanel's order. Chapters, transcript runs, jobs,
/// requests and context usage are derived from the chat snapshot by their own view models.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkView {
    pub sections: Vec<WorkSection>,
    /// Unresolved comparisons in this chat's project, for the collapsed rail's badge.
    pub race_count: usize,
}

impl WorkView {
    /// Join the five route responses for one chat. Inputs are borrowed; no client or I/O is needed.
    pub fn from_responses(tasks: &[DelegatedTask], sides: &[SideChat], comparisons: &[Race], workspace_id: &str, opinions: &[SecondOpinion], threads: &[ReviewThread]) -> Self {
        let sections = [delegated_work(tasks), side_chats(sides), races(comparisons, workspace_id), second_opinions(opinions), review_threads(threads)].into_iter().flatten().collect();
        Self { sections, race_count: race_count(comparisons, workspace_id) }
    }

    pub fn section(&self, id: &str) -> Option<&WorkSection> {
        self.sections.iter().find(|section| section.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use awui_client::{DelegatedTasks, Races, ReviewThreads, SecondOpinions, SideChats};
    use serde_json::{Value, json};

    fn fixture(name: &str) -> Value {
        let text = match name {
            "tasks" => include_str!("../../awui-api/tests/fixtures/work-tasks.json"),
            "sides" => include_str!("../../awui-api/tests/fixtures/work-side-chats.json"),
            "races" => include_str!("../../awui-api/tests/fixtures/work-races.json"),
            "opinions" => include_str!("../../awui-api/tests/fixtures/work-opinions.json"),
            "threads" => include_str!("../../awui-api/tests/fixtures/work-review-threads.json"),
            _ => panic!("unknown fixture {name}"),
        };
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn recorded_responses_become_the_context_panels_five_sections() {
        let tasks: DelegatedTasks = serde_json::from_value(fixture("tasks")).unwrap();
        let sides: SideChats = serde_json::from_value(fixture("sides")).unwrap();
        let races: Races = serde_json::from_value(fixture("races")).unwrap();
        let opinions: SecondOpinions = serde_json::from_value(fixture("opinions")).unwrap();
        let threads: ReviewThreads = serde_json::from_value(fixture("threads")).unwrap();
        let view = WorkView::from_responses(&tasks.tasks, &sides.side_chats, &races.races, "ws-alpha", &opinions.opinions, &threads.threads);
        assert_eq!(view.sections.iter().map(|section| section.id).collect::<Vec<_>>(), ["tasks", "sideChats", "races", "opinions", "review"]);
        assert_eq!(view.race_count, 1);

        let task = &view.section("tasks").unwrap().rows[0];
        assert_eq!((task.title.as_str(), task.meta.as_str(), task.readout), ("Panel row", "Agent · fake", readout(StatusTone::Working, "Working")));
        assert_eq!(task.target, WorkTarget::Chat("22222222-2222-4222-8222-222222222222".into()));
        assert_eq!(task.task_id.as_deref(), Some("a1b2"));
        assert_eq!(task.harness_id.as_deref(), Some("fake"));
        assert!(view.section("tasks").unwrap().attention);

        let side = &view.section("sideChats").unwrap().rows[0];
        assert_eq!((side.title.as_str(), side.meta.as_str(), side.readout), ("First question", "Read-only", readout(StatusTone::Done, "Done")));
        assert_eq!(side.target, WorkTarget::SideChat("33333333-3333-4333-8333-333333333333".into()));

        let race = &view.section("races").unwrap().rows[0];
        assert_eq!((race.title.as_str(), race.meta.as_str(), race.readout), ("edit", "2 chats", readout(StatusTone::Working, "Working")));
        assert_eq!(race.target, WorkTarget::Race("66666666-6666-4666-8666-666666666666".into()));

        let opinion = &view.section("opinions").unwrap().rows[0];
        assert_eq!((opinion.title.as_str(), opinion.meta.as_str(), opinion.readout), ("Was that right?", "Asked fake-b", readout(StatusTone::Done, "Replied")));
        assert_eq!(opinion.target, WorkTarget::Chat("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa".into()));

        let thread = &view.section("review").unwrap().rows[0];
        assert_eq!((thread.title.as_str(), thread.meta.as_str(), thread.readout), ("src/a.ts:12", "Call it with the config.", readout(StatusTone::Quiet, "Resolved")));
        assert_eq!(thread.target, WorkTarget::Review("bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb".into()));
    }

    #[test]
    fn task_states_match_every_web_readout_branch() {
        let task = |state: &str, outcome: Option<&str>| {
            serde_json::from_value::<DelegatedTask>(json!({"id":"a1b2","title":"t","harnessId":"fake","state":state,"outcome":outcome})).unwrap()
        };
        for (state, outcome, expected) in [
            ("working", None, readout(StatusTone::Working, "Working")),
            ("waiting_for_user", None, readout(StatusTone::Waiting, "Waiting for you")),
            ("waiting_for_children", None, readout(StatusTone::Waiting, "Waiting")),
            ("result_available", None, readout(StatusTone::Done, "Done")),
            ("result_available", Some("done"), readout(StatusTone::Done, "Done")),
            ("result_available", Some("failed"), readout(StatusTone::Failed, "Failed")),
            ("result_available", Some("cancelled"), readout(StatusTone::Quiet, "Cancelled")),
            ("result_available", Some("interrupted"), readout(StatusTone::Quiet, "Interrupted")),
            ("future_state", None, readout(StatusTone::Quiet, "Unknown")),
        ] {
            assert_eq!(task_readout(&task(state, outcome)), expected, "{state} / {outcome:?}");
        }
        assert!(delegated_work(&[]).is_none());
        assert_eq!(delegated_work(&[task("result_available", Some("done"))]).unwrap().attention, false);
    }

    #[test]
    fn side_chat_words_and_metadata_follow_interruption_then_read_only_then_prompt_only() {
        let side = |status: &str, read_only: bool, interrupted: bool| {
            serde_json::from_value::<SideChat>(json!({"id":"s","title":"","status":status,"readOnly":read_only,"interrupted":interrupted})).unwrap()
        };
        let running = side("running", true, false);
        assert_eq!((side_chat_row(&running).title.as_str(), side_chat_row(&running).readout), ("Side chat", readout(StatusTone::Working, "Running")));
        assert!(side_chat_wants_attention(&running));
        assert_eq!(side_chat_row(&side("done", true, false)).meta, "Read-only");
        assert_eq!(side_chat_row(&side("done", false, false)).meta, "Prompt-only");
        let interrupted = side("needs_attention", true, true);
        assert_eq!(side_chat_row(&interrupted).meta, "Stopped when awui restarted.");
        assert_eq!(side_chat_readout(interrupted.status.as_ref()), readout(StatusTone::Waiting, "Needs attention"));
        assert_eq!(side_chat_row(&side("error", false, false)).readout, readout(StatusTone::Failed, "Error"));
        assert_eq!(side_chat_row(&side("paused", false, false)).readout, readout(StatusTone::Quiet, "Unknown"));
        assert!(!side_chat_wants_attention(&side("done", true, false)));
        assert!(side_chats(&[]).is_none());
    }

    #[test]
    fn races_filter_workspace_bound_eight_and_prefer_chosen_over_running() {
        let race = |id: &str, workspace: &str, prompt: &str, winner: Option<&str>, status: &str| {
            serde_json::from_value::<Race>(json!({"id":id,"workspaceId":workspace,"prompt":prompt,"winnerChatId":winner,"members":[{"status":status}]})).unwrap()
        };
        let chosen = race("chosen", "ours", "", Some("child"), "running");
        assert_eq!((race_row(&chosen).title.as_str(), race_row(&chosen).meta.as_str(), race_row(&chosen).readout), ("Comparison", "1 chat", readout(StatusTone::Done, "Chosen")));
        let waiting = race("waiting", "ours", "Try both", None, "failed");
        assert_eq!(race_row(&waiting).readout, readout(StatusTone::Waiting, "Awaiting review"));
        let other = race("other", "other-project", "Not ours", None, "running");
        let rows = races(&[chosen.clone(), waiting.clone(), other], "ours").unwrap();
        assert_eq!((rows.count, rows.rows.len()), (2, 2));
        assert_eq!(race_count(&[chosen.clone(), waiting.clone()], "ours"), 1);
        assert!(races(&[chosen], "other-project").is_none());
        let many: Vec<Race> = (0..10).map(|n| race(&format!("r{n}"), "ours", "compare", None, "settled")).collect();
        let card = races(&many, "ours").unwrap();
        assert_eq!((card.count, card.rows.len()), (10, CARD_ROWS));
    }

    #[test]
    fn opinions_distinguish_an_empty_question_and_an_empty_but_present_report() {
        let pending: SecondOpinion = serde_json::from_value(json!({"id":"o","turn":7,"to":"claude","chatId":"c","ask":"","report":null})).unwrap();
        assert_eq!((opinion_row(&pending).title.as_str(), opinion_row(&pending).readout), ("Second opinion from turn 7", readout(StatusTone::Working, "Working")));
        let empty_report: SecondOpinion = serde_json::from_value(json!({"id":"o","turn":7,"to":"claude","chatId":"c","ask":"Check","report":""})).unwrap();
        assert_eq!(opinion_row(&empty_report).readout, readout(StatusTone::Working, "Working"));
        let replied = SecondOpinion { report: Some("A bounded answer.".into()), ..empty_report };
        assert_eq!(opinion_row(&replied).readout, readout(StatusTone::Done, "Replied"));
        assert!(second_opinions(&[]).is_none());
    }

    #[test]
    fn reviews_use_first_note_location_status_and_twelve_row_bound() {
        let open: ReviewThread = serde_json::from_value(json!({"id":"r","anchor":{"path":"src/a.ts","line":null},"notes":[],"status":"open"})).unwrap();
        assert_eq!((review_row(&open).title.as_str(), review_row(&open).meta.as_str(), review_row(&open).readout), ("src/a.ts:?", "Comment thread", readout(StatusTone::Waiting, "Open")));
        let future: ReviewThread = serde_json::from_value(json!({"id":"r","anchor":{"path":"src/a.ts","line":2},"notes":[],"status":"archived"})).unwrap();
        assert_eq!(review_row(&future).readout, readout(StatusTone::Quiet, "Resolved"));
        let many: Vec<ReviewThread> = (0..14).map(|n| serde_json::from_value(json!({"id":format!("r{n}"),"anchor":{"path":"a.ts","line":n},"notes":[],"status":"open"})).unwrap()).collect();
        let section = review_threads(&many).unwrap();
        assert_eq!((section.count, section.rows.len()), (14, REVIEW_ROWS));
        assert!(review_threads(&[]).is_none());
    }

    #[test]
    fn only_non_empty_sections_and_exact_review_note_are_returned() {
        let mut task: DelegatedTask = serde_json::from_value(fixture("tasks")["tasks"][0].clone()).unwrap();
        task.title.clear();
        task.harness_id.clear();
        task.state = Some(DelegatedState::ResultAvailable);
        task.reviewable = true;
        let row = delegated_task_row(&task);
        assert_eq!((row.title.as_str(), row.meta.as_str()), ("a1b2", "Agent · delegated"));
        assert_eq!(row.note.as_deref(), Some("Worktree review actions live with the task on the composer/status stack."));
        assert!(row.harness_id.is_none());

        task.child_chat_id = None;
        let row = delegated_task_row(&task);
        assert_eq!(row.target, WorkTarget::Task("a1b2".into()));
        assert_eq!(row.task_id.as_deref(), Some("a1b2"));
        assert_eq!(row.child_chat_id, None);

        let view = WorkView::from_responses(&[], &[], &[], "ws", &[], &[]);
        assert!(view.sections.is_empty());
        assert_eq!(view.race_count, 0);
        assert!(view.section("tasks").is_none());
    }

    #[test]
    fn sections_keep_server_order_and_bound_the_same_rows_as_the_web_selector() {
        let sides: Vec<SideChat> = (0..10).map(|n| serde_json::from_value(json!({"id":format!("s{n}"),"title":"Side","status":"done"})).unwrap()).collect();
        let section = side_chats(&sides).unwrap();
        assert_eq!((section.count, section.rows.len()), (10, CARD_ROWS));
        assert_eq!((section.rows[0].id.as_str(), section.rows[7].id.as_str()), ("s0", "s7"));
        assert!(!section.attention);

        let opinions: Vec<SecondOpinion> = (0..3).map(|n| serde_json::from_value(json!({"id":format!("o{n}"),"turn":n+1,"to":"claude","chatId":"c","ask":"Ask","report":null})).unwrap()).collect();
        let section = second_opinions(&opinions).unwrap();
        assert_eq!(section.rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(), ["o0", "o1", "o2"]);
    }
}
