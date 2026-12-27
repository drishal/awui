//! What a past prompt can do: rerun it where the harness replaces prompts, otherwise branch from
//! before it, fork the chat, copy an answer or a turn, search every chat, and reload what the
//! server holds. Everything is a real server call through `awui-client`; the terminal never
//! rewrites a harness transcript, reads a session file, or clicks a clipboard of its own.
use awui_client::endpoints::{OutgoingImage, SendBody};
use awui_client::{Client, SessionSummary};
use awui_view::turns::Turn as SourceTurn;
use base64::Engine as _;
use serde_json::{json, Value};

use crate::app::App;

/// Which finished turn's text a copy takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyWhat {
    Answer,
    Turn,
}

/// One prompt as the server recorded it, with the images to send again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    /// The 1-based user-prompt number the rewind and fork routes take.
    pub through: u64,
    pub text: String,
    /// Opaque image ids with their MIME types; fetched only when a fallback branch must resend them.
    pub images: Vec<(String, String)>,
}

/// One session a server-side search matched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundChat {
    pub id: String,
    pub harness: String,
    pub workspace: String,
    pub live: Option<String>,
    pub title: String,
    /// The first matching transcript fragment, clipped to one line.
    pub snippet: String,
}

/// The project every server-backed lookup is scoped to.
pub fn workspace_id(app: &App) -> Option<String> {
    app.session
        .as_ref()
        .and_then(|session| session.value.pointer("/workspace/id").and_then(Value::as_str))
        .map(str::to_string)
        .or_else(|| app.workspace_id.clone())
}

/// The prompt numbered `through`, ignoring slash commands and work-only groups.
pub fn prompt(app: &App, through: u64) -> Option<Prompt> {
    let turn = app.folded.as_ref()?.source.iter().find(|turn| turn.through as u64 == through && turn.through > 0.0)?;
    prompt_of(turn)
}

/// The selected turn, while turns are being selected: every action below then means that turn.
fn chosen(app: &App) -> Option<&SourceTurn> {
    app.folded.as_ref()?.source.get(app.selected_turn).filter(|_| app.focus == crate::input::Focus::Turns)
}

/// The newest real prompt in the chat, or the selected turn's.
pub fn last_prompt(app: &App) -> Option<Prompt> {
    if app.focus == crate::input::Focus::Turns { return chosen(app).and_then(prompt_of); }
    app.folded.as_ref()?.source.iter().rev().find_map(prompt_of)
}

/// The newest turn that has both a prompt and a spoken answer; the copy and timing readers use it.
pub fn last_done(app: &App) -> Option<&SourceTurn> {
    if app.focus == crate::input::Focus::Turns { return chosen(app).filter(|turn| turn.answer.as_ref().is_some_and(|answer| !answer.text.is_empty())); }
    app.folded
        .as_ref()?
        .source
        .iter()
        .rev()
        .find(|turn| turn.prompt.is_some() && turn.answer.as_ref().is_some_and(|answer| !answer.text.is_empty()))
}

fn prompt_of(turn: &SourceTurn) -> Option<Prompt> {
    if turn.through <= 0.0 {
        return None;
    }
    let prompt = turn.prompt.as_ref().filter(|prompt| prompt.command != Some(true))?;
    let images = prompt.images.as_deref().unwrap_or_default().iter().map(|image| (image.id.clone(), image.mime_type.clone())).collect();
    Some(Prompt { through: turn.through as u64, text: prompt.text.clone(), images })
}

/// Whether the chat can rerun a prompt at all, and why it cannot; one wording for the palette and a key.
pub fn branch_reason(app: &App, through: u64) -> Option<String> {
    let session = app.session.as_ref()?;
    let working = app.folded.as_ref().is_some_and(|folded| folded.working);
    if working {
        return Some("Wait until the agent is idle".into());
    }
    let rewrite = session.capability("supportsRewind");
    let fork = session.capability("supportsFork");
    if rewrite || through == 1 || fork {
        None
    } else {
        Some("This harness cannot replace or branch from that message".into())
    }
}

/// Rerun prompt `prompt` with `text`: replaced in place where the harness can, else a branch from
/// before it (a fork, or a fresh chat for the first prompt) that keeps the model and thinking level.
pub fn rerun(app: &mut App, prompt: &Prompt, text: &str) -> Result<String, String> {
    let (chat_id, rewrite, model, thinking, selects_model, selects_thinking, harness, workspace) = {
        let session = app.session.as_ref().ok_or("Open a chat first.")?;
        let config = session.value.get("config").cloned().unwrap_or_default();
        (
            session.chat_id.clone(),
            session.capability("supportsRewind"),
            config.get("model").and_then(Value::as_str).map(str::to_string),
            config.get("thinkingLevel").and_then(Value::as_str).map(str::to_string),
            session.capability("supportsModelSelection"),
            session.capability("supportsThinkingLevel"),
            session.value.get("harnessId").and_then(Value::as_str).unwrap_or_default().to_string(),
            workspace_id(app).ok_or("The chat names no project.")?,
        )
    };
    let client = app.session.as_ref().map(|session| session.chat_client()).ok_or("Open a chat first.")?;
    let images = images_for(&client, prompt);
    if rewrite {
        let outgoing = images.iter().map(|image| json!({"mimeType": image.mime_type, "data": image.data})).collect::<Vec<_>>();
        client.rewind(&chat_id, prompt.through, text, &outgoing).map_err(|error| format!("Could not replace the message: {error}"))?;
        app.recompute(true);
        return Ok(format!("Replaced message {}", prompt.through));
    }
    let next = if prompt.through > 1 {
        client.fork_chat(&chat_id, prompt.through - 1).map_err(|error| format!("Could not branch from before the message: {error}"))?
    } else {
        client.create_chat(&harness, &workspace).map_err(|error| format!("Could not start the branch: {error}"))?
    };
    // The server may hand a branch a default model; keep what the person was using when it is offered.
    let mut patch = serde_json::Map::new();
    if let Some(model) = model.filter(|model| selects_model && next.config.model.as_deref() != Some(model.as_str()) && next.config.models.iter().any(|choice| &choice.key == model)) {
        patch.insert("model".into(), Value::String(model));
    }
    if let Some(thinking) = thinking.filter(|thinking| selects_thinking && next.config.thinking_level.as_deref() != Some(thinking.as_str())) {
        patch.insert("thinkingLevel".into(), Value::String(thinking));
    }
    if !patch.is_empty() {
        let _ = client.patch_config(&next.chat_id, &Value::Object(patch));
    }
    let session = awui_view::session::Session::open(&app.base, &next.chat_id).map_err(|error| format!("The branch opened but could not be followed: {error}"))?;
    app.set_session_in_tab(session, false);
    app.client
        .send_message_body(&next.chat_id, &SendBody { text, mode: "normal", images: &images, attachments: &[], compact_first: false }, None)
        .map_err(|error| format!("The branch is open, but the message did not send: {error}"))?;
    Ok(if prompt.through > 1 { format!("Branched from before message {}", prompt.through) } else { "Started a branch from the first message".into() })
}

/// A new session holding this chat through prompt `through`, opened in a tab of its own. The chat it
/// came from is never touched.
pub fn fork(app: &mut App, through: u64) -> Result<String, String> {
    let (chat_id, client) = {
        let session = app.session.as_ref().ok_or("Open a chat first.")?;
        if !session.capability("supportsFork") {
            return Err("This chat cannot fork".into());
        }
        (session.chat_id.clone(), session.chat_client())
    };
    let snapshot = client.fork_chat(&chat_id, through).map_err(|error| format!("Could not fork the chat: {error}"))?;
    let session = awui_view::session::Session::open(&app.base, &snapshot.chat_id).map_err(|error| format!("The fork was made but could not be followed: {error}"))?;
    app.set_session_in_tab(session, true);
    Ok(format!("Forked through message {through} into a new tab"))
}

/// The text a copy command takes, and the words the notice uses.
pub fn copy(app: &App, what: CopyWhat) -> Result<(String, String), String> {
    let turn = last_done(app).ok_or("No finished turn to copy")?;
    let workspace = app.session.as_ref().and_then(|session| session.value.pointer("/workspace/path").and_then(Value::as_str)).unwrap_or_default();
    match what {
        CopyWhat::Answer => {
            let answer = turn.answer.as_ref().map(|answer| answer.text.clone()).filter(|text| !text.is_empty()).ok_or("The last turn has no answer to copy")?;
            Ok(("Answer".into(), answer))
        }
        CopyWhat::Turn => Ok(("Turn".into(), awui_view::turn_markdown::turn_markdown(turn, workspace))),
    }
}

/// The OSC 52 escape a terminal copies from. ST (`ESC \\`) is the form every OSC 52 implementation reads.
pub fn osc52(text: &str) -> String {
    format!("\x1b]52;c;{}\x1b\\", base64::engine::general_purpose::STANDARD.encode(text.as_bytes()))
}

/// Write one control sequence beside the alternate screen; the next frame repaints the cells.
pub fn emit(sequence: &str) {
    use std::io::Write as _;
    let mut out = std::io::stdout();
    let _ = out.write_all(sequence.as_bytes());
    let _ = out.flush();
}

/// Sessions whose transcripts hold `query`, with the server's own hit snippets.
pub fn search_chats(app: &App, query: &str) -> Result<(Vec<FoundChat>, usize, usize), String> {
    let report = app.client.search_sessions(query, None).map_err(|error| error.to_string())?;
    let names = report.workspaces.iter().map(|workspace| (workspace.id.clone(), workspace.name.clone())).collect::<std::collections::HashMap<_, _>>();
    let mut found = Vec::new();
    for result in &report.results {
        let summary: Option<SessionSummary> = serde_json::from_value(result.session.clone()).ok();
        let id = summary.as_ref().map(|summary| summary.id.clone()).unwrap_or_else(|| result.session.get("id").and_then(Value::as_str).unwrap_or_default().to_string());
        if id.is_empty() {
            continue;
        }
        let harness = summary.as_ref().map(|summary| summary.harness_id.clone()).unwrap_or_else(|| result.session.get("harnessId").and_then(Value::as_str).unwrap_or_default().to_string());
        let mut workspace = summary.as_ref().and_then(|summary| summary.workspace_id.clone()).unwrap_or_default();
        if workspace.is_empty() {
            workspace = result.session.get("workspaceId").and_then(Value::as_str).unwrap_or_default().to_string();
        }
        let title = summary.as_ref().map(|summary| summary.title.clone()).filter(|title| !title.is_empty()).unwrap_or_else(|| result.session.get("title").and_then(Value::as_str).unwrap_or("Untitled").to_string());
        let snippet = result.hits.first().map(|hit| hit.snippet.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
        let snippet = if snippet.is_empty() { names.get(&workspace).cloned().unwrap_or_default() } else { snippet };
        let live = summary.as_ref().and_then(|summary| summary.live_chat_id.clone());
        found.push(FoundChat { id, harness, workspace, live, title, snippet });
    }
    Ok((found, report.scanned, report.total))
}

/// Open a search hit through the same resume route the sidebar uses.
pub fn open_found(app: &mut App, chat: &FoundChat) -> Result<(), String> {
    if chat.workspace.is_empty() {
        return Err("That chat names no project, so it cannot be resumed here.".into());
    }
    app.open_external(&chat.harness, &chat.workspace, &chat.id, chat.live.as_deref())
}

/// Re-read the session list and this chat's snapshot: the palette's Refresh, and the reverse of a
/// stale sidebar after the browser, a routine, or another terminal changed something.
pub fn refresh(app: &mut App) -> Result<String, String> {
    let overview = app.client.sessions().map_err(|error| format!("Could not read the session list: {error}"))?;
    app.overview = overview;
    let rows = crate::sidebar::rows(app);
    app.set_rows(rows);
    app.selected = awui_view::sidebar_nav::sidebar_selected_index(&app.rows, app.selected_session.as_deref());
    if let Some(session) = &mut app.session {
        let snapshot = session.chat_client().get_chat(&session.chat_id).map_err(|error| format!("Could not re-read the chat: {error}"))?;
        session.replace(serde_json::to_value(&snapshot).map_err(|error| error.to_string())?);
    }
    app.recompute(true);
    app.remember_selection();
    Ok("Refreshed the chat and the session list".into())
}

/// Ask the chat's harness to re-read its models. The acknowledgement is immediate; the refreshed
/// catalogue normally arrives as a config event, so the snapshot's config is read again here too.
pub fn refresh_models(app: &mut App) -> Result<String, String> {
    let (chat_id, client) = {
        let session = app.session.as_ref().ok_or("Open a chat first.")?;
        (session.chat_id.clone(), session.chat_client())
    };
    client.refresh_chat_models(&chat_id).map_err(|error| format!("Could not refresh models: {error}"))?;
    if let Ok(snapshot) = client.get_chat(&chat_id) {
        if let Ok(config) = serde_json::to_value(&snapshot.config) {
            if let Some(session) = &mut app.session {
                session.value["config"] = config;
            }
        }
    }
    app.recompute(true);
    Ok("Asked the harness to re-read its models".into())
}

/// Fetch a prompt's images as the send body's arrays. A missing image is skipped: the prompt still
/// reruns, and the server never learns an id it cannot read.
fn images_for(client: &Client, prompt: &Prompt) -> Vec<OutgoingImage> {
    let mut images = Vec::new();
    for (id, mime_type) in &prompt.images {
        let Ok(bytes) = client.image(id) else { continue };
        images.push(OutgoingImage { mime_type: mime_type.clone(), data: base64::engine::general_purpose::STANDARD.encode(bytes) });
    }
    images
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn value() -> Value {
        json!({
            "chatId": "recorded", "harnessId": "fake", "status": "idle",
            "title": "One", "workspace": {"id": "project", "name": "Project", "path": "/tmp/project"},
            "items": [
                {"kind":"user","id":"u1","text":"first prompt","at":1},
                {"kind":"assistant","id":"a1","text":"first answer","thinking":"","streaming":false,"at":2,"endedAt":3},
                {"kind":"user","id":"u2","text":"second prompt","at":4},
                {"kind":"assistant","id":"a2","text":"second answer","thinking":"","streaming":false,"at":5,"endedAt":6}
            ],
            "config": {"model":"fake/echo","thinkingLevel":"low","models":[{"key":"fake/echo","provider":"fake","id":"echo","name":"Echo"}],"thinkingLevels":["low","high"],"permissionModes":[]},
            "capabilities": {"supportsRewind": true, "supportsFork": true, "supportsModelSelection": true, "supportsThinkingLevel": true}
        })
    }

    #[test]
    fn prompts_are_numbered_the_way_the_rewind_route_counts() {
        let app = App::recorded_snapshot(value());
        assert_eq!(last_prompt(&app).unwrap().through, 2);
        assert_eq!(prompt(&app, 1).unwrap().text, "first prompt");
        assert!(prompt(&app, 0).is_none());
        assert_eq!(copy(&app, CopyWhat::Answer).unwrap().1, "second answer");
        let markdown = copy(&app, CopyWhat::Turn).unwrap().1;
        assert!(markdown.contains("## Prompt") && markdown.contains("second prompt") && markdown.contains("## Answer"), "{markdown}");
    }

    #[test]
    fn osc52_is_the_standard_clipboard_sequence() {
        let sequence = osc52("hi");
        assert_eq!(sequence, "\u{1b}]52;c;aGk=\u{1b}\\");
        assert_eq!(base64::engine::general_purpose::STANDARD.decode("aGk=").unwrap(), b"hi");
    }
}
