//! The work-pane side chat: a second live Session, not an alias of the main chat.
//! Its state is folded from that session alone. The work-pane's shared width and resizer apply unchanged.
use rune::{El, GrowthSpec, LoopSpec, TextEdit, TextStyle, Transition, col, el, row, text};
use rune_kit::*;
use serde_json::Value;
use crate::theme::{self, Theme};
use crate::ui::{hairline, icon, icon_button, icons};
use crate::{State, session};
use awui_view::model::Request;
use awui_view::side::SidePick;

/// The form that starts a side chat: the question, and who answers it (the web's `SideThreadDialog`).
#[derive(Default)]
pub(crate) struct Question {
    pub open: bool,
    /// The turn it is about; none is the conversation as it stands.
    pub turn: Option<u64>,
    pub text: TextEdit,
    pub busy: bool,
    pub error: Option<String>,
    /// The parent as it was when the form opened: a change in the chat behind it must not turn an untouched form into a pick.
    parent: SidePick,
    pub pick: SidePick,
    /// What the picked harness offers.
    pub catalog: awui_client::ModelCatalog,
    /// Only the newest read of a harness's list may land.
    seq: u64,
    loading: bool,
    /// The request the form waits for: an earlier one that still answers must not end this wait.
    pub asked: u64,
    /// Whether the server takes a pick at all; an older one gets no pickers, never a pick it would drop.
    picks: bool,
    /// The open chip menu: "agent" or "effort" (the model picker is `State.picker`'s own).
    pub menu: Option<&'static str>,
    effort_stop: usize,
}

impl Question {
    /// The part of the pick the request carries.
    pub fn changed(&self) -> serde_json::Map<String, Value> { awui_view::side::pick_body(&self.parent, &self.pick) }
}

/// What the form reads off the UI thread.
pub(crate) enum FormReply {
    /// The harnesses as they are now, and whether this server takes a pick.
    Harnesses { seq: u64, result: Result<awui_client::Bootstrap, String> },
    Models { seq: u64, result: Result<awui_client::ModelCatalog, String> },
}
#[derive(Default)]
pub(crate) struct SideState {
    pub open: bool,
    pub session: Option<session::Session>,
    /// The second session's own fold state; never an alias of `State.turns`.
    /// Offline snapshots are explicitly fixtures; this is never a second live Session.
    pub recording_title: String,
    pub turns: Vec<awui_view::model::Turn>,
    pub source: Vec<awui_view::turns::Turn>,
    items: Vec<awui_view::turns::ChatItem>,
    cache: awui_view::fold::FoldCache,
    pub requests: Vec<Request>,
    pub working: bool,
    /// Disclosure keys owned by this pane, never `State.open`.
    pub tool_open: std::collections::HashSet<String>,
    pub process_open: std::collections::HashSet<String>,
    pub picker: TextEdit,
    pub draft: TextEdit,
    pub opening: Option<String>,
    pub error: Option<String>,
    /// The parent (`session_key`) whose side chat this is; none for an ordinary chat beside.
    pub parent: Option<String>,
    /// The side chat being opened, by its durable id: its tab is the chosen one before it is here, and when it failed.
    pub target: Option<String>,
    /// Open side chats by parent, for as long as the window lives.
    pub tabs: std::collections::HashMap<String, awui_view::side::SideTabs>,
    /// Unsent words by chat (`session_key`), for the chats beside that are not on screen.
    pub drafts: std::collections::HashMap<String, TextEdit>,
    /// The "All side chats" menu.
    pub menu: bool,
    pub discard: crate::side_tabs_ui::Discard,
}

/// What a chat's draft and tabs are kept by: a side chat's own durable id, else its native session, else (nothing said yet) its live id.
pub(crate) fn session_key(snapshot: &Value) -> String {
    [&snapshot["side"]["id"], &snapshot["sessionId"], &snapshot["chatId"]].into_iter().find_map(Value::as_str).unwrap_or_default().to_string()
}

impl SideState {
    /// Fold a recorded second chat without opening a network stream; used by visual fixtures.
    pub fn record(&mut self, json: &serde_json::Value) {
        let folded = awui_view::fold::fold(json);
        self.recording_title = json["title"].as_str().unwrap_or("Beside").into();
        self.turns = folded.turns;
        self.source = folded.source;
        self.requests = folded.requests;
        self.working = folded.working;
        self.cache = folded.cache;
    }
    /// Show a chat a worker opened and folded.
    pub fn adopt(&mut self, (session, page): crate::chat_page::Opened) {
        self.leave();
        self.draft = self.drafts.remove(&session_key(&session.value)).unwrap_or_default();
        self.target = None;
        self.session = Some(session);
        let kept = page.into_kept();
        (self.turns, self.source, self.items, self.cache) = (kept.turns, kept.source, kept.items, kept.cache);
        self.fold();
    }
    /// Read what changed since the last fold, as the main chat does.
    pub fn fold(&mut self) {
        let Some(session) = self.session.as_mut() else { return };
        let from = session.take_changed();
        let kept = awui_view::fold::Kept { turns: std::mem::take(&mut self.turns), source: std::mem::take(&mut self.source), items: std::mem::take(&mut self.items), cache: std::mem::take(&mut self.cache) };
        let folded = awui_view::fold::refold(kept, &session.value, from);
        self.items = folded.items;
        self.cache = folded.cache;
        self.recording_title.clear();
        self.turns = folded.turns;
        self.source = folded.source;
        self.requests = folded.requests;
        self.working = folded.working;
    }
    pub fn has_chat(&self) -> bool { self.session.is_some() || !self.recording_title.is_empty() }
    /// Let go of the chat shown, keeping its unsent words for when it is opened again.
    pub fn leave(&mut self) {
        // Drops this pane's stream handle, not the parent's. The session file stays on the server.
        let draft = std::mem::take(&mut self.draft);
        if let Some(session) = self.session.as_ref().filter(|_| !draft.text.trim().is_empty()) { self.drafts.insert(session_key(&session.value), draft); }
        *self = Self {
            open: self.open, opening: self.opening.take(), picker: std::mem::take(&mut self.picker), parent: self.parent.take(), target: self.target.take(),
            tabs: std::mem::take(&mut self.tabs), drafts: std::mem::take(&mut self.drafts), ..Default::default()
        };
    }
    pub fn close(&mut self) {
        self.leave();
        *self = Self { tabs: std::mem::take(&mut self.tabs), drafts: std::mem::take(&mut self.drafts), ..Default::default() };
    }
}

pub(crate) fn pick(s: &mut State, i: usize) {
    let Some(session) = sessions(s).get(i).cloned() else { return };
    open_session(s, &session);
}

/// Open one named session beside the main chat (the row menu's "Open beside", the web's `beside(s)`):
/// the pane opens on it directly, without the picker's search list in between.
pub(crate) fn open_beside_session(s: &mut State, session: &awui_view::session_groups::ProjectSession) {
    if s.session.is_none() { return; }
    show(s);
    open_session(s, session);
}

/// Give the slot beside the chat to the side pane: a file or the context panel holding it would leave the chat opened out of sight.
pub(crate) fn show(s: &mut State) {
    s.side.open = true;
    s.close_file();
    s.ctx_selected = false;
}

fn open_session(s: &mut State, session: &awui_view::session_groups::ProjectSession) {
    let Some(main) = s.session.as_ref() else { return };
    let session = session.clone();
    s.ops.bump(crate::r2::Destination::Side);
    let expected = s.ops.expected[crate::r2::Destination::Side as usize];
    s.side.leave();
    (s.side.parent, s.side.target) = (None, None);
    s.side.opening = Some(session.title.clone());
    let base = main.base.clone();
    s.ops.spawn(move |out| {
        let result = match session.live_chat_id.as_deref() {
            Some(id) => session::Session::open(&base, id),
            None => session::Session::resume(&base, &session.harness_id, &session.workspace_id, &session.id),
        };
        let _ = out.send(crate::r2::Reply::Open { destination: crate::r2::Destination::Side, serial: expected, source: String::new(), session: crate::chat_page::opened(result) });
    });
}

pub(crate) fn sessions(s: &State) -> Vec<awui_view::session_groups::ProjectSession> {
    let main = s.session.as_ref();
    let native_id = main.and_then(|x| x.value.get("sessionId")).and_then(Value::as_str);
    awui_view::side::picker(&s.sessions.sessions, native_id, main.map(|x| x.chat_id.as_str()), &s.side.picker.text)
}


/// Main and side swap owners, never duplicate a Session. The main fold is refreshed after the transfer.
pub(crate) fn make_main(s: &mut State) {
    let Some(side) = s.side.session.take() else { return };
    let Some(main) = s.session.replace(side) else { return };
    s.side.session = Some(main);
    (s.side.parent, s.side.target) = (None, None);
    s.apply_session();
    s.ops.bump(crate::r2::Destination::Side);
    s.timeline = Default::default();
    s.side.fold();
    // Pane-local folds follow their session across the split, using the main `tool-` key convention.
    let transfer: std::collections::HashSet<String> = std::mem::take(&mut s.side.tool_open).into_iter().map(|id| format!("tool-{id}")).collect();
    s.side.tool_open = std::mem::take(&mut s.open).into_iter().filter_map(|id| id.strip_prefix("tool-").map(str::to_string)).collect();
    s.open = transfer;
    std::mem::swap(&mut s.draft, &mut s.side.draft);
    s.turn_menu = None;
    s.open_row = s.rows.iter().position(|r| s.session.as_ref().is_some_and(|x| x.value["sessionId"].as_str() == Some(r.id.as_str())));
}

pub(crate) fn send(s: &mut State) {
    if s.side.session.is_none() { return; }
    let text = s.side.draft.text.trim().to_string();
    if text.is_empty() || s.side.working { return; }
    s.side.error = None;
    s.side_request(crate::r2::SideRequest::Send(text));
}

pub(crate) fn panel(s: &State) -> El {
    let t = &s.theme;
    crate::code_ui::frame(t, if s.side.has_chat() {
        live(s, t)
    } else {
        col().key("side-pane-body").w_full().h_full().child(pane_head(s, t)).child(hairline(t)).child(body(s, t))
    })
}

/// This chat's side chats get their tabs; any other chat beside its own name.
fn pane_head(s: &State, t: &Theme) -> El { crate::side_tabs_ui::head(s, t).unwrap_or_else(|| head(s, t)) }

fn head(s: &State, t: &Theme) -> El {
    let title = s.side.session.as_ref().and_then(|x| x.value["title"].as_str()).unwrap_or(if s.side.recording_title.is_empty() { "Beside" } else { &s.side.recording_title });
    let mut controls = row().gap(5.0).center_y();
    if s.side.session.is_some() {
        controls = controls.child(icon_button("side-timeline", icons::CLOCK, "File timeline beside", t.muted, t).on_press(|s: &mut State| s.open_file_timeline(true)));
        controls = controls.child(icon_button("side-main", icons::SWAP, "Make main", t.muted, t).on_press(make_main));
    }
    controls = controls.child(icon_button("side-pick", icons::SEARCH, "Pick a chat beside", t.muted, t).on_press(|s: &mut State| {
        s.ops.bump(crate::r2::Destination::Side);
        s.side.leave();
        s.side.opening = None;
    }));
    controls = controls.child(icon_button("side-close", icons::X, "Close the chat beside", t.muted, t).on_press(|s: &mut State| {
        s.ops.bump(crate::r2::Destination::Side);
        s.side.close();
    }));
    let title_el = text(title).font(TextStyle::new(16.0, 600.0).lh(20.0)).color(t.text).truncate();
    let status_word = if !s.side.requests.is_empty() { "Needs you" } else if s.side.working { "Working" } else { "Idle" };
    let status = text(status_word).font(theme::label()).color(if s.side.requests.is_empty() { t.muted } else { t.warn });
    let subline = row().gap(8.0).child(status).child(text(if s.side.recording_title.is_empty() { "" } else { "recorded" }).font(theme::label()).color(t.muted));
    let labels = col().grow(1.0).min_w(0.0).gap(3.0).child(title_el).child(subline);
    row().key("side-head").w_full().min_h(57.0).px(16.0).py(10.0).gap(8.0).center_y().child(labels).child(controls)
}

fn body(s: &State, t: &Theme) -> El {
    if s.side.has_chat() { return live(s, t); }
    if let Some(error) = &s.side.error {
        return col().key("side-error").w_full().px(16.0).py(20.0).gap(16.0).fill(t.danger.alpha(0.08))
            .child(text(error.clone()).font(theme::small()).color(t.danger).wrap().grow(1.0))
            .child(Button::new("Dismiss").variant(ButtonVariant::Outline).on_press(|s: &mut State| s.side.error = None).build(&s.kit).key("side-dismiss"));
    }
    if let Some(title) = &s.side.opening {
        return col().w_full().h_full().center().gap(12.0)
            .child(crate::indicator::indicator(icon("side-loading", icons::RAYS, 20.0, t.accent), LoopSpec::rotation(0.8)))
            .child(text(format!("Opening {title}…")).font(theme::small()).color(t.muted));
    }
    let mut body = col().key("side-picker").w_full().grow(1.0).scroll(rune::ScrollSpec { stick_bottom: false }).px(16.0).py(20.0).gap(14.0);
    body = body.child(text("Open a chat beside").font(TextStyle::new(20.0, 600.0).lh(26.0)).color(t.text));
    body = body.child(text("Watch two runs at once, or give two harnesses the same task.").font(theme::small()).color(t.muted).wrap());
    body = body.child(TextInput::new(&s.side.picker).label("Find a chat to open beside").width(None).placeholder("Find a chat…")
        .on_edit(|s: &mut State| &mut s.side.picker).build(&s.kit).key("side-search"));
    for (i, session) in sessions(s).iter().enumerate() {
        body = body.child(row().key(format!("side-pick-{i}")).w_full().px(10.0).py(9.0).gap(10.0).radius(8.0).hover(t.hover())
            .role("button").label(format!("Open {} beside", session.title)).focusable(true).on_press(move |s: &mut State| pick(s, i))
            .child(el().size(8.0, 8.0).radius(4.0).fill(if awui_view::session_groups::is_busy(session.status.as_ref()) { t.ok } else { t.hairline_strong() }))
            .child(col().grow(1.0).min_w(0.0).gap(3.0)
                .child(text(session.title.clone()).font(theme::body_medium_13()).color(t.text).truncate())
                .child(text(session.harness_id.clone()).font(theme::label()).color(t.muted).truncate())));
    }
    body
}

fn live(s: &State, t: &Theme) -> El {
    let mut log = col().key("side-transcript").w_full().grow(1.0).min_h(0.0).scroll(rune::ScrollSpec { stick_bottom: true }).gap(18.0).py(14.0);
    let own = own_from(s);
    if own.is_some() { log = log.child(context_line(s, t)); }
    for (i, turn) in s.side.turns.iter().enumerate().skip(own.unwrap_or(0)) {
        log = log.child(view_turn(s, turn, i));
    }
    for (i, request) in s.side.requests.iter().enumerate() {
        log = log.child(side_request(s, request, i));
    }
    let is_live = s.side.session.is_some();
    let draft = TextInput::new(&s.side.draft).label("Message the chat beside").width(None).placeholder(if is_live { "Message the chat beside…" } else { "Recorded fixture; no network" })
        .disabled(!is_live).on_edit(|s: &mut State| &mut s.side.draft).on_submit(|s: &mut State, _tx| send(s)).build(&s.kit).key("side-input");
    let send_button = if is_live { icon_button("side-send", if s.side.working { icons::STOP } else { icons::ARROW_UP }, if s.side.working { "Stop the chat beside" } else { "Send" }, t.accent, t).on_press(stop_or_send) } else { el() };
    let actions = row().child(text(if is_live { "A second live chat · its own stream" } else { "Recorded fixture · no second live session" }).font(theme::label()).color(t.muted)).child(el().grow(1.0)).child(send_button);
    let composer = col().w_full().px(12.0).py(12.0).gap(8.0).fill(t.dock()).border(1.0, t.hairline()).child(draft).child(actions);
    col().key("side-live").w_full().h_full().child(pane_head(s, t)).child(hairline(t)).child(log)
        .children(s.side.error.as_ref().filter(|_| is_live).map(|error| text(error.clone()).font(theme::small()).color(t.danger).wrap().px(16.0).py(8.0)))
        .child(composer)
}

/// Where a side chat's own turns begin, or none for an ordinary chat: the parent's before it are one line, never drawn again.
fn own_from(s: &State) -> Option<usize> {
    let value = &s.side.session.as_ref()?.value;
    let side: awui_view::context_panel::SideChatSummary = serde_json::from_value(value["side"].clone()).ok()?;
    let cut = value["items"][0]["kind"].as_str() == Some("notice") && value["items"][0]["earlier"].as_bool() == Some(true);
    Some(awui_view::side::inherited(&side, &s.side.source, cut).min(s.side.turns.len()))
}

/// The web's `.side-context`: what the side chat knows from its parent, as one quiet row.
fn context_line(s: &State, t: &Theme) -> El {
    let parent = s.session.as_ref().filter(|_| crate::side_tabs_ui::shown(s).is_some()).and_then(|x| x.value["title"].as_str()).filter(|title| !title.is_empty());
    let name = parent.map_or_else(|| "the main chat".to_string(), awui_view::plain_title::plain_title);
    row().key("side-context").w_full().px(8.0).gap(8.0).center_y().label(format!("Context from {name}"))
        .child(icon("side-context-mark", icons::CHAT, 14.0, t.muted))
        .child(text("Context from").font(theme::small()).color(t.muted).shrink_by(0.0))
        .child(text(name).font(theme::small()).color(if parent.is_some() { t.text_2 } else { t.muted }).truncate().shrink().min_w(0.0))
}

fn stop_or_send(s: &mut State) {
    if s.side.working {
        s.side_request(crate::r2::SideRequest::Stop);
    } else {
        send(s);
    }
}

fn view_turn(s: &State, turn: &awui_view::model::Turn, i: usize) -> El {
    let t = &s.theme;
    // No column gap: each block carries its own top margin (the fold wrappers keep
    // their 8 px only while open), so a shut fold settles at the folded height.
    let mut card = col().key(format!("side-turn-{i}")).w_full().px(8.0).clip_rounded(8.0).growth(GrowthSpec::default());
    let mut spaced = false;
    if !turn.prompt.is_empty() {
        let bubble = col().padding(12.0).radius(18.0).fill(t.raised()).border(1.0, t.hairline()).child(text(turn.prompt.clone()).font(theme::body()).color(t.text).wrap());
        card = card.child(row().w_full().justify_end().child(bubble));
        spaced = true;
    }
    if let Some(process) = &turn.process {
        if !process.steps.is_empty() {
            let key = process.id.clone();
            let open = s.side.process_open.contains(&key);
            let label = process.label.clone();
            let mut header = row().w_full().h(32.0).px(10.0).gap(8.0).center_y().radius(8.0).fill(t.surface).border(1.0, t.hairline())
                .role("button").label(label.clone()).focusable(true)
                .on_press(move |s: &mut State| {
                    if !s.side.process_open.remove(&key) { s.side.process_open.insert(key.clone()); }
                })
                .child(el().size(13.0, 13.0).rotate(if open { std::f32::consts::FRAC_PI_2 } else { 0.0 }).rotate_motion(theme::FOLD_TURN).child(icon("side-process-chevron", icons::CHEVRON_RIGHT, 13.0, t.muted)))
                .child(text(label).font(theme::label()).color(if process.live { t.ok } else { t.muted }));
            if spaced { header = header.mt(8.0); }
            card = card.child(header);
            spaced = true;
            // The steps wrapper stays mounted while shut at zero height (chat_ui's
            // `fold_body`): the run grows open on the spring and glides shut on the
            // shut curve, retained and clipped, instead of snapping.
            let mut wrap = crate::fold_give::sized(col(), open, None).key("side-process-steps").w_full().clip_rounded(8.0)
                .fold_glide(if open { theme::SPRING } else { theme::FOLD_CLOSE });
            if open {
                let mut steps = col().w_full().pt(8.0).gap(8.0)
                    .transition(Transition::offset(0.0, -10.0).combined(Transition::opacity()))
                    .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
                    .transition_opacity_motion(theme::ENTER, theme::LEAVE);
                for step in &process.steps {
                    if let awui_view::model::Step::Thought { text: thought, .. } = step {
                        steps = steps.child(text(thought.clone()).font(theme::label()).color(t.thinking).wrap());
                    }
                }
                for call in process.tools() {
                    steps = steps.child(tool_row(s, call, i));
                }
                wrap = wrap.child(steps);
            }
            card = card.child(wrap);
        }
    }
    if !turn.answer.is_empty() {
        let mut answer = crate::ui::markdown_part(s, i, 250, &turn.answer, turn.running, None);
        if spaced { answer = answer.mt(8.0); }
        card = card.child(answer);
        let turn_id = turn.id.clone();
        let more = crate::ui::icon_button(format!("side-turn-more-{i}"), icons::MORE, "More actions for this reply", t.muted, t)
            .on_press(move |s: &mut State| s.turn_menu = Some((true, turn_id.clone())));
        card = card.child(row().gap(5.0).mt(8.0).child(more));
    }
    card
}

fn tool_row(s: &State, call: &awui_view::model::ToolCall, i: usize) -> El {
    let t = &s.theme;
    let key = call.id.clone();
    let open = s.side.tool_open.contains(&key);
    let color = match call.status {
        awui_view::model::Status::Failed => t.danger,
        awui_view::model::Status::Running => t.accent,
        awui_view::model::Status::Done => t.muted,
    };
    let label = text(call.verb.clone()).font(theme::label()).color(t.muted);
    let target = text(call.target.clone()).font(theme::mono_target()).color(t.text_2).truncate().grow(1.0).min_w(0.0);
    let fact = text(call.fact.clone()).font(theme::label()).color(t.muted);
    let chevron = el().size(13.0, 13.0).rotate(if open { std::f32::consts::FRAC_PI_2 } else { 0.0 }).rotate_motion(theme::FOLD_TURN).child(icon("side-tool-chevron", icons::CHEVRON_RIGHT, 13.0, color));
    let header = row().w_full().gap(7.0).center_y().hover(t.hover()).role("button").label(call.target.clone()).expanded(open).focusable(true)
        .on_press(move |s: &mut State| { if !s.side.tool_open.remove(&key) { s.side.tool_open.insert(key.clone()); } })
        .child(chevron).child(label).child(target).child(fact);
    let card = col().key(format!("side-tool-{i}")).w_full().px(10.0).py(7.0).radius(8.0).clip_rounded(8.0).fill(t.surface).border(1.0, t.hairline()).growth(GrowthSpec::default()).child(header);
    // The details wrapper stays mounted while shut at zero height (chat_ui's
    // `fold_body`): opening grows it on the spring, closing glides back down on the
    // shut curve with the contents retained and clipped, instead of snapping shut.
    let mut wrap = crate::fold_give::sized(col(), open, None).key("side-tool-details").w_full().clip_rounded(8.0)
        .fold_glide(if open { theme::SPRING } else { theme::FOLD_CLOSE });
    if open {
        let mut details = col().w_full().pt(5.0).gap(5.0)
            .transition(Transition::offset(0.0, -10.0).combined(Transition::opacity()))
            .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
            .transition_opacity_motion(theme::ENTER, theme::LEAVE);
        if !call.error.is_empty() { details = details.child(text(call.error.clone()).font(theme::mono_small()).color(if call.status == awui_view::model::Status::Failed { t.danger } else { t.muted }).wrap()); }
        if !call.diff.is_empty() { details = details.child(crate::chat_ui::diff(t, &call.diff)); }
        if !call.output.is_empty() { details = details.child(crate::chat_ui::output_block(t, &call.output)); }
        wrap = wrap.child(details);
    }
    card.child(wrap)
}

fn side_request(s: &State, request: &awui_view::model::Request, i: usize) -> El {
    let t = &s.theme;
    let mut card = col().key(format!("side-request-{i}")).w_full().padding(14.0).gap(10.0).radius(14.0).fill(t.card()).border(1.0, t.warn.alpha(0.5))
        .child(text(request.title.clone()).font(theme::small()).color(t.text));
    if !request.detail.is_empty() {
        card = card.child(text(request.detail.clone()).font(theme::label()).color(t.muted).wrap());
    }
    match &request.kind {
        awui_view::model::RequestKind::Question { choices } => {
            for option in choices {
                let id = request.id.clone();
                let answer = option.clone();
                card = card.child(Button::new(option.clone()).variant(ButtonVariant::Outline).on_press(move |s: &mut State| respond(s, &id, session::Answer::Choice(answer.clone()))).build(&s.kit).key(format!("side-request-{i}-{option}")));
            }
        }
        awui_view::model::RequestKind::Approval => {
            for yes in [false, true] {
                let id = request.id.clone();
                card = card.child(Button::new(if yes { "Approve" } else { "Deny" }).variant(if yes { ButtonVariant::Contrast } else { ButtonVariant::Outline })
                    .on_press(move |s: &mut State| respond(s, &id, if yes { session::Answer::Approve } else { session::Answer::Deny })).build(&s.kit).key(format!("side-request-{i}-{yes}")));
            }
        }
        // Text, editor and form requests are answered on the main card: a side chat lets a dismissal through
        // rather than showing a second copy of an input whose secret masking lives in `request_ui`.
        _ => {
            let id = request.id.clone();
            card = card.child(Button::new("Dismiss").variant(ButtonVariant::Outline).on_press(move |s: &mut State| respond(s, &id, session::Answer::Cancel)).build(&s.kit).key(format!("side-request-{i}-dismiss")));
        }
    }
    card
}

fn respond(s: &mut State, id: &str, answer: session::Answer) {
    s.side_request(crate::r2::SideRequest::Approval { id: id.into(), request: s.side.session.as_ref().and_then(|session| session.value["pending"].as_array().and_then(|pending| pending.iter().find(|request| request["id"].as_str() == Some(id)).cloned())).unwrap_or_default(), answer });
}

/// Open the form on a turn, or on the whole conversation, with the parent's own harness, model and level.
pub(crate) fn ask(s: &mut State, turn: Option<u64>) {
    let Some(session) = &s.session else { return };
    let config = &session.value["config"];
    let words = |v: &Value| v.as_str().map(str::to_string);
    let parent = SidePick { harness: words(&session.value["harnessId"]).unwrap_or_default(), model: words(&config["model"]), thinking: words(&config["thinkingLevel"]).unwrap_or_default() };
    let base = session.base.clone();
    let seq = s.side_question.seq + 1;
    let mut text = TextEdit::new("");
    text.focused = true;
    s.draft.focused = false;
    s.side_question = Question { open: true, turn, text, pick: parent.clone(), parent, seq, picks: s.side_question.picks, ..Default::default() };
    s.side_question.catalog = own_catalog(s);
    s.ops.spawn(move |out| {
        let result = awui_client::Client::new(&base).and_then(|client| client.bootstrap()).map_err(|e| e.to_string());
        let _ = out.send(crate::r2::Reply::SideForm(FormReply::Harnesses { seq, result }));
    });
}

/// `/btw` with its question and what is attached: asked at once of the parent's own, the form staying away unless the server refuses.
pub(crate) fn ask_now(s: &mut State, question: &str, attached: serde_json::Map<String, Value>) {
    let Some(chat) = s.session.as_ref().map(|session| session.chat_id.clone()) else { return };
    let text = s.draft.text.clone();
    let attempt = crate::composer_send::Attempt { key: crate::composer_send::new_key(), text: text.clone(), mode: "normal", image_ids: Vec::new(), attachments: Vec::new(), compact_first: false };
    let sent = crate::lanes::Sent {
        draft_key: crate::composer_ui::draft_key(s).unwrap_or_default(), text, attempt,
        images: std::mem::take(&mut s.composer.images), refs: std::mem::take(&mut s.composer.refs), pastes: std::mem::take(&mut s.composer.pastes),
    };
    crate::composer_send::clear_after_send(&mut s.composer);
    ask(s, None);
    s.side_question.open = false;
    s.side_question.text = TextEdit::new(question);
    s.draft = TextEdit::new("");
    s.draft.focused = true;
    show(s);
    s.send_side_question(attached, Some((chat, sent)));
}

/// The parent chat's own list, as its composer has it.
fn own_catalog(s: &State) -> awui_client::ModelCatalog {
    let levels = s.session.as_ref().and_then(|session| serde_json::from_value(session.value["config"]["thinkingLevels"].clone()).ok()).unwrap_or_default();
    awui_client::ModelCatalog { models: s.catalogue.chat(s).to_vec(), thinking_levels: levels, ..Default::default() }
}

/// Read the picked harness's models (`fresh` re-reads the harness itself).
pub(crate) fn read_models(s: &mut State, fresh: bool) {
    let Some(session) = &s.session else { return };
    let (base, workspace, harness) = (session.base.clone(), session.workspace_id(), s.side_question.pick.harness.clone());
    s.side_question.seq += 1;
    s.side_question.loading = true;
    let seq = s.side_question.seq;
    s.ops.spawn(move |out| {
        let result = awui_client::Client::new(&base).and_then(|client| client.harness_models(&harness, &workspace, fresh)).map_err(|e| e.to_string());
        let _ = out.send(crate::r2::Reply::SideForm(FormReply::Models { seq, result }));
    });
}

pub(crate) fn landed(s: &mut State, reply: FormReply) {
    match reply {
        // The form still asks the parent's own harness without this list.
        FormReply::Harnesses { result: Err(_), .. } => {}
        FormReply::Harnesses { result: Ok(boot), .. } => {
            s.side_question.picks = boot.extra.get("features").is_some_and(|features| features["sideChatPick"].as_bool() == Some(true));
            s.harnesses = boot.harnesses;
        }
        FormReply::Models { seq, .. } if seq != s.side_question.seq => {}
        FormReply::Models { result, .. } => {
            s.side_question.loading = false;
            if let Some(picker) = &mut s.picker && picker.host == crate::picker_ui::PickerHost::Side { picker.refreshing = false; }
            match result {
                Ok(mut catalog) => {
                    // The parent's own model is what it runs on, not the harness's default.
                    if !foreign(s) { catalog.default_model = None; }
                    s.side_question.catalog = catalog;
                }
                // The side chat can still start on the harness's own default.
                Err(error) => s.side_question.error = Some(error),
            }
        }
    }
}

fn foreign(s: &State) -> bool { s.side_question.pick.harness != s.side_question.parent.harness }

fn pick_harness(s: &mut State, id: String) {
    s.side_question.menu = None;
    s.side_question.text.focused = true;
    if id == s.side_question.pick.harness { return; }
    s.side_question.error = None;
    s.side_question.loading = false;
    if id == s.side_question.parent.harness {
        s.side_question.seq += 1;
        s.side_question.pick = s.side_question.parent.clone();
        s.side_question.catalog = own_catalog(s);
        return;
    }
    s.side_question.pick = SidePick { harness: id, ..Default::default() };
    s.side_question.catalog = Default::default();
    read_models(s, false);
}

pub(crate) fn choose_model(s: &mut State, key: &str) {
    let ask = &mut s.side_question;
    ask.pick.model = Some(key.to_string());
    // A level the new model does not take would be refused when the side chat starts: back to its default.
    if !crate::picker_ui::levels_of(&ask.catalog, Some(key)).contains(&ask.pick.thinking) { ask.pick.thinking.clear(); }
}

/// The form's effort stops: the model's own default, then its levels.
pub(crate) fn stops(s: &State) -> Vec<String> {
    let ask = &s.side_question;
    std::iter::once(String::new()).chain(crate::picker_ui::levels_of(&ask.catalog, ask.pick.model.as_deref())).collect()
}

fn set_level(s: &mut State, stop: usize) {
    let stops = stops(s);
    let stop = stop.min(stops.len().max(2) - 1);
    s.side_question.effort_stop = stop;
    s.effort_last_stop = stop;
    s.side_question.pick.thinking = crate::ui::level_at(stop, &stops);
}

fn toggle_menu(s: &mut State, menu: &'static str) {
    let next = (s.side_question.menu != Some(menu)).then_some(menu);
    s.close_pops();
    s.side_question.menu = next;
    if next == Some("effort") {
        let level = s.side_question.pick.thinking.clone();
        s.side_question.effort_stop = crate::picker_ui::seat_effort(s, &stops(s), &level);
    }
}

/// Who answers: the start screen's joined pill, on the form's own pick.
fn answered_by(s: &State, name: &str, models: bool, levels: bool) -> El {
    use crate::start_ui::{segment, segment_chevron, segment_words};
    let t = &s.theme;
    let ask = &s.side_question;
    let phone = crate::ui::narrow();
    let radius = if phone { 22.0 } else { crate::composer_ui::CAPSULE_R };
    let open = ask.menu == Some("agent");
    let ink = |accent: &str| theme::srgb_mix(crate::harness_mark::accent(t, accent), t.text, 0.20);
    let mark = match s.harnesses.iter().find(|h| h.id == ask.pick.harness) {
        Some(h) => crate::start_extras_ui::harness_mark_el(h, 16.0, ink(&h.accent), "side-ask-agent-mark"),
        None => crate::start_extras_ui::fallback_mark_el(16.0, t.muted, "side-ask-agent-mark"),
    };
    let agent = segment(t, "side-ask-agent", format!("Agent for this side chat: {name}"), open).pl(12.0).pr(8.0).shrink().min_w(0.0).max_w(180.0)
        .on_press(|s: &mut State| toggle_menu(s, "agent"))
        .child(mark).child(segment_words(t, name, open).truncate().min_w(0.0)).child(segment_chevron(t, open));
    let mut pill = row().key("side-ask-pill").h(if phone { 44.0 } else { 32.0 }).min_w(0.0).max_w(440.0).shrink().radius(radius).clip_rounded(radius).fill(t.hover())
        .child(crate::ripple::on(agent, "side-ask-agent", 0.0, t.text, 0.14));
    if models {
        let open = s.picker.is_some();
        let default = ask.catalog.default_model.clone().map(|d| awui_client::DefaultModel { thinking_level: None, ..d });
        let words = crate::picker_ui::chip_label(&crate::picker_ui::chip_words(&ask.catalog.models, ask.pick.model.as_deref(), default, None, "Default model"), ask.loading);
        let model = segment(t, "side-ask-model", words.clone(), open).px(8.0).shrink_by(20.0).min_w(0.0)
            .on_press(|s: &mut State| if s.picker.is_some() { crate::picker_ui::close(s) } else { s.open_model_picker_on(crate::picker_ui::PickerHost::Side, "") })
            .child(crate::composer_ui::segment_rule(t, phone)).child(segment_words(t, words, open).truncate().min_w(0.0)).child(segment_chevron(t, open));
        pill = pill.child(crate::ripple::on(model, "side-ask-model", 0.0, t.text, 0.14));
    }
    if models && levels {
        let open = ask.menu == Some("effort");
        let inherited = if ask.pick.model.is_none() { ask.catalog.default_model.as_ref().and_then(|d| d.thinking_level.as_deref()) } else { None };
        let level = if ask.pick.thinking.is_empty() { inherited.unwrap_or("default") } else { &ask.pick.thinking };
        let effort = segment(t, "side-ask-effort", "Effort", open).pl(8.0).pr(12.0)
            .on_press(|s: &mut State| toggle_menu(s, "effort"))
            .child(crate::composer_ui::segment_rule(t, phone)).child(segment_words(t, awui_view::model_label::level_title(level), open)).child(segment_chevron(t, open));
        pill = pill.child(crate::ripple::on(effort, "side-ask-effort", 0.0, t.text, 0.14));
    }
    row().w_full().child(pill)
}

/// The form's open menu, over the form in the dialogs' own layer: each hangs on a chip inside the dialog, so the dialog
/// lets it take the keyboard, and the sheet under it takes the press beside it, which would otherwise close the form.
pub(crate) fn menus(s: &State) -> Option<El> {
    let ask = &s.side_question;
    if !ask.open { return None; }
    let t = &s.theme;
    let mut layer = Vec::new();
    if ask.menu.is_some() || s.picker.is_some() {
        layer.push(el().key("side-ask-dismiss").modal_exempt(true).absolute(0.0, 0.0).w_full().h_full().on_press(|s: &mut State| s.close_pops()));
    }
    if s.picker.as_ref().is_some_and(|p| p.host == crate::picker_ui::PickerHost::Side) {
        let host = crate::picker_ui::PickerHost::Side;
        layer.push(crate::picker_ui::model_menu(s, &crate::picker_ui::source_of(s, host), crate::picker_ui::model_popup(host)));
    }
    match ask.menu {
        Some("agent") => {
            let mut choices: Vec<_> = s.harnesses.iter().filter(|h| h.enabled != Some(false) && (h.id == ask.parent.harness || h.capabilities.supports_project_folders)).cloned().collect();
            // The parent's own harness is running this very chat, whatever a check of it said.
            for h in &mut choices { h.available |= h.id == ask.parent.harness; }
            layer.push(crate::start_ui::agent_list(t, "side-ask-agent", "Answered by", &choices, &ask.pick.harness, |s| s.side_question.menu = None, pick_harness));
        }
        Some("effort") => layer.push(crate::menus_ui::popup(t, "side-ask-effort-menu", "side-ask-effort", crate::ui::TRACK_W + 24.0).px(12.0).py(10.0)
            .on_escape(|s: &mut State, tx: &mut rune::Tx| { s.side_question.menu = None; tx.focus("side-ask-effort", true); })
            .child(crate::ui::effort_body(s, ask.effort_stop, stops(s).len(), crate::ui::TRACK_W, &crate::picker_ui::start_level_title(&ask.pick.thinking), set_level))),
        _ => {}
    }
    Some(layer.into_iter().fold(el().key("side-ask-menus").absolute(0.0, 0.0).size(0.0, 0.0), |held, menu| held.portal(crate::dialog::MODALS, menu)))
}

pub(crate) fn question(s: &State, window: (f32, f32)) -> Option<El> {
    let ask = &s.side_question;
    if !ask.open { return None; }
    let t = &s.theme;
    let foreign = foreign(s);
    let other = s.harnesses.iter().find(|h| h.id == ask.pick.harness);
    let name = other.map_or_else(|| ask.pick.harness.clone(), |h| h.display_name.clone());
    let own = |key: &str| s.session.as_ref().is_some_and(|session| session.capability(key));
    let (enforced, models, levels) = match other.filter(|_| foreign).map(|h| &h.capabilities) {
        Some(can) => (can.supports_read_only_open, can.supports_model_selection, can.supports_thinking_level),
        None => (!foreign && own("supportsReadOnlyOpen"), !foreign && own("supportsModelSelection"), !foreign && own("supportsThinkingLevel")),
    };
    let description = if enforced {
        "It reads and answers in a separate side chat. Nothing is added to this conversation.".to_string()
    } else {
        format!("{} cannot enforce read-only. The side chat is instructed to change nothing and may ask for approvals. Nothing is added to this conversation.", if foreign { &name } else { "This harness" })
    };
    let (label, hint) = if ask.turn.is_some() { ("Question about this turn", "Why did it choose that approach?") } else { ("Side question", "Ask anything about this conversation") };
    let mut body = col().w_full().px(18.0).pb(18.0).gap(10.0)
        .child(text(description).font(theme::small()).color(t.muted).wrap())
        .child(TextInput::new(&ask.text).label(label).placeholder(hint).width(None)
            .on_edit(|s: &mut State| &mut s.side_question.text).on_submit(|s: &mut State, _tx| s.ask_side()).build(&s.kit).key("side-question-input"));
    if ask.picks { body = body.child(answered_by(s, &name, models && !ask.catalog.models.is_empty(), levels && stops(s).len() > 1)); }
    if foreign { body = body.child(text(format!("This conversation's text goes to {name}.")).font(theme::small()).color(t.muted).wrap()); }
    if let Some(error) = &ask.error {
        body = body.child(text(error.clone()).font(theme::small()).color(t.danger).wrap());
    }
    body = body.child(crate::dialog::foot(s, close_question, if ask.busy { "Asking…".into() } else { "Ask".into() }, !ask.busy && !ask.text.text.trim().is_empty(), crate::State::ask_side));
    let title = ask.turn.map_or_else(|| "New side chat".to_string(), |turn| format!("Ask about turn {turn}"));
    Some(crate::dialog::web_shell(s, "side-question", &title, 480.0, window, close_question, body))
}

fn close_question(s: &mut State) {
    s.close_pops();
    let ask = &mut s.side_question;
    ask.open = false;
    ask.turn = None;
    ask.text = TextEdit::new("");
    ask.busy = false;
    ask.error = None;
    // A list still being read has nowhere to land.
    ask.seq += 1;
}

/// The form with another harness picked, for a still.
pub(crate) fn scene_pick(s: &mut State) {
    s.side_question.parent.harness = "fake".into();
    s.side_question.pick = SidePick { harness: "fake-b".into(), model: Some("fake/tiny".into()), thinking: "low".into() };
    s.side_question.picks = true;
    s.side_question.catalog = serde_json::from_value(serde_json::json!({"models":[{"key":"fake/tiny","provider":"fake","id":"tiny","name":"Tiny"}],"thinkingLevels":["low","medium","high"],"defaultModel":null})).unwrap_or_default();
    s.side_question.text = TextEdit::new("Why did it choose that approach?");
}
