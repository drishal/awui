//! A delegation call's child session, followed while it runs. OpenCode's stream carries every session's events, so a
//! child's steps, tools and totals arrive beside its parent's; here they become the one run row the call's card shows.
use crate::opencode_messages::model_key;
use crate::types::HarnessEvent;
use serde_json::{Value, json};
use std::collections::HashMap;

/// The newest tools a running row names.
const ACTIVITY: usize = 4;

struct Call {
    id: String,
    agent: String,
    background: bool,
    child: Option<String>,
    returned: bool,
}

struct Child {
    call: String,
    agent: String,
    model: Option<String>,
    tools: HashMap<String, String>,
    tool_count: u64,
    activity: Vec<String>,
    tokens: u64,
    cost: f64,
    started: i64,
    ended: Option<i64>,
    answer: String,
    error: Option<String>,
    status: &'static str,
}

impl Child {
    /// The child as a progress row (subagents.rs reads these).
    fn row(&self, now: i64) -> Value {
        let running = self.status == "running";
        let mut row = json!({ "index": 0, "agent": self.agent, "status": self.status, "toolCount": self.tool_count, "durationMs": (self.ended.unwrap_or(now) - self.started).max(0) });
        if let Some(model) = &self.model { row["model"] = json!(model); }
        if self.tokens > 0 { row["tokens"] = json!(self.tokens); }
        if self.cost > 0.0 { row["cost"] = json!(self.cost); }
        if running && !self.activity.is_empty() { row["recentTools"] = json!(self.activity); }
        if !running && !self.answer.is_empty() { row["output"] = json!(self.answer); }
        if let Some(error) = &self.error { row["error"] = json!(error); }
        row
    }
}

#[derive(Default)]
pub struct Delegations {
    calls: Vec<Call>,
    children: HashMap<String, Child>,
}

impl Delegations {
    /// A delegation call began; its child names itself in the call's progress or by being created.
    pub fn started(&mut self, call: &str, input: &Value) {
        let agent = ["agent", "subagent_type"].iter().find_map(|key| input[*key].as_str().filter(|agent| !agent.is_empty())).unwrap_or("agent");
        self.calls.push(Call { id: call.to_string(), agent: agent.to_string(), background: input["background"] == true, child: None, returned: false });
    }

    /// Follow the child session a call runs.
    pub fn adopt(&mut self, call: &str, child: &str, now: i64) -> Option<HarnessEvent> {
        if self.children.contains_key(child) { return None }
        let found = self.calls.iter_mut().find(|known| known.id == call)?;
        found.child = Some(child.to_string());
        self.children.insert(child.to_string(), Child {
            call: call.to_string(), agent: found.agent.clone(), model: None, tools: HashMap::new(), tool_count: 0, activity: Vec::new(),
            tokens: 0, cost: 0.0, started: now, ended: None, answer: String::new(), error: None, status: "running",
        });
        self.report(child, now)
    }

    /// A child session was made. With one call waiting for its child, it is that call's.
    pub fn created(&mut self, child: &str, now: i64) -> Option<HarnessEvent> {
        let mut waiting = self.calls.iter().filter(|call| call.child.is_none());
        let only = waiting.next().filter(|_| waiting.next().is_none())?.id.clone();
        self.adopt(&only, child, now)
    }

    pub fn follows(&self, session: &str) -> bool { self.children.contains_key(session) }

    /// One event of a followed child.
    pub fn event(&mut self, session: &str, kind: &str, data: &Value, now: i64) -> Option<HarnessEvent> {
        let child = self.children.get_mut(session)?;
        let text = |key: &str| data[key].as_str().unwrap_or("");
        match kind {
            "session.step.started" => {
                child.model = model_key(&data["model"]).or(child.model.take());
                None
            }
            "session.tool.input.started" => {
                child.tools.insert(text("id").to_string(), text("name").to_string());
                None
            }
            "session.tool.called" => {
                let name = child.tools.get(text("id")).filter(|name| !name.is_empty()).cloned().unwrap_or_else(|| "tool".to_string());
                child.tool_count += 1;
                let summary = crate::history::tool_summary(&data["input"], &name);
                child.activity.push(if summary.is_empty() { name } else { format!("{name} {summary}") });
                if child.activity.len() > ACTIVITY { child.activity.remove(0); }
                self.report(session, now)
            }
            "session.text.ended" => {
                if !text("text").trim().is_empty() { child.answer = text("text").to_string(); }
                None
            }
            "session.usage.updated" => {
                child.tokens = spent(&data["tokens"]);
                child.cost = data["cost"].as_f64().unwrap_or(0.0);
                self.report(session, now)
            }
            "session.execution.succeeded" | "session.execution.failed" | "session.execution.interrupted" => {
                child.status = match kind { "session.execution.succeeded" => "done", "session.execution.failed" => "failed", _ => "stopped" };
                if child.status == "failed" {
                    child.error = Some(data["error"]["message"].as_str().or(data["error"].as_str()).filter(|said| !said.is_empty()).unwrap_or("The subagent failed").to_string());
                }
                child.ended = Some(now);
                let call = child.call.clone();
                let told = self.report(session, now);
                // Kept for its call's result (its totals), unless that call returned already (a background run).
                if self.calls.iter().any(|known| known.id == call && known.returned) { self.forget(&call); }
                told
            }
            _ => None,
        }
    }

    /// The call returned. Its result names the child when OpenCode's did not, and takes on what the child was seen to do.
    pub fn returning(&self, call: &str, data: &mut Value) {
        let Some(known) = self.calls.iter().find(|known| known.id == call) else { return };
        data["_openCodeAgent"] = json!(known.agent);
        if let Some(child) = &known.child && crate::opencode_updates::child(data.get("metadata")).is_none() {
            if !data["metadata"].is_object() { data["metadata"] = json!({}); }
            data["metadata"]["sessionID"] = json!(child);
        }
    }

    pub fn returned(&mut self, call: &str, details: Option<&mut Value>, now: i64) {
        let Some(known) = self.calls.iter_mut().find(|known| known.id == call) else { return };
        known.returned = true;
        let background = known.background;
        let child = known.child.as_ref().and_then(|child| self.children.get(child));
        // A background run goes on after its call returns: it is still running, and reports on. OpenCode 2.6 runs every
        // agent so unless told not to, and says it in the result's `status`.
        let status = details.as_deref().and_then(|details| details["results"][0]["status"].as_str());
        let running = (background || status == Some("running")) && status != Some("failed") && child.is_some_and(|child| child.status == "running");
        let mut details = details;
        if let Some(details) = details.as_deref_mut().filter(|details| running && details.is_object()) { details["background"] = json!(true); }
        if let (Some(child), Some(row)) = (child, details.and_then(|details| details["results"].get_mut(0)).and_then(Value::as_object_mut)) {
            for (key, value) in child.row(now).as_object().into_iter().flatten() {
                if row.get(key).is_none_or(|said| said.as_str().is_some_and(|said| said.trim().is_empty())) { row.insert(key.clone(), value.clone()); }
            }
            if running { row.insert("status".to_string(), json!("running")); }
        }
        if !running { self.forget(call); }
    }

    /// The child sessions still at work.
    pub fn working(&self) -> Vec<String> {
        self.children.iter().filter(|(_, child)| child.status == "running").map(|(id, _)| id.clone()).collect()
    }

    fn forget(&mut self, call: &str) {
        self.calls.retain(|known| known.id != call);
        self.children.retain(|_, child| child.call != call);
    }

    fn report(&self, session: &str, now: i64) -> Option<HarnessEvent> {
        let child = self.children.get(session)?;
        let mut row = child.row(now);
        row["id"] = json!(session);
        Some(HarnessEvent::ToolUpdate { tool_call_id: child.call.clone(), output: String::new(), details: Some(json!({ "progress": [row] })) })
    }
}

/// A child's tokens as its row counts them: what it read fresh and what it wrote.
pub fn spent(tokens: &Value) -> u64 {
    ["input", "output", "reasoning"].iter().map(|key| tokens[*key].as_f64().unwrap_or(0.0).max(0.0) as u64).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(event: Option<HarnessEvent>) -> Value {
        let Some(HarnessEvent::ToolUpdate { details: Some(details), .. }) = event else { panic!("a report") };
        details["progress"][0].clone()
    }

    #[test]
    fn a_background_run_reports_on_after_its_call_returned() {
        let mut all = Delegations::default();
        all.started("call", &json!({ "agent": "explorer", "background": true }));
        assert_eq!(row(all.created("ses_child", 10))["status"], "running");
        let mut details = json!({ "results": [{ "id": "ses_child", "agent": "explorer", "status": "done", "output": "started" }] });
        all.returned("call", Some(&mut details), 20);
        assert_eq!(details["results"][0]["status"], "running");
        assert!(all.event("ses_child", "session.text.ended", &json!({ "text": "Found it" }), 30).is_none());
        let done = row(all.event("ses_child", "session.execution.succeeded", &json!({}), 40));
        assert_eq!((&done["status"], &done["output"], &done["durationMs"]), (&json!("done"), &json!("Found it"), &json!(30)));
        assert!(!all.follows("ses_child"), "and then it is let go");
    }

    #[test]
    fn a_child_made_while_two_calls_wait_is_left_to_the_call_that_names_it() {
        let mut all = Delegations::default();
        all.started("one", &json!({}));
        all.started("two", &json!({}));
        assert!(all.created("ses_child", 0).is_none());
        assert!(all.adopt("two", "ses_child", 0).is_some());
        assert!(all.created("ses_other", 0).is_some(), "the one still waiting takes the next");
    }
}
