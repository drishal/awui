//! Per-chat MCP names, bridge configs and permission rules (`opencode-tools.ts`).
//! OpenCode's shared server lets each chat see every registered server's tools. A blanket awui
//! deny then this chat's own allow keeps those tools with their owning tokens, last match wins.
use std::collections::BTreeMap;
use serde_json::{Value,json};
use sha2::{Digest,Sha256};

pub fn deny_rule()->Value{json!({"action":"awui-*","resource":"*","effect":"deny"})}

fn family_letter(family:&str)->Option<&'static str>{match family{"render"=>"r".into(),"orchestrate"=>"o".into(),_=>None}}
/// The name is derived from both tokens, never their contents, so logs and model text cannot leak one.
pub fn server_name(family:&str,id:&str)->Option<String>{family_letter(family).map(|letter|format!("awui-{letter}-{id}"))}
/// The actual tool name an OpenCode MCP server presents as `<server>_<tool>` is verified again.
pub fn tool_name<'a>(name:&'a str,family:&str)->Option<&'a str>{
    let letter=family_letter(family)?;let rest=name.strip_prefix(&format!("awui-{letter}-"))?;
    let(id,tool)=rest.split_once('_')?;
    if id.is_empty()||!id.bytes().all(|b|b.is_ascii_lowercase()||b.is_ascii_digit())||tool.is_empty(){return None}
    Some(tool)
}
pub fn family_of(name:&str)->Option<&'static str>{if tool_name(name,"render").is_some(){Some("render")}else if tool_name(name,"orchestrate").is_some(){Some("orchestrate")}else{None}}
fn chat_id(env:&[(String,String)]) ->String{let mut digest=Sha256::new();digest.update(format!("{}\n{}\n",value_of(env,"AWUI_RENDER_TOKEN"),value_of(env,"AWUI_ORCH_TOKEN")));let hex=format!("{:x}",digest.finalize());hex[..16].to_string()}
fn value_of(env:&[(String,String)],name:&str)->String{env.iter().find(|(key,_)|key==name).map(|(_,value)|value.clone()).filter(|s|!s.is_empty()).unwrap_or_default()}
fn extension(name:&str)->std::path::PathBuf{std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions").join(name)}
/// The Node that would run a bridge: `NODE_BIN`, else `node` on PATH, as the other harnesses resolve theirs.
pub fn node_bin()->Option<String>{
    if let Ok(program)=std::env::var("NODE_BIN"){if !program.is_empty(){return Some(program)}}
    let path=std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|dir|dir.join("node")).find(|candidate|candidate.is_file()).map(|found|found.to_string_lossy().into_owned())
}
/// Whether a chat's render pages can reach a bridge at all: the extension file and a Node to run it.
pub fn render_available()->bool{node_bin().is_some()&&extension("render-html-mcp.mjs").is_file()}

/// Server definitions and token-scoped rules. An absent pair does not create an inert bridge, and
/// neither does a bridge file this checkout does not carry.
pub fn open_code_tools(env:&[(String,String)])->Option<(Vec<(String,Value)>,Vec<Value>)>{
    if env.is_empty(){return None}
    let node=node_bin()?;
    let mut servers=Vec::new();let id=chat_id(env);
    for (family,file,url_key,token_key) in [("render","render-html-mcp.mjs","AWUI_RENDER_URL","AWUI_RENDER_TOKEN"),("orchestrate","orchestrate-mcp.mjs","AWUI_ORCH_URL","AWUI_ORCH_TOKEN")] {
        let url=value_of(env,url_key);let token=value_of(env,token_key);if url.is_empty()||token.is_empty(){continue}
        let bridge=extension(file);if !bridge.is_file(){continue}
        let mut environment=BTreeMap::new();environment.insert(url_key.to_string(),url);environment.insert(token_key.to_string(),token);
        let config=json!({"type":"local","command":[node,bridge.to_string_lossy()],"environment":environment,"codemode":false});
        servers.push((server_name(family,&id).expect("fixed family"),config));
    }
    if servers.is_empty(){return None}
    let rules=vec![deny_rule()].into_iter().chain(servers.iter().map(|(server,_)|json!({"action":format!("{server}_*"),"resource":"*","effect":"allow"}))).collect();
    Some((servers,rules))
}
/// A session's stored rules as one write must leave them: everything the session already had that
/// awui did not write first, then awui's pair. The rule check is last-match-wins, so the pair must
/// come after a broad allow an "always" answer appended, or that allow would beat the deny.
pub fn scoped_rules(stored:&[Value],wanted:&[Value])->Vec<Value>{
    stored.iter().filter(|rule|!is_awui_rule(rule)).cloned().chain(wanted.iter().cloned()).collect()
}
/// An awui permission rule is identified by its action prefix, not a user's same-looking non-rule value.
pub fn is_awui_rule(rule:&Value)->bool {rule.get("action").and_then(Value::as_str).is_some_and(|action|action.starts_with("awui-"))}
pub fn denies_awui(rules:&[Value])->bool {rules.iter().any(|rule|is_awui_rule(rule)&&rule.get("effect").and_then(Value::as_str)==Some("deny"))}
/// A rule list's order is meaning. Serde's object-key ordering does not change semantic equality.
pub fn same_rules(stored:&[Value],wanted:&[Value])->bool{stored.len()==wanted.len()&&stored.iter().zip(wanted).all(|(a,b)|["action","resource","effect"].iter().all(|key|a.get(key)==b.get(key)))}

#[cfg(test)]
mod tests {
    use super::*;
    fn env()->Vec<(String,String)>{vec![
        ("AWUI_RENDER_URL".into(),"http://127.0.0.1:4783/api/render".into()),("AWUI_RENDER_TOKEN".into(),"a".repeat(32)),
        ("AWUI_ORCH_URL".into(),"http://127.0.0.1:4783/api/orchestration".into()),("AWUI_ORCH_TOKEN".into(),"b".repeat(32)),
    ]}
    #[test]fn own_servers_are_short_unique_and_not_tokens(){
        let(servers,rules)=open_code_tools(&env()).unwrap();let names=servers.iter().map(|(name,_)|name).collect::<Vec<_>>();assert!(names.iter().all(|name|name.len()<32));assert!(!names.iter().any(|name|name==&&"a".repeat(32)));assert_eq!(rules[0],deny_rule());assert_eq!(rules.len(),3);
        assert!(format!("{}_delegate_task",servers[1].0).len()<64);

        let others=env().into_iter().map(|(key,value)|if key=="AWUI_RENDER_TOKEN"{(key,"c".repeat(32))}else{(key,value)}).collect::<Vec<(String,String)>>();
        let(other_servers,other_rules)=open_code_tools(&others).unwrap();assert_ne!(*names[0],*other_servers[0].0);assert_eq!(other_rules.len(),3);
        assert_eq!(tool_name(&format!("{}_render_html",servers[0].0),"render"),Some("render_html"));assert_eq!(family_of(&format!("{}_thread_wait",servers[1].0)),Some("orchestrate"));assert_eq!(tool_name("github_list_issues","render"),None);assert_eq!(tool_name("awui-zzz1_render_html","render"),None);assert_eq!(tool_name("render_html","render"),None);
        assert!(crate::render_token::is_html_render_call(&format!("{}_render_html",servers[0].0),&json!({})));assert!(!crate::render_token::is_html_render_call(&format!("{}_other",servers[0].0),&json!({})));assert!(!crate::render_token::is_html_render_call("myserver_render_html",&json!({})));
        assert!(servers.iter().all(|(_,config)|config["codemode"]==false));assert!(servers[0].1["command"][1].as_str().unwrap().ends_with("render-html-mcp.mjs"));assert!(servers[1].1["command"][1].as_str().unwrap().ends_with("orchestrate-mcp.mjs"));assert_eq!(servers[0].1["environment"]["AWUI_RENDER_TOKEN"],"a".repeat(32));assert!(servers[0].1["environment"].get("AWUI_ORCH_TOKEN").is_none());
    }
    #[test]fn only_the_given_families_get_servers_and_rules(){
        let only_render=env().into_iter().filter(|(key,_)|!key.starts_with("AWUI_ORCH")).collect::<Vec<_>>();let(servers,rules)=open_code_tools(&only_render).unwrap();assert_eq!(servers.len(),1);assert_eq!(rules.len(),2);assert!(servers[0].1["environment"].get("AWUI_ORCH_TOKEN").is_none());
        let(servers,rules)=open_code_tools(&env().into_iter().filter(|(key,_)|!key.starts_with("AWUI_RENDER")).collect::<Vec<(String,String)>>()).unwrap();assert_eq!(servers.len(),1);assert_eq!(rules.len(),2);assert!(servers[0].1["environment"].get("AWUI_RENDER_TOKEN").is_none());assert!(open_code_tools(&[]).is_none());
    }
    #[test]fn ordered_rules_refuse_everybody_else_and_survive_a_later_allow(){
        let(_,rules)=open_code_tools(&env()).unwrap();assert!(is_awui_rule(&rules[0]));assert!(!is_awui_rule(&json!({"action":"edit","resource":"*","effect":"allow"})));assert!(!is_awui_rule(&Value::Null));assert!(denies_awui(&rules));assert!(denies_awui(&[deny_rule()]));assert!(!denies_awui(&rules[1..]));assert!(!denies_awui(&[]));
        assert!(same_rules(&rules,&rules));let mut new_rules=vec![json!({"action":"*","resource":"*","effect":"allow"})];new_rules.extend(rules.clone());assert!(!same_rules(&new_rules,&rules));assert!(!same_rules(&rules[1..],&rules));assert!(!same_rules(&[json!("not a rule"),rules[1].clone(),rules[2].clone()],&rules));
    }
    /// A session write keeps the rules awui did not write in front of its pair: a broad allow an
    /// "always" answer appended must stay before the deny, or it would win the last-match check.
    #[test]fn a_scoped_write_puts_its_pair_after_a_foreign_allow(){
        let(_,rules)=open_code_tools(&env()).unwrap();
        let broad=json!({"action":"*","resource":"*","effect":"allow"});
        let stored=vec![broad.clone(),deny_rule(),rules[1].clone(),rules[2].clone()];
        let wanted=scoped_rules(&stored,&rules);
        assert_eq!(wanted[0],broad);
        assert_eq!(wanted[1],deny_rule());
        assert_eq!(wanted.len(),4);
        // Idempotent: the stored pair is replaced, never doubled.
        assert_eq!(scoped_rules(&wanted,&rules),wanted);
        // A session with no rules is only the pair.
        assert_eq!(scoped_rules(&[],&rules),rules);
    }
    /// A bridge needs both its file and a Node: the capability follows the same check.
    #[test]fn a_render_bridge_needs_its_file_and_a_node(){
        // The checkout carries the extension, and these tests run under a Node on PATH.
        assert!(node_bin().is_some());
        assert!(render_available());
        assert!(crate::opencode_tools::open_code_tools(&env()).is_some());
    }
}
