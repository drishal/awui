//! Review-gated apply and reverse over one managed worker checkout. Records and paths
//! always come from the delegation store, never from a model or a client-supplied path.
use std::path::{Path,PathBuf};
use awui_core::{github::Runner,workspaces::WorkspaceInfo,worktrees::ManagedWorktrees};
use awui_orchestrate::{lifecycle::OrchestrationError,review::{IntegrationRecord,Ledger,Verdict,relative}};
#[derive(Clone)]pub(crate) struct ReviewTools {runner:Runner,trees:std::sync::Arc<ManagedWorktrees>,ledger:std::sync::Arc<tokio::sync::Mutex<Ledger>>,file:PathBuf}
impl ReviewTools{
 pub(crate) fn new(state:&Path,runner:Runner,trees:std::sync::Arc<ManagedWorktrees>)->Self{let file=state.join("orchestration").join("integration.json");let ledger=Ledger::open(&file);Self{runner,trees,ledger:std::sync::Arc::new(tokio::sync::Mutex::new(ledger)),file}}
 pub(crate) fn git_runner(&self)->Runner {self.runner.clone()}
 async fn save(&self)->Result<(),OrchestrationError>{awui_core::state::write_json(&self.file,&self.ledger.lock().await.records).await.map_err(|error|OrchestrationError::new("store_failed",error.to_string()))}
 pub(crate) async fn record(&self,id:&str)->Option<IntegrationRecord>{self.ledger.lock().await.get(id).cloned()}
 async fn git(&self,root:&Path,args:&[&str])->Result<String,OrchestrationError>{self.runner.git(root,args,awui_core::git::Options{timeout:std::time::Duration::from_secs(20),..Default::default()}).await.map_err(|error|OrchestrationError::new("git_failed",error.message))}
 async fn tree(&self,record:&IntegrationRecord,workspace:&WorkspaceInfo)->Result<PathBuf,OrchestrationError>{let Some(tree)=self.trees.list(workspace).await.into_iter().find(|tree|tree.id==record.worktree_id) else{return Err(OrchestrationError::new("worktree_gone","This worker's worktree is gone, so its changes cannot be applied"))};if !Path::new(&tree.path).starts_with(&workspace.path)||!Path::new(&tree.path).is_dir(){return Err(OrchestrationError::new("worktree_gone","This worker's worktree is gone"))}Ok(PathBuf::from(tree.path))}
 pub(crate) async fn track(&self,record:IntegrationRecord)->Result<IntegrationRecord,OrchestrationError>{let row=self.ledger.lock().await.track(record);self.save().await?;Ok(row)}
 pub(crate) async fn heads(&self,record:&IntegrationRecord,root:&str)->Result<(),OrchestrationError>{
  let lead=self.git(Path::new(root),&["rev-parse","--verify","--end-of-options","HEAD"]).await?.trim().to_string();
  if lead!=record.lead_head{return Err(OrchestrationError::new("lead_moved",format!("The lead checkout has moved past the recorded head ({} → {}), so the work cannot be applied from here. Its worktree and branch `{}` are kept; merge or cherry-pick by hand, then discard the record.",&record.lead_head[..8],&lead[..lead.len().min(8)],record.branch)))}
  let worker=self.git(Path::new(root),&["rev-parse","--verify","--end-of-options",&format!("refs/heads/{}",record.branch)]).await.unwrap_or_default().trim().to_string();
  if worker!=record.fork{return Err(OrchestrationError::new("worker_changed",format!("The worker's branch `{}` has moved past the recorded fork point, so the recorded review no longer describes its work. The worktree is kept; re-review the branch's current state by hand.",record.branch)))}
  Ok(())
 }
 pub(crate) async fn decide(&self,task:&str,decision:&str,note:&str,by:&str,workspace:&WorkspaceInfo)->Result<(IntegrationRecord,bool),OrchestrationError>{
  let record=if let Some(record)=self.record(task).await{record}else{return Err(OrchestrationError::new("no_integration",format!("No review record for task {task}")))};
  if record.applied_at.is_some()||record.discarded_at.is_some(){return Err(OrchestrationError::new("already_settled",format!("Task {task}'s work was already {}",if record.applied_at.is_some(){"applied"}else{"discarded"})))}
  if record.workspace_id!=workspace.id{return Err(OrchestrationError::new("wrong_workspace","This task's review belongs to another project"))}
  if !matches!(decision,"apply"|"discard"){return Err(OrchestrationError::new("invalid_request","decision must be apply or discard"))}
  self.heads(&record,&workspace.path).await?;
  let mut applied=false;
  if decision=="apply"{
   let tree=self.tree(&record,workspace).await?;
   let status=self.git(Path::new(&workspace.path),&["status","--porcelain","--untracked-files=normal"]).await.map_err(|_|OrchestrationError::new("dirty_checkout","The lead checkout has uncommitted changes. Commit or stash them, then review again; nothing was changed"))?;
   if !status.trim().is_empty(){return Err(OrchestrationError::new("dirty_checkout","The lead checkout has uncommitted changes. Commit or stash them, then review again; nothing was changed"))}
   if self.git(Path::new(&workspace.path),&["rev-parse","--verify","--end-of-options","HEAD"]).await?.trim()!=record.fork{return Err(OrchestrationError::new("head_moved",format!("The lead checkout's HEAD is not the fork point, so nothing was applied. Merge `{}` by hand instead",record.branch)))}
   let patch=self.patch(&tree,&record.fork).await?;
   if !patch.is_empty(){self.apply_change(&workspace.path,&patch,false).await?;}
   applied=true;
  }else if decision!="discard"{return Err(OrchestrationError::new("invalid_request","decision must be apply or discard"))}
  self.ledger.lock().await.mut_get(task).map(|row|{row.review=Some(Verdict{decision:decision.into(),note:note.chars().take(2000).collect(),at:now_ms(),by:by.chars().take(128).collect()});if decision=="apply"{row.applied_at=Some(now_ms())}else{row.discarded_at=Some(now_ms())}});
  self.save().await?;
  Ok((self.record(task).await.unwrap(),applied))
 }
 async fn patch(&self,tree:&Path,fork:&str)->Result<Vec<u8>,OrchestrationError>{
  let untracked=self.git(tree,&["ls-files","--others","--exclude-standard","-z"]).await?;
  for path in untracked.split('\0').filter(|entry|!entry.is_empty()){relative(path)?;self.git(tree,&["add","-N","--",path]).await?;}
  let output=awui_core::git::run(&self.runner.git,tree,&["diff".into(),"--binary".into(),"--no-color".into(),"--no-ext-diff".into(),"--no-textconv".into(),"--no-relative".into(),"--src-prefix=a/".into(),"--dst-prefix=b/".into(),fork.into(),"--".into()],awui_core::git::Options{timeout:std::time::Duration::from_secs(20),..Default::default()}).await.map_err(|error|OrchestrationError::new("git_failed",error.message))?;
  if output.stdout.len()>2*1024*1024{return Err(OrchestrationError::new("patch_too_large","This change is too large to apply from here; merge its branch by hand instead"))}
  Ok(output.stdout)
 }
 async fn apply_change(&self,root:&str,patch:&[u8],reverse:bool)->Result<(),OrchestrationError>{
  let mut check=vec!["apply".to_string()];if reverse{check.push("--reverse".into())}check.extend(["--check".into(),"-".into()]);
  awui_core::git::run(&self.runner.git,Path::new(root),&check,awui_core::git::Options{input:Some(patch.to_vec()),..Default::default()}).await.map_err(|error|OrchestrationError::new(if reverse{"changed_since_apply"}else{"apply_failed"},error.message))?;
  let mut apply=vec!["apply".to_string()];if reverse{apply.push("--reverse".into())}apply.push("-".into());
  awui_core::git::run(&self.runner.git,Path::new(root),&apply,awui_core::git::Options{input:Some(patch.to_vec()),..Default::default()}).await.map_err(|error|OrchestrationError::new(if reverse{"changed_since_apply"}else{"apply_failed"},error.message))?;
  Ok(())
 }
 pub(crate) async fn unreview(&self,task:&str,workspace:&WorkspaceInfo)->Result<IntegrationRecord,OrchestrationError>{
  let record=if let Some(record)=self.record(task).await{record}else{return Err(OrchestrationError::new("no_integration",format!("No review record for task {task}")))};
  if record.applied_at.is_some(){self.heads(&record,&workspace.path).await.map_err(|error|OrchestrationError::new("heads_moved",error.message))?;let tree=self.tree(&record,workspace).await?;let patch=self.patch(&tree,&record.fork).await?;if !patch.is_empty(){self.apply_change(&workspace.path,&patch,true).await?;}}
  self.ledger.lock().await.mut_get(task).map(|row|{row.review=None;row.applied_at=None;row.discarded_at=None});
  self.save().await?;
  Ok(self.record(task).await.unwrap())
 }
 pub(crate) async fn diff(&self,task:&str,file:&str,workspace:&WorkspaceInfo)->Result<(String,String),OrchestrationError>{
  let record=if let Some(record)=self.record(task).await{record}else{return Err(OrchestrationError::new("no_integration",format!("No review record for task {task}")))};
  let wanted=relative(file)?;let tree=self.tree(&record,workspace).await?;
  Ok((wanted.clone(),self.git(&tree,&["diff","--binary","--no-color","--no-ext-diff","--no-textconv","--no-relative","--src-prefix=a/","--dst-prefix=b/",&record.fork,"--",&wanted]).await?))
 }
 pub(crate) async fn cleanup(&self,task:&str,workspace:&WorkspaceInfo)->Result<(bool,bool,Option<String>),OrchestrationError>{
  let record=if let Some(record)=self.record(task).await{record}else{return Err(OrchestrationError::new("no_integration",format!("No review record for task {task}")))};
  if record.review.is_none(){return Err(OrchestrationError::new("unreviewed",format!("Task {task}'s work has not been reviewed. Apply or discard it before cleanup; nothing was removed")))}
  let tree=self.tree(&record,workspace).await?;
  let head=self.git(&tree,&["symbolic-ref","-q","HEAD"]).await.unwrap_or_default();
  if head.trim()!=format!("refs/heads/{}",record.branch){return Err(OrchestrationError::new("moved",format!("The worktree's HEAD is no longer {}; merge or delete it by hand",record.branch)))}
  if record.applied_at.is_some(){
   let raw=self.git(&tree,&["ls-files","--others","--exclude-standard","-z"]).await?;
   let paths=raw.split('\0').filter(|entry|!entry.is_empty()).collect::<Vec<_>>();
   if paths.len()>200{return Err(OrchestrationError::new("unapplied",format!("Task {task}'s worktree holds more than 200 untracked files, too many to check against the lead checkout; nothing was removed")))}
   let mut stray=Vec::new();
   for entry in paths{
    if relative(entry).is_err(){stray.push(entry);continue}
    if !Path::new(&workspace.path).join(entry).exists(){stray.push(entry)}
   }
   if !stray.is_empty(){return Err(OrchestrationError::new("unapplied",format!("Task {task}'s worktree holds files the review did not apply ({}). Copy them out or apply them by hand, then clean up; nothing was removed",stray.into_iter().take(3).collect::<Vec<_>>().join(", "))))}
  }
  self.git(Path::new(&workspace.path),&["worktree","remove","--force","--",&tree.to_string_lossy()]).await.map_err(|_|OrchestrationError::new("worktree_refused","Git refused to remove the worktree"))?;
  self.trees.forget(workspace,&record.worktree_id).await;
  let gone=self.git(Path::new(&workspace.path),&["branch","-d","--",&record.branch]).await.is_ok();
  Ok((true,gone,if gone{None}else{Some("branch_kept".into())}))
 }
}
fn now_ms()->i64{std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0,|duration|duration.as_millis()as i64)}
