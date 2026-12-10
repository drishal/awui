//! Linking is tested against fixed time, reference BIP-39 vectors, and the public redemption boundary.
use std::{future::Future, pin::Pin, time::Duration};

use awui_link::{
    discovery::{CommandRunner, DiscoveredComputer, Discovery, DiscoveryError, MAX_STATUS_BYTES, ProcessResult, TAILSCALE_TIMEOUT, TailscaleProbe, TokioCommandRunner},
    grants::Grant,
    pairing::{BurnReason, CodeError, LinkCode, LinkSecret, MAX_CODE_ATTEMPTS, MAX_NEARBY_REQUESTS, NearbyError, PAIRING_WINDOW_MS, PairingWindow, RedeemError, WORDS, sas_words},
    protocol::Level,
};

fn fingerprint(byte: u8) -> String { format!("{byte:02x}").repeat(32) }
fn minted() -> PairingWindow {
    PairingWindow::mint("Desk", fingerprint(1), vec!["100.64.0.1:4784".into(), "desk.tailnet:4784".into()], Grant::new(Level::RunAgents), 1000).unwrap()
}

#[test]
fn code_and_desktop_url_round_trip_without_logging_their_secret() {
    let window = minted();
    let code = window.code().unwrap();
    let encoded = code.encoded();
    assert!(encoded.starts_with("awui-link:1:"));
    let deserialized = LinkCode::parse(&encoded).unwrap();
    assert_eq!(deserialized.name, "Desk");
    assert_eq!(deserialized.fingerprint, fingerprint(1));
    assert_eq!(deserialized.addresses, code.addresses);
    assert_eq!(deserialized.expires_at, 1000 + PAIRING_WINDOW_MS);
    assert!(deserialized.secret().matches(code.secret()));
    assert!(LinkCode::parse(&code.desktop_url()).unwrap().secret().matches(code.secret()));
    assert_eq!(LinkCode::normalize(&format!(" \n{encoded}\t ")).unwrap(), encoded);
    let debug = format!("{code:?}");
    assert!(debug.contains("REDACTED"));
    assert!(!debug.contains(&encoded));
    assert!(format!("{:?}", code.secret()).contains("REDACTED"));
    assert!(!format!("{}", code.secret()).contains(&code.secret().as_standard_base64()));
}

#[test]
fn parse_rejects_bad_versions_inputs_and_address_overflow() {
    let code = LinkCode::mint("Desk", fingerprint(1), vec!["desk:4784".into()], 600_000).unwrap();
    assert!(matches!(LinkCode::parse(&code.encoded().replace("awui-link:1:", "awui-link:2:")), Err(CodeError::UnsupportedVersion)));
    for input in ["", "awui-link:1:", "awui-link:1:not-base64", &format!("awui://link?c={}&other=1", code.encoded())] {
        assert!(matches!(LinkCode::parse(input), Err(CodeError::Malformed)), "invalid input should be rejected");
    }
    assert!(matches!(LinkCode::mint("Desk", fingerprint(1), (0..5).map(|index| format!("host-{index}:4784")).collect(), 600_000), Err(CodeError::TooManyAddresses)));
    assert!(matches!(LinkCode::mint("Desk", "not-a-fingerprint", vec![], 600_000), Err(CodeError::InvalidFields)));
}

#[test]
fn secret_words_use_the_independent_bip39_checksum_vectors() {
    let vectors = [
        ([0x00; 16], "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"),
        ([0x7f; 16], "legal winner thank year wave sausage worth useful legal winner thank yellow"),
        ([0x80; 16], "letter advice cage absurd amount doctor acoustic avoid letter advice cage above"),
        ([0xff; 16], "zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo wrong"),
    ];
    for (bytes, expected) in vectors {
        let secret = LinkSecret::from_bytes(bytes);
        assert_eq!(secret.words(), expected);
        assert!(LinkSecret::from_words(expected).unwrap().matches(&secret));
        assert_eq!(LinkSecret::parse(expected).unwrap().as_standard_base64(), secret.as_standard_base64());
    }
    let valid = LinkSecret::from_bytes([0; 16]).words();
    let invalid = valid.replace("about", "able");
    assert!(matches!(LinkSecret::from_words(&invalid), Err(CodeError::Malformed)), "the final checksum word must be checked");
    assert_eq!(WORDS.len(), 2048);
    assert_eq!(WORDS[0], "abandon");
    assert_eq!(WORDS[2047], "zoo");
}

#[test]
fn five_bad_attempts_burn_a_valid_code_and_a_correct_secret_cannot_revive_it() {
    let mut window = minted();
    let secret = window.code().unwrap().secret().clone();
    for remaining in (1..MAX_CODE_ATTEMPTS).rev() {
        assert_eq!(window.redeem(&LinkSecret::from_bytes([9; 16]), 1001).unwrap_err(), (RedeemError::WrongSecret { remaining }));
    }
    assert_eq!(window.redeem(&LinkSecret::from_bytes([9; 16]), 1001).unwrap_err(), (RedeemError::Burned(BurnReason::Attempts)));
    assert_eq!(window.redeem(&secret, 1001).unwrap_err(), (RedeemError::Closed));
    assert!(!window.is_open(1001));
}

#[test]
fn expiry_burns_a_code_at_its_exact_deadline_without_counting_an_attempt() {
    let mut window = minted();
    let secret = window.code().unwrap().secret().clone();
    assert_eq!(window.redeem(&LinkSecret::from_bytes([9; 16]), 1001).unwrap_err(), (RedeemError::WrongSecret { remaining: 4 }));
    assert_eq!(window.redeem(&secret, 1000 + PAIRING_WINDOW_MS - 1).unwrap(), Grant::new(Level::RunAgents));
    assert_eq!(window.redeem(&secret, 1000 + PAIRING_WINDOW_MS).unwrap_err(), (RedeemError::Closed));

    let mut expired = minted();
    let secret = expired.code().unwrap().secret().clone();
    assert_eq!(expired.redeem(&secret, 1000 + PAIRING_WINDOW_MS).unwrap_err(), (RedeemError::Burned(BurnReason::Expired)));
    assert_eq!(expired.redeem(&secret, 1000 + PAIRING_WINDOW_MS).unwrap_err(), (RedeemError::Closed));
}

#[test]
fn sas_is_symmetric_order_independent_and_domain_separated() {
    let cases = [
        ([1_u8; 32], [2_u8; 32], ["man", "pipe", "wet", "velvet"]),
        ([0xab; 32], [0xcd; 32], ["garment", "total", "control", "cabin"]),
        ([0x42; 32], [0x24; 32], ["spy", "episode", "arrange", "pizza"]),
    ];
    for (a, b, expected) in cases {
        assert_eq!(sas_words(&a, &b), expected, "independent SHA-256 example");
        assert_eq!(sas_words(&b, &a), expected, "fingerprint order must not change the words");
    }
    assert_ne!(sas_words(&[1; 32], &[2; 32]), sas_words(&[1; 32], &[3; 32]));
}

#[test]
fn nearby_requests_dedupe_expire_and_refuse_the_seventeenth_pending_request() {
    let mut window = minted();
    for index in 0..MAX_NEARBY_REQUESTS {
        window.nearby_request(format!("requester-{index}"), format!("Laptop {index}"), fingerprint(index as u8), 1000).unwrap();
    }
    assert_eq!(window.nearby_requests().len(), 16);
    assert_eq!(window.nearby_request("seventeenth", "Laptop", fingerprint(99), 1000), Err(NearbyError::Full));
    assert_eq!(window.nearby_request("requester-0", "Laptop again", fingerprint(0), 1000), Err(NearbyError::Duplicate));
    window.prune_nearby_requests(1000 + PAIRING_WINDOW_MS);
    assert!(window.nearby_requests().is_empty());
    assert!(!window.is_open(1000 + PAIRING_WINDOW_MS));
    assert_eq!(window.nearby_request("late", "Laptop", fingerprint(0), 1000 + PAIRING_WINDOW_MS), Err(NearbyError::OutsideWindow));
    window.nearby_request("too-late", "Laptop", fingerprint(0), 1000).unwrap_err();
    window.close();
    assert!(window.nearby_requests().is_empty());
}

#[derive(Debug, Clone)]
struct CallRecord(std::sync::Arc<std::sync::Mutex<Option<Call>>>);
impl CallRecord { fn take(&self) -> Call { self.0.lock().unwrap().take().unwrap() } }

#[derive(Debug)]
struct StubRunner { result: std::sync::Mutex<Option<Result<ProcessResult, DiscoveryError>>>, last: CallRecord }
#[derive(Debug)]
struct Call { program: String, args: Vec<String>, timeout: Duration, cap: usize }
impl StubRunner {
    fn json(text: &str) -> Self { Self { result: std::sync::Mutex::new(Some(Ok(ProcessResult::success(text.as_bytes().to_vec())))), last: CallRecord(std::sync::Arc::new(std::sync::Mutex::new(None))) } }
    fn result(result: Result<ProcessResult, DiscoveryError>) -> Self { Self { result: std::sync::Mutex::new(Some(result)), last: CallRecord(std::sync::Arc::new(std::sync::Mutex::new(None))) } }
}
impl CommandRunner for StubRunner {
    fn run(&self, program: &str, args: &[&str], timeout: Duration, cap: usize) -> Pin<Box<dyn Future<Output = Result<ProcessResult, DiscoveryError>> + Send + '_>> {
        *self.last.0.lock().unwrap() = Some(Call { program: program.into(), args: args.iter().map(|arg| (*arg).into()).collect(), timeout, cap });
        let result = self.result.lock().unwrap().take().unwrap_or_else(|| Err(DiscoveryError::Test("missing stub result".into())));
        Box::pin(async move { result })
    }
}

#[tokio::test]
async fn discovery_only_lists_online_literal_tailscale_addresses_and_never_runs_tailscale_in_tests() {
    let runner = StubRunner::json(r#"{
        "Self":{"HostName":"self","TailscaleIPs":["100.64.0.1"],"Online":true},
        "Peer":{
            "nodekey:b":{"HostName":"desk","TailscaleIPs":["100.64.0.2","127.0.0.1","fd7a:115c:a1e0::2"],"Online":true},
            "nodekey:a":{"HostName":"offline","TailscaleIPs":["100.64.0.3"],"Online":false},
            "nodekey:c":{"HostName":"broken","TailscaleIPs":["not-an-ip"],"Online":true}
        }
    }"#);
    let record = runner.last.clone();
    let probe = TailscaleProbe::new(runner);
    let discovered = probe.discover().await.unwrap();
    assert_eq!(discovered, vec![
        DiscoveredComputer { name: "desk".into(), address: "100.64.0.2:4784".into() },
        DiscoveredComputer { name: "desk".into(), address: "[fd7a:115c:a1e0::2]:4784".into() },
    ]);
    let call = record.take();
    assert_eq!(call.program, "tailscale");
    assert_eq!(call.args, ["status", "--json"]);
    assert_eq!(call.timeout, TAILSCALE_TIMEOUT);
    assert_eq!(call.cap, MAX_STATUS_BYTES);
}

#[tokio::test]
async fn real_process_runner_stops_at_the_timeout_and_caps_real_stdout() {
    let runner = TokioCommandRunner;
    let result = runner.run("printf", &["hello"], TAILSCALE_TIMEOUT, MAX_STATUS_BYTES).await.unwrap();
    assert_eq!(result.stdout, b"hello");
    let result = runner.run("yes", &[], TAILSCALE_TIMEOUT, 32).await;
    assert!(matches!(result, Err(DiscoveryError::TooLarge)));
    let result = runner.run("sleep", &["5"], Duration::from_millis(20), MAX_STATUS_BYTES).await;
    assert!(matches!(result, Err(DiscoveryError::Timeout)));
}

#[tokio::test]
async fn discovery_enforces_failures_and_the_output_cap_at_the_probe_boundary() {
    let probe = TailscaleProbe::new(StubRunner::result(Ok(ProcessResult { status: Some(2), stdout: Vec::new(), stderr: b"host account details".to_vec() })));
    assert!(matches!(probe.discover().await, Err(DiscoveryError::CommandFailed { status: Some(2) })));
    let probe = TailscaleProbe::new(StubRunner::result(Ok(ProcessResult::success(vec![b'x'; MAX_STATUS_BYTES + 1]))));
    assert!(matches!(probe.discover().await, Err(DiscoveryError::TooLarge)));
    let probe = TailscaleProbe::new(StubRunner::result(Ok(ProcessResult::success(b"{}".to_vec())))).with_bounds(Duration::from_millis(1), 1, 4784);
    assert!(matches!(probe.discover().await, Err(DiscoveryError::TooLarge)));
    let probe = TailscaleProbe::new(StubRunner::result(Err(DiscoveryError::Timeout)));
    assert!(matches!(probe.discover().await, Err(DiscoveryError::Timeout)));
    let probe = TailscaleProbe::new(StubRunner::json("not JSON"));
    assert!(matches!(probe.discover().await, Err(DiscoveryError::Decode(_))));
}
