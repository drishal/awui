//! A blocking call can be ended from another thread, and the server sees its connection close.

use std::io::Read;
use std::net::TcpListener;
use std::time::{Duration, Instant};

#[test]
fn an_interrupted_call_fails_at_once_and_closes_its_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    // A server that reads the request and never answers, then reports when the client hung up.
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let mut buf = [0u8; 4096];
        loop {
            match socket.read(&mut buf) {
                Ok(0) => return true,
                Ok(_) => continue,
                Err(_) => return false,
            }
        }
    });
    let client = awui_client::Client::builder(base).with_timeout(Duration::from_secs(60)).build().unwrap();
    let stop = client.interrupter();
    let started = Instant::now();
    let call = std::thread::spawn(move || client.pr_draft("chat-1", "main"));
    std::thread::sleep(Duration::from_millis(300));
    stop.interrupt();
    let result = call.join().unwrap();
    assert!(result.is_err(), "an interrupted call has no answer");
    assert!(started.elapsed() < Duration::from_secs(10), "it failed at its timeout, not at the interrupt");
    assert!(server.join().unwrap(), "the server never saw the connection close");
}
