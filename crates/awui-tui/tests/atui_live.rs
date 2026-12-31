//! One real awui-serve + fake-harness lifecycle: stream, approve, pick and save width.
mod atui_support;
use atui_support::*;
use awui_tui::app::App;
use crossterm::event::KeyCode;
use std::io::Read as _;
use std::path::PathBuf;
use std::process::{Child,Command,Stdio};
use std::time::{Duration,Instant};

fn serve_binary() -> PathBuf {
    let executable=std::env::current_exe().expect("test binary");
    let root=executable.ancestors().nth(2).expect("test target debug");
    let candidate=root.join("awui-serve");
    candidate
}

struct Temporary { path:PathBuf }
impl Temporary {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let unique=format!("awui-tui-live-{}-{}-{}",awui_tui::app::now_ms(),std::process::id(),NEXT.fetch_add(1,std::sync::atomic::Ordering::SeqCst));
        let path=std::env::temp_dir().join(unique);
        for child in ["config/awui","state","workspaces/alpha","workspaces/beta","home"] { std::fs::create_dir_all(path.join(child)).expect("fixture directory"); }
        #[cfg(unix)] { use std::os::unix::fs::PermissionsExt;std::fs::set_permissions(path.join("state"),std::fs::Permissions::from_mode(0o700)).expect("private state"); }
        Self{path}
    }
}
impl Drop for Temporary { fn drop(&mut self) { let _=std::fs::remove_dir_all(&self.path); } }

struct Server { child:Child, base:String, log:PathBuf }
impl Server {
    fn start(temporary:&Temporary) -> Self {
        let port=std::net::TcpListener::bind(("127.0.0.1",0)).unwrap().local_addr().unwrap().port();
        let log=temporary.path.join("server.log");
        let output=std::fs::File::create(&log).unwrap();
        let child=Command::new(serve_binary())
            .args(["--port",port.to_string().as_str()])
            .current_dir(temporary.path.join("workspaces/alpha"))
            .env("HOME",temporary.path.join("home"))
            .env("HOST","127.0.0.1")
            .env("AWUI_CONFIG_DIR",temporary.path.join("config/awui"))
            .env("AWUI_STATE_DIR",temporary.path.join("state"))
            .env("XDG_CONFIG_HOME",temporary.path.join("config"))
            .env("XDG_STATE_HOME",temporary.path.join("state-parent"))
            .env("AWUI_HERDR","0")
            .env("AWUI_HARNESSES","fake,fake-b")
            .env("AWUI_FAKE_DELAY_MS","5")
            .env("WORKSPACE_ROOTS",temporary.path.join("workspaces"))
            .env_remove("AWUI_URL").env_remove("AUTH_PASSWORD")
            .stdout(output.try_clone().unwrap()).stderr(output).stdin(Stdio::null()).spawn().expect("awui-serve starts");
        let mut server=Self{child,base:format!("http://127.0.0.1:{port}"),log};
        server.health(); server
    }
    fn health(&mut self) {
        let deadline=Instant::now()+Duration::from_secs(20);
        while Instant::now()<deadline {
            if let Ok(mut stream)=std::net::TcpStream::connect(self.base.trim_start_matches("http://")) {
                use std::io::Write as _;
                stream.write_all(b"GET /api/health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n").unwrap();
                let mut response=String::new();stream.read_to_string(&mut response).unwrap();
                if response.starts_with("HTTP/1.1 200") {return;}
            }
            if let Some(status)=self.child.try_wait().unwrap() { panic!("server exited {status}:{}",std::fs::read_to_string(&self.log).unwrap_or_default()); }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("server did not start:{}",std::fs::read_to_string(&self.log).unwrap_or_default());
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        #[cfg(unix)] {
            if self.child.try_wait().ok().flatten().is_none() {
                let _=Command::new("kill").arg("-TERM").arg(self.child.id().to_string()).stderr(Stdio::null()).status();
            }
            let deadline=Instant::now()+Duration::from_secs(3);
            while Instant::now()<deadline { if self.child.try_wait().ok().flatten().is_some() {return} std::thread::sleep(Duration::from_millis(25)); }
        }
        let _=self.child.kill();let _=self.child.wait();
    }
}

#[test]
fn live_chat_answer_and_settings_width_updates_render_in_real_frames() {
    let temporary=Temporary::new();
    let server=Server::start(&temporary);
    std::env::set_current_dir(temporary.path.join("workspaces/alpha")).expect("project");
    let app=App::connect_project(temporary.path.join("workspaces/alpha"),&server.base).expect("connect");
    let mut ui=mount(app,170,54);
    ui.ty("tool please");ui.enter();
    if ui.app.session.is_none(){panic!("no live chat after Enter: {}\nlogs {}",ui.app.notice,std::fs::read_to_string(&server.log).unwrap_or_default());}
    pump(&mut ui,"Echo: tool please");
    let frame=ui.text();
    assert!(frame.contains("tool please"));
    ui.alt('m');
    ui.press(KeyCode::Down);ui.enter();
    pump(&mut ui,"fake/slow");
    ui.leader('l');
    let config=temporary.path.join("config/awui/config.yml");
    wait_for(||std::fs::read_to_string(&config).is_ok_and(|text|text.contains("wide")),"saved wide");
    assert!(ui.app.chat_width==Some(awui_view::chat_width::ChatWidth::Wide));
    let first=ui.app.session.as_ref().unwrap().value["sessionId"].as_str().expect("session").to_owned();
    ui.leader('n');
    assert_eq!(ui.app.tabs.tabs.len(),2,"a new chat keeps the one on screen: {}",ui.app.notice);
    uialt(1,&mut ui);
    assert!(ui.app.session.is_some());
    // A chat already open is shown where it is; a new one nobody typed in gives its tab to the next; a used one keeps its own.
    ui.leader('w');
    if ui.app.tabs.tabs[0].session_id.as_deref()==Some(first.as_str()) {ui.leader('n');ui.app.close_tab_at(0);}
    assert!(ui.app.blank() && ui.app.tabs.tabs.len()==1);
    wait_for(||{ui.app.tick();ui.app.view_overview().sessions.iter().any(|row|row.id==first)},"the first chat is listed");
    ui.app.open_session_by_id(&first,false);
    assert_eq!((ui.app.tabs.tabs.len(),ui.app.blank()),(1,false),"{}",ui.app.notice);
    ui.app.open_external("fake",&ui.app.workspace_id.clone().unwrap(),&first,None).expect("shown again");
    assert_eq!(ui.app.tabs.tabs.len(),1);
    ui.leader('n');
    assert_eq!(ui.app.tabs.tabs.len(),2);
    // A side question opens beside the chat it is about and is never sent to it.
    ui.app.switch_tab(0);
    let prompts=|app:&App|app.session.as_ref().unwrap().value["items"].as_array().unwrap().iter().filter(|item|item["kind"]=="user").count();
    let (parent,before)=(ui.app.session.as_ref().unwrap().chat_id.clone(),prompts(&ui.app));
    ui.ty("/btw why is that");ui.enter();
    assert_eq!(ui.app.tabs.tabs.len(),3,"{}",ui.app.notice);
    assert_ne!(ui.app.session.as_ref().unwrap().chat_id,parent);
    wait_for(||{ui.app.tick();ui.text().contains("why is that")},"the side question is on screen");
    ui.app.switch_tab(0);ui.app.recompute(false);
    assert_eq!((prompts(&ui.app),ui.app.composer.draft.text.as_str()),(before,""));
    ui.ty("/btw");ui.press(KeyCode::Esc);ui.enter();
    assert_eq!((ui.app.tabs.tabs.len(),ui.app.tabs.active),(3,1),"the bare command shows the latest one again: {}",ui.app.notice);
}

#[test]
fn numeric_approval_completes_the_live_fake_run() {
    let temporary=Temporary::new();
    let server=Server::start(&temporary);
    std::env::set_current_dir(temporary.path.join("workspaces/alpha")).expect("project");
    let app=App::connect_project(temporary.path.join("workspaces/alpha"),&server.base).expect("connect");
    let mut ui=mount(app,150,45);
    ui.ty("please ask first");ui.enter();
    pump(&mut ui,"Approval");
    ui.press(KeyCode::Char('1'));
    wait_for(||{ui.app.recompute(false);ui.app.session.as_ref().is_some_and(|session|session.value["status"] == "idle")},"approval settles");
    ui.show("Echo: please ask first");
}

fn pump(ui:&mut Ui, fragment:&str) {
    let deadline=Instant::now()+Duration::from_secs(15);
    while Instant::now()<deadline {
        ui.app.tick();
        let frame=ui.text();
        if frame.contains(fragment) || ui.app.session.as_ref().is_some_and(|session|session.value["status"] == "idle") { return; }
        std::thread::sleep(Duration::from_millis(30));
    }
    panic!("live frame did not reach {fragment:?}:\n{}",ui.text());
}

fn wait_for(mut predicate:impl FnMut()->bool,why:&str) {
    let deadline=Instant::now()+Duration::from_secs(10);
    while Instant::now()<deadline {if predicate(){return}std::thread::sleep(Duration::from_millis(25));}
    panic!("timeout waiting for {why}");
}

fn uialt(index:usize,ui:&mut Ui){if index>0 {ui.leader(']');} }
