//! A Board room: the shared room-state fold drives its conversation, consultations and approvals.
//! The composer resolves handles locally and sends member ids, never text the server must guess at.
//! Its snapshot and event stream stay on workers; a room generation discards late answers.

use awui_view::room_mentions::{RoomMember, caret_from_bytes, mention_range, resolve_mentions};
use awui_view::room_state::RoomState;
use rune::{Color, El, GrowthSpec, TextEdit, Transition, col, el, row, text};
use rune_kit::{Markdown, TextInput};

use crate::theme::{self, Theme};
use crate::ui::{hairline, icon, icon_button, icons};
use crate::team_ui::{RoomEditorState, RoomReply, RoomStream, room_snapshot, save_room, set_lead, set_member_enabled};
use crate::State;

/// A room's speaker, question and consultation answer stay in the portable record's order.
pub fn sample() -> RoomState {
    room_snapshot(serde_json::json!({
        "room": {
            "id": "release", "name": "Release room", "topic": "Review the native Team surfaces before the next build.",
            "workspaceId": "w", "workspaceName": "awui", "archived": false, "leadMemberId": "atlas",
            "members": [
                {"id":"atlas","botId":"atlas","name":"Atlas","handle":"atlas","rank":0,"enabled":true,"canLead":true,"consulable":true,"consultants":["scout"],"accent":null,"harnessId":"pi","model":"deepseek-v4.1-flash","thinkingLevel":"medium","role":"lead"},
                {"id":"scout","botId":"scout","name":"Scout","handle":"scout","rank":1,"enabled":true,"canLead":false,"consulable":true,"consultants":[],"accent":null,"harnessId":"claude","model":"sonnet-4.6","thinkingLevel":"high","role":"research"}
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
    s.room_ui.editor=RoomEditorState {open:true,name:TextEdit::new(room.room["name"].as_str().unwrap_or("")),topic:TextEdit::new(room.room["topic"].as_str().unwrap_or("")),workspace:room.room["workspaceId"].as_str().unwrap_or("").into(),lead:room.room["leadMemberId"].as_str().unwrap_or("").into(),archived:room.room["archived"].as_bool().unwrap_or(false),direct:n("maxDirectResponders"),consults:n("maxConsultRequests"),invocations:n("maxInvocations"),per_member:n("maxInvocationsPerMember"),cost:n("maxCost"),..Default::default()};
}

pub fn new_room(s: &mut State) {
    let ids=s.team.bots.clone().unwrap_or_default().into_iter().map(|bot|bot.id).collect();
    s.room_ui.editor=RoomEditorState {open:true,members:ids,direct:rune::TextEdit::new("4"),consults:rune::TextEdit::new("4"),invocations:rune::TextEdit::new("8"),per_member:rune::TextEdit::new("3"),workspace:s.routines.projects.first().map(|project|project.0.clone()).unwrap_or_else(||"w".into()),..Default::default()};
}

pub fn open(s: &mut State, id: &str) {
    if s.room_ui.view && s.team.active_room.as_deref() == Some(id) {
        s.team.sidebar = true;
        return;
    }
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

pub fn apply(s: &mut State, reply: RoomReply) -> bool {
    let seq = match &reply { RoomReply::Snapshot { seq, .. } | RoomReply::Event { seq, .. } | RoomReply::Failed { seq, .. } | RoomReply::Sent { seq, .. } | RoomReply::RoomEdited { seq, .. } | RoomReply::SentText { seq } => *seq };
    if seq != s.room_seq { return false; }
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
                s.sync_tab_projection();
            }
            Err(error) => {s.room_ui.busy=None;s.room_ui.editor.busy=false;s.room_ui.editor.error=Some(error);}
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
        RoomReply::Event { events, .. } => s.room_ui.state = awui_view::room_state::apply_events(s.room_ui.state.as_ref(), &events),
        RoomReply::Failed { error, .. } => s.room_ui.stream_failed = Some(error),
        RoomReply::Sent { value: Ok(_), .. } => { s.room_ui.busy = None; }
        RoomReply::SentText { .. } => { s.room_ui.draft.text.clear(); s.room_ui.draft.focus = 0; s.room_ui.draft.anchor = 0; }
        RoomReply::Sent { value: Err(error), .. } => { s.room_ui.error = Some(error); s.room_ui.busy = None; }
        RoomReply::RoomEdited { .. } => {},
    }
    true
}

fn value<'a>(value: &'a serde_json::Value, key: &str) -> &'a str { value.get(key).and_then(serde_json::Value::as_str).unwrap_or("") }
fn members(room: &RoomState) -> Vec<RoomMember> {
    room.room["members"].as_array().into_iter().flatten().filter_map(|member| serde_json::from_value(member.clone()).ok()).collect()
}

pub fn caret_from_bytes_for(s: &State) -> usize { caret_from_bytes(&s.room_ui.draft.text, s.room_ui.draft.focus) }

/// A header with the room's own facts, not the chat's Review and tool buttons.
pub fn header(s: &State) -> El {
    let t = &s.theme;
    let name = s.room_ui.state.as_ref().map_or("Opening room…", |room| value(&room.room, "name"));
    let count = s.room_ui.state.as_ref().map_or(0, |room| room.room["members"].as_array().map_or(0, Vec::len));
    let status = s.room_ui.state.as_ref().and_then(|room| room.active_turn.as_ref()).map_or("Idle", |turn| match value(turn, "state") { "waiting_for_user" => "Waiting for you", "running" => "Working", "stopping" => "Stopping", other => other });
    row().key("room-header").w_full().h(44.0).px(12.0).gap(8.0).center_y()
        // No sidebar toggle here either (the sidebar's own header keeps it); the zero-size
        // stand-in keeps the header's node count — see ui.rs chat_header for why.
        .child(el().key("sidebar-toggle").size(0.0, 0.0).child(el().size(0.0, 0.0)))
        .child(text("awui").font(theme::small()).color(t.muted))
        .child(text("/").font(theme::small()).color(t.faint()))
        .child(text(name.to_string()).font(theme::row_title()).color(t.text).truncate())
        .child(text(format!("{status} · {count} bots")).font(theme::label()).color(if status == "Idle" { t.muted } else { t.accent }))
        .child(el().grow(1.0))
        .child(icon_button("room-members", icons::AGENTS, "Room members", t.muted, t).expanded(s.room_ui.members_open).on_press(|s: &mut State| { s.room_ui.members_open = !s.room_ui.members_open; if s.room_ui.members_open { s.file_open = None; s.ctx_open = false; } }))
        .child(icon_button("room-edit", icons::EDIT, "Edit room", t.muted, t).on_press(edit_room))
        .child(icon_button("room-back", icons::CHEVRON_LEFT, "Back to chats", t.muted, t).on_press(leave))
}

pub fn body(s: &State) -> El {
    let t = &s.theme;
    let mut result = col().key("room-view").w_full().grow(1.0).min_h(0.0).items_center();
    let Some(room) = s.room_ui.state.as_ref() else {
        return result.child(text(s.room_ui.error.as_deref().unwrap_or("Opening the room…").to_string()).font(theme::small()).color(t.muted).py(24.0));
    };
    if let Some(topic) = room.room["topic"].as_str().filter(|topic| !topic.is_empty()) {
        result = result.child(text(topic.to_string()).font(theme::small()).color(t.muted).w_full().max_w(crate::ui::chat_col(s)).px(16.0).py(6.0));
    }
    let mut transcript = col().key("room-transcript").w_full().max_w(crate::ui::chat_col(s)).gap(18.0).growth(GrowthSpec::default());
    let queued: Vec<&str> = room.queued.iter().filter_map(|turn| turn["id"].as_str()).collect();
    for record in &room.records {
        if record["kind"].as_str() == Some("user") && queued.contains(&record["turnId"].as_str().unwrap_or("")) { continue; }
        transcript = match record["kind"].as_str() {
            Some("user") => transcript.child(user_message(t, record, room)),
            Some("bot_run") if record["consultOf"].is_null() => transcript.child(run_card(s, record, room)),
            Some("consultation") => transcript.child(consultation(s, record, room)),
            Some("notice") => transcript.child(row().key(format!("notice-{}", value(record,"id"))).w_full().gap(8.0).child(icon("notice", icons::INFO, 14.0, t.warn)).child(text(value(record,"text").to_string()).font(theme::small()).color(t.text_2).wrap())),
            _ => transcript,
        };
    }
    for live in awui_view::room_state::live_invocations(room) {
        let mut card = col().key(format!("live-{}", value(&live,"invocationId"))).w_full().gap(8.0)
            .child(row().gap(8.0).center_y().child(icon("live-rays",icons::RAYS,12.0,t.accent).looping(rune::LoopSpec::rotation(2.6))).child(text("A bot is working…").font(theme::heading()).color(t.text)));
        for item in live["items"].as_array().into_iter().flatten() {
            if item["kind"].as_str() == Some("assistant") { card = card.child(Markdown::new(value(item,"text")).build(&s.kit).key(format!("live-reply-{}",value(item,"id")))); }
            if item["kind"].as_str() == Some("tool") { card = card.child(text(value(item,"summary").to_string()).font(theme::small()).color(t.text_2).wrap()); }
        }
        transcript = transcript.child(card);
    }
    result = result.child(col().key("room-scroll").w_full().grow(1.0).min_h(0.0).scroll(rune::ScrollSpec { stick_bottom: true }).px(16.0).py(14.0).child(transcript));
    for turn in &room.queued {
        let id = value(turn, "id").to_string();
        result = result.child(row().key(format!("queued-{id}")).w_full().max_w(crate::ui::chat_col(s)).px(16.0).py(6.0).gap(8.0).center_y().child(text("Queued").font(theme::label()).color(t.accent)).child(text(value(turn,"text").to_string()).font(theme::small()).color(t.text_2).truncate().grow(1.0).min_w(0.0)).child(crate::github_ui::button(s, &format!("queue-cancel-{id}"), "Cancel", rune_kit::ButtonVariant::Ghost, move |s| s.room_stop(Some(id.clone())))));
    }
    if !room.pending.is_empty() {
        let pending = &room.pending[0];
        let request = &pending["request"];
        let id = value(pending, "id").to_string();
        result = result.child(col().key("room-approval").w_full().max_w(crate::ui::chat_col(s)).px(16.0).py(10.0).gap(8.0)
            .child(text("A bot is waiting for you").font(theme::heading()).color(t.warn))
            .child(text(format!("{}\n{}", value(request,"title"), value(request,"description"))).font(theme::small()).color(t.text_2).wrap())
            .child(row().gap(8.0).justify_end()
                .child(crate::github_ui::button(s, "room-deny", "Deny", rune_kit::ButtonVariant::Outline, { let id = id.clone(); move |s| s.room_answer(id.clone(), serde_json::json!("deny")) }))
                .child(crate::github_ui::button(s, "room-approve", "Approve", rune_kit::ButtonVariant::Contrast, move |s| s.room_answer(id.clone(), serde_json::json!("approve"))))));
    }
    result.child(composer(s))
}

fn user_message(t: &Theme, record: &serde_json::Value, room: &RoomState) -> El {
    let mentions = record["mentions"].as_array().into_iter().flatten().filter_map(|id| id.as_str()).filter_map(|id| awui_view::room_state::find_member(Some(&room.room), id)).map(|member| format!("@{}", value(&member,"handle"))).collect::<Vec<_>>().join(" ");
    col().key(format!("user-{}", value(record,"id"))).w_full().gap(3.0)
        .child(row().w_full().justify_end().child(col().max_w(640.0).px(16.0).py(10.0).radius(14.0).fill(t.bubble()).border(1.0,t.hairline_strong()).child(text(value(record,"text").to_string()).font(theme::body()).color(t.text).wrap())))
        .child(row().w_full().justify_end().child(text(if mentions.is_empty() { "to the lead".into() } else { mentions }).font(theme::label()).color(t.muted)))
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
                if open { card.child(col().w_full().child(row_).child(text(value(item,"output").to_string()).font(theme::mono_small()).color(t.text_2).wrap().px(12.0).py(8.0)).transition(Transition::opacity()).transition_motion(theme::ENTER, theme::LEAVE)) } else { card.child(row_) }
            }
            _ => card,
        };
    }
    if let Some(error) = record["error"].as_str() { card = card.child(text(error.to_string()).font(theme::small()).color(t.danger).wrap()); }
    if status == "running" && record["items"].as_array().is_none_or(Vec::is_empty) { card = card.child(text("Waiting for the first output…").font(theme::small()).color(t.muted)); }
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
        .child(row().w_full().h(36.0).px(10.0).gap(8.0).center_y().role("button").label(format!("{} asked {}",value(&from,"name"),value(&to,"name"))).expanded(open).focusable(true).hover(t.hover()).on_press(move |s: &mut State| { if !s.room_ui.open_consults.remove(&id) { s.room_ui.open_consults.insert(id.clone()); } }).child(icon("consult-chevron",icons::CHEVRON_DOWN,12.0,t.muted).rotate(if open { 0.0 } else { -90f32.to_radians() }).motion(theme::SPRING)).child(text(format!("{} asked {}",value(&from,"name"),value(&to,"name"))).font(theme::small()).color(t.text_2).grow(1.0).truncate()).child(text(status).font(theme::label()).color(if status == "answered" { t.ok } else { t.accent })));
    if open {
        body = body.child(col().w_full().px(12.0).pb(10.0).gap(8.0).child(text(value(record,"question").to_string()).font(theme::small()).color(t.muted).wrap()).transition(Transition::opacity()).transition_motion(theme::ENTER, theme::LEAVE));
        for run in room.records.iter().filter(|run| run["consultOf"].as_str() == Some(value(record,"id"))) { body = body.child(col().w_full().px(12.0).pb(10.0).child(run_card(s, run, room))); }
    }
    body
}

fn composer(s: &State) -> El {
    let t = &s.theme;
    let Some(room) = s.room_ui.state.as_ref() else { return el() };
    let members = members(room);
    let resolved = resolve_mentions(&s.room_ui.draft.text, &members);
    let field = TextInput::new(&s.room_ui.draft).label("Message the room").plain().width(None).placeholder("Message the lead, or @mention another bot…").on_edit(|s: &mut State| &mut s.room_ui.draft).on_submit(|s: &mut State, _tx: &mut rune::Tx| s.room_send()).build(&s.kit).key("room-input");
    let mut out = col().key("room-composer").w_full().max_w(crate::ui::chat_col(s)).px(16.0).pb(12.0).gap(6.0);
    let caret = caret_from_bytes_for(s);
    if let Some(range) = mention_range(&s.room_ui.draft.text, caret) {
        let matches = awui_view::room_mentions::match_members(&members, &range.query);
        if !matches.is_empty() {
            let mut menu = col().key("room-mentions").w_full().max_w(360.0).padding(6.0).gap(2.0).radius(14.0).fill(t.raised()).border(1.0,t.hairline()).shadow(16.0,28.0,t.bg.alpha(0.55)).transition(Transition::scale(0.96).combined(Transition::opacity())).transition_motion(theme::SPRING_ANIM,theme::LEAVE);
            for member in matches.into_iter().take(6) {
                let handle = member.handle.clone();
                menu = menu.child(row().key(format!("mention-{}",member.id)).w_full().h(36.0).px(10.0).gap(8.0).radius(8.0).center_y().role("option").label(format!("Mention @{}",member.handle)).focusable(true).hover(t.hover()).child(text(format!("@{}",member.handle)).font(theme::body_medium_13()).color(t.text)).child(text(member.extra["name"].as_str().unwrap_or("")).font(theme::label()).color(t.muted)).on_press(move |s: &mut State| s.room_mention(&handle)));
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
    let editing=s.room_ui.state.is_some();
    let mut form=col().key("room-editor-form").w_full().px(18.0).pb(16.0).gap(12.0);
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
        let mut list=col().w_full().gap(6.0).child(text("Members").font(theme::label()).color(t.muted));
        for bot in s.team.bots.as_ref().unwrap_or(&Vec::new()) {
            let selected=editor.members.contains(&bot.id);
            let id=bot.id.clone();
            list=list.child(row().key(format!("room-member-pick-{}",bot.id)).h(32.0).px(9.0).radius(8.0).center_y().role("button").label(format!("Include {} in room",bot.name)).focusable(true).fill(if selected{t.accent.alpha(0.14)}else{Color::TRANSPARENT}).hover(t.hover()).on_press(move |s: &mut State| {if let Some(at)=s.room_ui.editor.members.iter().position(|member|member==&id){s.room_ui.editor.members.remove(at);}else{s.room_ui.editor.members.push(id.clone());}}).child(text(bot.name.clone()).font(theme::small()).color(if selected{t.accent}else{t.text_2})).child(el().grow(1.0)).child(icon("check",if selected{icons::CHECK}else{icons::PLUS},14.0,t.muted)));
        }
        form=form.child(list);
    } else {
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
    let card=col().key("room-editor").w((window.0-64.0).clamp(340.0,540.0)).max_h(window.1-64.0).radius(16.0).clip_rounded(16.0).fill(t.card()).border(1.0,t.hairline_strong()).shadow(16.0,48.0,Color::p3(0.0,0.0,0.0).alpha(0.45)).on_escape(|s: &mut State,_tx: &mut rune::Tx|s.room_ui.editor.open=false).transition(Transition::scale(0.98).combined(Transition::opacity())).transition_motion(theme::SPRING_ANIM,theme::LEAVE)
        .child(row().w_full().h(52.0).px(18.0).center_y().child(text(if editing{"Edit room"}else{"New room"}).font(theme::title()).color(t.text).grow(1.0).truncate()).child(icon_button("room-editor-close",icons::X,"Close room editor",t.muted,t).on_press(|s: &mut State|s.room_ui.editor.open=false)))
        .child(col().w_full().max_h((window.1-116.0).max(160.0)).scroll(rune::ScrollSpec{stick_bottom:false}).child(form));
    col().key("room-editor-scrim").absolute(0.0,0.0).w(window.0).h(window.1).center().fill(Color::p3(0.0,0.0,0.0).alpha(0.30)).on_press(|s: &mut State|s.room_ui.editor.open=false).child(card)
}

pub fn members_drawer(s: &State) -> El {
    let t = &s.theme;
    let mut body = col().key("room-members-drawer").w(300.0).h_full().fill(t.surface).border(1.0,t.hairline()).px(14.0).py(14.0).gap(10.0).transition(Transition::offset(16.0,0.0).combined(Transition::opacity())).transition_motion(theme::SPRING_ANIM,theme::LEAVE);
    body = body.child(row().w_full().center_y().child(text("Room members").font(theme::title()).color(t.text)).child(el().grow(1.0)).child(icon_button("room-members-close",icons::X,"Close members",t.muted,t).on_press(|s: &mut State| s.room_ui.members_open = false)));
    for member in s.room_ui.state.as_ref().map(members).unwrap_or_default() {
        let id=member.id.clone();
        let lead=s.room_ui.state.as_ref().is_some_and(|room|room.room["leadMemberId"].as_str()==Some(member.id.as_str()));
        let enabled=member.enabled;
        let can_lead=member.extra["canLead"].as_bool().unwrap_or(false);
        let mut card=col().key(format!("member-{}",member.id)).w_full().px(10.0).py(8.0).gap(3.0).radius(10.0).fill(t.card());
        card=card.child(text(member.extra["name"].as_str().unwrap_or("").to_string()).font(theme::heading()).color(t.text));
        card=card.child(text(format!("@{} · {}",member.handle,member.extra["role"].as_str().unwrap_or(""))).font(theme::label()).color(t.muted));
        if can_lead && enabled {
            card=card.child(row().w_full().h(28.0).px(6.0).radius(8.0).center_y().role("button").label(if lead{"Current lead".into()}else{format!("Make {} the lead",member.extra["name"].as_str().unwrap_or(""))}).focusable(true).fill(if lead{t.accent.alpha(0.14)}else{Color::TRANSPARENT}).hover(t.hover()).on_press({let id=id.clone();move |s: &mut State| set_lead(s,id.clone())}).child(text(if lead{"Lead"}else{"Make lead"}).font(theme::label()).color(if lead{t.accent}else{t.text_2})));
        }
        card=card.child(row().w_full().center_y().gap(8.0).child(text(if enabled{"Enabled"}else{"Disabled"}).font(theme::label()).color(t.text_2).grow(1.0)).child(crate::controls::switch(s,format!("member-enabled-{id}"),enabled,"Enable this bot",{let id=id.clone();move |s: &mut State|set_member_enabled(s,id.clone(),!enabled)})));
        body = body.child(card);
    }
    body
}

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
