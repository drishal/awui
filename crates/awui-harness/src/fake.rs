//! The deterministic stand-in (`src/server/harness/fake.ts`): a chat that answers
//! a prompt from a script chosen by the words in it, so routes and clients are
//! tested without a model, a CLI, or a network.
use std::time::Duration;

use tokio::sync::mpsc;

use crate::types::{Adapter, Capabilities, DeltaField, HarnessEvent, HarnessStatus, LiveChat, NoticeLevel, TodoItem};

/// A fake chat's model, as the harness names it.
pub const FAKE_MODEL: &str = "fake/echo";

/// The models the fake harness offers, as the reference's stand-in does: three providers
/// and two reasoning shapes, so a model menu has something to draw and to choose between.
pub fn fake_models() -> Vec<serde_json::Value> {
    use serde_json::json;
    vec![
        json!({ "key": "fake/echo", "provider": "fake", "id": "echo", "name": "Fake Echo", "reasoning": true, "vision": true, "levels": ["low", "high"] }),
        json!({ "key": "fake/slow", "provider": "fake", "id": "slow", "name": "Fake Slow", "reasoning": false }),
        json!({ "key": "acme/gpt-5.5", "provider": "acme", "id": "gpt-5.5", "name": "GPT-5.5", "reasoning": true, "levels": ["minimal", "low", "medium", "high", "xhigh"] }),
        json!({ "key": "acme/gpt-5.5-mini", "provider": "acme", "id": "gpt-5.5-mini", "name": "GPT-5.5 Mini" }),
        json!({ "key": "zeta/glm-5.3-flash", "provider": "zeta", "id": "glm-5.3-flash", "name": "GLM-5.3-Flash", "reasoning": true, "vision": false, "levels": ["low", "high", "max"] }),
    ]
}

/// The thinking levels the fake harness offers, weakest first.
pub fn fake_thinking_levels() -> Vec<&'static str> {
    vec!["off", "low", "high"]
}
/// How long each streamed chunk waits: enough for a live run to be observed, short
/// enough that a test never waits on it (the launcher sets AWUI_FAKE_DELAY_MS=0).
fn chunk_delay() -> Duration {
    match std::env::var("AWUI_FAKE_DELAY_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
    {
        Some(0) => Duration::ZERO,
        Some(ms) => Duration::from_millis(ms),
        None => Duration::from_millis(15),
    }
}

/// A fixture runs its render extension against the same real HTTP endpoint the extension uses.
fn post_render(endpoint:&str,token:&str,body:&serde_json::Value)->Result<serde_json::Value,String>{
    let options=serde_json::json!({"html":body["html"],"title":body["title"],"height":body["height"]});
    match post_json(endpoint,"X-Awui-Render-Token",token,&options)? {
        (200,body)=>Ok(body),
        (status,_)=>Err(format!("render endpoint returned {status}")),
    }
}

/// A tool's own POST to this server, over plain loopback HTTP: its status and its JSON answer. Blocking.
fn post_json(endpoint:&str,header:&str,token:&str,body:&serde_json::Value)->Result<(u16,serde_json::Value),String>{
    use std::io::{Read,Write};
    let rest=endpoint.strip_prefix("http://").ok_or_else(||"The tool endpoint is not loopback HTTP".to_string())?;
    let (authority,path)=rest.split_once('/').ok_or_else(||"The tool endpoint has no route".to_string())?;
    let mut stream=std::net::TcpStream::connect(authority).map_err(|error|error.to_string())?;
    let body=body.to_string();
    let request=format!("POST /{path} HTTP/1.1\r\nHost: {authority}\r\n{header}: {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len());
    stream.write_all(request.as_bytes()).map_err(|error|error.to_string())?;
    let mut response=String::new();stream.read_to_string(&mut response).map_err(|error|error.to_string())?;
    let status=response.split_whitespace().nth(1).and_then(|status|status.parse().ok()).ok_or_else(||"The tool endpoint gave no status".to_string())?;
    let body=response.split_once("\r\n\r\n").map(|(_,body)|body).unwrap_or("");
    Ok((status,serde_json::from_str(body).map_err(|error|error.to_string())?))
}

/// A step that only thinks, read out in six pieces with `factor` beats before each, however long it is.
async fn think(send:&(impl Fn(HarnessEvent)+Sync),thinking:&str,factor:u32){
    send(HarnessEvent::AssistantStart{model:Some(FAKE_MODEL.to_string())});
    for chunk in chunks(thinking,thinking.chars().count().div_ceil(6)) {
        tokio::time::sleep(chunk_delay()*factor).await;
        send(HarnessEvent::AssistantDelta{field:DeltaField::Thinking,delta:chunk});
    }
    send(HarnessEvent::AssistantEnd{text:String::new(),thinking:thinking.to_string(),error:None,usage:None});
}

/// One call from its start to its result, with a word of output on the way.
async fn call(send:&(impl Fn(HarnessEvent)+Sync),id:&str,name:&str,args:serde_json::Value,output:&str,is_error:bool,details:Option<serde_json::Value>){
    send(HarnessEvent::ToolStart{tool_call_id:id.to_string(),name:name.to_string(),args});
    tokio::time::sleep(chunk_delay()*2).await;
    send(HarnessEvent::ToolOutput{tool_call_id:id.to_string(),output:"partial output…".to_string(),details:None});
    tokio::time::sleep(chunk_delay()*2).await;
    send(HarnessEvent::ToolEnd{tool_call_id:id.to_string(),output:output.to_string(),is_error,details});
}

/// One of the orchestration tools, called where a real harness calls it: what it said, its data, and whether it failed;
/// nothing when no server answers there.
async fn orchestrate(endpoint:&(String,String),tool:&str,args:&serde_json::Value)->Option<(String,serde_json::Value,bool)>{
    let (url,token)=(format!("{}/call",endpoint.0),endpoint.1.clone());
    let body=serde_json::json!({"tool":tool,"args":args});
    let answer=tokio::task::spawn_blocking(move||post_json(&url,"X-Awui-Orch-Token",&token,&body)).await.ok()?.ok()?;
    Some(match answer {
        (_,body) if body["ok"]==true=>(body["text"].as_str().unwrap_or("").to_string(),body["data"].clone(),false),
        (status,body)=>(format!("{}: {}",body["code"].as_str().map_or_else(||format!("HTTP {status}"),str::to_string),body["message"].as_str().unwrap_or("the call failed")),serde_json::Value::Null,true),
    })
}

/// Delegate a task and wait for it, as an agent would. The parent's own words pick the child's script: `askchild` a
/// question it waits on, `slow` a stream long enough to act on ("slow and long" twice that), `worktree` its own checkout and an edit to review.
/// False, with nothing said, when no server answers at the endpoint (an app a test drives without a socket).
async fn delegate(send:&(impl Fn(HarnessEvent)+Sync),endpoint:&(String,String),text:&str)->bool{
    let worktree=word(text,"worktree");
    let brief=if word(text,"askchild") {"quiz about the plan"} else if text.to_ascii_lowercase().contains("slow and long") {"slow and long work on the parser"} else if word(text,"slow") {"slow work on the parser"} else if worktree {"edit the parser in your own checkout"} else {"Reply with the word child."};
    let shown=serde_json::json!({"brief":brief,"role":"test","title":"Fake delegated task"});
    let mut args=shown.clone();
    if worktree {args["isolation"]=serde_json::json!("worktree");}
    let Some((output,data,failed))=orchestrate(endpoint,"delegate_task",&args).await else {return false;};
    call(send,"fake-delegate-1","delegate_task",shown,&output,failed,None).await;
    let Some(task)=data["taskId"].as_str() else {return true;};
    let args=serde_json::json!({"taskIds":[task],"waitMs":20_000});
    let Some((output,_,failed))=orchestrate(endpoint,"thread_wait",&args).await else {return true;};
    call(send,"fake-delegate-2","thread_wait",args,&output,failed,None).await;
    true
}

/// What omp's eval reports about the two agents a cell started, at one moment.
fn eval_agents_details(statuses:[&str;2],output:&str)->serde_json::Value{
    let row=|name:&str,answer:&str,status:&str|serde_json::json!({
        "index":0,"id":name,"agent":"task","status":status,
        "task":format!("Complete assignment thoroughly:\n\nReply with exactly {answer}."),
        "assignment":format!("Reply with exactly {answer}."),
        "resolvedModel":"opencode-go/deepseek-v4.1-flash:high",
    });
    let (mut one,mut two)=(row("probe-one","ONE",statuses[0]),row("probe-two","TWO",statuses[1]));
    one["recentTools"]=serde_json::json!([{"tool":"bash","args":"sleep 6"}]);
    one["toolCount"]=serde_json::json!(1);one["tokens"]=serde_json::json!(8433);one["cost"]=serde_json::json!(0.0013);one["durationMs"]=serde_json::json!(10_074);
    let working=statuses[1]=="running";
    two["toolCount"]=serde_json::json!(if working {0} else {2});two["tokens"]=serde_json::json!(if working {0} else {17_864});two["durationMs"]=serde_json::json!(22_945);
    let done=statuses==["completed","completed"];
    if done {
        // The answer comes from the agent's own `yield`, once it has one.
        for (row,answer) in [(&mut one,"ONE"),(&mut two,"TWO")] {row["extractedToolData"]=serde_json::json!({"yield":[{"data":{"reply":answer},"status":"success"}]});}
    }
    serde_json::json!({"language":"python","languages":["python"],"cells":[{"index":0,"title":"probe-one / probe-two","code":EVAL_AGENTS_CODE,"language":"python","output":output,"status":if done {"complete"} else {"running"},"statusEvents":[one,two]}]})
}
const EVAL_AGENTS_CODE:&str="h1 = agent(\"Reply with exactly ONE.\", label=\"probe-one\")\nh2 = agent(\"Reply with exactly TWO.\", label=\"probe-two\")\nprint(wait([h1, h2], raise_errors=False))";

/// A finished call as the session keeps it: the row its two messages read back as, so a reopened chat has its work.
fn stored_call(id:&str,name:&str,args:&serde_json::Value,output:&str,is_error:bool,details:Option<&serde_json::Value>)->Option<serde_json::Value>{
    let mut result=serde_json::json!({"role":"toolResult","toolCallId":id,"toolName":name,"content":[{"type":"text","text":output}],"isError":is_error,"timestamp":now_millis()});
    if let Some(details)=details {result["details"]=details.clone();}
    let asked=serde_json::json!({"role":"assistant","content":[{"type":"toolCall","id":id,"name":name,"arguments":args}],"stopReason":"toolUse","timestamp":now_millis()});
    crate::history::messages_items(&[asked,result],&[]).into_iter().find(|item|item["kind"]=="tool")
}

/// A harness whose chats run scripts.
#[derive(Debug, Clone)]
pub struct FakeAdapter {
    pub id: String,
    pub display_name: String,
    /// Each session's items as this adapter recorded them: a restart of the same session reads
    /// them back, which is the whole point of a restart.
    sessions: FakeStore,
    /// Each session's folder and last activity, so a closed chat is still a session the list can
    /// resume (the reference fake keeps its sessions the same way).
    meta: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, (String, i64)>>>,
    hidden_sessions: std::sync::Arc<std::sync::Mutex<std::collections::BTreeSet<String>>>,
    /// Test-only credential capture, skipped in production.
    pub credential_recorder: Option<std::sync::Arc<std::sync::Mutex<Vec<Vec<(String,String)>>>>>,
    /// Test-only capture of every prompt the fake harness received, as the chat sent it.
    pub prompt_recorder: Option<std::sync::Arc<std::sync::Mutex<Vec<String>>>>,
    /// Test-only permission modes a test gives the stand-in (default: ask/accept edits/bypass).
    pub permission_modes: Option<Vec<serde_json::Value>>,
    /// Stand-in render tool's private state root, set by the fixture as the extension's server does.
    pub render_root: Option<std::path::PathBuf>,
    /// Test fault injection for waking a parked chat: "missing" hides the saved session, "held" has another
    /// program on it, "wrong" opens a different native id.
    pub park_failure: Option<String>,
    /// How many children were opened, for a test that counts them.
    pub opened: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

impl Default for FakeAdapter {
    fn default() -> Self {
        Self {
            id: "fake".to_string(),
            display_name: "Fake".to_string(),
            sessions: std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
            meta: std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
            hidden_sessions: std::sync::Arc::new(std::sync::Mutex::new(std::collections::BTreeSet::new())),
            credential_recorder: None,
            prompt_recorder: None,
            permission_modes: None,
            render_root:None,
            park_failure: None,
            opened: Default::default(),
        }
    }
}

/// The stand-ins' capabilities: Fake B is the deliberately incapable one the suite switches to
/// (no steering, no rewind, no permission picker, no resume command), as the reference's is.
fn fake_capabilities(id: &str) -> Capabilities {
    let mut caps = Capabilities::default();
    // Account parsing/pinning is a deliberate stand-in: this is not claiming every live adapter can pin.
    caps.supports_account_selection = id != "fake-b";
    // Both stand-ins resume from their session file in the reference; Fake B is the one the
    // suite switches to for its missing features, this among them.
    caps.supports_resume_command = id != "fake-b";
    if id == "fake-prompt-only" { caps.supports_read_only_open = false; }
    if matches!(id,"fake-brief"|"fake-no-seed") { caps.supports_fork = false; caps.supports_handoff = false; }
    if id == "awui" {
        caps.read_only_harness = true;
        caps.web_only = true;
        caps.supports_project_folders = false;
        caps.supports_permission_mode = false;
        caps.supports_fork = false;
        caps.supports_handoff = false;
        caps.supports_rewind = false;
        caps.supports_resume_command = false;
    }
    if id == "fake-b" {
        caps.supports_steer = false;
        caps.supports_rewind = false;
        caps.supports_permission_mode = false;
        caps.supports_resume_command = false;
    }
    caps
}

impl FakeAdapter {
    /// Everything a session holds, its compactions in place.
    fn stored(&self, native_id: &str) -> Vec<serde_json::Value> {
        self.sessions.lock().ok().and_then(|sessions| sessions.get(native_id).cloned()).unwrap_or_default()
    }

    pub fn new(id: Option<&str>, display_name: Option<&str>) -> Self {
        Self {
            id: id.unwrap_or("fake").to_string(),
            display_name: display_name.unwrap_or("Fake").to_string(),
            sessions: std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
            meta: std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
            hidden_sessions: std::sync::Arc::new(std::sync::Mutex::new(std::collections::BTreeSet::new())),
            credential_recorder: None,
            prompt_recorder: None,
            permission_modes: None,
            render_root:None,
            park_failure: None,
            opened: Default::default(),
        }
    }

    /// The stand-in's render extension stores under this server's state directory.
    pub fn with_render_root(mut self, root: impl Into<std::path::PathBuf>) -> Self { self.render_root=Some(root.into()); self }
    /// Test-only parked-resume behaviour, as the reference fake's parkFailure.
    pub fn with_park_failure(mut self, failure: &str) -> Self { self.park_failure = Some(failure.to_string()); self }

    /// The status row: always available, and the accent the registry gives the first adapter.
    pub fn status(&self) -> HarnessStatus {
        HarnessStatus {
            id: self.id.clone(),
            display_name: self.display_name.clone(),
            base_id: awui_core::user_config::instance_base_of(&self.id).map(str::to_string),
            available: true,
            version: Some("fake-1".to_string()),
            version_detail: None,
            reason: None,
            warnings: Vec::new(),
            capabilities: fake_capabilities(&self.id),
            overrides: serde_json::Map::new(),
            accent: "link".to_string(),
        }
    }

    pub fn record_credentials(&mut self,recorder:std::sync::Arc<std::sync::Mutex<Vec<Vec<(String,String)>>>>) {self.credential_recorder=Some(recorder);}

    /// Open a chat: the session id exists before the first prompt, as it does for a
    /// harness that assigns one at launch.
    /// Register this hidden native session before its transcript is retained.
    pub fn hide_session(&self, native_id: &str) {
        if let Ok(mut hidden) = self.hidden_sessions.lock() {
            if hidden.len() >= 500 {
                let _ = hidden.pop_first();
            }
            hidden.insert(native_id.to_string());
        }
    }
    pub fn open(&self, resume: Option<&str>) -> (FakeChat, mpsc::UnboundedReceiver<HarnessEvent>) {
        let native_id = resume.map(str::to_string).unwrap_or_else(new_session_id);
        let (tx, rx) = mpsc::unbounded_channel();
        (
            FakeChat {
                adapter: self.clone(),
                native_id,
                render_endpoint:None,
                orch_endpoint:None,
                refuse_writes: false,
                tx,
                permission_mode: std::sync::Arc::new(std::sync::Mutex::new(None)),
                todos: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
                forms: std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
                answers: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
                steps: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
                priced: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                cold_cache: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                last_prompt: Default::default(),
                usagevary: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                run_gen: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
                run: Default::default(),
                model: std::sync::Arc::new(std::sync::Mutex::new(None)),
                turns: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
                cwd: String::new(),
                queues: std::sync::Arc::new(std::sync::Mutex::new((Vec::new(), Vec::new()))),
                record_into: None,
            },
            rx,
        )
    }
}

/// The epoch in milliseconds, for a session row's own last activity.
fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// A 96x64 gradient, base64: what a read of a picture returns, so a row can show one
/// without a file on disk (the reference fake's own picture).
const FAKE_PICTURE: &str = "iVBORw0KGgoAAAANSUhEUgAAAGAAAABACAIAAABqVuVZAAABgElEQVR42u2axU4YYRRGZ+aJkOL2oS1awV36DoXiTgvF3d2lr8i9DU0Ii9mwm5zkZJJvezM5OYs/StEPI1X9RpoG0vQz3Rn84AxlaNjI1EiWM5qtMSNH40auJnI1medM5WuqQNMFmil0ZoucOemXUazfRonmS7RQqoUy/THKtViupQpn+aOz8kmrRqXWqpz1am0YNdo0arVVq+06Z+ezs/tFe1+d/W/OQb0OjQYdGY06btRJk06adWq06KxF563ORZtz2a4ro0PXRqduunRrdOvO6NF9jx56ncc+5+m7/kZBGARh+P8bMt/MiHPEz4hzxM+Ic8TPiHPETySNpN8r6SgIovAfwasv82UiaSSNpJE0JU1JI+kES5reiZ1IGkkjaSRNSVPSSDrBkqZ3YieSRtJIGklT0pQ0kk6wpOmd2ImkkTSSRtKUNCWNpBMsaXondiJpJI2kkTQlTUkjad5J806anwVJI2kkTUlT0kiad9K8k2YiaSSNpClpShpJJ2I+A0OQky/bHAHCAAAAAElFTkSuQmCC";

/// Thinking with one labelled fence and one without: the code header names a language it
/// has, and is absent when it has none.
const FENCED_THOUGHT: &str = "Comparing the two definitions:\n\n```nix\nservices.udev.extraRules = ''\n  SUBSYSTEM==\"sound\", KERNEL==\"card*\", ENV{ID_MODEL}==\"ACCENTUM_Plus\"\n'';\n```\n\nThe rule on its own says the same:\n\n```\nSUBSYSTEM==\"sound\", KERNEL==\"card*\", ENV{ID_MODEL}==\"ACCENTUM_Plus\"\n```\n\nEither form works.";

/// Scenario words belong to a Board envelope's current request, not its protocol charter.
fn board_task(text:&str)->Option<&str>{
    let rest=text.split("## Current request\n").nth(1)?;
    Some(rest.split("\n\n## ").next().unwrap_or(rest).trim())
}
fn board_identity(text:&str)->(String,String,Vec<String>){
    let field=|name:&str|text.lines().find_map(|line|line.strip_prefix(&format!("{name}: ")).map(str::trim).map(str::to_string));
    let permitted=text.lines().filter_map(|line|line.strip_prefix("- @").and_then(|rest|rest.split(" (").next()).map(str::to_string)).collect();
    (field("Name").unwrap_or_else(||"Fake".into()),field("Handle").unwrap_or_else(||"fake".into()),permitted)
}
/// Board's short answer, with no hidden charter echoed into the room transcript.
fn board_say(send:&dyn Fn(HarnessEvent),model:&str,body:String){
    let output=body.len().div_ceil(4) as u64;
    send(HarnessEvent::AssistantStart{model:Some(model.to_string())});
    for chunk in chunks(&body,24){send(HarnessEvent::AssistantDelta{field:DeltaField::Text,delta:chunk});}
    send(HarnessEvent::AssistantEnd{text:body,thinking:String::new(),error:None,usage:Some(crate::types::StepUsage{input:1200,output,cache_read:0,cache_write:0,cost:Some(0.0013)})});
}
fn new_session_id() -> String {
    let bytes: [u8; 8] = rand::random();
    format!(
        "fake-{}",
        bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
    )
}

/// Wait for one request's answer, or None when the run was stopped first. The reference's run
/// awaits its own dialog; this run's task has no abort, so a stop (which moves the generation
/// on) is what ends the wait.
async fn wait_for_answer(
    answers: &std::sync::Mutex<Vec<(String, serde_json::Value)>>,
    id: &str,
    generation: u64,
    run_gen: &std::sync::atomic::AtomicU64,
) -> Option<serde_json::Value> {
    loop {
        if let Ok(mut held) = answers.lock()
            && let Some(at) = held.iter().position(|(request, _)| request == id)
        {
            return Some(held.remove(at).1);
        }
        if run_gen.load(std::sync::atomic::Ordering::SeqCst) != generation {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

/// Where a stored session's transcript starts: at its last compaction. What stands before it stays in the store, as a
/// session file keeps it.
fn compaction_at(items: &[serde_json::Value]) -> Option<usize> { items.iter().rposition(|item| item["earlier"] == true) }

/// Mark a compaction in the session's store, so a chat reopened on it starts there.
fn store_compaction(into: Option<&FakeStore>, session: &str) {
    if let Some(mut sessions) = into.and_then(|store| store.lock().ok()) {
        let items = sessions.entry(session.to_string()).or_default();
        items.push(serde_json::json!({ "kind": "notice", "id": format!("fake-notice-{}", items.len()), "level": "info", "text": crate::history::COMPACTED, "at": now_millis(), "earlier": true }));
    }
}

/// An answer's consent: a confirm's true, or a select naming Approve.
fn approves(answer: &serde_json::Value) -> bool {
    answer.get("confirmed").and_then(serde_json::Value::as_bool) == Some(true)
        || answer
            .get("value")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|value| value == "Approve")
}


/// One call of every kind a card can draw, as the reference's `showcase` does: an edit, a
/// write, a command, a search, a read, a fetch, a todo list, and an MCP tool whose name
/// carries its server.
fn showcase_calls() -> Vec<(&'static str, &'static str, serde_json::Value, &'static str, Option<serde_json::Value>)> {
    use serde_json::json;
    vec![
        (
            "show-1",
            "edit",
            json!({ "path": "src/server.ts", "edits": [{
                "oldText": "const port = 3000;\nconst host = \"localhost\";\nlisten(port);",
                "newText": "const port = Number(process.env.PORT ?? 3000);\nconst host = \"localhost\";\nlisten(port, host);\nlog(`listening on ${host}:${port}`);"
            }] }),
            "Edited src/server.ts",
            Some(json!({
                "diff": "  9 import { listen, log } from \"./net\";\n 10 \n-11 const port = 3000;\n+11 const port = Number(process.env.PORT ?? 3000);\n 12 const host = \"localhost\";\n-13 listen(port);\n+13 listen(port, host);\n+14 log(`listening on ${host}:${port}`);\n   ...\n 40 export {};",
                "firstChangedLine": 11,
            })),
        ),
        (
            "show-2",
            "write",
            json!({ "path": "notes/todo.md", "content": "# Todo\n\n- [ ] ship the diff view\n- [x] tidy tool cards\n" }),
            "Wrote 4 lines to notes/todo.md",
            None,
        ),
        (
            "show-3",
            "bash",
            json!({ "command": "npm test -- --run tool-diff", "timeout": 120 }),
            " \u{2713} tests/unit/tool-diff.test.ts (5 tests) 12ms\n\n Test Files  1 passed (1)\n      Tests  5 passed (5)",
            None,
        ),
        (
            "show-4",
            "grep",
            json!({ "pattern": "listen\\(", "path": "src" }),
            "src/server.ts:13:listen(port, host);\nsrc/net.ts:4:export function listen(port: number, host?: string) {",
            None,
        ),
        (
            "show-5",
            "read",
            json!({ "path": "src/net.ts", "offset": 1, "limit": 20 }),
            "1\timport { createServer } from \"node:http\";\n2\n3\texport function listen(port: number, host?: string) {\n4\t  createServer().listen(port, host);\n5\t}",
            None,
        ),
        (
            "show-6",
            "web_fetch",
            json!({ "url": "https://example.com/docs/listen" }),
            "Example Domain\nThis domain is for use in illustrative examples in documents.",
            None,
        ),
        (
            "show-7",
            "todo_write",
            json!({ "_i": "Updating progress", "ops": [{ "op": "done", "task": "Normalize each harness's diff" }, { "op": "done", "task": "Ship the diff view" }] }),
            "Updated",
            None,
        ),
        (
            "show-8",
            "mcp__tracker__triage_ticket",
            json!({ "query": "listen", "filter": { "state": "open", "labels": ["bug", "server"] }, "limit": 2 }),
            r#"{"total":2,"items":[{"id":41,"title":"Listen ignores the host","labels":["bug"],"assignee":null},{"id":57,"title":"Log the port","labels":["server"],"assignee":{"login":"sam","site_admin":false}}]}"#,
            None,
        ),
    ]
}


/// The fake codemode script's source: a purpose comment, then more lines than the body shows folded.
const CODEMODE_SOURCE: &str = "// Find where the session list is sorted, then check its tests\nconst hits = await tools.grep({ pattern: \"sortSessions\", path: \"src\" });\nconsole.log(`matches: ${hits.length}`);\nconst source = await tools.read({ path: \"src/web/session-order.ts\" });\nconst spec = await tools.read({ path: \"tests/unit/session-order.test.ts\" });\nconst run = await tools.bash({ command: \"npx vitest run tests/unit/session-order.test.ts\" });\nconst lines = source.split(\"\\n\").length;\nconst cases = (spec.match(/\\bit\\(/g) ?? []).length;\nif (cases === 0) {\n  throw new Error(\"no tests\");\n}\nconst summary = { lines, cases, passed: run.includes(\"passed\") };\nreturn [summary, \"done\"];";

/// The omp eval cells `evalcells` plays: the reference fake's own (`EVAL_CELLS` in `src/server/harness/fake.ts`).
pub(crate) const EVAL_CELLS: &str = include_str!("fake-eval-cells.json");

/// A cell's result as omp 19.8 sends it, after `steps` of its steps; `settled` adds what it printed and showed.
pub(crate) fn eval_result(cell: &serde_json::Value, steps: usize, settled: bool) -> serde_json::Value {
    let output = if settled { cell["output"].as_str().unwrap_or("") } else { "" };
    let taken: Vec<_> = cell["steps"].as_array().into_iter().flatten().take(steps).cloned().collect();
    let status = if !settled { "running" } else if cell["isError"] == true { "error" } else { "complete" };
    let mut row = serde_json::json!({ "index": 0, "code": cell["args"]["code"], "language": cell["language"], "output": output, "status": status, "statusEvents": taken, "durationMs": 184 });
    if settled && let Some(views) = cell.get("views") { row["views"] = views.clone(); }
    let content = if settled { serde_json::json!([{ "type": "text", "text": output }]) } else { serde_json::json!([]) };
    serde_json::json!({ "content": content, "details": { "language": cell["language"], "languages": [cell["language"]], "cells": [row] } })
}

/// The sessions the stand-in keeps, by native id.
type FakeStore = std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, Vec<serde_json::Value>>>>;

/// Where the prompt a script is answering stands. A script's events go out under this lock, so none of a stopped
/// run's can follow its end.
#[derive(Debug, Default)]
struct Run {
    /// The generation of the newest prompt, and the newest one a stop has ended.
    generation: u64,
    stopped: u64,
    /// Between a prompt and its settle.
    open: bool,
    /// "stopstuck": it takes a stop and never says it is over.
    stuck: bool,
}

/// One live fake chat: it streams a scripted answer for every prompt.
#[derive(Debug, Clone)]
pub struct FakeChat {
    pub adapter: FakeAdapter,
    pub native_id: String,
    render_endpoint:Option<(String,String)>,
    /// Where the orchestration tools answer, and this chat's token for them.
    orch_endpoint:Option<(String,String)>,
    /// Opened to read only: a scenario that writes says so instead.
    refuse_writes: bool,
    tx: mpsc::UnboundedSender<HarnessEvent>,
    /// The permission mode the chat selected, when a test gave the stand-in its own modes.
    permission_mode: std::sync::Arc<std::sync::Mutex<Option<String>>>,
    /// The list a "todo" run writes, and the list a chat reads back.
    todos: std::sync::Arc<std::sync::Mutex<Vec<TodoItem>>>,
    /// The HTML of a `form` request that is waiting: what its frame serves.
    forms: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, String>>>,
    /// Answers that arrived for this run's requests, by request id. The run waits for them
    /// where it raised them, as the reference fake awaits its own dialogs.
    answers: std::sync::Arc<std::sync::Mutex<Vec<(String, serde_json::Value)>>>,
    /// Assistant records so far: each tool call and each answer, like the reference's
    /// `getUsage` counting `role: assistant` messages.
    steps: std::sync::Arc<std::sync::atomic::AtomicU64>,
    /// Whether this session asked for priced figures, or for usagevary's per-model ones.
    priced: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// A prompt asked for "coldcache": a big session whose prompt cache expired half an hour
    /// ago, so the composer's cold-resume hint has something true to read.
    cold_cache: std::sync::Arc<std::sync::atomic::AtomicBool>,
    usagevary: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// A stop the script honours: each prompt takes a generation, and a stop moves it on so
    /// the streamed answer stops where it is, as a real harness's does.
    run_gen: std::sync::Arc<std::sync::atomic::AtomicU64>,
    /// The run a stop would end.
    run: std::sync::Arc<std::sync::Mutex<Run>>,
    /// The model the picker chose, reported on the answer as a harness reports its own.
    model: std::sync::Arc<std::sync::Mutex<Option<String>>>,
    /// What was asked last: "nextup" in it has a next prompt to suggest.
    last_prompt: std::sync::Arc<std::sync::Mutex<String>>,
    /// How many turns this chat has run, which its scripted context reading counts messages from.
    turns: std::sync::Arc<std::sync::atomic::AtomicU64>,
    /// Where the chat works: a delegation's transcripts are files inside it.
    cwd: String,
    /// Prompts held for this run (steering) and the next (follow-ups).
    queues: std::sync::Arc<std::sync::Mutex<(Vec<String>, Vec<String>)>>,
    /// Where this chat's items are kept, when it belongs to an adapter that remembers sessions.
    record_into: Option<FakeStore>,
}

/// The stand-in behind the registry's trait, so a real adapter and this one are opened the
/// same way.
impl Adapter for FakeAdapter {
    fn supports_idle_resume(&self) -> bool { true }
    /// Only a test adapter, deliberately scoped to its project: opaque ids, never auth state.
    fn accounts(&self, _cwd: &std::path::Path) -> Option<Vec<serde_json::Value>> {
        // Opaque fixture only. Other harnesses default to no account-selection capability.
        Some(vec![serde_json::json!({"provider":"fake","index":1,"id":"fake:1","supported":true,"current":true})])
    }

    fn id(&self) -> &str {
        &self.id
    }
    fn display_name(&self) -> &str {
        &self.display_name
    }
    fn capabilities(&self) -> Capabilities {
        fake_capabilities(&self.id)
    }
    fn status(&self) -> HarnessStatus {
        FakeAdapter::status(self)
    }

    fn hidden_session_ids(&self) -> std::collections::BTreeSet<String> {
        self.hidden_sessions.lock().map(|hidden| hidden.clone()).unwrap_or_default()
    }

    fn hide_session(&self, native_id: &str) {
        FakeAdapter::hide_session(self, native_id);
    }
    fn held_elsewhere(&self, _native_id: &str) -> Result<bool, String> {
        Ok(self.park_failure.as_deref() == Some("held"))
    }
    fn transcript_shared(&self, cwd: &std::path::Path, native_id: &str) -> Option<std::sync::Arc<Vec<serde_json::Value>>> {
        if self.park_failure.as_deref() == Some("missing") { return None; }
        // A stored session belongs to the folder it was saved in, as the reference fake checks.
        let meta = self.meta.lock().ok();
        if let Some((folder, _)) = meta.as_ref().and_then(|meta| meta.get(native_id)) && std::path::Path::new(folder) != cwd { return None; }
        Some(std::sync::Arc::new(self.history(cwd, native_id)))
    }
    fn history(&self, _cwd: &std::path::Path, native_id: &str) -> Vec<serde_json::Value> {
        let mut items = self.stored(native_id);
        items.split_off(compaction_at(&items).unwrap_or(0))
    }
    fn earlier(&self, _cwd: &std::path::Path, native_id: &str, _at: Option<i64>) -> Vec<serde_json::Value> {
        let mut items = self.stored(native_id);
        items.truncate(compaction_at(&items).unwrap_or(0));
        items
    }
    /// The line that resumes this session in the stand-in's own CLI, from its own record: the
    /// reference fake's `resumeCommand` asks the same of its kept sessions and folder.
    fn resume_command(&self, cwd: &std::path::Path, native_id: &str) -> Option<Vec<String>> {
        let (folder, _) = self.meta.lock().ok()?.get(native_id)?.clone();
        if std::path::Path::new(&folder) != cwd {
            return None;
        }
        let said = self.sessions.lock().ok()?.get(native_id).is_some_and(|items| !items.is_empty());
        said.then(|| vec![self.id.clone(), "--resume".to_string(), native_id.to_string()])
    }
    fn recent_sessions(&self, roots: &[std::path::PathBuf], limit: usize) -> Vec<crate::types::SessionRow> {
        let meta = self.meta.lock().ok().map(|m| m.clone()).unwrap_or_default();
        let sessions = self.sessions.lock().ok().map(|s| s.clone()).unwrap_or_default();
        let mut rows: Vec<crate::types::SessionRow> = meta
            .into_iter()
            .filter(|(_, (cwd, _))| {
                let path = std::path::Path::new(cwd);
                roots.iter().any(|root| path.starts_with(root))
            })
            .map(|(native_id, (cwd, at))| {
                let title = sessions
                    .get(&native_id)
                    .and_then(|items| items.iter().find(|item| item.get("kind").and_then(serde_json::Value::as_str) == Some("user")))
                    .and_then(|item| item.get("text").and_then(serde_json::Value::as_str))
                    .unwrap_or("New chat")
                    .to_string();
                crate::types::SessionRow { native_id, title, cwd: Some(cwd), updated_at: Some(at) }
            })
            .collect();
        rows.sort_by(|a, b| b.updated_at.unwrap_or(0).cmp(&a.updated_at.unwrap_or(0)));
        rows.truncate(limit);
        rows
    }
    /// A portable record becomes a separate fake session, exactly as a real adapter's seed file does.
    fn seed_session(&self, cwd: &std::path::Path, seed: &crate::handoff::Seed) -> Result<String,String> {
        let id = new_session_id();
        let records = crate::history::messages_items(&crate::handoff::session_entries(seed).into_iter().filter_map(|entry| entry.get("message").cloned()).collect::<Vec<_>>(),&[]);
        self.sessions.lock().map_err(|_| "session lock poisoned".to_string())?.insert(id.clone(),records);
        self.meta.lock().map_err(|_| "session lock poisoned".to_string())?.insert(id.clone(),(cwd.to_string_lossy().to_string(),now_millis()));
        Ok(id)
    }
    /// Copy a prefix of the native transcript into a new session, leaving the source unchanged.
    fn fork_session(&self, cwd: &std::path::Path, native_id: &str, through_turns: u32) -> Result<String,String> {
        if !self.meta.lock().map_err(|_|"session lock poisoned".to_string())?.get(native_id).is_some_and(|(folder,_)|std::path::Path::new(folder)==cwd) {
            return Err("Unknown session".into())
        }
        if !self.sessions.lock().map_err(|_|"session lock poisoned".to_string())?.contains_key(native_id) { return Err("Unknown session".into()) }
        let source = self.history(cwd, native_id);
        let mut turns=0;
        let mut end=source.len();
        for (at,item) in source.iter().enumerate() {
            if item["kind"]=="user" {
                turns+=1;
                if turns>through_turns {end=at;break;}
            }
        }
        let mut records=source[..end].to_vec();
        let id=new_session_id();
        for (at,item) in records.iter_mut().enumerate() {
            let kind=item["kind"].as_str().unwrap_or("item");item["id"]=serde_json::Value::String(format!("{kind}-{id}-{at}"));
        }
        self.sessions.lock().map_err(|_|"session lock poisoned".to_string())?.insert(id.clone(),records);
        self.meta.lock().map_err(|_|"session lock poisoned".to_string())?.insert(id.clone(),(cwd.to_string_lossy().to_string(),now_millis()));
        Ok(id)
    }
    fn open(
        &self,
        resume: Option<&str>,
        cwd: &std::path::Path,
        options: crate::types::OpenChat,
    ) -> (Box<dyn LiveChat>, mpsc::UnboundedReceiver<HarnessEvent>) {
        self.opened.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if let Some(recorder)=&self.credential_recorder
            && let Ok(mut observed)=recorder.lock() { observed.push(options.tool_env.clone().unwrap_or_default()); }
        let resume = match (resume, self.park_failure.as_deref()) {
            (Some(id), Some("wrong")) => Some(format!("{id}-wrong")),
            (other, _) => other.map(str::to_string),
        };
        let (mut chat, rx) = FakeAdapter::open(self, resume.as_deref());
        let given=|name:&str|options.tool_env.as_ref()?.iter().find(|(key,_)|key==name).map(|(_,value)|value.to_string());
        chat.render_endpoint=given("AWUI_RENDER_URL").zip(given("AWUI_RENDER_TOKEN"));
        chat.orch_endpoint=given("AWUI_ORCH_URL").zip(given("AWUI_ORCH_TOKEN"));
        chat.refuse_writes=options.read_only;
        chat.cwd = cwd.to_string_lossy().to_string();
        if let Ok(mut meta) = self.meta.lock() {
            meta.insert(chat.native_id.clone(), (chat.cwd.clone(), now_millis()));
        }
        // What this session says is kept on the adapter, so a restart of it reads the
        // conversation back — the reference's fake keeps `this.sessions` the same way.
        chat.record_into = Some(std::sync::Arc::clone(&self.sessions));
        if options.deferred {
            // The file transcript is already shown. As in DeferredLiveChat, the new in-memory
            // child being ready is what changes Starting into Idle; there is no other
            // configuration or run-start event on opening a fake session.
            let _ = chat.tx.send(HarnessEvent::Ready);
        }
        (Box::new(chat), rx)
    }
}

impl FakeChat {
    /// Hold a prompt in the queue and say what the queue now is.
    pub fn queue(&self, follow_up: bool, text: String) -> bool {
        let Ok(mut queues) = self.queues.lock() else { return false };
        if follow_up { queues.1.push(text) } else { queues.0.push(text) };
        let (steering, follow_up) = queues.clone();
        drop(queues);
        let _ = self.tx.send(HarnessEvent::Queue { steering, follow_up });
        true
    }

}

impl LiveChat for FakeChat {
    fn can_park(&self, cwd: &std::path::Path) -> bool {
        let meta = self.adapter.meta.lock().ok();
        let in_folder = meta.as_ref().and_then(|meta| meta.get(&self.native_id)).is_some_and(|(folder, _)| std::path::Path::new(folder) == cwd);
        // The stand-in has a saved session in this folder and nothing waiting in its own queue.
        let own_queue = self.queues.lock().is_ok_and(|queues| !queues.0.is_empty() || !queues.1.is_empty());
        let pending = self.answers.lock().is_ok_and(|answers| !answers.is_empty());
        in_folder && !own_queue && !pending
    }
    /// "nextup" in the last prompt: the model has a next prompt to suggest ("nextup long": one that wraps).
    fn suggest_prompt(&self) {
        let said = self.last_prompt.lock().map(|text| text.to_ascii_lowercase()).unwrap_or_default();
        if !said.contains("nextup") { return; }
        let text = if said.contains("nextup long") { "Good, now add a test for the empty case too, run the whole suite, and commit it if everything passes" } else { "Yes, run the tests and commit it" };
        let _ = self.tx.send(HarnessEvent::PromptSuggestion { text: text.to_string() });
    }
    /// The stand-in's own session reading (`fake.ts`'s `getUsage`): counts of assistant records
    /// and prompts, with the reference's per-model figures and pricing.
    fn usage(&self) -> Option<serde_json::Value> {
        let steps = self.steps.load(std::sync::atomic::Ordering::Relaxed) as f64;
        // A command answered without a model call has no usage to report: the panel stays
        // empty rather than drawing zero-filled token sections.
        if steps == 0.0 {
            return None;
        }
        let turns = self.turns.load(std::sync::atomic::Ordering::Relaxed) as f64;
        let model = self.model_name();
        let varied = self.usagevary.load(std::sync::atomic::Ordering::Relaxed);
        let priced = self.priced.load(std::sync::atomic::Ordering::Relaxed);
        let cold = self.cold_cache.load(std::sync::atomic::Ordering::Relaxed);
        let slow = model.ends_with("/slow");
        let (input, cached, write, output, cost) = if varied {
            (
                steps * 2000.0,
                steps * 500.0,
                steps * 100.0,
                steps * if slow { 90.0 } else { 40.0 },
                if slow { serde_json::Value::Null } else { serde_json::json!(steps * 0.002) },
            )
        } else {
            (
                steps * 1200.0,
                (steps - 1.0).max(0.0) * 900.0,
                0.0,
                steps * 40.0,
                // A price per call even when a prompt did not ask for one: the usage report
                // adds up real spend, and an unpriced stand-in makes every report read "—".
                if priced { serde_json::json!(steps * 0.014) } else { serde_json::json!(steps * 1400.0 / 1_000_000.0) },
            )
        };
        let mut usage = serde_json::json!({
            "turns": turns,
            "steps": steps,
            "input": input,
            "cachedInput": cached,
            "cacheWrite": write,
            "output": output,
            "cost": cost,
        });
        // "coldcache": the cache Claude Code wrote expired half an hour ago.
        if cold {
            usage["promptCacheTtlMs"] = serde_json::json!(300_000);
            usage["promptCacheExpiresAt"] = serde_json::json!(now_millis() - 30 * 60 * 1000);
        }
        Some(usage)
    }
    /// The stand-in's scripted reading (`fake.ts`'s `getContextUsage`): three categories over a
    /// 100 000-token window, so the ring and the context panel have something true to draw.
    fn context(&self) -> Option<serde_json::Value> {
        let messages = self.turns.load(std::sync::atomic::Ordering::Relaxed);
        let categories = serde_json::json!([
            { "id": "system", "label": "System prompt", "tokens": 1500 },
            { "id": "tools", "label": "Tool definitions", "tokens": 5200 },
            { "id": "messages", "label": "Messages", "tokens": messages * 850 }
        ]);
        // A session as big as the ones the cold-resume hint is for (a million-token window).
        if self.cold_cache.load(std::sync::atomic::Ordering::Relaxed) {
            return Some(serde_json::json!({
                "tokens": 260_000,
                "window": 1_000_000,
                "percent": 26,
                "categories": categories,
            }));
        }
        let tokens = 1500 + 5200 + messages * 850;
        // The slow model holds half as much, so a switch can be seen.
        let window = if self.model.lock().is_ok_and(|model| model.as_deref() == Some("fake/slow")) { 50_000 } else { 100_000 };
        Some(serde_json::json!({
            "tokens": tokens,
            "window": window,
            "percent": (tokens as f64 / window as f64 * 100.0).min(100.0),
            "categories": categories,
        }))
    }
    /// The reference fake's two: one built in, one a skill, so the `/` menu has both shapes.
    fn commands(&self) -> Vec<serde_json::Value> {
        vec![
            serde_json::json!({ "name": "fake-status", "description": "Report the fake harness's status without a model call", "source": "builtin" }),
            serde_json::json!({ "name": "skill:review", "description": "Review the work so far", "hint": "[focus]", "source": "skill" }),
        ]
    }
    /// The stand-in's own list; a refresh adds one to it, which the chat states.
    fn models(&self) -> Option<serde_json::Value> {
        Some(serde_json::Value::Array(crate::fake::fake_models()))
    }
    /// A refresh answers one model more, so a client can show that it took effect.
    fn refresh_models(&self) -> bool {
        // The stand-in always answers a refresh; the chat remembers that it took one.
        true
    }
    fn pin_account(&self, index: u32) -> Result<(), String> {
        (index > 0).then_some(()).ok_or_else(|| "no such stored account".to_string())
    }
    /// The stand-in keeps a queue while it runs, as the reference's fake does.
    fn follow_up(&self, text: String) -> bool {
        self.queue(true, text)
    }
    fn steer(&self, text: String) -> bool {
        self.queue(false, text)
    }
    fn replace_queue(&self, steering: &[String], follow_up: &[String]) -> bool {
        let Ok(mut queues) = self.queues.lock() else { return false };
        *queues = (steering.to_vec(), follow_up.to_vec());
        let (steering, follow_up) = queues.clone();
        drop(queues);
        let _ = self.tx.send(HarnessEvent::Queue { steering, follow_up });
        true
    }
    /// The stand-in takes any model, thinking level or role its catalogue offers: the
    /// chat holds the chosen value, and the answer reports it as a harness reports its own.
    fn set_config(&self, patch: &serde_json::Value) -> bool {
        // A model its provider has withdrawn.
        if patch.get("model").is_some_and(|model| model == "fake/gone") { return false; }
        if let Some(model) = patch.get("model").and_then(serde_json::Value::as_str)
            && let Ok(mut held) = self.model.lock()
        {
            *held = Some(model.to_string());
        }
        if let Some(mode) = patch.get("permissionMode").and_then(serde_json::Value::as_str) { return self.set_permission_mode(mode); }
        true
    }
    fn config(&self) -> Option<serde_json::Value> {
        let modes = self.adapter.permission_modes.clone()?;
        let current = self.permission_mode.lock().ok().and_then(|held| held.clone()).unwrap_or_else(|| modes.first().and_then(|mode| mode.get("id")).and_then(|id| id.as_str()).unwrap_or("default").to_string());
        Some(serde_json::json!({
            "permissionMode": current,
            "permissionModes": modes,
        }))
    }
    fn set_permission_mode(&self, mode: &str) -> bool {
        if let Some(modes) = &self.adapter.permission_modes {
            if !modes.iter().any(|row| row.get("id").and_then(|id| id.as_str()) == Some(mode)) { return false; }
            if let Ok(mut held) = self.permission_mode.lock() { *held = Some(mode.to_string()); }
            return true;
        }
        // The stand-in offers the three modes and takes any of them, as the reference's fake does.
        matches!(mode, "default" | "acceptEdits" | "bypass")
    }
    fn todos(&self) -> Vec<TodoItem> {
        self.todos.lock().map(|held| held.clone()).unwrap_or_default()
    }
    fn native_id(&self) -> String {
        self.native_id.clone()
    }
    fn prompt_images(&self, images: &[crate::types::InlineImage]) -> Result<(), String> {
        if images.is_empty() { return Ok(()); }
        let key = self.model.lock().ok().and_then(|model| model.clone()).unwrap_or_else(|| FAKE_MODEL.to_string());
        if fake_models().iter().find(|model| model.get("key").and_then(serde_json::Value::as_str) == Some(key.as_str())).and_then(|model| model.get("vision").and_then(serde_json::Value::as_bool)) == Some(false) {
            return Err("This model cannot take images".into());
        }
        Ok(())
    }
    fn prompt(&self, text: String, source: Option<&'static str>) {
        FakeChat::prompt(self, text, source);
    }
    /// A compaction is a status held long enough to see, then the reference's own notice.
    fn compact(&self, instructions: Option<&str>) -> bool {
        // A compaction rewrites the context: the prompt cache is warm again, so the
        // composer's cold-resume hint has nothing left to offer, and the window is mostly
        // free again (the reference fake replaces its messages with one summary).
        self.cold_cache.store(false, std::sync::atomic::Ordering::Relaxed);
        self.turns.store(0, std::sync::atomic::Ordering::Relaxed);
        let tx = self.tx.clone();
        let (record, session) = (self.record_into.clone(), self.native_id.clone());
        let slow = instructions.map(|text| text.to_ascii_lowercase().contains("slow")).unwrap_or(false);
        tokio::spawn(async move {
            let _ = tx.send(HarnessEvent::Compacting { active: true });
            tokio::time::sleep(if slow { Duration::from_millis(3000) } else { Duration::from_millis(250) }).await;
            store_compaction(record.as_ref(), &session);
            let _ = tx.send(HarnessEvent::Compacting { active: false });
            let _ = tx.send(HarnessEvent::Notice {
                level: NoticeLevel::Info,
                text: "Compacted conversation".to_string(),
            });
        });
        true
    }
    fn stop(&self) {
        self.replace_queue(&[], &[]);
        // A long scripted answer stops where it is, and the run says it was stopped and is over, as the reference's does.
        let Ok(mut run) = self.run.lock() else { return };
        self.run_gen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if run.stuck || !std::mem::take(&mut run.open) { return; }
        run.stopped = run.generation;
        let _ = self.tx.send(HarnessEvent::AssistantEnd { text: String::new(), thinking: String::new(), error: Some("Stopped".into()), usage: None });
        let _ = self.tx.send(HarnessEvent::Settled);
    }
    fn form_html(&self, request_id: &str) -> Option<String> {
        self.forms.lock().ok()?.get(request_id).cloned()
    }
    fn respond(&self, request_id: &str, answer: serde_json::Value) {
        // The run is waiting where it asked; hand it the answer and let it carry on, as the
        // reference fake's own `await this.ask()` resolves.
        if let Ok(mut held) = self.answers.lock() {
            held.push((request_id.to_string(), answer));
        }
    }
}

impl FakeChat {
    /// The model to report: the one the picker chose, else the stand-in's own.
    fn model_name(&self) -> String {
        self.model.lock().ok().and_then(|m| m.clone()).unwrap_or_else(|| FAKE_MODEL.to_string())
    }

    /// Run one prompt's script: this returns once accepted, the events follow.
    pub fn prompt(&self, text: String, source: Option<&'static str>) {
        if let Some(recorder)=&self.adapter.prompt_recorder
            && let Ok(mut recorded)=recorder.lock() { recorded.push(text.clone()); }
        let tx = self.tx.clone();
        // The list this run may write, shared with the chat so a snapshot can read it back.
        let todos = std::sync::Arc::clone(&self.todos);
        let cwd = self.cwd.clone();
        // What this session said, kept where a restart of it will look.
        let record = self.record_into.clone();
        let session = self.native_id.clone();
        if let Some(into) = &record {
            if let Ok(mut sessions) = into.lock() {
                let items = sessions.entry(session.clone()).or_default();
                items.push(serde_json::json!({ "kind": "user", "id": format!("fake-user-{}", items.len()), "text": text, "at": 0 }));
            }
        }
        // Recalled notes are context, not the request: a word in one must not pick a script.
        // The harness's echo still carries them, as the real harness stores the sent prompt.
        let echoed = text.clone();
        let text = text.replace(&awui_core::envelope::memory_block_of(&text).unwrap_or_default(), "");
        let text = text.trim_end().to_string();
        // A harness command is no user turn: the session's own count follows the reference's
        // user messages, which a `/command` answered by the harness never adds.
        let turn_index = if text.trim_start().starts_with('/') {
            self.turns.load(std::sync::atomic::Ordering::Relaxed)
        } else {
            self.turns.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        };
        let lower = text.to_ascii_lowercase();
        if lower.contains("priced") {
            self.priced.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        if lower.contains("usagevary") {
            self.usagevary.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        if lower.contains("coldcache") {
            self.cold_cache.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        if let Ok(mut last) = self.last_prompt.lock() { *last = text.clone(); }
        let steps = std::sync::Arc::clone(&self.steps);
        // A harness command answered without a model call is no assistant record: the panel's
        // token sections stay empty, as the reference's session reading leaves them.
        let command_turn = text.trim_start().starts_with('/');
        if let Ok(mut meta) = self.adapter.meta.lock()
            && let Some((_, at)) = meta.get_mut(&self.native_id)
        {
            *at = now_millis();
        }
        let read_only_harness = self.adapter.id == "awui";
        let says_tool = word(&text, "tool") || word(&text, "big");
        let edits = word(&text, "edit");
        let toolchain = word(&text, "toolchain");
        if read_only_harness && (says_tool || edits || toolchain) {
            let _ = self.tx.send(HarnessEvent::Notice { level:NoticeLevel::Error,text:"Awui's read-only harness denied that write or exec tool".to_string() });
            let _ = self.tx.send(HarnessEvent::Settled);
            return;
        }
        // An edit of a project file, with the old and new text a diff is built from.
        let edits = word(&text, "edit");
        // A test run that ends with one failure, as Vitest prints it: the output-facts fold reads
        // its tally, so the card shows the counts the suite asserts on.
        let testrun = word(&text, "testrun");
        // A call, a step that only thinks (narration with a code line wider than the column), then
        // another call: the thought row's own fold.
        let widethought = word(&text, "widethought");
        // A memory extension's recall, as pi-book injects it: a labelled row, its full text behind
        // the disclosure (`extensionMessage` in the reference).
        let recall = word(&text, "recall");
        // A parallel delegation: two agents promised by the arguments, live progress while they
        // run, then results. The reference fake's own data, so a browser test can assert on it.
        let subagents = word(&text, "subagents");
        // omp's eval: an agent spawned from inside a cell; the card is the call, the rows are the agents.
        let eval_agents = word(&text, "evalagents");
        // A write outside the project: the row's path is absolute and cannot be opened.
        let desktop = word(&text, "desktop");
        // An approval the run waits on, as the reference's `ask` raises: one confirm card, and the
        // answer decides which path the answer text names.
        let ask = word(&text, "ask");
        // A write to the project's root: a harness that asks does so first, so a delegated worker's
        // write scope can refuse it before it lands. One that cannot ask just writes.
        let unsafe_write = word(&text, "unsafe");
        let refuse_writes = self.refuse_writes;
        let big = word(&text, "big");
        let silent = word(&text, "silent");
        let fails = word(&text, "fail");
        // A command whose output arrives a line at a time, the way a test run prints while
        // you watch it: the card's live rows need something to grow.
        let ticking = word(&text, "ticking");
        // Three calls in a row, so a card has more than one row under it.
        let toolchain = word(&text, "toolchain");
        // Many small chunks, so a test can act while the answer is still streaming.
        let slow = word(&text, "slow");
        // A backgrounded task, then a wait that reports it: the status stack's own source.
        let bgjob = word(&text, "bgjob");
        // One call of each kind, so a card's every row shape has something to draw.
        let showcase = word(&text, "showcase");
        // A plan handed over for review, which the page draws as a card rather than a tool row.
        let planned = word(&text, "planned");
        let ratelimit = word(&text, "ratelimit");
        // `bloat` pads the session to about two thirds of the window, so the compact chip appears.
        let bloat = word(&text, "bloat");
        let bloat_turns = std::sync::Arc::clone(&self.turns);
        let answers = std::sync::Arc::clone(&self.answers);
        let forms = std::sync::Arc::clone(&self.forms);
        let board_forms=forms.clone();
        let board_state=self.adapter.render_root.clone();
        let board_render=self.render_endpoint.clone();
        let orch=self.orch_endpoint.clone();
        let interactive = self.adapter.capabilities().supports_interactive_requests;
        let run_gen = std::sync::Arc::clone(&self.run_gen);
        let run = std::sync::Arc::clone(&self.run);
        let generation = {
            let mut run = run.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let generation = run_gen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            *run = Run { generation, stopped: run.stopped, open: true, stuck: word(&text, "stopstuck") };
            generation
        };
        let model_name = self.model_name();
        let read_only_harness = self.adapter.id == "awui";
        let record_answer = record.clone();
        let session_answer = session.clone();
        tokio::spawn(async move {
            let open_calls: std::sync::Mutex<Vec<(String, String, serde_json::Value)>> = Default::default();
            let send = |event: HarnessEvent| {
                let mut run = run.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if generation <= run.stopped { return; }
                if matches!(event, HarnessEvent::Settled) && run.generation == generation { run.open = false; }
                match &event {
                    HarnessEvent::ToolStart { tool_call_id, name, args } => {
                        if let Ok(mut open) = open_calls.lock() { open.push((tool_call_id.clone(), name.clone(), args.clone())); }
                    }
                    HarnessEvent::ToolEnd { tool_call_id, output, is_error, details } => {
                        let asked = open_calls.lock().ok().and_then(|mut open| {
                            let at = open.iter().rposition(|(id, ..)| id == tool_call_id)?;
                            Some(open.remove(at))
                        });
                        if let Some((id, name, args)) = asked
                            && let Some(mut row) = stored_call(&id, &name, &args, output, *is_error, details.as_ref())
                            && let Some(mut sessions) = record_answer.as_ref().and_then(|store| store.lock().ok())
                        {
                            let items = sessions.entry(session_answer.clone()).or_default();
                            // A script run twice uses the same call ids; a session's rows each have their own.
                            row["id"] = serde_json::json!(format!("t:{id}-{}", items.len()));
                            items.push(row);
                        }
                    }
                    _ => {}
                }
                // The reference's usage reading counts assistant messages; a tool call is one,
                // and so is every answer (a thought's own closing frame included).
                if !command_turn
                    && matches!(event, HarnessEvent::ToolStart { .. } | HarnessEvent::AssistantEnd { .. })
                {
                    steps.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
                let _ = tx.send(event);
            };
            send(HarnessEvent::UserMessage {
                text: echoed.clone(),
                image_count: None,
                images: Vec::new(),
                source,
                interjected: false,
            });
            send(HarnessEvent::Busy);
            if word(&text,"htmlrender")||word(&text,"roomwork") {
                let document=serde_json::json!({"html":"<html><body><h1>Team report</h1></body></html>","title":"Team report","height":400});
                let page=board_render.as_ref().and_then(|(url,token)|post_render(url,token,&document).ok()).or_else(||board_state.as_ref().and_then(|root|awui_core::html_render::save(root,document["html"].as_str().unwrap_or(""),"Team report",400.0).ok()));
                if let Some(page)=page {
                    let reference=serde_json::json!({"id":page["id"],"title":"Team report","height":400});
                    let id="fake-render-1".to_string();
                    send(HarnessEvent::ToolStart{tool_call_id:id.clone(),name:"render_html".into(),args:serde_json::json!({"title":"Team report"})});
                    send(HarnessEvent::ToolEnd{tool_call_id:id,output:"Published Team report".into(),is_error:false,details:Some(serde_json::json!({"htmlRender":reference}))});
                }
                if word(&text,"htmlrender") {board_say(&send,&model_name,"Published Team report.".into());send(HarnessEvent::Settled);return;}
            }
            if let Some(task)=board_task(&text).map(str::to_string){
                let (name,handle,permitted)=board_identity(&text);
                if word(&task,"roomwork") {
                    board_say(&send,&model_name,format!("{name} (@{handle}) read the report; nothing blocks the plan."));
                    send(HarnessEvent::Settled);
                    return;
                }
                let body=if word(&task, "formquestion") {
                    let id="fake-form-1";
                    let form=r#"<form><p><b>Which models are safe to delete?</b></p><label>Notes <input type="text" name="notes"></label><label>Count <input type="number" name="count" min="1" max="10" value="2"></label></form>"#;
                    if let Ok(mut forms)=board_forms.lock(){forms.insert(id.into(),form.into());}
                    send(HarnessEvent::Request(crate::types::InteractionRequest{id:id.into(),kind:"form".into(),title:"Answer the form".into(),message:None,options:None,option_details:None,secret:None,created_at:now_millis()}));
                    let Some(answer)=wait_for_answer(&answers,id,generation,&run_gen).await else{return;};
                    Some(format!("Submitted: {}",answer["data"]))
                } else if word(&task,"halfdone") {
                    // Live until someone stops it, however slowly the test gets round to looking.
                    while run_gen.load(std::sync::atomic::Ordering::SeqCst)==generation {tokio::time::sleep(Duration::from_millis(50)).await;}
                    return;
                } else if word(&task,"slow") {
                    // A test can see Working and queue behind this run before it settles.
                    let body=format!("Echo from {name}: {task}\n{}","x".repeat(400));
                    send(HarnessEvent::AssistantStart{model:Some(model_name.clone())});
                    for chunk in chunks(&body,8) {
                        tokio::time::sleep(chunk_delay()*15).await;
                        if run_gen.load(std::sync::atomic::Ordering::SeqCst)!=generation{return;}
                        send(HarnessEvent::AssistantDelta{field:DeltaField::Text,delta:chunk});
                    }
                    let output=body.len().div_ceil(4) as u64;
                    send(HarnessEvent::AssistantEnd{text:body,thinking:String::new(),error:None,usage:Some(crate::types::StepUsage{input:1200,output,cache_read:0,cache_write:0,cost:Some((1200+output*5) as f64/1_000_000.0)})});
                    None
                } else if word(&task,"roomtwice") {
                    Some(format!("Answer from {name} (@{handle}) about: {}",task.chars().take(80).collect::<String>()))
                } else if word(&task, "ask") {
                    let id="fake-ask-1";
                    send(HarnessEvent::Request(crate::types::InteractionRequest{id:id.into(),kind:"confirm".into(),title:"Allow tool: read".into(),message:Some("The fake agent wants to read README.md".into()),options:None,option_details:None,secret:None,created_at:now_millis()}));
                    let approved=wait_for_answer(&answers,id,generation,&run_gen).await.as_ref().is_some_and(approves);
                    Some(if approved{"Approved path.".into()}else{"Denied path.".into()})
                } else if text.contains("BOARD_CONSULTATION_RESULTS") {
                    Some(format!("Final answer after consultations: {}",task.chars().take(200).collect::<String>()))
                } else if text.contains("## Consultations") && word(&task,"consult") {
                    Some(format!("Consultant answer from {name}: {}",task.chars().take(200).collect::<String>()))
                } else if task.contains("consult") {
                    let target=permitted.first().cloned().unwrap_or_else(||"Scout".into());
                    Some(format!("<<<AWUI_BOARD_CONTROL\n{{\"version\":1,\"action\":\"consult\",\"requests\":[{{\"to\":\"{target}\",\"question\":\"Please weigh in on: {}\"}}]}}\nAWUI_BOARD_CONTROL",task.chars().take(300).collect::<String>()))
                } else {
                    Some(format!("Echo from {name}: {}",task.chars().take(200).collect::<String>()))
                };
                if let Some(body)=body{board_say(&send,&model_name,body);}
                send(HarnessEvent::Settled);
                return;
            }
            // A handoff's briefing writer: its request carries the whole record, whose words must
            // not run the scripts below. The six headings are the reference's; the failure cases
            // are chosen by words in the record, as its stand-in does.
            if text.starts_with("You are writing a handoff briefing.") {
                if text.contains("brieffail") {
                    send(HarnessEvent::AssistantStart {
                        model: Some(FAKE_MODEL.to_string()),
                    });
                    send(HarnessEvent::AssistantEnd {
                        text: String::new(),
                        thinking: String::new(),
                        error: Some("The fake writer failed".to_string()),
                        usage: None,
                    });
                    send(HarnessEvent::Settled);
                    return;
                }
                if text.contains("briefslow") {
                    // No answer until the writer is stopped: the caller's Stop removes the chat.
                    return;
                }
                let mut briefing = format!(
                    "Fake writer briefing ({FAKE_MODEL}). It read {} characters of record.\n",
                    text.len()
                );
                for heading in ["Goal", "Done", "Decisions", "Files", "Next steps", "Pitfalls"] {
                    briefing.push_str(&format!(
                        "\n## {heading}\n\nFake writer: nothing recorded under {} beyond the record it was given.",
                        heading.to_lowercase()
                    ));
                }
                send(HarnessEvent::AssistantStart {
                    model: Some(FAKE_MODEL.to_string()),
                });
                for chunk in chunks(&briefing, 8) {
                    send(HarnessEvent::AssistantDelta {
                        field: DeltaField::Text,
                        delta: chunk,
                    });
                }
                send(HarnessEvent::AssistantEnd {
                    text: briefing,
                    thinking: String::new(),
                    error: None,
                    usage: None,
                });
                send(HarnessEvent::Settled);
                return;
            }
            // The pull-request writer gets branch text and the conversation as data.
            // Its success, failure and off-shape scripts match the reference's stand-in.
            if text.starts_with("You are writing a pull request description.") {
                if word(&text, "prslow") {
                    // No answer until the writer is stopped: a client that stops waiting must take the writer with it.
                    return;
                }
                send(HarnessEvent::AssistantStart { model: Some(model_name.clone()) });
                let (answer, error) = if word(&text, "prfail") {
                    (String::new(), Some("The fake PR writer failed".to_string()))
                } else if word(&text, "prshape") {
                    ("Here is a nice pull request for you.".to_string(), None)
                } else {
                    let branch = text.split("The branch ").nth(1).and_then(|rest| rest.split_whitespace().next()).unwrap_or("this branch");
                    let stat = text.split("Files changed:\n<<<\n").nth(1).and_then(|rest| rest.split("\n>>>").next()).unwrap_or("");
                    let files = stat.lines().filter(|line| line.contains('|')).count();
                    (format!("TITLE: Describe the work on {branch}\nBODY:\nFake writer ({model_name}) read {files} changed file{}.\n\n## Changes\n\n- What the diff shows.\n\n## Testing\n\n- How it was checked.", if files == 1 { "" } else { "s" }), None)
                };
                send(HarnessEvent::AssistantEnd { text: answer, thinking: String::new(), error, usage: None });
                send(HarnessEvent::Settled);
                return;
            }
            // The tool cards' reader (normalizer/reader.rs): the first two counts of the output, its "broken:" line, and one progress template.
            if let Some(answer) = card_reader_answer(&text) {
                send(HarnessEvent::AssistantStart { model: Some(model_name.clone()) });
                send(HarnessEvent::AssistantEnd { text: answer, thinking: String::new(), error: None, usage: None });
                send(HarnessEvent::Settled);
                return;
            }
            // The stand-in's own command: a harness reports it without a model call, as the
            // reference's fake does. Its output is a fenced block, like a command's result.
            if text.trim() == "/fake-status" {
                send(HarnessEvent::AssistantStart {
                    model: Some(FAKE_MODEL.to_string()),
                });
                send(HarnessEvent::AssistantEnd {
                    text: "```text\nfake status: all good\n```".to_string(),
                    thinking: String::new(),
                    error: None,
                    usage: None,
                });
                send(HarnessEvent::Settled);
                return;
            }
            if ratelimit {
                let at = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0)
                    + 3600;
                send(HarnessEvent::AssistantStart {
                    model: Some(FAKE_MODEL.to_string()),
                });
                send(HarnessEvent::AssistantEnd {
                    text: String::new(),
                    thinking: String::new(),
                    error: Some(format!("Claude AI usage limit reached|{at}")),
                    usage: None,
                });
                send(HarnessEvent::Settled);
                return;
            }
            if fails {
                // One erroring answer, with no separate notice: the reference folds the
                // failure into the reply it belongs to.
                send(HarnessEvent::AssistantStart {
                    model: Some(FAKE_MODEL.to_string()),
                });
                send(HarnessEvent::AssistantEnd {
                    text: String::new(),
                    thinking: String::new(),
                    error: Some("Fake failure".to_string()),
                    usage: None,
                });
                send(HarnessEvent::Settled);
                return;
            }
            if silent {
                send(HarnessEvent::AssistantStart {
                    model: Some(FAKE_MODEL.to_string()),
                });
                send(HarnessEvent::AssistantEnd {
                    text: String::new(),
                    thinking: String::new(),
                    error: None,
                    usage: None,
                });
                send(HarnessEvent::Settled);
                return;
            }
            if word(&text, "consult") && text.contains("(consult:") {
                // Board's consultation control document, naming the first consultant the room's
                // prompt lists (the reference fake's consult scenarios).
                let handle = text
                    .split("(consult: ")
                    .nth(1)
                    .and_then(|rest| rest.split(')').next())
                    .map(|list| list.split(',').next().unwrap_or("").trim().to_string())
                    .filter(|handle| !handle.is_empty())
                    .unwrap_or_else(|| "sage-bot".to_string());
                let body = format!("<<<AWUI_BOARD_CONTROL\n{{\"version\":1,\"action\":\"consult\",\"requests\":[{{\"to\":\"{handle}\",\"question\":\"Is that the right approach?\"}}]}}\nAWUI_BOARD_CONTROL");
                send(HarnessEvent::AssistantStart { model: Some(FAKE_MODEL.to_string()) });
                for chunk in chunks(&body, 24) {
                    tokio::time::sleep(chunk_delay()).await;
                    send(HarnessEvent::AssistantDelta { field: DeltaField::Text, delta: chunk });
                }
                send(HarnessEvent::AssistantEnd { text: body, thinking: String::new(), error: None, usage: None });
                send(HarnessEvent::Settled);
                return;
            }
            if word(&text, "formquestion") {
                // omp 19.1's whole-form ask: a checkbox group, text, and a bounded number.
                let id = "fake-form-1";
                let form = r#"<form>
<p><b>Which models are safe to delete?</b> Ticked files are the evidence-backed tier.</p>
<fieldset>
<legend>Tier 1 — evidence says dead</legend>
<label><input type="checkbox" name="t1" value="mirai" checked> <code>qwen3.8-s/</code> 11.3 GiB</label>
<label><input type="checkbox" name="t1" value="lfm" checked> <code>LFM2.5-24B</code> 13.5 GiB</label>
<label><input type="checkbox" name="t1" value="bonsai"> <code>bonsai/</code> 39.0 GiB</label>
</fieldset>
<label>Notes <input type="text" name="notes" placeholder="Optional"></label>
<label>Count <input type="number" name="count" min="1" max="10" value="2"></label>
</form>"#;
                if let Ok(mut forms) = forms.lock() {
                    forms.insert(id.to_string(), form.to_string());
                }
                send(HarnessEvent::Request(crate::types::InteractionRequest {
                    id: id.to_string(),
                    kind: "form".to_string(),
                    title: "Answer the form".to_string(),
                    message: None,
                    options: None,
                    option_details: None,
                    secret: None,
                    created_at: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0),
                }));
                let Some(answer) = wait_for_answer(&answers, id, generation, &run_gen).await else { return; };
                if let Ok(mut forms) = forms.lock() {
                    forms.remove(id);
                }
                let data = answer.get("data").cloned().unwrap_or(serde_json::Value::Null);
                let body = format!("Submitted: {data}");
                send(HarnessEvent::AssistantStart { model: Some(FAKE_MODEL.to_string()) });
                for chunk in chunks(&body, 8) {
                    tokio::time::sleep(chunk_delay()).await;
                    send(HarnessEvent::AssistantDelta { field: DeltaField::Text, delta: chunk });
                }
                send(HarnessEvent::AssistantEnd { text: body, thinking: String::new(), error: None, usage: None });
                send(HarnessEvent::Settled);
                return;
            }
            if word(&text, "evalcells") {
                // omp's eval cells: a titled commit draft, one that shows hunks and commits, and a browser one that fails.
                let cells: Vec<serde_json::Value> = serde_json::from_str(EVAL_CELLS).unwrap_or_default();
                for (i, cell) in cells.iter().enumerate() {
                    let id = format!("fake-eval-{}", i + 1);
                    send(HarnessEvent::AssistantStart { model: Some(FAKE_MODEL.to_string()) });
                    send(HarnessEvent::AssistantEnd { text: String::new(), thinking: String::new(), error: None, usage: None });
                    send(HarnessEvent::ToolStart { tool_call_id: id.clone(), name: "eval".to_string(), args: cell["args"].clone() });
                    tokio::time::sleep(chunk_delay() * 2).await;
                    send(HarnessEvent::ToolOutput { tool_call_id: id.clone(), output: String::new(), details: Some(eval_result(cell, 1, false)["details"].clone()) });
                    tokio::time::sleep(chunk_delay() * 2).await;
                    send(HarnessEvent::ToolEnd {
                        tool_call_id: id,
                        output: cell["output"].as_str().unwrap_or("").to_string(),
                        is_error: cell["isError"] == true,
                        details: Some(eval_result(cell, usize::MAX, true)["details"].clone()),
                    });
                }
                tokio::time::sleep(chunk_delay()).await;
            }
            if word(&text, "codemode") {
                // A Pi codemode script: the calls it made from inside it (one failed, one cut off
                // with the script), its source, and what it logged and returned.
                let id = "fake-codemode-1";
                send(HarnessEvent::AssistantStart { model: Some(FAKE_MODEL.to_string()) });
                send(HarnessEvent::AssistantEnd { text: String::new(), thinking: String::new(), error: None, usage: None });
                send(HarnessEvent::ToolStart {
                    tool_call_id: id.to_string(),
                    name: "codemode".to_string(),
                    args: serde_json::json!({ "code": CODEMODE_SOURCE }),
                });
                tokio::time::sleep(chunk_delay() * 3).await;
                let calls = serde_json::json!([
                    { "id": format!("{id}/1"), "name": "grep", "args": "{\"pattern\":\"sortSessions\",\"path\":\"src\"}", "status": "ok", "durationMs": 42 },
                    { "id": format!("{id}/2"), "name": "read", "args": "{\"path\":\"src/web/session-order.ts\"}", "status": "ok", "durationMs": 3 },
                    { "id": format!("{id}/3"), "name": "read", "args": "{\"path\":\"tests/unit/session-order.test.ts\"}", "status": "error", "durationMs": 1, "error": "ENOENT: no such file or directory, open 'tests/unit/session-order.test.ts'" },
                    { "id": format!("{id}/4"), "name": "bash", "args": "{\"command\":\"npx vitest run tests/unit/session-order.test.ts\"}", "status": "cancelled", "durationMs": 1204 }
                ]);
                let nested = serde_json::json!({
                    "complete": true,
                    "calls": [
                        { "id": format!("{id}/1"), "name": "grep", "arguments": { "pattern": "sortSessions", "path": "src" }, "status": "ok", "durationMs": 42 },
                        { "id": format!("{id}/2"), "name": "read", "arguments": { "path": "src/web/session-order.ts" }, "status": "ok", "durationMs": 3 },
                        { "id": format!("{id}/3"), "name": "read", "arguments": { "path": "tests/unit/session-order.test.ts" }, "status": "error", "durationMs": 1, "error": "ENOENT: no such file or directory, open 'tests/unit/session-order.test.ts'" },
                        { "id": format!("{id}/4"), "name": "bash", "arguments": { "command": "npx vitest run tests/unit/session-order.test.ts" }, "status": "unfinished", "durationMs": 1204 }
                    ]
                });
                send(HarnessEvent::ToolOutput {
                    tool_call_id: id.to_string(),
                    output: "Script running".to_string(),
                    details: Some(serde_json::json!({ "calls": calls.as_array().map(|rows| rows[..2].to_vec()).unwrap_or_default() })),
                });
                tokio::time::sleep(chunk_delay() * 3).await;
                let output = "Script completed\nWall time 1.3 seconds\nOutput:\n<console_output>\nmatches: 1\n</console_output>\n==> text 1/2 <==\n{\"lines\":1,\"cases\":0,\"passed\":false}\n==> text 2/2 <==\ndone";
                send(HarnessEvent::ToolEnd {
                    tool_call_id: id.to_string(),
                    output: output.to_string(),
                    is_error: false,
                    details: Some(serde_json::json!({ "calls": calls, "nestedCalls": nested })),
                });
                tokio::time::sleep(chunk_delay()).await;
            }
            if word(&text, "halfdone") {
                // A command that has streamed some output and waits for a stop: the run is
                // live until someone ends it.
                send(HarnessEvent::ToolStart {
                    tool_call_id: "fake-half-1".to_string(),
                    name: "bash".to_string(),
                    args: serde_json::json!({ "command": "npm run build" }),
                });
                tokio::time::sleep(chunk_delay() * 2).await;
                send(HarnessEvent::ToolOutput {
                    tool_call_id: "fake-half-1".to_string(),
                    output: "compiling 1/3\ncompiling 2/3".to_string(),
                    details: None,
                });
                loop {
                    if run_gen.load(std::sync::atomic::Ordering::SeqCst) != generation {
                        return;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }
            }
            if word(&text, "stopstuck") {
                // A stop the harness takes without ever saying the run is over, with a question
                // open (pi did this once): the chat gives up waiting for it in its own time.
                send(HarnessEvent::ToolStart {
                    tool_call_id: "stuck-1".to_string(),
                    name: "ask_user".to_string(),
                    args: serde_json::json!({ "questions": [{ "id": "q1", "prompt": "Coffee?" }] }),
                });
                tokio::time::sleep(Duration::from_secs(3600)).await;
                return;
            }
            if word(&text, "wait") {
                send(HarnessEvent::ExtensionStatus {
                    key: "fake:status".to_string(),
                    text: Some("Provider temporarily unavailable — retrying in 2s (cycle 1/5)".to_string()),
                });
                let held = if text.to_lowercase().contains("wait long") { 6000 } else { 1500 };
                tokio::time::sleep(Duration::from_millis(held)).await;
                send(HarnessEvent::ExtensionStatus {
                    key: "fake:status".to_string(),
                    text: None,
                });
            }
            if planned {
                send(HarnessEvent::ToolStart {
                    tool_call_id: "fake-plan-1".to_string(),
                    name: "ExitPlanMode".to_string(),
                    args: serde_json::json!({ "plan": "## Plan\n\n1. Read `src/app.ts`\n2. Split the handler\n3. Add a test\n4. Run the suite\n5. Update the README\n6. Check the build\n7. Tidy the imports\n8. Write the commit\n9. Push it\n10. Tell the user" }),
                });
                tokio::time::sleep(chunk_delay()).await;
                send(HarnessEvent::ToolEnd {
                    tool_call_id: "fake-plan-1".to_string(),
                    output: "The plan is ready for review.".to_string(),
                    is_error: false,
                    details: None,
                });
                tokio::time::sleep(chunk_delay()).await;
            }
            if bgjob {
                // omp: a backgrounded bash starts the job, a wait streams its widget, and the
                // wait's own end says how it finished (the reference's "bgjob").
                let command = "npm run test:e2e:fast";
                send(HarnessEvent::ToolStart {
                    tool_call_id: "fake-job-1".to_string(),
                    name: "bash".to_string(),
                    args: serde_json::json!({ "command": command, "i": "Running the e2e suite" }),
                });
                tokio::time::sleep(chunk_delay() * 2).await;
                send(HarnessEvent::ToolEnd {
                    tool_call_id: "fake-job-1".to_string(),
                    output: "Backgrounded as job bg_1; its output is injected into the conversation as a follow-up the moment it finishes.".to_string(),
                    is_error: false,
                    details: Some(serde_json::json!({
                        "async": { "state": "running", "jobId": "bg_1", "type": "bash" },
                        "timeoutSeconds": 600
                    })),
                });
                tokio::time::sleep(chunk_delay() * 2).await;
                let widget = |passed: i64, failed: i64, done: bool| {
                    serde_json::json!({
                        "title": "e2e fast · 12 tests",
                        "stage": if done { format!("{passed} passed, {failed} failed") } else { format!("[chromium] › tests/e2e/tabs.spec.ts:{}:1 › case {}", passed * 10, passed + failed + 1) },
                        "headline": { "text": passed.to_string(), "label": "passed" },
                        "blocks": [
                            {
                                "kind": "meter", "label": "tests done",
                                "value": (passed + failed) as f64 / 12.0,
                                "text": format!("{}/12", passed + failed),
                                "tone": if failed > 0 { "warning" } else { "success" }
                            },
                            {
                                "kind": "stat",
                                "items": [
                                    { "label": "passed", "text": passed.to_string(), "tone": "success" },
                                    { "label": "failed", "text": failed.to_string(), "tone": if failed > 0 { "error" } else { "muted" } }
                                ]
                            },
                            {
                                "kind": "grid", "label": "tests",
                                "items": (0..(passed + failed)).map(|i| serde_json::json!({
                                    "label": (i + 1).to_string(),
                                    "text": if i == 2 && failed > 0 { "✘" } else { "✓" },
                                    "tone": if i == 2 && failed > 0 { "error" } else { "success" }
                                })).collect::<Vec<_>>()
                            }
                        ]
                    })
                };
                let job = |passed: i64, failed: i64, done: bool| {
                    let mut row = serde_json::json!({
                        "id": "bg_1",
                        "type": "bash",
                        "status": if done { "completed" } else { "running" },
                        "label": command,
                        "intent": "Running the e2e suite",
                        "widget": widget(passed, failed, done)
                    });
                    if done {
                        row["durationMs"] = serde_json::json!(4200);
                    }
                    row
                };
                send(HarnessEvent::ToolStart {
                    tool_call_id: "fake-job-2".to_string(),
                    name: "wait".to_string(),
                    args: serde_json::json!({ "i": "Waiting for the suite" }),
                });
                for (passed, failed) in [(1, 0), (2, 0), (3, 1), (6, 1), (9, 1)] {
                    tokio::time::sleep(chunk_delay() * 10).await;
                    send(HarnessEvent::ToolOutput {
                        tool_call_id: "fake-job-2".to_string(),
                        output: format!("waiting on 1 job ({}/12)", passed + failed),
                        details: Some(serde_json::json!({ "op": "wait", "jobs": [job(passed, failed, false)] })),
                    });
                }
                tokio::time::sleep(chunk_delay() * 2).await;
                send(HarnessEvent::ToolEnd {
                    tool_call_id: "fake-job-2".to_string(),
                    output: "Job bg_1 completed".to_string(),
                    is_error: false,
                    details: Some(serde_json::json!({ "op": "wait", "jobs": [job(11, 1, true)] })),
                });
                tokio::time::sleep(chunk_delay() * 2).await;
            }
            if says_tool {
                send(HarnessEvent::ToolStart {
                    tool_call_id: "fake-call-1".to_string(),
                    name: "read".to_string(),
                    args: serde_json::json!({ "path": "README.md" }),
                });
                send(HarnessEvent::ToolOutput {
                    tool_call_id: "fake-call-1".to_string(),
                    output: if big {
                        "x".repeat(200_000)
                    } else {
                        "# Fake README\nhello".to_string()
                    },
                    details: None,
                });
                send(HarnessEvent::ToolEnd {
                    tool_call_id: "fake-call-1".to_string(),
                    output: if big {
                        "x".repeat(200_000)
                    } else {
                        "# Fake README\nhello".to_string()
                    },
                    is_error: false,
                    details: None,
                });
                tokio::time::sleep(chunk_delay()).await;
            }

            if edits && read_only_harness {
                send(HarnessEvent::Notice { level:NoticeLevel::Error,text:"Awui's read-only harness denied that write or exec tool".to_string() });
                send(HarnessEvent::Settled);
                return;
            }
            if edits {
                // A comparison reads the worktree's disk, not the harness's JSON: the edit is real.
                let file = std::path::Path::new(&cwd).join("src").join("app.ts");
                if let Some(dir) = file.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let before = std::fs::read_to_string(&file).ok();
                let text = match before {
                    Some(before) if before.contains("const b = 1;") => before.replace("const b = 1;", "const changed = true;"),
                    other => format!("{}\n// Managed by the fake harness's edit command.\nexport const changed = true;\n", other.unwrap_or_default().trim_end()),
                };
                let _ = std::fs::write(&file, text);
                send(HarnessEvent::ToolStart {
                    tool_call_id: "fake-edit-1".to_string(),
                    name: "edit".to_string(),
                    // The reference fake's own pair (`editScenario`), which the browser suite asserts
                    // on line by line.
                    args: serde_json::json!({
                        "path": "src/app.ts",
                        "oldText": "a",
                        "newText": "b",
                    }),
                });
                tokio::time::sleep(chunk_delay()).await;
                send(HarnessEvent::ToolEnd {
                    tool_call_id: "fake-edit-1".to_string(),
                    output: "Edited src/app.ts (+1 -1)".to_string(),
                    is_error: false,
                    details: None,
                });
                tokio::time::sleep(chunk_delay()).await;
            }
            if showcase {
                for (id, name, args, output, details) in showcase_calls() {
                    if read_only_harness && matches!(name,"bash"|"shell"|"edit"|"write"|"powershell") {
                        send(HarnessEvent::Notice { level:NoticeLevel::Error,text:format!("Awui's read-only harness denied the {name} tool") });
                        continue
                    }
                    send(HarnessEvent::ToolStart {
                        tool_call_id: id.to_string(),
                        name: name.to_string(),
                        args,
                    });
                    tokio::time::sleep(chunk_delay()).await;
                    // Five streamed updates make the test command the turn's slowest call, so
                    // Timing has a step to paint in the warn ink.
                    if id == "show-3" {
                        for line in ["RUN  v1", "RUN  v1 · tool-diff", "RUN  v1 · tool-diff · 2/5", "RUN  v1 · tool-diff · 4/5", "RUN  v1 · tool-diff · 5/5"] {
                            send(HarnessEvent::ToolOutput {
                                tool_call_id: id.to_string(),
                                output: line.to_string(),
                                details: None,
                            });
                            tokio::time::sleep(chunk_delay() * 10).await;
                        }
                    }
                    send(HarnessEvent::ToolEnd {
                        tool_call_id: id.to_string(),
                        output: output.to_string(),
                        is_error: false,
                        details: details.clone(),
                    });
                    tokio::time::sleep(chunk_delay()).await;
                }
            }
            if word(&text, "interleaved") {
                // A reply to the person *between* calls: the client draws it as an interim reply and
                // keeps only the stretches of work around it folded.
                send(HarnessEvent::AssistantStart { model: Some(FAKE_MODEL.to_string()) });
                for chunk in chunks("this is reply block 1", 6) {
                    tokio::time::sleep(chunk_delay()).await;
                    send(HarnessEvent::AssistantDelta { field: DeltaField::Text, delta: chunk });
                }
                send(HarnessEvent::AssistantEnd {
                    text: "this is reply block 1".to_string(),
                    thinking: String::new(),
                    usage: Some(crate::types::StepUsage {
                        input: 1200,
                        output: 5,
                        cache_read: 0,
                        cache_write: 0,
                        cost: Some((1200 + 5 * 5) as f64 / 1_000_000.0),
                    }),
                    error: None,
                });
                tokio::time::sleep(chunk_delay()).await;
                send(HarnessEvent::ToolStart {
                    tool_call_id: "fake-interleaved-1".to_string(),
                    name: "bash".to_string(),
                    args: serde_json::json!({ "command": "sleep 1" }),
                });
                tokio::time::sleep(chunk_delay()).await;
                send(HarnessEvent::ToolEnd {
                    tool_call_id: "fake-interleaved-1".to_string(),
                    output: String::new(),
                    is_error: false,
                    details: None,
                });
                tokio::time::sleep(chunk_delay()).await;
            }
            if word(&text, "sudo") {
                // Hermes's one-string prompt: a masked answer, sent once and not recorded.
                let created_at = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                send(HarnessEvent::Request(crate::types::InteractionRequest {
                    id: "fake-sudo".to_string(),
                    kind: "input".to_string(),
                    title: "Sudo password".to_string(),
                    message: Some("The fake agent wants to run:\n\nsudo du -xh --max-depth=1 /".to_string()),
                    options: None,
                    option_details: None,
                    secret: Some(true),
                    created_at,
                }));
                // The typed value is never repeated back: only that it was taken.
                let Some(answer) = wait_for_answer(&answers, "fake-sudo", generation, &run_gen).await else { return; };
                let typed = answer.get("kind").and_then(serde_json::Value::as_str) == Some("input");
                let reply = if typed { "Password accepted" } else { "Password skipped" };
                send(HarnessEvent::AssistantStart { model: Some(FAKE_MODEL.to_string()) });
                for chunk in chunks(reply, 8) {
                    tokio::time::sleep(chunk_delay()).await;
                    send(HarnessEvent::AssistantDelta { field: DeltaField::Text, delta: chunk });
                }
                send(HarnessEvent::AssistantEnd {
                    text: reply.to_string(),
                    thinking: String::new(),
                    error: None,
                    usage: None,
                });
                send(HarnessEvent::Settled);
                return;
            }
            if word(&text, "quiz") {
                let described = word(&text, "described");
                let created_at = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                let request = if described {
                    crate::types::InteractionRequest {
                        id: "fake-quiz-described".to_string(),
                        kind: "select".to_string(),
                        title: "Settings".to_string(),
                        message: Some("Should the theme and the text size both move into config.yml?".to_string()),
                        options: Some(vec!["Both shared".into(), "Only text size".into(), "Neither".into()]),
                        option_details: Some(vec![
                            "Every device gets the same look.".into(),
                            "The theme stays per device.".into(),
                            "Keep both in each browser.".into(),
                        ]),
                        secret: None,
                        created_at,
                    }
                } else {
                    crate::types::InteractionRequest {
                        id: "fake-quiz".to_string(),
                        kind: "select".to_string(),
                        title: "Move both theme AND text size into config.yml? (1/2)".to_string(),
                        message: None,
                        options: Some(vec![
                            "Both shared (Recommended)".into(),
                            "Only text size shared, theme stays per-device".into(),
                            "Other (type your own)".into(),
                        ]),
                        option_details: None,
                        secret: None,
                        created_at,
                    }
                };
                let id = request.id.clone();
                send(HarnessEvent::Request(request));
                let Some(answer) = wait_for_answer(&answers, &id, generation, &run_gen).await else { return; };
                let chosen = answer
                    .get("value")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("?")
                    .to_string();
                let text_reply = format!("Chose: {chosen}");
                send(HarnessEvent::AssistantStart { model: Some(FAKE_MODEL.to_string()) });
                for chunk in chunks(&text_reply, 8) {
                    tokio::time::sleep(chunk_delay()).await;
                    send(HarnessEvent::AssistantDelta { field: DeltaField::Text, delta: chunk });
                }
                send(HarnessEvent::AssistantEnd {
                    text: text_reply,
                    thinking: String::new(),
                    error: None,
                    usage: None,
                });
                send(HarnessEvent::Settled);
                return;
            }
            if ask {
                let created_at = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                // "ask twice" raises two at once, as the reference's stacked approvals do.
                let tools: Vec<(&str, &str)> = if word(&text, "twice") {
                    vec![("fake-ask-1", "bash"), ("fake-ask-2", "read")]
                } else {
                    vec![("fake-ask-1", "read")]
                };
                // An incapable adapter asks nothing: a real harness that cannot take a request
                // never blocks on its own ask either.
                if interactive {
                    // "ask twice" raises two at once; the run waits for both, as the reference does.
                    for (id, tool) in &tools {
                        send(HarnessEvent::Request(crate::types::InteractionRequest {
                            id: id.to_string(),
                            kind: "confirm".to_string(),
                            title: format!("Allow tool: {tool}"),
                            message: Some(format!("The fake agent wants to {tool} README.md")),
                            options: None,
                            option_details: None,
                            secret: None,
                            created_at,
                        }));
                    }
                    for (id, _) in &tools {
                        let Some(answer) = wait_for_answer(&answers, id, generation, &run_gen).await else { return; };
                        if !approves(&answer) {
                            send(HarnessEvent::Notice {
                                level: NoticeLevel::Warning,
                                text: "Fake tool denied".to_string(),
                            });
                            let text_reply = format!("Denied: {text}");
                            send(HarnessEvent::AssistantStart { model: Some(FAKE_MODEL.to_string()) });
                            for chunk in chunks(&text_reply, 8) {
                                tokio::time::sleep(chunk_delay()).await;
                                send(HarnessEvent::AssistantDelta { field: DeltaField::Text, delta: chunk });
                            }
                            send(HarnessEvent::AssistantEnd {
                                text: text_reply,
                                thinking: String::new(),
                                error: None,
                                usage: None,
                            });
                            send(HarnessEvent::Settled);
                            return;
                        }
                    }
                }
                // Approved: the reference's own read runs too (its read condition matches "ask").
                send(HarnessEvent::ToolStart {
                    tool_call_id: "fake-ask-read".to_string(),
                    name: "read".to_string(),
                    args: serde_json::json!({ "path": "README.md" }),
                });
                tokio::time::sleep(chunk_delay()).await;
                send(HarnessEvent::ToolEnd {
                    tool_call_id: "fake-ask-read".to_string(),
                    output: "# Fake README\nhello".to_string(),
                    is_error: false,
                    details: None,
                });
                tokio::time::sleep(chunk_delay()).await;
            }
            if unsafe_write {
                let refused = refuse_writes || read_only_harness;
                let mut allowed = !refused;
                if allowed && interactive {
                    let id = format!("fake-ask-write-{generation}");
                    send(HarnessEvent::Request(crate::types::InteractionRequest {
                        id: id.clone(),
                        kind: "confirm".to_string(),
                        title: "Allow tool: write".to_string(),
                        message: Some("The fake agent wants to write unsafe-outside.ts".to_string()),
                        options: None,
                        option_details: None,
                        secret: None,
                        created_at: now_millis(),
                    }));
                    let Some(answer) = wait_for_answer(&answers, &id, generation, &run_gen).await else { return; };
                    allowed = approves(&answer);
                }
                let file = std::path::Path::new(&cwd).join("unsafe-outside.ts");
                let (path, output) = if allowed {
                    let _ = std::fs::write(&file, "// Written by the fake harness's unsafe write command.\nexport const outside = true;\n");
                    (file.display().to_string(), format!("Wrote {}", file.display()))
                } else if refused {
                    ("unsafe-outside.ts".to_string(), "This chat only reads: writing unsafe-outside.ts is refused.".to_string())
                } else {
                    ("unsafe-outside.ts".to_string(), "Write denied outside the scope".to_string())
                };
                let call = format!("fake-unsafe-{generation}");
                send(HarnessEvent::ToolStart {
                    tool_call_id: call.clone(),
                    name: "write".to_string(),
                    args: serde_json::json!({ "path": path, "content": "outside" }),
                });
                tokio::time::sleep(chunk_delay()).await;
                send(HarnessEvent::ToolEnd { tool_call_id: call, output, is_error: !allowed, details: None });
                tokio::time::sleep(chunk_delay()).await;
            }
            // A ```mermaid fence in an answer, drawn by Pele in the page. The test suite's own
            // fences, verbatim: `mermaidflow` grows in small chunks (a diagram mid-stream),
            // `mermaidwide` is wider than its card, `mermaidtypes` loads several lazy families,
            // and `mermaidbad` is text Pele rejects once it settles.
            let mermaid = if word(&text, "mermaidflow") {
                Some("Here is the flow:\n\n```mermaid\nflowchart LR\n  A[Start] --> B[Render]\n  B --> C[SVG]\n```\n")
            } else if word(&text, "mermaidwide") {
                Some("A wide flow:\n\n```mermaid\nflowchart LR\n  A[One] --> B[Two] --> C[Three] --> D[Four]\n  D --> E[Five] --> F[Six] --> G[Seven] --> H[Eight]\n  H --> I[Nine] --> J[Ten] --> K[Eleven] --> L[Twelve]\n```\n")
            } else if word(&text, "mermaidtypes") {
                Some("Four diagram kinds:\n\n```mermaid\nsequenceDiagram\n  Alice->>Bob: Hello\n  Bob-->>Alice: Reply\n```\n\n```mermaid\nstateDiagram-v2\n  [*] --> Idle\n  Idle --> Done\n```\n\n```mermaid\nclassDiagram\n  class Agent\n  Agent : +run()\n```\n\n```mermaid\npie title Jobs\n  \"Done\": 8\n  \"Open\": 2\n```\n")
            } else if word(&text, "mermaidbad") {
                Some("A diagram that will not draw:\n\n```mermaid\nflowchart LR\n  A]broken[ --> B[Render]\n```\n")
            } else {
                None
            };
            if let Some(body) = mermaid {
                send(HarnessEvent::AssistantStart { model: Some(model_name.clone()) });
                // Small pieces, so the fence is still growing when the page first draws it.
                for chunk in chunks(body, 3) {
                    tokio::time::sleep(chunk_delay()).await;
                    send(HarnessEvent::AssistantDelta {
                        field: DeltaField::Text,
                        delta: chunk,
                    });
                }
                send(HarnessEvent::AssistantEnd {
                    text: body.to_string(),
                    thinking: String::new(),
                    error: None,
                    usage: None,
                });
                send(HarnessEvent::Settled);
                return;
            }
            // The tool-card suite's own scripts: a run long enough to fold, a failed command,
            // forty lines of output, a picture result, and two kinds of thought at the card's
            // edges.
            if word(&text, "manycalls") {
                for n in 1..=12 {
                    send(HarnessEvent::ToolStart {
                        tool_call_id: format!("fake-part-{n}"),
                        name: "read".to_string(),
                        args: serde_json::json!({ "path": format!("src/part-{n}.ts") }),
                    });
                    tokio::time::sleep(chunk_delay()).await;
                    send(HarnessEvent::ToolEnd {
                        tool_call_id: format!("fake-part-{n}"),
                        output: format!("// part {n}"),
                        is_error: false,
                        details: None,
                    });
                    tokio::time::sleep(chunk_delay()).await;
                }
            }
            if word(&text, "oddresult") {
                send(HarnessEvent::ToolStart { tool_call_id: "fake-odd-1".to_string(), name: "bash".to_string(), args: serde_json::json!({ "command": "./verify.sh" }) });
                tokio::time::sleep(chunk_delay()).await;
                send(HarnessEvent::ToolEnd {
                    tool_call_id: "fake-odd-1".to_string(),
                    output: "suite smoke\n3 scenarios ok, 1 broken\nbroken: checkout pays with a card".to_string(),
                    is_error: true,
                    details: Some(serde_json::json!({ "exit": 1 })),
                });
                tokio::time::sleep(chunk_delay()).await;
            }
            if word(&text, "toolfail") {
                send(HarnessEvent::ToolStart {
                    tool_call_id: "fake-fail-1".to_string(),
                    name: "bash".to_string(),
                    args: serde_json::json!({ "command": "npm run e2e" }),
                });
                tokio::time::sleep(chunk_delay()).await;
                send(HarnessEvent::ToolEnd {
                    tool_call_id: "fake-fail-1".to_string(),
                    output: "Error: port 4791 is already in use\n    at Server.setupListenHandle".to_string(),
                    is_error: true,
                    details: Some(serde_json::json!({ "exit": 1 })),
                });
                tokio::time::sleep(chunk_delay()).await;
            }
            if word(&text, "longlog") {
                let output = (1..=40)
                    .map(|n| format!("build step {n} done"))
                    .collect::<Vec<_>>()
                    .join("\n");
                send(HarnessEvent::ToolStart {
                    tool_call_id: "fake-long-1".to_string(),
                    name: "bash".to_string(),
                    args: serde_json::json!({ "command": "npm run build" }),
                });
                tokio::time::sleep(chunk_delay()).await;
                send(HarnessEvent::ToolEnd {
                    tool_call_id: "fake-long-1".to_string(),
                    output,
                    is_error: false,
                    details: Some(serde_json::json!({ "exit": 0 })),
                });
                tokio::time::sleep(chunk_delay()).await;
            }
            if word(&text, "imagecall") {
                // A read of a picture: the text line a harness prints, and the image block itself.
                send(HarnessEvent::ToolStart {
                    tool_call_id: "fake-image-1".to_string(),
                    name: "read".to_string(),
                    args: serde_json::json!({ "path": "docs/screenshots/usage.png" }),
                });
                tokio::time::sleep(chunk_delay()).await;
                send(HarnessEvent::ToolImages {
                    tool_call_id: "fake-image-1".to_string(),
                    images: vec![crate::types::InlineImage {
                        mime_type: "image/png".to_string(),
                        data: FAKE_PICTURE.to_string(),
                    }],
                });
                tokio::time::sleep(chunk_delay()).await;
                send(HarnessEvent::ToolEnd {
                    tool_call_id: "fake-image-1".to_string(),
                    output: "Read image file [image/png]".to_string(),
                    is_error: false,
                    details: None,
                });
                tokio::time::sleep(chunk_delay()).await;
            }
            if word(&text, "tailthought") {
                // A call, then a thought as the run's last word: the card's tail is a thought.
                send(HarnessEvent::ToolStart {
                    tool_call_id: "fake-tail-thought".to_string(),
                    name: "bash".to_string(),
                    args: serde_json::json!({ "command": "git push" }),
                });
                tokio::time::sleep(chunk_delay()).await;
                send(HarnessEvent::ToolEnd {
                    tool_call_id: "fake-tail-thought".to_string(),
                    output: "To github.com:drishal/awui\n   a1b2c3..d4e5f6  test -> test".to_string(),
                    is_error: false,
                    details: None,
                });
                tokio::time::sleep(chunk_delay()).await;
                let thought = "Pushed successfully. Summarize briefly.";
                think(&send, thought, 1).await;
                tokio::time::sleep(chunk_delay() * 4).await;
            }
            if word(&text, "labeledthought") {
                // One labelled fence and one without: the header band names a language only
                // when the fence has one.
                let calls = [
                    ("ls -l /sys/class/sound/card0", "card0 -> ../../devices/usb5/5-1.1/5-1.1:1.1/sound/card0"),
                    ("udevadm info /sys/class/sound/card0", "E: ID_MODEL=ACCENTUM_Plus"),
                ];
                for (n, (command, output)) in calls.iter().enumerate() {
                    send(HarnessEvent::ToolStart {
                        tool_call_id: format!("fake-labeled-{n}"),
                        name: "bash".to_string(),
                        args: serde_json::json!({ "command": command }),
                    });
                    tokio::time::sleep(chunk_delay()).await;
                    send(HarnessEvent::ToolEnd {
                        tool_call_id: format!("fake-labeled-{n}"),
                        output: output.to_string(),
                        is_error: false,
                        details: None,
                    });
                    tokio::time::sleep(chunk_delay()).await;
                    if n == 0 {
                        think(&send, FENCED_THOUGHT, 1).await;
                        tokio::time::sleep(chunk_delay()).await;
                    }
                }
            }
            if word(&text, "e2eprogress") {
                // Playwright's line reporter: the total first, then each test as it starts,
                // with the failure numbered as it lands.
                let mut lines: Vec<String> = vec!["Running 8 tests using 1 worker".to_string(), String::new()];
                let mut updates: Vec<String> = Vec::new();
                for n in 1..=8 {
                    lines.push(format!("[{n}/8] [chromium] › tests/e2e/tabs.spec.ts:{}:1 › case {n}", n * 10));
                    if n == 4 {
                        lines.push("  1) [chromium] › tests/e2e/tabs.spec.ts:30:1 › case 3 ─────".to_string());
                    }
                    updates.push(lines.join("\n"));
                }
                send(HarnessEvent::ToolStart {
                    tool_call_id: "fake-e2e-progress".to_string(),
                    name: "bash".to_string(),
                    args: serde_json::json!({ "command": "npx playwright test tests/e2e/tabs.spec.ts" }),
                });
                for update in &updates {
                    tokio::time::sleep(chunk_delay() * 10).await;
                    send(HarnessEvent::ToolOutput {
                        tool_call_id: "fake-e2e-progress".to_string(),
                        output: update.clone(),
                        details: None,
                    });
                }
                tokio::time::sleep(chunk_delay()).await;
                send(HarnessEvent::ToolEnd {
                    tool_call_id: "fake-e2e-progress".to_string(),
                    output: format!("{}\n\n  1 failed\n  7 passed (12.0s)", lines.join("\n")),
                    is_error: false,
                    details: None,
                });
                tokio::time::sleep(chunk_delay()).await;
            }
            if word(&text, "buildprogress") {
                // Cargo's bar redrawn with carriage returns, as a terminal shows it, then a Bun
                // run, which never says its total.
                let crates = ["libc", "regex", "serde", "tokio", "awui-view", "awui-serve"];
                let bars: Vec<String> = crates
                    .iter()
                    .enumerate()
                    .map(|(i, name)| {
                        format!("   Compiling {name} v1.0.0\n    Building [{}>{}] {}/7: {name}", "=".repeat(i * 4), " ".repeat(24 - i * 4), i + 1)
                    })
                    .collect();
                let lines: Vec<String> =
                    (0..7).map(|i| format!("({}) case {} [1.20ms]", if i == 3 { "fail" } else { "pass" }, i + 1)).collect();
                let runs = [
                    ("fake-build-progress", "cargo build", &bars, "\r", "\r    Finished `dev` profile [unoptimized + debuginfo] target(s) in 4.20s"),
                    ("fake-bun-progress", "bun test", &lines, "\n", "\n\n 6 pass\n 1 fail"),
                ];
                for (id, command, parts, join, end) in runs {
                    send(HarnessEvent::ToolStart {
                        tool_call_id: id.to_string(),
                        name: "bash".to_string(),
                        args: serde_json::json!({ "command": command }),
                    });
                    for n in 1..=parts.len() {
                        tokio::time::sleep(chunk_delay() * 10).await;
                        send(HarnessEvent::ToolOutput { tool_call_id: id.to_string(), output: parts[..n].join(join), details: None });
                    }
                    tokio::time::sleep(chunk_delay()).await;
                    send(HarnessEvent::ToolEnd {
                        tool_call_id: id.to_string(),
                        output: format!("{}{end}", parts.join(join)),
                        is_error: false,
                        details: None,
                    });
                    tokio::time::sleep(chunk_delay()).await;
                }
            }
            if word(&text, "contended") {
                // pi's refusal while a run is going, verbatim: the run is not recorded.
                let message = "Agent is already processing. Specify streamingBehavior ('steer' or 'followUp') to queue the message.";
                send(HarnessEvent::Rejected { message: message.to_string() });
                send(HarnessEvent::Notice {
                    level: NoticeLevel::Error,
                    text: format!("Prompt rejected: {message}"),
                });
                send(HarnessEvent::Settled);
                return;
            }
            if subagents {
                // "long" keeps each agent running four times as long, for a test that looks while it runs.
                let stage = if word(&text, "long") { 48 } else { 12 };
                let args = serde_json::json!({
                    "tasks": [
                        { "agent": "scout", "task": "Find where the server starts listening.\n\nReport the file and line." },
                        { "agent": "worker", "task": "Summarize the startup path in two sentences." }
                    ]
                });
                send(HarnessEvent::ToolStart {
                    tool_call_id: "fake-subagents".to_string(),
                    name: "subagent".to_string(),
                    args: args.clone(),
                });
                tokio::time::sleep(chunk_delay() * 2).await;
                // Whichever agent is running shows an activity line; the other says nothing yet.
                let progress = |first: &str, second: &str| {
                    serde_json::json!({
                        "mode": "parallel",
                        "progress": [
                            { "index": 0, "agent": "scout", "status": first, "task": "[prompt redacted]", "recentTools": [{ "tool": "bash", "args": "rg -n listen src" }], "toolCount": 1, "tokens": 1800, "durationMs": 1200 },
                            { "index": 1, "agent": "worker", "status": second, "task": "[prompt redacted]", "recentTools": if second == "running" { serde_json::json!([{ "tool": "bash", "args": "sed -n 1,40p src/server.ts" }]) } else { serde_json::json!([]) }, "toolCount": if second == "running" { 1 } else { 0 }, "tokens": 0, "durationMs": 0 }
                        ]
                    })
                };
                send(HarnessEvent::ToolOutput {
                    tool_call_id: "fake-subagents".to_string(),
                    output: "(running...)".to_string(),
                    details: Some(progress("running", "pending")),
                });
                tokio::time::sleep(chunk_delay() * stage).await;
                send(HarnessEvent::ToolOutput {
                    tool_call_id: "fake-subagents".to_string(),
                    output: "(running...)".to_string(),
                    details: Some(progress("completed", "running")),
                });
                tokio::time::sleep(chunk_delay() * stage).await;
                let answers = [
                    "`src/server.ts:13` calls `listen(port, host)`.",
                    "The server reads its config, then listens on the configured host and port.",
                ];
                // Each run's transcript, written where the reference writes it: inside the
                // workspace, so it goes when the workspace does.
                let transcripts: Vec<String> = answers
                    .iter()
                    .enumerate()
                    .map(|(i, answer)| {
                        let tool = if i == 0 { "rg -n listen src" } else { "sed -n 1,40p src/server.ts" };
                        let dir = std::path::Path::new(&cwd).join(".awui-fake-subagents");
                        let _ = std::fs::create_dir_all(&dir);
                        let file = dir.join(format!("fake-subagents_{i}_transcript.jsonl"));
                        let agent = if i == 0 { "scout" } else { "worker" };
                        let ts = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_millis() as u64)
                            .unwrap_or(0);
                        let record = |message: serde_json::Value| {
                            serde_json::json!({
                                "version": 1,
                                "recordType": "message",
                                "agent": agent,
                                "childIndex": i,
                                "ts": ts,
                                "message": message,
                            })
                            .to_string()
                        };
                        let lines = [
                            record(serde_json::json!({ "role": "user", "content": [{ "type": "text", "text": format!("Task: {}", if i == 0 { "Find where the server starts listening.\n\nReport the file and line." } else { "Summarize the startup path in two sentences." }) }] })),
                            record(serde_json::json!({ "role": "assistant", "content": [
                                { "type": "thinking", "thinking": "Looking around first." },
                                { "type": "toolCall", "id": format!("c{i}"), "name": "bash", "arguments": { "command": tool } }
                            ] })),
                            record(serde_json::json!({ "role": "toolResult", "toolCallId": format!("c{i}"), "toolName": "bash", "content": [{ "type": "text", "text": "src/server.ts:13:listen(port, host);" }], "isError": false })),
                            record(serde_json::json!({ "role": "assistant", "content": [{ "type": "text", "text": answer }] })),
                        ];
                        let _ = std::fs::write(&file, lines.join("\n"));
                        file.to_string_lossy().to_string()
                    })
                    .collect();
                let results: Vec<serde_json::Value> = answers
                    .iter()
                    .enumerate()
                    .map(|(i, answer)| {
                        serde_json::json!({
                            "index": i,
                            "agent": if i == 0 { "scout" } else { "worker" },
                            "task": "[prompt redacted]",
                            "exitCode": 0,
                            "model": FAKE_MODEL,
                            "finalOutput": answer,
                            "usage": { "input": 2100, "output": 240, "cacheRead": 0, "cacheWrite": 0, "cost": 0.0012, "turns": 2 },
                            "toolCalls": [{ "text": if i == 0 { "$ rg -n listen src" } else { "$ sed -n 1,40p src/server.ts" }, "expandedText": if i == 0 { "$ rg -n listen src" } else { "$ sed -n 1,40p src/server.ts" } }],
                            "transcriptPath": transcripts.get(i)
                        })
                    })
                    .collect();
                let output = answers.join("\n\n");
                send(HarnessEvent::ToolEnd {
                    tool_call_id: "fake-subagents".to_string(),
                    output: output.clone(),
                    is_error: false,
                    details: Some(serde_json::json!({ "mode": "parallel", "results": results })),
                });
                tokio::time::sleep(chunk_delay()).await;
            }
            if eval_agents {
                let id = "fake-eval".to_string();
                send(HarnessEvent::ToolStart {
                    tool_call_id: id.clone(),
                    name: "eval".to_string(),
                    args: serde_json::json!({ "language": "py", "code": EVAL_AGENTS_CODE, "title": "probe-one / probe-two" }),
                });
                tokio::time::sleep(chunk_delay() * 2).await;
                // The first wait is long enough for a person (or a test) to open the island while both still run.
                for (statuses, beats) in [(["running", "running"], 60), (["completed", "running"], 12)] {
                    send(HarnessEvent::ToolOutput { tool_call_id: id.clone(), output: String::new(), details: Some(eval_agents_details(statuses, "")) });
                    tokio::time::sleep(chunk_delay() * beats).await;
                }
                let output = "[\"ONE\",\"TWO\"]";
                send(HarnessEvent::ToolEnd {
                    tool_call_id: id,
                    output: output.to_string(),
                    is_error: false,
                    details: Some(eval_agents_details(["completed", "completed"], output)),
                });
                tokio::time::sleep(chunk_delay()).await;
            }
            if recall {
                send(HarnessEvent::ExtensionMessage {
                    level: NoticeLevel::Info,
                    title: "Memory".to_string(),
                    text: "Your memory book: notes about the user.".to_string(),
                    // Markdown, as pi-book's recall is: the bullet renders as a list item.
                    detail: "Your memory book: notes about the user.\n\n- prefers tabs over spaces".to_string(),
                    markdown: true,
                });
                tokio::time::sleep(chunk_delay()).await;
            }
            if testrun {
                // The reference fake's own text, verbatim, so a facts parser is exercised by the
                // same summary the browser suite reads.
                let output = " RUN  v5.0.3 /work\n\n \u{276f} tests/unit/sum.test.ts (2 tests | 1 failed) 10ms\n   \u{00d7} keeps the order of two lists 7ms\n\n FAIL  tests/unit/sum.test.ts > keeps the order of two lists\nAssertionError: expected [ 1, 2 ] to deeply equal [ 2, 1 ]\n\n Test Files  1 failed (1)\n      Tests  1 failed | 1 passed (2)\n   Duration  220ms";
                send(HarnessEvent::ToolStart {
                    tool_call_id: "fake-test-1".to_string(),
                    name: "bash".to_string(),
                    args: serde_json::json!({ "command": "npm test" }),
                });
                tokio::time::sleep(chunk_delay()).await;
                send(HarnessEvent::ToolEnd {
                    tool_call_id: "fake-test-1".to_string(),
                    output: output.to_string(),
                    is_error: false,
                    details: None,
                });
                tokio::time::sleep(chunk_delay()).await;
            }
            if widethought {
                // The reference fake's order: a call, the narration between the calls, then the second call.
                // The thinking streams in chunks, so the row reads itself out as it arrives.
                let calls = [
                    ("ls -l /sys/class/sound/card0", "card0 -> ../../devices/usb5/5-1.1/5-1.1:1.1/sound/card0"),
                    ("udevadm info /sys/class/sound/card0", "E: ID_MODEL=ACCENTUM_Plus"),
                ];
                for (n, (command, output)) in calls.iter().enumerate() {
                    send(HarnessEvent::ToolStart {
                        tool_call_id: format!("fake-wide-{n}"),
                        name: "bash".to_string(),
                        args: serde_json::json!({ "command": command }),
                    });
                    tokio::time::sleep(chunk_delay()).await;
                    send(HarnessEvent::ToolEnd {
                        tool_call_id: format!("fake-wide-{n}"),
                        output: output.to_string(),
                        is_error: false,
                        details: None,
                    });
                    tokio::time::sleep(chunk_delay()).await;
                    if n == 0 {
                        // A code line far wider than the column, between the two calls.
                        think(&send, WIDE_THOUGHT, 1).await;
                        tokio::time::sleep(chunk_delay()).await;
                    }
                }
            }
            if word(&text, "midcompact") {
                // A compaction inside a run: live, then the run carries on. The status returns
                // to running, as pi's does when it compacts and continues.
                send(HarnessEvent::Compacting { active: true });
                tokio::time::sleep(chunk_delay() * 60).await;
                store_compaction(record_answer.as_ref(), &session_answer);
                send(HarnessEvent::Compacting { active: false });
                send(HarnessEvent::Notice {
                    level: NoticeLevel::Info,
                    text: "Compacted conversation automatically".to_string(),
                });
                tokio::time::sleep(chunk_delay() * 60).await;
            }
            if ticking {
                let lines: Vec<String> = (1..=6)
                    .map(|n| format!(" \u{2713} tests/unit/step-{n}.test.ts"))
                    .collect();
                let mut so_far = String::new();
                send(HarnessEvent::ToolStart {
                    tool_call_id: "fake-tick-1".to_string(),
                    name: "bash".to_string(),
                    args: serde_json::json!({ "command": "npm test" }),
                });
                tokio::time::sleep(chunk_delay() * 2).await;
                for line in &lines {
                    so_far.push_str(line);
                    so_far.push('\n');
                    send(HarnessEvent::ToolUpdate {
                        tool_call_id: "fake-tick-1".to_string(),
                        output: format!("{line}\n"),
                        details: None,
                    });
                    tokio::time::sleep(chunk_delay() * 10).await;
                }
                let final_output = format!("{so_far}\n Tests  6 passed (6)");
                send(HarnessEvent::ToolEnd {
                    tool_call_id: "fake-tick-1".to_string(),
                    output: final_output,
                    is_error: false,
                    details: None,
                });
                tokio::time::sleep(chunk_delay()).await;
            }
            if toolchain {
                for (id, name, args, output) in [
                    (
                        "fake-chain-1",
                        "web_fetch",
                        serde_json::json!({ "url": "https://example.com/docs" }),
                        "Documentation",
                    ),
                    (
                        "fake-chain-2",
                        "grep",
                        serde_json::json!({ "pattern": "toolStyle", "path": "src/web" }),
                        "src/web/styles/tool-card.css",
                    ),
                    (
                        "fake-chain-3",
                        "read",
                        serde_json::json!({ "path": "src/web/styles/tool-card.css" }),
                        "Cards finish on their rows.",
                    ),
                ] {
                    send(HarnessEvent::ToolStart {
                        tool_call_id: id.to_string(),
                        name: name.to_string(),
                        args,
                    });
                    tokio::time::sleep(chunk_delay()).await;
                    send(HarnessEvent::ToolEnd {
                        tool_call_id: id.to_string(),
                        output: output.to_string(),
                        is_error: false,
                        details: None,
                    });
                    tokio::time::sleep(chunk_delay()).await;
                }
                // The reference's own three-second hold, so a test can measure the tail of a live card.
                tokio::time::sleep(chunk_delay() * 100).await;
            }
            if word(&text, "slowthought") {
                // A thought read out slowly, then a command: the row is open while it streams
                // and folds once the call starts. The bold word stays in the summary preview.
                let thought = "Looking for the card's **model**, then its driver, before running the command.";
                // Read out slowly: each piece is a longer beat, so a test can watch the thought unfold before the call
                // folds it away.
                think(&send, thought, 8).await;
                tokio::time::sleep(chunk_delay()).await;
                send(HarnessEvent::ToolStart {
                    tool_call_id: "fake-slow-thought-1".to_string(),
                    name: "bash".to_string(),
                    args: serde_json::json!({ "command": "npm run check" }),
                });
                tokio::time::sleep(chunk_delay()).await;
                send(HarnessEvent::ToolEnd {
                    tool_call_id: "fake-slow-thought-1".to_string(),
                    output: "ok".to_string(),
                    is_error: false,
                    details: None,
                });
                tokio::time::sleep(chunk_delay()).await;
            }
            if word(&text, "workreply") {
                // Work, a reply to the person, then work again: the stretch above the reply folds
                // as the reply lands, and the second command prints a line at a time.
                for (id, name, args, output) in [
                    ("fake-work-1", "bash", serde_json::json!({ "command": "npm run build" }), "built"),
                    ("fake-work-2", "read", serde_json::json!({ "path": "dist/index.js" }), "// built"),
                ] {
                    send(HarnessEvent::ToolStart { tool_call_id: id.to_string(), name: name.to_string(), args });
                    tokio::time::sleep(chunk_delay()).await;
                    send(HarnessEvent::ToolEnd {
                        tool_call_id: id.to_string(),
                        output: output.to_string(),
                        is_error: false,
                        details: None,
                    });
                    tokio::time::sleep(chunk_delay()).await;
                }
                let reply = "The build is fine; now the tests.";
                send(HarnessEvent::AssistantStart { model: Some(FAKE_MODEL.to_string()) });
                for chunk in chunks(reply, 4) {
                    tokio::time::sleep(chunk_delay()).await;
                    send(HarnessEvent::AssistantDelta {
                        field: DeltaField::Text,
                        delta: chunk,
                    });
                }
                send(HarnessEvent::AssistantEnd {
                    text: reply.to_string(),
                    thinking: String::new(),
                    error: None,
                    usage: None,
                });
                tokio::time::sleep(chunk_delay()).await;
                let lines: Vec<String> = (1..=6).map(|n| format!(" \u{2713} tests/unit/case-{n}.test.ts")).collect();
                send(HarnessEvent::ToolStart {
                    tool_call_id: "fake-work-3".to_string(),
                    name: "bash".to_string(),
                    args: serde_json::json!({ "command": "npm test" }),
                });
                let mut so_far = String::new();
                for line in &lines {
                    tokio::time::sleep(chunk_delay()).await;
                    so_far.push_str(line);
                    so_far.push('\n');
                    send(HarnessEvent::ToolOutput {
                        tool_call_id: "fake-work-3".to_string(),
                        output: so_far.clone(),
                        details: None,
                    });
                }
                send(HarnessEvent::ToolEnd {
                    tool_call_id: "fake-work-3".to_string(),
                    output: so_far,
                    is_error: false,
                    details: None,
                });
                tokio::time::sleep(chunk_delay()).await;
                send(HarnessEvent::ToolStart {
                    tool_call_id: "fake-work-4".to_string(),
                    name: "read".to_string(),
                    args: serde_json::json!({ "path": "test-results/last.txt" }),
                });
                tokio::time::sleep(chunk_delay()).await;
                send(HarnessEvent::ToolEnd {
                    tool_call_id: "fake-work-4".to_string(),
                    output: "all good".to_string(),
                    is_error: false,
                    details: None,
                });
                tokio::time::sleep(chunk_delay()).await;
            }
            if word(&text, "jobend") {
                call(&send,"jobend-1","bash",serde_json::json!({"command":"sleep 40; tail build.log"}),"one\ntwo",false,None).await;
                send(HarnessEvent::Notice {level:NoticeLevel::Info,text:r#"Background command "Nix build of 30 chained test steps" completed (exit code 0)"#.into()});
                call(&send,"jobend-2","bash",serde_json::json!({"command":"grep -n error build.log"}),"none",false,None).await;
                send(HarnessEvent::Notice {level:NoticeLevel::Info,text:r#"Background command "Lint" failed with exit code 2"#.into()});
                send(HarnessEvent::Notice {level:NoticeLevel::Warning,text:"Retrying the API call (attempt 1/3)".into()});
                call(&send,"jobend-3","read",serde_json::json!({"path":"build.log"}),"ok",false,None).await;
            }
            if word(&text, "noticefold") {
                // Work, a reply, an extension's notice, then a second reply: the notice's
                // stretch holds no tool, so it draws inline rather than as an empty fold card.
                send(HarnessEvent::ToolStart {
                    tool_call_id: "fake-notice-1".to_string(),
                    name: "bash".to_string(),
                    args: serde_json::json!({ "command": "sleep 1" }),
                });
                tokio::time::sleep(chunk_delay()).await;
                send(HarnessEvent::ToolEnd {
                    tool_call_id: "fake-notice-1".to_string(),
                    output: String::new(),
                    is_error: false,
                    details: None,
                });
                tokio::time::sleep(chunk_delay()).await;
                for (part, text) in [("First reply, then the notice.", true), ("Second reply, after the notice.", false)] {
                    send(HarnessEvent::AssistantStart { model: Some(FAKE_MODEL.to_string()) });
                    for chunk in chunks(part, 8) {
                        tokio::time::sleep(chunk_delay()).await;
                        send(HarnessEvent::AssistantDelta { field: DeltaField::Text, delta: chunk });
                    }
                    send(HarnessEvent::AssistantEnd {
                        text: part.to_string(),
                        thinking: String::new(),
                        error: None,
                        usage: None,
                    });
                    tokio::time::sleep(chunk_delay()).await;
                    if text {
                        send(HarnessEvent::ExtensionMessage {
                            level: NoticeLevel::Info,
                            title: "Kendex background tasks:event".to_string(),
                            text: "Background task bg-1 finished.".to_string(),
                            detail: "Background task bg-1 finished.\nCommand: npm run e2e".to_string(),
                            markdown: false,
                        });
                        tokio::time::sleep(chunk_delay()).await;
                    }
                }
            }
            if word(&text, "afterreply") {
                // The answer, then a call after it: the work keeps its place below the reply.
                let answer = "The answer comes first.\n\nThen the agent keeps working.";
                send(HarnessEvent::AssistantStart { model: Some(FAKE_MODEL.to_string()) });
                for chunk in chunks(answer, 8) {
                    tokio::time::sleep(chunk_delay()).await;
                    send(HarnessEvent::AssistantDelta { field: DeltaField::Text, delta: chunk });
                }
                send(HarnessEvent::AssistantEnd {
                    text: answer.to_string(),
                    thinking: String::new(),
                    error: None,
                    usage: None,
                });
                tokio::time::sleep(chunk_delay()).await;
                send(HarnessEvent::ToolStart {
                    tool_call_id: "fake-after-1".to_string(),
                    name: "bash".to_string(),
                    args: serde_json::json!({ "command": "npm run lint" }),
                });
                tokio::time::sleep(chunk_delay()).await;
                send(HarnessEvent::ToolEnd {
                    tool_call_id: "fake-after-1".to_string(),
                    output: "clean".to_string(),
                    is_error: false,
                    details: None,
                });
                tokio::time::sleep(chunk_delay()).await;
                send(HarnessEvent::Settled);
                return;
            }
            if desktop {
                let file = std::env::temp_dir().join("awui-fake-desktop").join("pi-report.md");
                let _ = std::fs::create_dir_all(file.parent().unwrap_or(std::path::Path::new(".")));
                let _ = std::fs::write(&file, "# Report\n\n- a line\n");
                send(HarnessEvent::ToolStart {
                    tool_call_id: "fake-desktop-1".to_string(),
                    name: "write".to_string(),
                    args: serde_json::json!({ "path": file.to_string_lossy(), "content": "# Report\n\n- a line\n" }),
                });
                tokio::time::sleep(chunk_delay()).await;
                send(HarnessEvent::ToolEnd {
                    tool_call_id: "fake-desktop-1".to_string(),
                    output: format!("Wrote {}", file.to_string_lossy()),
                    is_error: false,
                    details: None,
                });
                tokio::time::sleep(chunk_delay()).await;
            }
            if word(&text, "codethought") {
                // A thought whose first line carries inline code, so the folded preview's chips
                // match the opened body's.
                for (command, output) in [("grep -c '= {' flake.nix", "26"), ("nix eval .#inputs --apply builtins.length", "27")] {
                    send(HarnessEvent::ToolStart {
                        tool_call_id: format!("fake-code-{}", command.len()),
                        name: "bash".to_string(),
                        args: serde_json::json!({ "command": command }),
                    });
                    tokio::time::sleep(chunk_delay()).await;
                    send(HarnessEvent::ToolEnd {
                        tool_call_id: format!("fake-code-{}", command.len()),
                        output: output.to_string(),
                        is_error: false,
                        details: None,
                    });
                    tokio::time::sleep(chunk_delay()).await;
                    if command.starts_with("grep") {
                        let thought = "`nixpkgs-master.url = ...` is a one-liner — my grep for `= {` missed it. So total = 26 + 1 = 27.\n\nLet me verify with a count.";
                        think(&send, thought, 1).await;
                        tokio::time::sleep(chunk_delay()).await;
                    }
                }
            }
            if word(&text, "moaref") {
                send(HarnessEvent::ExtensionStatus {
                    key: "fake:status".to_string(),
                    text: Some("MoA · 1/2 references done".to_string()),
                });
                send(HarnessEvent::ExtensionMessage {
                    level: NoticeLevel::Info,
                    title: "MoA · opencode-go:glm-5.3-flash (1/2)".to_string(),
                    text: "MoA reference advice from opencode-go:glm-5.3-flash".to_string(),
                    detail: "## Advice one\n\nUse `cache` for repeats.".to_string(),
                    markdown: true,
                });
                send(HarnessEvent::ExtensionMessage {
                    level: NoticeLevel::Info,
                    title: "MoA · opencode-go:deepseek-v4.1-flash (2/2)".to_string(),
                    text: "MoA reference advice from opencode-go:deepseek-v4.1-flash".to_string(),
                    detail: "- fast\n- cheap".to_string(),
                    markdown: true,
                });
                send(HarnessEvent::ExtensionStatus {
                    key: "fake:status".to_string(),
                    text: None,
                });
            }
            if word(&text, "skillcall") {
                let output = "<skill_content name=\"dsh-doc\">\nInstructions\n</skill_content>";
                call(&send, "fake-skill-1", "skill", serde_json::json!({ "name": "dsh-doc" }), output, false, None).await;
            }
            if word(&text, "orphanshell") {
                // A backgrounded shell whose result never arrives: the run settles with a `running` job on the file.
                let details = serde_json::json!({ "async": { "state": "running", "jobId": "bg_1", "type": "bash" } });
                call(&send, "fake-orphan-1", "bash", serde_json::json!({ "command": "sleep 30", "i": "Sleeping" }), "Backgrounded as job bg_1", false, Some(details)).await;
            }
            if word(&text, "todoflip") {
                // A running conversation reports the same task going from active to completed.
                let status = if word(&text, "finish") { "completed" } else { "in_progress" };
                if let Ok(mut held) = todos.lock() {
                    *held = vec![TodoItem { text: "Complete the live task".to_string(), status: status.to_string(), phase: None }];
                }
                send(HarnessEvent::TodosChanged);
            }
            if word(&text, "todolist") {
                let last = if word(&text, "finished") { "completed" } else if word(&text, "tail") { "in_progress" } else { "pending" };
                let moved = if last == "pending" { 2 } else { 3 };
                let moved_status = if last == "pending" { "in_progress" } else { last };
                let tasks = serde_json::json!([
                    { "id": 1, "subject": "Read the tool card", "status": "completed" },
                    { "id": 2, "subject": "Draw the reason inline", "status": if last == "pending" { "in_progress" } else { "completed" } },
                    { "id": 3, "subject": "Run the suite", "status": last }
                ]);
                if let Ok(mut held) = todos.lock() {
                    *held = tasks.as_array().map(|list| list.iter().filter_map(|task| {
                        Some(TodoItem {
                            text: task.get("subject")?.as_str()?.to_string(),
                            status: task.get("status")?.as_str()?.to_string(),
                            phase: None,
                        })
                    }).collect()).unwrap_or_default();
                }
                send(HarnessEvent::ToolStart {
                    tool_call_id: "fake-todolist-1".to_string(),
                    name: "todo".to_string(),
                    args: serde_json::json!({ "action": "update", "id": moved, "status": moved_status }),
                });
                tokio::time::sleep(chunk_delay()).await;
                send(HarnessEvent::ToolEnd {
                    tool_call_id: "fake-todolist-1".to_string(),
                    output: format!("Updated #{moved} (pending → {moved_status})"),
                    is_error: false,
                    details: Some(serde_json::json!({ "action": "update", "params": { "action": "update", "id": moved, "status": moved_status }, "tasks": tasks, "nextId": 4 })),
                });
                tokio::time::sleep(chunk_delay()).await;
            }
            // A delayed report contains the word delegate, but is not another command.
            if !text.trim_start().starts_with("[awui delegate ") && word(&text, "delegate") {
                let asked = match orch.as_ref().filter(|_| !word(&text, "computer")) {
                    Some(endpoint) => delegate(&send, endpoint, &text).await,
                    None => false,
                };
                if !asked {
                    // No server to ask (or the task is for another computer): the chat starts the child itself.
                    let title = if word(&text,"computer") {format!("{text} folder:{cwd}")} else {"Fake delegated task".into()};
                    let brief = if word(&text, "slow") { "slow work on the parser" } else { "Reply with the word child." };
                    send(HarnessEvent::Delegate { title, brief: brief.to_string() });
                    send(HarnessEvent::Settled);
                    return;
                }
                if run_gen.load(std::sync::atomic::Ordering::SeqCst) != generation {
                    return;
                }
            }
            if bloat {
                bloat_turns.fetch_add(70, std::sync::atomic::Ordering::Relaxed);
            }
            send(HarnessEvent::AssistantStart {
                model: Some(model_name.clone()),
            });
            // The reference thinks about the answer it is about to give, which opens with
            // the user's words, not about the raw prompt.
            let echo = format!("Echo: {text}");
            // "longcode": a genuine long answer (72 code lines, 34 paragraphs), so the reading
            // controls can prove they draw all of it rather than folding it away. It is said without a thought first.
            let long_code = word(&text, "longcode");
            let thinking = if long_code { String::new() } else { format!("Considering: {}", echo.chars().take(40).collect::<String>()) };
            for chunk in chunks(&thinking, 3) {
                tokio::time::sleep(chunk_delay()).await;
                send(HarnessEvent::AssistantDelta {
                    field: DeltaField::Thinking,
                    delta: chunk,
                });
            }
            // "slow" is the reference's long answer: sixty markdown lines, so the thread grows
            // past the viewport and a test can act while the run goes (and scroll the prompt off).
            // "slow and long" is twice that, for a test with several steps to take while it runs.
            let repeat = if text.to_ascii_lowercase().contains("slow and long") { 120 } else if slow { 60 } else { 1 };
            let body = if long_code {
                let source = (1..=72).map(|n| format!("const fact{n:02} = {n};")).collect::<Vec<_>>().join("\n");
                let explanations = (1..=34)
                    .map(|n| format!("Explanation {n}: this paragraph is deliberately long enough to need a reader-directed fold."))
                    .collect::<Vec<_>>()
                    .join("\n\n");
                format!("Here is a complete implementation, not a truncated fixture.\n\n```ts\n{source}\n```\n\n**Conclusion:** all seventy-two code lines remain available for copying.\n\n{explanations}")
            } else if repeat > 1 {
                format!(
                    "{echo}\n\n{}",
                    (1..=repeat).map(|n| format!("- line {n} with **markdown**")).collect::<Vec<_>>().join("\n")
                )
            } else {
                format!("{echo}\n\n- line 1 with **markdown**")
            };
            // An answer arrives in a handful of pieces however long it is; only "slow" takes its time.
            let length = body.chars().count();
            let chunk_size = if slow { 24 } else { length.div_ceil(if long_code { 6 } else { 8 }).max(4) };
            let delay = chunk_delay();
            for chunk in chunks(&body, chunk_size) {
                if run_gen.load(std::sync::atomic::Ordering::SeqCst) != generation {
                    return;
                }
                tokio::time::sleep(delay).await;
                send(HarnessEvent::AssistantDelta {
                    field: DeltaField::Text,
                    delta: chunk,
                });
            }
            let output = (body.len() as u64).div_ceil(4);
            let usage = crate::types::StepUsage {
                input: 1200,
                output,
                // The reference's session reading counts every step after the first as a cache
                // hit (its `getUsage`: (steps - 1) * 900), so the footer's cache share has a
                // true figure to draw.
                cache_read: if turn_index > 0 { 900 } else { 0 },
                cache_write: 0,
                // The reference fake's own price, so a report has something real to add up; a
                // "priced" prompt is its flat $0.014 a call, for atui's per-turn Σ line.
                cost: Some(if text.to_ascii_lowercase().contains("priced") { 0.014 } else { (1200 + output * 5) as f64 / 1_000_000.0 }),
            };
            if let Some(into) = &record_answer
                && let Ok(mut sessions) = into.lock()
            {
                let items = sessions.entry(session_answer.clone()).or_default();
                items.push(serde_json::json!({
                    "kind": "assistant",
                    "id": format!("fake-assistant-{}", items.len()),
                    "text": body,
                    "thinking": thinking,
                    "streaming": false,
                    "at": now_millis(),
                }));
            }
            // A prompt that names todos has its list read at the run's end, as the
            // reference's `getTodos` is read: the settle and the list land in one frame, so
            // a settled chat draws them folded instead of closing a group it opened.
            if word(&text, "todo") {
                if let Ok(mut held) = todos.lock() {
                    *held = vec![
                        TodoItem { text: "Read the code".to_string(), status: "completed".to_string(), phase: Some("Plan".to_string()) },
                        TodoItem { text: "Ship the change".to_string(), status: "in_progress".to_string(), phase: Some("Implement".to_string()) },
                        TodoItem { text: "Run the tests".to_string(), status: "pending".to_string(), phase: Some("Verify".to_string()) },
                    ];
                }
            }
            send(HarnessEvent::AssistantEnd {
                text: body,
                thinking,
                error: None,
                usage: Some(usage),
            });
            // The answer's own row and actions land a frame or two before the run is called over, so a
            // client that acts right after Idle is not acting on a layout that is still growing.
            tokio::time::sleep(chunk_delay() * 8).await;
            send(HarnessEvent::Settled);
        });
    }
}

/// The reference fake's `WIDE_THOUGHT`, line for line: narration whose fenced command is much
/// wider than the chat column, which is what the thought row's fold has to hold.
const WIDE_THOUGHT: &str = "Key findings:\n\n1. The sound card symlink goes through the **USB interface** `5-1.1:1.1`, not the device. The interface has no `product` / `idVendor`, so `ATTRS{product}` walks up to the parent.\n2. udev sets `ID_MODEL=ACCENTUM_Plus`, derived from the USB product string; `ID_MODEL_ENC=ACCENTUM\\x20Plus` is its encoded form.\n\n```\nSUBSYSTEM==\"sound\", KERNEL==\"card*\", ENV{ID_USB_MODEL}==\"ACCENTUM_Plus\", RUN+=\"/run/current-system/sw/bin/amixer -c %n sset PCM 0dB /run/current-system/sw/bin/amixer -c %n sset PCM 0dB /run/current-system/sw/bin/amixer -c %n sset PCM 0dB /run/current-system/sw/bin/amixer -c %n sset PCM 0dB \"\n```\n\nWhich is better? Both match by name; combine them for robustness.";

/// What the tool cards' reader is answered when this harness is the one asked; None for any other prompt.
fn card_reader_answer(prompt: &str) -> Option<String> {
    use crate::normalizer::reader::{PROGRESS_SYSTEM, READ_SYSTEM};
    if prompt.starts_with(PROGRESS_SYSTEM) { return Some(r#"{"unit":"files","rules":["Linked {done} of {total} files"]}"#.into()); }
    let state: serde_json::Value = serde_json::from_str(prompt.strip_prefix(READ_SYSTEM)?).ok()?;
    let output = state["output"].as_str()?;
    let facts: Vec<&str> = regex::Regex::new("[0-9]+ [a-z]+(?: ok)?").ok()?.find_iter(output).take(2).map(|fact| fact.as_str()).collect();
    let mut said = serde_json::json!({ "kind": "test", "facts": facts });
    if let Some(failing) = output.lines().find_map(|line| line.strip_prefix("broken: ")) { said["failing"] = failing.into(); said["failed"] = true.into(); }
    Some(said.to_string())
}

fn word(text: &str, wanted: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_')
        .any(|word| word.eq_ignore_ascii_case(wanted))
}

/// Split a body into pieces of at most `size` characters, at character boundaries.
fn chunks(body: &str, size: usize) -> Vec<String> {
    let chars: Vec<char> = body.chars().collect();
    chars
        .chunks(size.max(1))
        .map(|piece| piece.iter().collect())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_plain_prompt_streams_an_answer_and_settles() {
        let adapter = FakeAdapter::default();
        let (chat, mut rx) = adapter.open(None);
        chat.prompt("hello".to_string(), None);
        let mut text = String::new();
        let mut settled = false;
        while let Some(event) = rx.recv().await {
            match event {
                HarnessEvent::AssistantDelta {
                    field: DeltaField::Text,
                    delta,
                } => text.push_str(&delta),
                HarnessEvent::AssistantEnd { text: ended, .. } => text = ended,
                HarnessEvent::Settled => {
                    settled = true;
                    break;
                }
                _ => {}
            }
        }
        assert!(settled);
        assert!(text.starts_with("Echo: hello"));
    }

    /// Every event one prompt produced, up to and including `settled`.
    async fn run_script(text: &str) -> Vec<HarnessEvent> {
        let adapter = FakeAdapter::default();
        let (chat, mut rx) = adapter.open(None);
        chat.prompt(text.to_string(), None);
        let mut events = Vec::new();
        while let Some(event) = rx.recv().await {
            let settled = matches!(event, HarnessEvent::Settled);
            events.push(event);
            if settled {
                break;
            }
        }
        events
    }

    #[tokio::test]
    async fn a_ticking_run_grows_its_output_a_line_at_a_time() {
        let events = run_script("ticking please").await;
        let updates: Vec<&str> = events
            .iter()
            .filter_map(|event| match event {
                HarnessEvent::ToolUpdate { output, .. } => Some(output.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(updates.len(), 6, "a line for each step");
        // Each update is one line, and they arrive in order: the card grows downward.
        assert!(updates[0].contains("step-1"));
        assert!(!updates[0].contains("step-2"), "one line at a time: {:?}", updates[0]);
        assert!(updates[5].contains("step-6"));
        let ended = events
            .iter()
            .find_map(|event| match event {
                HarnessEvent::ToolEnd { output, .. } => Some(output.clone()),
                _ => None,
            })
            .expect("the call ends");
        assert!(ended.contains("6 passed"), "{ended:?}");
        assert!(ended.contains("step-6"), "the settled output holds every line");
    }

    #[tokio::test]
    async fn a_toolchain_run_makes_three_calls() {
        let events = run_script("toolchain").await;
        let started: Vec<&str> = events
            .iter()
            .filter_map(|event| match event {
                HarnessEvent::ToolStart { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(started, vec!["web_fetch", "grep", "read"]);
        let ended = events
            .iter()
            .filter(|event| matches!(event, HarnessEvent::ToolEnd { .. }))
            .count();
        assert_eq!(ended, 3, "every call settles");
    }

    #[tokio::test]
    async fn a_slow_run_streams_the_reference_s_long_answer() {
        // The reference's "slow" is a sixty-line answer: the thread grows past the viewport.
        let fast = run_script("hello there").await;
        let slow = run_script("hello there slow").await;
        let deltas = |events: &[HarnessEvent]| {
            events
                .iter()
                .filter(|event| matches!(event, HarnessEvent::AssistantDelta { field: DeltaField::Text, .. }))
                .count()
        };
        assert!(deltas(&slow) > deltas(&fast), "slow streams smaller pieces");
        let text = |events: &[HarnessEvent]| {
            events
                .iter()
                .find_map(|event| match event {
                    HarnessEvent::AssistantEnd { text, .. } => Some(text.clone()),
                    _ => None,
                })
                .unwrap()
        };
        let slow_text = text(&slow);
        assert!(slow_text.starts_with("Echo: hello there slow"));
        assert!(slow_text.contains("- line 60 with **markdown**"), "sixty lines, as the reference writes");
        assert!(!slow_text.contains("- line 61 "));
        assert!(text(&run_script("slow and long").await).contains("- line 120 with **markdown**"), "twice as long");
        assert!(!text(&fast).contains("- line 2 "), "a fast answer keeps one line");
    }

    #[test]
    fn the_awui_fake_keeps_read_only_harness_out_of_projects_and_writing_tools() {
        let adapter = FakeAdapter::new(Some("awui"),Some("Awui"));
        let capabilities = adapter.capabilities();
        assert!(capabilities.read_only_harness);
        assert!(capabilities.web_only);
        assert!(!capabilities.supports_project_folders);
        let native_dir = std::env::temp_dir().join(format!("awui-fake-safe-{}",rand::random::<u64>()));
        std::fs::create_dir_all(&native_dir).unwrap();
        let (chat,_) = adapter.open(Some("awui-fake"));
        chat.prompt("tool".to_string(),None);
        let after = native_dir.read_dir().unwrap().count();
        assert_eq!(after,0,"a denied fake tool must not write into the workspace");
        let _ = std::fs::remove_dir_all(native_dir);
    }

    #[test]
    fn a_word_decides_the_script() {
        assert!(word("please run the tool now", "tool"));
        assert!(!word("toolbox", "tool"));
        assert!(word("BIG output", "big"));
    }
}
