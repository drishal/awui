//! The composer's status island as rules without a window (`src/web/island.ts`, which this follows line for line): which
//! live thing it names, which one waits in the bubble beside it, and which changes earn a moment's peek. The client draws it.
//!
//! The order is how much a thing needs the person: a question, then something stuck, then other agents at work, the plan,
//! what waits to be sent, and last what is merely true (the last turn's changes, the branch).

use std::collections::HashSet;

use crate::job_progress::JobProgress;
use crate::todo_tree::{TodoItem, is_active, is_done};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Section { Activity, Queue, Plan, Recap, Git, Context }

impl Section {
    /// In the order the island lists them.
    pub const ALL: [Section; 6] = [Section::Activity, Section::Queue, Section::Plan, Section::Recap, Section::Git, Section::Context];

    pub fn label(self) -> &'static str {
        match self { Section::Activity => "Activity", Section::Queue => "Queue", Section::Plan => "Plan", Section::Recap => "Recap", Section::Git => "Git", Section::Context => "Context" }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark { Ask, Warn, Busy, Progress, Done, Failed, Queue, Recap, Git, Env, Context, Full }

/// One thing the island can say, as its pill or as the bubble beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    /// Stable while it is the same thing: words that change under one id change in place, a new id crossfades.
    pub id: String,
    /// The section a press opens.
    pub section: Section,
    pub mark: Mark,
    pub label: String,
    pub detail: Option<String>,
    /// What the bubble says, where there is room for a word or two.
    pub short: String,
    /// Done and total, for the ring.
    pub progress: Option<(usize, usize)>,
}

impl Note {
    fn new(id: impl Into<String>, section: Section, mark: Mark, label: impl Into<String>, short: impl Into<String>) -> Self {
        Note { id: id.into(), section, mark, label: label.into(), detail: None, short: short.into(), progress: None }
    }

    fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// The label and its detail as one sentence, for a name read aloud.
    pub fn words(&self) -> String {
        match &self.detail { Some(detail) => format!("{}, {detail}", self.label), None => self.label.clone() }
    }
}

/// One delegated task, as much of it as the island reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub live: bool,
    pub asking: Option<String>,
    pub done: bool,
    pub failed: bool,
}

/// One background job.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Job { pub id: String, pub label: String, pub status: String }

/// The branch and what is changed on it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Git { pub branch: Option<String>, pub head: Option<String>, pub files: usize, pub conflicts: usize, pub operation: Option<String> }

/// The last turn's evidence: its count line, and whether something in it failed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Recap { pub counts: String, pub failed: bool }

/// One side chat.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Side {
    pub id: String,
    pub title: String,
    pub status: String,
    /// Its last run was cut by an awui restart: there is nothing in it to answer.
    pub interrupted: bool,
}

impl Side {
    fn name(&self) -> &str { if self.title.is_empty() { "Side chat" } else { &self.title } }
}

/// What the Active work panel would hold, where the island stands in for it (`status_place: composer`, "Live Island").
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Panel {
    /// Rows only the panel lists: agent runs, the parent chat, ended jobs, side chats, comparisons, second opinions, review comments.
    pub more: usize,
    pub sides: Vec<Side>,
    /// The share of the context window in use, 0 to 100; `None` where the harness reports none.
    pub percent: Option<f64>,
}

/// From here on the context ring turns amber, and reaching it is news.
pub const CONTEXT_FULL: usize = 80;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Input {
    /// A request waits for the person; its card, right below, is where it is answered.
    pub asking: bool,
    pub working: bool,
    pub notice: Option<String>,
    /// A queued message ran while it was being edited.
    pub lost: bool,
    pub steering: Vec<String>,
    pub follow_up: Vec<String>,
    /// Each step in words ("Hand off: …").
    pub chain: Vec<String>,
    pub chain_paused: Option<String>,
    pub jobs: Option<JobProgress>,
    pub background: Vec<Job>,
    pub tasks: Vec<Task>,
    /// The ended jobs and agents the person has opened the island on: they keep their rows and are not named again.
    pub seen: HashSet<String>,
    pub todos: Vec<TodoItem>,
    pub recap: Option<Recap>,
    pub git: Option<Git>,
    /// direnv loads an environment here.
    pub env: bool,
    /// `None` wherever there is an Active work panel to hold it.
    pub panel: Option<Panel>,
}

impl Input {
    fn sides(&self) -> &[Side] { self.panel.as_ref().map_or(&[], |panel| &panel.sides) }
    fn sides_live(&self) -> impl Iterator<Item = &Side> { self.sides().iter().filter(|side| side.status == "running") }
    fn context_share(&self) -> Option<usize> { Some(self.panel.as_ref()?.percent?.round().clamp(0.0, 100.0) as usize) }
}

fn plural(n: usize, one: &str) -> String { if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") } }
fn one_line(text: &str) -> String { text.trim().lines().next().unwrap_or("").chars().take(160).collect() }

/// How many other agents and jobs are at work: subagents, delegated tasks, side chats, background commands.
pub fn live_workers(input: &Input) -> (usize, usize) {
    let active = |mode: &str| input.jobs.as_ref().filter(|jobs| jobs.mode == mode).map_or(0, |jobs| jobs.active);
    let running = input.background.iter().filter(|job| job.status == "running").count();
    (active("inline") + input.tasks.iter().filter(|task| task.live).count() + input.sides_live().count(), active("background").max(running))
}

/// Everything the island could say, the most pressing first.
pub fn notes(input: &Input) -> Vec<Note> {
    let mut notes = Vec::new();
    if input.asking {
        notes.push(Note::new("ask", Section::Activity, Mark::Ask, "Waiting for your answer", "Asking"));
    }
    if let Some(task) = input.tasks.iter().find(|task| task.live && task.asking.is_some()) {
        let mut note = Note::new(format!("task-ask:{}", task.id), Section::Activity, Mark::Ask, format!("{} needs an answer", task.title), "Asking");
        note.detail = task.asking.as_deref().map(one_line).filter(|words| !words.is_empty());
        notes.push(note);
    }
    if let Some(side) = input.sides().iter().find(|side| side.status == "needs_attention" && !side.interrupted) {
        notes.push(Note::new(format!("side-ask:{}", side.id), Section::Activity, Mark::Ask, format!("{} needs you", side.name()), "Asking"));
    }
    if let Some(reason) = input.chain_paused.as_ref().filter(|_| !input.chain.is_empty()) {
        notes.push(Note::new("paused", Section::Queue, Mark::Warn, "Next steps paused", "Paused").detail(one_line(reason)));
    }
    if input.lost {
        notes.push(Note::new("lost", Section::Activity, Mark::Warn, "Your edit is in the composer", "Edit").detail("The message ran first"));
    }
    if let Some(notice) = &input.notice {
        notes.push(Note::new("notice", Section::Activity, Mark::Warn, one_line(notice), "Waiting"));
    }
    // A run a restart cut has nothing to answer: below what does, above what only runs.
    if let Some(side) = input.sides().iter().find(|side| side.interrupted) {
        notes.push(Note::new(format!("side-cut:{}", side.id), Section::Activity, Mark::Warn, one_line(side.name()), "Stopped").detail("Stopped when awui restarted"));
    }
    let done = input.todos.iter().filter(|todo| is_done(&todo.status)).count();
    let total = input.todos.len();
    let open = done < total;
    let plan = (total > 0).then(|| {
        let step = input.todos.iter().find(|todo| is_active(&todo.status) && !is_done(&todo.status)).or_else(|| input.todos.iter().find(|todo| !is_done(&todo.status)));
        let label = step.map_or_else(|| "Plan finished".into(), |todo| one_line(&todo.text));
        let mut note = Note::new("plan", Section::Plan, if open { Mark::Progress } else { Mark::Done }, label, format!("{done}/{total}")).detail(format!("{done}/{total}"));
        note.progress = Some((done, total));
        note
    });
    let (agents, jobs) = live_workers(input);
    let workers = (agents + jobs > 0).then(|| {
        let words = [(agents, "agent"), (jobs, "job")].iter().filter(|(n, _)| *n > 0).map(|(n, one)| plural(*n, one)).collect::<Vec<_>>().join(", ");
        // A lone worker is named; a crowd is counted.
        let only = (agents + jobs == 1)
            .then(|| input.tasks.iter().find(|task| task.live).map(|task| task.title.as_str())
                .or_else(|| input.sides_live().next().map(Side::name))
                .or_else(|| input.background.iter().find(|job| job.status == "running").map(|job| job.label.as_str())))
            .flatten();
        match only {
            Some(name) => Note::new("workers", Section::Activity, Mark::Busy, one_line(name), words).detail(if agents > 0 { "Agent running" } else { "Job running" }),
            None => Note::new("workers", Section::Activity, Mark::Busy, format!("{words} running"), words),
        }
    });
    // The plan is what the person asked for; its helpers wait in the bubble, unless one of them needs something.
    let live_plan = plan.clone().filter(|_| open);
    if input.working {
        notes.extend(live_plan);
        notes.extend(workers);
    } else {
        notes.extend(workers);
        notes.extend(live_plan);
    }
    let held = input.steering.len() + input.follow_up.len() + input.chain.len();
    if let Some(first) = input.steering.iter().chain(&input.follow_up).chain(&input.chain).next() {
        let label = if held == 1 { "Up next".to_string() } else { format!("{held} up next") };
        notes.push(Note::new("queue", Section::Queue, Mark::Queue, label, format!("{held} queued")).detail(one_line(first)));
    }
    if let Some(recap) = &input.recap {
        notes.push(Note::new("recap", Section::Recap, if recap.failed { Mark::Failed } else { Mark::Recap }, "Last turn", "Recap").detail(recap.counts.clone()));
    }
    notes.extend(plan.filter(|_| !open));
    if agents + jobs == 0 {
        notes.extend(ended_note(input));
    }
    notes.extend(input.git.as_ref().map(git_note));
    if input.panel.is_some() {
        let share = input.context_share();
        let mark = if share.is_some_and(|share| share >= CONTEXT_FULL) { Mark::Full } else { Mark::Context };
        let (detail, short) = share.map_or_else(|| ("Usage not reported".into(), "Context".into()), |share| (format!("{share}% used"), format!("{share}%")));
        let mut note = Note::new("context", Section::Context, mark, "Context", short).detail(detail);
        note.progress = Some((share.unwrap_or(0), 100));
        notes.push(note);
    }
    // A branch carries its environment as a mark in its own words; without one, direnv says it here.
    if input.env && input.git.is_none() {
        notes.push(Note::new("env", Section::Git, Mark::Env, "direnv", "direnv").detail("Environment loaded"));
    }
    notes
}

/// What is over and still listed.
pub fn ended_ids(input: &Input) -> impl Iterator<Item = &str> {
    input.tasks.iter().filter(|task| !task.live).map(|task| task.id.as_str())
        .chain(input.background.iter().filter(|job| job.status != "running").map(|job| job.id.as_str()))
}

/// Work that is over still has its rows (an answer to open, an output to read), so something has to lead to them until they
/// were looked at.
fn ended_note(input: &Input) -> Option<Note> {
    let how = |done: bool, failed: bool| if done { "finished" } else if failed { "failed" } else { "stopped" };
    let over: Vec<(&str, &str, &str)> = input.tasks.iter().filter(|task| !input.seen.contains(&task.id)).map(|task| ("Agent", task.title.as_str(), how(task.done, task.failed)))
        .chain(input.background.iter().filter(|job| !input.seen.contains(&job.id)).map(|job| ("Job", job.label.as_str(), how(job.status == "done", job.status == "failed"))))
        .collect();
    let failed = over.iter().filter(|one| one.2 == "failed").count();
    let stopped = over.iter().filter(|one| one.2 == "stopped").count();
    let (mark, short) = if failed > 0 { (Mark::Failed, "Failed") } else if stopped > 0 { (Mark::Warn, "Stopped") } else { (Mark::Done, "Done") };
    match over.as_slice() {
        [] => None,
        [(what, label, how)] => Some(Note::new("ended", Section::Activity, mark, one_line(label), short).detail(format!("{what} {how}"))),
        _ => {
            let count = |what: &str| over.iter().filter(|one| one.0 == what).count();
            let words = [(count("Agent"), "agent"), (count("Job"), "job")].iter().filter(|(n, _)| *n > 0).map(|(n, one)| plural(*n, one)).collect::<Vec<_>>().join(", ");
            let note = Note::new("ended", Section::Activity, mark, format!("{words} finished"), short);
            Some(if failed > 0 { note.detail(format!("{failed} failed")) } else if stopped > 0 { note.detail(format!("{stopped} stopped")) } else { note })
        }
    }
}

fn git_note(git: &Git) -> Note {
    let branch = git.branch.clone().or_else(|| git.head.clone()).unwrap_or_else(|| "No commits".into());
    let state = if git.conflicts > 0 {
        plural(git.conflicts, "conflict")
    } else if let Some(operation) = &git.operation {
        format!("{operation} under way")
    } else if git.files > 0 {
        format!("{} changed", plural(git.files, "file"))
    } else {
        "clean".into()
    };
    let short = if git.conflicts > 0 { state.clone() } else if git.files > 0 { git.files.to_string() } else { String::new() };
    Note::new("git", Section::Git, Mark::Git, branch, short).detail(state)
}

/// What the bubble holds: the branch when nothing else waits, so git is always one press away; never the pill's own section
/// twice, except that a question's press goes to its card, so its own section is only reached from here. The composer's own
/// ring already says how full the context is, so its note waits here only once that is worth saying twice.
pub fn bubble(notes: &[Note]) -> Option<&Note> {
    let main = notes.first()?;
    notes[1..].iter().find(|note| note.mark != Mark::Context && (note.section != main.section || main.id == "ask"))
}

/// The sections that hold something, in their one order.
pub fn sections(input: &Input) -> Vec<Section> {
    Section::ALL
        .into_iter()
        .filter(|section| match section {
            Section::Activity => input.jobs.is_some() || !input.background.is_empty() || !input.tasks.is_empty() || input.notice.is_some() || input.lost || input.panel.as_ref().is_some_and(|panel| panel.more > 0),
            Section::Queue => !(input.steering.is_empty() && input.follow_up.is_empty() && input.chain.is_empty()),
            Section::Plan => !input.todos.is_empty(),
            Section::Recap => input.recap.is_some(),
            Section::Git => input.git.is_some() || input.env,
            Section::Context => input.panel.is_some(),
        })
        .collect()
}

/// A change worth a moment: `urgent` ones ignore the quiet after a run of peeks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event { pub note: Note, pub urgent: bool }

/// What just changed between two readings of one chat, the most pressing first; `None` when nothing is news.
pub fn event(before: &Input, now: &Input) -> Option<Event> {
    let calm = |note| Some(Event { note, urgent: false });
    // One never seen running is history, not news.
    let was_live: HashSet<&str> = before.tasks.iter().filter(|task| task.live).map(|task| task.id.as_str()).collect();
    let was_running: HashSet<&str> = before.background.iter().filter(|job| job.status == "running").map(|job| job.id.as_str()).collect();
    let tasks: Vec<&Task> = now.tasks.iter().filter(|task| !task.live && was_live.contains(task.id.as_str())).collect();
    let jobs: Vec<&Job> = now.background.iter().filter(|job| job.status != "running" && was_running.contains(job.id.as_str())).collect();
    let ended = |failed: bool| -> Vec<&str> {
        let status = if failed { "failed" } else { "done" };
        tasks.iter().filter(|task| if failed { task.failed } else { task.done }).map(|task| task.title.as_str())
            .chain(jobs.iter().filter(|job| job.status == status).map(|job| job.label.as_str()))
            .collect()
    };
    let said = |names: &[&str], word: &str| if names.len() == 1 { word.to_string() } else { format!("{} {}", names.len(), word.to_lowercase()) };
    let failed = ended(true);
    if let Some(first) = failed.first() {
        let note = Note::new(format!("failed:{}", failed.join("|")), Section::Activity, Mark::Failed, said(&failed, "Failed"), "Failed").detail(one_line(first));
        return Some(Event { note, urgent: true });
    }
    let finished = ended(false);
    if let Some(first) = finished.first() {
        return calm(Note::new(format!("finished:{}", finished.join("|")), Section::Activity, Mark::Done, said(&finished, "Finished"), "Done").detail(one_line(first)));
    }
    let waiting = |input: &Input| input.steering.iter().chain(&input.follow_up).cloned().collect::<Vec<_>>();
    let (was, is) = (waiting(before), waiting(now));
    if is.len() > was.len() {
        let added = is.iter().find(|text| !was.contains(text)).or(is.last())?;
        let label = if now.steering.contains(added) { "Steering" } else { "Queued" };
        return calm(Note::new(format!("queued:{}:{}", is.len(), added.chars().take(40).collect::<String>()), Section::Queue, Mark::Queue, label, "Queued").detail(one_line(added)));
    }
    // The same plan with one more step done. A plan replaced by another says nothing about a step.
    if now.todos.len() == before.todos.len() {
        let step = now.todos.iter().zip(&before.todos).rev().find(|(now, was)| is_done(&now.status) && now.text == was.text && !is_done(&was.status));
        if let Some((step, _)) = step {
            let share = format!("{}/{}", now.todos.iter().filter(|todo| is_done(&todo.status)).count(), now.todos.len());
            return calm(Note::new(format!("step:{share}:{}", step.text), Section::Plan, Mark::Done, one_line(&step.text), share.clone()).detail(share));
        }
    }
    let share = now.context_share().filter(|share| *share >= CONTEXT_FULL)?;
    if before.context_share()? >= CONTEXT_FULL { return None; }
    let mut note = Note::new("context-full", Section::Context, Mark::Full, "Context is filling up", format!("{share}%")).detail(format!("{share}% used"));
    note.progress = Some((share, 100));
    calm(note)
}

/// How long one peek stays; changes this close together are one; a run of peeks ends here, and then it is quiet (ms).
pub const PEEK_MS: f64 = 2800.0;
pub const COALESCE_MS: f64 = 180.0;
pub const PEEK_RUN_MS: f64 = 5000.0;
pub const PEEK_QUIET_MS: f64 = 3000.0;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PeekClock {
    /// When the run of peeks now showing began, or `None` when none is.
    pub since: Option<f64>,
    pub until: f64,
    pub quiet_until: f64,
}

/// The clock after an event asks to show at `now`, or `None` when it has to be let go: a busy run must not turn the island into a ticker.
pub fn peek_at(clock: PeekClock, now: f64, urgent: bool) -> Option<PeekClock> {
    if urgent {
        return Some(PeekClock { since: Some(now), until: now + PEEK_MS, quiet_until: now + PEEK_MS });
    }
    if now < clock.quiet_until {
        return None;
    }
    let since = clock.since.filter(|_| now < clock.until).unwrap_or(now);
    let until = (now + PEEK_MS).min(since + PEEK_RUN_MS);
    (until > now).then(|| PeekClock { since: Some(since), until, quiet_until: if until >= since + PEEK_RUN_MS { until + PEEK_QUIET_MS } else { 0.0 } })
}

#[cfg(test)]
mod tests {
    //! The same cases as `tests/unit/island.test.ts`: the two clients say the same thing.
    use super::*;

    fn idle() -> Input { Input { git: Some(Git { branch: Some("main".into()), ..Default::default() }), ..Default::default() } }
    fn todo(text: &str, status: &str) -> TodoItem { TodoItem { phase: None, text: text.into(), status: status.into() } }
    fn task(id: &str) -> Task { Task { id: id.into(), title: format!("Task {id}"), live: true, ..Default::default() } }
    fn plan() -> Vec<TodoItem> { vec![todo("Read it", "completed"), todo("Fix it", "in_progress"), todo("Test it", "pending")] }
    fn ids(input: &Input) -> Vec<String> { notes(input).into_iter().map(|note| note.id).collect() }

    #[test]
    fn it_is_the_branch_alone_when_nothing_is_going_on_and_nothing_without_one() {
        assert_eq!(ids(&idle()), ["git"]);
        assert_eq!(bubble(&notes(&idle())), None);
        assert!(notes(&Input::default()).is_empty());
    }

    #[test]
    fn direnv_is_left_to_the_branchs_own_pill_and_named_only_where_there_is_no_branch() {
        assert_eq!(ids(&Input { env: true, ..idle() }), ["git"]);
        assert_eq!(bubble(&notes(&Input { env: true, ..idle() })), None);
        assert_eq!(ids(&Input { env: true, ..Default::default() }), ["env"]);
    }

    #[test]
    fn a_question_comes_before_everything_and_still_leads_to_what_runs_beside_it() {
        let all = notes(&Input { asking: true, working: true, todos: plan(), tasks: vec![task("a")], ..idle() });
        assert_eq!((all[0].id.as_str(), bubble(&all).unwrap().id.as_str()), ("ask", "plan"));
        let all = notes(&Input { asking: true, tasks: vec![task("a")], ..idle() });
        assert_eq!(bubble(&all).unwrap().id, "workers");
    }

    #[test]
    fn it_names_the_step_under_way_with_its_share_and_leaves_its_helpers_to_the_bubble() {
        let all = notes(&Input { working: true, todos: plan(), tasks: vec![task("a"), task("b")], ..idle() });
        assert_eq!((all[0].label.as_str(), all[0].detail.as_deref(), all[0].progress), ("Fix it", Some("1/3"), Some((1, 3))));
        assert_eq!(bubble(&all).unwrap().short, "2 agents");
    }

    #[test]
    fn work_that_is_over_is_still_reached_from_it() {
        let done = Task { live: false, done: true, ..task("a") };
        let all = notes(&Input { tasks: vec![done.clone()], ..idle() });
        assert_eq!((all[0].id.as_str(), all[0].label.as_str(), all[0].detail.as_deref(), all[0].mark), ("ended", "Task a", Some("Agent finished"), Mark::Done));
        // Looked at once, it is not named again; one that ended since is, alone.
        let job = Job { id: "b1".into(), label: "nix build".into(), status: "done".into() };
        let over = Input { tasks: vec![done.clone()], background: vec![job], seen: HashSet::from(["a".to_string()]), ..idle() };
        assert_eq!(ended_ids(&over).collect::<Vec<_>>(), ["a", "b1"]);
        assert_eq!((notes(&over)[0].label.as_str(), notes(&over)[0].detail.as_deref()), ("nix build", Some("Job finished")));
        let over = Input { seen: HashSet::from(["a".to_string(), "b1".to_string()]), ..over };
        assert_eq!(ids(&over), ["git"]);
        assert!(sections(&over).contains(&Section::Activity));
        let job = Job { id: "j".into(), label: "Tests".into(), status: "failed".into() };
        let all = notes(&Input { tasks: vec![done.clone()], background: vec![job], ..idle() });
        assert_eq!((all[0].label.as_str(), all[0].detail.as_deref(), all[0].mark), ("1 agent, 1 job finished", Some("1 failed"), Mark::Failed));
        // Stopped is not success: no green tick.
        let cut = Job { id: "c".into(), label: "TickShot".into(), status: "stopped".into() };
        let all = notes(&Input { background: vec![cut.clone()], ..idle() });
        assert_eq!((all[0].label.as_str(), all[0].detail.as_deref(), all[0].mark), ("TickShot", Some("Job stopped"), Mark::Warn));
        let all = notes(&Input { tasks: vec![done.clone()], background: vec![cut], ..idle() });
        assert_eq!((all[0].detail.as_deref(), all[0].mark), (Some("1 stopped"), Mark::Warn));
        assert_eq!(ids(&Input { tasks: vec![done, task("b")], ..idle() }), ["workers", "git"]);
    }

    #[test]
    fn what_is_stuck_comes_before_what_is_running() {
        let stuck = Input { chain: vec!["then this".into()], chain_paused: Some("The run failed".into()), todos: plan(), working: true, ..idle() };
        assert_eq!(ids(&stuck)[0], "paused");
        let asks = Task { asking: Some("Which one?".into()), ..task("a") };
        assert_eq!(ids(&Input { tasks: vec![asks], todos: plan(), working: true, ..idle() })[0], "task-ask:a");
    }

    #[test]
    fn a_lone_worker_is_named_and_a_crowd_is_counted() {
        let one = &notes(&Input { tasks: vec![task("a")], ..idle() })[0];
        assert_eq!((one.label.as_str(), one.detail.as_deref()), ("Task a", Some("Agent running")));
        let ended = Task { live: false, ..task("c") };
        assert_eq!(notes(&Input { tasks: vec![task("a"), task("b"), ended], ..idle() })[0].label, "2 agents running");
    }

    #[test]
    fn only_the_sections_that_hold_something_are_offered_in_one_order() {
        assert_eq!(sections(&idle()), [Section::Git]);
        assert_eq!(sections(&Input { todos: plan(), follow_up: vec!["next".into()], ..idle() }), [Section::Queue, Section::Plan, Section::Git]);
    }

    fn holding(panel: Panel) -> Input { Input { panel: Some(panel), ..idle() } }

    #[test]
    fn standing_in_for_the_panel_it_ends_on_the_context_and_offers_its_section() {
        let all = holding(Panel { percent: Some(41.6), ..Panel::default() });
        let said = notes(&all);
        let context = said.last().unwrap();
        assert_eq!((context.id.as_str(), context.mark, context.detail.as_deref(), context.short.as_str()), ("context", Mark::Context, Some("42% used"), "42%"));
        // The composer's ring says it already: no bubble for it until it is nearly full.
        assert_eq!(bubble(&said), None);
        assert_eq!(sections(&all), [Section::Git, Section::Context]);
        assert_eq!(bubble(&notes(&holding(Panel { percent: Some(85.0), ..Panel::default() }))).unwrap().mark, Mark::Full);
        assert_eq!(notes(&holding(Panel::default())).last().unwrap().detail.as_deref(), Some("Usage not reported"));
        assert_eq!(sections(&holding(Panel { more: 1, ..Panel::default() })), [Section::Activity, Section::Git, Section::Context]);
    }

    #[test]
    fn a_side_chat_counts_as_a_worker_and_one_that_waits_leads() {
        let side = |id: &str, status: &str| Side { id: id.into(), title: format!("Side {id}"), status: status.into(), interrupted: false };
        let one = &notes(&holding(Panel { sides: vec![side("a", "running")], ..Panel::default() }))[0];
        assert_eq!((one.label.as_str(), one.detail.as_deref()), ("Side a", Some("Agent running")));
        // One a restart stopped has nothing to answer: a real request comes first, wherever it is in the list.
        let cut = Side { interrupted: true, ..side("cut", "needs_attention") };
        let mixed = holding(Panel { sides: vec![cut, side("b", "needs_attention"), side("a", "running")], ..Panel::default() });
        assert_eq!(ids(&mixed)[..3], ["side-ask:b", "side-cut:cut", "workers"]);
        assert_eq!((notes(&mixed)[1].mark, notes(&mixed)[1].detail.as_deref()), (Mark::Warn, Some("Stopped when awui restarted")));
        let asks = &notes(&holding(Panel { sides: vec![side("a", "running"), side("b", "needs_attention")], ..Panel::default() }))[0];
        assert_eq!((asks.id.as_str(), asks.label.as_str(), asks.mark), ("side-ask:b", "Side b needs you", Mark::Ask));
    }

    #[test]
    fn a_context_that_fills_up_is_news_once() {
        let at = |percent| holding(Panel { percent, ..Panel::default() });
        let said = event(&at(Some(74.0)), &at(Some(81.0))).unwrap().note;
        assert_eq!((said.id.as_str(), said.detail.as_deref(), said.section), ("context-full", Some("81% used"), Section::Context));
        assert_eq!(event(&at(Some(81.0)), &at(Some(90.0))), None);
        assert_eq!(event(&at(None), &at(Some(90.0))), None);
    }

    #[test]
    fn a_chat_merely_read_is_quiet() {
        assert_eq!(event(&idle(), &idle()), None);
        assert_eq!(event(&idle(), &Input { working: true, ..idle() }), None);
    }

    #[test]
    fn a_step_done_is_news_and_a_plan_replaced_is_not() {
        let next = vec![todo("Read it", "completed"), todo("Fix it", "completed"), todo("Test it", "in_progress")];
        let before = Input { todos: plan(), ..idle() };
        let said = event(&before, &Input { todos: next.clone(), ..idle() }).unwrap().note;
        assert_eq!((said.label.as_str(), said.detail.as_deref(), said.mark), ("Fix it", Some("2/3"), Mark::Done));
        let other = next.iter().map(|one| todo(&format!("Other {}", one.text), &one.status)).collect();
        assert_eq!(event(&before, &Input { todos: other, ..idle() }), None);
        assert_eq!(event(&idle(), &Input { todos: next, ..idle() }), None);
    }

    #[test]
    fn a_worker_that_ended_is_news_only_when_it_was_seen_running_and_a_failure_comes_first() {
        let ended = Task { live: false, done: true, ..task("a") };
        let said = event(&Input { tasks: vec![task("a")], ..idle() }, &Input { tasks: vec![ended.clone()], ..idle() }).unwrap();
        assert_eq!((said.note.label.as_str(), said.note.detail.as_deref(), said.urgent), ("Finished", Some("Task a"), false));
        assert_eq!(event(&idle(), &Input { tasks: vec![ended.clone()], ..idle() }), None);
        let failed = Task { live: false, failed: true, ..task("b") };
        let said = event(&Input { tasks: vec![task("a"), task("b")], ..idle() }, &Input { tasks: vec![ended, failed], ..idle() }).unwrap();
        assert_eq!((said.note.label.as_str(), said.note.detail.as_deref(), said.urgent), ("Failed", Some("Task b"), true));
    }

    #[test]
    fn it_says_what_was_queued() {
        let queued = |text: &str| Input { follow_up: vec![text.into()], ..idle() };
        let said = event(&idle(), &queued("and then\nthat")).unwrap().note;
        assert_eq!((said.label.as_str(), said.detail.as_deref()), ("Queued", Some("and then")));
        assert_eq!(event(&queued("gone"), &idle()), None);
    }

    #[test]
    fn a_run_of_peeks_ends_stays_quiet_a_while_and_lets_an_urgent_one_through() {
        let mut clock = peek_at(PeekClock::default(), 1000.0, false).unwrap();
        assert_eq!(clock.until, 1000.0 + PEEK_MS);
        clock = peek_at(clock, 3000.0, false).unwrap();
        clock = peek_at(clock, 5000.0, false).unwrap();
        assert_eq!(clock.until, 1000.0 + PEEK_RUN_MS);
        assert_eq!(peek_at(clock, 6500.0, false), None);
        assert_eq!(peek_at(clock, 6500.0, true).unwrap().until, 6500.0 + PEEK_MS);
        assert!(peek_at(clock, 6000.0 + PEEK_QUIET_MS, false).is_some());
    }
}
