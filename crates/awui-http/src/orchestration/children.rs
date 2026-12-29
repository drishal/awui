//! What a delegated worker's chat tells its task: that it finished, asks, writes outside its scope, or closed.
//!
//! Every live task whose chat runs in this process has one watcher, started and ended by `sync_watches` whenever the
//! engine is let go. A watcher reads the chat's events, but decides from the chat as it is *now*: events queue up
//! while an earlier one is handled, so "idle" may be about a run that a later prompt has already replaced. Each
//! decision is taken again under the engine's lock and only for the generation the watcher was started for, so a
//! revived task never settles on its previous run.

use super::*;

/// How many characters of a question or a correction's title are kept.
const TITLE_CHARS: usize = 200;
/// How long a run may take to stop before a person's correction is given up on.
const STOP_WAIT: Duration = Duration::from_secs(3);

/// The hold on one watched run. Dropping it ends the watcher and gives the chat back to the idle cleanup.
pub(super) struct Watch { generation: u32, chat_id: String, _work: WorkClaim, _stop: oneshot::Sender<()> }

/// One run of a worker, as its watcher follows it.
struct Worker {
    service: Weak<Inner>,
    chat: Arc<Chat>,
    id: TaskId,
    generation: u32,
    guard: Option<ScopeGuard>,
    /// The prompt this run answers: tool calls before it belong to an earlier one.
    since: Option<String>,
    /// Tool calls already looked at, and paths already reported: a path counts once in a run.
    seen: HashSet<String>,
}

pub(super) fn locked<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> { value.lock().unwrap_or_else(|error| error.into_inner()) }
pub(super) fn supports(chat: &Chat, capability: &str) -> bool { chat.snapshot()["capabilities"][capability] == true }
/// A worker whose chat runs here: this computer's own, or one it took in for a linked computer.
fn runs_here(task: &StoredTask) -> bool { task.computer.as_ref().is_none_or(|computer| computer.link_origin.is_some()) }
fn is_current(engine: &Engine, id: &TaskId, generation: u32) -> bool { engine.ledger.task(id).is_some_and(|task| task.state.is_live() && task.generation == generation) }
fn at_rest(chat: &Chat) -> bool { matches!(chat.status(), Status::Idle | Status::Error) }
/// Whether the chat still has something to come: a delegate at work, or a report it will run again to read.
fn expects_more(engine: &Engine, task: &StoredTask) -> bool {
    !engine.live_under(task).is_empty() || task.child_chat_id.as_ref().is_some_and(|child| engine.owes_wake(child, task.child_session_id.as_ref()))
}
/// A worker that waited for its delegates and has nothing left to wait for.
fn may_settle(engine: &Engine, task: &StoredTask) -> bool { task.state == TaskState::WaitingForChildren && runs_here(task) && !expects_more(engine, task) }
fn request_id(request: &Value) -> &str { request["id"].as_str().unwrap_or("") }
fn clipped(text: &str, limit: usize) -> String { text.trim().chars().take(limit).collect() }

fn interaction(request: &Value) -> ScopeRequest {
    ScopeRequest {
        kind: match request["kind"].as_str() { Some("select") => InteractionKind::Select, Some("input") => InteractionKind::Input, Some("editor") => InteractionKind::Editor, Some("form") => InteractionKind::Form, _ => InteractionKind::Confirm },
        title: request["title"].as_str().unwrap_or("").into(),
        message: request["message"].as_str().map(str::to_string),
        options: request["options"].as_array().map(|options| options.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default(),
    }
}
/// Both approvals and questions can stop a worker.
pub(super) fn question_of(chat: &Chat) -> Option<Value> {
    chat.pending_requests().into_iter().next()
}
/// How the run ended badly, in the harness's words where it gave any. Only this run's: a revived task is not failed by
/// the error it was revived from.
fn run_error(chat: &Chat) -> Option<String> {
    let failed = chat.status() == Status::Error;
    chat.with_items(|items| {
        let run = &items[items.iter().rposition(|item| item["kind"] == "user").map_or(0, |at| at + 1)..];
        let last = |found: &dyn Fn(&Value) -> Option<&str>| run.iter().rev().find_map(|item| found(item).filter(|text| !text.is_empty()).map(str::to_string));
        let said = last(&|item| (item["kind"] == "assistant").then(|| item["error"].as_str()).flatten());
        // Claude can settle idle after a rejected turn, with only a quota notice.
        if said.is_none() && !failed {
            return last(&|item| (item["kind"]=="notice" && item["level"]=="error")
                .then(||item["text"].as_str()).flatten().filter(|text|text.starts_with("Claude usage limit reached")));
        }
        said.or_else(|| last(&|item| (item["kind"] == "notice" && item["level"] == "error").then(|| item["text"].as_str()).flatten())).or_else(|| Some("The harness reported an error".into()))
    })
}

impl OrchestrationService {
    /// One watcher for each live worker whose chat runs here, and none for the rest. Called while the engine is held,
    /// so no run starts or ends unseen. It is not async on purpose: it starts the tasks that end up calling it.
    pub(super) fn sync_watches(&self, engine: &Engine) {
        let mut watched = locked(&self.inner.watched);
        watched.retain(|id, watch| engine.ledger.task(id).is_some_and(|task| task.state.is_live() && task.generation == watch.generation && task.child_chat_id.as_ref().is_some_and(|child| child.as_str() == watch.chat_id)));
        locked(&self.inner.unread).retain(|id, _| engine.ledger.task(id).is_some_and(|task| task.state.is_live()));
        for task in engine.ledger.tasks.iter().filter(|task| task.state.is_live() && runs_here(task)) {
            let Some(child) = task.child_chat_id.as_ref().filter(|_| !watched.contains_key(&task.id)) else { continue };
            let Some(chat) = self.inner.host.chats.get(child.as_str()) else {
                // Closed before anyone could watch it. One taken in for another computer waits for that computer to attach again.
                if task.computer.is_none() { self.settle_gone(task.id.clone(), task.generation); }
                continue;
            };
            let (stop, stopped) = oneshot::channel();
            let worker = Worker {
                service: Arc::downgrade(&self.inner), id: task.id.clone(), generation: task.generation,
                guard: scope::make_guard(task.scope.clone(), &chat.workspace.path, supports(&chat, "supportsInteractiveRequests"), true),
                since: chat.with_items(|items| items.iter().rfind(|item| item["kind"] == "user").and_then(|item| item["id"].as_str()).map(str::to_string)),
                seen: HashSet::new(), chat: chat.clone(),
            };
            watched.insert(task.id.clone(), Watch { generation: task.generation, chat_id: chat.chat_id.clone(), _work: chat.reserve_work(), _stop: stop });
            // Subscribed here, not in the task: what happens before it first runs is waiting for it.
            tokio::spawn(worker.watch(chat.subscribe(None).1, stopped, Duration::from_millis(engine.limits.task_wall_clock_ms)));
        }
    }
    fn settle_gone(&self, id: TaskId, generation: u32) {
        let service = self.clone();
        tokio::spawn(async move { service.settle_worker(&id, generation, TaskOutcome::Cancelled, Some("The chat was closed".into())).await; });
    }

    /// The end of every change to the engine: let go of it, follow the workers it leaves live, tell the clients, and
    /// see to the reports and the waiting workers it left behind.
    pub(super) async fn release(&self, mut engine: MutexGuard<'_, Engine>) {
        let effects = engine.take_effects();
        self.sync_watches(&engine);
        let owed = engine.ledger.runtime.groups.iter().any(|group| !group.dispatched);
        let rested = engine.ledger.tasks.iter().any(|task| may_settle(&engine, task));
        drop(engine);
        self.announce().await;
        self.dispatch_effects(effects).await;
        if owed { self.flush_soon(); }
        if rested { let service = self.clone(); tokio::spawn(async move { service.settle_waiting().await; }); }
    }

    /// Give a task its one result, unless it has moved on.
    async fn settle_worker(&self, id: &TaskId, generation: u32, outcome: TaskOutcome, error: Option<String>) {
        let mut engine = self.inner.engine.lock().await;
        if !is_current(&engine, id, generation) { return; }
        if let Err(error) = engine.settle(id, outcome, error, None).await { (self.inner.log)(&format!("orchestration settle: {error}")); }
        self.release(engine).await;
    }

    /// The task says what its chat is waiting for: a person, its own delegates, or nothing.
    pub(super) async fn follow(&self, chat: &Chat) {
        let Ok(child) = ChatId::parse(&chat.chat_id) else { return };
        let mut engine = self.inner.engine.lock().await;
        let Some(id) = engine.task_by_child(&child).filter(|task| task.state.is_live()).map(|task| task.id.clone()) else { return };
        // Read under the lock, so a slower reader cannot write an older answer over a newer one.
        let request = question_of(chat);
        let asking = request.as_ref().map(|request| {
            if request["secret"] == true { return "Private input required".to_string(); }
            clipped(request["title"].as_str().unwrap_or("Input required"), TITLE_CHARS)
        });
        let resting = at_rest(chat);
        let Some(task) = engine.ledger.task_mut(&id) else { return };
        let state = if asking.is_some() { TaskState::WaitingForUser } else if resting && task.state == TaskState::WaitingForChildren { task.state } else { TaskState::Working };
        if let (Some(request), Some(title)) = (&request, &asking)
            && let Some(parent) = self.inner.host.chats.get(task.parent_chat_id.as_str()) {
            let notice = format!("blocked-{}-{}",id,request_id(request));
            if !parent.with_items(|items|items.iter().any(|item| item["id"] == notice)) {
                let what = if scope::is_approval(&interaction(request)) { "permission" } else { "an answer" };
                parent.fallback_notice(&notice, &format!("{} needs {what}: {title}",task.title),None,Some(&chat.chat_id));
            }
        }
        if task.state == state && task.asking == asking { return; }
        task.state = state;
        task.asking = asking;
        if let Err(error) = engine.save().await { (self.inner.log)(&format!("orchestration state: {error}")); }
        drop(engine);
        self.announce().await;
    }

    /// The worker's run is over and nothing is asked. Its task is finished, unless a person's answer it never read, a
    /// delegate still at work, or a report on its way will set it going again.
    async fn child_rested(&self, id: &TaskId, generation: u32, chat: &Arc<Chat>) {
        if !chat.pending_requests().is_empty() { return self.follow(chat).await; }
        if self.hand_over_answers(id, chat).await { return; }
        let error = run_error(chat);
        let outcome = if error.is_some() { TaskOutcome::Failed } else { TaskOutcome::Done };
        let mut tracked = false;
        loop {
            let mut engine = self.inner.engine.lock().await;
            if !is_current(&engine, id, generation) || !at_rest(chat) { return; }
            let Some(task) = engine.ledger.task(id).cloned() else { return };
            if expects_more(&engine, &task) {
                if task.state == TaskState::WaitingForChildren { return; }
                if let Some(task) = engine.ledger.task_mut(id) { task.state = TaskState::WaitingForChildren; task.asking = None; }
                if let Err(error) = engine.save().await { (self.inner.log)(&format!("orchestration state: {error}")); }
                return self.release(engine).await;
            }
            // Recorded before the task turns terminal: "done" then always means its review can be opened.
            if outcome == TaskOutcome::Done && task.isolation.is_some() && !tracked {
                drop(engine);
                if let Err(error) = self.track_review(&task).await { (self.inner.log)(&format!("orchestration review track: {error}")); }
                tracked = true;
                continue;
            }
            if let Err(error) = engine.settle(id, outcome, error, None).await { (self.inner.log)(&format!("orchestration settle: {error}")); }
            return self.release(engine).await;
        }
    }

    /// Finish the workers that only waited for delegates, once those are done and nothing more is owed to them.
    /// Boxed: ending one worker releases the engine, which may end the next.
    pub(super) fn settle_waiting(&self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(async move {
            let resting = {
                let engine = self.inner.engine.lock().await;
                engine.ledger.tasks.iter().filter(|task| may_settle(&engine, task)).filter_map(|task| Some((task.id.clone(), task.generation, task.child_chat_id.clone()?))).collect::<Vec<_>>()
            };
            for (id, generation, child) in resting {
                if let Some(chat) = self.inner.host.chats.get(child.as_str()).filter(|chat| at_rest(chat)) { self.child_rested(&id, generation, &chat).await; }
            }
        })
    }

    /// Prompt a worker with the answers to its decisions it did not wait for. True when its run goes on.
    async fn hand_over_answers(&self, id: &TaskId, chat: &Arc<Chat>) -> bool {
        let unread = locked(&self.inner.unread).remove(id).unwrap_or_default();
        if unread.is_empty() { return false; }
        let answers = {
            let decisions = self.inner.decisions.lock().await;
            unread.iter().filter_map(|decision| decisions.find(id, decision)).map(|decision| awui_orchestrate::decisions::decision_output(decision).0).collect::<Vec<_>>()
        };
        if answers.is_empty() { return false; }
        if let Err((_, code)) = chat.send_mode(&format!("{}\n\nCarry on with your task.", answers.join("\n\n")), "normal").await {
            // It runs again already; the answers keep until it next rests.
            (self.inner.log)(&format!("orchestration: an answer waits for task {id}: {code}"));
            locked(&self.inner.unread).entry(id.clone()).or_default().extend(unread);
        }
        true
    }

    /// An isolated worker's finished work becomes a review record: the person applies or discards it.
    async fn track_review(&self, task: &StoredTask) -> Result<(), OrchestrationError> {
        let (Some(isolation), Some(parent)) = (task.isolation.clone(), self.inner.host.chats.get(task.parent_chat_id.as_str())) else { return Ok(()) };
        let owner = self.reviews()?;
        let lead = owner.git_runner().git(Path::new(&parent.workspace.path), &["rev-parse", "HEAD"], Default::default()).await.map_err(|error| OrchestrationError::new("git_failed", error.message))?;
        owner.track(IntegrationRecord {
            task_id: task.id.to_string(), workspace_id: parent.workspace.id.clone(), workspace_path: parent.workspace.path.clone(),
            worktree_id: isolation.worktree_id, branch: isolation.branch, fork: isolation.fork, lead_head: lead.trim().to_string(),
            created_at: now_ms(), review: None, applied_at: None, discarded_at: None,
        }).await?;
        Ok(())
    }
}

impl Worker {
    fn service(&self) -> Option<OrchestrationService> { self.service.upgrade().map(|inner| OrchestrationService { inner }) }

    async fn watch(mut self, mut events: Subscription, mut stopped: oneshot::Receiver<()>, wall_clock: Duration) {
        let clock = tokio::time::sleep(wall_clock);
        tokio::pin!(clock);
        let mut ticking = true;
        self.catch_up().await;
        loop {
            tokio::select! {
                biased;
                _ = &mut stopped => return,
                () = &mut clock, if ticking => { ticking = false; self.out_of_time(wall_clock).await; }
                event = events.recv() => match event {
                    Ok(frame) => match frame.event()["type"].as_str() {
                        Some("disposed") => return self.closed().await,
                        Some("status") => self.moved().await,
                        Some("request") => if !self.refuse(&frame.event()["request"]).await { self.moved().await },
                        Some("request_resolved") => self.answered(frame.event()).await,
                        Some("item") => self.wrote(&frame.event()["item"]).await,
                        _ => {}
                    },
                    // Too many events at once: what they said is still in the chat.
                    Err(broadcast::error::RecvError::Lagged(_)) => self.catch_up().await,
                    Err(broadcast::error::RecvError::Closed) => return self.closed().await,
                },
            }
        }
    }

    async fn catch_up(&mut self) {
        for request in self.chat.pending_requests() { self.refuse(&request).await; }
        self.moved().await;
    }
    async fn moved(&mut self) {
        let Some(service) = self.service() else { return };
        match self.chat.status() {
            Status::Disposed => self.closed().await,
            Status::Idle | Status::Error if self.chat.pending_requests().is_empty() => {
                // The run may have ended while its last calls were still on their way here.
                self.scan().await;
                service.child_rested(&self.id, self.generation, &self.chat).await;
            }
            _ => service.follow(&self.chat).await,
        }
    }
    async fn closed(&self) {
        if let Some(service) = self.service() { service.settle_worker(&self.id, self.generation, TaskOutcome::Cancelled, Some("The chat was closed".into())).await; }
    }
    /// The task's time is up. A worker waiting for a person or for its own delegates is not the one taking long.
    async fn out_of_time(&self, wall_clock: Duration) {
        let Some(service) = self.service() else { return };
        let mut engine = service.inner.engine.lock().await;
        if !is_current(&engine, &self.id, self.generation) || engine.ledger.task(&self.id).is_none_or(|task| task.state != TaskState::Working) { return; }
        let reason = format!("wall clock exceeded ({})", format_elapsed(wall_clock.as_millis() as i64));
        if let Err(error) = engine.stop(&self.id, TaskOutcome::Failed, &reason).await { (service.inner.log)(&format!("orchestration wall clock: {error}")); }
        service.release(engine).await;
    }

    /// A question was answered. A person who denied something and said why has asked for something else: the harness only
    /// hears "no", so the run is stopped and started again on their words.
    async fn answered(&mut self, event: &Value) {
        let id = event["requestId"].as_str().unwrap_or("");
        if let Some(reason) = event["denialReason"].as_str().map(str::trim).filter(|reason| !reason.is_empty() && !id.starts_with("dc-")) { self.correct(id, reason).await; }
        self.moved().await;
    }
    async fn correct(&self, request: &str, reason: &str) {
        let Some(service) = self.service() else { return };
        if !is_current(&*service.inner.engine.lock().await, &self.id, self.generation) { return; }
        let title = self.chat.with_items(|items| items.iter().rev().find(|item| item["kind"] == "request" && request_id(&item["request"]) == request).and_then(|item| item["request"]["title"].as_str()).and_then(|title| awui_orchestrate::first_line(title, TITLE_CHARS)));
        let text = format!("The person denied “{}” with this correction. Re-plan and retry only within the approved scope; otherwise explain what blocks you.\n\n{reason}", title.as_deref().unwrap_or("this request"));
        let _ = tokio::time::timeout(STOP_WAIT, self.chat.abort_and_wait()).await;
        if self.chat.send_mode(&text, "normal").await.is_err() {
            service.settle_worker(&self.id, self.generation, TaskOutcome::Failed, Some("The denial correction could not be delivered to the worker".into())).await;
        }
    }

    /// Say no to an approval that would write outside the task's scope. Anything else is for a person to answer.
    async fn refuse(&mut self, request: &Value) -> bool {
        let id = request_id(request);
        let asked = interaction(request);
        let Some(violation) = self.guard.as_ref().filter(|guard| !id.starts_with("dc-") && scope::would_refuse(&asked, Some(guard))).and_then(|guard| scope::judge_request(&asked, guard).err()) else { return false };
        let deny = asked.options.iter().find(|option| option.eq_ignore_ascii_case("deny"));
        let answer = match deny { Some(option) if asked.kind == InteractionKind::Select => json!({"kind":"select","value":option}), _ => json!({"kind":"confirm","confirmed":false}) };
        if let Err((_, _, message)) = self.chat.answer(id, answer, None) {
            if let Some(service) = self.service() { (service.inner.log)(&format!("orchestration: task {}'s write could not be refused: {message}", self.id)); }
            return false;
        }
        if self.seen.insert(format!("path:{}", violation.path)) { self.note(scope::blocked_notice(&violation.path, &violation.why), |scope| scope.blocked += 1).await; }
        true
    }
    async fn wrote(&mut self, item: &Value) {
        match item["kind"].as_str() {
            Some("assistant") => if let Some(line) = item["text"].as_str().and_then(|text| awui_orchestrate::first_line(text, TITLE_CHARS)) { self.say(line).await; },
            Some("tool") => self.inspect(item).await,
            _ => {}
        }
    }
    /// The worker's latest words on its row. Not saved: they are gone when the task is.
    async fn say(&self, line: String) {
        let Some(service) = self.service() else { return };
        {
            let mut engine = service.inner.engine.lock().await;
            if !is_current(&engine, &self.id, self.generation) { return; }
            let Some(task) = engine.ledger.task_mut(&self.id).filter(|task| task.activity.as_deref() != Some(line.as_str())) else { return };
            task.activity = Some(line);
        }
        service.announce().await;
    }
    /// Look at the calls of this run that no event has brought here.
    async fn scan(&mut self) {
        if self.guard.is_none() { return; }
        let calls = self.chat.with_items(|items| {
            let start = self.since.as_ref().and_then(|since| items.iter().position(|item| item["id"].as_str() == Some(since.as_str()))).unwrap_or(0);
            items[start..].iter().filter(|item| item["kind"] == "tool" && item["status"] != "running" && !item["id"].as_str().is_some_and(|id| self.seen.contains(&format!("call:{id}")))).cloned().collect::<Vec<_>>()
        });
        for call in &calls { self.inspect(call).await; }
    }
    /// A finished call that wrote outside the scope is reported as what it was, never as blocked.
    async fn inspect(&mut self, item: &Value) {
        let Some(guard) = self.guard.as_ref().filter(|guard| guard.detect && item["status"] != "running") else { return };
        if !self.seen.insert(format!("call:{}", item["id"].as_str().unwrap_or(""))) { return; }
        let Err(violation) = scope::judge_settled(item["name"].as_str().unwrap_or(""), item["args"].as_str().unwrap_or(""), guard) else { return };
        if !self.seen.insert(format!("path:{}", violation.path)) { return; }
        let failed = item["status"] == "error";
        let line = if failed { format!("Write tried outside this task's scope: {} — {}", violation.path, violation.why) } else { scope::landed_notice(&violation.path, &violation.why) };
        self.note(line, |scope| if !failed { scope.landed += 1; }).await;
    }
    /// Count one attempt to write outside the scope on the task's record.
    async fn note(&self, line: String, how: impl FnOnce(&mut awui_orchestrate::TaskScope)) {
        let Some(service) = self.service() else { return };
        {
            let mut engine = service.inner.engine.lock().await;
            if !is_current(&engine, &self.id, self.generation) { return; }
            let Some(scope) = engine.ledger.task_mut(&self.id).and_then(|task| task.scope.as_mut()) else { return };
            scope.attempted += 1;
            how(scope);
            scope.recent.push(clipped(&line, 400));
            while scope.recent.len() > scope::MAX_SCOPE_RECENT { scope.recent.remove(0); }
            if let Err(error) = engine.save().await { (service.inner.log)(&format!("orchestration scope: {error}")); }
        }
        (service.inner.log)(&format!("task {}: {line}", self.id));
        service.announce().await;
    }
}
