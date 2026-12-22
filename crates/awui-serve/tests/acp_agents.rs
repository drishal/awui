//! A config.yml ACP agent is its own harness through the real service registry and live child.
#![cfg(unix)]
use std::path::{Path, PathBuf};
use std::time::Duration;
use awui_api::ChatItem;
use awui_core::config::{Env,load_config};
use awui_core::user_config::read_user_config;
use serde_json::json;

struct Temporary(PathBuf);
impl Temporary { fn new() -> Self { let root=std::env::temp_dir().join(format!("awui-acp-registry-{}",rand::random::<u64>()));for dir in ["home","state","project","config","bin"]{std::fs::create_dir_all(root.join(dir)).unwrap()}Self(root) } }
impl Drop for Temporary { fn drop(&mut self) { let _=std::fs::remove_dir_all(&self.0); } }

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn configured_fields_reach_the_registry_and_its_real_acp_child() {
    let temporary=Temporary::new();
    let fixture=Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fake-acp.mjs");
    let secret_marker=temporary.0.join("env-marker");
    let state=temporary.0.join("protocol.json");
    std::fs::create_dir_all(temporary.0.join("home/bin")).unwrap();
    let program=temporary.0.join("home/bin/custom-agent");
    std::fs::write(&program,format!("#!/bin/sh\n[ -n \"$ACP_TEST_SECRET\" ] || exit 91\n[ \"$ACP_TEST_SECRET\" = \"fixture-secret\" ] || exit 92\nprintf '%s' \"$ACP_TEST_SECRET\" > \"{}\"\nexec {} {} --acp \"$@\"\n",secret_marker.to_string_lossy(),std::env::var("NODE_BIN").unwrap_or_else(|_|"node".into()),fixture.to_string_lossy())).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&program,std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::write(temporary.0.join("config/config.yml"),format!("harnesses:\n  acp:\n    - id: custom-agent\n      name: Custom Agent\n      command: ~/bin/custom-agent\n      args: [--acp, 'two words']\n      env:\n        ACP_TEST_SECRET: fixture-secret\n        FAKE_ACP_STATE: \"{}\"\n      auth_method: agent-login\n",state.to_string_lossy())).unwrap();
    let env=Env::from_pairs(&[
        ("PORT","0"),("HOST","127.0.0.1"),
        ("HOME",temporary.0.join("home").to_str().unwrap()),
        ("AWUI_CONFIG_DIR",temporary.0.join("config").to_str().unwrap()),
        ("AWUI_STATE_DIR",temporary.0.join("state").to_str().unwrap()),
        ("WORKSPACE_ROOTS",temporary.0.join("project").to_str().unwrap()),
        ("AWUI_HARNESSES","custom-agent"),("AWUI_HERDR","0"),
    ]);
    let settings=read_user_config(env.get("AWUI_CONFIG_DIR").map(Path::new)).unwrap();
    let config=load_config(&env,settings.as_ref().map(|read|&read.config)).unwrap();
    assert_eq!(config.acp_agents[0].name.as_deref(),Some("Custom Agent"));
    assert_eq!(config.acp_agents[0].command,program.to_string_lossy());
    let server=awui_serve::serve(config,settings,env).await.unwrap();
    let client=awui_client::Client::new(format!("http://{}",server.local_addr())).unwrap();
    let status=client.bootstrap().unwrap().harnesses.into_iter().find(|row|row.id=="custom-agent").unwrap();
    assert_eq!(status.display_name,"Custom Agent");
    assert!(status.available,"{status:?}");
    let workspace=client.open_workspace(temporary.0.join("project").to_str().unwrap()).unwrap();
    let chat=client.create_chat("custom-agent",&workspace.id).unwrap();
    client.send_message(&chat.chat_id,"hello custom agent").unwrap();
    tokio::time::timeout(Duration::from_secs(8),async {
        loop {
            if client.get_chat(&chat.chat_id).is_ok_and(|chat|chat.status==awui_api::ChatStatus::Idle&&chat.items.iter().any(|item|matches!(item,ChatItem::Assistant(answer)if answer.text=="acp says ok"))){break}
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.unwrap_or_else(|_|panic!("the configured ACP chat did not answer: {:?}",client.get_chat(&chat.chat_id).map(|chat|(chat.status,chat.items))));
    client.close(&chat.chat_id).unwrap();
    let log:serde_json::Value=serde_json::from_reader(std::fs::File::open(state).unwrap()).unwrap();
    assert_eq!(log["authenticate"],json!([{"methodId":"agent-login"}]));
    assert!(secret_marker.exists(),"the private field reached the CLI, not a browser");
    server.shutdown();
    tokio::time::timeout(Duration::from_secs(5),server).await.unwrap().unwrap();
}

#[test]
fn a_default_name_is_the_id_and_the_registry_honors_selection() {
    let temporary=Temporary::new();
    std::fs::write(temporary.0.join("config/config.yml"),"harnesses:\n  acp:\n    - {id: custom-agent, command: node}\n").unwrap();
    let settings=read_user_config(Some(&temporary.0.join("config"))).unwrap();
    let env=Env::from_pairs(&[("AWUI_HARNESSES","custom-agent"),("HOME",temporary.0.join("home").to_str().unwrap()),("AWUI_STATE_DIR",temporary.0.join("state").to_str().unwrap())]);
    let config=load_config(&env,settings.as_ref().map(|read|&read.config)).unwrap();
    let agent=awui_harness::acp::AcpAdapter::from_agent(&config.acp_agents[0],&config.home,&config.state_dir);
    use awui_harness::types::Adapter;
    assert_eq!(agent.display_name(),"custom-agent");
    assert_eq!(agent.auth_method,None);
}
