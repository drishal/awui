//! One live second chat owns its SSE reader, fold and native-session identity.
//! A side/main swap exchanges both owners without copying a stream or losing the primary record.
use std::{io::{Read, Write}, net::TcpListener};
use serde_json::{Value, json};
use crate::State;

fn snapshot(chat_id:&str,native:&str) -> Value {
    json!({"chatId":chat_id,"sessionId":native,"harnessId":"fake","title":chat_id,"status":"idle",
        "workspace":{"id":"ws","name":"demo","path":"/tmp/demo"},"config":{},"capabilities":{},"items":[],"pending":[]})
}

fn primary(s:&State) -> Value { s.session.as_ref().expect("primary reader remains retained").value.clone() }

#[test]
fn the_two_separate_streams_preserve_the_primary_through_a_side_swap() {
    let listener=TcpListener::bind("127.0.0.1:0").unwrap();
    let base=format!("http://{}",listener.local_addr().unwrap());
    let server=std::thread::spawn(move || {
        let (mut socket,_) = listener.accept().unwrap();
        let mut buffer=[0u8;4096];
        let read=socket.read(&mut buffer).unwrap();
        let request=String::from_utf8_lossy(&buffer[..read]);
        assert!(request.starts_with("GET /api/chats/worker/events "),"{request}");
        socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n").unwrap();
        let mut later=snapshot("worker","fake:worker");
        later["items"]=json!([{"kind":"user","id":"worker-prompt","at":1,"text":"Review independently"}]);
        later["lastEventId"]=json!(1);
        let frame=format!("event: chat\ndata: {}\n\n",json!({"type":"snapshot","snapshot":later}));
        socket.write_all(frame.as_bytes()).unwrap();
    });
    let mut s=State::new();
    s.prefs=crate::prefs::Prefs::memory();
    s.session=Some(crate::session::Session::recorded("http://127.0.0.1:9","main",snapshot("main","fake:main")));
    s.apply_session();
    s.side.session=Some(crate::session::Session::from_snapshot(&base,snapshot("worker","fake:worker")).unwrap());
    let original=primary(&s);
    for _ in 0..1000 {
        if crate::poll(&mut s,0.0,&mut rune::Tx::default()) && !s.side.turns.is_empty() { break; }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(primary(&s),original,"a secondary stream never aliases or rewrites the primary snapshot");
    assert_eq!(s.side.turns.len(),1,"the secondary stream folds a later independent record");
    assert!(s.side.turns.iter().all(|turn| turn.prompt=="Review independently"));
    assert!(s.turns.is_empty(),"it does not add user turns to the primary transcript");
    crate::side_ui::make_main(&mut s);
    assert_eq!(primary(&s)["chatId"],"worker");
    assert!(s.turns.iter().any(|turn| turn.prompt=="Review independently"));
    assert_eq!(s.side.session.as_ref().unwrap().value,original,"the native record and its owner remain available to the other slot");
    server.join().unwrap();
}
