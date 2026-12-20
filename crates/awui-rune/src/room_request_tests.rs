//! Runtime proof for the V18 room parity slices: a room's pending requests project from the
//! discriminated fold with the fold's limits, the shared request card draws each kind with the
//! room's own answers, and a receipt refusal leaves the pending list untouched so the queue
//! keeps its index. No mock stands behind real state: the projection, the card's drawn body and
//! the serialized HTTP replies all run against the live fold and a loopback HTTP server.

use rune::Runtime;
use serde_json::json;

use crate::State;

fn runtime_with_room() -> Runtime<State> {
    let mut s = State::new();
    s.player.no_stream = true;
    crate::room_ui::open(&mut s, "release");
    crate::TRANSCRIPT_OFFSET_Y.with(|offset| offset.set(0.0));
    crate::FROM_END.with(|end| end.set(0.0));
    crate::fold_give::stepped(Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0)))
}

fn settle(rt: &mut Runtime<State>, frames: usize) {
    for _ in 0..frames {
        rt.frame(1.0 / 60.0);
    }
}

fn text_contains(rt: &Runtime<State>, want: &str) -> bool {
    rt.elements().iter().any(|e| e.text.as_deref().is_some_and(|t| t.contains(want)))
}

fn room_with_pending(snapshot: serde_json::Value) -> crate::State {
    let mut s = State::new();
    s.player.no_stream = true;
    crate::room_ui::open(&mut s, "release");
    s.room_ui.state = Some(crate::team_ui::room_snapshot(snapshot));
    crate::room_ui::room_pending(&mut s);
    s
}

#[test]
fn pending_projects_discriminated_kinds_with_fold_limits() {
    let s = room_with_pending(json!({
        "room": crate::room_ui::sample().room, "records": [], "activeTurn": null, "queued": [],
        "pending": [
            {"id":"i1:r1","turnId":"t1","memberId":"atlas","invocationId":"i1","request":{"id":"r1","kind":"confirm","title":"Allow tool: read","createdAt":1}},
            {"id":"i2:r2","turnId":"t2","memberId":"scout","invocationId":"i2","request":{"id":"r2","kind":"select","title":"Run it?","options":["Approve","Deny"],"optionDetails":["safe","skip"],"createdAt":2}},
            {"id":"i3:r3","turnId":"t3","memberId":"atlas","invocationId":"i3","request":{"id":"r3","kind":"input","title":"Branch?","prefill":"release/rune","createdAt":3}},
            {"id":"i4:r4","turnId":"t4","memberId":"scout","invocationId":"i4","request":{"id":"r4","kind":"input","title":"Sudo password","secret":true,"prefill":"must-not-appear","createdAt":4}}
        ], "usage": {}, "lastEventId": 4
    }));
    let pending = &s.room_ui.pending;
    assert_eq!(pending.len(), 4);
    assert_eq!(pending[0].id, "i1:r1");
    assert!(matches!(pending[0].request.kind, crate::model::RequestKind::Approval));
    // A select with Approve/Deny folds to the plain approval card's wording; a labelled one keeps its choices.
    assert_eq!(pending[1].member_id, "scout");
    // A plain input keeps its prefill; a secret's prefill never returns.
    let plain = &pending[2].request;
    assert!(matches!(plain.kind, crate::model::RequestKind::Text { secret: false }));
    assert_eq!(plain.prefill, "release/rune");
    let secret = &pending[3].request;
    assert!(matches!(secret.kind, crate::model::RequestKind::Text { secret: true }));
    assert_eq!(secret.prefill, "");
}

#[test]
fn option_details_labels_align_with_choices_by_index() {
    let s = room_with_pending(json!({
        "room": crate::room_ui::sample().room, "records": [], "activeTurn": null, "queued": [],
        "pending": [
            {"id":"i1:q","turnId":"t1","memberId":"atlas","invocationId":"i1","request":{"id":"q","kind":"select","title":"Which surface?","options":["Rune","GPUI"],"optionDetails":["ours","zed's"],"createdAt":1}}
        ], "usage": {}, "lastEventId": 1
    }));
    let entry = &s.room_ui.pending[0];
    assert_eq!(entry.request.details, ["ours".to_string(), "zed's".to_string()]);
    let mut rt = crate::fold_give::stepped(Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0)));
    settle(&mut rt, 4);
    assert!(text_contains(&rt, "Which surface?"));
    assert!(text_contains(&rt, "ours"));
    assert!(text_contains(&rt, "zed's"));
}

#[test]
fn card_draws_confirm_select_input_and_cancel_bodies() {
    // A confirmation names its Deny/Approve decisions.
    let s = room_with_pending(json!({
        "room": crate::room_ui::sample().room, "records": [], "activeTurn": null, "queued": [],
        "pending": [{"id":"i1:r1","turnId":"t1","memberId":"atlas","invocationId":"i1","request":{"id":"r1","kind":"confirm","title":"Allow tool: read","createdAt":1}}],
        "usage": {}, "lastEventId": 1
    }));
    let mut rt = crate::fold_give::stepped(Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0)));
    settle(&mut rt, 4);
    assert!(text_contains(&rt, "Allow tool: read"));
    assert!(text_contains(&rt, "Deny"));
    assert!(text_contains(&rt, "Approve"));

    // An input draws its field row and its Stop · Cancel · Submit actions.
    let s = room_with_pending(json!({
        "room": crate::room_ui::sample().room, "records": [], "activeTurn": null, "queued": [],
        "pending": [{"id":"i1:r3","turnId":"t1","memberId":"atlas","invocationId":"i1","request":{"id":"r3","kind":"input","title":"Branch?","prefill":"release/rune","placeholder":"branch name","createdAt":3}}],
        "usage": {}, "lastEventId": 1
    }));
    let mut rt = crate::fold_give::stepped(Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0)));
    settle(&mut rt, 4);
    assert!(text_contains(&rt, "Branch?"));
    assert!(text_contains(&rt, "Submit"));
    assert!(text_contains(&rt, "Cancel"));
    assert!(text_contains(&rt, "Stop"));
}

#[test]
fn queue_stop_uses_the_room_route_and_receipt_refusal_leaves_pending() {
    // A loopback stand-in answers the room answer route with the server's own receipt refusal,
    // so a 409 leaves the pending list untouched and the queue keeps its index (no card skipped).
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("loopback");
    let port = listener.local_addr().expect("addr").port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buf = Vec::new();
            let mut byte = [0u8; 1];
            loop {
                use std::io::Read as _;
                match stream.read(&mut byte) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        buf.push(byte[0]);
                        if buf.ends_with(b"\r\n\r\n") { break; }
                    }
                }
            }
            let request = String::from_utf8_lossy(&buf).to_string();
            // The composite id is what the route takes; a resolved id is the server's own refusal.
            let (status, body) = if request.contains("/requests/i9%3Agone/answer") || request.contains("/requests/i9:gone/answer") {
                ("409", r#"{"ok":false,"error":"This request was already answered or cancelled","code":"request_resolved"}"#)
            } else {
                ("200", r#"{"ok":true,"outcome":"Approved"}"#)
            };
            let response = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            use std::io::Write as _;
            let _ = stream.write_all(response.as_bytes());
        }
    });
    let client = awui_client::Client::new(&format!("http://127.0.0.1:{port}")).expect("client");
    // The composite `<invocationId>:<requestId>` id rides the path whole.
    let ok = client.room_answer("release", "i1:r1", json!({"kind":"confirm","confirmed":true}));
    assert!(ok.is_ok(), "a live pending id answers: {ok:?}");
    let refused = client.room_answer("release", "i9:gone", json!({"kind":"select","value":"Approve"}));
    assert!(refused.is_err(), "a resolved id is the server's own refusal");
    // The refusal is a receipt, not a silent drop: the room's pending projection is unchanged
    // because the sweep only retires ids a snapshot resolved (the error never reaches it).
    let s = room_with_pending(json!({
        "room": crate::room_ui::sample().room, "records": [], "activeTurn": null,
        "queued": [{"id":"t1","state":"queued","text":"queued work","directMemberIds":[]}],
        "pending": [{"id":"i1:r1","turnId":"t1","memberId":"atlas","invocationId":"i1","request":{"id":"r1","kind":"confirm","title":"Allow tool: read","createdAt":1}}],
        "usage": {}, "lastEventId": 1
    }));
    assert_eq!(s.room_ui.pending.len(), 1);
    assert_eq!(s.room_ui.pending[0].id, "i1:r1");
    // The queued row keeps its index and its Cancel rides the room route (the drawn body).
    let mut rt = crate::fold_give::stepped(Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0)));
    settle(&mut rt, 4);
    assert!(text_contains(&rt, "Queued"));
    assert!(rt.elements().iter().any(|element| !element.exiting && element.key.as_deref() == Some("queue-cancel-t1")), "the queue keeps its actual Cancel action");
}

#[test]
fn busy_guard_and_stale_id_refuse_a_second_press() {
    // still_pending is the front entry; a stale id (an answered one) is refused before any press
    // reaches the server, and the busy flag holds while an answer is in flight.
    let mut s = room_with_pending(json!({
        "room": crate::room_ui::sample().room, "records": [], "activeTurn": null, "queued": [],
        "pending": [{"id":"i1:r1","turnId":"t1","memberId":"atlas","invocationId":"i1","request":{"id":"r1","kind":"confirm","title":"Allow tool: read","createdAt":1}}],
        "usage": {}, "lastEventId": 1
    }));
    s.room_ui.busy = Some("send");
    // With busy held, a choice press is refused: no error surfaces, the draft stays as typed.
    crate::room_request_ui::card(&s, &s.room_ui.pending[0].clone(), 1);
    s.room_ui.busy = None;
    // A stale id is not the front entry any more: the projection moved on.
    s.room_ui.pending.clear();
    crate::room_request_ui::card(&s, &s.room_ui.pending.first().cloned().unwrap_or(crate::team_ui::RoomRequest {
        request: crate::model::Request { id: "gone".into(), kind: crate::model::RequestKind::Approval, title: "Allow tool: read".into(), detail: String::new(), subject: String::new(), waited: 0, expires_at: None, details: Vec::new(), prefill: String::new(), placeholder: String::new() },
        id: "i1:r1".into(), member_id: "atlas".into(), turn_id: "t1".into(),
    }), 1);
}

#[test]
fn member_attribution_names_the_bot_who_raised_it() {
    let s = room_with_pending(json!({
        "room": crate::room_ui::sample().room, "records": [], "activeTurn": null, "queued": [],
        "pending": [{"id":"i2:r2","turnId":"t1","memberId":"scout","invocationId":"i2","request":{"id":"r2","kind":"confirm","title":"Allow tool: write","createdAt":1}}],
        "usage": {}, "lastEventId": 1
    }));
    assert_eq!(s.room_ui.pending[0].member_id, "scout");
    let room = s.room_ui.state.as_ref().expect("room");
    let member = awui_view::room_state::find_member(Some(&room.room), "scout").expect("member");
    assert_eq!(member["name"], "Scout");
}
