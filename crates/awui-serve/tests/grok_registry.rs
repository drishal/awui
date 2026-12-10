//! Grok runs its live ACP adapter through the real service registry, never a real CLI or model.
#![cfg(unix)]
use std::path::Path;
use std::time::Duration;
use awui_api::ChatItem;
use awui_core::config::{Env, load_config};
use awui_core::user_config::read_user_config;

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn the_registry_runs_a_grok_turn_and_native_resume_without_starving_the_handshake() {
    let root=std::env::temp_dir().join(format!("awui-grok-registry-{}",rand::random::<u64>()));
    for dir in ["home/.grok","state","project","config","bin"] { std::fs::create_dir_all(root.join(dir)).unwrap(); }
    let node=std::env::var("NODE_BIN").unwrap_or_else(|_|"node".into());
    let fixture=Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fake-grok.mjs");
    let program=root.join("bin/grok");
    std::fs::write(&program,format!("#!/bin/sh\nexec '{}' '{}' --configured \"$@\"\n",node.replace('\'',"'\\''"),fixture.to_string_lossy().replace('\'',"'\\''"))).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&program,std::fs::Permissions::from_mode(0o700)).unwrap();
    let state=root.join("protocol.json");
    std::fs::write(root.join("config/config.yml"),format!("harnesses:\n  grok:\n    command: {}\n    env:\n      GROK_HOME: {}/home/.grok\n      FAKE_GROK_HOME: {}/home/.grok\n      FAKE_GROK_STATE: {}\n      GROK_DISABLE_AUTOUPDATER: \"0\"\n",serde_json::to_string(&program.to_string_lossy()).unwrap(),root.to_string_lossy(),root.to_string_lossy(),serde_json::to_string(&state.to_string_lossy()).unwrap())).unwrap();
    let env=Env::from_pairs(&[
        ("PORT","0"),("HOST","127.0.0.1"),("HOME",root.join("home").to_str().unwrap()),
        ("AWUI_CONFIG_DIR",root.join("config").to_str().unwrap()),("AWUI_STATE_DIR",root.join("state").to_str().unwrap()),
        ("WORKSPACE_ROOTS",root.join("project").to_str().unwrap()),("AWUI_HARNESSES","grok"),("AWUI_HERDR","0"),
    ]);
    let settings=read_user_config(env.get("AWUI_CONFIG_DIR").map(Path::new)).unwrap();
    let config=load_config(&env,settings.as_ref().map(|read|&read.config)).unwrap();
    let server=awui_serve::serve(config,settings,env).await.unwrap();
    let client=awui_client::Client::new(format!("http://{}",server.local_addr())).unwrap();
    assert!(client.bootstrap().unwrap().harnesses.iter().find(|harness|harness.id=="grok").unwrap().available);
    let workspace=client.open_workspace(root.join("project").to_str().unwrap()).unwrap();
    let chat=client.create_chat("grok",&workspace.id).unwrap();
    client.send_message(&chat.chat_id,"registry turn").unwrap();
    wait_for(||client.get_chat(&chat.chat_id).is_ok_and(|chat|answered(&chat,"grok says registry turn"))).await;
    let session=chat.session_id.as_deref().unwrap().split_once(':').unwrap().1.to_string();
    client.close(&chat.chat_id).unwrap();
    let resumed=client.resume_chat("grok",&workspace.id,&session).unwrap();
    wait_for(||client.get_chat(&resumed.chat_id).is_ok_and(|chat|chat.status==awui_api::ChatStatus::Idle&&chat.config.model.is_some())).await;
    client.send_message(&resumed.chat_id,"next turn").unwrap();
    wait_for(||client.get_chat(&resumed.chat_id).is_ok_and(|chat|answered(&chat,"grok says next turn"))).await;
    assert_eq!(client.get_chat(&resumed.chat_id).unwrap().usage.unwrap().turns,2.0);
    client.close(&resumed.chat_id).unwrap();
    let log:serde_json::Value=serde_json::from_reader(std::fs::File::open(state).unwrap()).unwrap();
    for launch in log["launch"].as_array().unwrap() {
        assert_eq!(launch["autoupdateDisabled"],"1","configuration cannot enable auto-updates");
        assert!(launch["argv"].as_array().unwrap().iter().any(|arg|arg=="--configured"));
    }
    assert!(log["launch"].as_array().unwrap().iter().any(|launch|launch["argv"].as_array().unwrap().iter().any(|arg|arg=="stdio")));
    server.shutdown();
    tokio::time::timeout(Duration::from_secs(5),server).await.unwrap().unwrap();
    let _=std::fs::remove_dir_all(root);
}

async fn wait_for(done:impl Fn()->bool) { tokio::time::timeout(Duration::from_secs(8),async { while !done() { tokio::time::sleep(Duration::from_millis(20)).await; } }).await.expect("the fixture responded") }
fn answered(chat:&awui_api::ChatSnapshot,text:&str)->bool { chat.status==awui_api::ChatStatus::Idle&&chat.items.iter().any(|item|matches!(item,ChatItem::Assistant(answer) if answer.text==text)) }
