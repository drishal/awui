//! Read-only work records for a chat's Active work panel.
//!
//! Shapes follow `DelegatedTaskView`, `SideChatSummary`, `RaceSummary`, `SecondOpinion` and
//! `ReviewThread` in `src/shared/protocol.ts`. Every open scalar retains newer protocol words.
//! Every record, including response envelopes, keeps unknown fields in `extra`. No detail or
//! transcript lives here: the UI requests those separately, and only reads are required here.

use crate::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// A string-valued protocol scalar whose future values remain losslessly decodable.
/// Each variant carries its exact wire word; unknown strings use `Other` instead of failing.
macro_rules! open_string_enum {
    ($name:ident, { $($variant:ident => $word:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
        pub enum $name {
            $(
                #[serde(rename = $word)]
                $variant,
            )+
            #[serde(untagged)]
            Other(String),
        }

        impl $name {
            /// The exact protocol word, including a value this client does not know yet.
            pub fn as_str(&self) -> &str {
                match self {
                    $(Self::$variant => $word,)+
                    Self::Other(value) => value,
                }
            }
        }
    };
}

open_string_enum!(DelegatedState, {
    Working => "working",
    WaitingForUser => "waiting_for_user",
    WaitingForChildren => "waiting_for_children",
    ResultAvailable => "result_available",
});

open_string_enum!(DelegatedOutcome, {
    Done => "done",
    Failed => "failed",
    Cancelled => "cancelled",
    Interrupted => "interrupted",
});

open_string_enum!(SideChatStatus, {
    Running => "running",
    Done => "done",
    Error => "error",
    NeedsAttention => "needs_attention",
});

open_string_enum!(SideChatContextMode, {
    Fork => "fork",
    Seed => "seed",
    Brief => "brief",
});

open_string_enum!(RaceMemberStatus, {
    Running => "running",
    Settled => "settled",
    Failed => "failed",
    Closed => "closed",
});

open_string_enum!(ReviewSide, {
    Add => "add",
    Del => "del",
    Ctx => "ctx",
});

open_string_enum!(ReviewThreadStatus, {
    Open => "open",
    Resolved => "resolved",
});

/// A bounded result on a delegated task. Its usage and any later result fields stay as data.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DelegatedResult {
    pub final_text: String,
    pub error: Option<String>,
    pub usage: Option<crate::SessionUsage>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// A task's write-scope report. This is evidence for another surface; it grants no capability.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TaskScope {
    pub globs: Vec<String>,
    pub scratch_dir: Option<String>,
    pub attempted: u64,
    pub blocked: u64,
    pub landed: u64,
    pub recent: Vec<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// `GET /api/chats/:id/tasks`: one child task, not its transcript.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DelegatedTask {
    pub id: String,
    pub parent_chat_id: String,
    pub child_chat_id: Option<String>,
    pub title: String,
    pub harness_id: String,
    pub model: Option<String>,
    pub role: String,
    pub profile: Option<String>,
    pub depth: u64,
    pub state: Option<DelegatedState>,
    pub outcome: Option<DelegatedOutcome>,
    pub created_at: Option<Timestamp>,
    pub ended_at: Option<Timestamp>,
    pub activity: Option<String>,
    pub result: Option<DelegatedResult>,
    pub asking: Option<String>,
    pub scope: Option<TaskScope>,
    pub reviewable: bool,
    pub host: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DelegatedTasks {
    pub tasks: Vec<DelegatedTask>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// Metadata of one side chat. `id` is durable; `chat_id` exists only while it is open.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SideChat {
    pub id: String,
    pub chat_id: Option<String>,
    pub session_id: Option<String>,
    pub title: String,
    pub status: Option<SideChatStatus>,
    pub anchor_turn: Option<u64>,
    pub through_turn: u64,
    pub context_mode: Option<SideChatContextMode>,
    pub read_only: bool,
    pub tool_activity: bool,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
    pub interrupted: bool,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// `SideChatList`: the parent's rows, newest use first, without opening a child.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SideChats {
    pub side_chats: Vec<SideChat>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// A changed file in a race member's detailed view (not required by the cheap list).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RaceFile {
    pub path: String,
    pub added: u64,
    pub removed: u64,
    pub binary: bool,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// One member's worktree metadata and live status. The list omits expensive git facts.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RaceMember {
    pub chat_id: String,
    pub harness_id: String,
    pub model: Option<String>,
    pub branch: String,
    pub worktree: String,
    pub started_at: Option<Timestamp>,
    pub status: Option<RaceMemberStatus>,
    pub winner: bool,
    pub added: Option<u64>,
    pub removed: Option<u64>,
    pub files: Option<Vec<RaceFile>>,
    pub answer: Option<String>,
    pub dirty: Option<bool>,
    pub unmerged: Option<u64>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// One prompt sent to several isolated worktree chats.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Race {
    pub id: String,
    pub workspace_id: String,
    pub workspace_name: String,
    pub prompt: String,
    pub base: String,
    pub created_at: Option<Timestamp>,
    pub winner_chat_id: Option<String>,
    pub cleaned_at: Option<Timestamp>,
    pub members: Vec<RaceMember>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Races {
    pub races: Vec<Race>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// One turn sent to another harness. The full answer is in `chat_id`, never copied here.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SecondOpinion {
    pub id: String,
    pub turn: u64,
    pub from: String,
    pub to: String,
    pub chat_id: String,
    pub ask: String,
    pub asked_at: Option<Timestamp>,
    /// The server trims its reply. An empty value stays `Working`, matching the web's truthiness check.
    pub report: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SecondOpinions {
    pub opinions: Vec<SecondOpinion>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// The diff-line pin. Its text and hash belong to the line as it was when commented.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ReviewAnchor {
    pub path: String,
    pub side: Option<ReviewSide>,
    pub line: Option<u64>,
    pub hash: String,
    pub text: String,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ReviewNote {
    pub id: String,
    pub text: String,
    pub at: Option<Timestamp>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ReviewThread {
    pub id: String,
    pub chat_id: String,
    pub anchor: ReviewAnchor,
    pub notes: Vec<ReviewNote>,
    pub status: Option<ReviewThreadStatus>,
    pub resolved_at: Option<Timestamp>,
    pub last_sent_at: Option<Timestamp>,
    pub created_at: Option<Timestamp>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ReviewThreads {
    pub threads: Vec<ReviewThread>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    // Recorded shapes, with dynamic UUIDs and timestamps fixed for deterministic expectations:
    // tasks: orchestration.test.ts's panel and lineage cases; sides: side-thread.test.ts's list case;
    // races: races.test.ts's cheap two-member list before detail adds git facts; opinions:
    // second-opinion.test.ts's asked record with report filled by the list; review: its resolved row.
    fn fixture(name: &str) -> Value {
        let text = match name {
            "work-tasks.json" => include_str!("../tests/fixtures/work-tasks.json"),
            "work-side-chats.json" => include_str!("../tests/fixtures/work-side-chats.json"),
            "work-races.json" => include_str!("../tests/fixtures/work-races.json"),
            "work-opinions.json" => include_str!("../tests/fixtures/work-opinions.json"),
            "work-review-threads.json" => include_str!("../tests/fixtures/work-review-threads.json"),
            _ => panic!("unknown fixture {name}"),
        };
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn recorded_shapes_and_future_fields_decode_without_losing_their_open_scalars() {
        let tasks: DelegatedTasks = serde_json::from_value(fixture("work-tasks.json")).unwrap();
        assert_eq!(tasks.tasks[0].id, "a1b2");
        assert_eq!(tasks.tasks[0].state, Some(DelegatedState::Working));
        assert_eq!(tasks.tasks[0].extra["futureTaskField"], json!({"kept":true}));
        assert_eq!(tasks.extra["futureEnvelopeField"], "kept");

        let sides: SideChats = serde_json::from_value(fixture("work-side-chats.json")).unwrap();
        assert_eq!(sides.side_chats[0].status, Some(SideChatStatus::Done));
        assert_eq!(sides.side_chats[0].context_mode, Some(SideChatContextMode::Fork));
        assert_eq!(sides.side_chats[0].extra["futureSideField"], json!(["kept"]));
        assert_eq!(sides.extra["futureEnvelopeField"], true);

        let races: Races = serde_json::from_value(fixture("work-races.json")).unwrap();
        assert_eq!(races.races[0].members[0].status, Some(RaceMemberStatus::Running));
        assert_eq!(races.races[0].members[1].status, Some(RaceMemberStatus::Failed));
        assert_eq!(races.races[0].members[0].files, None);
        assert_eq!(races.races[0].members[0].extra["futureMemberField"], 1);
        assert_eq!(races.races[0].extra["futureRaceField"], json!({"kept":true}));

        let opinions: SecondOpinions = serde_json::from_value(fixture("work-opinions.json")).unwrap();
        assert_eq!(opinions.opinions[0].ask, "Was that right?");
        assert_eq!(opinions.opinions[0].extra["futureOpinionField"], json!({"kept":true}));
        assert_eq!(opinions.extra["futureEnvelopeField"], 42);

        let review: ReviewThreads = serde_json::from_value(fixture("work-review-threads.json")).unwrap();
        assert_eq!(review.threads[0].anchor.side, Some(ReviewSide::Add));
        assert_eq!(review.threads[0].status, Some(ReviewThreadStatus::Resolved));
        assert_eq!(review.threads[0].notes[1].extra["futureNoteField"], true);
        assert_eq!(review.threads[0].anchor.extra["futureAnchorField"], "kept");
        assert_eq!(review.extra["futureEnvelopeField"], Value::Null);
    }

    #[test]
    fn every_known_and_unknown_open_word_survives_in_both_directions() {
        let variants: [(Value, Value); 17] = [
            (serde_json::to_value(DelegatedState::WaitingForChildren).unwrap(), json!("waiting_for_children")),
            (serde_json::to_value(DelegatedOutcome::Interrupted).unwrap(), json!("interrupted")),
            (serde_json::to_value(SideChatStatus::NeedsAttention).unwrap(), json!("needs_attention")),
            (serde_json::to_value(SideChatContextMode::Seed).unwrap(), json!("seed")),
            (serde_json::to_value(RaceMemberStatus::Closed).unwrap(), json!("closed")),
            (serde_json::to_value(ReviewSide::Del).unwrap(), json!("del")),
            (serde_json::to_value(ReviewThreadStatus::Open).unwrap(), json!("open")),
            (serde_json::to_value(DelegatedState::Other("awaiting_review".into())).unwrap(), json!("awaiting_review")),
            (serde_json::to_value(DelegatedOutcome::Other("superseded".into())).unwrap(), json!("superseded")),
            (serde_json::to_value(SideChatStatus::Other("paused".into())).unwrap(), json!("paused")),
            (serde_json::to_value(SideChatContextMode::Other("attached".into())).unwrap(), json!("attached")),
            (serde_json::to_value(RaceMemberStatus::Other("paused".into())).unwrap(), json!("paused")),
            (serde_json::to_value(ReviewSide::Other("new".into())).unwrap(), json!("new")),
            (serde_json::to_value(ReviewThreadStatus::Other("archived".into())).unwrap(), json!("archived")),
            (serde_json::to_value(DelegatedState::ResultAvailable).unwrap(), json!("result_available")),
            (serde_json::to_value(SideChatStatus::Error).unwrap(), json!("error")),
            (serde_json::to_value(RaceMemberStatus::Settled).unwrap(), json!("settled")),
        ];
        for (encoded, expected) in variants {
            assert_eq!(encoded, expected);
            match encoded.as_str().unwrap() {
                "waiting_for_children" => assert_eq!(serde_json::from_value::<DelegatedState>(encoded).unwrap().as_str(), expected.as_str().unwrap()),
                "interrupted" => assert_eq!(serde_json::from_value::<DelegatedOutcome>(encoded).unwrap().as_str(), expected.as_str().unwrap()),
                "needs_attention" => assert_eq!(serde_json::from_value::<SideChatStatus>(encoded).unwrap().as_str(), expected.as_str().unwrap()),
                "seed" => assert_eq!(serde_json::from_value::<SideChatContextMode>(encoded).unwrap().as_str(), expected.as_str().unwrap()),
                "closed" => assert_eq!(serde_json::from_value::<RaceMemberStatus>(encoded).unwrap().as_str(), expected.as_str().unwrap()),
                "del" => assert_eq!(serde_json::from_value::<ReviewSide>(encoded).unwrap().as_str(), expected.as_str().unwrap()),
                "open" => assert_eq!(serde_json::from_value::<ReviewThreadStatus>(encoded).unwrap().as_str(), expected.as_str().unwrap()),
                "awaiting_review" => assert_eq!(serde_json::from_value::<DelegatedState>(encoded).unwrap().as_str(), expected.as_str().unwrap()),
                "superseded" => assert_eq!(serde_json::from_value::<DelegatedOutcome>(encoded).unwrap().as_str(), expected.as_str().unwrap()),
                "paused" => {
                    assert_eq!(serde_json::from_value::<SideChatStatus>(encoded.clone()).unwrap().as_str(), expected.as_str().unwrap());
                    assert_eq!(serde_json::from_value::<RaceMemberStatus>(encoded).unwrap().as_str(), expected.as_str().unwrap());
                }
                "attached" => assert_eq!(serde_json::from_value::<SideChatContextMode>(encoded).unwrap().as_str(), expected.as_str().unwrap()),
                "new" => assert_eq!(serde_json::from_value::<ReviewSide>(encoded).unwrap().as_str(), expected.as_str().unwrap()),
                "archived" => assert_eq!(serde_json::from_value::<ReviewThreadStatus>(encoded).unwrap().as_str(), expected.as_str().unwrap()),
                "result_available" => assert_eq!(serde_json::from_value::<DelegatedState>(encoded).unwrap().as_str(), expected.as_str().unwrap()),
                "error" => assert_eq!(serde_json::from_value::<SideChatStatus>(encoded).unwrap().as_str(), expected.as_str().unwrap()),
                "settled" => assert_eq!(serde_json::from_value::<RaceMemberStatus>(encoded).unwrap().as_str(), expected.as_str().unwrap()),
                word => panic!("missing round-trip case for {word}"),
            }
        }
    }
}
