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

#[test]
fn a_thread_that_must_stay_awake_is_called_through_a_slow_call_and_can_leave_it() {
    use std::io::Write;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    // Answers the first call late, and no other one at all.
    std::thread::spawn(move || {
        let mut open = Vec::new();
        for (index, socket) in listener.incoming().enumerate() {
            let mut socket = socket.unwrap();
            let _ = socket.read(&mut [0u8; 4096]);
            if index == 0 {
                std::thread::sleep(Duration::from_millis(400));
                socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").unwrap();
            } else { open.push(socket); }
        }
    });
    let client = awui_client::Client::builder(base).with_timeout(Duration::from_secs(60)).build().unwrap();
    let calls = std::rc::Rc::new(std::cell::Cell::new(0));
    let limit = std::rc::Rc::new(std::cell::Cell::new(u32::MAX));
    let (count, most) = (calls.clone(), limit.clone());
    awui_client::keep_alive(Some(std::rc::Rc::new(move || { count.set(count.get() + 1); count.get() < most.get() })));
    client.theme().unwrap();
    assert!(calls.get() > 3, "only {} calls while the answer took 400 ms", calls.get());

    calls.set(0);
    limit.set(5);
    let started = Instant::now();
    let error = client.theme().unwrap_err();
    assert!(error.to_string().contains("stopped waiting"), "{error}");
    assert!(started.elapsed() < Duration::from_secs(10));
    awui_client::keep_alive(None);
}
