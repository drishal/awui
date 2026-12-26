//! A delegated run's own transcript, in the sheet the web opens from a run row
//! (`Subagents.tsx` `TranscriptPanel`): its head with status, name, model and
//! facts, and the items its harness recorded, refreshed while it runs. The same
//! sheet reads what came before the compaction a chat starts at. The fetch goes through `awui-client` on one worker thread, like every other read here;
//! nothing reads a harness file directly.

use std::sync::mpsc::Receiver;
use std::time::Duration;

use awui_view::model::Turn;
use awui_view::subagent_words::{RunStatus, RunView, meta, named_run};
use rune::{Color, El, Transition, col, el, row, text};
use serde_json::Value;

use crate::theme::{self, Theme};
use crate::ui::{icon, icon_button, icons};
use crate::State;

/// The web's refresh cadence while a run is live.
const REFRESH_S: f64 = 2.0;

/// One open transcript sheet: which run, what it last said, and when it was read.
pub struct Panel {
    pub chat_id: String,
    pub tool_id: String,
    pub run_id: String,
    /// The run's name when it has one (web: the title is the name, else the agent).
    pub title: String,
    pub agent: String,
    pub model: Option<String>,
    pub status: RunStatus,
    pub facts: Vec<String>,
    pub turns: Vec<Turn>,
    pub error: Option<String>,
    pub loading: bool,
    pub fetched_at: f64,
    /// The chat's own conversation from before its compaction, not a run's: no tool and no run stand behind it.
    pub earlier: bool,
    /// The server left out the oldest part.
    pub truncated: bool,
    /// Which of find's places in it is current, and where in that body it stands (`find_earlier.rs`).
    pub at: Option<usize>,
    pub spot: Option<(usize, usize)>,
}

impl Panel {
    fn live(&self) -> bool {
        matches!(self.status, RunStatus::Running | RunStatus::Pending)
    }

    fn matches(&self, chat: &str, tool: &str, run: &str) -> bool {
        self.chat_id == chat && self.tool_id == tool && self.run_id == run
    }
}

pub type Reply = (String, String, String, Result<Value, String>);

/// Open the sheet for one run and ask for its transcript.
pub fn open(s: &mut State, tool_id: &str, run: &RunView) {
    let Some(chat_id) = s.session.as_ref().map(|session| session.chat_id.clone()) else { return };
    s.agent_panel = Some(Panel {
        chat_id: chat_id.clone(),
        tool_id: tool_id.to_string(),
        run_id: run.id.clone(),
        title: if named_run(&run.id) { run.id.clone() } else { run.agent.clone() },
        agent: run.agent.clone(),
        model: run.model.clone(),
        status: run.status,
        facts: meta(run),
        turns: Vec::new(),
        error: None,
        loading: true,
        fetched_at: s.now,
        earlier: false,
        truncated: false,
        at: None,
        spot: None,
    });
    kick(s, &chat_id, tool_id, &run.id);
}

/// Open the sheet on what the session holds from before the compaction this chat starts at.
pub fn open_earlier(s: &mut State) {
    let Some(chat_id) = s.session.as_ref().map(|session| session.chat_id.clone()) else { return };
    s.agent_panel = Some(earlier_panel(&chat_id, s.now));
    kick(s, &chat_id, "", "");
}

pub(crate) fn earlier_panel(chat_id: &str, now: f64) -> Panel {
    Panel {
        chat_id: chat_id.to_string(),
        tool_id: String::new(),
        run_id: String::new(),
        title: "Earlier conversation".into(),
        agent: String::new(),
        model: None,
        status: RunStatus::Done,
        facts: vec!["Before the compaction, for reading only".into()],
        turns: Vec::new(),
        error: None,
        loading: true,
        fetched_at: now,
        earlier: true,
        truncated: false,
        at: None,
        spot: None,
    }
}

/// The answer's items as turns. A session's items are numbered from its start, so an earlier one can carry the id
/// of one on the page behind, and folding it here would fold that one: they take a name of their own.
pub(crate) fn turns_of(value: &Value, live: bool, earlier: bool) -> Vec<Turn> {
    let mut items = value.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
    if earlier {
        for item in items.iter_mut().filter(|item| item["kind"] != "tool") {
            if let Some(id) = item["id"].as_str().map(|id| format!("earlier-{id}")) { item["id"] = id.into(); }
        }
    }
    awui_view::fold::fold(&serde_json::json!({"items": items, "status": if live { "running" } else { "idle" }})).turns
}

fn kick(s: &mut State, chat_id: &str, tool_id: &str, run_id: &str) {
    let Some(client) = crate::metadata_client(s) else {
        if let Some(panel) = &mut s.agent_panel {
            panel.loading = false;
            panel.error = Some("No server connection.".into());
        }
        return;
    };
    let (tx, rx) = std::sync::mpsc::channel();
    s.agent_panel_rx = Some(rx);
    let earlier = s.agent_panel.as_ref().is_some_and(|panel| panel.earlier);
    let (chat, tool, run) = (chat_id.to_string(), tool_id.to_string(), run_id.to_string());
    std::thread::spawn(move || {
        let reply = if earlier { client.earlier_conversation(&chat) } else { client.agent_transcript(&chat, &tool, &run) }.map_err(|error| error.to_string());
        let _ = tx.send((chat, tool, run, reply));
    });
}

/// Receive a landed transcript, and re-ask every 2 s while the run is live.
pub fn poll(s: &mut State, tx: &mut rune::Tx) -> bool {
    let mut changed = false;
    if let Some(rx) = &s.agent_panel_rx {
        match rx.try_recv() {
            Ok((chat, tool, run, Ok(value))) => {
                s.agent_panel_rx = None;
                if let Some(panel) = &mut s.agent_panel {
                    if panel.matches(&chat, &tool, &run) {
                        panel.loading = false;
                        panel.error = None;
                        panel.fetched_at = s.now;
                        panel.truncated = value["truncated"] == true;
                        panel.turns = turns_of(&value, panel.live(), panel.earlier);
                        changed = true;
                    }
                }
            }
            Ok((chat, tool, run, Err(error))) => {
                s.agent_panel_rx = None;
                if let Some(panel) = &mut s.agent_panel {
                    if panel.matches(&chat, &tool, &run) {
                        panel.loading = false;
                        panel.error = Some(error);
                        panel.fetched_at = s.now;
                        changed = true;
                    }
                }
            }
            Err(_) => {
                s.agent_panel_rx = None;
                if let Some(panel) = &mut s.agent_panel { panel.loading = false; }
            }
        }
    }
    if s.agent_panel_rx.is_some() {
        tx.wake_after(Duration::from_millis(16));
    }
    // Still running: refresh on the web's cadence, so the sheet follows the run.
    if s.agent_panel_rx.is_none() {
        if let Some(panel) = &s.agent_panel {
            if panel.live() && s.now - panel.fetched_at >= REFRESH_S {
                let (chat, tool, run) = (panel.chat_id.clone(), panel.tool_id.clone(), panel.run_id.clone());
                if let Some(panel) = &mut s.agent_panel { panel.loading = true; }
                kick(s, &chat, &tool, &run);
                changed = true;
            }
        }
    }
    changed
}

/// Escape closes the sheet, wherever focus sits.
pub fn key(s: &mut State, key: &rune::Key) -> bool {
    if s.agent_panel.is_some() && *key == rune::Key::Escape {
        close(s);
        true
    } else {
        false
    }
}

fn close(s: &mut State) {
    s.agent_panel = None;
    s.agent_panel_rx = None;
}

fn status_mark(t: &Theme, status: RunStatus) -> El {
    let (glyph, ink) = match status {
        RunStatus::Running => (icons::RAYS, t.accent),
        RunStatus::Done => (icons::CHECK, t.ok),
        RunStatus::Pending => (icons::CIRCLE, t.muted),
        RunStatus::Failed => (icons::X, t.danger),
        RunStatus::Stopped => (icons::X, t.warn),
    };
    el().key("run-panel-status").size(15.0, 15.0).center().child(icon("run-panel-glyph", glyph, 15.0, ink))
}

/// The sheet: a scrim over the window and the panel at its right edge, `min(col, window)` wide.
pub fn dialog(s: &State, window: (f32, f32)) -> Option<El> {
    let panel = s.agent_panel.as_ref()?;
    let t = &s.theme;
    let width = window.0.min(620.0).max(280.0);
    let mut head = row().key("run-panel-head").w_full().px(16.0).py(14.0).gap(10.0).center_y()
        .child(if panel.earlier {
            el().key("run-panel-status").size(15.0, 15.0).center().child(icon("run-panel-glyph", icons::ARCHIVE, 15.0, t.text_2))
        } else {
            status_mark(t, panel.status)
        });
    let mut subtitle = Vec::new();
    if named_run(&panel.run_id) && panel.agent != panel.run_id {
        subtitle.push(panel.agent.clone());
    }
    if let Some(model) = &panel.model {
        subtitle.push(model.clone());
    }
    subtitle.extend(panel.facts.iter().cloned());
    let mut title_col = col().key("run-panel-title").grow(1.0).min_w(0.0).gap(1.0)
        .child(text(panel.title.clone()).font(rune::TextStyle::new(16.0, 600.0).lh(21.0)).color(t.text).truncate());
    if !subtitle.is_empty() {
        title_col = title_col.child(text(subtitle.join(" · ")).key("run-panel-facts").font(theme::small()).color(t.muted).truncate());
    }
    head = head.child(title_col).children(crate::find_earlier::steps(s))
        .child(icon_button("run-panel-close", icons::X, "Close", t.muted, t).on_press(|s: &mut State| close(s)));
    let mut body = col().key("run-panel-body").w_full().grow(1.0).min_h(0.0).scroll(rune::ScrollSpec { stick_bottom: false }).px(18.0).pt(14.0).pb(32.0).gap(4.0);
    if panel.loading && panel.turns.is_empty() && panel.error.is_none() {
        body = body.child(text("Loading the transcript…").key("run-panel-loading").font(theme::small()).color(t.muted));
    }
    if let Some(error) = &panel.error {
        body = body.child(text(error.clone()).key("run-panel-error").font(theme::small()).color(t.danger).wrap());
    }
    if panel.turns.is_empty() && panel.error.is_none() && !panel.loading {
        let words = if panel.earlier { "The session holds nothing from before the compaction." } else if panel.live() { "Nothing recorded yet." } else { "This run left no transcript." };
        body = body.child(text(words).key("run-panel-empty").font(theme::small()).color(t.muted));
    }
    if panel.truncated {
        body = body.child(text("Only the newest part is shown.").key("run-panel-truncated").font(theme::small()).color(t.muted));
    }
    // An earlier conversation can be hundreds of turns: only the ones in view are built.
    if !panel.turns.is_empty() {
        body = body.child(col().key("run-panel-turns").w_full().gap(4.0).growth(rune::GrowthSpec::default())
            .virtual_rows(panel.turns.len(), 160.0,
                |_: &State, i| format!("run-panel-row-{i}").into(),
                |s: &State, i| s.agent_panel.as_ref().and_then(|panel| Some(crate::chat_ui::panel_turn(s, panel.turns.get(i)?, i, if panel.earlier { "YOU" } else { "BRIEF" }))).unwrap_or_else(el))
            .virtual_rows_version(0));
    }
    if panel.live() && !panel.turns.is_empty() {
        body = body.child(
            row().key("run-panel-live").gap(6.0).center_y().mt(10.0)
                .child(el().size(12.0, 12.0).center().child(icon("run-panel-live-glyph", icons::RAYS, 12.0, t.accent)))
                .child(text("Still running — refreshing").font(theme::small()).color(t.muted)),
        );
    }
    // A right-edge sheet (subagents.css's `.run-panel-sheet`): it slides 40 px in from its edge over 0.26 s
    // eased out (`panel-in`), and leaves the same 40 px on CSS `ease-in` over 0.18 s (`is-closing`), retained and
    // inert through its exit like every other dialog; its backdrop fades in over 0.2 s and out over 0.18 s on `ease`.
    let sheet = col().key("run-panel-sheet").w(width).h_full().fill(t.bg).border(1.0, t.hairline_strong())
        .transition(Transition::offset(40.0, 0.0).combined(Transition::opacity()))
        .transition_motion(rune::Curve::tween(0.26, theme::EASE_OUT), rune::Curve::tween(0.18, rune::Easing::EASE_IN))
        .child(head)
        .child(el().key("run-panel-rule").w_full().h(1.0).fill(t.hairline()))
        .child(body);
    let scrim = row().key("run-panel-scrim").absolute(0.0, 0.0).w(window.0).h(window.1).justify_end()
        .role("dialog")
        .label(if panel.earlier { panel.title.clone() } else { format!("Transcript of {}", panel.run_id) })
        .modal(false, |s: &mut State| close(s))
        .on_press(|s: &mut State| close(s))
        .child(sheet);
    let leave = (Transition::offset(40.0, 0.0).combined(Transition::opacity()), rune::Curve::tween(0.18, rune::Easing::EASE_IN));
    let fade = (rune::Curve::tween(0.2, rune::Easing::EASE), rune::Curve::tween(0.18, rune::Easing::EASE));
    Some(crate::dialog::modal_as(scrim, "run-panel", window, Color::BLACK.alpha(0.35), 0.0, leave, fade))
}

/// The reply channel a panel fetch rides (held on `State`).
pub type Rx = Receiver<Reply>;
