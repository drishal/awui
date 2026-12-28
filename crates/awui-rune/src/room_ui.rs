//! A Board room: the shared room-state fold drives its conversation, consultations and approvals.
//! The composer resolves handles locally and sends member ids, never text the server must guess at.
//! Its snapshot and event stream stay on workers; a room generation discards late answers.

use awui_view::room_mentions::{RoomMember, caret_from_bytes, mention_range, resolve_mentions};
use awui_view::room_state::RoomState;
use rune::{Color, El, GrowthSpec, TextEdit, Transition, col, el, row, text};
use rune_kit::{Markdown, TextInput};

use crate::theme::{self, Theme};
use crate::ui::{icon, icon_button, icons};
use crate::team_ui::{RoomEditorState, RoomReply, RoomStream, room_snapshot, save_room};
use crate::State;

/// A room's speaker, question and consultation answer stay in the portable record's order.
pub fn sample() -> RoomState {
    room_snapshot(serde_json::json!({
        "room": {
            "id": "release", "name": "Release room", "topic": "Review the native Team surfaces before the next build.",
            "workspaceId": "w", "workspaceName": "awui", "archived": false, "leadMemberId": "atlas",
            "members": [
                {"id":"atlas","botId":"atlas","name":"Atlas","handle":"atlas","rank":0,"enabled":true,"canLead":true,"consultable":true,"consultants":["scout"],"accent":null,"harnessId":"pi","model":"deepseek-v4.1-flash","thinkingLevel":"medium","role":"lead"},
                {"id":"scout","botId":"scout","name":"Scout","handle":"scout","rank":1,"enabled":true,"canLead":false,"consultable":true,"consultants":[],"accent":null,"harnessId":"claude","model":"sonnet-4.6","thinkingLevel":"high","role":"research"}
            ],
            "budgets": {"maxDirectResponders":4,"maxInvocations":8,"queueMax":20}
        },
        "records": [
            {"kind":"user","id":"u1","seq":1,"at":1,"turnId":"t1","text":"Check the room's conversation and consultation flow before we ship. @atlas","mentions":["atlas"]},
            {"kind":"bot_run","id":"run1","seq":2,"at":2,"turnId":"t1","memberId":"atlas","invocationId":"i1","status":"done","model":"deepseek-v4.1-flash","items":[
                {"kind":"tool","id":"tool1","name":"read","category":"read","args":"src/room.rs","summary":"Read src/room.rs","status":"done","output":"The shared fold keeps records in sequence order.","paths":["src/room.rs"]},
                {"kind":"assistant","id":"a1","text":"The transcript preserves each run's records. Scout, could you check the mention routing?","thinking":"","streaming":false}
            ],"usage":{"turns":1,"steps":1,"input":3200,"cachedInput":0,"cacheWrite":0,"output":460,"cost":0.012,"unpriced":0},"latencyMs":1200},
            {"kind":"consultation","id":"c1","seq":3,"at":3,"turnId":"t1","fromMemberId":"atlas","toMemberId":"scout","question":"Are handles resolved to member ids before a message is posted?","outcome":"answered"},
            {"kind":"bot_run","id":"run2","seq":4,"at":4,"turnId":"t1","memberId":"scout","invocationId":"i2","consultOf":"c1","status":"done","model":"sonnet-4.6","items":[{"kind":"assistant","id":"a2","text":"Yes. Rank determines completion order; only enabled members resolve. Unknown handles are reported, never silently dropped.","thinking":"","streaming":false}],"usage":{"turns":1,"steps":1,"input":1800,"cachedInput":0,"cacheWrite":0,"output":340,"cost":0.009,"unpriced":0},"latencyMs":800},
            {"kind":"bot_run","id":"run3","seq":5,"at":5,"turnId":"t1","memberId":"atlas","invocationId":"i3","status":"done","model":"deepseek-v4.1-flash","items":[{"kind":"assistant","id":"a3","text":"The flow is ready to check: one room transcript, a fold for the consultation, and a composer that says exactly who will receive the message.","thinking":"","streaming":false}],"usage":{"turns":1,"steps":1,"input":4100,"cachedInput":0,"cacheWrite":0,"output":290,"cost":0.014,"unpriced":0},"latencyMs":900}
        ],
        "activeTurn":null,"queued":[],"pending":[],"usage":{"turns":3,"steps":3,"input":9100,"cachedInput":0,"cacheWrite":0,"output":1090,"cost":0.035,"unpriced":0},"lastEventId":5
    }))
}

/// Leave the foreground room viewer, not its running turn. Navigate via the ordinary tab owner
/// so a chat keeps one retained reader and no room stream survives a chat switch.
pub fn leave(s: &mut State) {
    let at = s.tab_lifecycle.active_index();
    let at = if s.tab_lifecycle.state.tabs.get(at).and_then(|tab| tab.room_id.as_deref()) == Some(s.room_id().as_str()) { at.saturating_sub(1) } else { at };
    s.room_ui.view = false;
    s.room_stream = None;
    s.team.active_room = None;
    s.room_ui.state = None;
    if s.tab_lifecycle.state.tabs.is_empty() {
        s.tab_lifecycle.state.active = -1;
        s.sync_tab_projection();
        s.show_start();
        return;
    }
    s.activate_tab(at);
}

pub fn edit_room(s: &mut State) {
    let Some(room)=s.room_ui.state.clone() else{return};
    let budgets=awui_view::room_state::budgets_of(&room.room);
    let n=|key:&str|TextEdit::new(budgets[key].as_f64().map_or_else(String::new,|v|v.to_string()));
    s.room_ui.editor=RoomEditorState {open:true,creating:false,name:TextEdit::new(room.room["name"].as_str().unwrap_or("")),topic:TextEdit::new(room.room["topic"].as_str().unwrap_or("")),workspace:room.room["workspaceId"].as_str().unwrap_or("").into(),lead:room.room["leadMemberId"].as_str().unwrap_or("").into(),archived:room.room["archived"].as_bool().unwrap_or(false),direct:n("maxDirectResponders"),consults:n("maxConsultRequests"),invocations:n("maxInvocations"),per_member:n("maxInvocationsPerMember"),cost:n("maxCost"),..Default::default()};
}

pub fn new_room(s: &mut State) {
    s.room_ui.editor=RoomEditorState {open:true,creating:true,direct:rune::TextEdit::new("4"),consults:rune::TextEdit::new("4"),invocations:rune::TextEdit::new("8"),per_member:rune::TextEdit::new("3"),workspace:s.routines.projects.first().map(|project|project.0.clone()).unwrap_or_else(||"w".into()),..Default::default()};
}

/// Add one bot to a new room's drafts, handle from its name (the web's `add`).
fn draft_add(s: &mut State, bot_id: String) {
    if s.room_ui.editor.drafts.iter().any(|draft| draft.bot_id == bot_id) { return; }
    let name = s.team.bots.as_ref().and_then(|bots| bots.iter().find(|bot| bot.id == bot_id)).map_or_else(|| bot_id.clone(), |bot| bot.name.clone());
    s.room_ui.editor.drafts.push(crate::team_ui::RoomDraftMember { bot_id, handle: TextEdit::new(awui_view::room_mentions::handle_from(&name)), can_lead: true });
}

fn draft_move(s: &mut State, index: usize, dir: i32) {
    let to = index as i32 + dir;
    if to < 0 || to as usize >= s.room_ui.editor.drafts.len() { return; }
    s.room_ui.editor.drafts.swap(index, to as usize);
}

fn draft_drop(s: &mut State, bot_id: &str) {
    s.room_ui.editor.drafts.retain(|draft| draft.bot_id != bot_id);
    if s.room_ui.editor.lead == bot_id { s.room_ui.editor.lead.clear(); }
}

pub fn open(s: &mut State, id: &str) {
    if s.room_ui.view && s.team.active_room.as_deref() == Some(id) {
        s.team.sidebar = true;
        return;
    }
    s.cancel_splash();
    if s.room_ui.view {
        s.room_ui.view = false;
        s.room_stream = None;
        s.team.active_room = None;
    } else {
        s.capture_tab_session();
    }
    s.team.sidebar = true;
    if s.base.is_none() && s.team.bots.is_none() { s.team = crate::team_ui::TeamState::sample(); }
    let title = s.team.rooms.as_ref().and_then(|rooms| rooms.iter().find(|room| room.id == id)).map(|room| room.name.clone()).unwrap_or_else(|| "Room".into());
    s.tab_lifecycle.select_room(id, &title);
    s.sync_tab_projection();
    s.team.active_room = Some(id.into());
    s.close_file();
    s.file_open = None;
    s.room_ui.view = true;
    s.room_stream = None;
    s.room_ui.draft.focused = true;
    s.draft.focused = false;
    s.tab_lifecycle.save(&mut s.prefs);
    s.room_ui.error = None;
    if s.base.is_none() {
        s.room_ui.state = Some(sample());
        crate::room_members_ui::seed_handles(s);
        s.room_ui.open_consults.insert("c1".into());
        return;
    }
    s.room_ui.state = None;
    s.room_ui.error = None;
    s.room_seq = s.room_seq.wrapping_add(1);
    let seq = s.room_seq;
    let Some(base) = s.base.clone() else { return };
    let (tx, rx) = std::sync::mpsc::channel();
    s.room_rx = Some(rx);
    let id = id.to_string();
    std::thread::spawn(move || {
        let result = awui_client::Client::new(&base).and_then(|client| client.room(&id)).map_err(|e| e.to_string());
        let _ = tx.send(RoomReply::Snapshot { seq, value: result });
    });
}

/// Project the room fold's pending requests into the cards the room draws, and sweep typed state
/// the snapshot no longer owns (`Drafts::retain`): an answer never crosses to a request that is
/// no longer waiting, and a form's document is fetched once per id, on a worker thread.
pub fn room_pending(s: &mut State) {
    s.room_ui.pending = s.room_ui.state.as_ref().map(crate::team_ui::room_requests).unwrap_or_default();
    let ids: std::collections::HashSet<&str> = s.room_ui.pending.iter().map(|entry| entry.id.as_str()).collect();
    // The focused front request keeps the focus it was given until the next one comes forward.
    if s.room_ui.focused.as_ref().is_some_and(|id| !ids.contains(id.as_str())) { s.room_ui.focused = None; }
    // Typed state the snapshot no longer owns dies with its request: an answer never crosses to
    // a request that is no longer waiting, and a stale form channel cannot feed a newer one.
    s.room_ui.answers.retain(|id, _| ids.contains(id.as_str()));
    s.room_ui.form_rx.retain(|id, _| ids.contains(id.as_str()));
    s.room_ui.form_documents.retain(|id, _| ids.contains(id.as_str()));
    s.room_ui.form_fields.retain(|id, _| ids.contains(id.as_str()));
    s.room_ui.form_checks.retain(|id, _| ids.contains(id.as_str()));
    s.room_ui.form_others.retain(|id, _| ids.contains(id.as_str()));
    for (id, reply) in std::mem::take(&mut s.room_ui.form_rx) {
        match reply.try_recv() {
            Ok(source) => { s.room_ui.form_documents.insert(id, source); },
            Err(std::sync::mpsc::TryRecvError::Empty) => { s.room_ui.form_rx.insert(id, reply); },
            Err(std::sync::mpsc::TryRecvError::Disconnected) => { s.room_ui.form_documents.insert(id, crate::request_ui::FormSource::Unavailable("The form did not answer. Ask again from its own chat.".into())); },
        }
    }
    s.room_ui.seed_answers();
    for entry in s.room_ui.pending.iter() {
        if !matches!(entry.request.kind, crate::model::RequestKind::Form) { continue; }
        if s.room_ui.form_rx.contains_key(entry.id.as_str()) || s.room_ui.form_documents.contains_key(entry.id.as_str()) { continue; }
        let Some(base) = s.base.clone() else { continue; };
        let (tx, rx) = std::sync::mpsc::channel::<crate::request_ui::FormSource>();
        s.room_ui.form_rx.insert(entry.id.clone(), rx);
        s.room_ui.form_documents.insert(entry.id.clone(), crate::request_ui::FormSource::Loading);
        let room_id = s.room_id();
        let request_id = entry.id.clone();
        std::thread::spawn(move || {
            // The room form route selects its own chat by the request's invocation prefix; the
            // composite `<invocationId>:<requestId>` id is what the answer and form routes take.
            let source = match awui_client::Client::new(base.as_str()) {
                Ok(client) => match client.room_form_document(room_id.as_str(), request_id.as_str()) {
                    Ok(html) => crate::request_ui::FormSource::Ready(awui_view::interaction_form::parse_native_form(&html)),
                    Err(error) => crate::request_ui::FormSource::Unavailable(error.to_string()),
                },
                Err(error) => crate::request_ui::FormSource::Unavailable(error.to_string()),
            };
            let _ = tx.send(source);
        });
    }
}

pub fn apply(s: &mut State, reply: RoomReply) -> bool {
    let seq = match &reply { RoomReply::Snapshot { seq, .. } | RoomReply::Event { seq, .. } | RoomReply::Failed { seq, .. } | RoomReply::Sent { seq, .. } | RoomReply::RoomEdited { seq, .. } | RoomReply::Exported { seq, .. } | RoomReply::SentText { seq } => *seq };
    if seq != s.room_seq { return false; }
    if let RoomReply::Exported { value, .. } = reply {
        if s.room_ui.busy == Some("export") { s.room_ui.busy = None; }
        match value {
            Ok(export) => s.room_ui.export_wanted = Some(export),
            Err(error) => s.room_ui.error = Some(error),
        }
        return true;
    }
    if let RoomReply::RoomEdited { seq, value } = reply {
        if seq != s.room_seq { return false; }
        match value {
            Ok(snapshot) => {
                s.room_ui.busy=None;
                let id=snapshot["room"]["id"].as_str().unwrap_or(s.room_id().as_str()).to_string();
                let fresh = room_snapshot(snapshot);
                s.room_ui.busy = None;
                s.room_ui.editor.busy = false;
                s.room_ui.editor.open = false;
                s.tab_lifecycle.room_named(&id, fresh.room["name"].as_str().unwrap_or("Room"));
                s.room_ui.state = Some(fresh);
                crate::room_members_ui::after_room(s);
                s.sync_tab_projection();
            }
            Err(error) => {s.room_ui.busy=None;s.room_ui.editor.busy=false;s.room_ui.members.notice=Some(error.clone());s.room_ui.editor.error=Some(error);}
        }
        return true;
    }
    match reply {
        RoomReply::Snapshot { value: Ok(snapshot), .. } => {
            // A reconciled snapshot is a new stream generation: the old connection and its receiver cannot feed it again.
            s.room_stream = None;
            s.room_rx = None;
            s.room_ui.stream_failed = None;
            let fresh = room_snapshot(snapshot);
            s.tab_lifecycle.room_named(&fresh.room_id, fresh.room["name"].as_str().unwrap_or("Room"));
            s.room_ui.state = Some(fresh);
            crate::room_members_ui::after_room(s);
            room_pending(s);
            s.sync_tab_projection();
            if let Some(base) = s.base.clone() {
                let (tx, rx) = std::sync::mpsc::channel();
                s.room_rx = Some(rx);
                if let Ok(client) = awui_client::Client::new(&base) {
                    let stop = client.interrupter();
                    let room_id = s.room_id();
                    let last_event_id = s.room_ui.state.as_ref().map(|room| room.last_event_id as u64);
                    let worker = std::thread::spawn(move || {
                        let Ok(mut stream) = client.room_events_from(&room_id, last_event_id) else { let _ = tx.send(RoomReply::Failed { seq, error: "Could not open the room stream.".into() }); return; };
                        loop {
                            match stream.next_event() {
                                Ok(Some(event)) => if tx.send(RoomReply::Event { seq, events: vec![event] }).is_err() { break },
                                Ok(None) => {}
                                Err(error) => { let _ = tx.send(RoomReply::Failed { seq, error: error.to_string() }); std::thread::park_timeout(std::time::Duration::from_millis(500)); let value = client.room(&room_id).map_err(|e| e.to_string()); if tx.send(RoomReply::Snapshot { seq, value }).is_err() { break; } }
                            }
                        }
                    });
                    s.room_stream = Some(RoomStream { stop, worker: Some(worker) });
                }
            }
        }
        RoomReply::Snapshot { value: Err(error), .. } => s.room_ui.error = Some(error),
        RoomReply::Event { events, .. } => {
            s.room_ui.state = awui_view::room_state::apply_events(s.room_ui.state.as_ref(), &events);
            room_pending(s);
        }
        RoomReply::Failed { error, .. } => s.room_ui.stream_failed = Some(error),
        RoomReply::Sent { value: Ok(_), .. } => { s.room_ui.busy = None; }
        RoomReply::SentText { .. } => { s.room_ui.draft.text.clear(); s.room_ui.draft.focus = 0; s.room_ui.draft.anchor = 0; }
        RoomReply::Sent { value: Err(error), .. } => { s.room_ui.error = Some(error); s.room_ui.busy = None; }
        RoomReply::RoomEdited { .. } | RoomReply::Exported { .. } => {},
    }
    true
}

fn value<'a>(value: &'a serde_json::Value, key: &str) -> &'a str { value.get(key).and_then(serde_json::Value::as_str).unwrap_or("") }
fn members(room: &RoomState) -> Vec<RoomMember> {
    room.room["members"].as_array().into_iter().flatten().filter_map(|member| serde_json::from_value(member.clone()).ok()).collect()
}

pub fn caret_from_bytes_for(s: &State) -> usize { caret_from_bytes(&s.room_ui.draft.text, s.room_ui.draft.focus) }

/// A header with the room's own facts, not the chat's Review and tool buttons:
/// the project crumb and name, then the subtitle's status, bots and token spend
/// with the Room tag (`RoomHeader.tsx`, `App.tsx`'s room header). On a phone it
/// takes the chat header's two lines: title and actions on the first, the
/// facts and tag on the second, so no word is ellipsised away.
pub fn header(s: &State) -> El {
    let t = &s.theme;
    let name = s.room_ui.state.as_ref().map_or("Opening room…", |room| value(&room.room, "name"));
    let project = s.room_ui.state.as_ref().map_or("", |room| value(&room.room, "workspaceName"));
    let (status, facts, archived) = crate::room_actions_ui::head_sub(s);
    let tag = |key: &str, label: &str, ink: Color, fill: Color, edge: Color| {
        row().key(key.to_string()).h(30.0).px(10.0).radius(15.0).center_y().fill(fill).border(1.0, edge).child(text(label.to_string()).font(theme::label()).color(ink))
    };
    let room_tag = tag("room-tag", "Room", t.text_2, t.hover(), t.hairline());
    let archived_tag = archived.then(|| tag("room-archived-tag", "Archived", t.warn, t.warn.alpha(0.14), t.warn.alpha(0.4)));
    // The web's worded Members button (`btn btn-small room-members-open`), then
    // the icon tools in the web's order: Edit, Copy room link, Export, then
    // this surface's own Back.
    // This header's own laid-out width (the chat header's memo never fills here).
    let width = rune::memo::layout_with("room-header", |r| r[2]).map(f64::from).or_else(crate::header_ui::header_width);
    let two_line = awui_view::header_identity::two_line_phone(width);
    // On a phone Members goes to its icon and the spend head is hidden
    // (board.css max-width 640), as a phone chat's header keeps less.
    let members_action = if two_line {
        row().key("room-members").size(28.0, 28.0).radius(8.0).center().role("button").label("Room members").expanded(s.room_ui.members_open).focusable(true).fill(if s.room_ui.members_open { t.active() } else { Color::TRANSPARENT }).hover(t.hover()).on_press(|s: &mut State| { s.room_ui.members_open = !s.room_ui.members_open; if s.room_ui.members_open { s.file_open = None; s.ctx_open = false; } }).child(icon("room-members-glyph", icons::AGENTS, 14.0, t.muted))
    } else {
        row().key("room-members").h(28.0).px(9.0).gap(6.0).radius(8.0).center_y().role("button").label("Room members").expanded(s.room_ui.members_open).focusable(true).fill(if s.room_ui.members_open { t.active() } else { Color::TRANSPARENT }).hover(t.hover()).on_press(|s: &mut State| { s.room_ui.members_open = !s.room_ui.members_open; if s.room_ui.members_open { s.file_open = None; s.ctx_open = false; } }).child(icon("room-members-glyph", icons::AGENTS, 14.0, t.muted)).child(text("Members").font(theme::label()).color(t.text_2))
    };
    let actions: Vec<El> = vec![
        members_action,
        icon_button("room-edit", icons::EDIT, "Edit room", t.muted, t).on_press(edit_room),
        icon_button("room-copy-link", icons::LINK, "Copy room link", t.muted, t).on_press(crate::room_actions_ui::copy_room_link),
        icon_button("room-export", icons::DOWNLOAD, "Export as Markdown", t.muted, t).on_press(crate::room_actions_ui::export_room),
        icon_button("room-back", icons::CHEVRON_LEFT, "Back to chats", t.muted, t).on_press(leave),
    ];
    // No sidebar toggle here either (the sidebar's own header keeps it); the zero-size
    // stand-in keeps the header's node count — see ui.rs chat_header for why.
    let stand_in = el().key("sidebar-toggle").size(0.0, 0.0).child(el().size(0.0, 0.0));
    let title = text(name.to_string()).font(theme::row_title()).color(t.text).truncate().min_w(0.0).shrink();
    if two_line {
        // The chat phone header's shape: the title takes the first line whole
        // beside the tools, and the crumb and facts share the second.
        let line1 = row().key("room-header-line1").h(28.0).gap(8.0).center_y().child(stand_in)
            .children(crate::open_chats_ui::header_button(s)).child(title).child(el().grow(1.0)).children(actions);
        let mut line2 = row().key("room-header-line2").min_h(30.0).pl(8.0).gap(7.0).center_y().min_w(0.0)
            .child(text(if project.is_empty() { "awui" } else { project }).font(theme::small()).color(t.muted).truncate().max_w(72.0).shrink_by(1.0))
            .child(text(status.clone()).font(theme::label()).color(if status == "Idle" { t.muted } else { t.accent }).truncate())
            .child(text(facts.split(" · ").next().unwrap_or(&facts).to_string()).font(theme::label()).color(t.muted).truncate().min_w(0.0).shrink())
            .child(room_tag);
        if let Some(tag) = archived_tag { line2 = line2.child(tag); }
        return col().key("room-header").w_full().px(12.0).pt(6.0).pb(6.0).gap(2.0).child(line1).child(line2);
    }
    let mut head = row().key("room-header").w_full().h(44.0).px(12.0).gap(8.0).center_y()
        .child(stand_in)
        .children(crate::open_chats_ui::header_button(s))
        .child(text(if project.is_empty() { "awui" } else { project }).font(theme::small()).color(t.muted).truncate())
        .child(text("/").font(theme::small()).color(t.faint()))
        .child(title)
        .child(text(status.clone()).font(theme::label()).color(if status == "Idle" { t.muted } else { t.accent }).truncate())
        .child(text(facts).font(theme::label()).color(t.muted).truncate())
        .child(room_tag);
    if let Some(tag) = archived_tag { head = head.child(tag); }
    head.child(el().grow(1.0)).children(actions)
}

/// The room column's width: the chat column's cap clamped to this pane, so a
/// phone pane never centres a 960px column wider than itself (the chat
/// transcript clamps its scroller the same way). Falls back to the cap until
/// the centre box has been laid out once.
fn room_col_width(s: &State) -> f32 {
    let cap = crate::ui::chat_col(s);
    rune::memo::layout_with("centre", |r| r[2]).map_or(cap, |w| cap.min(w.max(0.0)))
}

pub fn body(s: &State) -> El {
    let t = &s.theme;
    let mut result = col().key("room-view").w_full().grow(1.0).min_h(0.0).items_center();
    let Some(room) = s.room_ui.state.as_ref() else {
        return result.child(text(s.room_ui.error.as_deref().unwrap_or("Opening the room…").to_string()).font(theme::small()).color(t.muted).py(24.0));
    };
    if let Some(topic) = room.room["topic"].as_str().filter(|topic| !topic.is_empty()) {
        result = result.child(text(topic.to_string()).font(theme::small()).color(t.muted).w_full().min_w(0.0).max_w(room_col_width(s)).px(12.0).py(6.0).wrap());
    }
    let mut transcript = col().key("room-transcript").w_full().min_w(0.0).max_w(crate::ui::chat_col(s)).gap(18.0).growth(GrowthSpec::default());
    let queued: Vec<&str> = room.queued.iter().filter_map(|turn| turn["id"].as_str()).collect();
    for record in &room.records {
        if record["kind"].as_str() == Some("user") && queued.contains(&record["turnId"].as_str().unwrap_or("")) { continue; }
        transcript = match record["kind"].as_str() {
            Some("user") => transcript.child(user_message(t, record, room, room_col_width(s))),
            Some("bot_run") if record["consultOf"].is_null() => transcript.child(run_card(s, record, room)),
            Some("consultation") => transcript.child(consultation(s, record, room)),
            Some("notice") => transcript.child(row().key(format!("notice-{}", value(record,"id"))).w_full().min_w(0.0).gap(8.0).child(icon("notice", icons::INFO, 14.0, t.warn)).child(text(value(record,"text").to_string()).font(theme::small()).color(t.text_2).wrap().grow(1.0).min_w(0.0))),
            _ => transcript,
        };
    }
    for live in awui_view::room_state::live_invocations(room) {
        let mut card = col().key(format!("live-{}", value(&live,"invocationId"))).w_full().gap(8.0)
            .child(row().gap(8.0).center_y().child(crate::indicator::indicator(icon("live-rays",icons::RAYS,12.0,t.accent), rune::LoopSpec::rotation(2.6))).child(text("A bot is working…").font(theme::heading()).color(t.text)));
        for item in live["items"].as_array().into_iter().flatten() {
            if item["kind"].as_str() == Some("assistant") { card = card.child(Markdown::new(value(item,"text")).build(&s.kit).key(format!("live-reply-{}",value(item,"id")))); }
            if item["kind"].as_str() == Some("tool") { card = card.child(text(value(item,"summary").to_string()).font(theme::small()).color(t.text_2).wrap().min_w(0.0)); }
        }
        transcript = transcript.child(card);
    }
    result = result.child(col().key("room-scroll").w_full().max_w(room_col_width(s)).grow(1.0).min_h(0.0).items_center().scroll(rune::ScrollSpec { stick_bottom: true }).px(12.0).py(14.0).child(transcript));
    for turn in &room.queued {
        let id = value(turn, "id").to_string();
        result = result.child(row().key(format!("queued-{id}")).w_full().min_w(0.0).max_w(room_col_width(s)).px(12.0).py(6.0).gap(8.0).center_y().child(text("Queued").font(theme::label()).color(t.accent)).child(text(value(turn,"text").to_string()).font(theme::small()).color(t.text_2).truncate().grow(1.0).min_w(0.0)).child(crate::github_ui::button(s, &format!("queue-cancel-{id}"), "Cancel", rune_kit::ButtonVariant::Ghost, move |s| s.room_stop(Some(id.clone())))));
    }
    // The room's pending cards (`RoomView.tsx`'s `room-approvals`): the shared request card draws
    // each one — confirmation, choice with optionDetails labels, nested input/editor/form — with
    // its queued depth behind it. The room's own answers route through `room_answer`, never the
    // ordinary chat's session, so the card's callbacks are room-specific hooks on the State.
    for (index, entry) in s.room_ui.pending.iter().enumerate() {
        if index > 0 { break; }
        // One card at a time, as the web's stack draws it: the front request's card, with the
        // queued depth behind it. A receipt refusal leaves the pending list untouched, so the
        // queue keeps its index and no card is skipped.
        result = result.child(crate::room_request_ui::card(s, entry, s.room_ui.pending.len()));
    }
    result.child(composer(s))
}

fn user_message(t: &Theme, record: &serde_json::Value, room: &RoomState, col_width: f32) -> El {
    let mentions = record["mentions"].as_array().into_iter().flatten().filter_map(|id| id.as_str()).filter_map(|id| awui_view::room_state::find_member(Some(&room.room), id)).map(|member| format!("@{}", value(&member,"handle"))).collect::<Vec<_>>().join(" ");
    col().key(format!("user-{}", value(record,"id"))).w_full().gap(3.0)
        .child(row().w_full().min_w(0.0).justify_end().child(col().max_w(640.0f32.min((col_width - 24.0).max(0.0))).min_w(0.0).px(16.0).py(10.0).radius(14.0).fill(t.bubble()).border(1.0,t.hairline_strong()).child(text(value(record,"text").to_string()).font(theme::body()).color(t.text).wrap().w_full().min_w(0.0))))
        .child(row().w_full().justify_end().child(text(if mentions.is_empty() { "to the lead".into() } else { mentions }).font(theme::label()).color(t.muted).min_w(0.0)))
}

fn member(room: &RoomState, id: &str) -> serde_json::Value { awui_view::room_state::find_member(Some(&room.room), id).unwrap_or_default() }
fn run_card(s: &State, record: &serde_json::Value, room: &RoomState) -> El {
    let t = &s.theme;
    let member = member(room, value(record,"memberId"));
    let name = if member.is_null() { "A removed member" } else { value(&member,"name") };
    let status = value(record,"status");
    let (word, ink) = match status { "running" => ("Working",t.accent), "done" => ("Done",t.ok), "failed" => ("Failed",t.danger), _ => ("Stopped",t.muted) };
    let model = value(record,"model").split('/').next_back().unwrap_or("").to_string();
    let mut card = col().key(format!("run-{}", value(record,"id"))).w_full().gap(8.0)
        .child(row().w_full().gap(8.0).center_y().child(el().size(6.0,6.0).radius(3.0).fill(if status == "running" { t.accent } else { t.muted })).child(text(name).font(theme::heading()).color(t.text)).child(text(value(&member,"role").to_string()).font(theme::label()).color(t.muted)).child(el().grow(1.0)).child(text(model).font(theme::label()).color(t.muted)).child(text(word).font(theme::label()).color(ink)));
    for item in record["items"].as_array().into_iter().flatten() {
        card = match item["kind"].as_str() {
            Some("assistant") => card.child(Markdown::new(value(item,"text")).selectable(true).build(&s.kit).key(format!("reply-{}", value(item,"id")))),
            Some("tool") => {
                let key = format!("room-tool-{}",value(item,"id"));
                let open = s.is_open(&key);
                let row_ = row().key(format!("{key}-head")).w_full().min_h(36.0).px(10.0).radius(10.0).gap(8.0).center_y().role("button").label(value(item,"summary").to_string()).expanded(open).focusable(true).fill(t.card()).hover(t.hover()).on_press(move |s: &mut State| s.toggle(&key)).child(icon("tool",icons::TOOL,14.0,t.muted)).child(text(value(item,"summary").to_string()).font(theme::small()).color(t.text).truncate().grow(1.0).min_w(0.0)).child(icon("chev",icons::CHEVRON_DOWN,12.0,t.muted));
                if open { card.child(col().w_full().child(row_).child(text(value(item,"output").to_string()).font(theme::mono_small()).color(t.text_2).wrap().min_w(0.0).px(12.0).py(8.0)).transition(Transition::opacity()).transition_motion(theme::ENTER, theme::LEAVE)) } else { card.child(row_) }
            }
            _ => card,
        };
    }
    if let Some(error) = record["error"].as_str() { card = card.child(text(error.to_string()).font(theme::small()).color(t.danger).wrap().w_full().min_w(0.0)); }
    if status == "running" && record["items"].as_array().is_none_or(Vec::is_empty) { card = card.child(text("Waiting for the first output…").font(theme::small()).color(t.muted).min_w(0.0)); }
    card
}

fn consultation(s: &State, record: &serde_json::Value, room: &RoomState) -> El {
    let t = &s.theme;
    let id = value(record,"id").to_string();
    let open = s.room_ui.open_consults.contains(&id);
    let from = member(room,value(record,"fromMemberId"));
    let to = member(room,value(record,"toMemberId"));
    let status = if value(record,"outcome") == "answered" { "answered" } else { "waiting" };
    let mut body = col().key(format!("consult-{id}")).w_full().radius(10.0).fill(t.card()).border(1.0,t.hairline())
        .child(row().w_full().h(36.0).px(10.0).gap(8.0).center_y().role("button").label(format!("{} asked {}",value(&from,"name"),value(&to,"name"))).expanded(open).focusable(true).hover(t.hover()).on_press(move |s: &mut State| { if !s.room_ui.open_consults.remove(&id) { s.room_ui.open_consults.insert(id.clone()); } }).child(icon("consult-chevron",icons::CHEVRON_DOWN,12.0,t.muted).rotate(if open { 0.0 } else { -90f32.to_radians() }).rotate_motion(theme::FOLD_TURN)).child(text(format!("{} asked {}",value(&from,"name"),value(&to,"name"))).font(theme::small()).color(t.text_2).grow(1.0).truncate()).child(text(status).font(theme::label()).color(if status == "answered" { t.ok } else { t.accent })));
    if open {
        body = body.child(col().w_full().px(12.0).pb(10.0).gap(8.0).child(text(value(record,"question").to_string()).font(theme::small()).color(t.muted).wrap().min_w(0.0)).transition(Transition::opacity()).transition_motion(theme::ENTER, theme::LEAVE));
        for run in room.records.iter().filter(|run| run["consultOf"].as_str() == Some(value(record,"id"))) { body = body.child(col().w_full().px(12.0).pb(10.0).child(run_card(s, run, room))); }
    }
    body
}

/// The number of matches at or after `i`, so the index never exceeds the list it indexes.
fn matches_len_or(matches: &[awui_view::room_mentions::RoomMember], i: usize) -> usize {
    if matches.is_empty() { 0 } else { matches.len().saturating_sub(1).max(i) }
}

/// The room menu's pure keyboard decider (`RoomComposer.tsx`'s card `onKeyDown`, exactly as the
/// chat composer's `mention_ui::menu_key` decides): ArrowUp/ArrowDown move within the token's
/// range, Tab and a full typed Enter complete the active member, Escape dismisses once per token.
/// The index wraps; a modified chord (⌃⌘⌥) is never claimed. `complete` says whether Enter should
/// still send, so a menu key never double-fires a room send.
pub fn room_menu_key(s: &mut State, ev: &rune::KeyEvent, tx: &mut rune::Tx, member_count: usize, complete: impl FnOnce(&mut State, &mut rune::Tx) -> bool) -> bool {
    if member_count == 0 || s.room_ui.mention_dismissed { return false; }
    match &ev.key {
        rune::Key::Escape => { s.room_ui.mention_dismissed = true; true }
        rune::Key::Up if !ev.mods.ctrl && !ev.mods.cmd && !ev.mods.alt => { s.room_ui.mention_index = s.room_ui.mention_index.checked_sub(1).unwrap_or(member_count.saturating_sub(1)); true }
        rune::Key::Down if !ev.mods.ctrl && !ev.mods.cmd && !ev.mods.alt => { s.room_ui.mention_index = (s.room_ui.mention_index + 1) % member_count; true }
        rune::Key::Tab if !ev.mods.shift => complete(s, tx),
        rune::Key::Enter if !ev.mods.shift => complete(s, tx),
        _ => false,
    }
}

/// Commit the active member into the draft at the token's range (the pure half of
/// `main.rs`'s coordinator-owned `room_mention`): the typed token is replaced with
/// `@handle ` and the caret lands after the trailing space. `mention_at`/`caret`
/// update in one `replace_text`, and Escape's one-shot dismissal resets with the
/// next token change (the seed key in the poll), so ArrowUp/Down/Enter/Tab/Escape
/// reset per token exactly as the chat menu does.
pub fn apply_mention(s: &mut State, handle: &str) {
    let caret = caret_from_bytes_for(s);
    let Some(range) = mention_range(&s.room_ui.draft.text, caret) else { return };
    let next = awui_view::room_mentions::insert_mention(&s.room_ui.draft.text, &range, handle);
    // TextEdit's caret is a byte index; a UTF-16 caret would land mid-codepoint in non-ASCII drafts.
    s.room_ui.draft.replace_text(next.text);
    s.room_ui.draft.set_caret(awui_view::strings::utf16_to_byte(&s.room_ui.draft.text, next.caret));
    s.room_ui.mention_dismissed = true;
    s.room_ui.mention_index = 0;
}

/// Reset the one-shot dismissal when the draft's leading token changed (the web's
/// `menuDismissed` reset lives in a useEffect keyed on the query strings); the room
/// keeps its own seed so an ordinary chat's composer never shares this reset.
pub fn room_mention_seed(s: &mut State) -> bool {
    let seed: String = s.room_ui.draft.text.split(char::is_whitespace).next().unwrap_or("").chars().take(64).collect();
    if seed == s.room_ui.mention_seed { return false; }
    s.room_ui.mention_seed = seed;
    s.room_ui.mention_dismissed = false;
    s.room_ui.mention_index = 0;
    true
}

fn room_mention_key(s: &mut State, ev: &rune::KeyEvent, tx: &mut rune::Tx) -> bool {
    if let Some(room) = s.room_ui.state.as_ref() {
        if let Some(range) = mention_range(&s.room_ui.draft.text, caret_from_bytes_for(s)) {
            if matches!(ev.key, rune::Key::Escape) && !s.room_ui.mention_dismissed {
                s.room_ui.mention_dismissed = true;
                return true;
            }
            if !s.room_ui.mention_dismissed {
                let matches = awui_view::room_mentions::match_members(&members(room), &range.query).into_iter().take(6).collect::<Vec<_>>();
                if !matches.is_empty() {
                    let picked = s.room_ui.mention_index.min(matches.len() - 1);
                    return room_menu_key(s, ev, tx, matches.len(), |s, _tx| {
                        if let Some(member) = matches.get(picked) { apply_mention(s, &member.handle); }
                        true
                    });
                }
            }
        }
    }
    false
}

fn composer(s: &State) -> El {
    let t = &s.theme;
    let Some(room) = s.room_ui.state.as_ref() else { return el() };
    let members = members(room);
    let resolved = resolve_mentions(&s.room_ui.draft.text, &members);
    let field = TextInput::new(&s.room_ui.draft).label("Message the room").plain().width(None).placeholder("Message the lead, or @mention another bot…").on_edit(|s: &mut State| &mut s.room_ui.draft).on_submit(|s: &mut State, _tx: &mut rune::Tx| s.room_send()).on_key(|s, ev, tx| room_mention_key(s, ev, tx)).build(&s.kit).key("room-input");
    let mut out = col().key("room-composer").w_full().min_w(0.0).max_w(room_col_width(s)).px(12.0).pb(12.0).gap(6.0);
    let caret = caret_from_bytes_for(s);
    if let Some(range) = mention_range(&s.room_ui.draft.text, caret) {
        if !s.room_ui.mention_dismissed {
            let matches = awui_view::room_mentions::match_members(&members, &range.query);
            // The room menu stays up on an empty result (the web's "No matching member." words),
            // so Escape and the arrows still answer while the person narrows the token.
            let mut menu = col().key("room-mentions").w_full().max_w(360.0).padding(6.0).gap(2.0).radius(14.0).fill(t.raised()).border(1.0,t.hairline()).shadow(16.0,28.0,t.bg.alpha(0.55)).transition(theme::pop_up()).transition_motion(theme::SPRING_ANIM,theme::LEAVE);
            if matches.is_empty() {
                menu = menu.child(text(format!("No member matches @{}", range.query)).font(theme::small()).color(t.muted).px(12.0).py(8.0));
            }
            for (i, member) in matches.iter().cloned().take(6).enumerate() {
                let handle = member.handle.clone();
                // The active option's unique selection styles and accessible active
                // description, exactly as the chat mention menu draws them
                // (`mention_ui.rs`'s `a11y_selected` row): the chosen row wears the
                // active wash and its `aria-selected` marks the Tab stop.
                let chosen = i == s.room_ui.mention_index.min(matches_len_or(&matches, i));
                menu = menu.child(row().key(format!("mention-{}",member.id)).w_full().h(36.0).px(10.0).gap(8.0).radius(8.0).center_y().role("option").label(format!("Mention @{}",member.handle)).a11y_selected(chosen).focusable(true).fill(if chosen { t.active() } else { Color::TRANSPARENT }).hover(t.hover()).child(text(format!("@{}",member.handle)).font(theme::body_medium_13()).color(t.text)).child(text(member.extra["name"].as_str().unwrap_or("")).font(theme::label()).color(t.muted)).on_press(move |s: &mut State| { s.room_ui.mention_index = i; crate::room_ui::apply_mention(s, &handle); }));
            }
            out = out.child(menu);
        }
    }
    let lead = members.iter().find(|member| member.id == room.room["leadMemberId"].as_str().unwrap_or(""));
    let label = resolved.ids.iter().filter_map(|id| members.iter().find(|member| &member.id == id)).map(|member| format!("@{}",member.handle)).collect::<Vec<_>>().join(" ");
    let label = if label.is_empty() { lead.map_or_else(|| "No lead selected".into(), |member| format!("To {}", member.extra["name"].as_str().unwrap_or(&member.handle))) } else { label };
    let blocked = room.room["archived"].as_bool() == Some(true) || (resolved.ids.is_empty() && lead.is_none()) || s.room_ui.busy.is_some() || s.room_ui.draft.text.trim().is_empty();
    let mut actions = row().w_full().gap(8.0).center_y().child(text(label).font(theme::label()).color(t.muted)).child(el().grow(1.0));
    if awui_view::room_state::is_live_turn(room.active_turn.as_ref()) {
        actions = actions.child(icon_button("room-stop", icons::STOP, "Stop the room's work", t.danger, t).size(36.0,36.0).fill(t.danger.alpha(0.16)).on_press(|s: &mut State| s.room_stop(None)));
    }
    actions = actions.child(icon_button("room-send",icons::ARROW_UP,"Send to the room",t.accent,t).size(36.0,36.0).fill(t.accent.alpha(0.16)).opacity(if blocked { 0.45 } else { 1.0 }).on_press(|s: &mut State| s.room_send()));
    out = out.child(col().w_full().px(12.0).py(10.0).gap(8.0).radius(16.0).fill(t.card()).border(1.0,t.hairline_strong()).child(field).child(actions));
    if !resolved.unknown.is_empty() { out = out.child(text(format!("No member named @{}; that word will not address anyone.",resolved.unknown[0])).font(theme::label()).color(t.warn)); }
    if let Some(error) = &s.room_ui.error { out = out.child(text(error.clone()).font(theme::small()).color(t.danger).wrap()); }
    out
}

fn editor_field(s: &State,key:&str,label:&str,edit:&TextEdit,set:fn(&mut RoomEditorState)->&mut TextEdit)->El {
    col().key(format!("room-editor-field-{key}")).w_full().gap(4.0)
        .child(text(label.to_string()).font(theme::label()).color(s.theme.muted))
        .child(row().w_full().min_h(32.0).px(10.0).radius(8.0).fill(s.theme.hover()).border(1.0,s.theme.hairline()).child(rune_kit::TextInput::new(edit).plain().width(None).label(label.to_string()).on_edit(move |s: &mut State|set(&mut s.room_ui.editor)).build(&s.kit).key(format!("room-editor-{key}"))))
}

pub fn editor_dialog(s: &State,window:(f32,f32))->El {
    let t=&s.theme;
    let editor=&s.room_ui.editor;
    let editing=!editor.creating&&s.room_ui.state.is_some();
    let mut form=col().key("room-editor-form").w_full().px(18.0).pt(12.0).pb(16.0).gap(12.0);
    form=form.child(editor_field(s,"name","Room name",&editor.name,|editor|&mut editor.name));
    form=form.child(editor_field(s,"topic","Topic",&editor.topic,|editor|&mut editor.topic));
    if !editing {
        let mut projects=col().w_full().gap(6.0).child(text("Project").font(theme::label()).color(t.muted));
        for (id,name) in &s.routines.projects {
            let selected=id==&editor.workspace;
            let id=id.clone();
            projects=projects.child(row().key(format!("room-project-{id}")).h(32.0).px(10.0).radius(8.0).center_y().role("button").label(format!("Use project {name}")).focusable(true).fill(if selected{t.accent.alpha(0.14)}else{Color::TRANSPARENT}).hover(t.hover()).on_press(move |s: &mut State|s.room_ui.editor.workspace=id.clone()).child(text(name.clone()).font(theme::small()).color(if selected{t.accent}else{t.text_2})));
        }
        form=form.child(projects);
        // Draft members (web `RoomEditor`'s `room-drafts`): rank order, a handle
        // field each, the lead marked, move up/down and remove per row.
        let mut list=col().w_full().gap(8.0)
            .child(text("Members").font(theme::label()).color(t.muted))
            .child(text("In rank order. A message with no @mention goes to the lead; consultations are set in Members once the room exists.").font(theme::label()).color(t.muted).wrap());
        let bots=s.team.bots.clone().unwrap_or_default();
        if bots.is_empty() {
            list=list.child(text("A room runs bots, and there are none yet. A bot is a harness, a model, and its instructions.").font(theme::label()).color(t.muted).wrap());
        }
        if editor.drafts.is_empty() {
            list=list.child(text("No members yet: add a bot below. The first one leads until you pick another.").font(theme::label()).color(t.muted).wrap());
        }
        let effective_lead=if editor.drafts.iter().any(|d|d.bot_id==editor.lead){editor.lead.clone()}else{editor.drafts.first().map(|d|d.bot_id.clone()).unwrap_or_default()};
        let mut seen=std::collections::HashSet::new();
        let mut duplicate:Option<String>=None;
        let mut bad:Option<String>=None;
        for d in &editor.drafts {
            if !seen.insert(d.handle.text.to_lowercase()) && duplicate.is_none() { duplicate=Some(d.handle.text.clone()); }
            if !crate::room_members_ui::handle_valid(&d.handle.text) && bad.is_none() { bad=Some(d.handle.text.clone()); }
        }
        for (i,draft) in editor.drafts.iter().enumerate() {
            let bot=bots.iter().find(|bot|bot.id==draft.bot_id);
            let bot_name=bot.map_or_else(||draft.bot_id.clone(),|bot|bot.name.clone());
            let is_lead=draft.bot_id==effective_lead;
            let bid=draft.bot_id.clone();
            let mut row_card=col().key(format!("room-draft-{}",draft.bot_id)).w_full().gap(8.0).px(12.0).py(12.0).radius(10.0).fill(t.card()).border(1.0,t.hairline());
            let mut head=row().key(format!("room-draft-head-{}",draft.bot_id)).w_full().gap(8.0).center_y()
                .child(text(format!("{}",i+1)).font(theme::label()).color(t.muted))
                .child(el().size(8.0,8.0).radius(4.0).fill(t.accent))
                .child(text(bot_name.clone()).font(theme::heading()).color(t.text).truncate().min_w(0.0));
            if let Some(bot)=bot { if !bot.harness_id.clone().unwrap_or_default().is_empty() { head=head.child(row().h(20.0).px(7.0).radius(10.0).center_y().fill(t.hover()).border(1.0,t.hairline()).child(text(bot.harness_id.clone().unwrap()).font(theme::label()).color(t.text_2))); } }
            head=head.child(el().grow(1.0));
            let lead_id=bid.clone();
            head=head.child(row().key(format!("room-draft-lead-{}",draft.bot_id)).h(28.0).px(9.0).radius(8.0).center_y().role("button").label(format!("Make {bot_name} the lead")).focusable(true).fill(if is_lead{t.accent.alpha(0.14)}else{Color::TRANSPARENT}).border(1.0,if is_lead{t.accent.alpha(0.5)}else{t.hairline()}).hover(t.hover()).on_press(move |s: &mut State|s.room_ui.editor.lead=lead_id.clone()).child(text("Lead").font(theme::label()).color(if is_lead{t.accent}else{t.text_2})));
            head=head.child(icon_button(format!("room-draft-up-{}",draft.bot_id), icons::CHEVRON_UP, &format!("Move {bot_name} up"),t.muted,t).size(24.0,24.0).opacity(if i==0{0.4}else{1.0}).on_press(move |s: &mut State|draft_move(s,i,-1)));
            head=head.child(icon_button(format!("room-draft-down-{}",draft.bot_id), icons::CHEVRON_DOWN, &format!("Move {bot_name} down"),t.muted,t).size(24.0,24.0).opacity(if i+1==editor.drafts.len(){0.4}else{1.0}).on_press(move |s: &mut State|draft_move(s,i,1)));
            let drop_id=bid.clone();
            head=head.child(icon_button(format!("room-draft-remove-{}",draft.bot_id), icons::X, &format!("Remove {bot_name} from the room"),t.muted,t).size(24.0,24.0).on_press(move |s: &mut State|draft_drop(s,&drop_id)));
            row_card=row_card.child(head);
            let edit=&draft.handle;
            let field=rune_kit::TextInput::new(edit).plain().label(format!("Handle for {bot_name}")).width(None).height(36.0).placeholder("handle").on_edit(move |s: &mut State|&mut s.room_ui.editor.drafts[i].handle).build(&s.kit).key(format!("room-draft-handle-{}",draft.bot_id));
            row_card=row_card.child(row().w_full().gap(8.0).center_y().child(text("@").font(theme::small()).color(t.muted)).child(row().min_h(36.0).px(10.0).radius(8.0).fill(t.hover()).border(1.0,t.hairline()).child(field).grow(1.0).min_w(0.0)));
            list=list.child(row_card);
        }
        if let Some(handle)=&duplicate { list=list.child(text(format!("Two members cannot share the handle @{handle}.")).font(theme::small()).color(t.danger).wrap()); }
        if let Some(handle)=&bad { list=list.child(text(format!("@{handle} is not a handle: 1–32 letters, digits, `_` or `-`.")).font(theme::small()).color(t.danger).wrap()); }
        let mut picks=row().key("room-draft-picks").w_full().gap(6.0).wrap();
        for bot in bots.iter().filter(|bot|!editor.drafts.iter().any(|d|d.bot_id==bot.id)) {
            let bid=bot.id.clone();
            let label=format!("{} · {}",bot.name,bot.harness_id.clone().unwrap_or_default());
            picks=picks.child(row().key(format!("room-draft-add-{}",bot.id)).h(30.0).px(9.0).gap(6.0).radius(8.0).center_y().role("button").label(format!("Add {}",bot.name)).focusable(true).fill(Color::TRANSPARENT).border(1.0,t.hairline()).hover(t.hover()).on_press(move |s: &mut State|draft_add(s,bid.clone())).child(icon("draft-plus",icons::PLUS,12.0,t.muted)).child(text(label).font(theme::label()).color(t.text_2)));
        }
        picks=picks.child(row().key("room-draft-new-bot").h(30.0).px(9.0).gap(6.0).radius(8.0).center_y().role("button").label("New bot").focusable(true).fill(Color::TRANSPARENT).border(1.0,t.hairline()).hover(t.hover()).on_press(|s: &mut State|crate::team_ui::open_bot_editor(s,None)).child(icon("draft-new-plus",icons::PLUS,12.0,t.muted)).child(text("New bot").font(theme::label()).color(t.text_2)));
        list=list.child(picks);
        form=form.child(list);
    } else {
        // The lead picker (web `RoomEditor`'s existing-room Lead row): the
        // members who can lead and are enabled, sent only when it changes.
        let mut lead_card=col().key("room-editor-lead").w_full().gap(8.0)
            .child(text("Lead").font(theme::label()).color(t.muted))
            .child(text("Answers every message with no @mention.").font(theme::label()).color(t.muted).wrap());
        let mut lead_chips=row().key("room-editor-lead-choices").w_full().gap(6.0).wrap();
        if let Some(room)=s.room_ui.state.as_ref() {
            for member in crate::room_members_ui::ordered_members(&room.room).iter().filter(|member|member["canLead"].as_bool().unwrap_or(false)&&member["enabled"].as_bool().unwrap_or(false)) {
                let mid=value(member,"id").to_string();
                let selected=editor.lead==mid;
                let label=format!("{} (@{})",value(member,"name"),value(member,"handle"));
                lead_chips=lead_chips.child(row().key(format!("room-editor-lead-{mid}")).h(30.0).px(9.0).radius(8.0).center_y().role("button").label(format!("Make {} the lead",value(member,"name"))).focusable(true).fill(if selected{t.accent.alpha(0.14)}else{Color::TRANSPARENT}).border(1.0,if selected{t.accent.alpha(0.5)}else{t.hairline()}).hover(t.hover()).on_press(move |s: &mut State|s.room_ui.editor.lead=mid.clone()).child(text(label).font(theme::label()).color(if selected{t.accent}else{t.text_2})));
            }
        }
        lead_card=lead_card.child(lead_chips);
        form=form.child(lead_card);
        form=form.child(row().w_full().center_y().child(text("Archived room").font(theme::small()).color(t.text).grow(1.0)).child(crate::controls::switch(s,"room-archived".into(),editor.archived,"Archived room",|s: &mut State|s.room_ui.editor.archived=!s.room_ui.editor.archived)));
        form=form.child(text("Budgets").font(theme::heading()).color(t.text));
        form=form.child(editor_field(s,"direct","Direct responders (1–4)",&editor.direct,|editor|&mut editor.direct));
        form=form.child(editor_field(s,"consults","Consultation requests (0–4)",&editor.consults,|editor|&mut editor.consults));
        form=form.child(editor_field(s,"invocations","Invocations (1–8)",&editor.invocations,|editor|&mut editor.invocations));
        form=form.child(editor_field(s,"member-cap","Invocations per member (1–3)",&editor.per_member,|editor|&mut editor.per_member));
        form=form.child(editor_field(s,"cost","Dollar cap (blank for none)",&editor.cost,|editor|&mut editor.cost));
    }
    if let Some(error)=&editor.error {form=form.child(text(error.clone()).font(theme::small()).color(t.danger).wrap());}
    form=form.child(row().w_full().gap(8.0).child(el().grow(1.0)).child(crate::github_ui::button(s,"room-editor-cancel","Cancel",rune_kit::ButtonVariant::Ghost,|s: &mut State|s.room_ui.editor.open=false)).child(crate::github_ui::button(s,"room-editor-save",if editor.busy{"Saving"}else{"Save"},rune_kit::ButtonVariant::Contrast,save_room).opacity(if editor.busy{0.45}else{1.0})));
    let card=col().key("room-editor").w(((window.0-64.0).clamp(340.0,540.0)).min((window.0-24.0).max(260.0))).max_h(window.1-64.0).radius(14.0).clip_rounded(14.0).fill(t.card()).border(1.0,t.hairline()).shadow(2.0,6.0,t.shadow_near()).shadow(16.0,40.0,t.shadow_far()).on_escape(|s: &mut State,_tx: &mut rune::Tx|s.room_ui.editor.open=false).transition(theme::dialog()).transition_motion(theme::SPRING_ANIM,theme::LEAVE)
        .child(row().w_full().h(52.0).px(18.0).center_y().child(text(if editing{"Edit room"}else{"New room"}).font(theme::title()).color(t.text).grow(1.0).truncate()).child(icon_button("room-editor-close",icons::X,"Close room editor",t.muted,t).on_press(|s: &mut State|s.room_ui.editor.open=false)))
        .child(col().w_full().max_h((window.1-116.0).max(160.0)).scroll(rune::ScrollSpec{stick_bottom:false}).child(form));
    let scrim = col().key("room-editor-scrim").absolute(0.0,0.0).w(window.0).h(window.1).center().on_press(|s: &mut State|s.room_ui.editor.open=false).child(card);
    crate::dialog::modal(scrim, "room-editor", window, Color::p3(0.0, 0.0, 0.0).alpha(0.40))
}

/// The members drawer lives in `room_members_ui` (lead picker, roster policy,
/// allowlists, add/remove/reset); this keeps its one call site in `ui.rs`.
pub fn members_drawer(s: &State) -> El { crate::room_members_ui::drawer(s) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixture_addresses_real_members_and_folds_consultation() {
        let room = sample();
        let resolved = resolve_mentions("ask@unknown", &members(&room));
        assert!(resolved.ids.is_empty());
        let caret = caret_from_bytes("Ask @sc", 7);
        assert_eq!(mention_range("Ask @sc", caret).map(|range| range.query), Some("sc".into()));
        assert_eq!(resolve_mentions("Ask @scout", &members(&room)).ids, ["scout"]);
        assert_eq!(room.records.len(), 5);
        assert_eq!(room.records[2]["kind"], "consultation");
    }
}
