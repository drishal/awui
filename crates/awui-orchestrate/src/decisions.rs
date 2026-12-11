//! The request_decision gate's durable record. A caller-stable decision id makes retries
//! idempotent, a denial carries its corrective reason, and pending questions survive restarts
//! without an automatic answer. Chat adapters own the visible request and answer ownership;
//! this module owns the ledger, bounded persistence, and request projection.

use std::{fs, io::Write, path::{Path, PathBuf}};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;

use crate::{ChatId, SessionId, TaskId};

pub const MAX_DECISIONS: usize = 200;
pub const MAX_DECISION_AGE_MS: i64 = 7 * 24 * 60 * 60_000;
pub const DECISION_SCHEMA_VERSION: u32 = 1;
pub const MAX_DECISION_ID_CHARS: usize = 128;
pub const MAX_DECISION_QUESTION_CHARS: usize = 200;
pub const MAX_DECISION_MESSAGE_CHARS: usize = 2_000;
pub const MAX_DECISION_OPTION_CHARS: usize = 200;
pub const MAX_DECISION_OPTIONS: usize = 6;
pub const MAX_DECISION_OUTCOME_CHARS: usize = 200;
pub const MAX_DENIAL_REASON_CHARS: usize = 4_000;
pub const GATE_REQUEST_PREFIX: &str = "dc-";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DecisionState { Pending, Answered }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DecisionKind { Confirm, Select }

/// Interaction answers retain the existing wire shape, including form data that the gate never
/// invents or interprets. Serde's external tagging is the TypeScript discriminated union's JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum InteractionAnswer {
    Select { value: String },
    Confirm { confirmed: bool },
    Input { value: String },
    Editor { value: String },
    Form { data: std::collections::BTreeMap<String, Value> },
    Cancel,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GateRequestKind { Select, Confirm, Input, Editor, Form }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GateRequest {
    pub id: String,
    pub kind: GateRequestKind,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StoredDecision {
    pub id: String,
    pub decision_id: String,
    pub task_id: TaskId,
    pub parent_chat_id: ChatId,
    pub child_chat_id: Option<ChatId>,
    pub child_session_id: Option<SessionId>,
    pub question: String,
    pub message: Option<String>,
    pub kind: DecisionKind,
    pub options: Vec<String>,
    pub state: DecisionState,
    pub answer: Option<InteractionAnswer>,
    pub outcome: Option<String>,
    pub denial_reason: Option<String>,
    pub created_at: i64,
    pub answered_at: Option<i64>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionView {
    pub id: String,
    pub decision_id: String,
    pub question: String,
    pub message: Option<String>,
    pub kind: DecisionKind,
    pub options: Vec<String>,
    pub state: DecisionState,
    pub answer: Option<InteractionAnswer>,
    pub outcome: Option<String>,
    pub denial_reason: Option<String>,
    pub created_at: i64,
    pub answered_at: Option<i64>,
}
pub fn decision_view_of(decision: &StoredDecision) -> DecisionView {
    DecisionView {
        id: decision.id.clone(), decision_id: decision.decision_id.clone(), question: decision.question.clone(), message: decision.message.clone(), kind: decision.kind,
        options: decision.options.clone(), state: decision.state, answer: decision.answer.clone(), outcome: decision.outcome.clone(), denial_reason: decision.denial_reason.clone(), created_at: decision.created_at, answered_at: decision.answered_at,
    }
}
pub fn gate_request_of(decision: &StoredDecision) -> GateRequest {
    GateRequest {
        id: format!("{GATE_REQUEST_PREFIX}{}", decision.id),
        kind: if decision.kind == DecisionKind::Select { GateRequestKind::Select } else { GateRequestKind::Confirm },
        title: decision.question.clone(),
        message: decision.message.clone(),
        options: if decision.kind == DecisionKind::Select { decision.options.clone() } else { Vec::new() },
        created_at: decision.created_at,
    }
}
pub fn decision_output(decision: &StoredDecision) -> (String, Value) {
    let said = match &decision.answer {
        None => "no answer recorded".into(),
        Some(InteractionAnswer::Confirm { confirmed: true }) => "approved".into(),
        Some(InteractionAnswer::Confirm { confirmed: false }) => "denied".into(),
        Some(InteractionAnswer::Cancel) => "dismissed".into(),
        Some(InteractionAnswer::Form { .. }) => "submitted a form".into(),
        Some(InteractionAnswer::Select { value } | InteractionAnswer::Input { value } | InteractionAnswer::Editor { value }) => format!("answered \"{value}\""),
    };
    let mut text = format!("The person {said} decision \"{}\" (decisionId \"{}\").", decision.question, decision.decision_id);
    if let Some(reason) = &decision.denial_reason { text.push_str(&format!("\nTheir correction: {reason}")); }
    text.push_str(&format!("\nRecorded outcome: {}.", decision.outcome.as_deref().unwrap_or(&said)));
    (text, serde_json::json!({ "decision": decision_view_of(decision), "state": decision.state }))
}

/// Strict field bounds match the TypeScript store, including rejecting an unknown record rather
/// than letting an arbitrary value become a real question or verdict.
pub fn parse_stored_decision(value: &Value) -> Option<StoredDecision> {
    let decision: StoredDecision = serde_json::from_value(value.clone()).ok()?;
    valid_decision(&decision).then_some(decision)
}
pub fn prune_decisions(mut decisions: Vec<StoredDecision>, now: i64) -> Vec<StoredDecision> {
    decisions.retain(|decision| decision.state == DecisionState::Pending || decision.answered_at.unwrap_or(decision.created_at) >= now - MAX_DECISION_AGE_MS);
    decisions.sort_by_key(|decision| std::cmp::Reverse(decision.created_at));
    while decisions.len() > MAX_DECISIONS {
        let Some(victim) = decisions.iter().rposition(|decision| decision.state == DecisionState::Answered) else { break };
        decisions.remove(victim);
    }
    decisions
}

#[derive(Debug, thiserror::Error)]
pub enum DecisionError {
    #[error("invalid_request: {0}")] Invalid(String),
    #[error("decision_answered: this decision already has its recorded answer")] Answered,
    #[error("not_your_decision: only the worker's own chat may answer this decision")] WrongChild,
    #[error("unknown_decision: no pending decision matches this request")] Unknown,
    #[error("store_failed: {0}")] Store(String),
}

#[derive(Debug)]
pub struct DecisionStore {
    file: Option<PathBuf>,
    decisions: Vec<StoredDecision>,
    dropped: usize,
}
impl DecisionStore {
    pub fn memory() -> Self { Self { file: None, decisions: Vec::new(), dropped: 0 } }
    pub fn new(file: Option<PathBuf>) -> Self { Self { file, decisions: Vec::new(), dropped: 0 } }
    pub fn ready(mut self, now: i64) -> Self {
        let raw: Option<SavedDecisionFile> = self.file.as_deref().and_then(read_json);
        let mut dropped = 0;
        for value in raw.map(|file| file.decisions).unwrap_or_default() {
            if let Some(decision) = parse_stored_decision(&value) { self.decisions.push(decision); } else { dropped += 1; }
        }
        self.decisions = prune_decisions(std::mem::take(&mut self.decisions), now);
        self.dropped = dropped;
        self
    }
    pub fn dropped(&self) -> usize { self.dropped }
    pub fn decisions(&self) -> &[StoredDecision] { &self.decisions }
    pub fn pending_for_task(&self, task_id: &TaskId) -> Vec<&StoredDecision> {
        self.decisions.iter().filter(|decision| &decision.task_id == task_id && decision.state == DecisionState::Pending).collect()
    }
    pub fn find(&self, task_id: &TaskId, decision_id: &str) -> Option<&StoredDecision> {
        self.decisions.iter().find(|decision| &decision.task_id == task_id && decision.decision_id == decision_id)
    }

    /// Persist before raising the request: a crash after this call can only leave a pending
    /// question, never fabricate a verdict. A failed save rolls the new row back.
    pub fn ask(&mut self, mut decision: StoredDecision, now: i64) -> Result<&StoredDecision, DecisionError> {
        validate_new_decision(&decision)?;
        if self.find(&decision.task_id, &decision.decision_id).is_some() { return Err(DecisionError::Invalid("decisionId is already registered for this task".into())); }
        decision.state = DecisionState::Pending;
        decision.answer = None;
        decision.outcome = None;
        decision.denial_reason = None;
        decision.answered_at = None;
        self.decisions.insert(0, decision);
        if let Err(error) = self.save(now) { self.decisions.remove(0); return Err(error); }
        Ok(&self.decisions[0])
    }
    /// Only a native-session match can give a reopened chat the unanswered card.
    pub fn rebind_child(&mut self,id:&str,child:&ChatId,session:Option<&str>)->bool{
        let Some(index)=self.decisions.iter().position(|decision|decision.id==id)else{return false};
        if !session.is_some_and(|session|self.decisions[index].child_session_id.as_ref().is_some_and(|owned|owned.as_str()==session)){return false}
        if self.decisions[index].child_chat_id.as_ref()==Some(child){return true}
        if self.decisions[index].state==DecisionState::Answered{return false}
        self.decisions[index].child_chat_id=Some(child.clone());true
    }
    /// Only the first answer through the worker's own chat wins. A denial is not completed
    /// without the person's corrective reason; it cannot be replaced by an inferred approval.
    pub fn answer(&mut self, request_id: &str, child: &ChatId, answer: InteractionAnswer, outcome: String, denial_reason: Option<String>, now: i64) -> Result<DecisionView, DecisionError> {
        if outcome.len() > MAX_DECISION_OUTCOME_CHARS || denial_reason.as_ref().is_some_and(|reason| reason.trim().is_empty() || reason.chars().count() > MAX_DENIAL_REASON_CHARS) {
            return Err(DecisionError::Invalid("the decision outcome or denial reason is out of bounds".into()));
        }
        if let Some(InteractionAnswer::Confirm { confirmed: false }) = Some(&answer) && denial_reason.as_deref().is_none_or(|reason| reason.trim().is_empty()) {
            return Err(DecisionError::Invalid("a denied decision needs the person's corrective reason".into()));
        }
        let index = self.decisions.iter().position(|decision| request_id == format!("{GATE_REQUEST_PREFIX}{}", decision.id)).ok_or(DecisionError::Unknown)?;
        let existing = &self.decisions[index];
        if existing.state == DecisionState::Answered { return Err(DecisionError::Answered); }
        if existing.child_chat_id.as_ref() != Some(child) { return Err(DecisionError::WrongChild); }
        let before = self.decisions[index].clone();
        {
            let decision = &mut self.decisions[index];
            decision.state = DecisionState::Answered;
            decision.answer = Some(answer);
            decision.outcome = Some(outcome);
            decision.denial_reason = denial_reason;
            decision.answered_at = Some(now);
        }
        if let Err(error) = self.save(now) { self.decisions[index] = before; return Err(error); }
        Ok(decision_view_of(&self.decisions[index]))
    }
    fn save(&mut self, now: i64) -> Result<(), DecisionError> {
        let decisions = prune_decisions(self.decisions.clone(), now);
        write_json_checked(self.file.as_deref(), &DecisionFile { schema_version: DECISION_SCHEMA_VERSION, decisions: &decisions })?;
        Ok(())
    }
}
#[derive(Serialize)]
struct DecisionFile<'a> {
    schema_version: u32,
    decisions: &'a [StoredDecision],
}
#[derive(Deserialize)]
struct SavedDecisionFile {
    #[serde(default)] decisions: Vec<Value>,
}
fn valid_decision(decision: &StoredDecision) -> bool {
    (1..=64).contains(&decision.id.len())
        && (1..=MAX_DECISION_ID_CHARS).contains(&decision.decision_id.len())
        && decision.question.chars().count() <= MAX_DECISION_QUESTION_CHARS
        && !decision.question.is_empty()
        && decision.message.as_ref().is_none_or(|message| message.chars().count() <= MAX_DECISION_MESSAGE_CHARS)
        && decision.options.len() <= MAX_DECISION_OPTIONS
        && decision.options.iter().all(|option| (1..=MAX_DECISION_OPTION_CHARS).contains(&option.chars().count()))
        && decision.outcome.as_ref().is_none_or(|outcome| outcome.chars().count() <= MAX_DECISION_OUTCOME_CHARS)
        && decision.denial_reason.as_ref().is_none_or(|reason| reason.chars().count() <= MAX_DENIAL_REASON_CHARS)
        && valid_answer(decision.answer.as_ref())
}
fn valid_answer(answer: Option<&InteractionAnswer>) -> bool {
    answer.is_none_or(|answer| match answer {
        InteractionAnswer::Select { value } => value.chars().count() <= 10_000,
        InteractionAnswer::Input { value } => value.chars().count() <= 100_000,
        InteractionAnswer::Editor { value } => value.chars().count() <= 1_000_000,
        InteractionAnswer::Form { data } => data.len() <= 500 && data.iter().all(|(key, value)| key.chars().count() <= 200 && match value {
            Value::String(value) => value.chars().count() <= 100_000,
            Value::Number(_) => true,
            Value::Array(values) => values.len() <= 1_000 && values.iter().all(|value| value.as_str().is_some_and(|value| value.chars().count() <= 10_000)),
            _ => false,
        }),
        InteractionAnswer::Confirm { .. } | InteractionAnswer::Cancel => true,
    })
}
fn validate_new_decision(decision: &StoredDecision) -> Result<(), DecisionError> {
    if !valid_decision(decision) { return Err(DecisionError::Invalid("decision fields are out of bounds".into())); }
    if decision.decision_id.trim().is_empty() || decision.question.trim().is_empty() { return Err(DecisionError::Invalid("question and decisionId must not be blank".trim().into())); }
    if decision.kind == DecisionKind::Select && decision.options.len() < 2 { return Err(DecisionError::Invalid("A select decision needs at least two options".into())); }
    Ok(())
}
fn read_json<T: DeserializeOwned>(file: &Path) -> Option<T> { serde_json::from_str(&fs::read_to_string(file).ok()?).ok() }
fn write_json_checked<T: Serialize>(file: Option<&Path>, value: &T) -> Result<(), DecisionError> {
    let Some(file) = file else { return Ok(()); };
    let parent = file.parent().ok_or_else(|| DecisionError::Store("the decisions file has no parent directory".into()))?;
    fs::create_dir_all(parent).map_err(|error| DecisionError::Store(error.to_string()))?;
    let temporary = file.with_extension(format!("{}.tmp", std::process::id()));
    #[cfg(unix)] {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(parent, fs::Permissions::from_mode(0o700)).map_err(|error| DecisionError::Store(error.to_string()))?;
    }
    let write = (|| {
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)] {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut writer = options.open(&temporary)?;
        writer.write_all(&serde_json::to_vec(value).map_err(std::io::Error::other)?)?;
        writer.flush()?;
        fs::rename(&temporary, file)
    })();
    write.map_err(|error: std::io::Error| DecisionError::Store(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn decision(id: &str, created: i64, state: DecisionState) -> StoredDecision {
        StoredDecision { id: format!("record{id}"), decision_id: id.into(), task_id: TaskId::parse("task2345").unwrap(), parent_chat_id: ChatId::parse("parent").unwrap(), child_chat_id: Some(ChatId::parse("child").unwrap()), child_session_id: Some(SessionId::parse("fake:child").unwrap()), question: "Which migration approach?".into(), message: Some("Expand is safer.".into()), kind: DecisionKind::Select, options: vec!["Expand and contract".into(), "Big bang".into()], state, answer: None, outcome: None, denial_reason: None, created_at: created, answered_at: None }
    }
    #[test]
    fn stable_id_projection_and_pending_request_keep_the_wire_shape() {
        let row = decision("approach", 10, DecisionState::Pending);
        let view = decision_view_of(&row);
        assert_eq!(view.decision_id, "approach");
        assert_eq!(view.answered_at, None);
        let request = gate_request_of(&row);
        assert_eq!(request.id, "dc-recordapproach");
        assert_eq!(request.kind, GateRequestKind::Select);
        assert_eq!(request.options, row.options);
        assert_eq!(request.created_at, 10);
        let json = serde_json::to_value(request).unwrap();
        assert_eq!(json["kind"], "select");
        assert_eq!(json["title"], "Which migration approach?");
        assert_eq!(json["createdAt"], 10);
    }
    #[test]
    fn pruning_never_drops_pending_and_bounds_only_old_resolved_records() {
        let now = 8 * 24 * 60 * 60_000;
        let mut records = vec![decision("old", 0, DecisionState::Answered), decision("pending", 0, DecisionState::Pending), decision("new", now, DecisionState::Answered)];
        records[0].answered_at = Some(0);
        records = prune_decisions(records, now);
        assert_eq!(records.iter().map(|row| row.decision_id.as_str()).collect::<Vec<_>>(), ["new", "pending"]);
        let many = (0..205).map(|index| decision(&index.to_string(), index, if index < 30 { DecisionState::Pending } else { DecisionState::Answered })).collect();
        let pruned = prune_decisions(many, 1_000);
        assert_eq!(pruned.len(), 200);
        assert_eq!(pruned.iter().filter(|row| row.state == DecisionState::Pending).count(), 30);
    }
    #[test]
    fn malformed_rows_drop_without_creating_answers() {
        let mut value = serde_json::to_value(decision("x", 10, DecisionState::Pending)).unwrap();
        assert!(parse_stored_decision(&value).is_some());
        value["question"] = Value::String(String::new());
        assert!(parse_stored_decision(&value).is_none());
        let unknown = serde_json::to_value(decision("x", 10, DecisionState::Pending)).unwrap();
        let mut unknown = unknown.as_object().unwrap().clone(); unknown.insert("unexpected".into(), Value::Bool(true));
        assert!(parse_stored_decision(&Value::Object(unknown)).is_none());
        let mut invalid = serde_json::to_value(decision("x", 10, DecisionState::Pending)).unwrap();
        invalid["answer"] = serde_json::json!({"kind": "confirm", "confirmed": "yes"});
        assert!(parse_stored_decision(&invalid).is_none());
    }
    #[test]
    fn persistence_keeps_a_pending_decision_pending_across_restart() {
        let dir = std::env::temp_dir().join(format!("awui-decisions-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let file = dir.join("decisions.json");
        let mut store = DecisionStore::new(Some(file.clone()));
        store.ask(decision("approach", 10, DecisionState::Pending), 10).unwrap();
        let reopened = DecisionStore::new(Some(file.clone())).ready(20);
        let pending = reopened.find(&TaskId::parse("task2345").unwrap(), "approach").unwrap();
        assert_eq!(pending.state, DecisionState::Pending);
        assert_eq!(pending.answer, None);
        let gate = pending_for_task_helper(&reopened);
        assert_eq!(gate.len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }
    fn pending_for_task_helper(store: &DecisionStore) -> Vec<&StoredDecision> { store.pending_for_task(&TaskId::parse("task2345").unwrap()) }
    #[test]
    fn only_first_answer_from_the_owning_child_records_with_its_denial_reason() {
        let mut store = DecisionStore::memory();
        let row = store.ask(decision("approach", 10, DecisionState::Pending), 10).unwrap().clone();
        assert_eq!(store.find(&row.task_id, "approach").unwrap().decision_id, "approach");
        assert!(store.answer(&format!("dc-{}", row.id), &ChatId::parse("other").unwrap(), InteractionAnswer::Select { value: "Big bang".into() }, "Chose “Big bang”".into(), None, 20).is_err());
        let answer = store.answer(&format!("dc-{}", row.id), &ChatId::parse("child").unwrap(), InteractionAnswer::Select { value: "Expand and contract".into() }, "Chose “Expand and contract”".into(), None, 20).unwrap();
        assert_eq!(answer.state, DecisionState::Answered);
        assert_eq!(answer.outcome.as_deref(), Some("Chose “Expand and contract”"));
        assert_eq!(answer.answered_at, Some(20));
        assert!(store.answer(&format!("dc-{}", row.id), &ChatId::parse("child").unwrap(), InteractionAnswer::Cancel, "Dismissed".into(), None, 30).is_err());
        let mut denied = DecisionStore::memory();
        let next = denied.ask(decision("different", 30, DecisionState::Pending), 30).unwrap().clone();
        assert!(denied.answer(&format!("dc-{}", next.id), &ChatId::parse("child").unwrap(), InteractionAnswer::Confirm { confirmed: false }, "Denied".into(), None, 40).is_err());
        let answer = denied.answer(&format!("dc-{}", next.id), &ChatId::parse("child").unwrap(), InteractionAnswer::Confirm { confirmed: false }, "Denied".into(), Some("Keep the existing format.".into()), 40).unwrap();
        assert_eq!(answer.denial_reason.as_deref(), Some("Keep the existing format."));
        let (text, _) = decision_output(&denied.decisions()[0]);
        assert!(text.contains("Their correction: Keep the existing format."));
    }
    #[test]
    fn failed_write_cannot_report_an_answer_or_create_a_permanent_pending_row() {
        let file = PathBuf::from("/dev/null/not-a-directory/decisions.json");
        let mut store = DecisionStore::new(Some(file.clone()));
        assert!(store.ask(decision("approach", 10, DecisionState::Pending), 10).is_err());
        assert!(store.find(&TaskId::parse("task2345").unwrap(), "approach").is_none());
        let mut store = DecisionStore::memory();
        store.ask(decision("approach", 10, DecisionState::Pending), 10).unwrap();
        store.file = Some(file);
        let result = store.answer("dc-recordapproach", &ChatId::parse("child").unwrap(), InteractionAnswer::Confirm { confirmed: true }, "Approved".into(), None, 20);
        assert!(result.is_err());
        assert_eq!(store.decisions()[0].state, DecisionState::Pending);
    }
}
