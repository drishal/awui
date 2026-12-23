//! The Agent Client Protocol's session-update vocabulary (`acp-updates.ts`).
//!
//! One pure fold answers both a live chat and a loaded session's replay. An unknown
//! update remains explicit: the adapter may note it once, but never invents events.
use std::collections::HashMap;

use serde_json::{Value, json};
use serde::Serialize;

use crate::types::TodoItem;

const MAX_PLAN_CHARS: usize = 500;
const MAX_TASK_CHARS: usize = 2_000;

fn cut(text: &str, max: usize) -> String { text.chars().take(max).collect() }
fn one_line(text: &str, max: usize) -> String { cut(&text.split_whitespace().collect::<Vec<_>>().join(" "), max) }
fn str_at(value: Option<&Value>) -> &str { value.and_then(Value::as_str).unwrap_or("") }
fn finite(value: Option<&Value>) -> f64 { value.and_then(Value::as_f64).filter(|v|v.is_finite()).unwrap_or(0.0) }

/// One content block as text; wrappers are ACP's result nesting, not model text to skip.
fn block_text(block: &Value) -> String {
    match block {
        Value::String(text) => text.clone(),
        Value::Object(block) => match str_at(block.get("type")) {
            "text" => str_at(block.get("text")).to_string(),
            "content" => block.get("content").map(block_text).unwrap_or_default(),
            "resource_link" => {
                let name = { let s = str_at(block.get("name")); if s.is_empty() { str_at(block.get("uri")) } else { s } };
                if name.is_empty() { String::new() } else { format!("[{name}]({})", str_at(block.get("uri"))) }
            }
            _ => String::new(),
        },
        _ => String::new(),
    }
}

/// Text from a single content object or a block list; block lists retain their separators.
pub fn content_text(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks.iter().map(block_text).filter(|s|!s.is_empty()).collect::<Vec<_>>().join("\n"),
        _ => block_text(content),
    }
}

/// ACP's declared coarse kind, otherwise the existing name classifier.
pub fn category_of_kind(kind: &str, name: &str) -> String {
    match kind {
        "read" => "read",
        "edit" | "delete" | "move" => "edit",
        "search" => "search",
        "execute" => "command",
        "fetch" => "web",
        _ => crate::tool_kind::tool_category(name).as_str(),
    }.to_string()
}

/// Only a real coarse category goes on the event; unknown family words must not leak as categories.
pub fn tool_kind_of(kind: &str, name: &str) -> Option<String> {
    ["read", "edit", "delete", "move", "search", "execute", "fetch"].contains(&kind).then(|| category_of_kind(kind, name))
}

/// The plan entries, retaining an empty status so the caller can choose notice vs checklist.
pub fn plan_todos(update: &Value) -> Vec<TodoItem> {
    update.get("entries").and_then(Value::as_array).into_iter().flatten().take(100).filter_map(|entry| {
        let value = entry.get("content").or_else(||entry.get("text")).or_else(||entry.get("title"));
        let text = cut(str_at(value).trim(), 500);
        (!text.is_empty()).then(||TodoItem { text, status: str_at(entry.get("status")).to_string(), phase: None })
    }).collect()
}

/// Commands the agent advertises; its own labels, with no `/` added or removed twice.
pub fn commands_from(raw: Option<&Value>) -> Vec<Value> {
    raw.and_then(Value::as_array).into_iter().flatten().take(200).filter_map(|entry| {
        if !entry.is_object() { return None }
        let name = cut(str_at(entry.get("name")).strip_prefix('/').unwrap_or(str_at(entry.get("name"))), 64);
        if name.is_empty() { return None }
        let description = one_line(str_at(entry.get("description")), 200);
        let hint = entry.get("input").filter(|v|v.is_object()).map(|input|one_line(str_at(input.get("hint")), 100)).unwrap_or_default();
        let mut value = json!({"name":name,"source":"agent"});
        if !description.is_empty() { value["description"] = json!(description); }
        if !hint.is_empty() { value["hint"] = json!(hint); }
        Some(value)
    }).collect()
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag="type", rename_all="snake_case")]
pub enum AcpFold {
    User { text: String, at: i64 },
    Delta { field: String, delta: String },
    ToolStart {
        #[serde(rename="toolCallId")] tool_call_id: String,
        name: String, args: Value, category: String, paths: Vec<String>,
        #[serde(rename="toolKind", skip_serializing_if="Option::is_none")] tool_kind: Option<String>, at: i64,
    },
    ToolUpdate { #[serde(rename="toolCallId")] tool_call_id: String, output: String },
    ToolEnd {
        #[serde(rename="toolCallId")] tool_call_id: String, output: String,
        #[serde(rename="isError")] is_error: bool,
        #[serde(skip_serializing_if="Option::is_none")] details: Option<Value>,
        #[serde(skip_serializing_if="Option::is_none")] facts: Option<Value>,
        at: i64,
    },
    Context { used: f64, size: f64, #[serde(rename="costUsd")] cost_usd: Option<f64> },
    Config { options: Value },
    Commands { commands: Vec<Value> },
    Title { title: String },
    Notice { text: String, at: i64 },
    Todos { todos: Vec<TodoItem>, at: i64 },
    Mode { #[serde(rename="currentModeId")] current_mode_id: String },
    Subagent {
        #[serde(rename="childId")] child_id: String,
        #[serde(skip_serializing_if="Option::is_none")] title: Option<String>,
        #[serde(skip_serializing_if="Option::is_none")] description: Option<String>,
        #[serde(skip_serializing_if="Option::is_none")] state: Option<String>,
        #[serde(skip_serializing_if="Option::is_none")] error: Option<String>,
    },
    Unknown { kind: String },
    Ignore,
}

/// The optional cumulative USD amount: other currencies and zero are deliberately unspecified.
fn cost_usd(value: Option<&Value>) -> Option<f64> {
    let value = value?;
    let amount = value.get("amount")?.as_f64().filter(|v|v.is_finite() && *v>0.0)?;
    let currency = str_at(value.get("currency")).to_ascii_uppercase();
    (currency.is_empty() || currency == "USD").then_some(amount)
}

fn tool_start(update: &Value, at: i64) -> AcpFold {
    let id = { let s=str_at(update.get("toolCallId")); if s.is_empty(){"tool"}else{s} }.to_string();
    let name = {
        let name=str_at(update.get("name"));
        let title=str_at(update.get("title"));
        if !name.is_empty(){name.to_string()}else if !title.is_empty(){title.to_string()}else{"tool".to_string()}
    };
    let kind = str_at(update.get("kind"));
    let mut paths = Vec::new();
    for location in update.get("locations").and_then(Value::as_array).into_iter().flatten() {
        let path = str_at(location.get("path"));
        if !path.is_empty() && path.len()<1024 && !paths.iter().any(|p|p==path) { paths.push(path.to_string()); }
    }
    AcpFold::ToolStart {
        tool_call_id:id, args:update.get("rawInput").cloned().unwrap_or_else(||json!({})),
        category:category_of_kind(kind,&name), tool_kind:tool_kind_of(kind,&name), paths, name, at,
    }
}

/// One `session/update` payload into the pure fold.
pub fn fold_update(update: &Value, at: i64) -> AcpFold {
    if !update.is_object() { return AcpFold::Ignore }
    let kind = str_at(update.get("sessionUpdate"));
    if kind.is_empty() { return AcpFold::Ignore }
    match kind {
        "user_message_chunk" => {
            let text = content_text(update.get("content").unwrap_or(&Value::Null));
            if text.is_empty(){AcpFold::Ignore}else{AcpFold::User{text,at}}
        }
        "agent_message_chunk" | "agent_thought_chunk" => {
            let delta = content_text(update.get("content").unwrap_or(&Value::Null));
            if delta.is_empty(){AcpFold::Ignore}else{AcpFold::Delta{field:if kind=="agent_thought_chunk"{"thinking".to_string()}else{"text".to_string()},delta}}
        }
        "tool_call" => tool_start(update, at),
        "tool_call_update" => {
            let id = {let id=str_at(update.get("toolCallId"));if id.is_empty(){"tool"}else{id}}.to_string();
            let status = str_at(update.get("status"));
            let mut texts = Vec::new();
            let mut diff = None;
            let blocks = match update.get("content") {
                Some(Value::Array(blocks)) => blocks.clone(),
                Some(Value::Null)|None => Vec::new(),
                Some(block) => vec![block.clone()],
            };
            for block in blocks {
                if block.get("type").and_then(Value::as_str)==Some("diff") && block.get("path").and_then(Value::as_str).is_some() {
                    diff = Some((str_at(block.get("path")).to_string(),str_at(block.get("oldText")).to_string(),str_at(block.get("newText")).to_string()));
                    continue;
                }
                let text = block_text(&block);
                if !text.is_empty(){texts.push(text)}
            }
            let mut output = texts.join("\n");
            if output.is_empty(){output=str_at(update.get("rawOutput")).to_string()}
            if status=="completed"||status=="failed" {
                let details = diff.map(|(path,old,new)|json!({"diff":crate::tool_diff::render_unified_diff(&path,&old,&new)}));
                let diff = details.as_ref().and_then(|details|crate::tool_diff::result_diff_opt(Some(details),&output));
                let facts = diff.map(|diff|json!({"diff":diff.to_json()}));
                AcpFold::ToolEnd { tool_call_id:id, output, is_error:status=="failed", details, facts, at }
            } else if output.is_empty(){AcpFold::Ignore}else{AcpFold::ToolUpdate{tool_call_id:id,output}}
        }
        "usage_update" => {
            let size=finite(update.get("size"));
            if size<=0.0 {AcpFold::Ignore}else{AcpFold::Context{used:finite(update.get("used")),size,cost_usd:cost_usd(update.get("cost"))}}
        }
        "config_option_update" => AcpFold::Config{options:update.get("configOptions").cloned().unwrap_or(Value::Null)},
        "available_commands_update" => AcpFold::Commands{commands:commands_from(update.get("availableCommands"))},
        "session_info_update" => {
            let title=str_at(update.get("title"));
            if title.is_empty(){AcpFold::Ignore}else{AcpFold::Title{title:one_line(title,200)}}
        }
        "plan" => {
            let todos=plan_todos(update);
            if !todos.is_empty()&&todos.iter().all(|todo|!todo.status.is_empty()){AcpFold::Todos{todos,at}}else{AcpFold::Notice{text:plan_text(update),at}}
        }
        "plan_update" => {
            let plan=update.get("plan").filter(|v|v.is_object()).unwrap_or(&Value::Null);
            let todos=plan_todos(plan);
            if plan.get("type").and_then(Value::as_str)==Some("markdown")||(todos.is_empty()&&!str_at(plan.get("content")).is_empty()) {
                AcpFold::Notice{text:{let text=one_line(str_at(plan.get("content")),MAX_PLAN_CHARS);if text.is_empty(){"Plan updated".to_string()}else{text}},at}
            }else if todos.is_empty(){AcpFold::Ignore}else{AcpFold::Todos{todos,at}}
        }
        "plan_removed" => AcpFold::Todos{todos:Vec::new(),at},
        "current_mode_update" => {
            let id=str_at(update.get("currentModeId"));
            if id.is_empty(){AcpFold::Ignore}else{AcpFold::Mode{current_mode_id:id.to_string()}}
        }
        "notice" => {
            let text=[str_at(update.get("title")),str_at(update.get("description"))].into_iter().filter(|s|!s.is_empty()).collect::<Vec<_>>().join(": ");
            if text.is_empty(){AcpFold::Ignore}else{AcpFold::Notice{text:one_line(&text,MAX_PLAN_CHARS),at}}
        }
        "subagent_update" => {
            let child=str_at(update.get("sessionId"));
            if child.is_empty(){return AcpFold::Ignore}
            let state = update.get("state").filter(|s|s.is_object());
            let value=|key:&str|{let v=str_at(update.get(key));(!v.is_empty()).then(||one_line(v,MAX_PLAN_CHARS))};
            AcpFold::Subagent{child_id:child.to_string(),title:value("title"),description:value("description"),
                state:state.and_then(|state|state.get("state")).and_then(Value::as_str).map(str::to_string),
                error:state.and_then(|state|state.get("error")).and_then(|error|error.get("message")).and_then(Value::as_str).map(|s|one_line(s,MAX_PLAN_CHARS))}
        }
        _ => AcpFold::Unknown{kind:kind.to_string()},
    }
}

fn plan_text(update:&Value)->String{
    let text=if let Some(entries)=update.get("entries").and_then(Value::as_array){
        entries.iter().map(|entry|if entry.is_object(){
            entry.get("content").or_else(||entry.get("text")).or_else(||entry.get("title")).map(|value|match value{Value::String(s)=>s.clone(),_=>value.to_string()}).unwrap_or_default()
        }else{match entry{Value::String(s)=>s.clone(),_=>entry.to_string()}}).filter(|s|!s.is_empty()).collect::<Vec<_>>().join("; ")
    }else{str_at(update.get("content")).to_string()};
    let text=one_line(&text,MAX_PLAN_CHARS);if text.is_empty(){"Plan updated".to_string()}else{text}
}

fn tool_item(start:&AcpFold)->Value {
    let AcpFold::ToolStart {tool_call_id,name,args,category,paths,tool_kind,at,..}=start else{unreachable!()};
    let edits=matches!(category.as_str(),"edit"|"write");
    let found=if paths.is_empty(){crate::chats::tool_paths(args)}else{paths.clone()};
    let mut item=json!({"kind":"tool","id":format!("t:{tool_call_id}"),"name":name,"args":crate::chats::stringify_args(args),
        "status":"running","output":"","truncated":false,"category":category,"summary":crate::chats::tool_summary(args, name),"paths":found,"at":at});
    if let Some(kind)=tool_kind{item["toolKind"]=json!(kind)}
    if edits{item["diffStat"]=json!(null);item["diff"]=json!(null)}
    item
}

impl AcpFold {
    /// A replay has no wall clock of its own, but sibling entries still need one coherent now.
    pub fn now() -> i64 { crate::chats::now_ms() }

}

/// A replay into the same display items a harness file produces. Unanswered calls fail with the replay.
pub fn items_from_folds(folds:&[AcpFold])->Vec<Value>{
    let mut items=Vec::<Value>::new();
    let mut assistant:Option<usize>=None;
    let mut open=HashMap::<String,usize>::new();
    let mut n=0usize;
    let close=|assistant:&mut Option<usize>,items:&mut Vec<Value>|{
        if let Some(index)=assistant.take(){
            if let Some(row)=items.get_mut(index){row["streaming"]=json!(false);row["endedAt"]=row["at"].clone();}
        }
    };
    for fold in folds {
        match fold {
            AcpFold::User{text,at}=>{
                close(&mut assistant,&mut items);n+=1;items.push(json!({"kind":"user","id":format!("u{n}"),"text":text,"at":at}));
            }
            AcpFold::Delta{field,delta}=>{
                let index=*assistant.get_or_insert_with(||{n+=1;let index=items.len();items.push(json!({"kind":"assistant","id":format!("a{n}"),"text":"","thinking":"","streaming":true,"at":crate::chats::now_ms()}));index});
                if let Some(row)=items.get_mut(index){let previous=str_at(row.get(field)).to_string();row[field]=json!(previous+delta);}
            }
            AcpFold::ToolStart{tool_call_id,..}=>{
                close(&mut assistant,&mut items);open.insert(tool_call_id.clone(),items.len());items.push(tool_item(fold));
            }
            AcpFold::ToolUpdate{tool_call_id,output}|AcpFold::ToolEnd{tool_call_id,output,..}=>{
                let index=match open.get(tool_call_id).copied(){
                    Some(index)=>index,
                    None=>{
                        let AcpFold::ToolEnd{at,..}=fold else{continue};
                        let index=items.len();items.push(tool_item(&AcpFold::ToolStart{tool_call_id:tool_call_id.clone(),name:"tool".into(),args:json!({}),category:"other".into(),tool_kind:None,paths:vec![],at:*at}));open.insert(tool_call_id.clone(),index);index
                    }
                };
                let is_end=matches!(fold,AcpFold::ToolEnd{..});
                let AcpFold::ToolEnd{details,is_error,at,..}=fold else {
                    if let Some(row)=items.get_mut(index){row["output"]=json!(output);}
                    continue
                };
                let Some(row)=items.get_mut(index)else{continue};
                if let AcpFold::ToolEnd{details:_,..}=fold {
                    if let Some(page)=crate::render_token::split_render_marker(output).1 { row["htmlRender"]=page.clone(); }
                }
                row["output"]=json!(output);row["status"]=json!(if *is_error{"error"}else{"done"});row["endedAt"]=json!(at);
                if !is_error&&matches!(str_at(row.get("category")),"edit"|"write")
                    &&let Some(diff)=crate::tool_diff::result_diff_opt(details.as_ref(),output){row["diffStat"]=json!({"added":diff.added,"removed":diff.removed});row["diff"]=diff.to_json();}
                if is_end{open.remove(tool_call_id);}
            }
            AcpFold::Notice{text,at}=>{n+=1;items.push(json!({"kind":"notice","id":format!("n{n}"),"level":"info","text":text,"at":at}));}
            _=>{}
        }
    }
    for index in open.into_values(){if let Some(row)=items.get_mut(index){row["status"]=json!("error");row["endedAt"]=row["at"].clone();}}
    close(&mut assistant,&mut items);
    items
}

#[derive(Default)]
struct ToolState { background:bool, ended:bool, task:String, runs:Vec<Value> }
#[derive(Default)]
/// Joins child ids to their tool call. ACP's child id is the only required identifier.
pub struct SubagentBook { tools:HashMap<String,ToolState>, order:Vec<String>, child_tool:HashMap<String,String> }
impl SubagentBook {
    fn delegation(name:&str)->bool{matches!(name.to_ascii_lowercase().as_str(),"task"|"subagent"|"agent"|"delegate"|"delegate_task"|"spawn"|"spawn_subagent")}
    /// Return the whole card's report patch after one fold; ordinary events do not mutate another row.
    pub fn ingest(&mut self, fold:&AcpFold)->Option<Value>{
        match fold {
            AcpFold::ToolStart{tool_call_id,name,args,..}=>{
                if !Self::delegation(name)||self.tools.contains_key(tool_call_id){return None}
                let task=str_at(args.get("description").or_else(||args.get("task")).or_else(||args.get("prompt")));
                self.tools.insert(tool_call_id.clone(),ToolState{background:args.get("background").and_then(Value::as_bool)==Some(true)||args.get("async").and_then(Value::as_bool)==Some(true),task:one_line(task,MAX_TASK_CHARS),..Default::default()});
                self.order.push(tool_call_id.clone());None
            }
            AcpFold::ToolEnd{tool_call_id,..}=>{if let Some(tool)=self.tools.get_mut(tool_call_id){tool.ended=true;}None}
            AcpFold::Subagent{child_id,title,description,state,error}=>{
                let tool_id=self.child_tool.get(child_id).cloned().or_else(||self.order.iter().rev().find(|id|self.tools.get(*id).is_some_and(|tool|!tool.ended)).cloned()).or_else(||self.order.last().cloned())?;
                self.child_tool.insert(child_id.clone(),tool_id.clone());
                let tool=self.tools.get_mut(&tool_id)?;
                let Some(run)=tool.runs.iter_mut().find(|run|str_at(run.get("id"))==child_id)else{
                    tool.runs.push(json!({"id":child_id,"agent":title.as_deref().unwrap_or("agent"),"task":description.as_deref().unwrap_or(&tool.task),"status":"running"}));
                    return self.snapshot(&tool_id);
                };
                if let Some(title)=title{run["agent"]=json!(title)}
                if let Some(description)=description{run["task"]=json!(description)}
                if let Some(state)=state{run["status"]=json!(if state=="idle"||state=="unknown"{"done"}else{"running"})}
                if let Some(error)=error{run["error"]=json!(error)}
                self.snapshot(&tool_id)
            }
            _=>None,
        }
    }
    fn snapshot(&self,tool_id:&str)->Option<Value>{
        let tool=self.tools.get(tool_id)?;if tool.runs.is_empty(){return None}
        let running=tool.runs.iter().filter(|run|matches!(str_at(run.get("status")),"running"|"pending")).cloned().collect::<Vec<_>>();
        let done=tool.runs.iter().filter(|run|!matches!(str_at(run.get("status")),"running"|"pending")).cloned().collect::<Vec<_>>();
        let tool=self.tools.get(tool_id)?;
        let mut details=json!({});
        if tool.background{details["background"]=json!(true)}
        if !running.is_empty(){details["progress"]=json!(running)}
        if !done.is_empty(){details["results"]=json!(done)}
        Some(json!({"toolCallId":tool_id,"details":details}))
    }
}

/// The nested update in a real `session/update` method frame, or `None`.
pub fn update_of(frame:&Value)->Option<&Value>{
    (frame.get("method").and_then(Value::as_str)==Some("session/update")).then(||frame.get("params")).flatten()
        .and_then(|params|params.get("update")).filter(|update|update.is_object())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fold(value:Value)->AcpFold{fold_update(&value,1_700_000_000_000)}
    #[test]fn chunks_resources_tools_and_diff_facts_match_acp(){
        assert_eq!(fold(json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Hel"}})),AcpFold::Delta{field:"text".into(),delta:"Hel".into()});
        assert_eq!(fold(json!({"sessionUpdate":"agent_thought_chunk","content":[{"type":"text","text":"hmm"}]})),AcpFold::Delta{field:"thinking".into(),delta:"hmm".into()});
        assert_eq!(fold(json!({"sessionUpdate":"agent_message_chunk","content":{"type":"image","data":"x"}})),AcpFold::Ignore);
        assert_eq!(content_text(&json!([{"type":"text","text":"a"},{"type":"resource_link","name":"notes","uri":"file:///n"}])),"a\n[notes](file:///n)");
        assert_eq!(fold(json!({"sessionUpdate":"user_message_chunk","content":{"type":"text","text":"why"}})),AcpFold::User{text:"why".into(),at:1_700_000_000_000});
        assert_eq!(fold(json!({"sessionUpdate":"tool_call","toolCallId":"call-1","title":"Reading the config","name":"read_file","kind":"read","rawInput":{"path":"/tmp/a.txt"},"locations":[{"path":"/tmp/a.txt","line":3}]})),
            AcpFold::ToolStart{tool_call_id:"call-1".into(),name:"read_file".into(),args:json!({"path":"/tmp/a.txt"}),category:"read".into(),paths:vec!["/tmp/a.txt".into()],tool_kind:Some("read".into()),at:1_700_000_000_000});
        let category=fold(json!({"sessionUpdate":"tool_call","toolCallId":"c2","name":"grep","kind":"think"}));
        let AcpFold::ToolStart{category,tool_kind,..}=category else{panic!()};assert_eq!(category,"search");assert_eq!(tool_kind,None);
        assert_eq!(category_of_kind("execute","anything"),"command");assert_eq!(category_of_kind("fetch","anything"),"web");assert_eq!(category_of_kind("","grep"),"search");
        assert!(matches!(fold(json!({"sessionUpdate":"tool_call","toolCallId":"c","title":"Doing a thing"})),AcpFold::ToolStart{name,..}if name=="Doing a thing"));
        let AcpFold::ToolEnd{details:Some(details),facts:Some(facts),..}=fold(json!({"sessionUpdate":"tool_call_update","toolCallId":"call-2","status":"completed","content":[{"type":"diff","path":"/tmp/a.txt","oldText":"one\n","newText":"two\n"}]}))else{panic!()};
        assert!(str_at(details.get("diff")).contains("-one"));assert!(str_at(details.get("diff")).contains("+two"));assert_eq!(facts["diff"]["added"],1);assert!(facts["diff"]["lines"].as_array().unwrap().iter().any(|line|line["kind"]=="add"&&line["text"]=="two"));
        assert_eq!(fold(json!({"sessionUpdate":"tool_call_update","toolCallId":"call-2","locations":[{"path":"/a"}]})),AcpFold::Ignore);
        assert!(matches!(fold(json!({"sessionUpdate":"tool_call_update","toolCallId":"call-2","status":"failed","content":[{"type":"content","content":{"type":"text","text":"boom"}}]})),AcpFold::ToolEnd{output,is_error:true,..}if output=="boom"));
    }
    #[test]fn usage_plans_commands_and_config_are_their_own_folds(){
        assert_eq!(fold(json!({"sessionUpdate":"usage_update","used":12000,"size":200000,"cost":{"amount":0.02,"currency":"USD"}})),AcpFold::Context{used:12000.0,size:200000.0,cost_usd:Some(0.02)});
        assert_eq!(fold(json!({"sessionUpdate":"usage_update","used":10,"size":0})),AcpFold::Ignore);
        assert_eq!(fold(json!({"sessionUpdate":"usage_update","used":10,"size":100,"cost":{"amount":3,"currency":"credits"}})),AcpFold::Context{used:10.0,size:100.0,cost_usd:None});
        assert_eq!(fold(json!({"sessionUpdate":"plan","entries":[{"content":"Read the project","status":"completed"},{"content":"Change one file","status":"pending"}]})),AcpFold::Todos{todos:vec![TodoItem{text:"Read the project".into(),status:"completed".into(),phase:None},TodoItem{text:"Change one file".into(),status:"pending".into(),phase:None}],at:1_700_000_000_000});
        assert_eq!(fold(json!({"sessionUpdate":"plan","entries":[{"content":"Read","status":"pending"},{"content":"Write"}]})),AcpFold::Notice{text:"Read; Write".into(),at:1_700_000_000_000});
        assert_eq!(fold(json!({"sessionUpdate":"plan","entries":[{"content":"Read"},{"content":"Write"}]})),AcpFold::Notice{text:"Read; Write".into(),at:1_700_000_000_000});
        assert_eq!(fold(json!({"sessionUpdate":"session_info_update","title":"  Named  session "})),AcpFold::Title{title:"Named session".into()});
        assert_eq!(commands_from(Some(&json!([{"name":"/review","description":"Review the diff","input":{"hint":"[path]"}},{"name":""}]))),vec![json!({"name":"review","source":"agent","description":"Review the diff","hint":"[path]"})]);
        assert!(matches!(fold(json!({"sessionUpdate":"available_commands_update","availableCommands":[{"name":"review"}]})),AcpFold::Commands{commands}if commands[0]["name"]=="review"));
        assert_eq!(fold(json!({"sessionUpdate":"auto_approved","toolCallId":"x"})),AcpFold::Unknown{kind:"auto_approved".into()});
        assert_eq!(fold(json!({"sessionUpdate":"config_option_update","configOptions":[{"id":"model"}]})),AcpFold::Config{options:json!([{"id":"model"}])});
        assert_eq!(fold_update(&json!({"content":"no kind"}),1),AcpFold::Ignore);assert_eq!(fold_update(&Value::Null,1),AcpFold::Ignore);
    }
    #[test]fn identified_plans_modes_and_child_states_match(){
        assert!(matches!(fold(json!({"sessionUpdate":"plan_update","plan":{"type":"items","planId":"p1","entries":[{"content":"Step one","priority":"high","status":"completed"}]}})),AcpFold::Todos{todos,..}if todos[0].text=="Step one"));
        assert_eq!(fold(json!({"sessionUpdate":"plan_update","plan":{"type":"markdown","planId":"p2","content":"## Steps\n- [ ] a"}})),AcpFold::Notice{text:"## Steps - [ ] a".into(),at:1_700_000_000_000});
        assert_eq!(fold(json!({"sessionUpdate":"plan_removed","planId":"p1"})),AcpFold::Todos{todos:vec![],at:1_700_000_000_000});
        assert_eq!(fold(json!({"sessionUpdate":"subagent_update","sessionId":"sess_c1","title":"Scout","state":{"state":"running"}})),AcpFold::Subagent{child_id:"sess_c1".into(),title:Some("Scout".into()),description:None,state:Some("running".into()),error:None});
        assert_eq!(fold(json!({"sessionUpdate":"subagent_update","sessionId":"sess_c1","state":{"state":"idle","stopReason":"error","error":{"code":-32000,"message":"boom"}}})),AcpFold::Subagent{child_id:"sess_c1".into(),title:None,description:None,state:Some("idle".into()),error:Some("boom".into())});
        assert_eq!(fold(json!({"sessionUpdate":"subagent_update","title":"Ghost"})),AcpFold::Ignore);
    }
    fn start(args:Value)->AcpFold{AcpFold::ToolStart{tool_call_id:"call-1".into(),name:"task".into(),args,category:"other".into(),paths:vec![],tool_kind:None,at:1}}
    #[test]fn subagent_reports_join_the_delegation_even_when_its_result_arrives_first(){
        let mut book=SubagentBook::default();assert!(book.ingest(&start(json!({"description":"Scout the tests"}))).is_none());
        assert_eq!(book.ingest(&fold(json!({"sessionUpdate":"subagent_update","sessionId":"sess_c1","title":"Scout","description":"Looks around.","state":{"state":"running"}}))),Some(json!({"toolCallId":"call-1","details":{"progress":[{"id":"sess_c1","agent":"Scout","task":"Looks around.","status":"running"}]}})));
        assert!(book.ingest(&AcpFold::ToolEnd{tool_call_id:"call-1".into(),output:"".into(),is_error:false,details:None,facts:None,at:2}).is_none());
        assert_eq!(book.ingest(&fold(json!({"sessionUpdate":"subagent_update","sessionId":"sess_c1","state":{"state":"idle","stopReason":"end_turn"}}))),Some(json!({"toolCallId":"call-1","details":{"results":[{"id":"sess_c1","agent":"Scout","task":"Looks around.","status":"done"}]}})));
        let mut book=SubagentBook::default();book.ingest(&start(json!({"description":"Scout the tests"})));
        book.ingest(&fold(json!({"sessionUpdate":"subagent_update","sessionId":"sess_c2","title":"Breaker"})));
        assert_eq!(book.ingest(&fold(json!({"sessionUpdate":"subagent_update","sessionId":"sess_c2","state":{"state":"idle","stopReason":"error","error":{"message":"the child refused"}}}))).unwrap()["details"]["results"][0]["error"],"the child refused");
        let mut book=SubagentBook::default();book.ingest(&start(json!({"description":"Background work","background":true})));book.ingest(&AcpFold::ToolEnd{tool_call_id:"call-1".into(),output:"".into(),is_error:false,details:None,facts:None,at:2});
        assert_eq!(book.ingest(&fold(json!({"sessionUpdate":"subagent_update","sessionId":"sess_c3","title":"Later","state":{"state":"running"}}))).unwrap()["details"]["background"],true);
    }
    #[test]fn replay_builds_items_and_fails_unanswered_tools(){
        let folds=vec![
            AcpFold::User{text:"change it".into(),at:1},AcpFold::Delta{field:"thinking".into(),delta:"reading".into()},AcpFold::Delta{field:"text".into(),delta:"Sure".into()},
            AcpFold::ToolStart{tool_call_id:"c1".into(),name:"edit_file".into(),args:json!({"path":"/tmp/a.txt"}),category:"edit".into(),paths:vec!["/tmp/a.txt".into()],tool_kind:None,at:3},
            AcpFold::ToolEnd{tool_call_id:"c1".into(),output:"done".into(),is_error:false,details:Some(json!({"diff":"--- a/a.txt\n+++ b/a.txt\n@@ -1,1 +1,1 @@\n-old\n+new"})),facts:None,at:4},
            AcpFold::Delta{field:"text".into(),delta:"Changed".into()},AcpFold::Notice{text:"compacting".into(),at:6},
        ];
        let items=items_from_folds(&folds);assert_eq!(items.iter().map(|i|str_at(i.get("kind"))).collect::<Vec<_>>(),["user","assistant","tool","assistant","notice"]);
        assert_eq!(items[2]["name"],"edit_file");assert_eq!(items[2]["diffStat"]["added"],1);assert!(items[2]["diff"]["lines"].as_array().unwrap().iter().any(|line|line["kind"]=="add"&&line["text"]=="new"));
        let items=items_from_folds(&[AcpFold::ToolStart{tool_call_id:"c1".into(),name:"run_command".into(),args:json!({}),category:"command".into(),paths:vec![],tool_kind:None,at:1}]);assert_eq!(items[0]["status"],"error");
    }
}
