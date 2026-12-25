//! The chat as the screen draws it: turns made of a prompt, a process card (the run's tool calls and
//! thoughts) and an answer, plus the requests that are waiting on a person.
//!
//! This is a view model, not the wire. It mirrors what `src/web/turns.ts` builds from the server's
//! `ChatItem`s (prompt, process fold, answer), so the drawing code never sees a harness's shape and a
//! fixture can stand in for a server in a still. `awui-client`'s items are folded into it by one
//! function (`fold`), and nothing else in the app reads the wire.

/// The kind of a tool call as its row draws it: the glyph and the hue come from here. A test run and a
/// plan have their own marks (`tool-kinds.ts`), so they are kinds of their own, not a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Read,
    Edit,
    Write,
    Command,
    Test,
    Search,
    Web,
    Agent,
    Plan,
    Script,
    /// An MCP server's tool: drawn as a monogram chip, not a glyph.
    Mcp,
    Other,
}

/// Where a call is in its life. A running row wears the harness rule and tint; a failed one is
/// marked by its glyph and its reason, never by a second alarm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Running,
    Done,
    Failed,
}

/// One diff row, already classified, with the line numbers the harness reported (0 = none).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffRow {
    pub kind: DiffKind,
    pub old: u32,
    pub new: u32,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffKind {
    Add,
    Remove,
    Context,
    Hunk,
}

/// One tool call: "Edited **src/server.ts**   +3 −2".
#[derive(Clone, Debug)]
pub struct ToolCall {
    pub id: String,
    pub kind: Kind,
    /// The server's monogram for an MCP call ("T" for tracker).
    pub monogram: Option<char>,
    /// The sentence's verb and its quiet lead: "Edited", "Ran", "Searched for".
    pub verb: String,
    /// What it acted on, drawn in mono and a step firmer: a path, a command, a query.
    pub target: String,
    /// A dimmer tail after the target ("in src").
    pub tail: String,
    /// The row's one fact on the right: "+3 −2", "5 passed", "5 lines". Empty when there is none.
    pub fact: String,
    pub status: Status,
    pub diff: Vec<DiffRow>,
    /// The background jobs this call started or inspected, as that call last reported them.
    pub jobs: Vec<BackgroundJob>,
    /// Bounded output text for an opened row.
    pub output: String,
    /// A failed call's reason.
    pub error: String,
}

impl ToolCall {
    pub fn new(id: &str, kind: Kind, verb: &str, target: &str) -> ToolCall {
        ToolCall {
            id: id.to_string(),
            kind,
            monogram: None,
            verb: verb.to_string(),
            target: target.to_string(),
            tail: String::new(),
            fact: String::new(),
            status: Status::Done,
            diff: Vec::new(),
            jobs: Vec::new(),
            output: String::new(),
            error: String::new(),
        }
    }

    pub fn fact(mut self, fact: &str) -> ToolCall {
        self.fact = fact.to_string();
        self
    }

    pub fn tail(mut self, tail: &str) -> ToolCall {
        self.tail = tail.to_string();
        self
    }

    pub fn status(mut self, status: Status) -> ToolCall {
        self.status = status;
        self
    }

    pub fn diff(mut self, rows: Vec<DiffRow>) -> ToolCall {
        self.diff = rows;
        self
    }

    pub fn output(mut self, output: &str) -> ToolCall {
        self.output = output.to_string();
        self
    }

    pub fn error(mut self, error: &str) -> ToolCall {
        self.error = error.to_string();
        self.status = Status::Failed;
        self
    }

    pub fn monogram(mut self, c: char) -> ToolCall {
        self.monogram = Some(c);
        self
    }

    /// Whether the row has anything to open onto.
    pub fn has_body(&self) -> bool {
        !self.diff.is_empty() || !self.output.is_empty() || !self.error.is_empty()
    }
}

/// Whether a background job runs a command or an agent task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobKind {
    Shell,
    Task,
}

/// A background job's state as its newest report describes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobStatus {
    Running,
    Done,
    Failed,
    Stopped,
}

/// A command or task the agent left running in the background, without the harness-specific widget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackgroundJob {
    pub id: String,
    pub kind: JobKind,
    pub status: JobStatus,
    pub label: String,
    pub title: Option<String>,
    pub started_at: Option<u64>,
    pub ended_at: Option<u64>,
    pub duration_ms: Option<u64>,
    pub exit_code: Option<i64>,
    pub output: Option<String>,
}

/// One latest report per job id. Reports follow transcript order, so a later call replaces an earlier row;
/// active work leads the panel and otherwise the newest report comes first.
pub fn background_jobs(turns: &[Turn]) -> Vec<BackgroundJob> {
    let mut latest = std::collections::HashMap::new();
    let mut reports = 0u64;
    for process in turns.iter().filter_map(|turn| turn.process.as_ref()) {
        for step in &process.steps {
            let jobs = match step {
                Step::Tool(call) => &call.jobs,
                // A delegated call is a separate step, but it still reports background jobs from its tool item.
                Step::Agents { jobs, .. } => jobs,
                _ => continue,
            };
            for job in jobs {
                latest.insert(job.id.clone(), (reports, job));
                reports += 1;
            }
        }
    }
    let mut order = latest.into_iter().map(|(_, report)| report).collect::<Vec<_>>();
    // A timestamp is optional, so transcript order decides which report is the most recent.
    order.sort_by_key(|(at, job)| (job.status != JobStatus::Running, std::cmp::Reverse(*at)));
    order.into_iter().map(|(_, job)| job.clone()).collect()
}
/// One delegated run inside an agents block ("scout: Find where the server starts").
#[derive(Clone, Debug)]
pub struct AgentRun {
    pub name: String,
    pub task: String,
    /// "1 tool · 2.3k tok · 1s · $0.0012".
    pub meta: String,
    pub done: bool,
    /// The linked computer the run went to (`delegate_task`'s `computer`), and the state of that link; `None` runs here.
    pub computer: Option<(String, crate::computers::RunLink)>,
}

/// One run of a thought's folded one-line preview (`Conversation.tsx` `summaryLine`): plain words, or
/// an inline-code span the preview draws as the same chip the opened body draws.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SummaryPart {
    Text(String),
    Code(String),
}

/// A step inside a process card.
#[derive(Clone, Debug)]
pub enum Step {
    /// A delegation: "Ran 2 agents: scout, worker", opened onto one row per run.
    Agents { id: String, title: String, runs: Vec<AgentRun>, jobs: Vec<BackgroundJob> },
    Tool(ToolCall),
    /// A thought between calls: a one-line preview, the whole text when opened. `took` is the settled
    /// duration in words (`Thought · 2s`), present only past the web's 1.5 s floor; a streaming thought
    /// titles itself "Thinking" and carries no duration (`Conversation.tsx` `ThoughtRow`).
    Thought { id: String, text: String, took: Option<String>, streaming: bool },
    /// A reply the agent wrote to the user between calls (`Conversation.tsx` `InterimReply`): the
    /// answer's look, no actions. It closes the work stretch before it; the next stretch is a new fold.
    Reply { id: String, text: String, streaming: bool },
    /// Prose inside the work after the answer: grey process text at thought size, not a reply
    /// (`Conversation.tsx` `process-text`).
    Text { id: String, text: String },
    /// A request still waiting on the person (`Conversation.tsx` `RequestRow`): a still amber dot,
    /// its kind word, the subject the card above says in full, and the whole ask when opened.
    Waiting { id: String, text: String, kind_word: String, subject: String, detail: String },
    /// A request settled inside the run: the outcome in full ("Approved", "Denied", "Chose …"),
    /// the title's first line, and the whole ask with any denial reason when opened.
    Settled { id: String, text: String, kind_word: String, title: String, outcome: String, detail: String, approved: bool },
    /// A harness notice inside the run (`Conversation.tsx` `NoticeRow`): an extension's disclosure
    /// (a `detail` behind a `title`), a chat or budget link, or a plain line. Compaction notices
    /// draw as the divider (`fold::compaction_title`); error and ambient notices never reach a
    /// step — the fold puts those on the turn (`Turn::errors`, `Turn::after`), as `turns.ts` does.
    Notice(Notice),
}

/// One notice item as the fold carries it (`protocol.ts` `NoticeItem`, bounded by the fold).
#[derive(Clone, Debug)]
pub struct Notice {
    pub id: String,
    /// A usage-limit offer asks in chat; ordinary notices leave this empty.
    pub fallback: Option<awui_client::FallbackOffer>,
    /// `info`, `warning`, or `error`.
    pub level: String,
    pub text: String,
    /// A label for an expandable notice (an extension's message), when a `detail` stands behind it.
    pub title: Option<String>,
    /// The full text behind the disclosure, when `text` only summarizes it.
    pub detail: Option<String>,
    /// The detail is the harness's Markdown, drawn as prose instead of verbatim.
    pub detail_markdown: bool,
    /// A chat this notice points at (where a handoff went), on a client that can open one.
    pub chat_id: Option<String>,
    /// The bot whose spend cap a `Raise budget` opens (`NoticeAction`), when it names one.
    pub budget_bot: Option<String>,
    /// The room whose spend cap a `Raise budget` opens, when it names one.
    pub budget_room: Option<String>,
    /// A continued-on source chat's line offers "Bring back" (`action.kind == "bring-back"`).
    pub bring_back: bool,
    /// The compaction the transcript starts at: its session still holds what came before, read apart.
    pub earlier: bool,
}

/// The run's card: "Worked for 1s · Used 8 tools".
#[derive(Clone, Debug)]
pub struct Process {
    pub id: String,
    /// "Worked for 1s", or the live phase while the run goes ("Working", "Running tests").
    pub label: String,
    pub steps: Vec<Step>,
    /// The run is still going: the head's clock rolls and the last row is live.
    pub live: bool,
}

impl Process {
    pub fn tools(&self) -> impl Iterator<Item = &ToolCall> {
        self.steps.iter().filter_map(|s| match s {
            Step::Tool(t) => Some(t),
            _ => None,
        })
    }

    /// What "Used N tools" counts: every call, and every delegated run (an agent is a tool of the lead's).
    pub fn tool_count(&self) -> usize {
        self.steps
            .iter()
            .map(|s| match s {
                Step::Tool(_) => 1,
                Step::Agents { runs, .. } => runs.len(),
                _ => 0,
            })
            .sum()
    }

    /// The fold holds a successful compaction (`Conversation.tsx` `compacted`): its head wears
    /// the small `Compacted` chip while it is shut, and the divider stands in the body when open.
    pub fn compacted(&self) -> bool {
        self.steps.iter().any(|step| matches!(step, Step::Notice(notice) if crate::fold::is_compaction_notice(notice)))
    }

    pub fn failed(&self) -> usize {
        self.tools().filter(|t| t.status == Status::Failed).count()
    }

    /// The kinds the run used, in first-use order, for the head's icon stack.
    pub fn kinds(&self) -> Vec<Kind> {
        let mut seen = Vec::new();
        for step in &self.steps {
            let kind = match step {
                Step::Tool(call) => call.kind,
                Step::Agents { .. } => Kind::Agent,
                _ => continue,
            };
            if !seen.contains(&kind) {
                seen.push(kind);
            }
        }
        if self.steps.iter().any(|s| matches!(s, Step::Thought { .. })) {
            // Thoughts wear their own mark, last, as in the web's stack.
        }
        seen
    }
}

/// A plan the agent proposed: drawn as its own card above the answer, with Revise and Implement.
#[derive(Clone, Debug)]
pub struct Plan {
    pub title: String,
    pub items: Vec<String>,
}

/// One line of the agent's checklist.
#[derive(Clone, Debug)]
pub struct Todo {
    /// The phase the harness grouped it under, when it groups at all (`TodoItem.phase`).
    pub phase: Option<String>,
    pub text: String,
    /// The harness's own status word (`in_progress`, `completed`, …), unmapped.
    pub status: String,
    pub done: bool,
}

/// A changed file in the edit summary under the answer.
#[derive(Clone, Debug)]
pub struct FileChange {
    pub dir: String,
    pub name: String,
    pub added: u32,
    pub removed: u32,
}

/// One turn: what the person asked, what the agent did, what it said.
#[derive(Clone, Debug)]
pub struct Turn {
    pub id: String,
    pub prompt: String,
    /// Who sent the prompt when it was not typed here (`agent`/`guest`); the web's source badge.
    pub prompt_source: Option<String>,
    pub time: String,
    pub process: Option<Process>,
    /// The work after the answer, folded below it (`turns.ts` `workAfter`); `None` when the agent
    /// called nothing after writing its reply.
    pub work_after: Option<Process>,
    /// The model this turn switched to, when it differs from the last turn's (`Switched to …`).
    pub model_switch: Option<String>,
    /// The answer as Markdown; it streams in, so it can be unfinished.
    pub answer: String,
    pub files: Vec<FileChange>,
    pub plan: Option<Plan>,
    /// The pages the agent published this turn, shown above the answer (`turns.ts` `renders`).
    pub pages: Vec<crate::turns::HtmlRenderRef>,
    /// The turn's run is still going.
    pub running: bool,
    /// The answer text is still streaming: its actions wait for the last token (the web's
    /// `!item.streaming`), not for the whole run to settle.
    pub answer_streaming: bool,
    /// The answer row's own error word (`Stopped` included); the web draws it under the answer.
    pub answer_error: Option<String>,
    /// How the settled turn ended, as the web fold reads it; a live turn has none.
    pub ending: Option<crate::turns::TurnEnding>,
    /// Error notices stay visible under the answer instead of inside the fold (`turns.ts` `errors`).
    pub errors: Vec<Notice>,
    /// Notices that arrived while the agent was idle, shown after the turn (`turns.ts` `after`).
    pub after: Vec<Notice>,
}

/// What a request asks of the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RequestKind {
    /// A plain approval: Deny and Approve, with an optional denial note.
    Approval,
    /// A question with choices.
    Question { choices: Vec<String> },
    /// A one-line text answer (`input`). A secret one masks the field and never starts from the prefill.
    Text { secret: bool },
    /// A multi-line answer (`editor`), 8 rows as the web draws it.
    Editor,
    /// A whole structured form (`form`), answered by controls rather than choice buttons.
    Form,
}

/// A request waiting on the person: the card above the composer.
#[derive(Clone, Debug)]
pub struct Request {
    pub id: String,
    pub kind: RequestKind,
    pub title: String,
    pub detail: String,
    /// The exact thing being asked about, in mono ("The fake agent wants to read README.md").
    pub subject: String,
    /// Seconds it has waited, for the head's "2s".
    pub waited: u32,
    /// Optional deadline timestamp (ms since epoch), when the harness sets `expiresAt`.
    pub expires_at: Option<u64>,
    /// A question's option descriptions (`optionDetails`), aligned with its choices by index; empty when it sent none.
    pub details: Vec<String>,
    /// An input field's prefill (never a secret's; the web never fills a masked answer back).
    pub prefill: String,
    /// An input field's placeholder.
    pub placeholder: String,
}

/// The status a header or a row shows for a chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunState {
    Idle,
    Working,
    Asking,
    Failed,
}

impl RunState {
    pub fn word(self) -> &'static str {
        match self {
            RunState::Idle => "Idle",
            RunState::Working => "Working",
            RunState::Asking => "Needs you",
            RunState::Failed => "Failed",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_keep_first_use_order_and_count_once() {
        let p = Process {
            id: "p".into(),
            label: "Worked for 1s".into(),
            steps: vec![
                Step::Tool(ToolCall::new("1", Kind::Edit, "Edited", "a.rs")),
                Step::Tool(ToolCall::new("2", Kind::Read, "Read", "b.rs")),
                Step::Tool(ToolCall::new("3", Kind::Edit, "Edited", "c.rs")),
            ],
            live: false,
        };
        assert_eq!(p.kinds(), vec![Kind::Edit, Kind::Read]);
        assert_eq!(p.tool_count(), 3);
    }

    #[test]
    fn a_failed_call_counts_and_has_a_body() {
        let call = ToolCall::new("1", Kind::Command, "Ran", "cargo test").error("exit 101");
        assert_eq!(call.status, Status::Failed);
        assert!(call.has_body());
    }
}
