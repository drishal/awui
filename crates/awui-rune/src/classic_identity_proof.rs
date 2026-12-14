//! Fake-B loopback identity proof, owned by SIDE-CLASSIC. It deliberately
//! accepts only the tiny documented request fixture and closes when done.
#[cfg(test)]
mod tests {
    use super::super::*;
    use std::io::Write as _;

    #[test]
    fn lane_fake_b_http_header_is_its_display_name() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            loop {
                let (mut connection, _) = listener.accept().unwrap();
                let text = crate::tests::request(&mut connection);
                if text.starts_with("GET /api/chats/fake-b-live/events HTTP/") {
                    connection.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n: fixture\n").unwrap();
                    break;
                }
                if text.starts_with("GET /api/sessions/preview ") {
                    connection.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").unwrap();
                    continue;
                }
                assert!(text.starts_with("GET /api/chats/fake-b-live HTTP/"), "{text}");
                let body = serde_json::json!({"sessionId":"fake-b:native", "chatId":"fake-b-live", "harnessId":"fake-b", "status":"idle", "title":"Second family", "workspace":{"id":"ws","path":"/workspace/demo","name":"demo"}, "items":[], "pending":[], "config":{}, "capabilities":{"supportsRewind":false,"supportsPermissionMode":false,"supportsResumeCommand":false}}).to_string();
                connection.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
            }
        });
        let mut s = State::new();
        s.nav.harness = "fake-b".into();
        s.sessions.sessions = vec![awui_view::session_groups::ProjectSession { id:"fake-b:native".into(), harness_id:"fake-b".into(), live_chat_id:Some("fake-b-live".into()), title:"Second family".into(), workspace_id:"ws".into(), inbox:Some(true), ..Default::default() }];
        s.base = Some(base);
        s.harnesses = vec![harness_fixture(true, "fake-b", "Fake B")];
        s.rows = vec![crate::feed::Row { title:"Second family".into(), subtitle:"ws".into(), time:String::new(), state:crate::feed::RowState::Idle, harness:"fake-b".into(), id:"fake-b:native".into(), live_chat:Some("fake-b-live".into()), workspace:"ws".into(), harness_id:"fake-b".into(), handover:false, computer:None, detail:None }];
        s.apply_listing(&s.sessions.clone());
        let opened = crate::session::Session::open(s.base.as_deref().expect("fixture base"), "fake-b-live").expect("a Fake B session opened through the real client");
        s.adopt_native_session(opened);
        s.open_row = Some(0);
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        rt.frame(1.0 / 60.0);
        assert_eq!(crate::ui::harness_label(&rt.state), "Fake B");
        assert!(rt.state.session.as_ref().is_some_and(|session| session.value["harnessId"] == "fake-b"));
        assert!(rt.elements().iter().any(|element| element.text.as_deref() == Some("Fake B") && element.parent.is_some()));
        assert!(rt.elements().iter().all(|element| element.label.as_deref() != Some("Continue in terminal")));
        drop(rt);
        server.join().unwrap();
    }
}
