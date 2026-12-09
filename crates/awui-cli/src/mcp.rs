//! Line-oriented MCP over stdio. It forwards catalogues, prompts, and tool calls
//! to the endpoint named by AWUI_ORCH_URL and AWUI_ORCH_TOKEN; otherwise inert.
//! The token travels in a header and is never printed, logged, or echoed in data.

use std::{collections::BTreeMap, io::{BufRead,BufWriter,Write}, time::Duration};
use serde_json::{Value,json};

pub trait Transport: Send + Sync {
    fn fetch(&self,url:&str,headers:&BTreeMap<String,String>,body:Option<Value>,timeout:Duration) -> Result<Value,String>;
}

#[derive(Default,Clone)]
struct Documents { tools:Option<Value>, prompts:Option<Value> }

/// Process-local HTTP. Its status is intentionally not mapped to an error: models must read
/// the same `ok:false,code,message` result through either bridge.
struct Http;
impl Transport for Http {
    fn fetch(&self,url:&str,headers:&BTreeMap<String,String>,body:Option<Value>,timeout:Duration)->Result<Value,String>{
        let agent:ureq::Agent=ureq::Agent::config_builder().timeout_global(Some(timeout)).http_status_as_error(false).proxy(None).max_redirects(0).build().into();
        let mut response=if let Some(body)=body {
            let mut request=agent.post(url).header("Content-Type","application/json");
            for (name,value) in headers {request=request.header(name,value);}
            request.send(&serde_json::to_vec(&body).map_err(|error|error.to_string())?[..]).map_err(|error|error.to_string())?
        } else {
            let mut request=agent.get(url);
            for (name,value) in headers {request=request.header(name,value);}
            request.call().map_err(|error|error.to_string())?
        };
        let bytes=response.body_mut().with_config().limit(512*1024+1).read_to_vec().map_err(|error|error.to_string())?;
        serde_json::from_slice(&bytes).map_err(|_|format!("orchestration answered nothing readable (HTTP {})",response.status()))
    }
}

pub struct Bridge<T:Transport> { transport:T,url:Option<String>,token:Option<String>,documents:Documents }
impl<T:Transport> Bridge<T> {
    pub fn new(transport:T,url:Option<String>,token:Option<String>) -> Self {
        let configured=url.as_ref().is_some_and(|url|!url.is_empty()) && token.as_ref().is_some_and(|token|!token.is_empty());
        Self {transport,url:configured.then(||url.unwrap().trim_end_matches('/').to_string()),token:configured.then(||token.unwrap()),documents:Documents::default()}
    }
    fn headers(&self)->BTreeMap<String,String>{BTreeMap::from([("X-Awui-Orch-Token".into(),self.token.clone().unwrap_or_default())])}
    fn load(&mut self,suffix:&str)->Result<Value,String>{
        let cached=if suffix=="/tools"{self.documents.tools.clone()}else{self.documents.prompts.clone()};
        if let Some(cached)=cached{return Ok(cached)}
        let url=format!("{}{}",self.url.as_ref().ok_or("not configured")?,suffix);
        let body=self.transport.fetch(&url,&self.headers(),None,Duration::from_secs(10))?;
        if suffix=="/tools"{self.documents.tools=Some(body.clone())}else{self.documents.prompts=Some(body.clone())}
        Ok(body)
    }
    fn tools(&mut self)->Result<Vec<Value>,String>{
        let body=self.load("/tools")?;
        body.get("tools").and_then(Value::as_array).ok_or("the catalogue is not a tool list")?.iter().map(|tool|Ok(json!({"name":tool["name"],"description":tool["description"],"inputSchema":tool["parameters"]}))).collect()
    }
    fn skills(&mut self)->Result<Vec<Value>,String>{
        self.load("/prompts")?.get("prompts").and_then(Value::as_array).cloned().ok_or_else(||"the skills answer is not a prompt list".to_string())
    }

    pub fn respond(&mut self,message:&Value) -> Option<Value> {
        let id=message.get("id").filter(|id|id.is_string()||id.is_number()).cloned()?;
        let method=message.get("method").and_then(Value::as_str).unwrap_or("");
        let params=message.get("params").cloned().unwrap_or(json!({}));
        let answer=|_method:String,result:Value|json!({"jsonrpc":"2.0","id":id.clone(),"result":result});
        let error=|code:i32,message:String|json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}});
        match method {
            "initialize" => {
                let configured=self.token.is_some();
                let guidance=self.load("/tools").ok().and_then(|body|body.get("instructions").and_then(Value::as_str).map(str::to_string)).unwrap_or_default();
                let mut result=json!({
                    "protocolVersion":params.get("protocolVersion").and_then(Value::as_str).unwrap_or("2025-06-18"),
                    "capabilities":if configured{json!({"tools":{},"prompts":{}})}else{json!({"tools":{}})},
                    "serverInfo":{"name":"awui-orchestrate","title":"awui orchestration","version":"1"}
                });
                if !guidance.is_empty(){result["instructions"]=json!(guidance)}
                Some(answer(method.into(),result))
            },
            "ping"=>Some(answer(method.into(),json!({}))),
            "tools/list"=>{
                if self.token.is_none(){return Some(answer(method.into(),json!({"tools":[]})))}
                match self.tools(){Ok(tools)=>Some(answer(method.into(),json!({"tools":tools}))),Err(reason)=>Some(error(-32603,format!("could not read the orchestration tool catalogue: {reason}")))}
            },
            "prompts/list"=>{
                if self.token.is_none(){return Some(answer(method.into(),json!({"prompts":[]})))}
                match self.skills(){Ok(skills)=>{
                    let rows=skills.into_iter().map(|prompt|json!({"name":prompt["name"],"description":prompt["description"]})).collect::<Vec<_>>();
                    Some(answer(method.into(),json!({"prompts":rows})))
                },Err(reason)=>Some(error(-32603,format!("could not read the orchestration skills: {reason}")))}
            },
            "prompts/get"=>{
                let name=params.get("name").and_then(Value::as_str).unwrap_or("");
                let prompt=self.skills().unwrap_or_default().into_iter().find(|prompt|prompt["name"]==name);
                match prompt {Some(prompt)=>Some(answer(method.into(),json!({"description":prompt["description"],"messages":[{"role":"user","content":{"type":"text","text":prompt["text"]}}]}))),None=>Some(error(-32602,format!("Unknown prompt: {name}")))}
            },
            "tools/call"=>{
                let name=params.get("name").and_then(Value::as_str).unwrap_or("");
                if self.token.is_none()||self.tools().unwrap_or_default().into_iter().all(|tool|tool["name"]!=name){return Some(error(-32602,format!("Unknown tool: {name}")))}
                let url=format!("{}/call",self.url.as_ref().unwrap_or(&String::new()).trim_end_matches('/'));
                let args=params.get("arguments").cloned().unwrap_or(json!({}));
                let result=match self.transport.fetch(&url,&self.headers(),Some(json!({"tool":name,"args":args})),Duration::from_secs(115)) {
                    Ok(body) if body["ok"].as_bool()==Some(true) => json!({
                        "content":[{"type":"text","text":body["text"].as_str().unwrap_or("")}],
                        "structuredContent":body["data"]
                    }),
                    Ok(body) => {
                        let code=body["code"].as_str().unwrap_or("").to_string();
                        let message=body["message"].as_str().unwrap_or("the call failed").to_string();
                        let text=if code.is_empty(){message.clone()}else{format!("{code}: {message}")};
                        let mut result=json!({"content":[{"type":"text","text":text}],"isError":true});
                        if !code.is_empty(){result["structuredContent"]=json!({"ok":false,"code":code,"message":message});}
                        result
                    },
                    Err(reason)=>json!({"content":[{"type":"text","text":format!("could not reach the chat's orchestration endpoint: {reason}")}],"isError":true}),
                };
                Some(answer(method.into(),result))
            },
            _=>Some(error(-32601,format!("Method not found: {method}"))),
        }
    }
}

fn write(writer:&mut impl Write,answer:&Value){let _=serde_json::to_writer(&mut *writer,answer);let _=writer.write_all(b"\n");let _=writer.flush();}

/// The actual stdio endpoint. It does no scheduling, background polling, or server startup.
pub fn run_stdio() -> u8 {
    let stdin=std::io::stdin();let stdout=std::io::stdout();
    let mut writer=BufWriter::new(stdout.lock());
    let mut bridge=Bridge::new(Http,std::env::var("AWUI_ORCH_URL").ok(),std::env::var("AWUI_ORCH_TOKEN").ok());
    for line in std::io::BufReader::new(stdin.lock()).lines(){
        let Ok(line)=line else{return 1};
        if line.trim().is_empty(){continue}
        let message=match serde_json::from_str::<Value>(&line){Ok(message)=>message,Err(_)=>{write(&mut writer,&json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}}));continue}};
        if let Some(answer)=bridge.respond(&message){write(&mut writer,&answer);}
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc,Mutex};
    #[derive(Default,Clone)]struct Stub{seen:Arc<Mutex<Vec<Value>>>,body:Arc<Mutex<BTreeMap<String,Value>>>}
    impl Transport for Stub {fn fetch(&self,url:&str,_:&BTreeMap<String,String>,body:Option<Value>,_:Duration)->Result<Value,String>{self.seen.lock().unwrap().push(body.unwrap_or(json!({"url":url,"method":"GET"})));self.body.lock().unwrap().get(url).cloned().ok_or_else(||format!("missing {url}"))}}
    #[test]fn inert_without_the_chat_variables(){let stub=Stub::default();let mut bridge=Bridge::new(stub.clone(),None,None);
        assert_eq!(bridge.respond(&json!({"id":1,"method":"tools/list"})).unwrap()["result"]["tools"],json!([]));
        assert_eq!(bridge.respond(&json!({"id":2,"method":"prompts/list"})).unwrap()["result"]["prompts"],json!([]));
        assert_eq!(bridge.respond(&json!({"id":3,"method":"initialize","params":{}})).unwrap()["result"]["capabilities"],json!({"tools":{}}));
        assert!(stub.seen.lock().unwrap().is_empty());
    }
    #[test]fn forwards_catalogue_call_and_prompts_once(){
        let stub=Stub::default();let url=String::from("http://127.0.0.1:4800/api/orchestration");
        stub.body.lock().unwrap().insert(format!("{url}/tools"),json!({"tools":[{"name":"delegate_task","description":"awui: Delegate","parameters":{"type":"object"}}],"instructions":"awui is the web UI running this chat"}));
        stub.body.lock().unwrap().insert(format!("{url}/call"),json!({"ok":true,"text":"started","data":{"childChatId":"child"}}));
        stub.body.lock().unwrap().insert(format!("{url}/prompts"),json!({"prompts":[{"name":"advisor","description":"One read-only opinion","text":"Ask one advisor"}]}));
        let mut bridge=Bridge::new(stub,Some(url.into()),Some("secret".into()));
        assert_eq!(bridge.respond(&json!({"id":1,"method":"tools/list"})).unwrap()["result"]["tools"][0]["inputSchema"]["type"],"object");
        let answer=bridge.respond(&json!({"id":2,"method":"tools/call","params":{"name":"delegate_task","arguments":{"brief":"read"}}})).unwrap();
        assert_eq!(answer["result"]["structuredContent"]["childChatId"],"child");
        assert_eq!(bridge.respond(&json!({"id":3,"method":"prompts/get","params":{"name":"advisor"}})).unwrap()["result"]["messages"][0]["content"]["text"],"Ask one advisor");
    }
    #[test]fn a_denial_is_a_typed_tool_result(){let stub=Stub::default();let url=String::from("http://127.0.0.1:4800/api/orchestration");
        stub.body.lock().unwrap().insert(format!("{url}/tools"),json!({"tools":[{"name":"delegate_task","description":"Delegate","parameters":{}}]}));
        stub.body.lock().unwrap().insert(format!("{url}/call"),json!({"ok":false,"code":"too_many_calls","message":"At most 60"}));
        let mut bridge=Bridge::new(stub,Some(url.into()),Some("secret".into()));
        let answer=bridge.respond(&json!({"id":1,"method":"tools/call","params":{"name":"delegate_task","arguments":{}}})).unwrap();
        assert_eq!(answer["result"]["content"][0]["text"],"too_many_calls: At most 60");
        assert_eq!(answer["result"]["structuredContent"]["code"],"too_many_calls");
        assert_eq!(answer["result"]["isError"],true);
    }
}
