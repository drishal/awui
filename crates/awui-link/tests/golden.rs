//! Checked-in request/response JSON is the v1 compatibility contract.
//! Fixtures are generated from the types once; ordinary tests only compare and require no filesystem writes.

use awui_link::protocol::*;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::{Path, PathBuf}};

fn workspace() -> WorkspaceInfo {
    WorkspaceInfo { id: "awui".into(), path: "/work/awui".into(), name: "awui".into() }
}

fn snapshot() -> ChatSnapshot {
    ChatSnapshot {
        chat_id: "chat-1".into(), session_id: Some("fake:one".into()), harness_id: "fake".into(), status: "running".into(),
        capabilities: BTreeMap::from([("supportsSteer".into(), true)]), items: vec![json!({"type":"assistant","text":"working"})],
        title: "Fix the parser".into(), extra: BTreeMap::new(),
    }
}

fn session() -> SessionSummary {
    SessionSummary {
        id: "fake:one".into(), harness_id: "fake".into(), title: "Fix the parser".into(), updated_at: Some("2026-12-10T12:00:00Z".into()),
        workspace_id: "awui".into(), message_count: Some(1), live_chat_id: Some("chat-1".into()), status: Some("running".into()),
        asking: Some(false), origin: Some("link:abcdef".into()), extra: BTreeMap::new(),
    }
}

fn attach() -> SessionAttachResponse {
    SessionAttachResponse { remote_chat_id: "desk-chat-1".into(), snapshot: snapshot(), seq: 981, reset: false }
}

fn catalog() -> CatalogGetResponse {
    CatalogGetResponse {
        harnesses: vec![HarnessInfo { id: "fake".into(), display_name: "Fake".into(), available: true, supports_read_only_open: true, permission_modes: vec!["auto-edit".into()], models: vec![ModelInfo { key: "fake/test".into(), provider: "fake".into(), name: "Test".into(), levels: vec!["high".into()] }], thinking_levels: vec!["high".into()] }],
        roles: vec![RoleInfo { id: "implementer".into(), label: "Implementer".into(), description: "Writes the change".into() }],
        folders: vec![workspace()],
    }
}

fn grant() -> LinkGrant {
    LinkGrant { level: Level::RunAgents, folders: vec!["/work".into()], harnesses: vec!["fake".into()], ceiling: Some(PermissionCeiling::AutoEdit), max_tasks: Some(4), ask_first: false }
}

fn decision_answer() -> InteractionAnswer {
    InteractionAnswer::Select { value: "keep".into() }
}

fn decision() -> Decision {
    Decision { decision_id: "approach".into(), question: "Which approach?".into(), message: Some("Choose carefully".into()), kind: DecisionKind::Select, options: vec!["keep".into(), "replace".into()] }
}

macro_rules! cases {
    ($name:ident, $req:expr, $res:expr) => {
        cases!(@value concat!(stringify!($name), "-request"), $req);
        cases!(@value concat!(stringify!($name), "-response"), $res);
    };
    ($name:ident, $res:expr) => {
        cases!(@value concat!(stringify!($name), "-request"), EmptyRequest {});
        cases!(@value concat!(stringify!($name), "-response"), $res);
    };
    (@value $file:expr, $value:expr) => {{
        let value = $value;
        assert_golden::<_>($file, &value);
    }};
}

fn golden_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

fn assert_golden<T>(name: &str, value: &T)
where
    T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug,
{
    let path = golden_dir().join(format!("{name}.json"));
    if std::env::var_os("AWUI_UPDATE_GOLDENS").is_some() {
        std::fs::create_dir_all(golden_dir()).expect("golden directory");
        let mut bytes = serde_json::to_vec_pretty(value).expect("serialize fixture");
        bytes.push(b'\n');
        std::fs::write(&path, bytes).expect("write requested golden");
    }
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{} must be checked in: {error}", path.display()));
    let stored: Value = serde_json::from_slice(&bytes).expect("the checked-in golden is valid JSON");
    assert_eq!(&stored, &serde_json::to_value(value).expect("serialize the golden example"), "{name} drifted; review the compatibility change and regenerate intentionally");
    let decoded: T = serde_json::from_value(stored).unwrap_or_else(|error| panic!("{name} no longer decodes: {error}"));
    assert_eq!(&decoded, value, "{name} does not round-trip");
    assert_eq!(serde_json::to_value(&decoded).expect("serialize the decoded example"), serde_json::to_value(value).expect("serialize the reference"));
}

/// The one push that belongs to no method's request or response.
#[test]
fn a_changed_grant_is_pushed_in_a_stable_shape_that_older_subscribers_read_as_an_event() {
    let notice = OverviewNotice::GrantChanged { grant: grant() };
    let wire = json!({"type":"grant_changed","grant":{"level":"run_agents","folders":["/work"],"harnesses":["fake"],"ceiling":"auto-edit","maxTasks":4,"askFirst":false}});
    assert_eq!(serde_json::to_value(&notice).unwrap(), wire);
    assert_eq!(serde_json::from_value::<OverviewNotice>(wire.clone()).unwrap(), notice);
    let event = serde_json::from_value::<OverviewEvent>(wire).expect("a subscriber from before the notice keeps its stream");
    assert_eq!((event.kind.as_str(), event.id), ("grant_changed", None));
    assert!(serde_json::from_value::<OverviewNotice>(json!({"type":"session","id":"fake:one"})).is_err(), "a session's event is not a notice");
}

#[test]
fn every_v1_method_has_a_request_and_response_golden() {
    cases!(link_hello, LinkHelloResponse { name: "Desk".into(), fp: "cd".repeat(32) });
    cases!(link_redeem, LinkRedeem { proof: "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=".into() }, LinkRedeemResponse { name: "Desk".into(), grants_to_you: grant() });
    cases!(link_request, LinkRequestResponse { words: ["amber".into(), "otter".into(), "river".into(), "nine".into()] });
    cases!(link_request_reply, LinkApprovalsRequest { id: 1, words: ["amber".into(), "otter".into(), "river".into(), "nine".into()], grant: LinkGrant::default(), grants_to_you: LinkGrant::default() }, LinkApprovalsResponse {});
    cases!(link_request_decision, LinkApprovalsRequest { id: 1, words: ["amber".into(), "otter".into(), "river".into(), "nine".into()], grant: LinkGrant::default(), grants_to_you: LinkGrant::default() }, LinkApprovalsDecision {});
    cases!(link_info, LinkInfo { proto: LinkInfo::PROTOCOL_VERSION, features: vec!["sessions".into(), "tasks".into()], version: "0.1.0".into(), name: "Desk".into(), capabilities: vec![Capability::Discover, Capability::SessionsRead], folders: vec![workspace()], harnesses: catalog().harnesses, roles: catalog().roles, running: 2, asking: 1 });
    cases!(link_revoke, LinkRevoke {}, EmptyResponse {});
    cases!(ping, PingResponse {});
    cases!(overview_subscribe, EmptyRequest {}, OverviewSubscribeResponse { cursor: 43, reset: false, replayed: vec![OverviewEvent { kind: "session".into(), id: Some("fake:one".into()), summary: SessionSummaryDelta { native_id: Some("native-1".into()), harness_id: Some("fake".into()), workspace_id: Some("awui".into()), title: Some("Fix the parser".into()), updated_at: Some("2026-12-10T12:00:00Z".into()), message_count: Some(1), live_chat_id: Some("chat-1".into()), status: Some("running".into()), asking: Some(false), inbox: Some(false), disposed: None, agent_status: None, extra: BTreeMap::new() } }], grant: Some(grant()) });
    cases!(session_list, SessionListRequest { limit: Some(MAX_SESSION_ROWS) }, SessionListResponse { sessions: vec![session()], workspaces: vec![workspace()], errors: vec![] });
    cases!(session_history, SessionHistoryRequest { session_id: "fake:one".into(), tail: true, head_chars: Some(200), tail_chars: Some(20_000) }, SessionHistoryResponse { session_id: "fake:one".into(), snapshot: snapshot(), history: ChatHistory { items: vec![json!({"type":"assistant","text":"done"})], truncated: false, reset: false, seq: 981, extra: BTreeMap::new() } });
    cases!(session_attach, SessionAttachRequest { session_id: "fake:one".into(), after_seq: Some(980), stream:None }, attach());
    cases!(session_detach, SessionDetachRequest { remote_chat_id: "desk-chat-1".into() }, EmptyResponse {});
    cases!(catalog_get, catalog());
    cases!(projects_match, ProjectsMatchRequest { remote_urls: vec!["git@example.test:owner/awui.git".into()], basename: "awui".into() }, ProjectsMatchResponse { projects: vec![workspace()] });
    cases!(task_open, TaskOpenRequest { routing: TaskRouting { computer: Some("lab".into()), folder: Some("/work/awui".into()) }, launch: TaskLaunch { harness_id: "fake".into(), workspace_path: "/work/awui".into(), model: Some("fake/test".into()), thinking_level: Some("high".into()), role: Some("implementer".into()), role_decides: true, isolation: TaskIsolation::Worktree, read_only: false, write_scope: Some(vec!["src/**".into()]) }, brief: Some("Fix the parser".into()), client_request_id: "request-1".into(), remaining_depth: 2, parent_title: Some("Parent".into()) }, TaskOpenResponse { remote_task_id: "task-1".into(), chat_id: "desk-chat-1".into(), session_id: Some("fake:one".into()), isolated: None, config: json!({"model":"fake/test"}), attach: attach(), deduplicated: false });
    cases!(task_attach, TaskAttachRequest { remote_task_id: "task-1".into(), after_seq: Some(980), stream: None }, attach());
    cases!(task_cancel, TaskCancelRequest { remote_task_id: "task-1".into() }, EmptyResponse {});
    cases!(task_decision, TaskDecisionRequest { remote_task_id: "task-1".into(), decision: decision() }, TaskDecisionResponse { decision_id: "approach".into(), answer: decision_answer(), outcome: Some("keep".into()), denial_reason: None });
    cases!(task_decision_answer, TaskDecisionAnswerRequest { remote_task_id: "task-1".into(), decision_id: "approach".into(), answer: decision_answer(), outcome: Some("keep".into()), denial_reason: None }, EmptyResponse {});
    cases!(session_open, SessionOpenRequest { harness_id: "fake".into(), workspace_id: "awui".into(), workspace_path: "/work/awui".into(), prompt: Some("Fix the parser".into()), model: Some("fake/test".into()), thinking_level: Some("high".into()), permission_mode: Some("auto-edit".into()), read_only: false, client_request_id: Some("open-1".into()), continued_upload_id: None, continuation_id: None, seed: None }, SessionOpenResponse { chat_id: "desk-chat-1".into(), session_id: Some("fake:one".into()), isolated: None, attach: attach() });
    cases!(session_command, SessionCommandRequest { remote_chat_id: "desk-chat-1".into(), command: SessionCommand::Answer { request_id: "approval-1".into(), answer: InteractionAnswer::Confirm { confirmed: true }, denial_reason: None }, idempotency_key: "command-1".into() }, AnswerAccepted { outcome: json!("answered") });
    cases!(session_upload, SessionUploadRequest { remote_chat_id: "desk-chat-1".into(), name: "screen.png".into(), mime: "image/png".into(), bytes: "AAEC".into(), upload_id: "upload-1".into(), index: 0, total_bytes: 3, last_chunk: true }, SessionUploadResponse { id: "image-1".into(), mime_type: "image/png".into() });
    cases!(fs_stat, FsPathRequest { path: "/work/awui/src/lib.rs".into() }, FsStatResponse { kind: FsEntryType::File, size: 4, mtime_ms: 1_700_000_000_000, mode: 0o100644 });
    cases!(fs_list, FsListRequest { path: "/work/awui/src".into(), limit: Some(MAX_FS_ENTRIES) }, FsListResponse { entries: vec![FsListEntry { name: "lib.rs".into(), kind: FsEntryType::File, size: 4 }], truncated: false });
    cases!(fs_read, FsReadRequest { path: "/work/awui/src/lib.rs".into(), offset: Some(0), length: Some(MAX_FS_BYTES) }, FsReadResponse { data: "AAEC".into(), size: 3, eof: true });
    cases!(fs_write, FsWriteRequest { path: "/work/awui/src/lib.rs".into(), data: "AAEC".into(), mode: FsWriteMode::Overwrite, expect_mtime_ms: Some(1_700_000_000_000) }, FsWriteResponse { size: 3, mtime_ms: 1_700_000_000_000 });
    cases!(handoff_continued, ContinuationRequest { session_id: "fake:one".into() }, ContinuationResponse { worktree: "/work/awui/.awui/worktrees/continue-ho_0123456789abcdef".into() });
    cases!(handoff_export, HandoffExportRequest { worktree: "/work/awui/.awui/worktrees/continue-1".into() }, HandoffExportResponse { export_id: "export-1".into(), size: 3, sha256: "ab".repeat(32), head: "cd".repeat(20) });
    cases!(handoff_read, HandoffReadRequest { export_id: "export-1".into(), index: 0 }, HandoffReadResponse { data: "AAEC".into(), eof: true });
    cases!(handoff_source, HandoffSourceRequest { continuation_id: "ho_0123456789abcdef".into(), turn: Some(2), page: Some(0), limit: Some(40) }, HandoffSourceResponse { text: "From Fake · turn 2\n\n1 item.\n\nUser: second question".into(), items: vec![json!({"kind":"user","id":"u-2","text":"second question"})], truncated: false });
    cases!(handoff_begin, HandoffBeginRequest { repo_cwd: "/work/awui".into(), size: 3, sha256: "ab".repeat(32) }, HandoffBeginResponse { upload_id: "upload-1".into() });
    cases!(handoff_chunk, HandoffChunkRequest { upload_id: "upload-1".into(), index: 0, data: "AAEC".into() }, EmptyResponse {});
    cases!(handoff_finish, HandoffFinishRequest { upload_id: "upload-1".into() }, HandoffFinishResponse { worktree: "/work/awui/.awui/worktrees/continue-1".into(), upload_id: "upload-1".into(), continuation_id: "ho_0123456789abcdef".into() });
    cases!(handoff_abort, HandoffAbortRequest { upload_id: "upload-1".into() }, EmptyResponse {});
    cases!(term_open, TermOpenRequest { cwd: "/work/awui".into(), cols: 120, rows: 40, client_request_id: Some("terminal-open-1".into()) }, TermOpenResponse { term_id: "term-1".into(), created_at: 1_700_000_000_000 });
    cases!(term_input, TermInputRequest { term_id: "term-1".into(), data: "AAEC".into(), viewer_id: Some("viewer-1".into()) }, EmptyResponse {});
    cases!(term_resize, TermResizeRequest { term_id: "term-1".into(), cols: 160, rows: 48, viewer_id: Some("viewer-1".into()) }, EmptyResponse {});
    cases!(term_close, TermCloseRequest { term_id: "term-1".into(), viewer_id: Some("viewer-1".into()) }, EmptyResponse {});
    cases!(term_detach, TermDetachRequest { term_id: "term-1".into(), viewer_id: "viewer-1".into() }, EmptyResponse {});
    cases!(term_attach, TermAttachRequest { term_id: "term-1".into(), after_seq: 20, viewer_id: "viewer-1".into(), stream: Some("term:viewer-1".into()), wait: Some(true) }, TermAttachResponse { replayed: 21, gap: false, output: vec![TermOutputFrame::output(21, "AAEC".into())] });
    cases!(term_list, TermListResponse { terminals: vec![TermInfo { term_id: "term-1".into(), cwd: "/work/awui".into(), cols: 120, rows: 40, created_at: 1_700_000_000_000, exited: false, last_seq: 1 }] });

    let names = std::fs::read_dir(golden_dir()).expect("golden directory").map(|entry| entry.expect("readable fixture").file_name().to_string_lossy().into_owned()).collect::<std::collections::BTreeSet<_>>();
    let expected = LinkMethod::ALL.into_iter().flat_map(|method| {
        let name = serde_json::to_value(method).expect("method string").as_str().expect("method string").replace('.', "_");
        [format!("{name}-request.json"), format!("{name}-response.json")]
    }).collect::<std::collections::BTreeSet<_>>();
    assert_eq!(names, expected, "fixture directory must have exactly one request and response for every method");
}

/// The whole-chat seed is optional and additive: a session_open without it still decodes exactly as before.
#[test]
fn session_open_accepts_and_emits_the_whole_seed() {
    let old: SessionOpenRequest = serde_json::from_value(json!({"harnessId":"fake","workspaceId":"awui","workspacePath":"/work/awui","prompt":"Fix the parser","model":null,"thinkingLevel":null,"permissionMode":null,"readOnly":false,"clientRequestId":"open-1"})).unwrap();
    assert_eq!(old.seed, None);
    assert!(!serde_json::to_value(&old).unwrap().as_object().unwrap().contains_key("seed"), "an absent seed adds no field");
    let seed = WholeSeed {
        from: "Fake".into(), project: "awui".into(), title: Some("Fix the parser".into()), todos: vec![json!({"text":"Ship it","status":"in_progress"})], summary: None, count: 1,
        turns: vec![SeedTurn { prompt: "Fix the parser".into(), images: vec![json!({"id":"img-1","mimeType":"image/png"})], steps: vec![SeedStep::Text { text: "Done".into(), thinking: "Thought".into() }, SeedStep::Steer { text: "Also test".into() }, SeedStep::Tool { name: "edit".into(), summary: "src/lib.rs".into(), output: "ok".into(), diff: "+line".into(), status: Some("failed".into()) }] }],
    };
    let request = SessionOpenRequest { seed: Some(seed.clone()), ..old };
    let value = serde_json::to_value(&request).unwrap();
    assert_eq!(value["seed"], serde_json::to_value(&seed).unwrap());
    assert_eq!(serde_json::from_value::<SessionOpenRequest>(value).unwrap(), request);
    seed.validate().expect("a small seed is valid");
    let mut broken = seed.clone(); broken.count = 2;
    assert_eq!(broken.validate().unwrap_err().code, ErrorCode::InvalidParams);
    let mut huge = seed; huge.turns[0].prompt = "x".repeat(MAX_SEED_BYTES + 1);
    assert_eq!(huge.validate().unwrap_err().code, ErrorCode::Limit);
}

/// The same session_open request with a whole-chat seed is held in its own checked-in fixture.
#[test]
fn session_open_with_a_whole_seed_has_a_stable_shape() {
    let request = SessionOpenRequest {
        harness_id: "fake".into(), workspace_id: "awui".into(), workspace_path: "/work/awui".into(), prompt: Some("carry on".into()), model: None, thinking_level: None, permission_mode: None, read_only: false, client_request_id: Some("open-seed-1".into()),
        continued_upload_id: Some("upload-1".into()), continuation_id: Some("ho_0123456789abcdef".into()),
        seed: Some(WholeSeed {
            from: "Fake".into(), project: "awui".into(), title: Some("Fix the parser".into()), todos: vec![json!({"text":"Ship it","status":"in_progress"})], summary: None, count: 1,
            turns: vec![SeedTurn { prompt: "Fix the parser".into(), images: Vec::new(), steps: vec![SeedStep::Text { text: "Done".into(), thinking: String::new() }, SeedStep::Steer { text: "Also test".into() }, SeedStep::Tool { name: "edit".into(), summary: "src/lib.rs".into(), output: "ok".into(), diff: "+line".into(), status: Some("failed".into()) }] }],
        }),
    };
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden_seed/session_open-request.json");
    let stored: Value = serde_json::from_slice(&std::fs::read(&path).expect("the seed fixture is checked in")).unwrap();
    assert_eq!(stored, serde_json::to_value(&request).unwrap(), "the seed request shape drifted");
    let decoded: SessionOpenRequest = serde_json::from_value(stored).unwrap();
    assert_eq!(decoded, request);
}

#[test]
fn redemption_refuses_a_raw_secret_or_unknown_fields() {
    for payload in [json!({"secret":"AAECAwQFBgcICQoLDA0ODw=="}), json!({"proof":"AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=","secret":"AAECAwQFBgcICQoLDA0ODw=="}), json!({"proof":"AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=","future":true})] {
        assert!(serde_json::from_value::<LinkRedeem>(payload).is_err())
    }
}

#[test]
fn envelope_and_closed_error_codes_stay_stable() {
    let messages = [
        Envelope::Request { id: 7, m: "session.list".into(), p: json!({"limit":500}) },
        Envelope::Response { id: 7, ok: true, r: Some(json!({"sessions":[]})), e: None },
        Envelope::Response { id: 7, ok: false, r: None, e: Some(LinkError::new(ErrorCode::Busy, "too many requests")) },
        Envelope::Push { s: "chat:r123".into(), seq: 981, p: json!({"type":"delta"}) },
        Envelope::Cancel { id: 7 },
    ];
    for message in messages {
        let encoded = serde_json::to_string(&message).expect("envelope");
        let decoded: Envelope = serde_json::from_str(&encoded).expect("decode envelope");
        assert_eq!(decoded, message);
    }
    for code in [ErrorCode::MethodNotFound, ErrorCode::Forbidden, ErrorCode::Busy, ErrorCode::Unsupported, ErrorCode::NoSecondHop] {
        let encoded = serde_json::to_string(&code).expect("code");
        assert_eq!(serde_json::from_str::<ErrorCode>(&encoded).expect("decode code"), code);
    }
    assert!(serde_json::from_str::<ErrorCode>("\"denied\"").is_err(), "retired refusal spellings are not silently admitted");
}

#[test]
fn requests_accept_additive_fields_and_brief_and_title_are_bounded() {
    let request: SessionListRequest = serde_json::from_value(json!({"limit":500,"future":true})).expect("additive request field");
    assert_eq!(request.effective_limit(), 500);
    assert!(request.validate().is_ok());
    assert_eq!(SessionListRequest { limit: Some(0) }.validate().expect_err("zero is not a page").code, ErrorCode::InvalidParams);
    assert_eq!(FsReadRequest { path: "/work".into(), offset: None, length: Some(MAX_FS_BYTES + 1) }.validate().expect_err("read cap").code, ErrorCode::Limit);
    assert!(serde_json::from_value::<FsReadRequest>(json!({"path":"/work","length":0})).is_err(), "zero-length reads cannot enter the typed contract");
    assert_eq!(SessionListRequest { limit: Some(501) }.effective_limit(), MAX_SESSION_ROWS);
    assert!(valid_title(&"a".repeat(MAX_TITLE_CHARS)));
    assert!(!valid_title(&"a".repeat(MAX_TITLE_CHARS + 1)));
    assert!(TaskOpenRequest { routing: TaskRouting::default(), launch: TaskLaunch { harness_id: "fake".into(), workspace_path: "/work".into(), model: None, thinking_level: None, role: None, role_decides: false, isolation: TaskIsolation::None, read_only: false, write_scope: None }, brief: Some("a".repeat(MAX_BRIEF_CHARS)), client_request_id: "a".into(), remaining_depth: 0, parent_title: None }.brief_within_bound());
    assert!(!valid_brief(&"a".repeat(MAX_BRIEF_CHARS + 1)));
    assert!(!valid_brief(" \n"));
}

#[test]
fn all_commands_and_capabilities_have_a_stable_string_form() {
    let commands = [
        SessionCommand::Send { text: "Continue".into(), images: vec!["image-1".into()], mode: SendMode::Normal },
        SessionCommand::Stop,
        SessionCommand::Answer { request_id: "request-1".into(), answer: InteractionAnswer::Cancel, denial_reason: None },
        SessionCommand::Configure { model: Some("fake/test".into()), thinking_level: None, permission_mode: Some("auto-edit".into()), agent: None },
        SessionCommand::Rename { name: "Cleanup".into() },
        SessionCommand::Steer { text: "Change direction".into() },
        SessionCommand::FollowUp { text: "Next step".into() },
        SessionCommand::QueueEdit { steering: vec!["Now".into()], follow_up: vec!["Later".into()] },
    ];
    for command in commands {
        let json = serde_json::to_string(&command).expect("encode command");
        assert_eq!(serde_json::from_str::<SessionCommand>(&json).expect("decode command"), command);
    }
    let expected = [(Capability::Discover, "discover"), (Capability::SessionsRead, "sessions.read"), (Capability::SessionsWrite, "sessions.write"), (Capability::TaskRun, "task.run"), (Capability::FsRead, "fs.read"), (Capability::FsWrite, "fs.write"), (Capability::TermOpen, "term.open")];
    for (capability, name) in expected {
        assert_eq!(serde_json::to_value(capability).unwrap(), name);
        assert_eq!(serde_json::from_value::<Capability>(json!(name)).unwrap(), capability);
    }
}

#[test]
fn task_routing_accepts_only_the_two_documented_legacy_aliases() {
    let routing: TaskRouting = serde_json::from_value(json!({"peer":"desk","peer_cwd":"/work"})).expect("legacy delegate arguments");
    assert_eq!(routing, TaskRouting { computer: Some("desk".into()), folder: Some("/work".into()) });
    assert!(!serde_json::to_string(&routing).unwrap().contains("peer"), "outbound wire always says computer/folder");
}

#[test]
fn terminal_output_accepts_legacy_and_explicit_exits() {
    let output: TermOutputFrame = serde_json::from_value(json!({"seq":1,"data":"AAEC","code":null})).unwrap();
    assert_eq!(output, TermOutputFrame::output(1, "AAEC".into()));
    assert!(!output.is_exit());
    assert_eq!(serde_json::to_value(&output).unwrap(), json!({"seq":1,"data":"AAEC","code":null}));
    for code in [Some(0), Some(1), None] {
        let exit = TermOutputFrame::exit(2, code);
        let encoded = serde_json::to_value(&exit).unwrap();
        assert_eq!(encoded["kind"], "exit");
        assert!(exit.is_exit());
        assert_eq!(serde_json::from_value::<TermOutputFrame>(encoded).unwrap(), exit);
        if let Some(code) = code {
            let legacy = serde_json::from_value::<TermOutputFrame>(json!({"seq":2,"data":"","code":code})).unwrap();
            assert!(legacy.is_exit(), "legacy code {code} must remain an exit");
            assert_eq!(legacy.kind, TermOutputKind::Output);
        }
    }
}

#[test]
fn info_rejects_a_different_major_protocol_version() {
    let info = LinkInfo::new(vec!["sessions".into()], "0.1.0");
    assert!(info.has_supported_protocol());
    assert!(!LinkInfo { proto: 2, ..info }.has_supported_protocol());
}
