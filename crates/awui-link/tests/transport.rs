//! The first transport proof uses actual loopback TCP and two independent identities.
//! Loopback is deliberately not trusted: every rejection goes through the production TLS verifier.

#[path = "support/mod.rs"]
mod support_core;
#[path = "support/transport.rs"]
mod support;

use std::{sync::{Arc, Mutex}, time::Duration};
use tokio::io::AsyncWriteExt;
use awui_link::{cert::IdentityCertificate, identity::Identity, manager::{Computer, Direction, LinkManager, ManagerConfig, ReconnectIntervals, keep_direction}, protocol::{ErrorCode, LinkMethod, MAX_CONCURRENT_STREAMS, MAX_FRAME_BYTES, MAX_REQUESTS_IN_FLIGHT}, rpc::{RpcConfig, RpcConnection, RpcError}};
use serde_json::{Value, json};
use support::{TestDirectory, TestHost, TwoComputers, empty, settled_request, until};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pinned_link_is_bidirectional_on_one_connection() {
    let pair = TwoComputers::start().await;
    pair.pair().await;
    let a_rpc = pair.a_rpc();
    let b_rpc = pair.b_rpc();
    let welcome: Value = a_rpc.request(LinkMethod::LinkHello, &empty()).await.unwrap();
    assert_eq!(welcome["echo"], "B");
    let reverse: Value = b_rpc.request(LinkMethod::SessionList, &json!({})).await.unwrap();
    assert_eq!(reverse["echo"], "A");
    assert_eq!(pair.a.connection_count(), 1);
    assert_eq!(pair.b.connection_count(), 1);
    let one = pair.a.generation(&pair.b_id());
    let again: Value = b_rpc.request(LinkMethod::LinkInfo, &empty()).await.unwrap();
    assert_eq!(again["echo"], "A");
    assert_eq!(pair.a.generation(&pair.b_id()), one);
    pair.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wrong_server_key_is_refused_at_the_right_address() {
    let pair = TwoComputers::start().await;
    let dir = TestDirectory::new("wrong-pin");
    let identity = Identity::load_or_create(dir.path()).unwrap();
    let manager = LinkManager::new(identity.clone(), IdentityCertificate::for_identity(&identity).unwrap(), Arc::new(TestHost { name: "attacker", hanging: false, invocations: Arc::new(Mutex::new(vec![])) }));
    let manager = Arc::new(manager);
    manager.add_computer(Computer::new([7; 32], pair.b.address().unwrap()));
    let result = manager.dial_once(pair.b.address().unwrap()).await;
    assert!(result.is_err());
    assert_eq!(pair.b.connection_count(), 0);
    manager.stop().await;
    pair.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unpinned_client_cannot_connect_without_a_pairing_window() {
    let pair = TwoComputers::start().await;
    let identity = Identity::generate();
    let client = Arc::new(LinkManager::new(identity.clone(), IdentityCertificate::for_identity(&identity).unwrap(), Arc::new(TestHost { name: "stranger", hanging: false, invocations: Arc::new(Mutex::new(vec![])) })));
    let outcome = client.dial_once(pair.b.address().unwrap()).await;
    assert!(outcome.is_err());
    assert_eq!(pair.b.connection_count(), 0);
    client.stop().await;
    pair.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ordinary_reconnect_requires_a_pin_while_pairing_is_open() {
    let pair = TwoComputers::start().await;
    let identity = Identity::generate();
    let client = Arc::new(LinkManager::new(identity.clone(), IdentityCertificate::for_identity(&identity).unwrap(), Arc::new(TestHost { name: "reconnect", hanging: false, invocations: Arc::new(Mutex::new(vec![])) })));
    client.pairing_window().open();
    let computer = Computer::new(pair.b.fingerprint(), pair.b.address().unwrap());
    assert!(client.dial_once(computer.addresses[0]).await.is_err(), "a pinned reconnect must reject an unpinned peer when no redemption is open");
    pair.b.pairing_window().open();
    assert!(client.dial_once(computer.addresses[0]).await.is_err(), "a target's pairing window cannot relax the ordinary reconnect verifier");
    assert!(client.dial_pairing(computer.addresses[0]).await.is_ok(), "the explicit redemption path can still use pairing");
    client.pairing_window().close();
    pair.b.pairing_window().close();
    let address = computer.addresses[0];
    client.add_computer(computer);
    pair.b.add_computer(Computer::new(client.fingerprint(), client.address().unwrap_or_else(||"127.0.0.1:1".parse().unwrap())));
    assert!(client.dial_once(address).await.is_ok(), "a correctly pinned reconnect succeeds");
    client.start().await;
    assert_eq!(client.connection_count(), 1);
    client.stop().await;
    pair.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pairing_dial_requires_the_owner_initiated_window() {
    let pair = TwoComputers::start().await;
    let identity = Identity::generate();
    let client = Arc::new(LinkManager::new(identity.clone(), IdentityCertificate::for_identity(&identity).unwrap(), Arc::new(TestHost { name: "stranger", hanging: false, invocations: Arc::new(Mutex::new(vec![])) })));
    assert!(client.dial_pairing(pair.b.address().unwrap()).await.is_err());
    client.stop().await;
    assert!(pair.b.connection_count() == 0);
    pair.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stopping_closes_pairing_sockets_and_refuses_late_installs() {
    let pair = TwoComputers::start().await;
    pair.b.pairing_window().open();
    let identity = Identity::generate();
    let client = Arc::new(LinkManager::new(identity.clone(), IdentityCertificate::for_identity(&identity).unwrap(), Arc::new(TestHost { name: "stop", hanging: false, invocations: Arc::new(Mutex::new(vec![])) })));
    client.pairing_window().open();
    let (rpc, peer) = client.dial_pairing(pair.b.address().unwrap()).await.unwrap();
    assert_eq!(peer, pair.b.fingerprint());
    client.stop().await;
    assert_eq!(tokio::time::timeout(Duration::from_millis(500), rpc.closed()).await.unwrap(), awui_link::rpc::CloseReason::Closed);
    assert_eq!(client.connection_count(), 0);
    assert!(matches!(client.dial_once(pair.b.address().unwrap()).await, Err(awui_link::manager::ManagerError::Stopped)));
    pair.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_three_prepin_methods_reach_an_open_window_and_none_after_it_closes() {
    let pair = TwoComputers::start().await;
    pair.b.pairing_window().open();
    let identity = Identity::generate();
    let client = Arc::new(LinkManager::new(identity.clone(), IdentityCertificate::for_identity(&identity).unwrap(), Arc::new(TestHost { name: "stranger", hanging: false, invocations: Arc::new(Mutex::new(vec![])) })));
    client.pairing_window().open();
    let (rpc, peer) = client.dial_pairing(pair.b.address().unwrap()).await.unwrap();
    assert_eq!(peer, pair.b.fingerprint());
    assert_eq!(client.connection_count(), 0);
    assert_eq!(pair.b.connection_count(), 0);
    for method in [LinkMethod::LinkHello, LinkMethod::LinkRedeem, LinkMethod::LinkRequest] {
        if method == LinkMethod::LinkRedeem {
            let request = rpc.redeem_proof(&awui_link::pairing::LinkSecret::from_bytes([9; 16])).unwrap();
            let answer = rpc.request(method, &request).await.unwrap();
            assert_eq!(answer["echo"], "B");
        } else {
            let answer = rpc.request(method, &json!({})).await.unwrap();
            assert_eq!(answer["echo"], "B");
        }
    }
    for method in [LinkMethod::Ping, LinkMethod::LinkInfo, LinkMethod::SessionList] {
        assert!(matches!(rpc.request(method, &json!({})).await, Err(RpcError::Link(ref error)) if error.code == ErrorCode::NotLinked));
    }
    pair.b.pairing_window().close();
    let answer = rpc.request(LinkMethod::LinkHello, &json!({})).await;
    assert!(matches!(answer, Err(RpcError::Link(ref error)) if error.code == ErrorCode::NotLinked));
    client.stop().await;
    pair.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nearby_decisions_require_a_pairing_connection_and_a_discovered_identity() {
    let pair = TwoComputers::start().await;
    pair.pair().await;
    let decision = json!({"id":0,"words":["a","b","c","d"]});
    for method in [LinkMethod::LinkRequestReply,LinkMethod::LinkRequestDecision] {
        assert!(matches!(pair.a_rpc().request(method,&decision).await,Err(RpcError::Link(ref error)) if error.code==ErrorCode::MethodNotFound));
    }
    let pair = TwoComputers::start().await;
    pair.b.pairing_window().open();
    let identity=Identity::generate();let client=Arc::new(LinkManager::new(identity.clone(),IdentityCertificate::for_identity(&identity).unwrap(),Arc::new(TestHost {name:"stranger",hanging:false,invocations:Arc::new(Mutex::new(vec![]))})));
    client.pairing_window().open();
    let (rpc,_)=client.dial_pairing(pair.b.address().unwrap()).await.unwrap();
    // Pairing transport and the target's authenticated caller alone do not create requester trust.
    assert_eq!(rpc.request_typed::<_,Value>(LinkMethod::LinkHello,&empty()).await.unwrap()["echo"],"B");
    let (_,_)=client.dial_discovery(pair.b.address().unwrap()).await.unwrap();
    assert!(client.nearby_permissions(pair.b.fingerprint()));
    let (other,_)=client.dial_pairing(pair.b.address().unwrap()).await.unwrap();
    assert!(!client.nearby_permissions(pair.b.fingerprint()));
    let _=other;
    let (rpc,_)=client.dial_discovery(pair.b.address().unwrap()).await.unwrap();
    let denied:Result<Value,_>=rpc.request_typed(LinkMethod::LinkRequestDecision,&decision).await;
    assert!(matches!(denied,Err(RpcError::Link(ref error)) if error.code==ErrorCode::MethodNotFound));
    client.stop().await;pair.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn approved_pairing_sockets_promote_only_the_original_once() {
    let pair=TwoComputers::fast().await;
    pair.a.pairing_window().open();pair.b.pairing_window().open();
    let (outgoing,_)=pair.a.dial_discovery(pair.b.address().unwrap()).await.unwrap();
    let owner=pair.a.identity().fingerprint();
    let peer=awui_link::manager::parse_fingerprint(&owner).unwrap();
    // Resolve the peer side while only one pairing socket from A exists; a second dial would
    // make pairing_for(peer) ambiguous and the owner could approve the wrong socket.
    let incoming=until(async||pair.b.pairing_for(peer)).await;
    let (other,_)=pair.a.dial_discovery(pair.b.address().unwrap()).await.unwrap();
    // Prove B accepted the decoy before the owner pins A. An accept that completes after the
    // promotion is an ordinary pinned transport from the same identity and may replace it.
    let decoy: Value = other.request_typed(LinkMethod::LinkHello, &empty()).await.unwrap();
    assert_eq!(decoy["echo"], "B");
    pair.a.approve_nearby(&outgoing).unwrap();
    pair.b.approve_nearby(&incoming).unwrap();
    pair.a.promote_nearby(&outgoing).unwrap();
    pair.a.promote_nearby(&outgoing).unwrap_err();
    pair.b.promote_nearby(&incoming).unwrap();
    pair.b.promote_nearby(&incoming).unwrap_err();
    pair.a.promote_nearby(&other).unwrap_err();
    pair.a.retire_nearby(&outgoing);
    assert!(Arc::ptr_eq(&outgoing,&pair.a.connection(&pair.b_id()).unwrap()));
    let answer=outgoing.request_typed::<_,Value>(LinkMethod::SessionList,&empty()).await.unwrap();
    assert_eq!(answer["echo"],"B");
    pair.a.pairing_window().close();
    pair.a.promote_nearby(&outgoing).unwrap_err();
    pair.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nearby_promotion_refuses_wrong_peer_expiry_decline_and_repeated_approval() {
    let pair=TwoComputers::fast().await;
    pair.a.pairing_window().open();pair.b.pairing_window().open();
    let (rpc,_)=pair.a.dial_discovery(pair.b.address().unwrap()).await.unwrap();
    assert!(rpc.approve_nearby([9;32]).is_err());
    pair.a.approve_nearby(&rpc).unwrap();
    pair.a.approve_nearby(&rpc).unwrap_err();
    pair.a.approve_nearby(&rpc).unwrap_err();
    pair.a.pairing_window().close();
    pair.a.promote_nearby(&rpc).unwrap_err();
    // A refused promotion leaves a pairing socket, never a live pinned transport.
    assert_eq!(pair.a.connection_count(), 0);
    assert!(pair.a.connection(&pair.b_id()).is_none());
    let (unapproved,_)=pair.a.dial_discovery(pair.b.address().unwrap()).await.unwrap();
    assert!(unapproved.request_typed::<_,Value>(LinkMethod::SessionList,&empty()).await.is_err());
    assert_eq!(pair.a.connection_count(), 0);
    pair.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn simultaneous_dials_keep_the_lower_fingerprint_connection() {
    let pair = TwoComputers::fast().await;
    pair.a.add_computer(Computer::new(pair.b.fingerprint(), pair.b.address().unwrap()));
    pair.b.add_computer(Computer::new(pair.a.fingerprint(), pair.a.address().unwrap()));
    let (left, right) = tokio::join!(pair.a.dial_once(pair.b.address().unwrap()), pair.b.dial_once(pair.a.address().unwrap()));
    let (left, right) = match (left, right) {
        (Ok(left), Ok(right)) => (left, right),
        (Ok(left), Err(awui_link::manager::ManagerError::Superseded)) => {
            let right = until(async || pair.b.connection(&pair.a_id())).await;
            (left, right)
        }
        (Err(awui_link::manager::ManagerError::Superseded), Ok(right)) => {
            let left = until(async || pair.a.connection(&pair.b_id())).await;
            (left, right)
        }
        (left, right) => panic!("duplicate dial was not resolved: left={} right={}", left.err().map(|error| error.to_string()).unwrap_or("ok".into()), right.err().map(|error| error.to_string()).unwrap_or("ok".into())),
    };
    // Both dials can install before the peer's preferred socket arrives, and either answer
    // may be a socket the other end superseded. A returned dial handle must therefore be the
    // currently installed one or closed, never a different live transport.
    until(async || {
        let current_a = pair.a.connection(&pair.b_id())?;
        let current_b = pair.b.connection(&pair.a_id())?;
        ((Arc::ptr_eq(&left, &current_a) || left.is_closed())
            && (Arc::ptr_eq(&right, &current_b) || right.is_closed())).then_some(())
    }).await;
    let expected_a = keep_direction(pair.a.fingerprint(), pair.b.fingerprint());
    let expected_b = keep_direction(pair.b.fingerprint(), pair.a.fingerprint());
    until(async || {
        (pair.a.connection_count() == 1 && pair.b.connection_count() == 1
            && pair.a.direction(&pair.b_id()) == Some(expected_a) && pair.b.direction(&pair.a_id()) == Some(expected_b)
            && pair.a.connection(&pair.b_id()).is_some_and(|rpc| !rpc.is_closed())
            && pair.b.connection(&pair.a_id()).is_some_and(|rpc| !rpc.is_closed())).then_some(())
    }).await;
    // A completed request on an unchanged generation is the readiness proof; pointer identity
    // of a handle sampled during the tie is not, because the preferred socket can still land.
    let (_, answer) = settled_request(&pair.a, &pair.b_id(), LinkMethod::SessionList, &json!({})).await;
    assert_eq!(answer["echo"], "B");
    let (_, answer) = settled_request(&pair.b, &pair.a_id(), LinkMethod::SessionList, &json!({})).await;
    assert_eq!(answer["echo"], "A");
    until(async || {
        (pair.a.connection_count() == 1 && pair.b.connection_count() == 1
            && pair.a.direction(&pair.b_id()) == Some(expected_a) && pair.b.direction(&pair.a_id()) == Some(expected_b)
            && pair.a.connection(&pair.b_id()).is_some_and(|rpc| !rpc.is_closed())
            && pair.b.connection(&pair.a_id()).is_some_and(|rpc| !rpc.is_closed())).then_some(())
    }).await;
    pair.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_higher_fingerprint_computer_can_be_the_only_dialer() {
    'attempt: for _ in 0..32 {
        let pair = TwoComputers::fast().await;
        if pair.a.fingerprint() <= pair.b.fingerprint() { pair.stop().await; continue 'attempt; }
        pair.pair().await;
        assert_eq!(pair.a.direction(&pair.b_id()), Some(Direction::Dial));
        assert_eq!(pair.b.direction(&pair.a_id()), Some(Direction::Accept));
        let answer: Value = pair.a_rpc().request(LinkMethod::SessionList, &empty()).await.unwrap();
        assert_eq!(answer["echo"], "B");
        pair.stop().await;
        return;
    }
    panic!("failed to generate the requested fingerprint order in 32 attempts");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn listener_recovers_after_bounded_slow_socket_handshakes() {
    let config = ManagerConfig {
        reconnect: ReconnectIntervals { initial: Duration::from_millis(20), maximum: Duration::from_millis(100), ping: Duration::from_millis(30), dead: Duration::from_millis(80), unpinned_grace: Duration::from_secs(1) },
        max_connections: 2,
        max_connections_per_ip: 1,
        handshake_deadline: Duration::from_millis(100),
        ..Default::default()
    };
    let pair = TwoComputers::with_config(config).await;
    let mut parked = Vec::new();
    for _ in 0..4 {
        parked.push(tokio::time::timeout(Duration::from_millis(200), tokio::net::TcpStream::connect(pair.b.address().unwrap())).await.unwrap().unwrap());
    }
    // Let every handshake's injected deadline expire, including admission attempts queued behind it.
    tokio::time::sleep(Duration::from_millis(400)).await;
    drop(parked);
    pair.pair().await;
    let answer: Value = pair.a_rpc().request(LinkMethod::SessionList, &empty()).await.unwrap();
    assert_eq!(answer["echo"], "B");
    pair.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn killed_socket_reconnects_with_backoff_and_still_carries_both_directions() {
    let pair = TwoComputers::fast().await;
    pair.pair().await;
    pair.a.start().await;
    pair.b.start().await;
    let first_a = pair.a.connection(&pair.b_id()).unwrap();
    let first_b = pair.b.connection(&pair.a_id()).unwrap();
    let first_generation_a = pair.a.generation(&pair.b_id()).unwrap();
    pair.b.connection(&pair.a_id()).unwrap().close(awui_link::rpc::CloseReason::Closed);
    // A replacement can pass through a moment with no installed socket on one end while the
    // peer's preferred socket is still handshaking. Wait for a request that survives its
    // generation instead of sampling an Arc at one instant.
    let (generation_a, ping) = until(async || {
        let current_a = pair.a.connection(&pair.b_id())?;
        let current_b = pair.b.connection(&pair.a_id())?;
        if Arc::ptr_eq(&current_a, &first_a) || Arc::ptr_eq(&current_b, &first_b)
            || current_a.is_closed() || current_b.is_closed() { return None; }
        let generation = pair.a.generation(&pair.b_id())?;
        let answer = current_a.request(LinkMethod::Ping, &empty()).await.ok()?;
        (pair.a.generation(&pair.b_id()) == Some(generation) && !current_a.is_closed()).then_some((generation, answer))
    }).await;
    assert_eq!(ping, json!({}));
    assert_ne!(generation_a, first_generation_a, "the killed socket must not come back");
    let (_, answer) = settled_request(&pair.b, &pair.a_id(), LinkMethod::SessionList, &json!({})).await;
    assert_eq!(answer["echo"], "A");
    until(async || {
        (pair.a.connection_count() == 1 && pair.b.connection_count() == 1
            && pair.a.connection(&pair.b_id()).is_some_and(|rpc| !rpc.is_closed())
            && pair.b.connection(&pair.a_id()).is_some_and(|rpc| !rpc.is_closed())).then_some(())
    }).await;
    pair.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_129th_remote_request_is_busy() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let host: Arc<dyn awui_link::rpc::Host> = Arc::new(TestHost { name: "park", hanging: true, invocations: Arc::new(Mutex::new(vec![])) });
    let input = tokio::net::TcpStream::connect(listener.local_addr().unwrap()).await.unwrap();
    let server_socket = listener.accept().await.unwrap().0;
    let server_rpc = RpcConnection::start(server_socket, host, RpcConfig { bounds: awui_link::rpc::RpcBounds { in_flight: MAX_REQUESTS_IN_FLIGHT, streams: MAX_CONCURRENT_STREAMS }, ..Default::default() });
    let (reader, mut writer) = input.into_split();
    for id in 0..129 {
        awui_link::frame::write_frame(&mut writer, &awui_link::protocol::Envelope::Request { id, m: "session.list".into(), p: json!({}) }, Duration::from_millis(200)).await.unwrap();
    }
    let mut reader = awui_link::frame::FrameReader::new(reader);
    let response = tokio::time::timeout(Duration::from_millis(400), async {
        loop {
            if let response @ awui_link::protocol::Envelope::Response { .. } = reader.read::<awui_link::protocol::Envelope>(Duration::from_millis(100)).await.unwrap() { return response; }
        }
    }).await.unwrap();
    match response {
        awui_link::protocol::Envelope::Response { id: 128, ok: false, e: Some(error), .. } => assert_eq!(error.code, ErrorCode::Busy),
        other => panic!("unexpected overflow response: {other:?}"),
    }
    server_rpc.shutdown();
}


#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_byte_over_the_frame_cap_closes_the_connection() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let accepting = listener.accept();
    let mut socket = tokio::net::TcpStream::connect(listener.local_addr().unwrap()).await.unwrap();
    let output = accepting.await.unwrap().0;
    let rpc = RpcConnection::start(output, Arc::new(support::TestHost { name: "raw", hanging: false, invocations: Arc::new(Mutex::new(vec![])) }), RpcConfig::default());
    // The frame prefix is one u32, not the usize the constant is expressed in.
    socket.write_all(&u32::try_from(MAX_FRAME_BYTES + 1).unwrap().to_be_bytes()).await.unwrap();
    tokio::time::timeout(Duration::from_millis(1500), rpc.closed()).await.unwrap();
    assert!(matches!(rpc.close_reason(), Some(awui_link::rpc::CloseReason::Io(_))));
}

/// The link can die before anyone asks about it: the reason has to be there for whoever subscribes later.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_link_that_closed_before_anyone_subscribed_still_says_so() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let socket = tokio::net::TcpStream::connect(listener.local_addr().unwrap()).await.unwrap();
    let output = listener.accept().await.unwrap().0;
    let rpc = RpcConnection::start(output, Arc::new(support::TestHost { name: "raw", hanging: false, invocations: Arc::new(Mutex::new(vec![])) }), RpcConfig::default());
    drop(socket);
    // Reading the reason does not subscribe, so nothing here saves the value by listening for it.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !rpc.is_closed() && tokio::time::Instant::now() < deadline { tokio::time::sleep(Duration::from_millis(10)).await; }
    assert!(rpc.is_closed(), "a dead link reads as open");
    tokio::time::timeout(Duration::from_secs(10), rpc.closed()).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn idle_link_is_dead_after_the_injected_keepalive_timeout() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = tokio::net::TcpStream::connect(listener.local_addr().unwrap());
    let server = listener.accept();
    let _client = client.await.unwrap();
    let (server, _) = server.await.unwrap();
    let rpc = RpcConnection::start(server, Arc::new(support::TestHost { name: "unresponsive", hanging: true, invocations: Arc::new(Mutex::new(vec![])) }), RpcConfig { intervals: awui_link::rpc::RpcIntervals { ping: Duration::from_millis(10), dead: Duration::from_millis(35), ..Default::default() }, ..Default::default() });
    let reason = tokio::time::timeout(Duration::from_millis(500), rpc.closed()).await.unwrap();
    assert_eq!(reason, awui_link::rpc::CloseReason::Deadline);
    drop(_client);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelled_request_drops_remote_work_and_restores_capacity() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = tokio::net::TcpStream::connect(listener.local_addr().unwrap()).await.unwrap();
    let server = listener.accept().await.unwrap().0;
    let host: Arc<dyn awui_link::rpc::Host> = Arc::new(TestHost { name: "park", hanging: true, invocations: Arc::new(Mutex::new(vec![])) });
    let left = RpcConnection::start(client, host.clone(), RpcConfig::default());
    let right = RpcConnection::start(server, host, RpcConfig::default());
    let task = tokio::spawn({ let left = left.clone(); async move { left.request(LinkMethod::SessionList, &json!({})).await } });
    until(async || (left.outbound_count() == 1 && right.inbound_count() == 1).then_some(())).await;
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert_eq!(left.outstanding_capacity(), MAX_REQUESTS_IN_FLIGHT);
    until(async || right.inbound_count().eq(&0).then_some(())).await;
    let answer: Value = left.request(LinkMethod::Ping, &empty()).await.unwrap();
    assert_eq!(answer, json!({}));
    left.shutdown(); right.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn push_frame_reaches_named_stream_subscribers_and_stream_names_are_bounded() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let connect = tokio::net::TcpStream::connect(listener.local_addr().unwrap());
    let (client, accepted) = tokio::join!(connect, listener.accept());
    let (server, _) = accepted.unwrap();
    let client = client.unwrap();
    let host: Arc<dyn awui_link::rpc::Host> = Arc::new(TestHost { name: "push", hanging: false, invocations: Arc::new(Mutex::new(vec![])) });
    let left = RpcConnection::start(client, host.clone(), RpcConfig::default());
    let right = RpcConnection::start(server, host, RpcConfig::default());
    let mut receiver = right.subscribe("chat:r123");
    let stream = left.open_stream("chat:r123".into()).unwrap();
    left.push("chat:r123".into(), 981, json!({"answer":"done"})).await.unwrap();
    assert_eq!(tokio::time::timeout(Duration::from_millis(400), receiver.recv()).await.unwrap().unwrap(), (981, json!({"answer":"done"})));
    drop(stream);
    let streams = (0..64).map(|id| left.open_stream(format!("stream:{id}")).unwrap()).collect::<Vec<_>>();
    assert!(matches!(left.open_stream("overflow".into()), Err(RpcError::Busy)));
    drop(streams);
    assert!(left.open_stream("another".into()).is_ok());
    left.shutdown(); right.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn queue_overflow_closes_only_that_subscription_and_preserves_other_streams() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let connect = tokio::net::TcpStream::connect(listener.local_addr().unwrap());
    let (client, accepted) = tokio::join!(connect, listener.accept());
    let (server, _) = accepted.unwrap();
    let host: Arc<dyn awui_link::rpc::Host> = Arc::new(TestHost { name: "backpressure", hanging: false, invocations: Arc::new(Mutex::new(vec![])) });
    let left = RpcConnection::start(client.unwrap(), host.clone(), RpcConfig::default());
    let right = RpcConnection::start(server, host, RpcConfig::default());
    let mut full = right.subscribe("chat:bounded");
    let _stream = left.open_stream("chat:bounded".into()).unwrap();
    for seq in 0..300 { left.push("chat:bounded".into(), seq, json!(seq)).await.unwrap(); }
    // The ping response proves every earlier push was dispatched on this ordered connection.
    let before: Value = left.request(LinkMethod::Ping, &empty()).await.unwrap();
    assert_eq!(before, json!({}), "the saturated stream must not close its healthy link");
    for seq in 0..256 { assert_eq!(tokio::time::timeout(Duration::from_secs(2), full.recv()).await.unwrap(), Some((seq, json!(seq)))); }
    let after=full.recv().await;
    assert!(after.is_none(),"a saturated receiver must notice lost frames; after={after:?}, closed={}",full.is_closed());
    drop(full);
    assert!(!left.is_closed() && !right.is_closed());
    let mut fresh = right.subscribe("chat:bounded");
    left.push("chat:bounded".into(), 1000, json!({"image":"materialized"})).await.unwrap();
    assert_eq!(tokio::time::timeout(Duration::from_secs(2), fresh.recv()).await.unwrap().unwrap(), (1000,json!({"image":"materialized"})));
    let answer: Value = left.request(LinkMethod::Ping, &empty()).await.unwrap();
    assert_eq!(answer,json!({}));
    left.shutdown(); right.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn oversize_push_fails_before_the_writer_and_leaves_the_link_healthy() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let connect = tokio::net::TcpStream::connect(listener.local_addr().unwrap());
    let (client, accepted) = tokio::join!(connect, listener.accept());
    let (server, _) = accepted.unwrap();
    let client = client.unwrap();
    let host: Arc<dyn awui_link::rpc::Host> = Arc::new(TestHost { name: "push", hanging: false, invocations: Arc::new(Mutex::new(vec![])) });
    let left = RpcConnection::start(client, host.clone(), RpcConfig::default());
    let right = RpcConnection::start(server, host, RpcConfig::default());
    let mut receiver = right.subscribe("chat:r123");
    let _stream = left.open_stream("chat:r123".into()).unwrap();
    // The payload alone is exactly the frame cap, so its envelope is over it. Validation rejects it locally.
    assert!(matches!(left.push("chat:r123".into(), 1, json!("x".repeat(MAX_FRAME_BYTES))).await, Err(RpcError::Link(ref error)) if error.code == ErrorCode::Limit));
    assert!(!left.is_closed());
    assert!(!right.is_closed());
    left.push("chat:r123".into(), 2, json!({"answer":"done"})).await.unwrap();
    assert_eq!(tokio::time::timeout(Duration::from_millis(400), receiver.recv()).await.unwrap().unwrap(), (2, json!({"answer":"done"})));
    let answer: Value = left.request(LinkMethod::Ping, &empty()).await.unwrap();
    assert_eq!(answer, json!({}));
    left.shutdown(); right.shutdown();
}

/// Only the computer that redeemed a code knows an address. After both restart it must dial again whichever
/// fingerprint is the lower; the link once stayed down for good when that was the other one's.
#[tokio::test]
async fn the_only_side_with_an_address_dials_after_a_restart() {
    for a_knows in [true, false] {
        let pair = TwoComputers::fast().await;
        let (knows, waits) = if a_knows { (&pair.a, &pair.b) } else { (&pair.b, &pair.a) };
        let mut unreachable = Computer::new(knows.fingerprint(), knows.address().unwrap());
        unreachable.addresses.clear();
        waits.add_computer(unreachable);
        knows.add_computer(Computer::new(waits.fingerprint(), waits.address().unwrap()));
        waits.start().await;
        knows.start().await;
        until(async || (pair.a.connection_count() == 1 && pair.b.connection_count() == 1).then_some(())).await;
        pair.stop().await;
    }
}
