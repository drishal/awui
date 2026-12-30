//! The chat beside: the window's right half (the web's `SidePane`), a second live Session and never an alias of the main one.
//! Its state is folded from that session alone. The strip over it is `side_tabs_ui.rs`; its width and divider `code_ui::split`.
use rune::{El, GrowthSpec, LoopSpec, TextEdit, TextStyle, Transition, col, el, row, text};
use rune_kit::*;
use serde_json::Value;
use crate::theme::{self, Theme};
use crate::side_tabs_ui::{Beside, Key, Menu};
use crate::ui::{icon, icons};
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
    /// The ordinary chats open here, whichever chat is on the left, for as long as the window lives.
    pub beside: Vec<Beside>,
    /// The ordinary chat being opened: its tab is the shown one before it is here.
    pub heading: Option<Beside>,
    /// The tab the pane was closed on.
    pub last: Option<Key>,
    /// Chats started here and not written to yet: one of these is let go of as its tab closes.
    made: std::collections::HashSet<String>,
    /// The chat on the left when last looked at.
    main: Option<String>,
    /// The strip's or the composer's open menu.
    pub menu: Option<Menu>,
    pub hover_tab: Option<usize>,
    /// Where the open effort menu's slider stands.
    pub effort_stop: usize,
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
            ..self.kept()
        };
    }
    /// What outlives the chat on show.
    fn kept(&mut self) -> Self {
        use std::mem::take;
        Self { tabs: take(&mut self.tabs), drafts: take(&mut self.drafts), beside: take(&mut self.beside), last: self.last.take(), made: take(&mut self.made), main: self.main.take(), ..Default::default() }
    }
    pub fn close(&mut self) {
        self.leave();
        *self = self.kept();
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

/// What stands in the page's own right slot: a work pane by its kind, or the context panel.
fn work(s: &State) -> Option<&'static str> {
    if s.file_open.is_some() && !(s.ctx_open && s.ctx_selected && !crate::ui::narrow()) { return Some(crate::code_ui::slot_kind(s)); }
    (s.room_ui.members_open || (s.ctx_open && s.ctx_selected && !crate::ui::narrow())).then_some("context")
}

/// The width the page and the chat beside share.
pub(crate) fn room(s: &State) -> f32 {
    let window = crate::ui::window_width();
    if crate::ui::narrow() { window } else { window - crate::ui::sidebar_target(s, crate::ui::sidebar_shown_at(s, window), window) }
}

/// Whether the window has room for the chat beside and the page's own pane at once, each still worth reading.
/// Where it has not, the one opened last has the place and the other waits behind it. A review needs both halves.
fn fits(s: &State) -> bool {
    match work(s) {
        None => true,
        Some("side") => false,
        Some(kind) => !crate::ui::narrow() && room(s) >= 480.0 + awui_view::pane_widths::pane_min(kind).unwrap_or_default() as f32 + if kind == "context" { 24.0 } else { 0.0 } + 420.0,
    }
}

/// The chat beside is on screen, not only open behind a pane.
pub(crate) fn on_screen(s: &State) -> bool { s.side.open && fits(s) }

/// The two panes a wide window shows at once share this room (`code_ui::set_shared`).
pub(crate) fn shared(s: &State) -> Option<(f32, &'static str)> { on_screen(s).then(|| work(s)).flatten().map(|kind| (room(s), kind)) }

/// Open the pane, in front of whatever leaves it no room.
pub(crate) fn show(s: &mut State) {
    s.side.open = true;
    if !fits(s) && s.file_open.is_some() { s.close_file(); }
    if !fits(s) { s.ctx_selected = false; }
}

/// Close the pane. Its chats go on, and its tabs are there when it is opened again.
pub(crate) fn shut(s: &mut State) {
    s.ops.bump(crate::r2::Destination::Side);
    crate::side_tabs_ui::note_last(s);
    s.side.close();
    s.side.menu = None;
    if s.ctx_open && s.file_open.is_none() { s.ctx_selected = true; }
}

/// The header's Split: the pane away while it is on screen, else in front again as it was left.
pub(crate) fn toggle(s: &mut State) {
    if on_screen(s) { shut(s) } else if s.side.open { show(s) } else { s.reopen_beside() }
}

/// The chat on the left changed: the one beside stays, unless it is that same chat, or what was on its way belongs to the chat that left.
pub(crate) fn follow_main(s: &mut State) {
    let Some(main) = s.session.as_ref().map(|x| x.chat_id.clone()) else { return };
    if s.side.main.as_ref() == Some(&main) { return; }
    let first = s.side.main.replace(main.clone()).is_none();
    s.side.made.remove(&main);
    if first || !s.side.open { return; }
    if crate::ui::narrow() || (s.side.opening.is_some() && s.side.heading.is_none()) { return shut(s); }
    s.settle_beside();
}

/// The list of chats to open one from.
pub(crate) fn pick_another(s: &mut State) {
    s.ops.bump(crate::r2::Destination::Side);
    s.side.leave();
    (s.side.parent, s.side.target, s.side.opening) = (None, None, None);
    s.side.picker.focused = true;
    s.draft.focused = false;
}

fn open_session(s: &mut State, session: &awui_view::session_groups::ProjectSession) {
    open_chat(s, Beside::of_session(session));
}

/// Bring an ordinary chat here: attached to while it is live, else resumed from its session.
pub(crate) fn open_chat(s: &mut State, chat: Beside) {
    let row = s.sessions.sessions.iter().find(|row| chat.same(&Beside::of_session(row))).cloned();
    load(s, chat.clone(), move |base| match row {
        Some(row) => match row.live_chat_id.as_deref() {
            Some(id) => session::Session::open(base, id),
            None => session::Session::resume(base, &row.harness_id, &row.workspace_id, &row.id),
        },
        // A chat that is not listed (nothing was said in it yet) is only reachable while it is live.
        None => session::Session::open(base, &chat.chat),
    });
}

/// A chat of its own beside this one, in the same project with the same harness.
pub(crate) fn new_chat(s: &mut State) {
    let Some(main) = &s.session else { return };
    let (harness, workspace) = (main.value["harnessId"].as_str().unwrap_or_default().to_string(), main.workspace_id());
    load(s, Beside { harness: harness.clone(), title: "New chat".into(), ..Default::default() }, move |base| {
        let chat = awui_client::Client::new(base).and_then(|client| client.create_chat(&harness, &workspace)).map_err(|e| e.to_string())?;
        session::Session::open(base, &chat.chat_id)
    });
}

fn load(s: &mut State, chat: Beside, open: impl FnOnce(&str) -> Result<session::Session, String> + Send + 'static) {
    let Some(base) = s.session.as_ref().map(|main| main.base.clone()).or_else(|| s.base.clone()) else { return };
    s.ops.bump(crate::r2::Destination::Side);
    let serial = s.ops.expected[crate::r2::Destination::Side as usize];
    s.side.leave();
    (s.side.parent, s.side.target) = (None, None);
    s.side.opening = Some(if chat.title.is_empty() { "the chat".into() } else { chat.title.clone() });
    s.side.heading = Some(chat);
    s.ops.spawn(move |out| {
        let _ = out.send(crate::r2::Reply::Open { destination: crate::r2::Destination::Side, serial, source: String::new(), session: crate::chat_page::opened(open(&base)) });
    });
}

/// The chat asked for is here, or why not.
pub(crate) fn opened(s: &mut State, result: Result<crate::chat_page::Opened, String>) {
    let new = s.side.heading.take().is_some_and(|chat| chat.chat.is_empty() && chat.session.is_none());
    s.side.opening = None;
    match result {
        Ok(session) => {
            s.side.adopt(session);
            if new && let Some(session) = &s.side.session {
                s.side.made.insert(session.chat_id.clone());
                s.side.draft.focused = true;
                s.draft.focused = false;
            }
            s.keep_beside();
        }
        Err(error) => s.side.error = Some(error),
    }
}

/// The tab of the chat on show was closed: one that was started here and never written to is not worth keeping.
pub(crate) fn drop_unused(s: &mut State) {
    let Some(session) = &s.side.session else { return };
    if !s.side.made.remove(&session.chat_id) || !s.side.items.is_empty() || s.side.working || !s.side.draft.text.trim().is_empty() { return; }
    let (client, chat) = (session.chat_client(), session.chat_id.clone());
    std::thread::spawn(move || { let _ = client.close(&chat); });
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
    if let Some(new) = s.session.as_ref().map(|x| Beside::of(&x.value)) { s.side.beside.retain(|open| !open.same(&new)); }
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
    s.keep_beside();
    s.open_row = s.rows.iter().position(|r| s.session.as_ref().is_some_and(|x| x.value["sessionId"].as_str() == Some(r.id.as_str())));
}

pub(crate) fn send(s: &mut State) {
    use crate::composer_send::{SendMode, effective_followup};
    let Some(session) = &s.side.session else { return };
    let text = s.side.draft.text.trim().to_string();
    if text.is_empty() { return; }
    let mode = if s.side.working { effective_followup(s.followup_mode.as_ref(), session.capability("supportsSteer"), session.capability("supportsFollowUp")) } else { SendMode::Normal };
    s.side.error = None;
    s.side_request(crate::r2::SideRequest::Send(text, mode));
}

pub(crate) fn panel(s: &State) -> El {
    let t = &s.theme;
    crate::code_ui::split(t, col().key("side-pane-body").w_full().h_full()
        .child(crate::side_tabs_ui::strip(s, t)).children(crate::side_tabs_ui::facts(s, t)).child(if s.side.has_chat() { live(s, t) } else { body(s, t) }))
}

fn body(s: &State, t: &Theme) -> El {
    if let Some(title) = &s.side.opening {
        return col().w_full().grow(1.0).center().gap(12.0)
            .child(crate::indicator::indicator(icon("side-loading", icons::RAYS, 20.0, t.accent), LoopSpec::rotation(0.8)))
            .child(text(format!("Opening {title}…")).font(theme::small()).color(t.muted).truncate());
    }
    let mut body = col().key("side-picker").w_full().grow(1.0).min_h(0.0).scroll(rune::ScrollSpec { stick_bottom: false }).px(16.0).py(20.0).gap(14.0);
    if let Some(error) = &s.side.error {
        body = body.child(row().key("side-error").w_full().px(12.0).py(10.0).gap(12.0).center_y().radius(8.0).fill(t.danger.alpha(0.08))
            .child(text(error.clone()).font(theme::small()).color(t.danger).wrap().grow(1.0))
            .child(Button::new("Dismiss").variant(ButtonVariant::Outline).on_press(|s: &mut State| s.side.error = None).build(&s.kit).key("side-dismiss")));
    }
    // A side chat that would not open again is told on its own tab.
    if s.side.target.is_some() { return body; }
    body = body.child(text("Open a chat beside").font(TextStyle::new(20.0, 600.0).lh(26.0)).color(t.text));
    body = body.child(text("Watch two runs at once, or give two harnesses the same task.").font(theme::small()).color(t.muted).wrap());
    body = body.child(TextInput::new(&s.side.picker).label("Find a chat to open beside").width(None).placeholder("Find a chat…")
        .on_edit(|s: &mut State| &mut s.side.picker).build(&s.kit).key("side-search"));
    for (i, session) in sessions(s).iter().enumerate() {
        body = body.child(row().key(format!("side-pick-{i}")).w_full().px(10.0).py(9.0).gap(10.0).radius(8.0).center_y().hover(t.hover())
            .role("button").label(format!("Open {} beside", session.title)).focusable(true).on_press(move |s: &mut State| pick(s, i))
            .child(el().size(8.0, 8.0).radius(4.0).fill(if awui_view::session_groups::is_busy(session.status.as_ref()) { t.ok } else { t.hairline_strong() }))
            .child(col().grow(1.0).min_w(0.0).gap(3.0)
                .child(text(session.title.clone()).font(theme::body_medium_13()).color(t.text).truncate())
                .child(text(s.harnesses.iter().find(|h| h.id == session.harness_id).map_or(session.harness_id.clone(), |h| h.display_name.clone())).font(theme::label()).color(t.muted).truncate())));
    }
    body
}

fn live(s: &State, t: &Theme) -> El {
    let mut log = col().key("side-transcript").w_full().grow(1.0).min_h(0.0).scroll(rune::ScrollSpec { stick_bottom: true }).px(4.0).gap(18.0).py(14.0);
    let own = own_from(s);
    if own.is_some() { log = log.child(context_line(s, t)); }
    for (i, turn) in s.side.turns.iter().enumerate().skip(own.unwrap_or(0)) {
        log = log.child(view_turn(s, turn, i));
    }
    for (i, request) in s.side.requests.iter().enumerate() {
        log = log.child(side_request(s, request, i));
    }
    col().key("side-live").w_full().grow(1.0).min_h(0.0).child(log)
        .children(s.side.error.as_ref().filter(|_| s.side.session.is_some()).map(|error| text(error.clone()).font(theme::small()).color(t.danger).wrap().px(16.0).py(8.0)))
        .child(col().w_full().px(12.0).pb(12.0).child(composer(s, t)))
}

/// The main composer's card with what a chat beside needs of it: the draft, its model and level, and Send or Stop.
fn composer(s: &State, t: &Theme) -> El {
    let live = s.side.session.is_some();
    let words = if !live { "Recorded fixture; no network" } else if s.side.working { "Working · Steer the agent, or queue a follow-up…" } else { "Message the chat beside…" };
    let field = rune_kit::TextArea::new(&s.side.draft).label("Message the chat beside").plain().width(None).rows(1).auto_grow(1, 8).max_height(180.0).wrap_anywhere().disabled(!live)
        .placeholder(words).on_edit(|s: &mut State| &mut s.side.draft).on_submit(|s: &mut State, _tx| send(s))
        .on_focus_change(|s: &mut State, focused, _tx| s.side.draft.focused = focused)
        .build(&crate::composer_ui::text_kit(s)).key("side-input").px(2.0).py(4.0);
    let card = col().key("side-composer").w_full().px(14.0).pt(12.0).pb(10.0).radius(20.0).fill(t.dock())
        .border(1.0, if s.side.draft.focused { rune::Color::TRANSPARENT } else { t.hairline() })
        .child(field)
        .child(row().w_full().h(40.0).mt(6.0).gap(8.0).center_y().children(pill(s, t)).child(el().grow(1.0)).child(send_button(s, t)));
    crate::ui::composer_surface(card, t, s.side.draft.focused, "side-composer")
}

/// Who answers, on what model and how hard: the composer's joined pill.
fn pill(s: &State, t: &Theme) -> Option<El> {
    use crate::start_ui::{segment, segment_chevron, segment_words};
    let session = s.side.session.as_ref()?;
    let phone = crate::ui::narrow();
    let id = session.value["harnessId"].as_str().unwrap_or_default();
    let harness = s.harnesses.iter().find(|h| h.id == id);
    let ink = crate::tab_browser::harness_ink(s, id);
    let mark = match harness {
        Some(h) => crate::start_extras_ui::harness_mark_el(h, 16.0, ink, "beside-agent-mark"),
        None => crate::start_extras_ui::fallback_mark_el(16.0, ink, "beside-agent-mark"),
    };
    let radius = if phone { 22.0 } else { crate::composer_ui::CAPSULE_R };
    let mut pill = row().key("beside-pill").h(if phone { 44.0 } else { 32.0 }).min_w(0.0).shrink().radius(radius).clip_rounded(radius).fill(t.hover()).center_y()
        .child(row().h_full().pl(12.0).pr(8.0).center_y().shrink_by(0.0).label(harness.map_or(id, |h| &h.display_name).to_string()).child(mark));
    if session.capability("supportsModelSelection") {
        let open = s.picker.as_ref().is_some_and(|p| p.host == crate::picker_ui::PickerHost::Beside);
        let words = crate::picker_ui::chip_label(&crate::picker_ui::chip_words(&models(s), session.value["config"]["model"].as_str(), None, None, "Default model"), false);
        let model = segment(t, "beside-model", words.clone(), open).px(8.0).shrink_by(20.0).min_w(0.0)
            .on_press(|s: &mut State| if s.picker.is_some() { crate::picker_ui::close(s) } else { s.open_model_picker_on(crate::picker_ui::PickerHost::Beside, "") })
            .child(crate::composer_ui::segment_rule(t, phone)).child(segment_words(t, words, open).truncate().min_w(0.0)).child(segment_chevron(t, open));
        pill = pill.child(crate::ripple::on(model, "beside-model", 0.0, t.text, 0.14));
    }
    if session.capability("supportsThinkingLevel") && levels(s).len() > 1 {
        let open = s.side.menu == Some(Menu::Effort);
        let level = session.value["config"]["thinkingLevel"].as_str().unwrap_or("default");
        let effort = segment(t, "beside-effort", "Effort", open).pl(8.0).pr(12.0).on_press(toggle_effort)
            .child(crate::composer_ui::segment_rule(t, phone)).child(segment_words(t, awui_view::model_label::level_title(level), open)).child(segment_chevron(t, open));
        pill = pill.child(crate::ripple::on(effort, "beside-effort", 0.0, t.text, 0.14));
    }
    Some(pill)
}

/// The models the chat beside can run on, as its own harness lists them.
pub(crate) fn models(s: &State) -> Vec<awui_client::ModelInfo> {
    s.side.session.as_ref().and_then(|x| serde_json::from_value(x.value["config"]["models"].clone()).ok()).unwrap_or_default()
}

pub(crate) fn levels(s: &State) -> Vec<String> {
    s.side.session.as_ref().and_then(|x| serde_json::from_value(x.value["config"]["thinkingLevels"].clone()).ok()).unwrap_or_default()
}

fn toggle_effort(s: &mut State) {
    let open = s.side.menu != Some(Menu::Effort);
    s.close_pops();
    if !open { return; }
    s.side.menu = Some(Menu::Effort);
    let level = s.side.session.as_ref().and_then(|x| x.value["config"]["thinkingLevel"].as_str()).unwrap_or_default().to_string();
    s.side.effort_stop = crate::picker_ui::seat_effort(s, &levels(s), &level);
}

fn set_effort(s: &mut State, stop: usize) {
    let levels = levels(s);
    let stop = stop.min(levels.len().max(2) - 1);
    if stop == s.side.effort_stop { return; }
    s.side.effort_stop = stop;
    s.side_request(crate::r2::SideRequest::Config(serde_json::json!({ "thinkingLevel": crate::ui::level_at(stop, &levels) })));
}

/// The composer's open menu: its model list or its effort slider.
pub(crate) fn composer_menu(s: &State) -> Option<El> {
    let host = crate::picker_ui::PickerHost::Beside;
    if s.picker.as_ref().is_some_and(|p| p.host == host) {
        return Some(crate::picker_ui::model_menu(s, &crate::picker_ui::source_of(s, host), crate::picker_ui::model_popup(host)));
    }
    if s.side.menu != Some(Menu::Effort) || !s.side.open { return None; }
    let levels = levels(s);
    let title = awui_view::model_label::level_title(&crate::ui::level_at(s.side.effort_stop, &levels));
    Some(crate::menus_ui::popup(&s.theme, "beside-effort-menu", "beside-effort", crate::ui::TRACK_W + 24.0).px(12.0).py(10.0)
        .on_escape(|s: &mut State, tx: &mut rune::Tx| { s.side.menu = None; tx.focus("beside-effort", true); })
        .child(crate::ui::effort_body(s, s.side.effort_stop, levels.len(), crate::ui::TRACK_W, &title, set_effort)))
}

/// The main composer's round button: Send, or Stop while it works (Enter steers or queues then, as there).
fn send_button(s: &State, t: &Theme) -> El {
    let stop = s.side.working;
    let enabled = s.side.session.is_some() && (stop || !s.side.draft.text.trim().is_empty());
    let face = el().key("side-send").role("button").label(if stop { "Stop the chat beside" } else { "Send" }).disabled(!enabled).focusable(enabled).size(40.0, 40.0).radius(20.0).center().shrink_by(0.0)
        .motion(theme::PRESS).press_scale(theme::PILL_PRESS).press_motion(theme::PRESS_DOWN, theme::PRESS_UP);
    let (face, glyph, size, ink) = if stop {
        (face.fill(t.danger.alpha(0.30)).hover(t.danger.alpha(0.40)).border(1.0, t.danger.alpha(0.55)), icons::STOP, 14.0, t.danger)
    } else if enabled {
        (face.fill(t.accent).hover(t.accent_hover), icons::ARROW_UP, 16.0, t.accent_fg)
    } else {
        (face.fill(t.hover()).hover(t.hover()), icons::ARROW_UP, 16.0, t.muted)
    };
    let face = face.child(icon(if stop { "side-stop" } else { "side-arrow" }, glyph, size, ink)
        .transition(Transition::scale(0.85).combined(Transition::opacity())).transition_motion(theme::PRESS_DOWN, theme::LEAVE).transition_opacity_motion(theme::PRESS_DOWN, theme::LEAVE));
    if !enabled { return face; }
    crate::ripple::on(face.on_press(stop_or_send), "side-send", 20.0, ink, 0.30)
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
    let name = parent.map_or_else(|| "another chat".to_string(), awui_view::plain_title::plain_title);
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
        card = card.child(row().w_full().justify_end().child(crate::chat_ui::prompt_bubble(s, turn)));
        spaced = true;
    }
    if let Some(process) = &turn.process {
        if !process.steps.is_empty() {
            let key = process.id.clone();
            let open = s.side.process_open.contains(&key);
            let label = process.label.clone();
            // The main transcript's card head: its words, then the chevron at the right edge.
            let mut header = row().w_full().h(40.0).px(12.0).gap(10.0).center_y().radius(12.0).fill(t.card()).border(1.0, t.hairline()).hover(t.hover())
                .role("button").label(label.clone()).expanded(open).focusable(true)
                .on_press(move |s: &mut State| {
                    if !s.side.process_open.remove(&key) { s.side.process_open.insert(key.clone()); }
                })
                .child(text(label).font(theme::heading()).color(if process.live { t.ok } else { t.text }).truncate().min_w(0.0).shrink())
                .child(el().grow(1.0))
                .child(el().size(13.0, 13.0).rotate(if open { std::f32::consts::FRAC_PI_2 } else { 0.0 }).rotate_motion(theme::FOLD_TURN).child(icon("side-process-chevron", icons::CHEVRON_RIGHT, 13.0, t.muted)));
            if spaced { header = header.mt(12.0); }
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
        if spaced { answer = answer.mt(12.0); }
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

/// Two chats of their own beside the main one, the shown one with work in it, for a still.
pub(crate) fn scene_split(s: &mut State) {
    crate::side_tabs_ui::scene(s);
    let mut chat: Value = serde_json::from_str(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json"))).expect("recorded chat");
    chat["chatId"] = "beside".into();
    chat["sessionId"] = "fake-b:9".into();
    chat["harnessId"] = "fake-b".into();
    chat["title"] = "Measure the scroll cost".into();
    chat["capabilities"] = serde_json::json!({"supportsModelSelection":true,"supportsThinkingLevel":true,"supportsSteer":true});
    chat["config"] = serde_json::json!({"model":"fake/tiny","models":[{"key":"fake/tiny","provider":"fake","id":"tiny","name":"Tiny"},{"key":"fake/large","provider":"fake","id":"large","name":"Large"}],"thinkingLevel":"medium","thinkingLevels":["low","medium","high"]});
    s.side.leave();
    s.side.parent = None;
    s.side.beside = vec![Beside { chat: "other".into(), harness: "claude".into(), title: "Rename the settings module".into(), ..Default::default() }];
    s.side.session = Some(session::Session::recorded("http://127.0.0.1:1", "beside", chat));
    s.side.fold();
    s.keep_beside();
}

/// The effort menu over it, for a still.
pub(crate) fn scene_effort(s: &mut State) {
    scene_split(s);
    toggle_effort(s);
}

/// The list of chats to pick from, for a still.
pub(crate) fn scene_picker(s: &mut State) {
    scene_split(s);
    pick_another(s);
}

/// The form with another harness picked, for a still.
pub(crate) fn scene_pick(s: &mut State) {
    s.side_question.parent.harness = "fake".into();
    s.side_question.pick = SidePick { harness: "fake-b".into(), model: Some("fake/tiny".into()), thinking: "low".into() };
    s.side_question.picks = true;
    s.side_question.catalog = serde_json::from_value(serde_json::json!({"models":[{"key":"fake/tiny","provider":"fake","id":"tiny","name":"Tiny"}],"thinkingLevels":["low","medium","high"],"defaultModel":null})).unwrap_or_default();
    s.side_question.text = TextEdit::new("Why did it choose that approach?");
}
