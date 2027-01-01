//! The Settings calls against local sockets: the exact GET/PUT contract and typed replies.
//! No real server or user's config is involved; refusal mapping is a view-model concern.

use awui_client::{ApiError, Client, RestartSetting};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

fn response(port: u16, pending: &[&str]) -> Value {
    serde_json::from_str(&format!(r#"{{
        "editable": true, "writable": true, "canRestart": true, "launchEditable": true,
        "restartPending": {pending}, "envOverrides": ["herdr"], "futureServer": {{"kept": true}},
        "values": {{
            "port": {port}, "host": "127.0.0.1", "username": "", "hasPassword": false,
            "workspaceRoots": [], "allowedHosts": [], "allowedTailscaleUsers": [],
            "theme": "base16", "themeScheme": null, "textScale": null, "chatWidth": null, "density": null,
            "sidebarStyle": null, "sidebarLayout": null, "toolStyle": null, "statusPlace": null, "font": null,
            "autocollapseSidebar": true, "showStatusBar": false, "herdr": true, "desktopBackground": true,
            "orchestrationEnabled": true, "orchestrationAllowedModels": [], "orchestrationDeniedModels": [],
            "orchestrationRoles": [{{"id":"explorer","route":"Find paths.","prompt":"Read only.","access":"read-only","isolation":"none","harness":"pi","model":"acme/good","thinkingLevel":"low","fallbackHarness":null,"maxPerTask":3,"maxConcurrent":1,"maxPerSession":8,"maxDepth":0}}],
            "acpAgents": [], "harnessLaunch": [], "harnessInstances": [], "modelPrefs": {{}}, "agentProfiles": [],
            "harnessOrder": [], "harnessesOff": [], "harnessCheckMinutes": 0,
            "normalizerEnabled": false, "normalizerBackend": "local-clef-flash", "normalizerEndpoint": "",
            "normalizerJevBaseUrl": "https://api.typesafe.ai/v1/systemone", "normalizerJevModel": "jev-latest", "normalizerCloudflareAccountId": "",
            "normalizerMinChoiceProbability": 0.7, "normalizerMinNoul": 0.7, "normalizerCache": true, "normalizerTimeoutMs": null, "normalizerAllowFreeText": false,
            "hasJevKey": false, "hasCommandCodeKey": false, "hasCloudflareToken": false, "futureValue": {{"kept": true}}
        }}
    }}"#, pending = json!(pending))).unwrap()
}

fn read_request(stream: &mut TcpStream) -> String {
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut bytes = Vec::new();
    let mut buffer = [0; 1024];
    let expected = loop {
        let count = stream.read(&mut buffer).unwrap();
        assert!(count > 0, "request ended before its declared body");
        bytes.extend_from_slice(&buffer[..count]);
        let Some(split) = bytes.windows(4).position(|window| window == b"\r\n\r\n").map(|at| at + 4) else { continue };
        let headers = String::from_utf8_lossy(&bytes[..split]);
        let length = headers.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length").then(|| value.trim().parse::<usize>().unwrap())
        }).unwrap_or(0);
        break split + length;
    };
    while bytes.len() < expected {
        let count = stream.read(&mut buffer).unwrap();
        assert!(count > 0, "body ended before Content-Length");
        bytes.extend_from_slice(&buffer[..count]);
    }
    String::from_utf8(bytes).unwrap()
}

fn reply(stream: &mut TcpStream, status: &str, body: &str) {
    write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
}

#[test]
fn settings_read_and_save_are_a_get_then_put_with_a_changed_key_document() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        for (method, expected_body, body) in [
            ("GET", None, response(4783, &[])),
            ("PUT", Some(json!({"normalizerEnabled":true,"harnessesOff":["grok"]})), response(4800, &["port", "workspaceRoots", "futureRestart"])),
        ] {
            let (mut socket, _) = listener.accept().unwrap();
            let request = read_request(&mut socket);
            assert!(request.starts_with(&format!("{method} /api/settings HTTP/1.1\r\n")), "actual route: {request}");
            if let Some(expected_body) = expected_body {
                assert!(request.to_ascii_lowercase().contains("content-type: application/json"), "JSON content type: {request}");
                let split = request.find("\r\n\r\n").unwrap() + 4;
                let sent: Value = serde_json::from_str(&request[split..]).unwrap();
                assert_eq!(sent, expected_body);
            }
            reply(&mut socket, "200 OK", &body.to_string());
        }
    });
    let client = Client::new(base).unwrap();
    let read = client.settings().unwrap();
    assert_eq!(read.values.port, 4783);
    assert_eq!(read.extra["futureServer"], json!({"kept":true}));
    assert_eq!(read.values.extra["futureValue"], json!({"kept":true}));
    let role = &read.values.orchestration_roles[0];
    assert_eq!(role.id, "explorer");
    assert_eq!(role.route, "Find paths.");
    assert_eq!(role.access, Some(awui_client::RoleAccess::ReadOnly));
    assert_eq!(role.harness.as_deref(), Some("pi"));
    assert_eq!(role.model.as_deref(), Some("acme/good"));
    assert_eq!(role.thinking_level.as_deref(), Some("low"));
    assert_eq!(role.max_per_task, Some(3));
    assert_eq!(role.max_concurrent, Some(1));
    assert_eq!(role.max_per_session, Some(8));
    assert_eq!(role.max_depth, Some(0));
    let saved = client.save_settings(&json!({"normalizerEnabled":true,"harnessesOff":["grok"]})).unwrap();
    assert_eq!(saved.values.port, 4800);
    assert!(saved.can_restart);
    assert_eq!(saved.restart_pending[0], RestartSetting::Port);
    assert_eq!(saved.restart_pending[1], RestartSetting::WorkspaceRoots);
    assert_eq!(saved.restart_pending[2], RestartSetting::Other("futureRestart".into()));
    server.join().unwrap();
}

#[test]
fn raw_settings_keep_nullable_roles_for_a_native_draft_and_rebase() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        for method in ["GET", "PUT"] {
            let (mut socket, _) = listener.accept().unwrap();
            assert!(read_request(&mut socket).starts_with(&format!("{method} /api/settings ")));
            reply(&mut socket, "200 OK", &response(4783, &[]).to_string());
        }
    });
    let client = Client::new(base).unwrap();
    let before = client.settings_value().unwrap();
    assert_eq!(before["values"]["orchestrationRoles"][0]["fallbackHarness"], Value::Null);
    assert_eq!(before["values"]["orchestrationRoles"][0]["maxDepth"], 0);
    assert_eq!(client.save_settings_value(&json!({"orchestrationRoles":before["values"]["orchestrationRoles"].clone()})).unwrap(), before);
    server.join().unwrap();
}

#[test]
fn a_refused_save_keeps_the_servers_status_code_and_reason() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        assert!(read_request(&mut socket).starts_with("PUT /api/settings "));
        let reason = "The local Clef-flash backend needs an endpoint before the tool-card normalizer can be turned on";
        reply(&mut socket, "422 Unprocessable Entity", &json!({"code":"invalid_settings","error":reason}).to_string());
    });
    let error = Client::new(base).unwrap().save_settings(&json!({"normalizerEnabled":true})).unwrap_err();
    assert!(matches!(error, ApiError::Http { status: 422, ref code, ref message } if code == "invalid_settings" && message.contains("needs an endpoint")), "{error}");
    server.join().unwrap();
}

/// The read-only connector inventory as a server sends it. The extras (arguments, environment
/// values, headers) are transport-side detail a shared shape must neither decode nor propagate;
/// the typed fields stay exactly the ones `api::mcp_inventory` declares.
fn inventory_response() -> Value {
    json!({
        "scope": "this machine's MCP servers, filtered",
        "awui": {
            "harnessId": "awui", "displayName": "Awui", "installed": true,
            "source": null, "note": null,
            "servers": [{"name": "delegation", "transport": "stdio", "target": "awui orchestrator", "disabled": false, "awuiOwn": true}]
        },
        "groups": [{
            "harnessId": "pi", "displayName": "Pi", "installed": true,
            "source": "~/.pi/agent/mcp.json", "note": "arguments and environment values stay server-side",
            "servers": [
                {"name": "review-tools", "transport": "http", "target": "127.0.0.1:4783", "disabled": false, "awuiOwn": false},
                {"name": "paused", "transport": "stdio", "target": "tracker", "disabled": true, "awuiOwn": false}
            ]
        }],
        // Server-internal detail: present in the HTTP body, absent from the decoded shape.
        "transportExtras": {
            "arguments": ["--port", "4783"], "environment": {"PI_MCP_TOKEN": "static-test-only"},
            "headers": {"Authorization": "Bearer static-test-only"}
        }
    })
}

#[test]
fn mcp_inventory_is_a_get_whose_shape_drops_arguments_env_and_headers() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let request = read_request(&mut socket);
        assert!(request.starts_with("GET /api/mcp/inventory "), "{request}");
        assert!(!request.contains("Authorization"), "the credential header must stay reserved for streaming");
        reply(&mut socket, "200 OK", &inventory_response().to_string());
    });
    let inventory = Client::new(base).unwrap().mcp_inventory().unwrap();
    assert_eq!(inventory.scope, "this machine's MCP servers, filtered");
    // Awui's own harness folder is distinct from the user-level groups.
    assert_eq!(inventory.awui.harness_id, "awui");
    assert_eq!(inventory.awui.servers.len(), 1);
    assert!(inventory.awui.servers[0].awui_own);
    assert_eq!(inventory.awui.servers[0].transport, "stdio");
    assert!(inventory.awui.source.is_none());
    // Group fields decode in full, including the bounded reason when a source is absent.
    let group = &inventory.groups[0];
    assert_eq!(group.harness_id, "pi");
    assert_eq!(group.display_name, "Pi");
    assert!(group.installed);
    assert_eq!(group.source.as_deref(), Some("~/.pi/agent/mcp.json"));
    assert_eq!(group.note.as_deref(), Some("arguments and environment values stay server-side"));
    assert_eq!(group.servers.len(), 2);
    assert_eq!(group.servers[1].name, "paused");
    assert!(group.servers[1].disabled);
    assert!(!group.servers[1].awui_own);
    // The decoded shape carries no transport-side detail: no extra key survives decoding into
    // the typed inventory, and no argument/env/header value appears in any display field.
    let decoded = serde_json::to_value(&inventory).unwrap();
    assert!(decoded.get("transportExtras").is_none());
    let rendered = decoded.to_string();
    assert!(!rendered.contains("PI_MCP_TOKEN"), "{rendered}");
    assert!(!rendered.contains("--port"), "{rendered}");
    assert!(!rendered.contains("Bearer"), "{rendered}");
    server.join().unwrap();
}

#[test]
fn a_missing_settings_folder_stays_distinct_from_a_validation_refusal() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        read_request(&mut socket);
        reply(&mut socket, "409 Conflict", r#"{"code":"no_settings_folder","error":"This server runs without a settings folder (AWUI_CONFIG_DIR is empty)"}"#);
    });
    let error = Client::new(base).unwrap().save_settings(&json!({"port":4800})).unwrap_err();
    assert!(matches!(error, ApiError::Http { status: 409, ref code, .. } if code == "no_settings_folder"), "{error}");
    server.join().unwrap();
}
