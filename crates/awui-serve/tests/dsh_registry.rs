//! DSH runs through its acp-flow adapter in the production registry, not generic ACP.
//! The fixture emits its native compressed log; no real DSH or model is contacted.
#![cfg(unix)]
use std::path::{Path, PathBuf};
use std::time::Duration;
use awui_api::ChatItem;
use awui_core::config::{Env, load_config};
use awui_core::user_config::read_user_config;
use serde_json::json;

struct Temporary(PathBuf);
impl Temporary {
    fn new(label: &str) -> Self {
        let root = std::env::temp_dir().join(format!("awui-dsh-registry-{label}-{}", rand::random::<u64>()));
        for dir in ["home", "state", "project", "config"] { std::fs::create_dir_all(root.join(dir)).unwrap(); }
        Self(root)
    }
    fn env(&self, script: &Path, extra: &[(&str, &str)]) -> Env {
        let home = self.0.join("home/.dsh");
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fake-dsh.mjs");
        let node = std::env::var("NODE_BIN").unwrap_or_else(|_| "node".into());
        // Keep a plain executable's launch arguments observable without an ACP protocol mock.
        std::fs::write(script, format!("#!/bin/sh\nprintf '%s\\n' \"$@\" >> \"$FAKE_DSH_MARKER\"\nexec {} {} \"$@\"\n", shell_quote(&node), shell_quote(&fixture.to_string_lossy()))).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(script, std::fs::Permissions::from_mode(0o700)).unwrap();
        let pairs = [
            ("PORT", "0".to_string()), ("HOST", "127.0.0.1".to_string()),
            ("HOME", self.0.join("home").to_string_lossy().into_owned()),
            ("AWUI_CONFIG_DIR", self.0.join("config").to_string_lossy().into_owned()),
            ("AWUI_STATE_DIR", self.0.join("state").to_string_lossy().into_owned()),
            ("WORKSPACE_ROOTS", self.0.join("project").to_string_lossy().into_owned()),
            ("AWUI_HARNESSES", "dsh".to_string()), ("AWUI_HERDR", "0".to_string()),
            ("AWUI_DSH_FLOW", "0".to_string()),
            ("DSH_BIN", script.to_string_lossy().into_owned()),
            ("PATH", std::env::var("PATH").unwrap_or_default()),
        ];
        let mut pairs = pairs.iter().map(|(key,value)|(*key,value.as_str())).collect::<Vec<_>>();
        pairs.extend(extra.iter().copied());
        let mut launch = pairs.iter().filter(|(key,_)|key.starts_with("FAKE_DSH_DUMP")||key.starts_with("AWUI_DSH_")||key.starts_with("FAKE_DSH_NO_ACP")||*key=="DSH_HOME").map(|(key,value)|format!("      {key}: {}\n",serde_json::to_string(value).unwrap())).collect::<String>();
        if !pairs.iter().any(|(key,_)|*key=="AWUI_DSH_FLOW") { launch.push_str("      AWUI_DSH_FLOW: \"0\"\n"); }
        std::fs::write(self.0.join("config/config.yml"), format!("harnesses:\n  dsh:\n    env:\n      DSH_HOME: \"{}\"\n      FAKE_DSH_HOME: \"{}\"\n      FAKE_DSH_STATE: \"{}\"\n      FAKE_DSH_MARKER: \"{}\"\n{launch}",
            home.to_string_lossy(),home.to_string_lossy(),self.0.join("protocol.json").to_string_lossy(),self.0.join("args.txt").to_string_lossy())).unwrap();
        let package = home.join("profiles/acp/node_modules/@deepseek-ai/dsh-acp-app/package.json");
        std::fs::create_dir_all(package.parent().unwrap()).unwrap();
        std::fs::write(package,json!({"name":"@deepseek-ai/dsh-acp-app","version":"0.2.2-alpha.3"}).to_string()).unwrap();
        Env::from_pairs(&pairs)
    }
}
impl Drop for Temporary { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
fn shell_quote(value: &str) -> String { format!("'{}'",value.replace('\'',"'\\''")) }
async fn wait_for(done: impl Fn() -> bool) { tokio::time::timeout(Duration::from_secs(8), async { while !done() { tokio::time::sleep(Duration::from_millis(20)).await; } }).await.expect("the fixture responded") }
fn answered(chat: &awui_api::ChatSnapshot, text: &str) -> bool {
    chat.status==awui_api::ChatStatus::Idle && chat.items.iter().any(|item|matches!(item,ChatItem::Assistant(answer) if answer.text==text))
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn the_production_registry_uses_acp_flow_and_native_resume() {
    let temporary=Temporary::new("live");
    let env=temporary.env(&temporary.0.join("dsh"),&[]);
    let settings=read_user_config(env.get("AWUI_CONFIG_DIR").map(Path::new)).unwrap();
    let config=load_config(&env,settings.as_ref().map(|read|&read.config)).unwrap();
    let server=awui_serve::serve(config,settings,env).await.unwrap();
    let client=awui_client::Client::new(format!("http://{}",server.local_addr())).unwrap();
    assert!(client.bootstrap().unwrap().harnesses.iter().find(|harness|harness.id=="dsh").unwrap().available);
    let workspace=client.open_workspace(temporary.0.join("project").to_str().unwrap()).unwrap();
    let chat=client.create_chat("dsh",&workspace.id).unwrap();
    assert!(chat.session_id.is_some());
    client.send_message(&chat.chat_id,"a real registry turn").unwrap();
    wait_for(||client.get_chat(&chat.chat_id).is_ok_and(|chat|answered(&chat,"dsh says a real registry turn"))).await;
    client.close(&chat.chat_id).unwrap();
    let session=chat.session_id.as_deref().unwrap().split_once(':').unwrap().1.to_string();
    let resumed=client.resume_chat("dsh",&workspace.id,&session).unwrap();
    assert_eq!(resumed.session_id,chat.session_id);
    wait_for(||client.get_chat(&resumed.chat_id).is_ok_and(|chat|chat.status==awui_api::ChatStatus::Idle&&chat.config.model.is_some())).await;
    client.send_message(&resumed.chat_id,"and the next turn").unwrap();
    wait_for(||client.get_chat(&resumed.chat_id).is_ok_and(|chat|answered(&chat,"dsh says and the next turn"))).await;
    assert_eq!(client.get_chat(&resumed.chat_id).unwrap().usage.unwrap().turns,2.0);
    client.close(&resumed.chat_id).unwrap();
    let log=std::fs::read_to_string(temporary.0.join("args.txt")).unwrap();
    assert!(log.lines().any(|line|line=="acp"),"{log}");
    assert!(log.contains("--profile\nacp"),"the DSH acp adapter must own the profile: {log}");
    server.shutdown();
    tokio::time::timeout(Duration::from_secs(5),server).await.unwrap().unwrap();
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn discovery_reports_missing_and_incompatible_acp_before_a_chat_is_opened() {
    let temporary=Temporary::new("stale");
    let env=temporary.env(&temporary.0.join("dsh"),&[]);
    let package=temporary.0.join("home/.dsh/profiles/acp/node_modules/@deepseek-ai/dsh-acp-app/package.json");
    std::fs::create_dir_all(package.parent().unwrap()).unwrap();
    std::fs::write(package,json!({"name":"@deepseek-ai/dsh-acp-app","version":"0.1.0"}).to_string()).unwrap();
    let settings=read_user_config(env.get("AWUI_CONFIG_DIR").map(Path::new)).unwrap();
    let config=load_config(&env,settings.as_ref().map(|read|&read.config)).unwrap();
    let started=std::time::Instant::now();
    let server=awui_serve::serve(config,settings,env).await.unwrap();
    let status=awui_client::Client::new(format!("http://{}",server.local_addr())).unwrap().bootstrap().unwrap().harnesses.into_iter().find(|harness|harness.id=="dsh").unwrap();
    assert!(started.elapsed()<Duration::from_secs(25),"discovery must remain bounded");
    assert!(!status.available,"{status:?}");
    let reason=status.reason.as_deref().unwrap();
    assert!(reason.contains("bundle is 0.1.0"),"{reason}");
    server.shutdown();
    tokio::time::timeout(Duration::from_secs(5),server).await.unwrap().unwrap();
}
