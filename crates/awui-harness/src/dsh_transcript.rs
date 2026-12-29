//! DSH v4's concatenated-zstd session log and committed ACP updates.
//! Node's one-shot decompressor stops at the first event, so the frame scanner first finds each
//! append's boundaries. A torn final append is ignored, never fabricated as a completed event.
use serde_json::{Value,json};
use std::io::Read;
use crate::types::StepUsage;
use std::collections::HashMap;


pub fn is_session_id(id:&str)->bool {
    !id.is_empty()&&id.len()<=200&&id!="."&&id!=".."&&id.bytes().next().is_some_and(|b|b.is_ascii_alphanumeric())&&id.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'.'|b'_'|b'-'))
}
/// DSH's lossy workspace key. Header cwd, not this key, is authoritative on every read.
pub fn project_key(cwd:&str)->String {
    let mut readable=String::new();let mut separator=false;
    for ch in cwd.chars() {
        if matches!(ch,'/'|'\\'|':') {if !separator{readable.push('-')}separator=true;}
        else if ch!='~'&&(ch.is_ascii_alphanumeric()||matches!(ch,'.'|'_'|'-')){readable.push(ch);separator=false}
        else {readable.push_str(&format!("~{:04X}",ch as u32));separator=false}
    }
    let trimmed=readable.trim_start_matches('-');let name=if trimmed.is_empty(){"root"}else{trimmed};format!("--{}--",name.chars().take(251).collect::<String>())
}
/// The injective session id encoding, including special `.` and `..` segments.
pub fn session_segment(id:&str)->String {
    if id=="."{return "~002E".into()}if id==".."{return "~002E~002E".into()}
    id.chars().map(|ch|if ch!='~'&&(ch.is_ascii_alphanumeric()||matches!(ch,'.'|'_'|'-')){ch.to_string()}else{format!("~{:04X}",ch as u32)}).collect()
}

const MAGIC:[u8;4]=[0x28,0xb5,0x2f,0xfd];
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Frame {start:usize,end:usize}
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct Frames {frames:Vec<Frame>,torn_start:Option<usize>}
fn le32(bytes:&[u8],at:usize)->Option<u32>{bytes.get(at..at+4).map(|n|u32::from_le_bytes(n.try_into().unwrap()))}
fn le24(bytes:&[u8],at:usize)->Option<usize>{bytes.get(at..at+3).map(|n|(n[0]as usize)|((n[1]as usize)<<8)|((n[2]as usize)<<16))}
/// A bounded structural scan distinguishes corrupt bytes from a crash-torn last append.
pub fn scan_zstd_frames(buffer:&[u8],max_frames:usize)->Result<Frames,String>{
    let mut frames=Vec::new();let mut offset=0usize;
    while offset<buffer.len() {
        if frames.len()>=max_frames{return Ok(Frames{frames,torn_start:None})}
        let start=offset;
        if le32(buffer,offset)!=Some(0xfd2fb528){if offset+4>buffer.len(){return Ok(Frames{frames,torn_start:Some(start)})}return Err(format!("corrupt DeepSeek session log: invalid frame magic at byte {offset}"))}
        offset+=4;let Some(&descriptor)=buffer.get(offset)else{return Ok(Frames{frames,torn_start:Some(start)})};offset+=1;
        if descriptor&24!=0{return Err(format!("corrupt DeepSeek session log: reserved frame-header bit at byte {}",offset-1))}
        let size_flag=descriptor>>6;let single=descriptor&32!=0;let checksum=descriptor&4!=0;let dict=descriptor&3;
        let remaining=(if single{0}else{1})+(dict as usize==3).then_some(4).unwrap_or(dict as usize)+match size_flag{0=>usize::from(single),1=>2,2=>4,3=>8,_=>unreachable!()};
        if buffer.len().saturating_sub(offset)<remaining{return Ok(Frames{frames,torn_start:Some(start)})}offset+=remaining;
        loop {
            let Some(block)=le24(buffer,offset)else{return Ok(Frames{frames,torn_start:Some(start)})};offset+=3;let block_type=(block>>1)&3;
            if block_type==3{return Err(format!("corrupt DeepSeek session log: reserved block type at byte {}",offset-3))}
            let payload=if block_type==1{1}else{block>>3};if buffer.len().saturating_sub(offset)<payload{return Ok(Frames{frames,torn_start:Some(start)})}offset+=payload;
            if block&1!=0{break}
        }
        if checksum{if buffer.len().saturating_sub(offset)<4{return Ok(Frames{frames,torn_start:Some(start)})}offset+=4}
        frames.push(Frame{start,end:offset});
    }
    Ok(Frames{frames,torn_start:None})
}
/// Resynchronize on the first complete frame, not merely a magic substring inside compressed data.
pub fn resync_zstd(buffer:&[u8])->Vec<u8>{
    let mut candidate=0usize;
    while let Some(relative)=buffer.get(candidate..).and_then(|tail|tail.windows(4).position(|window|window==MAGIC)) {
        let at=candidate+relative;if scan_zstd_frames(&buffer[at..],usize::MAX).is_ok_and(|parts|!parts.frames.is_empty()){return buffer[at..].to_vec()}candidate=at+4;
    }
    vec![]
}
fn frame_text(buffer:&[u8],frame:Frame)->String {
    let Ok(mut decoder)=zstd::stream::read::Decoder::new(&buffer[frame.start..frame.end])else{return String::new()};
    let mut text=String::new();match decoder.read_to_string(&mut text) { Ok(_)=>text,Err(_)=>String::new() }
}

/// Preserve whole event batches on both ends of an oversized file, never half a JSON event.
pub fn decode_session_log(buffer:&[u8],max_bytes:usize)->String {
    if buffer.is_empty()||max_bytes==0{return String::new()}
    let Ok(parts)=scan_zstd_frames(buffer,usize::MAX)else{return String::new()};let frames=parts.frames;
    let head_budget=(max_bytes/2).max(1);let mut head=String::new();let mut head_end=0;
    for frame in frames.iter() {let text=frame_text(buffer,*frame);if !head.is_empty()&&head.len()+text.len()>head_budget{break}head.push_str(&text);head_end+=1;}
    if head_end>=frames.len(){return head}
    // Only what the head did not take: a log between half the budget and all of it is read whole, once.
    let tail_budget=max_bytes.saturating_sub(head.len()).max(1);let mut tail=Vec::<String>::new();let mut tail_length=0;
    for frame in frames[head_end..].iter().rev() {let text=frame_text(buffer,*frame);if !tail.is_empty()&&tail_length+text.len()>tail_budget{break}tail_length+=text.len();tail.push(text);}
    if !tail.is_empty(){head.truncate(head.rfind('\n').map(|at|at+1).unwrap_or(0));for text in tail.iter().rev(){head.push_str(text)}}
    head
}

pub fn events_from_text(text:&str)->Vec<Value>{text.lines().filter_map(|line|serde_json::from_str::<Value>(line).ok()).filter(|event|event.get("type").and_then(Value::as_str).is_some()).collect()}
pub fn header_from(events:&[Value])->Option<Value>{
    let header=events.iter().find(|event|event["type"]=="session")?;
    if !is_session_id(header.get("id").and_then(Value::as_str).unwrap_or(""))||header["cwd"].as_str().unwrap_or("").is_empty(){return None}
    Some(header.clone())
}
pub fn title_from_events(events:&[Value])->Option<String>{events.iter().filter(|event|event["type"]=="session/title").filter_map(|event|event.get("data").and_then(|d|d.get("title")).and_then(Value::as_str)).map(str::trim).filter(|s|!s.is_empty()).last().map(str::to_string)}
fn block_text(content:Option<&Value>)->String{match content{Some(Value::String(text))=>text.clone(),Some(Value::Array(blocks))=>blocks.iter().filter(|block|block["type"]=="text").filter_map(|block|block.get("text")).filter_map(Value::as_str).collect::<Vec<_>>().join("\n"),_=>String::new()}}
fn image_count(content:Option<&Value>)->usize{content.and_then(Value::as_array).map_or(0,|blocks|blocks.iter().filter(|block|block["type"]=="image").count())}
fn time(event:&Value)->Option<i64>{event.get("time").and_then(Value::as_i64)}
/// When the newest message in these events was written, in milliseconds.
pub fn last_said(events:&[Value])->Option<i64>{events.iter().rev().filter(|event|matches!(event["type"].as_str(),Some("user/message")|Some("assistant/message"))).find_map(time)}
/// Whether the person said it. DSH files what it tells the model (the runtime context, the skill
/// catalogue, the time, a finished job) as user messages too, each naming its source; a row with no
/// source is an older log's prompt.
fn said_by_person(event:&Value)->bool{event["type"]=="user/message"&&event["data"]["source"]["kind"].as_str().is_none_or(|kind|kind=="user")}
/// What DeepSeek Harness writes for the agent when a background job ends (its tool-jobs plugin), as the job's end; `None` for any other text.
pub fn job_end(text:&str)->Option<crate::jobs::BackgroundJob>{
    static SAID:std::sync::LazyLock<regex::Regex>=std::sync::LazyLock::new(||regex::Regex::new(r"(?s)^background job ([\w-]+) \(\w+: (.*?)\) finished \[status: (\w+)(?:, exit code: (-?\d+))?[^\]]*\]\.?(?: Output:\n(.*))?").expect("a fixed pattern"));
    let said=SAID.captures(text)?;let part=|n:usize|said.get(n).map_or("",|part|part.as_str());
    Some(crate::jobs::ended_job(part(1),part(3),part(2),"",part(4).parse().ok(),part(5)))
}
pub fn first_prompt(events:&[Value])->Option<String>{events.iter().filter(|event|said_by_person(event)).map(|event|crate::history::cut_utf16(&block_text(event["data"].get("content")).split_whitespace().collect::<Vec<_>>().join(" "),80)).find(|text|!text.is_empty())}
pub fn message_count(events:&[Value])->u64{events.iter().filter(|event|said_by_person(event)||event["type"]=="assistant/message").count()as u64}

#[derive(Default,Debug,Clone)]
pub struct DshUsage{pub usage:crate::types::HarnessUsage,pub entries:Vec<Value>,pub last_tokens:Option<u64>,pub context_window:Option<u64>,last_model:Option<String>}
impl DshUsage {
    /// Fold one stored session event into the running totals, so an appended tail updates them.
    pub fn absorb(&mut self, event:&Value) {
        match event["type"].as_str().unwrap_or("") {
            "turn/start"=>self.usage.turns+=1,
            "request/context"=>{
                let data=event.get("data").unwrap_or(&Value::Null);
                self.context_window=data.get("contextWindow").and_then(Value::as_u64).or(self.context_window);
                self.last_model=data.get("model").and_then(Value::as_str).map(str::to_string).or_else(||self.last_model.clone());
            }
            "assistant/message"=>{
                let Some(usage)=event.get("data").and_then(|data|data.get("usage")).filter(|usage|usage.is_object()) else { return };
                let model=event.get("data").and_then(|data|data.get("message")).and_then(|message|message.get("source")).and_then(|source|source.get("model")).and_then(Value::as_str).map(str::to_string).or_else(||self.last_model.clone());
                self.last_model=model.clone();
                let step=StepUsage{input:usage.get("inputTokens").and_then(Value::as_u64).unwrap_or(0),output:usage.get("outputTokens").and_then(Value::as_u64).unwrap_or(0),cache_read:usage.get("cacheReadTokens").and_then(Value::as_u64).unwrap_or(0),cache_write:usage.get("cacheWriteTokens").and_then(Value::as_u64).unwrap_or(0),cost:None};
                self.usage.add_turn(0,1,&step,None);
                self.last_tokens=Some(usage.get("totalTokens").and_then(Value::as_u64).unwrap_or(step.input+step.cache_read+step.output));
                self.entries.push(json!({"at":time(event).unwrap_or(0),"model":model,"input":step.input,"cachedInput":step.cache_read,"cacheWrite":step.cache_write,"output":step.output,"cost":Value::Null}));
            }
            _=>{}
        }
    }
}
pub fn usage_from_events(events:&[Value])->DshUsage{
    let mut report=DshUsage::default();report.usage.cost=None;
    for event in events { report.absorb(event); }
    report
}

fn args(raw:Option<&Value>)->Value{raw.and_then(Value::as_str).map(|text|serde_json::from_str(text).unwrap_or(Value::String(text.into()))).unwrap_or_else(||raw.cloned().unwrap_or_else(||json!({})))}
fn make_tool(id:&str,name:&str,args:&Value,at:Option<i64>)->Value{
    let category=crate::tool_kind::tool_category(name).as_str();
    let mut row=json!({"kind":"tool","id":format!("t:{id}"),"name":name,"args":crate::history::stringify_args(args,matches!(category,"edit"|"write"),false),"status":"running","output":"","truncated":false,"category":category,"summary":crate::history::tool_summary(args, name),"paths":crate::chats::tool_paths(args)});
    if name=="working_directory"{row["toolKind"]=json!("cwd")}
    if let Some(at)=at{row["at"]=json!(at)}row
}
fn result_details(item:&mut Value,arguments:&Value,event:&Value){
    let data=event.get("data").unwrap_or(&Value::Null);let message=data.get("message").unwrap_or(&Value::Null);
    let output=block_text(message.get("content"));let (output,page)=crate::render_token::split_render_marker(&output);
    let (output,truncated)=crate::history::bound_text(output,16_000);
    item["output"]=json!(output);item["truncated"]=json!(truncated);item["status"]=json!(if message["isError"]==true{"error"}else{"done"});if let Some(time)=time(event){item["endedAt"]=json!(time)}if let Some(page)=page{item["htmlRender"]=page.clone()}
    if item["status"]=="done" {
        if let Some(jobs)=crate::jobs::jobs_from_call(item["name"].as_str().unwrap_or(""),arguments,None,item["output"].as_str().unwrap_or("")) {
            item["jobs"]=jobs.into_iter().map(|mut job|{job.started_at=item["at"].as_i64();job.to_json()}).collect();
        }
        if let Some(diffs)=data.get("meta").and_then(|meta|meta.get("diffs")).and_then(Value::as_array) {
            for entry in diffs {
                let old=entry.get("oldText").and_then(Value::as_str);
                let new=entry.get("newText").and_then(Value::as_str);
                if let (Some(old),Some(new))=(old,new) {
                    if let Some(diff)=crate::tool_diff::diff_of(old,new,Some(1)) {
                        item["diff"]=diff.to_json();item["diffStat"]=json!({"added":diff.added,"removed":diff.removed});break;
                    }
                }
            }
        }
    }
}

/// Fold DSH's durable session events into the same items the live chat derives from ACP.
/// One row per invocation, matched even when the log repeats a settled provider snapshot
/// or a bounded read has its result before its manifest.
/// A still-open invocation is artefact-proof: it is failed only at the whole-file close.
pub fn items_from_events(events: &[Value]) -> Vec<Value> {
    let mut items = Vec::<Value>::new();
    let mut open = HashMap::<String, usize>::new();
    let mut rows = HashMap::<String, usize>::new();
    let mut calls = HashMap::<String, (String, Value, Option<i64>)>::new();
    let mut seen = std::collections::HashSet::new();
    let mut n = 0usize;
    let mut turn_spoke = false;
    for event in events {
        if event["type"] == "turn/start" || event["type"] == "turn/end" { turn_spoke = false }
        else if event["type"] == "assistant/message" { turn_spoke = true }
        if event["type"] == "user/message" {
            if event["data"]["source"]["kind"] == "tool-jobs" {
                // Read before the turn's first answer, it is what the turn was started for.
                if let Some(job) = job_end(&block_text(event["data"].get("content"))) { n += 1; crate::jobs::apply_job_end(&mut items, &job, &format!("n{n}"), !turn_spoke, time(event)); }
                continue
            }
            if !said_by_person(event) { continue }
            turn_spoke = true;
            let text = block_text(event["data"].get("content"));
            let count = image_count(event["data"].get("content"));
            if text.is_empty() && count == 0 { continue } n += 1;
            let mut item = json!({"kind":"user","id":format!("u{n}"),"text":text});
            if count > 0 { item["imageCount"] = json!(count) }
            if let Some(at) = time(event) { item["at"] = json!(at) }
            items.push(item);
            continue
        }
        if event["type"] == "tool/call" {
            let Some(id) = event["data"].get("callId").and_then(Value::as_str).map(str::to_string) else { continue };
            let name = event["data"].get("name").and_then(Value::as_str).unwrap_or("tool").to_string();
            let arguments = args(event["data"].get("arguments"));
            let at = time(event);
            calls.insert(id.clone(),(name.clone(),arguments.clone(),at));
            if rows.contains_key(&id) {
                // A later result either has the manifest or settles an assistant's open row.
                // There is no second invocation, and no stale pending row after that result.
                continue
            }
            rows.insert(id.clone(),items.len());
            open.insert(id.clone(),items.len());
            items.push(make_tool(&id,&name,&arguments,at));
            continue
        }
        if event["type"] == "assistant/message" {
            let message = event["data"].get("message").unwrap_or(&Value::Null);
            let message_id = message.get("id").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| format!("{}:{}",event["data"].get("turn").and_then(Value::as_f64).unwrap_or_default(),event["data"].get("step").and_then(Value::as_f64).unwrap_or_default()));
            if !seen.insert(message_id) { continue }
            let blocks = message.get("content").and_then(Value::as_array).into_iter().flatten();
            let thinking = message.get("content").and_then(Value::as_array).into_iter().flatten().filter(|block|block["type"]=="reasoning").filter_map(|block|block.get("text")).filter_map(Value::as_str).collect::<Vec<_>>().join("\n");
            let text = message.get("content").and_then(Value::as_array).into_iter().flatten().filter(|block|block["type"]=="text").filter_map(|block|block.get("text")).filter_map(Value::as_str).collect::<Vec<_>>().join("\n");
            if !thinking.is_empty() || !text.is_empty() {
                n+=1;
                let mut item=json!({"kind":"assistant","id":format!("a{n}"),"text":text,"thinking":thinking,"streaming":false});
                if let Some(at)=time(event){item["at"]=json!(at)}
                if let Some(model)=message.get("source").and_then(|source|source.get("model")).and_then(Value::as_str){item["model"]=json!(model)}
                items.push(item)
            }
            for block in blocks {
                if block["type"]!="tool-call" {continue}
                let id=block.get("id").and_then(Value::as_str).map(str::to_string).unwrap_or_else(||{n+=1;format!("call-{n}")});
                let name=block.get("name").and_then(Value::as_str).unwrap_or("tool").to_string();
                let arguments=args(block.get("arguments"));
                calls.insert(id.clone(),(name.clone(),arguments.clone(),time(event)));
                if let Some(index)=rows.get(&id).copied() {
                    let mut replacement=make_tool(&id,&name,&arguments,time(event));
                    if items[index]["status"]!="running" {
                        for key in ["status","output","truncated","endedAt","diff","diffStat","htmlRender"] {replacement[key]=items[index][key].clone()}
                    } else {open.insert(id.clone(),index);}
                    items[index]=replacement;
                    continue
                }
                rows.insert(id.clone(),items.len());
                open.insert(id.clone(),items.len());
                items.push(make_tool(&id,&name,&arguments,time(event)))
            }
            continue
        }
        if event["type"]!="tool/result" {continue}
        let data=event["data"].clone();
        let id=data.get("message").and_then(|m|m.get("toolCallId")).or_else(||data.get("toolCallId")).and_then(Value::as_str).unwrap_or("");
        if id.is_empty(){continue}
        let index=rows.get(id).copied();
        let completed=index.is_some_and(|index| items[index]["kind"]=="tool" && items[index]["status"]!="running");
        if completed {continue}
        if let Some(index)=index {
            if items[index]["kind"]=="tool" {
                result_details(&mut items[index],calls.get(id).map_or(&Value::Null,|(_,arguments,_)|arguments),event);
                open.remove(id);
                continue
            }
        }
        let content=block_text(data.get("message").and_then(|m|m.get("content")));
        let manifest=calls.get(id).cloned();
        let mut item=match manifest {
            Some((name,arguments,manifest_at))=>make_tool(id,&name,&arguments,manifest_at.or_else(||time(event))),
            None=>{
                // Unknown invocation: retain result text. A `<path>` is no tool kind.
                n+=1;
                let mut fence_len=3;
                let mut run=0;
                for ch in content.chars() {if ch=='`'{run+=1;fence_len=fence_len.max(run+1)}else{run=0}}
                let fence="`".repeat(fence_len);
                let mut item=json!({"kind":"assistant","id":format!("a{n}"),"text":format!("{}text\n{}\n{}",fence,content,fence),"thinking":"","streaming":false});
                if let Some(at)=time(event){item["at"]=json!(at)}
                item
            }
        };
        if item["kind"]=="tool" {result_details(&mut item,calls.get(id).map_or(&Value::Null,|(_,arguments,_)|arguments),event)}
        items.push(item);
        rows.insert(id.to_string(),items.len()-1);
        open.remove(id);
    }
    for index in open.into_values() {
        if let Some(item)=items.get_mut(index) {
            if item["status"]=="running" {
                item["status"]=json!("error");
                if let Some(at)=item.get("at").cloned(){item["endedAt"]=at}
            }
        }
    }
    items
}

#[derive(Debug,Clone,PartialEq)]
pub enum DshFold {Delta{field:&'static str,delta:String},ToolStart{id:String,name:String,args:Value,at:i64},ToolUpdate{id:String,output:String},ToolEnd{id:String,output:String,is_error:bool,at:i64},Usage{used:f64,size:f64},Config{options:Value},Ignore}
/// DSH's ACP surface is the limited live vocabulary, not every generic ACP update kind.
pub fn fold_acp_update(update:&Value,at:i64)->DshFold {
    let kind=update.get("sessionUpdate").and_then(Value::as_str).unwrap_or("");
    match kind {
        "agent_message_chunk"|"agent_thought_chunk" => {let delta=crate::acp_updates::content_text(update.get("content").unwrap_or(&Value::Null));if delta.is_empty(){DshFold::Ignore}else{DshFold::Delta{field:if kind=="agent_thought_chunk"{"thinking"}else{"text"},delta}}}
        "tool_call" => DshFold::ToolStart{id:update.get("toolCallId").and_then(Value::as_str).unwrap_or("tool").into(),name:update.get("title").and_then(Value::as_str).unwrap_or("tool").into(),args:update.get("rawInput").cloned().unwrap_or_else(||json!({})),at},
        "tool_call_update" => {
            let id=update.get("toolCallId").and_then(Value::as_str).unwrap_or("tool").to_string();let status=update.get("status").and_then(Value::as_str).unwrap_or("");
            let mut content=update.get("content").cloned().unwrap_or_else(||json!([]));if !content.is_array(){content=json!([content.clone()])}
            let output=content.as_array().into_iter().flatten().map(|block|if block["type"]=="content"{crate::acp_updates::content_text(block.get("content").unwrap_or(&Value::Null))}else if block["type"]=="text"{block.get("text").and_then(Value::as_str).unwrap_or("").into()}else{crate::acp_updates::content_text(block)}).filter(|s|!s.is_empty()).collect::<Vec<_>>().join("\n");
            let output=if output.is_empty(){update.get("rawOutput").and_then(Value::as_str).unwrap_or("").into()}else{output};
            if matches!(status,"completed"|"failed"){DshFold::ToolEnd{id,output,is_error:status=="failed",at}}else if output.is_empty(){DshFold::Ignore}else{DshFold::ToolUpdate{id,output}}
        }
        "usage_update" => {let size=update.get("size").and_then(Value::as_f64).unwrap_or(0.0);if size>0.0{DshFold::Usage{used:update.get("used").and_then(Value::as_f64).unwrap_or(0.0),size}}else{DshFold::Ignore}}
        "config_option_update" => DshFold::Config{options:update.get("configOptions").cloned().unwrap_or(Value::Null)},
        _=>DshFold::Ignore,
    }
}
pub fn update_of(frame:&Value)->Option<&Value> {
    if frame["method"]!="session/update"{return None}let params=frame.get("params")?;params.get("update").filter(|update|update.is_object()).or_else(||params.get("sessionUpdate").filter(|u|u.is_string()).map(|_|params))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn header()->Value {json!({"type":"session","version":4,"id":"0f0e0d0c-0000-4000-8000-000000000001","createdAt":1792245548000i64,"cwd":"/home/user/proj","isSeeded":false,"delegationDepth":0})}
    #[test]fn native_project_and_session_paths(){assert_eq!(project_key("/home/user/proj"),"--home-user-proj--");assert_eq!(project_key("/home/user/my project"),"--home-user-my~0020project--");assert_eq!(project_key("/"),"--root--");assert_eq!(session_segment("../etc"),"..~002Fetc");assert_eq!(session_segment("."),"~002E");assert_eq!(session_segment(".."),"~002E~002E");}
    #[test]fn metadata_and_unpriced_usage(){let events=vec![header(),json!({"type":"user/message","seq":1,"time":1,"data":{"content":[{"type":"text","text":"  hello   there\n"}],"role":"user"}}),json!({"type":"assistant/message","seq":2,"time":2,"data":{"message":{"content":[{"type":"text","text":"hi"}]}}}),json!({"type":"session/title","data":{"title":"A named session"}}),json!({"type":"session/title","data":{"title":"The newer title"}})];
        assert_eq!(header_from(&events).unwrap()["version"],4);assert_eq!(title_from_events(&events).as_deref(),Some("The newer title"));assert_eq!(first_prompt(&events).as_deref(),Some("hello there"));assert_eq!(message_count(&events),2);
        let events=vec![json!({"type":"turn/start","time":1}),json!({"type":"request/context","data":{"model":"deepseek-v4-flash","contextWindow":1000000}}),json!({"type":"assistant/message","time":3,"data":{"message":{"content":[],"source":{"model":"deepseek-v4-flash"}},"usage":{"inputTokens":10,"outputTokens":12,"totalTokens":122,"cacheReadTokens":100}}})];
        let report=usage_from_events(&events);assert_eq!(report.usage.to_json(),json!({"turns":1,"steps":1,"input":10,"cachedInput":100,"cacheWrite":0,"output":12,"cost":null}));assert_eq!(report.last_tokens,Some(122));assert_eq!(report.context_window,Some(1000000));assert_eq!(report.entries[0]["output"],12);
    }
    #[test]fn conversation_tools_diffs_render_and_missing_results(){
        let events=vec![json!({"type":"user/message","time":10,"data":{"content":[{"type":"text","text":"fix it"}]}}),json!({"type":"assistant/message","time":20,"data":{"message":{"role":"assistant","content":[{"type":"reasoning","text":"thinking"},{"type":"text","text":"on it"},{"type":"tool-call","id":"call-1","name":"edit","arguments":"{\"file_path\":\"file.txt\"}"}]}}}),json!({"type":"tool/call","time":21,"data":{"callId":"call-1","name":"edit","arguments":"{\"file_path\":\"file.txt\"}"}}),json!({"type":"tool/result","time":22,"data":{"message":{"toolCallId":"call-1","content":[{"type":"text","text":"The file file.txt has been updated successfully."}],"isError":false},"meta":{"path":"file.txt","diffs":[{"path":"file.txt","oldText":"a\n","newText":"b\n"}]}}}),json!({"type":"tool/call","time":30,"data":{"callId":"call-2","name":"mcp__awui__render_html","arguments":"{\"title\":\"Page\"}"}}),json!({"type":"tool/result","time":31,"data":{"message":{"toolCallId":"call-2","content":[{"type":"text","text":"Published.\nawui-html-render:{\"id\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\",\"title\":\"Page\",\"height\":300}"}],"isError":false}}}),json!({"type":"tool/call","time":40,"data":{"callId":"call-3","name":"read","arguments":"{\"file_path\":\"README.md\"}"}})];
        let items=items_from_events(&events);assert_eq!(items.iter().map(|item|item["kind"].as_str().unwrap()).collect::<Vec<_>>(),["user","assistant","tool","tool","tool"]);assert_eq!(items[1]["thinking"],"thinking");assert_eq!(items[2]["diffStat"]["added"],1);assert_eq!(items[2]["diff"]["lines"][0]["text"],"a");assert_eq!(items[3]["htmlRender"]["height"],300);assert_eq!(items[4]["status"],"error");
        let one=items_from_events(&[json!({"type":"tool/call","time":10,"data":{"callId":"c1","name":"bash","arguments":"{\"command\":\"ls\"}"}}),json!({"type":"tool/result","time":11,"data":{"message":{"toolCallId":"c1","content":[{"type":"text","text":"a\nb"}],"isError":true}}})]);assert_eq!(one.len(),1);assert_eq!(one[0]["summary"],"ls");assert_eq!(one[0]["status"],"error");
    }
    #[test]
    fn a_repeated_invocation_reuses_its_answered_row() {
        let call=json!({"type":"tool/call","time":11,"data":{"callId":"skill-1","name":"skill","arguments":{"name":"dsh-doc"}}});
        let result=json!({"type":"tool/result","time":12,"data":{"message":{"toolCallId":"skill-1","content":"<skill_content name=\"dsh-doc\">\nInstructions\n</skill_content>","isError":false}}});
        let invocation=json!({"type":"assistant/message","time":13,"data":{"turn":1,"step":1,"message":{"id":"message-1","content":[{"type":"tool-call","id":"skill-1","name":"skill","arguments":{"name":"dsh-doc"}}]}}});
        for events in [vec![call.clone(),result.clone(),invocation.clone(),result.clone()],vec![call.clone(),invocation.clone(),result.clone(),invocation.clone()],vec![call.clone(),result.clone(),result.clone(),invocation.clone()]] {
            let items=items_from_events(&events);
            assert_eq!(items.len(),1);
            assert_eq!(items[0]["name"],"skill");
            assert_eq!(items[0]["status"],"done");
            assert_eq!(items[0]["category"],"read");
            assert_eq!(items[0]["summary"],"dsh-doc");
        }
        let result_only=items_from_events(&[result.clone()]);
        assert_eq!(result_only.len(),1);
        assert_eq!(result_only[0]["kind"],"assistant");
        let recovered=items_from_events(&[call,result]);
        assert_eq!(recovered.len(),1);
        assert_eq!(recovered[0]["name"],"skill");
        assert_eq!(recovered[0]["status"],"done");
        let document=items_from_events(&[json!({"type":"tool/result","time":12,"data":{"message":{"toolCallId":"cut-1","content":[{"type":"text","text":"<path>src/example.ts</path>\n```readme\nInstructions\n```"}],"isError":false}}})]);
        assert_eq!(document.len(),1);
        assert_eq!(document[0]["kind"],"assistant");
        assert_eq!(document[0]["text"],"````text\n<path>src/example.ts</path>\n```readme\nInstructions\n```\n````");
        let cwd=items_from_events(&[json!({"type":"tool/call","time":1,"data":{"callId":"cwd-1","name":"working_directory","arguments":"{}"}}),json!({"type":"tool/result","time":2,"data":{"message":{"toolCallId":"cwd-1","content":[{"type":"text","text":"/home/user/proj"}],"isError":false}}})]);
        assert_eq!(cwd[0]["toolKind"],"cwd");
    }
    #[test]fn the_frame_scan_decodes_every_append_and_tolerates_a_torn_tail(){
        let frame=|text:&str|zstd::stream::encode_all(text.as_bytes(),1).unwrap();
        let a=frame(&format!("{}\n",header().to_string()));let b=frame(&format!("{}\n",json!({"type":"model/selection","seq":0,"time":1,"data":{"provider":"p","model":"m"}}).to_string()));
        let both=[a.clone(),b.clone()].concat();let text=decode_session_log(&both,8000);assert!(text.contains("\"type\":\"session\""));assert!(text.contains("\"type\":\"model/selection\""));
        let torn=[a.clone(),b[..b.len()-5].to_vec()].concat();let text=decode_session_log(&torn,8000);assert!(text.contains("\"type\":\"session\""));assert!(!text.contains("\"type\":\"model/selection\""));assert_eq!(scan_zstd_frames(&both,usize::MAX).unwrap().frames.len(),2);
        assert_eq!(decode_session_log(b"{\"type\":\"session\"}\n",1000),"");let tail=[b"garbage".as_slice(),b.as_slice()].concat();assert!(decode_session_log(&resync_zstd(&tail),1000).contains("\"type\":\"model/selection\""));
        let one=frame(&format!("{}\n",json!({"type":"user/message","data":{"content":[{"type":"text","text":"a".repeat(180)}]}}).to_string()));let two=frame(&format!("{}\n",json!({"type":"assistant/message","data":{"message":{"content":[{"type":"text","text":"b".repeat(180)}]}}}).to_string()));let three=frame(&format!("{}\n",json!({"type":"session/title","data":{"title":"c".repeat(180)}}).to_string()));let text=decode_session_log(&[one,two,three].concat(),400);assert!(text.contains(&"a".repeat(180)));assert!(text.contains(&"c".repeat(180)));assert!(!text.contains(&"b".repeat(180)));assert!(text.ends_with('\n'));
    }
    #[test]fn a_log_past_half_the_budget_is_read_once(){
        let frames=(0..6).map(|n|zstd::stream::encode_all(format!("{}\n",json!({"type":"user/message","data":{"content":format!("{n}{}","x".repeat(100))}})).as_bytes(),1).unwrap()).collect::<Vec<_>>().concat();
        let rows=|max|events_from_text(&decode_session_log(&frames,max)).iter().map(|event|event["data"]["content"].as_str().unwrap()[..1].to_string()).collect::<String>();
        assert_eq!(rows(100_000),"012345");assert_eq!(rows(1_000),"012345","the tail starts where the head stopped");assert_eq!(rows(500),"045","past the budget the middle goes, not the ends");
    }
    #[test]fn what_dsh_tells_the_model_is_not_a_prompt(){
        let user=|kind:&str,text:&str|json!({"type":"user/message","time":1,"data":{"content":[{"type":"text","text":text}],"source":{"kind":kind}}});
        let events=[user("runtime-context","<system-reminder>\ncwd\n</system-reminder>"),user("user","fix it"),user("time-context","Time sampled"),json!({"type":"user/message","data":{"content":"an older log"}})];
        let items=items_from_events(&events);
        assert_eq!(items.iter().map(|item|item["text"].as_str().unwrap()).collect::<Vec<_>>(),["fix it","an older log"]);
        assert_eq!(first_prompt(&events).as_deref(),Some("fix it"));assert_eq!(message_count(&events),2);
        assert_eq!(first_prompt(&[user("user",&"word ".repeat(100))]).unwrap().len(),80,"a title is cut in characters, not words");
    }
    #[test]fn a_stored_result_is_bounded_and_its_diff_is_numbered(){
        let items=items_from_events(&[json!({"type":"tool/call","data":{"callId":"c","name":"edit","arguments":{"file_path":"a"}}}),json!({"type":"tool/result","data":{"message":{"toolCallId":"c","content":"x".repeat(40_000)},"meta":{"diffs":[{"oldText":"a\n","newText":"b\n"}]}}})]);
        assert_eq!(items[0]["truncated"],true);assert!(items[0]["output"].as_str().unwrap().len()<16_100);assert_eq!(items[0]["diff"]["lines"][0]["line"],1);
    }
    #[test]fn committed_acp_updates_and_envelopes(){assert_eq!(fold_acp_update(&json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"hi"}}),1),DshFold::Delta{field:"text",delta:"hi".into()});
        assert_eq!(fold_acp_update(&json!({"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"hm"}}),1),DshFold::Delta{field:"thinking",delta:"hm".into()});
        assert_eq!(fold_acp_update(&json!({"sessionUpdate":"tool_call","toolCallId":"c1","title":"bash","rawInput":{"command":"ls"}}),2),DshFold::ToolStart{id:"c1".into(),name:"bash".into(),args:json!({"command":"ls"}),at:2});
        assert_eq!(fold_acp_update(&json!({"sessionUpdate":"tool_call_update","toolCallId":"c1","status":"completed","content":[{"type":"content","content":{"type":"text","text":"a\nb"}}]}),3),DshFold::ToolEnd{id:"c1".into(),output:"a\nb".into(),is_error:false,at:3});
        assert_eq!(fold_acp_update(&json!({"sessionUpdate":"usage_update","used":120,"size":1000}),4),DshFold::Usage{used:120.0,size:1000.0});assert_eq!(fold_acp_update(&json!({"sessionUpdate":"plan","entries":[]}),6),DshFold::Ignore);
        assert_eq!(update_of(&json!({"method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"x"}}})).unwrap()["sessionUpdate"],"x");assert_eq!(update_of(&json!({"method":"session/update","params":{"sessionUpdate":"y"}})).unwrap()["sessionUpdate"],"y");assert!(update_of(&json!({"method":"other"})).is_none());
    }
}
