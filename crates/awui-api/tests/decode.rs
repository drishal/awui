//! Golden decoding tests against responses recorded from an isolated real awui-serve.
//! These are not invented response shapes: the fake harness asked for a tool, edit,
//! recall and approval, and the SSE bytes came from the same server connection.
use awui_api::{
    Bootstrap, ChatEvent, ChatItem, ChatSnapshot, ChatStatus, ServerSettings, SessionsOverview, StreamEvent,
};
use serde_json::Value;

fn fixture(name: &str) -> &'static str {
    match name {
        "bootstrap" => include_str!("fixtures/bootstrap.json"),
        "sessions" => include_str!("fixtures/sessions.json"),
        "empty" => include_str!("fixtures/chat-empty.json"),
        "complete" => include_str!("fixtures/chat-complete.json"),
        "request" => include_str!("fixtures/chat-request.json"),
        "answered" => include_str!("fixtures/chat-answered.json"),
        "settings" => include_str!("fixtures/settings-current.json"),
        _ => panic!("unknown fixture {name}"),
    }
}

#[test]
fn real_server_settings_accept_its_absent_role_list() {
    let settings: ServerSettings = serde_json::from_str(fixture("settings")).expect("Node settings response");
    assert!(settings.values.orchestration_roles.is_empty());
    assert_eq!(settings.values.chat_width, Some(awui_api::ChatWidth::Wide));
    assert!(settings.env_overrides.is_empty());
    assert!(settings.can_restart);
    assert!(settings.editable && settings.writable);
    assert_eq!(settings.values.port, 4783);
    assert_eq!(settings.values.host.as_str(), "0.0.0.0");
}

#[test]
fn bootstrap_has_real_capabilities_and_models_can_be_read_from_chat() {
    let bootstrap: Bootstrap = serde_json::from_str(fixture("bootstrap")).unwrap();
    let harness = &bootstrap.harnesses[0];
    assert_eq!(harness.id, "fake");
    assert!(harness.capabilities.supports_model_selection);
    assert_eq!(bootstrap.auth.mode, "local");
    assert!(!bootstrap.auth.remote_enabled);
    assert!(bootstrap.auth.username.is_none());
    assert!(harness.capabilities.supports_thinking_level);
    assert!(bootstrap.extra.contains_key("ui"));
}

#[test]
fn sessions_carry_project_live_status_and_history_metadata() {
    let sessions: SessionsOverview = serde_json::from_str(fixture("sessions")).unwrap();
    assert_eq!(sessions.workspaces[0].name, "project");
    assert_eq!(sessions.sessions.len(), 1);
    let session = &sessions.sessions[0];
    assert_eq!(session.harness_id, "fake");
    assert_eq!(session.status, Some(ChatStatus::Idle));
    assert!(session.live_chat_id.is_some());
    assert!(session.inbox.unwrap_or(false));
    assert!(sessions.sessions[0].updated_at.is_some());
}

#[test]
fn tool_diff_notice_and_usage_decode_without_coercing_real_numbers() {
    let snapshot: ChatSnapshot = serde_json::from_str(fixture("complete")).unwrap();
    assert_eq!(snapshot.status, ChatStatus::Idle);
    assert!(snapshot.status.is_settled());
    assert_eq!(snapshot.config.models[0].key, "fake/echo");
    assert_eq!(snapshot.todos[1].status, "in_progress");
    assert_eq!(snapshot.usage.as_ref().unwrap().steps, 3.0);
    assert_eq!(snapshot.usage.as_ref().unwrap().cache_write, 0.0);
    assert_eq!(snapshot.items.len(), 5);
    let edit = snapshot
        .items
        .iter()
        .find_map(|item| match item {
            ChatItem::Tool(tool) if tool.diff.is_some() => Some(tool),
            _ => None,
        })
        .expect("the edit keeps its diff");
    assert_eq!(edit.diff.as_ref().unwrap().lines[0].kind, "del");
    assert_eq!(edit.diff.as_ref().unwrap().lines[1].kind, "add");
    assert_eq!(edit.diff_stat.as_ref().unwrap().added, 1);
    assert_eq!(edit.status, awui_api::ToolStatus::Done);
    assert!(snapshot.items.iter().any(|item| matches!(item, ChatItem::Notice(notice) if notice.detail_format.as_deref() == Some("markdown"))));
    assert!(snapshot.items.iter().any(
        |item| matches!(item, ChatItem::Assistant(assistant) if !assistant.thinking.is_empty())
    ));
}

#[test]
fn requests_survive_repeated_snapshots_and_resolve_through_the_answer_shape() {
    let pending: ChatSnapshot = serde_json::from_str(fixture("request")).unwrap();
    assert_eq!(pending.pending[0].kind, "confirm");
    assert!(
        pending
            .items
            .iter()
            .any(|item| matches!(item, ChatItem::Request(request) if request.outcome.is_none()))
    );
    let answered: ChatSnapshot = serde_json::from_str(fixture("answered")).unwrap();
    assert!(answered.pending.is_empty());
    assert!(answered.items.iter().any(|item| matches!(item, ChatItem::Request(request) if request.outcome.as_deref() == Some("Approved"))));
}

#[test]
fn recorded_sse_is_an_event_named_chat_not_the_payload_type() {
    for (name, expected) in [
        ("item-frame.txt", "item"),
        ("delta-frame.txt", "delta"),
        ("idle-frame.txt", "status"),
    ] {
        let text = match name {
            "item-frame.txt" => include_str!("fixtures/item-frame.txt"),
            "delta-frame.txt" => include_str!("fixtures/delta-frame.txt"),
            _ => include_str!("fixtures/idle-frame.txt"),
        };
        let data = text
            .lines()
            .find_map(|line| line.strip_prefix("data: "))
            .unwrap();
        let event: ChatEvent = serde_json::from_str(data).unwrap();
        let value = serde_json::to_value(&event).unwrap();
        assert_eq!(value["type"], expected);
        assert!(text.contains("\nevent: chat\n"));
    }
}

#[test]
fn stale_cursor_snapshot_replaces_history_and_has_a_new_cursor() {
    let text = include_str!("fixtures/stale-snapshot-frame.txt");
    assert!(text.starts_with("retry: 2000\n\nid: "));
    let data = text
        .lines()
        .find_map(|line| line.strip_prefix("data: "))
        .unwrap();
    let event: ChatEvent = serde_json::from_str(data).unwrap();
    let ChatEvent::Snapshot { snapshot } = event else {
        panic!("stale cursor did not answer a snapshot")
    };
    assert!(!snapshot.items.is_empty());
    assert!(snapshot.last_event_id > 0);
}

#[test]
fn an_item_a_client_does_not_know_remains_json_not_an_empty_row() {
    let item: ChatItem = serde_json::from_value(serde_json::json!({
        "kind": "harness_future", "id": "unknown", "type": "harness_future", "payload": [1, 2]
    }))
    .unwrap();
    assert!(matches!(item, ChatItem::Other(Value::Object(_))));
    assert_eq!(item.id(), Some("unknown"));
}

#[test]
fn stream_event_snapshot_cannot_be_confused_with_an_item() {
    let text = include_str!("fixtures/snapshot-frame.txt");
    let event: ChatEvent = serde_json::from_str(
        text.lines()
            .find_map(|line| line.strip_prefix("data: "))
            .unwrap(),
    )
    .unwrap();
    // This explicit conversion is what the stream uses for all snapshot payloads.
    if let ChatEvent::Snapshot { snapshot } = event {
        assert_eq!(snapshot.items.len(), 0);
    } else {
        panic!("snapshot had the wrong variant");
    }
    let _ = StreamEvent::Finished;
}
