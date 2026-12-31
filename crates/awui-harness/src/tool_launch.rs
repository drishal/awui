//! Native registration shapes for awui's per-chat tools. These functions only
//! declare configuration; they never spawn or grant anything beyond the per-chat token.
//! An absent tool pair stays inert. An inherited AWUI_* pair must never override it.

use serde_json::{Value,json};

/// The binary that implements `awui mcp`. A test does not need to start one from PATH.
pub fn awui_program() -> String {
    std::env::current_exe().map_or_else(|_|"awui".into(),|path|on_disk(&path.to_string_lossy()))
}

/// Linux names a program whose file was replaced while it runs (an update, a rebuild) as "<path> (deleted)". The new
/// file at that path is what a chat opened before the restart must start.
fn on_disk(path:&str) -> String {
    path.strip_suffix(" (deleted)").unwrap_or(path).to_string()
}

fn env_pair(env:&[(String,String)], name:&str) -> Option<String> {
    env.iter().find(|(key,_)|key==name).map(|(_,value)|value.clone()).filter(|value|!value.is_empty())
}

pub struct Tools {
    pub token:String,pub url:String,pub catalogue:Option<std::path::PathBuf>,
}
impl Tools {
    pub fn from_env(env:&[(String,String)]) -> Option<Self> {
        let token=env_pair(env,"AWUI_ORCH_TOKEN")?;
        let url=env_pair(env,"AWUI_ORCH_URL")?;
        let catalogue=env_pair(env,"AWUI_ORCH_TOOLS_FILE").map(std::path::PathBuf::from);
        Some(Self {token,url,catalogue})
    }
}

pub fn codex_args(tools:Option<&Tools>, program:&str) -> Vec<String> {
    let Some(tools)=tools else{return Vec::new()};
    vec![
        "-c".into(),format!("mcp_servers.awui-orchestrate.command={}",json_literal(program)),
        "-c".into(),"mcp_servers.awui-orchestrate.args=[\"mcp\"]".into(),
        "-c".into(),format!("mcp_servers.awui-orchestrate.env.AWUI_ORCH_TOKEN={}",json_literal(&tools.token)),
        "-c".into(),format!("mcp_servers.awui-orchestrate.env.AWUI_ORCH_URL={}",json_literal(&tools.url)),
    ]
}

pub fn claude_args(tools:Option<&Tools>, program:&str) -> Vec<String> {
    let Some(tools)=tools else{return Vec::new()};
    let config=json!({"mcpServers":{"awui-orchestrate":{"type":"stdio","command":program,"args":["mcp"],"env":{"AWUI_ORCH_TOKEN":tools.token,"AWUI_ORCH_URL":tools.url}}}});
    let names=awui_orchestrate::tools::orchestration_mcp_tool_names().join(",");
    vec!["--mcp-config".into(),config.to_string(),"--allowedTools".into(),names]
}

pub fn acp_servers(tools:Option<&Tools>, program:&str) -> Vec<Value> {
    let Some(tools)=tools else{return Vec::new()};
    vec![json!({"name":"awui-orchestrate","command":program,"args":["mcp"],"env":{"AWUI_ORCH_TOKEN":tools.token,"AWUI_ORCH_URL":tools.url}})]
}

/// The native render server: this executable speaks the MCP itself over stdio, so a
/// chat's `session/new` mounts a non-Node stdio server and the page tools never run
/// through a bridge process. An inherited AWUI_* pair must never override the chat's own.
pub fn render_server(env:&[(String,String)]) -> Option<Value> {
    let url=env_pair(env,"AWUI_RENDER_URL")?;
    let token=env_pair(env,"AWUI_RENDER_TOKEN")?;
    let program = awui_program();
    Some(json!({"name":"awui","type":"stdio","command":program,
        "args":["render"],
        "env":[{"name":"AWUI_RENDER_URL","value":url},{"name":"AWUI_RENDER_TOKEN","value":token}]}))
}

/// ACP's session parameters own the token, not the parent's environment.
pub fn generic_acp_servers(env:&[(String,String)], http:bool) -> Vec<Value> {
    let mut servers=Vec::new();
    if let Some(server)=render_server(env) {
        servers.push(server);
    }
    if let (Some(url),Some(token))=(env_pair(env,"AWUI_ORCH_URL"),env_pair(env,"AWUI_ORCH_TOKEN")) {
        if http {
            servers.push(json!({"name":"awui-orchestrate","type":"http","url":format!("{url}/mcp"),"headers":[{"name":"Authorization","value":format!("Bearer {token}")}]}));
        }else{
            let program = awui_program();
            servers.push(json!({"name":"awui-orchestrate","type":"stdio","command":program,
                "args":["mcp"],
                "env":[{"name":"AWUI_ORCH_URL","value":url},{"name":"AWUI_ORCH_TOKEN","value":token}]}));
        }
    }
    servers
}

fn json_literal(text:&str)->String{serde_json::to_string(text).unwrap_or_default()}

#[cfg(test)]
#[cfg(test)]
mod tests {
    use super::*;
    #[test]fn empty_options_do_not_change_the_harness(){let options=crate::types::OpenChat::default();assert!(Tools::from_env(options.tool_env.as_deref().unwrap_or_default()).is_none());assert!(codex_args(None,"awui").is_empty());assert!(claude_args(None,"awui").is_empty());assert!(acp_servers(None,"awui").is_empty());assert!(render_server(&[]).is_none());}
    #[test]fn the_render_server_is_the_native_executable_without_node(){
        let server=render_server(&[("AWUI_RENDER_URL".into(),"http://127.0.0.1:4783/api/render/abc".into()),("AWUI_RENDER_TOKEN".into(),"r0ken".into())]).unwrap();
        assert_eq!(server["type"],"stdio");
        assert_eq!(server["args"],json!(["render"]));
        assert!(!server["command"].as_str().unwrap_or("").contains("node"));
        assert_eq!(server["env"][1]["name"],"AWUI_RENDER_TOKEN");
    }
    #[test]fn a_program_replaced_while_it_runs_is_started_from_its_new_file(){
        assert_eq!(on_disk("/home/me/.local/bin/awui (deleted)"),"/home/me/.local/bin/awui");
        assert_eq!(on_disk("/home/me/.local/bin/awui"),"/home/me/.local/bin/awui");
    }
    #[test]fn native_programs_use_own_executable_and_their_own_tokens(){
        let tools=Tools {token:"not on argv".into(),url:"http://localhost:4800/api/orchestration".into(),catalogue:None};
        let argv=codex_args(Some(&tools),"awui");
        assert!(argv.join(" ").contains("awui"));
        assert!(argv.join(" ").contains("[\"mcp\"]"));
        assert!(claude_args(Some(&tools),"awui").join(" ").contains("mcp__awui-orchestrate__delegate_task"));
        assert_eq!(acp_servers(Some(&tools),"awui")[0]["env"]["AWUI_ORCH_TOKEN"],tools.token);
    }
    #[test]fn generic_acp_orchestration_is_the_native_bridge_without_node() {
        let tools = Tools { token:"opaque".into(), url:"http://127.0.0.1:4783/api/orchestration/abc".into(), catalogue:None };
        for http in [false, true] {
            let servers = generic_acp_servers(&[("AWUI_ORCH_URL".into(),tools.url.clone()),("AWUI_ORCH_TOKEN".into(),tools.token.clone())],http);
            let orchestrator = servers.iter().find(|server|server["name"]=="awui-orchestrate").unwrap();
            if http { assert_eq!(orchestrator["type"],"http"); }
            else {
                assert_eq!(orchestrator["args"],json!(["mcp"]));
                assert!(!orchestrator["command"].as_str().unwrap_or("").contains("node"));
            }
        }
    }
}
