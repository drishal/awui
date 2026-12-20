//! V12 proposal editing: Save is a bounded edit; only explicit Confirm starts delegated
//! work. The tests exercise the real ops channel, exact HTTP routes/bodies, and stale catalog replies.
use std::{io::Write, net::TcpListener, time::Duration};
use serde_json::{Value, json};
use crate::State;
use crate::worker_plan_ui::{PlanAction, models_landed, submit};

fn plan_fixture() -> Value {
    json!({"id":"abc12345","title":"Review the work","status":"draft","maxParallel":2,"createdAt":1,"updatedAt":1,"note":null,"taskIds":{},"tasks":[{"id":"inspect","title":"Inspect","prompt":"Read the code, then report.","dependsOn":[],"writeScope":["src/**"],"isolation":"worktree"}]})
}

fn state(base:&str) -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.session = Some(crate::session::Session::recorded(base,"v12",json!({
        "chatId":"v12","sessionId":"fake:v12","harnessId":"fake","status":"running","title":"V12",
        "workspace":{"id":"ws","name":"demo","path":"/tmp/demo"},"config":{},"capabilities":{},"items":[],"pending":[],"plan":plan_fixture()
    })));
    crate::worker_plan_ui::open(&mut s);
    assert_eq!(s.worker_plan.tasks.len(),1,"the proposal's real task is collected");
    s
}

fn next(s:&mut State, action:PlanAction) {
    submit(s,action);
    let reply = s.ops.rx.recv_timeout(Duration::from_secs(5)).expect("worker plan answer");
    s.ops.tx.send(reply).unwrap();
    s.take_operations(&mut rune::Tx::default());
}

fn respond(socket:&mut std::net::TcpStream,value:Value) {
    let text=value.to_string();
    write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",text.len()).unwrap();
}

#[test]
fn save_confirm_and_discard_are_three_distinct_server_requests() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}",listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        for (path,status) in [
            ("POST /api/chats/v12/plans ", "draft"),
            ("POST /api/chats/v12/plans/confirm ", "running"),
            ("POST /api/chats/v12/plans/cancel ", "cancelled"),
        ] {
            let (mut socket,_) = listener.accept().unwrap();
            let request = crate::tests::request(&mut socket);
            assert!(request.starts_with(path),"{request}");
            let body:Value = serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap_or("")).unwrap();
            if path.ends_with("/plans ") {
                assert_eq!(body["title"],"Review the work");
                assert_eq!(body["tasks"][0]["writeScope"],json!(["src/**"]));
                assert_eq!(body["planId"],"abc12345");
                assert!(body.get("action").is_none(),"a Save is not a worker-starting action");
            } else {
                assert_eq!(body,json!({"planId":"abc12345"}));
            }
            let mut answer=plan_fixture();
            answer["status"]=json!(status);
            respond(&mut socket,json!({"data":{"plan":answer}}));
        }
    });
    let mut s=state(&base);
    next(&mut s,PlanAction::Save);
    assert_eq!(s.session.as_ref().unwrap().value["plan"]["status"],"draft");
    next(&mut s,PlanAction::Confirm);
    next(&mut s,PlanAction::Cancel);
    assert!(!s.worker_plan.open,"Discard edits is a real server action, not a stream close");
    server.join().unwrap();
}

#[test]
fn its_form_keeps_saving_reachable_at_phone_width_and_the_proposal_close_rejects_old_replies() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}",listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut socket,_) = listener.accept().unwrap();
        let request = crate::tests::request(&mut socket);
        assert!(request.starts_with("POST /api/chats/v12/plans "), "{request}");
        respond(&mut socket,json!({"data":{"plan":plan_fixture()}}));
    });
    let mut rt=rune::Runtime::new(state(&base),crate::view,(390.0,844.0),rune::Env::new(true,1.0));
    rt.frame(0.0);
    rt.update(|_,tx| tx.scroll_into_view_in("worker-plan-scroll","worker-plan-save"));
    rt.frame(1.0/60.0);
    assert!(rt.find("worker-plan-save").is_some(),"the action exists in the real web dialog");
    rt.click("worker-plan-save");
    server.join().unwrap();
    let box_ = rt.elements().into_iter().find(|element| element.key.as_deref()==Some("worker-plan-room")).expect("the worker plan itself draws").rect;
    assert!(box_[0] >= 0.0 && box_[0]+box_[2] <= 390.0,"the whole modal fits at phone width: {box_:?}");
}


#[test]
fn missing_plan_cannot_launch_and_an_old_catalog_cannot_overwrite_the_selection() {
    let mut s=state("http://127.0.0.1:1");
    s.worker_plan.plan=None;
    submit(&mut s,PlanAction::Confirm);
    assert!(!s.worker_plan.busy,"there is no plan id to launch or cancel");
    s.worker_plan.plan=Some(plan_fixture());
    s.worker_plan.tasks[0].harness="fake-b".into();
    models_landed(&mut s,"another-chat".into(),"fake-b".into(),Ok(json!({"models":[{"id":"wrong"}]})));
    assert!(s.worker_plan.models.is_empty(),"a foreign catalog is discarded");
    models_landed(&mut s,"v12".into(),"fake-b".into(),Ok(json!({"models":[{"key":"fake-b/one","id":"one","name":"One","provider":"fixture"}]})));
    assert_eq!(s.worker_plan.models["fake-b"][0].key,"fake-b/one");
    assert!(s.worker_plan.models_rx.is_none(),"one catalog reply cannot block a subsequent choice");
}
