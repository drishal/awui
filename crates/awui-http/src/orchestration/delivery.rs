//! What leaves the engine by itself: a finished task's report to the chat that asked for it, and a confirmed plan's
//! next workers.
//!
//! Reports are sent a moment after they are ready, so several tasks that finish together make one prompt, and a caller
//! that is waiting for one reads it there instead. A parent that cannot take a prompt now is asked again later; only a
//! refusal counts against the report.

use super::*;
use super::children::{locked, supports};
use awui_orchestrate::{plans::{self, PlanStep, PlanTask, WorkerState}, wake::{WAKE_COALESCE_MS, WAKE_RETRY_MS}};

impl OrchestrationService {
    /// Send the reports that are owed, once the ones about to join them have had time to.
    pub(super) fn flush_soon(&self) { self.flush_in(WAKE_COALESCE_MS); }
    fn flush_in(&self, ms: i64) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
        if self.inner.flushing.swap(true, Ordering::SeqCst) { return; }
        let inner = Arc::downgrade(&self.inner);
        runtime.spawn(async move {
            tokio::time::sleep(Duration::from_millis(ms.max(0) as u64)).await;
            let Some(inner) = inner.upgrade() else { return };
            // Cleared first: a report that turns ready from here on starts the next round.
            inner.flushing.store(false, Ordering::SeqCst);
            OrchestrationService { inner }.flush().await;
        });
    }
    async fn flush(&self) {
        let effects = {
            let mut engine = self.inner.engine.lock().await;
            engine.limits = self.settings().0;
            if let Err(error) = engine.flush_wakes() { (self.inner.log)(&format!("orchestration wakes: {error}")); }
            if let Err(error) = engine.save().await { (self.inner.log)(&format!("orchestration wakes: {error}")); }
            engine.take_effects()
        };
        self.dispatch_effects(effects).await;
        // A report that is not sent after all (wakes turned off, the hour's budget spent) leaves its reader nothing to wait for.
        self.settle_waiting().await;
        self.announce().await;
    }

    pub(super) async fn dispatch_effects(&self, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::Wake { parent, text, task_ids } => self.wake_parent(parent, text, task_ids).await,
                Effect::Interrupt(child) => { let _ = self.inner.host.interrupt(&child).await; },
            }
        }
    }
    fn parent_chat(&self, parent: &CallContext) -> Option<Arc<Chat>> {
        let chats = &self.inner.host.chats;
        chats.get(parent.chat_id.as_str()).or_else(|| {
            let session = parent.session_id.as_ref()?.as_str();
            chats.live_for(parent.harness_id.as_str(), session.strip_prefix(&format!("{}:", parent.harness_id)).unwrap_or(session))
        }).filter(|chat| chat.status() != Status::Disposed)
    }
    async fn wake_parent(&self, parent: CallContext, text: String, ids: Vec<TaskId>) {
        let Some(chat) = self.parent_chat(&parent) else {
            // Its reports wait for it to be opened again (`attach_chat`).
            self.inner.engine.lock().await.hold_wakes(&ids);
            return;
        };
        let _delivery = chat.reserve_work();
        let steer = supports(&chat, "supportsSteer").then_some("steer");
        let follow_up = supports(&chat, "supportsFollowUp").then_some("followUp");
        let mode = match chat.status() {
            // A run that stopped to ask is left alone where the harness can queue: a steer could answer for the person.
            Status::Running if !chat.pending_requests().is_empty() => follow_up.or(steer),
            Status::Running => steer.or(follow_up),
            status if status.is_busy() => None,
            _ => Some("normal"),
        };
        let sent = match mode { Some(mode) => chat.send_mode(&text, mode).await.map_err(|(_, code)| code), None => Err("busy") };
        let mut engine = self.inner.engine.lock().await;
        let again = match sent {
            Ok(()) => {
                if let Err(error) = engine.mark_wake_delivered(&ids, now_ms()).await { (self.inner.log)(&format!("orchestration wakes: {error}")); }
                // What did not fit in this prompt goes in the next.
                engine.ledger.runtime.groups.iter().any(|group| !group.dispatched && group.parent.chat_id == parent.chat_id).then_some(WAKE_COALESCE_MS)
            }
            // Not a refusal: the run is being stopped or compacted, or changed as this was sent.
            Err("busy" | "not_running") => { engine.hold_wakes(&ids); Some(WAKE_RETRY_MS) }
            Err(code) => {
                (self.inner.log)(&format!("orchestration: could not wake parent {}: {code}", parent.chat_id));
                engine.wake_refused(&ids, code).await.unwrap_or(false).then_some(WAKE_RETRY_MS)
            }
        };
        drop(engine);
        if let Some(ms) = again { self.flush_in(ms); }
    }

    /// Refuse a plan that names a harness this server does not run, before its first worker starts.
    pub(super) async fn check_plan(&self, caller: &CallContext, plan_id: &str) -> Result<(), OrchestrationError> {
        let plans = self.inner.plans.lock().await;
        let Ok(plan) = plans.own(caller, plan_id) else { return Ok(()) };
        let known = self.local_adapters().iter().map(|adapter| adapter.id()).collect::<Vec<_>>();
        match plan.tasks.iter().find_map(|task| Some((task, task.harness.as_deref().filter(|id| !known.contains(id))?))) {
            Some((task, harness)) => Err(OrchestrationError::new("invalid_plan", format!("Worker {} names the harness {harness}, which is not available. Available: {}", task.title.as_deref().unwrap_or(&task.id), known.join(", ")))),
            None => Ok(()),
        }
    }
    /// Start a confirmed plan's workers as the ones they depend on finish. The call that confirmed it is answered at once.
    pub(super) fn run_plan(&self, caller: CallContext, plan_id: String) {
        let service = self.clone();
        tokio::spawn(async move {
            let (status, note) = match service.plan_workers(caller.clone(), &plan_id).await {
                Ok(true) => ("review", "Every worker settled; review is still required before integration.".to_string()),
                Ok(false) => return,
                Err(error) => ("failed", format!("{}. Later workers did not start; inspect the completed workers and retry with a new proposal.", error.message.trim_end_matches('.'))),
            };
            service.edit_plan(&caller, &plan_id, |plan| { plan.status = status.into(); plan.note = Some(note); }).await;
            service.announce().await;
        });
    }
    /// True once every worker is done; false when the plan was cancelled meanwhile.
    async fn plan_workers(&self, mut caller: CallContext, plan_id: &str) -> Result<bool, OrchestrationError> {
        let changed = self.inner.engine.lock().await.changed.clone();
        loop {
            let notified = changed.notified();
            tokio::pin!(notified);
            // Listening before looking: a worker that finishes in between is not missed.
            notified.as_mut().enable();
            let Some(plan) = self.inner.plans.lock().await.own(&caller, plan_id).ok().filter(|plan| plan.status == "running").cloned() else { return Ok(false) };
            let workers = {
                let engine = self.inner.engine.lock().await;
                plan.task_ids.iter().map(|(draft, id)| {
                    let state = match TaskId::parse(id).ok().and_then(|id| engine.ledger.task(&id)) {
                        Some(task) if task.state.is_live() => WorkerState::Live,
                        Some(task) if task.outcome == Some(TaskOutcome::Done) => WorkerState::Done,
                        _ => WorkerState::Failed,
                    };
                    (draft.clone(), state)
                }).collect()
            };
            let ready = match plans::next_step(&plan.tasks, plan.max_parallel, &workers) {
                PlanStep::Settled => return Ok(true),
                PlanStep::Failed(reason) => return Err(OrchestrationError::new("plan_failed", reason)),
                PlanStep::Wait => Vec::new(),
                PlanStep::Start(ready) => ready,
            };
            let mut room = !ready.is_empty();
            // The chat may have named its session since the plan was confirmed; its reports are found by it later.
            if let Some(session) = self.inner.host.chats.get(caller.chat_id.as_str()).and_then(|chat| chat.session_id()).and_then(|id| SessionId::parse(id).ok()) { caller.session_id = Some(session); }
            for draft in ready {
                let Some(id) = self.start_planned(&caller, plan_id, draft).await? else { room = false; break };
                self.edit_plan(&caller, plan_id, |plan| { plan.task_ids.insert(draft.id.clone(), id.to_string()); }).await;
            }
            if !room { notified.await; }
        }
    }
    /// Start one worker; nothing when the limit on tasks at work leaves no room for it yet.
    async fn start_planned(&self, caller: &CallContext, plan_id: &str, draft: &PlanTask) -> Result<Option<TaskId>, OrchestrationError> {
        let request = tools::plan_request(plan_id, draft, now_ms())?;
        // Serialize admission with cancellation, in the same lock order as dispatch_tool.
        let plans = self.inner.plans.lock().await;
        if plans.own(caller, plan_id)?.status != "running" {
            return Err(OrchestrationError::new("plan_cancelled", "Plan cancelled"));
        }
        let mut engine = self.inner.engine.lock().await;
        drop(plans);
        engine.limits = self.settings().0;
        if let Err(refusal) = engine.admit(caller, None, request.client_request_id.as_ref()) {
            let room_later = refusal.code == "too_many_tasks" && engine.ledger.tasks.iter().any(|task| task.state.is_live());
            return if room_later { Ok(None) } else { Err(refusal) };
        }
        let started = engine.spawn(caller.clone(), &request).await;
        self.release(engine).await;
        Ok(Some(started?.task.id))
    }
    async fn edit_plan(&self, caller: &CallContext, plan_id: &str, edit: impl FnOnce(&mut awui_orchestrate::plan_store::StoredPlan)) {
        let mut plans = self.inner.plans.lock().await;
        let Ok(plan) = plans.own_mut(caller, plan_id) else { return };
        if plan.status != "running" { return; }
        edit(plan);
        plan.updated_at = now_ms();
        if let Err(error) = plans.persist(caller).await { (self.inner.log)(&format!("orchestration plan: {error}")); }
    }

    /// One tool call by this chat, against its minute's allowance: a loop that spins is told to wait, not obeyed.
    pub fn count_call(&self, chat: &Chat) -> Result<(), OrchestrationError> {
        let limit = self.settings().0.calls_per_minute as usize;
        let now = now_ms();
        let mut calls = locked(&self.inner.calls);
        calls.retain(|_, times| { times.retain(|at| now - at < 60_000); !times.is_empty() });
        let times = calls.entry(chat.chat_id.clone()).or_default();
        if times.len() >= limit {
            let wait = times.first().map_or(1, |first| (first + 60_000 - now + 999) / 1_000).max(1);
            return Err(OrchestrationError::new("too_many_calls", format!("This chat has made {limit} tool calls in the last minute; try again in {wait}s")));
        }
        times.push(now);
        Ok(())
    }
}
