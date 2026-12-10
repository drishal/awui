//! Review ledgers are records, not instructions: a worker's evidence is never model control.
use serde::{Deserialize,Serialize};
use crate::lifecycle::OrchestrationError;
#[derive(Debug,Clone,PartialEq,Serialize,Deserialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
pub struct IntegrationRecord{pub task_id:String,pub workspace_id:String,pub workspace_path:String,pub worktree_id:String,pub branch:String,pub fork:String,pub lead_head:String,pub created_at:i64,pub review:Option<Verdict>,pub applied_at:Option<i64>,pub discarded_at:Option<i64>}
#[derive(Debug,Clone,PartialEq,Serialize,Deserialize)]pub struct Verdict{pub decision:String,pub note:String,pub at:i64,pub by:String}
fn sha(value:&str)->bool{value.len()==40&&value.bytes().all(|b|b.is_ascii_hexdigit()&&!b.is_ascii_uppercase())}
pub fn clean_record(value:&serde_json::Value)->Option<IntegrationRecord>{let row:IntegrationRecord=serde_json::from_value(value.clone()).ok()?;((4..=16).contains(&row.task_id.len())&&row.task_id.bytes().all(|byte|byte.is_ascii_hexdigit()&&!byte.is_ascii_uppercase())&&!row.workspace_id.is_empty()&&!row.workspace_path.is_empty()&&std::path::Path::new(&row.workspace_path).is_absolute()&&!row.worktree_id.is_empty()&&!row.branch.is_empty()&&sha(&row.fork)&&sha(&row.lead_head)).then_some(row)}
pub fn relative(raw:&str)->Result<String,OrchestrationError>{if raw.is_empty()||raw.len()>4096||raw.contains('\0')||raw.contains('\\'){return Err(OrchestrationError::new("bad_path","Name a file inside the worktree"))}if raw.starts_with('/')||raw.split('/').any(|part|part.is_empty()||part=="."||part==".."){return Err(OrchestrationError::new("bad_path","Paths are relative to the worktree, with no `..`"))}Ok(raw.into())}
#[derive(Debug,Default)]pub struct Ledger{pub records:Vec<IntegrationRecord>}
impl Ledger{
 pub fn open(path:&std::path::Path)->Self{let records=std::fs::read_to_string(path).ok().and_then(|raw|serde_json::from_str::<Vec<serde_json::Value>>(&raw).ok()).unwrap_or_default().into_iter().take(100).filter_map(|row|clean_record(&row)).take(50).collect();Self{records}}
 pub fn get(&self,id:&str)->Option<&IntegrationRecord>{self.records.iter().find(|row|row.task_id==id)}
 pub fn mut_get(&mut self,id:&str)->Option<&mut IntegrationRecord>{self.records.iter_mut().find(|row|row.task_id==id)}
 pub fn track(&mut self,record:IntegrationRecord)->IntegrationRecord{if let Some(old)=self.get(&record.task_id){return old.clone()}self.records.insert(0,record.clone());self.records.truncate(50);record}
}
#[cfg(test)]mod tests{use super::*;fn record()->IntegrationRecord{IntegrationRecord{task_id:"ab12".into(),workspace_id:"w".into(),workspace_path:"/project".into(),worktree_id:"tree".into(),branch:"awui/tree".into(),fork:"0".repeat(40),lead_head:"0".repeat(40),created_at:1,review:None,applied_at:None,discarded_at:None}}
#[test]fn malformed_records_and_paths_are_not_actionable(){let raw=serde_json::to_value(record()).unwrap();assert!(clean_record(&raw).is_some());let mut invalid=raw.clone();invalid["taskId"]="nothex!!".into();assert!(clean_record(&invalid).is_none());for path in ["../../etc/passwd","/etc/passwd","..","a\\b",""]{assert!(relative(path).is_err())}assert_eq!(relative("src/app.ts").unwrap(),"src/app.ts");}
#[test]fn finish_once_and_newest_fifty_only(){let mut ledger=Ledger::default();assert_eq!(ledger.track(record()),ledger.track(record()));assert_eq!(ledger.records.len(),1);for number in 0..60{let mut row=record();row.task_id=format!("{number:06x}");row.created_at=number;ledger.track(row);}assert_eq!(ledger.records.len(),50);}}
