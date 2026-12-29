//! The web's `src/web/turns.ts`: a flat chat item list folded into prompts, process work, answers, and the work after them.
//! These types deliberately round-trip every recorded field, so a native client's item folds produce the same `Turn` JSON.
//! No model or drawing state lives here; this is the TS-shaped view model, separate from `fold.rs` and `model.rs`.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};

/// A prompt's image, held by the server rather than carried as bytes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageRef {
    pub id: String,
    pub mime_type: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// A user's prompt as the chat protocol records it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserItem {
    #[serde(skip)]
    pub kind: String,
    pub id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_count: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub images: Option<Vec<ImageRef>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interjected: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<f64>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// An assistant's text and thought, whether interim, streaming, or the final answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssistantItem {
    #[serde(skip)]
    pub kind: String,
    pub id: String,
    pub text: String,
    pub thinking: String,
    pub streaming: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<f64>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// The request behind an approval or question. Turn grouping needs its kind and preserves the rest verbatim.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InteractionRequest {
    pub id: String,
    pub kind: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<String>>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// An unanswered or answered interaction in the transcript.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestItem {
    #[serde(skip)]
    pub kind: String,
    pub id: String,
    pub request: InteractionRequest,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// A notice that belongs to the turn's process, its visible errors, or its afterword.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoticeItem {
    #[serde(skip)]
    pub kind: String,
    pub id: String,
    pub level: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ambient: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback: Option<awui_client::FallbackOffer>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// An HTML page a render call published into the turn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HtmlRenderRef {
    pub id: String,
    pub title: String,
    pub height: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heights: Option<Vec<[f64; 2]>>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// The line totals an edit or write reported, separately from its bounded diff body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeLines {
    pub added: f64,
    pub removed: f64,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// A normalized tool call. Unknown structured fields stay in `extra`, since folds retain the complete item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolItem {
    #[serde(skip)]
    pub kind: String,
    pub id: String,
    pub name: String,
    pub args: String,
    pub status: String,
    pub output: String,
    pub truncated: bool,
    pub category: String,
    pub summary: String,
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff_stat: Option<ChangeLines>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<ChangeLines>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html_render: Option<HtmlRenderRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<f64>,
    /// Structured fields not needed by turn folding retain their protocol JSON.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl ToolItem {
    /// A normalized call with no result yet. Tests and callers replace only the fields they know.
    pub fn new(id: &str, name: &str, category: &str) -> Self {
        Self { kind: "tool".into(), id: id.into(), name: name.into(), args: "{}".into(), status: "done".into(), output: String::new(), truncated: false, category: category.into(), summary: String::new(), paths: Vec::new(), diff_stat: None, diff: None, html_render: None, plan: None, at: None, ended_at: None, extra: Map::new() }
    }
}

/// The chat protocol's discriminated item union, without discarding fields a native renderer may need later.
/// `kind` selects the variant and belongs to the discriminant, not to each struct's required input.
#[derive(Debug, Clone, PartialEq)]
pub enum ChatItem {
    User(UserItem),
    Assistant(AssistantItem),
    Tool(ToolItem),
    Request(RequestItem),
    Notice(NoticeItem),
}

impl<'de> Deserialize<'de> for ChatItem {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Self::from_ref(&value).map_err(serde::de::Error::custom)
    }
}

impl Serialize for ChatItem {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let (kind, mut fields) = match self {
            Self::User(item) => ("user", serde_json::to_value(item).map_err(serde::ser::Error::custom)?),
            Self::Assistant(item) => ("assistant", serde_json::to_value(item).map_err(serde::ser::Error::custom)?),
            Self::Tool(item) => ("tool", serde_json::to_value(item).map_err(serde::ser::Error::custom)?),
            Self::Request(item) => ("request", serde_json::to_value(item).map_err(serde::ser::Error::custom)?),
            Self::Notice(item) => ("notice", serde_json::to_value(item).map_err(serde::ser::Error::custom)?),
        };
        fields.as_object_mut().ok_or_else(|| serde::ser::Error::custom("a chat item is not an object"))?.insert("kind".into(), kind.into());
        fields.serialize(serializer)
    }
}

impl ChatItem {
    /// Read one wire item borrowed from the record, so no item is cloned as a whole Value first.
    pub fn from_ref(value: &Value) -> Result<Self, serde_json::Error> {
        let kind = value.get("kind").and_then(Value::as_str).unwrap_or("");
        match kind {
            "user" => UserItem::deserialize(value).map(Self::User),
            "assistant" => AssistantItem::deserialize(value).map(Self::Assistant),
            "tool" => ToolItem::deserialize(value).map(Self::Tool),
            "request" => RequestItem::deserialize(value).map(Self::Request),
            "notice" => NoticeItem::deserialize(value).map(Self::Notice),
            _ => Err(<serde_json::Error as serde::de::Error>::custom(format!("unknown chat item kind {kind}"))),
        }
    }

    /// The stable identity of an item within its turn.
    pub fn id(&self) -> &str {
        match self {
            Self::User(item) => &item.id,
            Self::Assistant(item) => &item.id,
            Self::Tool(item) => &item.id,
            Self::Request(item) => &item.id,
            Self::Notice(item) => &item.id,
        }
    }

    /// Its item start clock, where the protocol has one. Notices deliberately do not extend a turn.
    fn timing(&self) -> (Option<f64>, Option<f64>) {
        match self {
            Self::User(item) => (item.at, None),
            Self::Assistant(item) => (item.at, item.ended_at),
            Self::Tool(item) => (item.at, item.ended_at),
            Self::Request(item) => (item.extra.get("at").and_then(Value::as_f64), None),
            Self::Notice(_) => (None, None),
        }
    }

    fn is_plan_call(&self) -> bool {
        match self {
            Self::Tool(item) => is_plan_call(&item.name, item.plan.is_some()),
            _ => false,
        }
    }
}

/// The web's chat status, including transient stopping and compaction phases.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatStatus {
    Starting,
    Idle,
    Running,
    Stopping,
    Compacting,
    Error,
    Disposed,
}

/// Lines the turn's edits and writes added and removed, and whether some calls reported no totals.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeStat {
    pub added: f64,
    pub removed: f64,
    pub files: f64,
    pub partial: bool,
}

/// A rendered plan proposal carried on a successful call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnPlan {
    pub id: String,
    pub plan: String,
}

/// How a settled turn ended badly; it is a tagged object in TypeScript, rather than a plain string.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum TurnEnding {
    Error { reason: String },
    Stopped { reason: String },
}

/// One prompt and the work that answered it, with the item folds and all of their derived view facts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Turn {
    pub id: String,
    pub index: f64,
    pub through: f64,
    pub prompt: Option<UserItem>,
    pub process: Vec<ChatItem>,
    pub answer: Option<AssistantItem>,
    pub work_after: Vec<ChatItem>,
    pub errors: Vec<NoticeItem>,
    pub after: Vec<NoticeItem>,
    pub live: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<f64>,
    pub counts: BTreeMap<String, f64>,
    pub changed_files: Vec<String>,
    pub changed_lines: BTreeMap<String, ChangeLines>,
    pub change_stat: Option<ChangeStat>,
    pub renders: Vec<HtmlRenderRef>,
    pub plans: Vec<TurnPlan>,
    pub answer_at: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub ending: Option<TurnEnding>,
}

/// Short emoji reaction prompts carry no letters, digits, or other prose, and fit the web's size bound.
pub fn is_emoji_only(text: &str) -> bool {
    let trimmed = text.trim();
    let length = trimmed.encode_utf16().count();
    if length == 0 || length > 12 || trimmed.chars().any(|c| c.is_alphabetic() || is_js_number(c)) {
        return false;
    }
    trimmed.chars().all(|c| {
        is_extended_pictographic(c)
            || is_emoji_modifier(c)
            || ('\u{1f1e6}'..='\u{1f1ff}').contains(&c)
            || matches!(c, '\u{fe0f}' | '\u{200d}' | '\u{20e3}')
            || c.is_whitespace()
    })
}

/// JavaScript's `\p{Nd}` is only decimal digits, while Rust's `is_numeric` also accepts fractions and other numbers.
fn is_js_number(c: char) -> bool {
    matches!(c as u32,
        0x30..=0x39 | 0x660..=0x669 | 0x6f0..=0x6f9 | 0x7c0..=0x7c9 | 0x966..=0x96f |
        0x9e6..=0x9ef | 0xa66..=0xa6f | 0xae6..=0xaef | 0xb66..=0xb6f | 0xbe6..=0xbef |
        0xc66..=0xc6f | 0xce6..=0xcef | 0xd66..=0xd6f | 0xde6..=0xdef | 0xe50..=0xe59 |
        0xed0..=0xed9 | 0xf20..=0xf29 | 0x1040..=0x1049 | 0x1090..=0x1099 | 0x17e0..=0x17e9 |
        0x1810..=0x1819 | 0x1946..=0x194f | 0x19d0..=0x19d9 | 0x1a80..=0x1a89 | 0x1a90..=0x1a99 |
        0x1b50..=0x1b59 | 0x1bb0..=0x1bb9 | 0x1c40..=0x1c49 | 0x1c50..=0x1c59 | 0xa620..=0xa629 |
        0xa8d0..=0xa8d9 | 0xa900..=0xa909 | 0xa9d0..=0xa9d9 | 0xa9f0..=0xa9f9 | 0xaa50..=0xaa59 |
        0xabf0..=0xabf9 | 0xff10..=0xff19 | 0x104a0..=0x104a9 | 0x10d30..=0x10d39 |
        0x11066..=0x1106f | 0x110f0..=0x110f9 | 0x11136..=0x1113f | 0x111d0..=0x111d9 |
        0x112f0..=0x112f9 | 0x11450..=0x11459 | 0x114d0..=0x114d9 | 0x11650..=0x11659 |
        0x116c0..=0x116c9 | 0x116d0..=0x116e3 | 0x11730..=0x11739 | 0x118e0..=0x118e9 |
        0x11950..=0x11959 | 0x11c50..=0x11c59 | 0x11d50..=0x11d59 | 0x11da0..=0x11da9 |
        0x11f50..=0x11f59 | 0x16a60..=0x16a69 | 0x16ac0..=0x16ac9 | 0x16b50..=0x16b59 |
        0x1d7ce..=0x1d7ff | 0x1e140..=0x1e149 | 0x1e2f0..=0x1e2ff | 0x1e4f0..=0x1e4f9 |
        0x1e950..=0x1e959 | 0x1fbf0..=0x1fbf9)
}

/// JavaScript's `\p{Emoji_Modifier}`: Fitzpatrick skin tones and the two modifier-component marks.
fn is_emoji_modifier(c: char) -> bool {
    matches!(c as u32, 0x1f3fb..=0x1f3ff | 0xe0020..=0xe007f)
}

/// Unicode's `Extended_Pictographic` ranges, as a literal table rather than a new regex or Unicode-data dependency.
/// The negative space matters too: an arbitrary text symbol must not become a reaction merely because it is non-ASCII.
fn is_extended_pictographic(c: char) -> bool {
    matches!(c as u32,
        0xa9 | 0xae | 0x203c | 0x2049 | 0x2122 | 0x2139 | 0x2194..=0x2199 | 0x21a9..=0x21aa | 0x231a..=0x231b | 0x2328 | 0x23cf | 0x23e9..=0x23f3 | 0x23f8..=0x23fa | 0x24c2 | 0x25aa..=0x25ab | 0x25b6 | 0x25c0 | 0x25fb..=0x25fe | 0x2600..=0x2604 | 0x260e | 0x2611 | 0x2614..=0x2615 | 0x2618 | 0x261d | 0x2620 | 0x2622..=0x2623 | 0x2626 | 0x262a | 0x262e..=0x262f | 0x2638..=0x263a | 0x2640 | 0x2642 | 0x2648..=0x2653 | 0x265f..=0x2660 | 0x2663 | 0x2665..=0x2666 | 0x2668 | 0x267b | 0x267e..=0x267f | 0x2692..=0x2697 | 0x2699 | 0x269b..=0x269c | 0x26a0..=0x26a1 | 0x26a7 | 0x26aa..=0x26ab | 0x26b0..=0x26b1 | 0x26bd..=0x26be | 0x26c4..=0x26c5 | 0x26c8 | 0x26ce..=0x26cf | 0x26d1 | 0x26d3..=0x26d4 | 0x26e9..=0x26ea | 0x26f0..=0x26f5 | 0x26f7..=0x26fa | 0x26fd | 0x2702 | 0x2705 | 0x2708..=0x270d | 0x270f | 0x2712 | 0x2714 | 0x2716 | 0x271d | 0x2721 | 0x2728 | 0x2733..=0x2734 | 0x2744 | 0x2747 | 0x274c | 0x274e | 0x2753..=0x2755 | 0x2757 | 0x2763..=0x2764 | 0x2795..=0x2797 | 0x27a1 | 0x27b0 | 0x27bf | 0x2934..=0x2935 | 0x2b05..=0x2b07 | 0x2b1b..=0x2b1c | 0x2b50 | 0x2b55 | 0x3030 | 0x303d | 0x3297 | 0x3299 | 0x1f004 | 0x1f02c..=0x1f02f | 0x1f094..=0x1f09f | 0x1f0af..=0x1f0b0 | 0x1f0c0 | 0x1f0cf..=0x1f0d0 | 0x1f0f6..=0x1f0ff | 0x1f170..=0x1f171 | 0x1f17e..=0x1f17f | 0x1f18e | 0x1f191..=0x1f19a | 0x1f1ae..=0x1f1e5 | 0x1f201..=0x1f20f | 0x1f21a | 0x1f22f | 0x1f232..=0x1f23a | 0x1f23c..=0x1f23f | 0x1f249..=0x1f25f | 0x1f266..=0x1f321 | 0x1f324..=0x1f393 | 0x1f396..=0x1f397 | 0x1f399..=0x1f39b | 0x1f39e..=0x1f3f0 | 0x1f3f3..=0x1f3f5 | 0x1f3f7..=0x1f3fa | 0x1f400..=0x1f4fd | 0x1f4ff..=0x1f53d | 0x1f549..=0x1f54e | 0x1f550..=0x1f567 | 0x1f56f..=0x1f570 | 0x1f573..=0x1f57a | 0x1f587 | 0x1f58a..=0x1f58d | 0x1f590 | 0x1f595..=0x1f596 | 0x1f5a4..=0x1f5a5 | 0x1f5a8 | 0x1f5b1..=0x1f5b2 | 0x1f5bc | 0x1f5c2..=0x1f5c4 | 0x1f5d1..=0x1f5d3 | 0x1f5dc..=0x1f5de | 0x1f5e1 | 0x1f5e3 | 0x1f5e8 | 0x1f5ef | 0x1f5f3 | 0x1f5fa..=0x1f64f | 0x1f680..=0x1f6c5 | 0x1f6cb..=0x1f6d2 | 0x1f6d5..=0x1f6e5 | 0x1f6e9 | 0x1f6eb..=0x1f6f0 | 0x1f6f3..=0x1f6ff | 0x1f7da..=0x1f7ff | 0x1f80c..=0x1f80f | 0x1f848..=0x1f84f | 0x1f85a..=0x1f85f | 0x1f888..=0x1f88f | 0x1f8ae..=0x1f8af | 0x1f8bc..=0x1f8bf | 0x1f8c2..=0x1f8cf | 0x1f8d9..=0x1f8ff | 0x1f90c..=0x1f93a | 0x1f93c..=0x1f945 | 0x1f947..=0x1f9ff | 0x1fa58..=0x1fa5f | 0x1fa6e..=0x1faff | 0x1fc00..=0x1fffd)
}

/// The clock of a line that woke an idle agent (a background task ended): a turn begins at it, with no prompt.
fn wake_at(item: &ChatItem) -> Option<Option<f64>> {
    match item {
        ChatItem::Notice(notice) if notice.extra.get("wakes") == Some(&Value::Bool(true)) => Some(notice.at),
        _ => None,
    }
}

/// Whether the prompt belongs to the currently running turn rather than an older completed one.
/// `prompt` is the clock of what began it.
fn owns_run(prompt: Option<Option<f64>>, run_started_at: Option<f64>) -> bool {
    match run_started_at {
        None => true,
        Some(start) => prompt.is_some_and(|at| at.is_none_or(|at| at >= start)),
    }
}

/// The first line of a failure, with the web's 160 UTF-16-code-unit bound.
fn reason_line(text: &str) -> String {
    let line = text.split('\n').next().unwrap_or("").trim();
    let bounded = truncate_js(line, 160);
    if bounded.is_empty() { "The run failed".into() } else { bounded }
}

/// A successful compaction's wording: a lasting boundary in the thread, not a disposable notice (`turns.ts` `isCompactionNotice`).
pub(crate) fn is_compaction(level: &str, text: &str) -> bool {
    level == "info" && matches!(text, "Compacted conversation" | "Compacted conversation automatically" | "Earlier conversation was compacted")
}

fn turn_ending(rest: &[ChatItem], last: bool, status: ChatStatus) -> Option<TurnEnding> {
    for item in rest.iter().rev() {
        match item {
            ChatItem::Notice(item) => {
                if item.ambient == Some(true) || item.level == "info" || item.level == "warning" { continue; }
                return Some(TurnEnding::Error { reason: reason_line(&item.text) });
            }
            ChatItem::Assistant(item) => {
                if item.error.as_deref().is_none_or(str::is_empty) && !says_something(&item.text) { continue; }
                match item.error.as_deref().filter(|error| !error.is_empty()) {
                    None => return None,
                    Some("Stopped") => return Some(TurnEnding::Stopped { reason: "Stopped".into() }),
                    Some(error) => return Some(TurnEnding::Error { reason: reason_line(error) }),
                }
            }
            ChatItem::Request(item) => {
                return match item.outcome.as_deref() {
                    Some(outcome @ ("Cancelled" | "Timed out" | "Dismissed")) => {
                        let kind = if is_approval(&item.request) { "approval" } else { "question" };
                        Some(TurnEnding::Stopped { reason: format!("{kind} {}", outcome.to_lowercase()) })
                    }
                    _ => None,
                };
            }
            ChatItem::User(_) | ChatItem::Tool(_) => return None,
        }
    }
    if last && status == ChatStatus::Error { Some(TurnEnding::Error { reason: "The run failed".into() }) } else { None }
}

/// Whether a request is a plain confirmation or an exact two-option Approve/Deny choice.
fn is_approval(request: &InteractionRequest) -> bool {
    if request.kind == "confirm" { return true; }
    let Some(options) = &request.options else { return false; };
    request.kind == "select"
        && options.len() == 2
        && options.iter().any(|o| o.eq_ignore_ascii_case("approve"))
        && options.iter().any(|o| o.eq_ignore_ascii_case("deny"))
}

/// Plan and todo calls use the same progressively updated checklist stretch in the fold, not one row per update.
pub(crate) fn is_plan_call(name: &str, has_plan: bool) -> bool {
    if has_plan { return true; }
    let lower = name.to_lowercase();
    lower.contains("todo")
        || lower.contains("exitplanmode")
        || lower.contains("plan_mode")
        || lower.split('_').any(|part| part == "plan")
}

fn compact_plans(source: Vec<ChatItem>) -> Vec<ChatItem> {
    let mut kept = Vec::new();
    let mut items = source.into_iter().peekable();
    while let Some(item) = items.next() {
        let next_plan = items.peek().is_some_and(ChatItem::is_plan_call);
        if !(item.is_plan_call() && next_plan) { kept.push(item); }
    }
    kept
}

/// Group the transcript into the web's turns, preserving its answer-selection, change-stat, clock, and ending rules.
pub fn build_turns(items: Vec<ChatItem>, status: ChatStatus, run_started_at: Option<f64>) -> Vec<Turn> {
    let mut groups: Vec<Vec<ChatItem>> = Vec::new();
    let mut current = Vec::new();
    for item in items {
        let wakes = wake_at(&item).is_some();
        if (wakes || matches!(item, ChatItem::User(_))) && !current.is_empty() {
            groups.push(std::mem::take(&mut current));
        }
        current.push(item);
        // The line that woke the agent is a group of its own, so it stays in sight above the work it started.
        if wakes { groups.push(std::mem::take(&mut current)); }
    }
    if !current.is_empty() { groups.push(current); }
    // A compaction in the middle of a turn keeps that turn's calls without their prompt. Its divider is a group of its
    // own, so the calls under it fold like any turn's and the divider stays in sight.
    if let Some(first) = groups.first_mut()
        && let Some(kept) = first.iter().position(|item| !matches!(item, ChatItem::Notice(_)))
        && !matches!(first[kept], ChatItem::User(_))
        && first[..kept].iter().any(|item| matches!(item, ChatItem::Notice(notice) if is_compaction(&notice.level, &notice.text)))
    {
        let work = first.split_off(kept);
        groups.insert(1, work);
    }

    let busy = matches!(status, ChatStatus::Running | ChatStatus::Stopping | ChatStatus::Compacting);
    let group_count = groups.len();
    let mut user_turns = 0.0;
    // A promptless run is timed by the line that woke the agent, alone in its group or in the one before.
    let woken = groups.iter().rev().take(2).filter_map(|group| group.first()).find_map(wake_at);
    groups.into_iter().enumerate().map(|(index, mut group)| {
        // The prompt is the group's first item; taking it leaves the rest owned, so no item is cloned.
        let prompt = if matches!(group.first(), Some(ChatItem::User(_))) {
            match group.remove(0) { ChatItem::User(item) => Some(item), _ => unreachable!() }
        } else {
            None
        };
        let through = if prompt.as_ref().is_some_and(|p| p.command != Some(true)) {
            user_turns += 1.0;
            user_turns
        } else { 0.0 };
        let rest = group;
        let first_id = rest.first().map(|item| item.id().to_string());
        let live = busy && index + 1 == group_count && owns_run(prompt.as_ref().map(|prompt| prompt.at).or(woken.filter(|_| prompt.is_none())), run_started_at);
        let ending = if live { None } else { turn_ending(&rest, index + 1 == group_count, status) };

        let mut answer_index: Option<usize> = None;
        let mut work_after = false;
        let mut carrying_on = false;
        if live {
            if let Some(ChatItem::Assistant(tail)) = rest.last() {
                if tail.streaming && !says_something(&tail.text) {
                    for item in rest[..rest.len() - 1].iter().rev() {
                        match item {
                            ChatItem::Tool(_) | ChatItem::Request(_) => break,
                            ChatItem::Assistant(item) if says_something(&item.text) => { carrying_on = true; break; }
                            _ => {}
                        }
                    }
                }
            }
        }
        if !carrying_on {
            for (i, item) in rest.iter().enumerate().rev() {
                match item {
                    ChatItem::Tool(_) | ChatItem::Request(_) => work_after = true,
                    ChatItem::Assistant(item) if says_something(&item.text) || item.error.as_ref().is_some_and(|error| !error.is_empty()) => {
                        if !work_after || reads_as_reply(&item.text) { answer_index = Some(i); }
                        break;
                    }
                    _ => {}
                }
            }
        }
        let mut model = None;
        for item in &rest {
            if let ChatItem::Assistant(item) = item {
                if item.model.is_some() { model = item.model.clone(); }
            }
        }
        let mut counts: BTreeMap<String, f64> = BTreeMap::new();
        let mut changed = Vec::new();
        let mut changed_seen = HashSet::new();
        let mut per_file: HashMap<String, (f64, f64)> = HashMap::new();
        let mut shared = HashSet::new();
        let mut added = 0.0;
        let mut removed = 0.0;
        let mut unknown = false;
        let mut renders = Vec::new();
        let mut plans = Vec::new();
        let mut started_at = prompt.as_ref().and_then(|p| p.at);
        let mut ended_at = None;
        for item in &rest {
            if let ChatItem::Tool(item) = item {
                *counts.entry(item.category.clone()).or_insert(0.0) += 1.0;
                let changes = matches!(item.category.as_str(), "edit" | "write") || item.diff_stat.is_some() || item.diff.is_some();
                if changes && item.status != "error" {
                    for path in &item.paths {
                        if changed_seen.insert(path.clone()) { changed.push(path.clone()); }
                    }
                    let stat = item.diff_stat.as_ref().or(item.diff.as_ref());
                    if let Some(stat) = stat {
                        added += stat.added;
                        removed += stat.removed;
                        if item.paths.len() == 1 {
                            let was = per_file.entry(item.paths[0].clone()).or_insert((0.0, 0.0));
                            was.0 += stat.added;
                            was.1 += stat.removed;
                        } else {
                            shared.extend(item.paths.iter().cloned());
                        }
                    } else if item.status == "done" { unknown = true; }
                }
                if let Some(render) = &item.html_render { renders.push(render.clone()); }
                if let Some(plan) = &item.plan {
                    if item.status != "error" { plans.push(TurnPlan { id: item.id.clone(), plan: plan.clone() }); }
                }
            }
            if matches!(item, ChatItem::Notice(_)) { continue; }
            let (at, end) = item.timing();
            if started_at.is_none() { started_at = at; }
            for time in [at, end].into_iter().flatten() {
                if ended_at.is_none_or(|last| time > last) { ended_at = Some(time); }
            }
        }
        // The partition consumes the owned rest, placing the answer between the process and the after-work.
        let mut answer = None;
        let mut process = Vec::new();
        let mut after_work = Vec::new();
        let mut errors: Vec<NoticeItem> = Vec::new();
        let mut after: Vec<NoticeItem> = Vec::new();
        let mut answer_at = None;
        for (i, item) in rest.into_iter().enumerate() {
            if Some(i) == answer_index {
                answer_at = Some(process.len());
                if let ChatItem::Assistant(item) = item { answer = Some(item); }
                continue;
            }
            let after_answer = answer_index.is_some_and(|at| i > at);
            match item {
                ChatItem::Notice(notice) if notice.ambient == Some(true) => after.push(notice),
                ChatItem::Notice(notice) if notice.level == "error" => errors.push(notice),
                other if after_answer => after_work.push(other),
                other => process.push(other),
            }
        }
        let answer_at = answer_at.unwrap_or(process.len());
        Turn {
            id: prompt.as_ref().map_or_else(|| format!("pre-{}", first_id.clone().unwrap_or_else(|| index.to_string())), |p| p.id.clone()),
            index: index as f64,
            through,
            prompt,
            process: compact_plans(process),
            answer,
            work_after: compact_plans(after_work),
            errors,
            after,
            live,
            started_at,
            ended_at,
            counts,
            changed_files: changed,
            changed_lines: per_file.into_iter().filter(|(path, _)| !shared.contains(path)).map(|(path, (a, r))| (path, ChangeLines { added: a, removed: r, extra: Map::new() })).collect(),
            change_stat: (added + removed > 0.0).then_some(ChangeStat { added, removed, files: changed_seen.len() as f64, partial: unknown }),
            renders,
            plans,
            answer_at: answer_at as f64,
            model,
            ending,
        }
    }).collect()
}

/// Whether two change badges describe exactly the same lines and files.
pub fn same_change_stat(a: Option<&ChangeStat>, b: Option<&ChangeStat>) -> bool {
    a == b
}

/// The screen-reader form of a change badge, including its lower-bound qualification.
pub fn change_stat_label(stat: &ChangeStat, with_files: bool) -> String {
    let mut parts = vec![
        format!("{}{} {}", if stat.partial { "at least " } else { "" }, js_number(stat.added), if stat.added == 1.0 { "addition" } else { "additions" }),
        format!("{} {}", js_number(stat.removed), if stat.removed == 1.0 { "deletion" } else { "deletions" }),
    ];
    if with_files && stat.files > 0.0 {
        parts.push(format!("{} {}", js_number(stat.files), if stat.files == 1.0 { "file" } else { "files" }));
    }
    parts.join(", ")
}

/// A stretch of work and the reply that follows it, if it has one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkSegment {
    pub key: String,
    pub items: Vec<ChatItem>,
    pub reply: Option<AssistantItem>,
    pub counts: BTreeMap<String, f64>,
    pub answer_at: f64,
}

/// Split a turn's process at its genuine replies, keeping each reply's own thought in the preceding fold.
pub fn work_segments(turn: &Turn) -> Vec<WorkSegment> {
    let mut segments = Vec::new();
    let mut items = Vec::new();
    let mut answer_at = None;
    for (i, item) in turn.process.iter().enumerate() {
        if i as f64 == turn.answer_at { answer_at = Some(items.len()); }
        if let ChatItem::Assistant(item) = item {
            if says_something(&item.text) {
                if !item.thinking.trim().is_empty() { items.push(ChatItem::Assistant(item.clone())); }
                segments.push(WorkSegment { key: format!("{}#{}", turn.id, segments.len()), counts: work_counts(&items), items, reply: Some(item.clone()), answer_at: answer_at.map_or(-1.0, |at| at as f64) });
                items = Vec::new();
                answer_at = None;
                continue;
            }
        }
        items.push(item.clone());
    }
    if turn.answer_at >= turn.process.len() as f64 { answer_at = Some(items.len()); }
    if !items.is_empty() || segments.is_empty() || answer_at.is_some() {
        segments.push(WorkSegment { key: format!("{}#{}", turn.id, segments.len()), counts: work_counts(&items), items, reply: None, answer_at: answer_at.map_or(-1.0, |at| at as f64) });
    }
    segments
}

/// The calls below a reply are one further work segment rather than another fold above it.
pub fn work_after_segment(turn: &Turn) -> Option<WorkSegment> {
    (!turn.work_after.is_empty()).then(|| WorkSegment { key: format!("{}#after", turn.id), items: turn.work_after.clone(), reply: None, counts: work_counts(&turn.work_after), answer_at: -1.0 })
}

/// Find the turn containing a call, including work that happened after its answer.
pub fn turn_of_tool(turns: &[Turn], tool_id: &str) -> Option<f64> {
    turns.iter().position(|turn| turn.process.iter().chain(&turn.work_after).any(|item| item.id() == tool_id)).map(|i| i as f64)
}

/// A running stretch is open; one that already reached a reply folds away.
pub fn segment_starts_open(turn_open: bool, segment: &WorkSegment) -> bool {
    turn_open && segment.reply.is_none()
}

/// Tally only tool items; thoughts and requests do not masquerade as calls.
pub fn work_counts(items: &[ChatItem]) -> BTreeMap<String, f64> {
    let mut counts = BTreeMap::new();
    for item in items {
        if let ChatItem::Tool(item) = item { *counts.entry(item.category.clone()).or_insert(0.0) += 1.0; }
    }
    counts
}

/// One category's number and its correctly inflected label.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CountPart {
    pub category: String,
    pub n: f64,
    pub word: String,
}

/// Present counts in the web's fixed category order, independent of map order.
pub fn count_parts(counts: &BTreeMap<String, f64>) -> Vec<CountPart> {
    const LABELS: [(&str, &str, &str); 8] = [
        ("read", "read", "reads"), ("search", "search", "searches"), ("edit", "edit", "edits"),
        ("write", "file written", "files written"), ("command", "command", "commands"),
        ("web", "web lookup", "web lookups"), ("agent", "delegation", "delegations"), ("other", "tool call", "tool calls"),
    ];
    LABELS.iter().filter_map(|(category, one, many)| {
        let n = *counts.get(*category).unwrap_or(&0.0);
        (n > 0.0).then(|| CountPart { category: (*category).into(), n, word: if n == 1.0 { (*one).into() } else { (*many).into() } })
    }).collect()
}

/// The first three tallies, with the remainder represented by the fold itself.
pub fn count_summary(counts: &BTreeMap<String, f64>) -> String {
    let parts: Vec<String> = count_parts(counts).into_iter().map(|p| format!("{} {}", js_number(p.n), p.word)).collect();
    if parts.len() > 3 { format!("{}, …", parts[..3].join(", ")) } else { parts.join(", ") }
}

/// The narrow age column: minutes and hours are JavaScript-rounded; the caller supplies the locale-formatted old date.
pub fn short_ago(at: f64, now: f64, day: &str) -> String {
    let min = crate::words::js_round((now - at) / 60_000.0);
    if min < 1.0 { return "now".into(); }
    if min < 60.0 { return format!("{}m", js_number(min)); }
    let h = crate::words::js_round(min / 60.0);
    if h < 24.0 { return format!("{}h", js_number(h)); }
    let d = crate::words::js_round(h / 24.0);
    if d < 30.0 { return format!("{}d", js_number(d)); }
    day.into()
}

/// An MCP tool reads as `tool · server`; other names keep their harness spelling.
pub fn tool_label(name: &str) -> String {
    if let Some(rest) = name.strip_prefix("mcp__") {
        if let Some((server, tool)) = rest.split_once("__") {
            if !server.is_empty() && !tool.is_empty() { return format!("{tool} · {server}"); }
        }
    }
    name.into()
}

/// A JavaScript `Map` serializes as an object, not as the entry array it exposes through iteration.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ModelSwitches(pub Vec<(String, String)>);

impl Serialize for ModelSwitches {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut object = Map::new();
        for (id, model) in &self.0 { object.insert(id.clone(), model.clone().into()); }
        object.serialize(serializer)
    }
}

/// The short model reference attached to each change of the last model named by a turn.
pub fn model_switches(turns: &[Turn]) -> ModelSwitches {
    let mut switches = Vec::new();
    let mut last: Option<&str> = None;
    for turn in turns {
        let Some(model) = turn.model.as_deref() else { continue; };
        if last.is_some_and(|previous| previous != model) { switches.push((turn.id.clone(), model.into())); }
        last = Some(model);
    }
    ModelSwitches(switches)
}

/// The name an advertised model row gives a key or id, else the harness's own identifier.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelChoice {
    pub key: String,
    pub id: String,
    pub name: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Find a model by either protocol key or harness id.
pub fn model_name<'a>(model: &'a str, models: &'a [ModelChoice]) -> &'a str {
    models.iter().find(|m| m.key == model || m.id == model).map_or(model, |m| m.name.as_str())
}

/// A text's first line with content, trimmed at the edges (`Conversation.tsx` `firstLine`).
pub fn first_line(text: &str) -> &str {
    text.trim().lines().find(|line| !line.trim().is_empty()).unwrap_or("")
}

/// What a waiting request is about, in the row above the card saying the whole of it
/// (`Conversation.tsx` `requestSubject`): "read" rather than "Allow tool: read".
pub fn request_subject(title: &str) -> String {
    let line = first_line(title);
    for lead in ["allow", "approve", "confirm"] {
        // The verb stands alone (a following space), then an optional "tool:" may go with it.
        let Some(rest) = line.get(..lead.len()).filter(|head| head.eq_ignore_ascii_case(lead)).map(|_| &line[lead.len()..]) else { continue };
        if !rest.starts_with(char::is_whitespace) {
            continue;
        }
        // `(?:tool:?\s*)?`: a tool word, its optional colon and following spaces all go.
        let mut subject = rest.trim_start();
        if subject.get(..4).is_some_and(|head| head.eq_ignore_ascii_case("tool")) {
            subject = subject[4..].strip_prefix(':').unwrap_or(&subject[4..]).trim_start();
        }
        let subject = subject.trim();
        return if subject.is_empty() { line.to_string() } else { subject.to_string() };
    }
    line.to_string()
}

/// A request row's title word (`Conversation.tsx` `RequestRow`): a form names itself, a confirm or
/// an Approve/Deny pair is an approval, and everything else is a question.
pub fn request_kind_word(kind: &str, options: Option<&[String]>) -> String {
    if kind == "form" {
        return "Form".to_string();
    }
    if kind == "confirm" || options.is_some_and(|options| options.iter().any(|option| option == "Approve")) {
        return "Approval".to_string();
    }
    "Question".to_string()
}

/// Whether a settled outcome refuses or abandons the request (`RequestRow`'s warn tone and cross).
pub fn request_outcome_warn(outcome: &str) -> bool {
    outcome.contains("Denied") || outcome.contains("Cancelled") || outcome.contains("Dismissed")
}

/// A letter or number, in any alphabet, distinguishes text from a stray punctuation row.
pub fn says_something(text: &str) -> bool {
    text.chars().any(|c| c.is_alphabetic() || c.is_numeric())
}

/// Long prose and Markdown structures read as replies, rather than short narration before further work.
pub fn reads_as_reply(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.encode_utf16().count() >= 280 { return true; }
    if has_paragraph_break(trimmed) { return true; }
    trimmed.split('\n').any(|line| {
        let leading = line.trim_start();
        if leading.starts_with("```") || leading.starts_with('|') || leading.starts_with("- ") || leading.starts_with("* ") || leading.starts_with("+ ") {
            return true;
        }
        let digits = leading.chars().take_while(char::is_ascii_digit).count();
        if digits > 0 && matches!(leading[digits..].chars().next(), Some('.' | ')')) && matches!(leading[digits + 1..].chars().next(), None | Some(' ' | '\t')) {
            return true;
        }
        let hashes = leading.chars().take_while(|c| *c == '#').count();
        hashes > 0 && matches!(leading[hashes..].chars().next(), None | Some(' ' | '\t'))
    })
}

/// `\n\s*\n` includes a newline followed by whitespace and a literal line break; empty strings cannot match it.
fn has_paragraph_break(text: &str) -> bool {
    let bytes = text.as_bytes();
    for (i, byte) in bytes.iter().enumerate() {
        if *byte != b'\n' { continue; }
        let mut at = i + 1;
        while at < bytes.len() && matches!(bytes[at], b' ' | b'\t' | b'\r' | 0x0b | 0x0c) { at += 1; }
        if at < bytes.len() && bytes[at] == b'\n' { return true; }
    }
    false
}

/// The newest thought's first sentence, flattened to one line and bounded like the live row.
pub fn latest_thought(turn: &Turn) -> Option<String> {
    let mut latest = None;
    for item in &turn.process {
        if let ChatItem::Assistant(item) = item {
            if !item.thinking.trim().is_empty() { latest = Some(item); }
        }
    }
    if let Some(answer) = &turn.answer {
        if !answer.thinking.trim().is_empty() { latest = Some(answer); }
    }
    for item in &turn.work_after {
        if let ChatItem::Assistant(item) = item {
            if !item.thinking.trim().is_empty() { latest = Some(item); }
        }
    }
    latest.map(|item| {
        let thinking = item.thinking.split_whitespace().collect::<Vec<_>>().join(" ");
        truncate_js(&first_sentence(&thinking), 240)
    })
}

/// The sentence boundary must end in punctuation followed by whitespace or the string's end.
fn first_sentence(text: &str) -> String {
    for (at, c) in text.char_indices() {
        if matches!(c, '.' | '!' | '?') {
            let after = &text[at + c.len_utf8()..];
            if after.is_empty() || after.chars().next().is_some_and(char::is_whitespace) { return text[..at + c.len_utf8()].into(); }
        }
    }
    text.into()
}

/// JavaScript string slicing is by UTF-16 code units; the test fixtures stay on character boundaries.
fn truncate_js(text: &str, max: usize) -> String {
    let count = text.encode_utf16().count();
    if count <= max { return text.into(); }
    let mut units = 0;
    let mut end = 0;
    for (at, c) in text.char_indices() {
        let next = units + c.len_utf16();
        if next > max - 1 { break; }
        units = next;
        end = at + c.len_utf8();
    }
    format!("{}…", &text[..end])
}

fn js_number(n: f64) -> String {
    if n.fract() == 0.0 { format!("{n:.0}") } else { n.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn item(value: Value) -> ChatItem { serde_json::from_value(value).unwrap() }
    fn user(id: &str, text: &str) -> ChatItem { item(json!({"kind": "user", "id": id, "text": text})) }
    fn assistant(id: &str, text: &str) -> ChatItem { item(json!({"kind": "assistant", "id": id, "text": text, "thinking": "", "streaming": false})) }
    fn tool(id: &str, category: &str, extra: Value) -> ChatItem {
        let mut value = json!({"kind": "tool", "id": id, "name": category, "args": "", "status": "done", "output": "", "truncated": false, "category": category, "summary": "", "paths": []});
        value.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        item(value)
    }
    fn ids(items: &[ChatItem]) -> Vec<&str> { items.iter().map(ChatItem::id).collect() }
    fn stat(items: Vec<ChatItem>) -> Option<ChangeStat> { build_turns(vec![user("u", "go")].into_iter().chain(items).collect(), ChatStatus::Idle, None).remove(0).change_stat }

    #[test]
    fn sums_edit_lines_and_attributes_only_single_file_calls() {
        let items = vec![
            tool("t1", "edit", json!({"paths": ["/w/a.ts"], "diffStat": {"added": 3, "removed": 1}})),
            tool("t2", "edit", json!({"paths": ["/w/a.ts"], "diffStat": {"added": 2, "removed": 4}})),
            tool("t3", "edit", json!({"paths": ["/w/b.ts", "/w/c.ts"], "diffStat": {"added": 9, "removed": 9}})),
        ];
        let turn = build_turns(vec![user("u", "go")].into_iter().chain(items).collect(), ChatStatus::Idle, None).remove(0);
        assert_eq!(turn.change_stat, Some(ChangeStat { added: 14.0, removed: 14.0, files: 3.0, partial: false }));
        assert_eq!(turn.changed_lines["/w/a.ts"].added, 5.0);
        assert_eq!(turn.changed_lines["/w/a.ts"].removed, 5.0);
        assert_eq!(turn.changed_lines.len(), 1);
        let stats = stat(vec![
            tool("t1", "edit", json!({"paths": ["/w/a.ts"], "diffStat": {"added": 3, "removed": 1}})),
            tool("t2", "edit", json!({"paths": ["/w/b.ts"], "diffStat": {"added": 2, "removed": 0}})),
            tool("t3", "edit", json!({"paths": ["/w/a.ts"], "diffStat": {"added": 1, "removed": 4}})),
            tool("t4", "read", json!({})),
        ]).unwrap();
        assert_eq!(stats, ChangeStat { added: 6.0, removed: 5.0, files: 2.0, partial: false });
    }

    #[test]
    fn counts_a_bounded_diff_in_full_and_marks_missing_totals_partial() {
        let diff = json!({"lines": [{"kind": "add", "text": "one"}], "added": 900, "removed": 20});
        assert_eq!(stat(vec![tool("t1", "edit", json!({"paths": ["/w/a.ts"], "diff": diff}))]).unwrap().added, 900.0);
        let stat = stat(vec![
            tool("t1", "edit", json!({"paths": ["/w/a.ts"], "diffStat": {"added": 2, "removed": 1}})),
            tool("t2", "edit", json!({"paths": ["/w/b.ts"]})),
        ]).unwrap();
        assert!(stat.partial);
        assert_eq!(change_stat_label(&stat, true), "at least 2 additions, 1 deletion, 2 files");
        assert_eq!(change_stat_label(&ChangeStat { added: 1.0, removed: 1.0, files: 1.0, partial: false }, false), "1 addition, 1 deletion");
        assert!(!same_change_stat(Some(&stat), None));
        assert!(same_change_stat(Some(&stat), Some(&stat.clone())));
    }

    #[test]
    fn excludes_failed_edits_and_null_when_no_lines_changed() {
        let change = stat(vec![
            tool("t1", "edit", json!({"paths": ["/w/a.ts"], "diffStat": {"added": 5, "removed": 5}, "status": "error"})),
            tool("t2", "edit", json!({"paths": ["/w/b.ts"], "status": "running"})),
            tool("t3", "edit", json!({"paths": ["/w/c.ts"], "diff": {"lines": [], "added": 1, "removed": 0}})),
        ]).unwrap();
        assert_eq!(change, ChangeStat { added: 1.0, removed: 0.0, files: 2.0, partial: false });
        assert_eq!(stat(vec![tool("t1", "read", json!({})), tool("t2", "command", json!({}))]), None);
        assert_eq!(stat(vec![tool("t1", "edit", json!({"paths": ["/w/a.ts"]}))]), None);
    }

    #[test]
    fn changes_follow_a_live_turn() {
        let mut items = vec![user("u", "go"), tool("t1", "edit", json!({"paths": ["/w/a.ts"], "diffStat": {"added": 1, "removed": 1}}))];
        assert_eq!(build_turns(items.clone(), ChatStatus::Running, None)[0].change_stat.as_ref().unwrap().added, 1.0);
        items.push(tool("t2", "edit", json!({"paths": ["/w/b.ts"], "diffStat": {"added": 4, "removed": 0}})));
        assert_eq!(build_turns(items, ChatStatus::Running, None)[0].change_stat.as_ref().unwrap().added, 5.0);
    }

    #[test]
    fn numbers_only_genuine_prompts() {
        let turns = build_turns(vec![
            item(json!({"kind": "notice", "id": "n", "level": "info", "text": "started"})), user("u1", "first"), assistant("a1", "ok"),
            item(json!({"kind": "user", "id": "u2", "text": "/context", "command": true})), assistant("a2", "ok"), user("u3", "second"), assistant("a3", "ok"),
        ], ChatStatus::Idle, None);
        assert_eq!(turns.iter().map(|t| t.through).collect::<Vec<_>>(), [0.0, 1.0, 0.0, 2.0]);
    }

    #[test]
    fn splits_work_answer_errors_and_agent_clocks() {
        let turns = build_turns(vec![
            item(json!({"kind": "notice", "id": "n0", "level": "info", "text": "startup"})),
            item(json!({"kind": "user", "id": "u1", "text": "fix it", "at": 1000})),
            item(json!({"kind": "assistant", "id": "a1", "text": "", "thinking": "plan", "streaming": false, "at": 1100})),
            tool("t1", "read", json!({"at": 1200, "endedAt": 1300})),
            tool("t2", "edit", json!({"paths": ["/w/src/a.ts"], "at": 1400, "endedAt": 1500})),
            item(json!({"kind": "assistant", "id": "a2", "text": "done", "thinking": "", "streaming": false, "at": 1600, "endedAt": 13600})),
            item(json!({"kind": "notice", "id": "n1", "level": "error", "text": "boom"})), user("u2", "again"),
        ], ChatStatus::Idle, None);
        assert_eq!(turns.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["pre-n0", "u1", "u2"]);
        let turn = &turns[1];
        assert_eq!(turn.answer.as_ref().unwrap().id, "a2");
        assert_eq!(ids(&turn.process), ["a1", "t1", "t2"]);
        assert_eq!(turn.errors[0].id, "n1");
        assert_eq!(turn.counts, BTreeMap::from([("read".into(), 1.0), ("edit".into(), 1.0)]));
        assert_eq!(turn.changed_files, ["/w/src/a.ts"]);
        assert_eq!(turn.ended_at.unwrap() - turn.started_at.unwrap(), 12600.0);
        assert!(!turn.live);
    }

    #[test]
    fn folds_plan_updates_without_changing_the_actual_counts() {
        let turns = build_turns(vec![user("u", "plan"),
            tool("t1", "other", json!({"name": "todo_write"})),
            tool("t2", "other", json!({"name": "TodoWrite"})),
            tool("t3", "read", json!({})),
            tool("t4", "other", json!({"name": "ExitPlanMode", "plan": "1. Read"})),
        ], ChatStatus::Idle, None);
        assert_eq!(ids(&turns[0].process), ["t2", "t3", "t4"]);
        assert_eq!(turns[0].counts["other"], 3.0);
        assert_eq!(turns[0].counts["read"], 1.0);
    }

    #[test]
    fn narration_before_work_is_not_the_answer() {
        let turn = build_turns(vec![user("u", "go"), assistant("a1", "Let me look"), tool("t1", "command", json!({}))], ChatStatus::Running, None).remove(0);
        assert!(turn.answer.is_none());
        assert_eq!(ids(&turn.process), ["a1", "t1"]);
        assert!(turn.live);
    }

    #[test]
    fn only_a_prompt_that_owns_the_run_is_live() {
        let items = vec![item(json!({"kind": "user", "id": "u1", "text": "go", "at": 1000})), item(json!({"kind": "assistant", "id": "a1", "text": "Done.\n\nAll set.", "thinking": "", "streaming": false, "at": 2000}))];
        assert!(!build_turns(items.clone(), ChatStatus::Running, Some(5000.0))[0].live);
        assert!(build_turns(items.clone(), ChatStatus::Running, Some(500.0))[0].live);
        assert!(build_turns(items.clone(), ChatStatus::Running, None)[0].live);
        let mut echoed = items;
        echoed.push(item(json!({"kind": "user", "id": "u2", "text": "again", "at": 6000})));
        assert_eq!(build_turns(echoed, ChatStatus::Running, Some(5000.0)).iter().map(|t| t.live).collect::<Vec<_>>(), [false, true]);
    }

    #[test]
    fn work_after_a_reply_stays_below_it() {
        for status in [ChatStatus::Running, ChatStatus::Idle] {
            let turn = build_turns(vec![user("u", "go"), assistant("a1", "Let me look"), tool("t1", "command", json!({})), assistant("a2", "Here is what I found.\n\nThe config loads twice because both extensions register it."), tool("t2", "command", json!({}))], status, None).remove(0);
            assert_eq!(turn.answer.as_ref().unwrap().id, "a2");
            assert_eq!(ids(&turn.process), ["a1", "t1"]);
            assert_eq!(ids(&turn.work_after), ["t2"]);
            assert_eq!(turn.answer_at, 2.0);
            let after = work_after_segment(&turn).unwrap();
            assert_eq!(ids(&after.items), ["t2"]);
            assert_eq!(after.counts["command"], 1.0);
            assert!(turn_of_tool(&[turn.clone()], "t2").is_some());
        }
    }

    #[test]
    fn reads_markdown_as_a_reply_but_not_short_narration() {
        assert!(!reads_as_reply("Let me check the config."));
        assert!(!reads_as_reply("Now I'll run the tests to confirm."));
        assert!(reads_as_reply("Done.\n\nThe fix is in app.ts."));
        assert!(reads_as_reply("Findings:\n- one\n- two"));
        assert!(reads_as_reply("## Summary\nAll good"));
        assert!(reads_as_reply(&"x".repeat(300)));
        assert!(reads_as_reply("1. first"));
        assert!(reads_as_reply("A table:\n| a | b |"));
    }

    #[test]
    fn count_words_follow_the_web_order() {
        assert_eq!(count_summary(&BTreeMap::from([("read".into(), 3.0), ("edit".into(), 1.0), ("command".into(), 2.0)])), "3 reads, 1 edit, 2 commands");
        assert_eq!(count_parts(&BTreeMap::from([("read".into(), 3.0), ("command".into(), 2.0)])), vec![
            CountPart { category: "read".into(), n: 3.0, word: "reads".into() },
            CountPart { category: "command".into(), n: 2.0, word: "commands".into() },
        ]);
        let counts = BTreeMap::from([("read".into(), 1.0), ("search".into(), 1.0), ("edit".into(), 2.0), ("write".into(), 1.0), ("command".into(), 1.0), ("web".into(), 1.0), ("other".into(), 2.0)]);
        assert_eq!(count_summary(&counts), "1 read, 1 search, 2 edits, …");
    }

    #[test]
    fn replies_split_work_into_segments() {
        let items = vec![user("u", "reply, run something, then say done"),
            item(json!({"kind": "assistant", "id": "a1", "text": "this is reply block 1", "thinking": "They want a reply first.", "streaming": false})),
            tool("t1", "command", json!({})),
            item(json!({"kind": "assistant", "id": "a2", "text": "done with tool call", "thinking": "The command ran.", "streaming": false}))];
        let turn = build_turns(items.clone(), ChatStatus::Idle, None).remove(0);
        let segments = work_segments(&turn);
        assert_eq!(segments.len(), 2);
        assert_eq!(ids(&segments[0].items), ["a1"]);
        assert_eq!(segments[0].reply.as_ref().unwrap().id, "a1");
        assert_eq!(segments[0].answer_at, -1.0);
        assert_eq!(ids(&segments[1].items), ["t1"]);
        assert_eq!(segments[1].answer_at, 1.0);
        let live = build_turns(items[..3].to_vec(), ChatStatus::Running, None).remove(0);
        assert!(live.answer.is_none());
        assert_eq!(work_segments(&live).iter().map(|s| s.reply.as_ref().map(|a| a.id.as_str())).collect::<Vec<_>>(), [Some("a1"), None]);
        let plain = build_turns(vec![user("u", "go"), tool("t1", "read", json!({})), assistant("a9", "Done.")], ChatStatus::Idle, None).remove(0);
        let plain_segments = work_segments(&plain);
        assert_eq!(plain_segments.len(), 1);
        assert_eq!(ids(&plain_segments[0].items), ["t1"]);
        assert_eq!(work_after_segment(&plain), None);
    }

    #[test]
    fn a_stretch_folds_once_its_reply_lands() {
        let turn = build_turns(vec![user("u", "go"), assistant("r1", "a reply"), tool("t1", "command", json!({}))], ChatStatus::Running, None).remove(0);
        let segments = work_segments(&turn);
        assert!(!segment_starts_open(true, &segments[0]));
        assert!(segment_starts_open(true, &segments[1]));
        assert!(segments.iter().all(|s| !segment_starts_open(false, s)));
    }

    #[test]
    fn blank_stream_after_a_reply_does_not_move_the_answer() {
        let reply = item(json!({"kind": "assistant", "id": "a1", "text": "Done — 2/3 complete.\n\n- [x] a\n- [x] b\n- [ ] c", "thinking": "", "streaming": false}));
        let order = |next: ChatItem, status| {
            let turn = build_turns(vec![user("u", "todos"), tool("t1", "command", json!({})), reply.clone(), next], status, None).remove(0);
            (turn.answer.as_ref().map(|a| a.id.clone()), work_segments(&turn).iter().map(|s| s.reply.as_ref().map(|r| r.id.clone())).collect::<Vec<_>>())
        };
        assert_eq!(order(item(json!({"kind": "assistant", "id": "a2", "text": "", "thinking": "thinking", "streaming": true})), ChatStatus::Running), (None, vec![Some("a1".into()), None]));
        assert_eq!(order(item(json!({"kind": "assistant", "id": "a2", "text": "C stays open", "thinking": "", "streaming": true})), ChatStatus::Running), (Some("a2".into()), vec![Some("a1".into()), None]));
        assert_eq!(order(item(json!({"kind": "assistant", "id": "a2", "text": "C stays open", "thinking": "", "streaming": false})), ChatStatus::Idle), (Some("a2".into()), vec![Some("a1".into()), None]));
    }

    #[test]
    fn ambient_notices_sit_outside_the_process_and_clock() {
        let day = 86_400_000;
        let turn = build_turns(vec![
            item(json!({"kind": "user", "id": "u1", "text": "old", "at": 1000})),
            item(json!({"kind": "assistant", "id": "a1", "text": "", "thinking": "hm", "streaming": false, "at": 2000})),
            tool("t1", "command", json!({"at": 3000, "endedAt": 9000})),
            item(json!({"kind": "assistant", "id": "a2", "text": "answer", "thinking": "", "streaming": false, "at": 10000})),
            item(json!({"kind": "notice", "id": "n1", "level": "info", "text": "capped", "at": 4 * day, "ambient": true})),
            item(json!({"kind": "notice", "id": "n2", "level": "warning", "text": "trust skipped", "at": 4 * day, "ambient": true})),
        ], ChatStatus::Idle, None).remove(0);
        assert_eq!(turn.after.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(), ["n1", "n2"]);
        assert_eq!(ids(&turn.process), ["a1", "t1"]);
        assert_eq!(turn.ended_at, Some(10000.0));
    }

    #[test]
    fn a_line_that_woke_the_agent_stands_alone_and_starts_a_live_turn() {
        let items = || vec![
            item(json!({"kind": "user", "id": "u1", "text": "build it", "at": 1000})),
            item(json!({"kind": "assistant", "id": "a1", "text": "Building.", "thinking": "", "streaming": false, "at": 2000})),
            item(json!({"kind": "notice", "id": "n1", "level": "info", "title": "Background task", "text": "Build finished", "at": 60000, "wakes": true})),
            tool("t1", "command", json!({"at": 61000})),
        ];
        let turns = build_turns(items(), ChatStatus::Running, Some(60000.0));
        assert_eq!(turns.iter().map(|turn| (ids(&turn.process), turn.live)).collect::<Vec<_>>(), [(vec![], false), (vec!["n1"], false), (vec!["t1"], true)]);
        assert_eq!(turns[0].answer.as_ref().map(|a| a.id.as_str()), Some("a1"));
        let silent = build_turns(items().into_iter().take(3).collect(), ChatStatus::Running, Some(60000.0));
        assert_eq!(silent.iter().map(|turn| turn.live).collect::<Vec<_>>(), [false, true]);
    }

    #[test]
    fn skips_unnamed_models_when_marking_switches_and_names_a_model_by_key_or_id() {
        let mut items = Vec::new();
        for (n, model) in [(1, Some("opus")), (2, Some("opus")), (3, None), (4, Some("haiku")), (5, Some("opus"))] {
            items.push(user(&format!("u{n}"), "q"));
            let mut answer = json!({"kind": "assistant", "id": format!("a{n}"), "text": "a", "thinking": "", "streaming": false});
            if let Some(model) = model { answer["model"] = json!(model); }
            items.push(item(answer));
        }
        let turns = build_turns(items, ChatStatus::Idle, None);
        assert_eq!(model_switches(&turns).0, [("u4".into(), "haiku".into()), ("u5".into(), "opus".into())]);
        let models = vec![ModelChoice { key: "anthropic/opus".into(), id: "opus".into(), name: "Opus 5.5".into(), extra: Map::new() }];
        assert_eq!(model_name("opus", &models), "Opus 5.5");
        assert_eq!(model_name("anthropic/opus", &models), "Opus 5.5");
        assert_eq!(model_name("gpt-x", &models), "gpt-x");
    }

    #[test]
    fn request_rows_name_their_subject_kind_and_warn_outcome_as_the_web_does() {
        assert_eq!(first_line("\n  padded line  \nsecond"), "padded line  ", "the web trims the text, not the line");
        assert_eq!(request_subject("Allow tool: read README.md"), "read README.md");
        assert_eq!(request_subject("Approve running the tests?"), "running the tests?");
        assert_eq!(request_subject("CONFIRM: wipe the cache"), "CONFIRM: wipe the cache", "the colon holds the verb, as the web's pattern has no colon there");
        assert_eq!(request_subject("Allow"), "Allow", "nothing left after the verb keeps the line");
        assert_eq!(request_subject("\n\nDelete the cache?\nBecause"), "Delete the cache?");
        assert_eq!(request_kind_word("form", None), "Form");
        assert_eq!(request_kind_word("confirm", None), "Approval");
        assert_eq!(request_kind_word("select", Some(&["Approve".to_string(), "Deny".to_string()])), "Approval");
        assert_eq!(request_kind_word("select", Some(&["Yes".to_string()])), "Question");
        assert_eq!(request_kind_word("input", None), "Question");
        assert!(request_outcome_warn("Denied"));
        assert!(request_outcome_warn("Dismissed"));
        assert!(request_outcome_warn("Cancelled by the harness"));
        assert!(!request_outcome_warn("Approved"));
        assert!(!request_outcome_warn("Chose “Yes”"));
    }

    #[test]
    fn blank_text_is_not_something_said_or_the_answer() {
        assert_eq!([".", "\n\n\n", "", " - ", "…", "ok", "4", "Готово"].map(says_something), [false, false, false, false, false, true, true, true]);
        let turn = build_turns(vec![user("u", "q"), assistant("a1", "The fix is in."), assistant("a2", "\n\n\n")], ChatStatus::Idle, None).remove(0);
        assert_eq!(turn.answer.as_ref().unwrap().id, "a1");
    }

    #[test]
    fn latest_thought_is_one_bounded_sentence() {
        let turn = build_turns(vec![user("u", "fix"),
            item(json!({"kind": "assistant", "id": "a1", "text": "", "thinking": "Old idea. Not this.", "streaming": true})),
            tool("t", "read", json!({})),
            item(json!({"kind": "assistant", "id": "a2", "text": "", "thinking": "Found the cause:\nthe retry   path never resets. Then I will patch it.", "streaming": true})),
            item(json!({"kind": "assistant", "id": "a3", "text": "", "thinking": " ", "streaming": true}))], ChatStatus::Running, None).remove(0);
        assert_eq!(latest_thought(&turn).as_deref(), Some("Found the cause: the retry path never resets."));
        assert_eq!(latest_thought(&build_turns(vec![user("u", "q")], ChatStatus::Running, None)[0]), None);
        assert_eq!(latest_thought(&build_turns(vec![user("u", "q"), item(json!({"kind": "assistant", "id": "a", "text": "", "thinking": "x".repeat(300), "streaming": true}))], ChatStatus::Running, None)[0]).unwrap().chars().count(), 240);
    }

    #[test]
    fn mcp_labels_and_short_emoji_reactions() {
        assert_eq!(tool_label("mcp__awui__render_html"), "render_html · awui");
        assert_eq!(tool_label("mcp__github__create_issue"), "create_issue · github");
        assert_eq!(tool_label("Bash"), "Bash");
        for emoji in ["👍", "  🎉🎉  ", "👍🏽", "❤️", "🇮🇳"] { assert!(is_emoji_only(emoji), "{emoji}"); }
        for text in ["ok 👍", "2", &"👍".repeat(7), ""] { assert!(!is_emoji_only(text), "{text}"); }
    }

    #[test]
    fn finds_a_tool_before_or_after_an_answer() {
        let turns = build_turns(vec![user("u1", "one"), tool("t1", "read", json!({})), user("u2", "two"), tool("t2", "read", json!({})), assistant("a2", "done"), tool("t3", "read", json!({}))], ChatStatus::Idle, None);
        assert_eq!(turn_of_tool(&turns, "t1"), Some(0.0));
        assert_eq!(turn_of_tool(&turns, "t2"), Some(1.0));
        assert_eq!(turn_of_tool(&turns, "t3"), Some(1.0));
        assert_eq!(turn_of_tool(&turns, "gone"), None);
    }

    fn request(id: &str, outcome: Option<&str>, kind: &str) -> ChatItem {
        let mut value = json!({"kind": "request", "id": format!("r:{id}"), "request": {"id": id, "kind": kind, "title": "Allow?", "createdAt": 1}});
        if let Some(outcome) = outcome { value["outcome"] = json!(outcome); }
        item(value)
    }
    fn ending(items: Vec<ChatItem>, status: ChatStatus) -> Option<TurnEnding> { build_turns(vec![user("u", "go")].into_iter().chain(items).collect(), status, None).remove(0).ending }

    #[test]
    fn a_clean_answer_or_recovery_has_no_bad_ending() {
        assert_eq!(ending(vec![tool("t", "command", json!({})), assistant("a", "done")], ChatStatus::Idle), None);
        assert_eq!(ending(vec![item(json!({"kind": "notice", "id": "n", "level": "error", "text": "Compaction failed"})), tool("t", "command", json!({})), assistant("a", "carried on")], ChatStatus::Idle), None);
        assert_eq!(ending(vec![assistant("a", "done"), item(json!({"kind": "notice", "id": "n", "level": "info", "text": "capped"}))], ChatStatus::Idle), None);
        assert_eq!(ending(vec![tool("t", "command", json!({"status": "error", "exitCode": 1}))], ChatStatus::Idle), None);
    }

    #[test]
    fn errors_and_stops_read_the_last_decisive_item() {
        assert_eq!(ending(vec![item(json!({"kind": "assistant", "id": "a", "text": "", "thinking": "", "streaming": false, "error": "Provider refused\nthe request"}))], ChatStatus::Idle), Some(TurnEnding::Error { reason: "Provider refused".into() }));
        assert_eq!(ending(vec![item(json!({"kind": "notice", "id": "n", "level": "error", "text": "stream dropped\nmid-run"}))], ChatStatus::Idle), Some(TurnEnding::Error { reason: "stream dropped".into() }));
        let reason = match ending(vec![item(json!({"kind": "assistant", "id": "a", "text": "", "thinking": "", "streaming": false, "error": "x".repeat(400)}))], ChatStatus::Idle).unwrap() { TurnEnding::Error { reason } => reason, _ => unreachable!() };
        assert_eq!(reason.encode_utf16().count(), 160);
        assert_eq!(ending(vec![item(json!({"kind": "assistant", "id": "a", "text": "Stopped", "thinking": "", "streaming": false, "error": "Stopped"}))], ChatStatus::Idle), Some(TurnEnding::Stopped { reason: "Stopped".into() }));
        assert_eq!(ending(vec![request("perm", Some("Timed out"), "confirm")], ChatStatus::Idle), Some(TurnEnding::Stopped { reason: "approval timed out".into() }));
        assert_eq!(ending(vec![request("perm", Some("Cancelled"), "select")], ChatStatus::Idle), Some(TurnEnding::Stopped { reason: "question cancelled".into() }));
        assert_eq!(ending(vec![request("perm", Some("Approved"), "confirm")], ChatStatus::Idle), None);
        assert_eq!(ending(vec![request("perm", None, "confirm")], ChatStatus::Idle), None);
    }

    #[test]
    fn failure_fallback_belongs_only_to_the_last_settled_turn() {
        assert_eq!(ending(Vec::new(), ChatStatus::Error), Some(TurnEnding::Error { reason: "The run failed".into() }));
        assert_eq!(ending(vec![item(json!({"kind": "notice", "id": "n", "level": "info", "text": "capped"}))], ChatStatus::Error), Some(TurnEnding::Error { reason: "The run failed".into() }));
        let turns = build_turns(vec![user("u1", "one"), user("u2", "two")], ChatStatus::Error, None);
        assert_eq!(turns[0].ending, None);
        assert_eq!(turns[1].ending, Some(TurnEnding::Error { reason: "The run failed".into() }));
        assert_eq!(ending(vec![tool("t", "command", json!({"status": "running"}))], ChatStatus::Running), None);
    }
}
