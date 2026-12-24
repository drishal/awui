//! A handoff's targets, defaults, notices, and failure text, ported from `src/web/handoff.ts` and
//! the shared handoff contract it re-exports. Every target takes a copy; one that cannot store past turns reads one record.
//! Writer selection is availability- and limit-driven. Clock values are explicit arguments.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The note on a handoff target: unavailable with a reason, or how the handoff would continue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoffChoice {
    pub harness: Value,
    pub blocked: Option<String>,
    pub note: Option<String>,
}

/// A target blocked with a reason, or a copy/summary note from its own capability.
pub fn handoff_choice(harness: &Value) -> HandoffChoice {
    if !harness["available"].as_bool().unwrap_or(false) {
        return HandoffChoice { harness: harness.clone(), blocked: Some(harness["reason"].as_str().unwrap_or("Not available").into()), note: None };
    }
    HandoffChoice { harness: harness.clone(), blocked: None, note: Some(if copies_natively(harness) { "Sends it as it is".into() } else { "Sends it compacted".into() }) }
}

/// A handoff request body. A writer is asked only for a summary, and an empty option stays absent.
pub fn handoff_request_body(harness: &str, options: &Value, prompt: Option<&str>) -> Value {
    let writer = options.get("writer").filter(|writer| !writer.is_null());
    let how = if writer.is_some() { "summary" } else { options["how"].as_str().unwrap_or_default() };
    let mut body = json!({"harness":harness,"how":how});
    // "As it is" means every turn: a client never asks for the older compact copy.
    if writer.is_none() && how == "copy" { body["whole"] = Value::Bool(true); }
    if let Some(model) = options.get("model").filter(|model| model.as_str().is_some_and(|model| !model.is_empty())) { body["model"] = model.clone(); }
    if let Some(writer) = writer { body["writer"] = writer.clone(); }
    if let Some(prompt) = prompt.filter(|prompt| !prompt.is_empty()) { body["prompt"] = Value::String(prompt.into()); }
    body
}

/// A target that takes past turns into its own store (`supportsHandoff`); every other one reads a copy as one record.
pub fn copies_natively(harness: &Value) -> bool { harness["capabilities"]["supportsHandoff"].as_bool().unwrap_or(false) }
/// Every target can take a copy: natively where it stores past turns, else as a full record in its first message.
pub fn can_copy(_harness: &Value) -> bool { true }
/// The default continuation: copy where the target copies natively, else a summary.
pub fn how_for(harness: &Value) -> &'static str { if copies_natively(harness) { "copy" } else { "summary" } }
/// Whether `how` is allowed for this target: both always are.
pub fn how_allowed(how: &str, harness: &Value) -> bool { how == "summary" || can_copy(harness) }
/// Why the copy option is unavailable.
pub fn cannot_copy_reason(display_name: &str) -> String { format!("{display_name} cannot take past turns.") }

/// A writer harness and optional model. No implicit built-in model name is selected.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WriterChoice {
    pub harness: String,
    pub model: Option<String>,
}

/// Who writes by default: source unless limited, otherwise target, otherwise no one.
pub fn default_writer(
    source: &str,
    source_model: Option<&str>,
    source_limited: bool,
    target: &str,
    target_model: Option<&str>,
    target_limited: bool,
    available: &[String],
) -> Option<WriterChoice> {
    if !source_limited && available.iter().any(|id| id == source) { return Some(WriterChoice { harness: source.into(), model: source_model.map(Into::into) }); }
    if !target_limited && available.iter().any(|id| id == target) { return Some(WriterChoice { harness: target.into(), model: target_model.map(Into::into) }); }
    None
}

/// A writer candidate is available and read-only capable. Terminal callers may exclude web-only ones.
pub fn writer_harnesses(harnesses: &[Value], include_web_only: bool) -> Vec<Value> {
    harnesses.iter().filter(|harness| harness["available"].as_bool().unwrap_or(false) && harness["capabilities"]["supportsReadOnlyOpen"].as_bool() == Some(true) && (include_web_only || !harness["capabilities"]["webOnly"].as_bool().unwrap_or(false))).cloned().collect()
}

/// The harness display names the report says are limited, in first-mention order.
pub fn limited_harness_names(limits: &Value) -> Vec<String> {
    limits.get("accounts").and_then(Value::as_array).into_iter().flatten().filter(|account| account["limited"].as_bool().unwrap_or(false)).filter_map(|account| account["source"].as_str().map(Into::into)).collect()
}

/// A chat as all rules read it: identity, model, own run-limit accounts, real prompt count, and session.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HandoffSource {
    pub chat_id: String,
    pub harness_id: String,
    pub display_name: String,
    pub model: Option<String>,
    pub limited_accounts: Vec<String>,
    pub turns: usize,
    pub has_session: bool,
}

/// Read the source once for every rule and form. Harness commands and drafts are not prompts.
pub fn handoff_source(chat: &Value, harnesses: &[Value]) -> HandoffSource {
    let harness_id = chat["harnessId"].as_str().unwrap_or_default();
    let display_name = harnesses.iter().find(|harness| harness["id"].as_str() == Some(harness_id)).and_then(|harness| harness["displayName"].as_str()).unwrap_or(harness_id);
    HandoffSource {
        chat_id: chat["chatId"].as_str().unwrap_or_default().into(),
        harness_id: harness_id.into(),
        display_name: display_name.into(),
        model: chat["config"]["model"].clone().as_str().map(Into::into),
        limited_accounts: chat["limitedAccounts"].as_array().into_iter().flatten().filter_map(|account| account.as_str().map(Into::into)).collect(),
        turns: chat["items"].as_array().into_iter().flatten().filter(|item| item["kind"].as_str() == Some("user") && item["command"].as_bool() != Some(true)).count(),
        has_session: !chat["sessionId"].is_null(),
    }
}

/// Whether this source's own harness was limited before or during its run.
pub fn handoff_limited(source: &HandoffSource, limits: &Value) -> bool {
    !source.limited_accounts.is_empty() || limits["accounts"].as_array().into_iter().flatten().any(|account| account["limited"].as_bool().unwrap_or(false) && account["source"].as_str() == Some(&source.display_name))
}

/// A permitted writer or an exact reason the option is unavailable.
/// It serializes as the web's `{ ok: true, writer, writerName, note }` or `{ ok: false, reason }`.
#[derive(Debug, Clone, PartialEq)]
pub enum WriterPlan {
    Writer { writer: WriterChoice, writer_name: String, note: Option<String> },
    Refusal { reason: String },
}

impl Serialize for WriterPlan {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Writer { writer, writer_name, note } => serde_json::json!({ "ok": true, "writer": writer, "writerName": writer_name, "note": note }),
            Self::Refusal { reason } => serde_json::json!({ "ok": false, "reason": reason }),
        }
        .serialize(serializer)
    }
}

/// Choose a default writer from available read-only harnesses, preferring source then target.
pub fn plan_writer(source: &HandoffSource, limits: &Value, target_id: &str, target_display_name: &str, target_model: Option<&str>, target_limited: bool, harnesses: &[Value], include_web_only: bool) -> WriterPlan {
    if source.turns == 0 { return WriterPlan::Refusal { reason: "There is nothing in this chat to summarise yet.".into() }; }
    let usable: Vec<String> = writer_harnesses(harnesses, include_web_only).iter().filter_map(|harness| harness["id"].as_str().map(Into::into)).collect();
    let source_limited = handoff_limited(source, limits);
    let writer = default_writer(&source.harness_id, source.model.as_deref(), source_limited, target_id, target_model, target_limited, &usable);
    let Some(writer) = writer else {
        return WriterPlan::Refusal { reason: if source_limited && target_limited { format!("{} and {} have both reached a usage limit.", source.display_name, target_display_name) } else { "No harness is available to write the summary.".into() } };
    };
    let writer_name = harnesses.iter().find(|harness| harness["id"].as_str() == Some(&*writer.harness)).and_then(|harness| harness["displayName"].as_str()).unwrap_or(&writer.harness).into();
    let note = (source_limited && writer.harness != source.harness_id).then(|| format!("{} is limited. {} writes it.", source.display_name, writer_name));
    WriterPlan::Writer { writer_name, note, writer }
}

/// Whether the server answered definitely, so a later request needs a new idempotency key.
pub fn handoff_answered(status: i64, code: &str) -> bool { (400..500).contains(&status) && code != "request_in_progress" }

/// The new chat's opening notice from the result, including any model-written writer or fallback.
pub fn handoff_notice(done: &Value) -> String {
    let turns = done["turns"].as_f64().unwrap_or_default();
    let turn_words = format!("{turns} {}", if turns == 1.0 { "turn" } else { "turns" });
    let what = match done["how"].as_str().unwrap_or_default() {
        "copied" => format!("copied {turn_words}"),
        "written" => format!("summary of {turn_words} written by {}", done["writer"].as_str().unwrap_or("a model")),
        _ => format!("summary of {turn_words}"),
    };
    let model = done["model"].as_str().map(|model| format!(" · {model}")).unwrap_or_default();
    let fallback = done["fallback"].as_str().map(|fallback| format!(" · no written summary ({})", trim_end_reason(fallback))).unwrap_or_default();
    format!("Continued from {} · {what}{model}{fallback}", done["source"].as_str().unwrap_or_default())
}

fn trim_end_reason(text: &str) -> &str { text.trim_end_matches(|c: char| c == '.' || c.is_whitespace()) }

/// The line the chat that was left keeps.
pub fn handoff_where(target: &str) -> String { format!("Continued in {target}") }

/// The model name the catalog gives a model key, else the key itself, or no model.
pub fn handoff_model_name(model: Option<&str>, models: &[Value]) -> Option<String> {
    let model = model?;
    Some(models.iter().find(|candidate| candidate["key"].as_str() == Some(model)).and_then(|candidate| candidate["name"].as_str()).unwrap_or(model).into())
}

/// Words for a refused handoff, always ending with the source chat's actual state.
pub fn handoff_failure_text(target: &str, failure: &Value, running: bool) -> String {
    let code = failure["code"].as_str().unwrap_or_default();
    if code == "handoff_running" { return "A handoff of this chat is already in progress. This chat is unchanged.".into(); }
    if code == "handoff_stopped" { return format!("The handoff was stopped and no new chat was made. This chat is unchanged{}.", if running { ", but its run was already stopped" } else { "" }); }
    if code == "handoff_chat_gone" { return format!("The handoff to {target} went through, but its new chat has since been closed; find it in the session list. This chat is unchanged."); }
    if code == "message_too_long" { return format!("Your draft is too long to carry into {target}. Shorten it and try again. This chat is unchanged."); }
    let stopped = running && (failure["status"].as_i64().unwrap_or_default() >= 500 || code == "empty_handoff");
    let why = trim_end_reason(failure["message"].as_str().unwrap_or_default());
    format!("{target} could not start: {why}. This chat is unchanged{}.", if stopped { ", but its run was already stopped" } else { "" })
}

/// Milliseconds as minutes and zero-padded seconds.
pub fn elapsed_clock(ms: f64) -> String {
    let seconds = (ms / 1000.0).floor().max(0.0) as i64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// While a model writes, the only progress shown is elapsed time.
pub fn handoff_writing(ms: f64) -> String { format!("Writing the summary… {}", elapsed_clock(ms)) }
/// The target's name followed by elapsed summary-writing time.
pub fn handoff_writing_to(display_name: &str, ms: f64) -> String { format!("Handing off to {display_name}… writing the summary {}", elapsed_clock(ms)) }
/// A status line while handing off, with the target named where there is room.
pub fn handoff_busy_for(display_name: &str) -> String { format!("Handing off to {display_name}…") }
/// The written-summary row with the default writer and its model or default marker.
pub fn handoff_written_row(writer_name: &str, model_name: Option<&str>) -> String { format!("Send a summary · model writes it · {writer_name} / {}", model_name.unwrap_or("default model")) }
/// Route a handoff Stop calls (DELETE).
pub fn handoff_stop_path(chat_id: &str) -> String { format!("/api/chats/{chat_id}/handoff") }

/// The continue-on choice words, the same ones the web's shared continue-on.ts carries.
pub const CONTINUE_DESTINATION: &str = "Continue on…";
pub const CONTINUE_THIS_HARNESS: &str = "This computer";
/// The dialog for the chat's own harness, which can only go to another computer.
pub const CONTINUE_ELSEWHERE: &str = "Continue on another computer";
pub const CONTINUE_BUSY: &str = "Continuing on…";
pub const CONTINUE_GRANT_REASON: &str = "Continue on requires full control with agent access on the linked computer";
pub const BRING_BACK: &str = "Bring back";
pub const BRING_BACK_BUSY: &str = "Bringing back…";
/// The notice action a continued-on source chat carries (`NoticeAction`): its row offers "Bring back".
pub const BRING_BACK_ACTION: &str = "bring-back";

/// The picked harness cannot start on the chosen computer.
pub fn continue_harness_missing(harness: &str, computer: &str) -> String { format!("{harness} is not available on {computer}.") }

/// One linked computer the continue-on choice may offer, with why it cannot take the chat.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContinueDestination {
    pub id: String,
    pub name: String,
    /// None when the computer can take the chat; the reason in words when it cannot.
    pub blocked: Option<String>,
}

/// The linked computers the dialog offers, in server order, including why one cannot be picked.
/// The outbound grant (what that computer granted this one) decides; the inbound one never does.
pub fn continue_destinations(computers: &[awui_api::Computer]) -> Vec<ContinueDestination> {
    computers.iter().map(|computer| {
        let blocked = if computer.outbound_grant.level != awui_api::ComputerLevel::FullControl { Some(CONTINUE_GRANT_REASON.into()) }
            else if computer.state == awui_api::ComputerState::IdentityChanged { Some("Identity changed".into()) }
            else if computer.paused || computer.state == awui_api::ComputerState::Paused { Some("Paused".into()) }
            else if computer.state != awui_api::ComputerState::Online { Some("Offline".into()) }
            else { None };
        ContinueDestination { id: computer.id.clone(), name: crate::computers::shown_name(computer).to_string(), blocked }
    }).collect()
}

/// The continue route's request body: a copy goes whole, a writer makes it a summary, the draft rides as the first prompt.
pub fn continue_request_body(options: &Value, target_repo: &str, prompt: Option<&str>) -> Value {
    continue_request_body_for(options, target_repo, prompt, None)
}

/// The same body with the harness that runs the continued session there.
pub fn continue_request_body_for(options: &Value, target_repo: &str, prompt: Option<&str>, harness: Option<&str>) -> Value {
    let writer = options.get("writer").filter(|writer| !writer.is_null());
    let how = if writer.is_some() { "summary" } else { options["how"].as_str().unwrap_or("copy") };
    let mut body = json!({"how": how, "targetRepo": target_repo.trim()});
    if writer.is_none() && how == "copy" { body["whole"] = json!(true); }
    if let Some(harness) = harness.filter(|id| !id.is_empty()) { body["harness"] = json!(harness); }
    if let Some(writer) = writer { body["writer"] = writer.clone(); }
    if let Some(prompt) = prompt.filter(|p| !p.trim().is_empty()) { body["prompt"] = json!(prompt); }
    body
}

/// The words a brought-back ref reports: the ref, its size when known, and never a claim of a checkout.
pub fn brought_back_text(reference: &str, size: Option<u64>) -> String {
    // The web words the same line with toLocaleString("en-US"): comma-grouped thousands.
    let size = size.map(|n| { let digits = n.to_string(); let mut grouped = String::new(); for (at, ch) in digits.chars().enumerate() { if at > 0 && (digits.len() - at) % 3 == 0 { grouped.push(','); } grouped.push(ch); } format!(" ({grouped} bytes)") }).unwrap_or_default();
    format!("Brought back {reference}{size}. Your working tree and index are unchanged.")
}

/// Why Hand off is off: no session or nothing to carry; a draft alone can still go.
pub fn handoff_blocked(has_session: bool, turns: usize, has_draft: bool) -> Option<String> {
    if !has_session { return Some("This chat has no session to hand off yet.".into()); }
    if turns == 0 && !has_draft { return Some("There is nothing to hand off yet.".into()); }
    None
}

/// The shared choice words and status strings.
pub const HANDOFF_LABELS: [(&str, &str); 3] = [("copy", "Send it as it is"), ("summary", "Send it compacted"), ("written", "Have a model write it")];
/// The full hints beside each choice.
pub const HANDOFF_HINTS: [(&str, &str); 3] = [("copy", "Every turn goes over. Harnesses that cannot store past turns read it as one record."), ("summary", "The first and latest turns go over, the rest one line each."), ("written", "Slower. Uses tokens. The writer reads this chat.")];
/// Target menu notes.
pub const HANDOFF_NOTES: [(&str, &str); 2] = [("copy", "Sends it as it is"), ("summary", "Sends it compacted")];
/// Terminal-client hint column.
pub const HANDOFF_SHORT_HINTS: [(&str, &str); 2] = [("copy", "as it is"), ("summary", "compacted")];
/// Maximum model-written briefing size.
pub const BRIEFING_MAX_CHARS: usize = 32_000;
/// A summary shorter than this is a refusal, not a briefing.
pub const BRIEFING_MIN_CHARS: usize = 200;
/// Briefing headings the handoff skill and writer share.
pub const BRIEFING_HEADINGS: [&str; 6] = ["Goal", "Done", "Decisions", "Files", "Next steps", "Pitfalls"];
pub const HANDOFF_BUSY: &str = "Handing off…";
pub const HANDOFF_STOP: &str = "Stop";
pub const HANDOFF_STOPPING: &str = "Stopping…";
pub const HANDOFF_TOO_LATE: &str = "Too late to stop: the new chat is being made.";
pub const HANDOFF_WRITTEN_ROW: &str = "Send a summary · model writes it";
pub const HANDOFF_WRITTEN_CHOOSE: &str = "Send a summary · model writes it · choose…";

#[cfg(test)]
mod tests {
    use super::*;

    fn harness(id: &str, copy: bool) -> Value { json!({"id":id,"displayName":id,"available":true,"capabilities":{"supportsHandoff":copy,"supportsReadOnlyOpen":true,"webOnly":false}}) }
    fn source() -> HandoffSource { HandoffSource { chat_id: "c1".into(), harness_id: "pi".into(), display_name: "Pi".into(), model: Some("m/sonnet".into()), limited_accounts: vec![], turns: 3, has_session: true } }

    #[test]
    fn copies_only_when_declared() {
        assert!(can_copy(&harness("pi", true)));
        assert!(can_copy(&harness("other", false)));
        assert!(copies_natively(&harness("pi", true)));
        assert!(!copies_natively(&harness("other", false)));
        assert_eq!(how_for(&harness("pi", true)), "copy");
        assert_eq!(how_for(&harness("other", false)), "summary");
        assert!(how_allowed("summary", &harness("other", false)));
        assert!(how_allowed("copy", &harness("other", false)));
        assert_eq!(cannot_copy_reason("Claude Code"), "Claude Code cannot take past turns.");
        let choice = handoff_choice(&harness("pi", true));
        assert_eq!(choice.note.as_deref(), Some("Sends it as it is"));
        assert!(choice.blocked.is_none());
        let other = handoff_choice(&harness("other", false));
        assert_eq!(other.note.as_deref(), Some("Sends it compacted"));
        let blocked = handoff_choice(&json!({"available":false}));
        assert_eq!(blocked.blocked.as_deref(), Some("Not available"));
    }

    #[test]
    fn request_body_writer_always_means_summary() {
        assert_eq!(handoff_request_body("claude", &json!({"how":"copy"}), None), json!({"harness":"claude","how":"copy","whole":true}));
        assert_eq!(handoff_request_body("claude", &json!({"how":"summary","model":"m"}), Some("go")), json!({"harness":"claude","how":"summary","model":"m","prompt":"go"}));
        assert_eq!(handoff_request_body("claude", &json!({"how":"copy","writer":{}}), None), json!({"harness":"claude","how":"summary","writer":{}}));
        assert_eq!(handoff_request_body("claude", &json!({"how":"summary","writer":{"harness":"pi","model":"x"}}), None), json!({"harness":"claude","how":"summary","writer":{"harness":"pi","model":"x"}}));
        assert_eq!(handoff_request_body("claude", &json!({"how":"copy","model":""}), Some("")), json!({"harness":"claude","how":"copy","whole":true}));
    }

    #[test]
    fn defaults_moved_by_limits_and_availability() {
        let available = vec!["pi".into(), "claude".into()];
        assert_eq!(default_writer("pi", Some("sonnet"), false, "claude", Some("opus"), false, &available).unwrap().harness, "pi");
        assert_eq!(default_writer("pi", Some("sonnet"), true, "claude", Some("opus"), false, &available).unwrap().harness, "claude");
        assert_eq!(default_writer("pi", None, true, "claude", None, true, &available), None);
        assert_eq!(default_writer("pi", None, true, "claude", Some("opus"), false, &["pi".into()]), None);
    }

    #[test]
    fn a_source_is_read_once_and_limits_are_not_inferred_from_a_missing_report() {
        let chat = json!({"chatId":"c1","harnessId":"pi","sessionId":"pi:abc","config":{"model":"m/sonnet"},"limitedAccounts":["acct-1"],"items":[{"kind":"user"},{"kind":"user","command":true},{"kind":"assistant"}]});
        let source = handoff_source(&chat, &[harness("pi", false)]);
        assert_eq!(source.turns, 1);
        assert_eq!(source.display_name, "pi");
        assert!(source.has_session);
        assert!(handoff_limited(&source, &Value::Null));
        assert!(!handoff_limited(&HandoffSource { limited_accounts: vec![], ..source }, &json!({"accounts":[]})));
    }

    #[test]
    fn plans_writer_or_gives_a_reason() {
        let base = source();
        let harnesses = vec![harness("pi", false), harness("claude", false), json!({"id":"awui","displayName":"awui","available":true,"capabilities":{"supportsReadOnlyOpen":true,"webOnly":true}})];
        assert!(matches!(plan_writer(&base, &Value::Null, "claude", "Claude Code", None, false, &harnesses, true), WriterPlan::Writer { ref writer, .. } if writer.harness == "pi"));
        assert!(matches!(plan_writer(&HandoffSource { turns: 0, ..source() }, &Value::Null, "claude", "Claude Code", None, false, &harnesses, true), WriterPlan::Refusal { reason } if reason.contains("nothing")));
        assert!(matches!(plan_writer(&HandoffSource { limited_accounts: vec!["pi-acct".into()], ..source() }, &Value::Null, "claude", "Claude Code", None, true, &harnesses, true), WriterPlan::Refusal { reason } if reason.contains("both reached")));
        assert_eq!(limited_harness_names(&json!({"accounts":[{"limited":true,"source":"Pi"}]})), ["Pi"]);
    }

    #[test]
    fn notices_and_failure_text_preserve_source_and_writer() {
        assert_eq!(handoff_notice(&json!({"source":"Fake","how":"copied","turns":1,"model":"Fake Echo"})), "Continued from Fake · copied 1 turn · Fake Echo");
        assert_eq!(handoff_notice(&json!({"source":"Fake","how":"summary","turns":12})), "Continued from Fake · summary of 12 turns");
        assert_eq!(handoff_notice(&json!({"source":"Fake","how":"written","turns":12,"writer":"Claude Code","model":"Fake Echo"})), "Continued from Fake · summary of 12 turns written by Claude Code · Fake Echo");
        assert_eq!(handoff_notice(&json!({"source":"Fake","how":"summary","turns":3,"fallback":"Fake stopped to ask a question."})), "Continued from Fake · summary of 3 turns · no written summary (Fake stopped to ask a question)");
        assert_eq!(handoff_where("Fake B"), "Continued in Fake B");
        assert_eq!(handoff_model_name(Some("a/b"), &[json!({"key":"a/b","name":"B"})]).as_deref(), Some("B"));
        assert_eq!(handoff_model_name(Some("x/y"), &[]).as_deref(), Some("x/y"));
        assert_eq!(handoff_model_name(None, &[]), None);
        assert_eq!(handoff_failure_text("Fake B", &json!({"status":502,"code":"handoff_failed","message":"It could not start."}), true), "Fake B could not start: It could not start. This chat is unchanged, but its run was already stopped.");
        assert_eq!(handoff_failure_text("Fake B", &json!({"status":400,"code":"cannot_copy","message":"The target broke."}), true), "Fake B could not start: The target broke. This chat is unchanged.");
        assert_eq!(handoff_answered(409, "request_in_progress"), false);
        assert_eq!(handoff_answered(409, "handoff_running"), true);
        assert_eq!(handoff_answered(502, "handoff_failed"), false);
    }

    #[test]
    fn progress_and_blocks_follow_precise_rules() {
        assert_eq!(elapsed_clock(42_000.0), "0:42");
        assert_eq!(elapsed_clock(125_900.0), "2:05");
        assert_eq!(elapsed_clock(-1.0), "0:00");
        assert_eq!(handoff_writing(7000.0), "Writing the summary… 0:07");
        assert_eq!(handoff_writing_to("Claude Code", 42_000.0), "Handing off to Claude Code… writing the summary 0:42");
        assert_eq!(handoff_written_row("Pi", Some("sonnet")), "Send a summary · model writes it · Pi / sonnet");
        assert_eq!(handoff_written_row("Pi", None), "Send a summary · model writes it · Pi / default model");
        assert_eq!(handoff_stop_path("c1"), "/api/chats/c1/handoff");
        assert_eq!(handoff_blocked(false, 2, true).as_deref(), Some("This chat has no session to hand off yet."));
        assert_eq!(handoff_blocked(true, 0, false).as_deref(), Some("There is nothing to hand off yet."));
        assert_eq!(handoff_blocked(true, 0, true), None);
        assert_eq!(handoff_blocked(true, 2, false), None);
    }

    #[test]
    fn continue_destinations_follow_the_outbound_grant_only() {
        let grant = |level: &str| json!({"level": level, "folders": [], "harnesses": [], "ceiling": null, "maxTasks": null, "askFirst": false});
        let computer = |overrides: Value| -> awui_api::Computer {
            let mut base = json!({
                "id": "desk1234", "name": "Desk", "nickname": null, "state": "online", "paused": false, "createdAt": 0, "lastSeen": null,
                "grant": grant("see_sessions"),
                "outboundGrant": grant("full_control"),
            });
            if let Value::Object(extra) = overrides { for (key, value) in extra { base[key] = value; } }
            serde_json::from_value(base).expect("known computer")
        };
        assert_eq!(continue_destinations(&[computer(json!({}))]), vec![ContinueDestination { id: "desk1234".into(), name: "Desk".into(), blocked: None }]);
        // The inbound grant never enables; only the outbound one does.
        let inbound_only = computer(json!({"grant": {"level": "full_control", "folders": [], "harnesses": [], "ceiling": null, "maxTasks": null, "askFirst": false}, "outboundGrant": {"level": "see_sessions", "folders": [], "harnesses": [], "ceiling": null, "maxTasks": null, "askFirst": false}}));
        assert_eq!(continue_destinations(&[inbound_only])[0].blocked.as_deref(), Some(CONTINUE_GRANT_REASON));
        assert_eq!(continue_destinations(&[computer(json!({"state": "offline"}))])[0].blocked.as_deref(), Some("Offline"));
        assert_eq!(continue_destinations(&[computer(json!({"paused": true}))])[0].blocked.as_deref(), Some("Paused"));
        assert_eq!(continue_destinations(&[computer(json!({"state": "identity_changed"}))])[0].blocked.as_deref(), Some("Identity changed"));
        // A nickname is what the row says.
        assert_eq!(continue_destinations(&[computer(json!({"nickname": "Lap"}))])[0].name, "Lap");
    }

    #[test]
    fn continue_request_body_sends_a_copy_whole_or_a_summary_with_its_writer() {
        assert_eq!(continue_request_body(&json!({"how": "copy"}), "/home/you/project", None), json!({"how": "copy", "whole": true, "targetRepo": "/home/you/project"}));
        assert_eq!(continue_request_body(&json!({"how": "summary"}), " /repo ", Some("now finish it")), json!({"how": "summary", "targetRepo": "/repo", "prompt": "now finish it"}));
        assert_eq!(continue_request_body(&json!({"how": "copy", "writer": {"harness": "claude"}}), "/repo", None), json!({"how": "summary", "targetRepo": "/repo", "writer": {"harness": "claude"}}));
        assert_eq!(continue_request_body_for(&json!({"how": "copy"}), "/repo", None, Some("claude")), json!({"how": "copy", "whole": true, "targetRepo": "/repo", "harness": "claude"}));
        assert_eq!(continue_request_body_for(&json!({"how": "copy"}), "/repo", None, Some("")), json!({"how": "copy", "whole": true, "targetRepo": "/repo"}));
        assert_eq!(continue_request_body(&json!({"how": "summary"}), "/repo", Some("   ")), json!({"how": "summary", "targetRepo": "/repo"}));
        assert_eq!(brought_back_text("refs/remotes/link-desk/main", Some(2048)), "Brought back refs/remotes/link-desk/main (2,048 bytes). Your working tree and index are unchanged.");
        assert_eq!(brought_back_text("refs/remotes/link-desk/main", None), "Brought back refs/remotes/link-desk/main. Your working tree and index are unchanged.");
    }
}
