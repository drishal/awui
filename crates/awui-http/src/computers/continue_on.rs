//! The owner-facing halves of Continue on and Bring changes back.
//! The local chat creates a new target chat from a bounded briefing; a return fetch only writes a
//! controlled ref. Neither client-facing action merges or checks out another computer's work.

use std::{path::{Path, PathBuf}, sync::Arc, time::Duration};

use axum::{Json, extract::{Path as HttpPath, Request, State}, http::StatusCode, response::{IntoResponse, Response}};
use serde_json::{Value, json};
use awui_core::bundle as git;
use awui_link::protocol::*;

use crate::app::{AppState, error_response, object_body, require_grant, trusted_of};
use super::{ComputerError, Computers};

const BUNDLE_TIMEOUT: Duration = Duration::from_secs(600);
const BRIEF_MAX: usize = 32_000;

impl Computers {
    /// Record the entire source tree under a fresh ref, transfer a verified bundle, then open one
    /// target-owned session in the resulting worktree. No ordinary transcript file crosses the link.
    pub async fn continue_chat(self: &Arc<Self>, chat_id: &str, computer_id: &str, body: Value) -> Result<Value, ComputerError> {
        let source = self.state.chats().get(chat_id).ok_or_else(|| refused(StatusCode::NOT_FOUND, "chat_not_found", "No such local chat"))?;
        if self.remotes.contains(chat_id) { return Err(refused(StatusCode::CONFLICT, "second_hop", "Continue this work on its home computer")); }
        if source.session_id().is_none() { return Err(refused(StatusCode::CONFLICT, "not_started", "Start this chat before continuing it on another computer")); }
        if source.side_id().is_some() { return Err(refused(StatusCode::CONFLICT, "side_chat_action", "Continue the parent chat instead")); }
        let record = self.record_remote(computer_id)?;
        let outbound = record.outbound().ok_or_else(|| refused(StatusCode::FORBIDDEN, "not_granted", "The linked computer has not granted this action"))?;
        for capability in [Capability::FsWrite, Capability::SessionsWrite, Capability::TaskRun] {
            if !outbound.allows(capability) { return Err(refused(StatusCode::FORBIDDEN, "not_granted", "Continue on requires full control with agent access on the linked computer")); }
        }
        let repo = requested_repo(&body).unwrap_or_else(|| PathBuf::from(&source.workspace.path));
        let canonical_repo=awui_core::platform::real_path(&repo).map_err(|_|refused(StatusCode::BAD_REQUEST,"repo_missing","The source repository does not exist"))?;
        let canonical_workspace=awui_core::platform::real_path(&source.workspace.path).map_err(|_|refused(StatusCode::NOT_FOUND,"workspace_missing","The chat's workspace no longer exists"))?;
        if !canonical_workspace.starts_with(&canonical_repo) {
            return Err(refused(StatusCode::FORBIDDEN, "folder_refused", "The source repository must contain this chat's workspace"));
        }
        let target_repo = body.get("targetRepo").or_else(|| body.get("peerRepo")).and_then(Value::as_str).unwrap_or("").to_string();
        if target_repo.is_empty() { return Err(refused(StatusCode::BAD_REQUEST, "target_repo_required", "Choose a git repository on the linked computer")); }
        let repo = git::repository_root(&repo).await.map_err(|error| refused(StatusCode::UNPROCESSABLE_ENTITY, "workspace_unsupported", error.to_string()))?;
        let before_status = git_output(&repo, &["status", "--porcelain"]).await?;
        let before_head = git_output(&repo, &["rev-parse", "HEAD"]).await?;
        let scratch = self.state.config().state_dir.join("link").join("outgoing").join(format!("{}-{}", source.chat_id, rand::random::<u64>()));
        tokio::fs::create_dir_all(&scratch).await.map_err(|_| refused(StatusCode::INTERNAL_SERVER_ERROR, "scratch_failed", "Could not create private handoff scratch space"))?;
        awui_core::state::set_dir_private(&scratch).await;
        let cleanup = Scratch(scratch.clone());
        let snapshot = git::snapshot(&repo, &scratch).await.map_err(|error| refused(StatusCode::UNPROCESSABLE_ENTITY, "workspace_unsupported", error.to_string()))?;
        let bundle = git::create(&repo, &snapshot, &scratch, git::MAX_BUNDLE_BYTES).await.map_err(|error| refused(StatusCode::PAYLOAD_TOO_LARGE, "bundle_too_large", error.to_string()))?;
        let draft = body.get("prompt").or_else(|| body.get("brief")).and_then(Value::as_str).map(str::trim).filter(|text| !text.is_empty());
        let source_adapter = self.state.adapter_for(&source.harness_id).map(|adapter| adapter.display_name().to_string()).unwrap_or_else(||"the linked computer".into());
        let info = self.call::<_, LinkInfo>(&record.fingerprint, LinkMethod::LinkInfo, &EmptyRequest {}).await.ok();
        let seed_feature = info.as_ref().is_some_and(|info| info.features.iter().any(|feature| feature == SEED_FEATURE));
        let how = body.get("how").and_then(Value::as_str).unwrap_or(if seed_feature { "copy" } else { "summary" });
        if !matches!(how, "copy" | "summary") { return Err(refused(StatusCode::BAD_REQUEST, "invalid_request", "how: must be copy or summary")); }
        if body.get("whole").is_some_and(|whole| !whole.is_boolean()) { return Err(refused(StatusCode::BAD_REQUEST, "invalid_request", "whole: must be a boolean")); }
        let whole_requested = body.get("whole").and_then(Value::as_bool) == Some(true);
        let writer_selected = body.get("writer").is_some();
        let copy = (how == "copy" || whole_requested) && !writer_selected && seed_feature;
        let todos = source.snapshot().get("todos").and_then(Value::as_array).cloned().unwrap_or_default();
        let running = matches!(source.status(), awui_harness::chats::Status::Running);
        let (prompt, seed) = if copy {
            // A copy carries every turn as it is; the target seeds it natively or sends its numbered record.
            let whole = awui_harness::handoff::whole_seed(&source.whole_items(), Some(source.title()), todos, None, running, awui_harness::handoff::WHOLE_SEED_CHARS);
            if whole.is_empty() && draft.is_none() { return Err(refused(StatusCode::BAD_REQUEST, "empty_handoff", "There is nothing to hand off yet")); }
            (draft.map(str::to_string), Some(super::wire_seed::fit(whole, &source_adapter, &source.workspace.name)))
        } else {
            let seed = awui_harness::handoff::to_seed(&source.whole_items(), Some(source.title()), todos, None, None, running);
            let briefing = if writer_selected { writer_brief(&self.state, &source, &seed, body.get("writer")).await } else { None };
            let prompt = match briefing {
                Some((brief, harness)) => awui_harness::handoff::written_brief(&seed, &brief, &source_adapter, &harness, None, &source.workspace.name, draft),
                None => awui_harness::handoff::code_brief(&seed, &source_adapter, &source.workspace.name, draft).0,
            };
            if prompt.chars().count() > BRIEF_MAX { return Err(refused(StatusCode::PAYLOAD_TOO_LARGE, "brief_too_large", "The transfer's briefing exceeds its 32,000 character bound")); }
            (Some(prompt), None)
        };
        let landed = self.upload_bundle(&record.fingerprint, &target_repo, &bundle).await?;
        drop(cleanup);
        let adapter_id = body.get("harness").or_else(|| body.get("harnessId")).and_then(Value::as_str).unwrap_or(&source.harness_id);
        let workspace_id = awui_core::workspaces::workspace_id(Path::new(&landed.worktree));
        let open = SessionOpenRequest {
            harness_id: adapter_id.into(), workspace_id, workspace_path: landed.worktree.clone(), prompt,
            model: body.get("model").and_then(Value::as_str).map(str::to_string),
            thinking_level: body.get("thinkingLevel").and_then(Value::as_str).map(str::to_string),
            permission_mode: body.get("permissionMode").and_then(Value::as_str).map(str::to_string), read_only: false,
            client_request_id: Some(format!("continue-{}", snapshot.id)), continued_upload_id: Some(landed.upload_id.clone()), continuation_id: Some(landed.continuation_id.clone()), seed,
        };
        let opened = self.call_long::<_, SessionOpenResponse>(&record.fingerprint, LinkMethod::SessionOpen, &open, BUNDLE_TIMEOUT).await?;
        let session = opened.session_id.ok_or_else(|| refused(StatusCode::BAD_GATEWAY, "no_session", "The target could not identify the continued session"))?;
        let (proxy, _) = self.remotes.open(self, &super::public_id(&record), &session).await?;
        // The source chat says where it went; its notice carries the bring-back action so the web and Rune can offer it inline.
        source.note_with(&format!("Continued on {} · work in {}", record.name, landed.worktree), Some(&super::remote_chats::RemoteChats::chat_id(&proxy)), Some(json!({"kind": "bring-back"})));
        let mut lineage=source.lineage().unwrap_or_else(||json!({}));lineage["continuedSessionId"]=json!(session.clone());lineage["continuationId"]=json!(landed.continuation_id.clone());source.set_lineage(lineage);
        let source_native=source.session_id().map(|id|id.strip_prefix(&format!("{}:",source.harness_id)).unwrap_or(&id).to_string());
        if let Some(source_native)=source_native {
            self.state.handoff_sources().add(crate::handoff_source::SourceRecord{continuation_id:landed.continuation_id.clone(),source_chat_id:source.chat_id.clone(),source_harness:source.harness_id.clone(),source_native_id:source_native,cwd:source.workspace.path.clone(),from:source_adapter.clone(),computer:record.fingerprint.clone(),at:crate::security::now_ms()});
        }
        self.state.chats().announce(&source);
        if git_output(&repo, &["status", "--porcelain"]).await? != before_status || git_output(&repo, &["rev-parse", "HEAD"]).await? != before_head {
            return Err(refused(StatusCode::CONFLICT, "source_changed", "The source tree changed while continuing; the transferred ref is intact, please review it"));
        }
        Ok(json!({"chatId":super::remote_chats::RemoteChats::chat_id(&proxy),"snapshot":opened.attach.snapshot,"handoffRef":snapshot.reference,"worktree":landed.worktree,"head":snapshot.commit}))
    }

    pub fn set_test_bundle_cap(&self,cap:u64){*self.handoffs.lock().unwrap_or_else(|error|error.into_inner())=crate::computers::handoffs::Store::test_limits(cap,||0);}

    /// The target enforces the same bundle cap. Chunks remain below its frame limit and are ordered.
    async fn upload_bundle(&self, fingerprint: &str, repo: &str, bundle: &git::Bundle) -> Result<HandoffFinishResponse, ComputerError> {
        use base64::Engine as _;
        let begin = HandoffBeginRequest { repo_cwd: repo.into(), size: bundle.size, sha256: bundle.sha256.clone() };
        let opened = self.call_long::<_, HandoffBeginResponse>(fingerprint, LinkMethod::HandoffBegin, &begin, BUNDLE_TIMEOUT).await?;
        let mut file = tokio::fs::File::open(&bundle.file).await.map_err(|_| refused(StatusCode::INTERNAL_SERVER_ERROR, "bundle_missing", "The local bundle could not be read"))?;
        let mut index = 0;
        loop {
            let mut data = vec![0u8; UPLOAD_CHUNK_BYTES];
            let read = tokio::io::AsyncReadExt::read(&mut file, &mut data).await.map_err(|_| refused(StatusCode::INTERNAL_SERVER_ERROR, "bundle_missing", "The local bundle could not be read"))?;
            if read == 0 { break; }
            data.truncate(read);
            let chunk = HandoffChunkRequest { upload_id: opened.upload_id.clone(), index, data: base64::engine::general_purpose::STANDARD.encode(data) };
            if let Err(error) = self.call_long::<_, EmptyResponse>(fingerprint, LinkMethod::HandoffChunk, &chunk, BUNDLE_TIMEOUT).await {
                let _ = self.call_long::<_, EmptyResponse>(fingerprint, LinkMethod::HandoffAbort, &HandoffAbortRequest { upload_id: opened.upload_id }, BUNDLE_TIMEOUT).await;
                return Err(error);
            }
            index += 1;
        }
        self.call_long::<_, HandoffFinishResponse>(fingerprint, LinkMethod::HandoffFinish, &HandoffFinishRequest { upload_id: opened.upload_id }, BUNDLE_TIMEOUT).await
    }

    /// Bring back a ref to the remote HEAD. It never modifies the local worktree or its index.
    pub async fn bring_back(self: &Arc<Self>, chat_id: &str, body: Value) -> Result<Value, ComputerError> {
        let (computer,session)=self.remotes.remote_session(chat_id).await.ok_or_else(|| refused(StatusCode::NOT_FOUND, "not_continued", "Open a continued remote chat before bringing its work back"))?;
        let record=self.record_remote(&computer)?;
        let native_session=session.clone();
        if !record.outbound().is_some_and(|grant| grant.allows(Capability::FsRead)) { return Err(refused(StatusCode::FORBIDDEN, "not_granted", "The linked computer does not allow file reads")); }
        let source_chat=self.state.chats().list().into_iter().find(|chat|chat.lineage().is_some_and(|lineage|lineage["continuedSessionId"]==json!(session))).ok_or_else(||refused(StatusCode::NOT_FOUND,"not_continued","The continued session no longer belongs to a local source chat"))?;
        let local_repo=self.return_repo(&source_chat,&body).await?;
        let worktree=self.call_long::<_,ContinuationResponse>(&record.fingerprint,LinkMethod::HandoffContinued,&ContinuationRequest{session_id:native_session},BUNDLE_TIMEOUT).await?.worktree;
        let exported = self.call_long::<_, HandoffExportResponse>(&record.fingerprint, LinkMethod::HandoffExport, &HandoffExportRequest { worktree }, BUNDLE_TIMEOUT).await?;
        if exported.size > git::MAX_BUNDLE_BYTES { return Err(refused(StatusCode::PAYLOAD_TOO_LARGE, "bundle_too_large", "The linked computer's export exceeds 256 MiB")); }
        let direction = self.state.config().state_dir.join("link").join("incoming");
        tokio::fs::create_dir_all(&direction).await.map_err(|_| refused(StatusCode::INTERNAL_SERVER_ERROR, "scratch_failed", "Could not create the private return directory"))?;
        let file = direction.join(format!("{}.bundle", exported.export_id));
        let cleanup = FileCleanup(file.clone());
        let mut sink = tokio::fs::OpenOptions::new().write(true).create_new(true).open(&file).await.map_err(|_| refused(StatusCode::INTERNAL_SERVER_ERROR, "scratch_failed", "Could not create the return bundle"))?;
        let mut received = 0u64;
        let mut index = 0;
        loop {
            let page = self.call_long::<_, HandoffReadResponse>(&record.fingerprint, LinkMethod::HandoffRead, &HandoffReadRequest { export_id: exported.export_id.clone(), index }, BUNDLE_TIMEOUT).await?;
            use base64::Engine as _;
            let bytes = base64::engine::general_purpose::STANDARD.decode(&page.data).map_err(|_| refused(StatusCode::BAD_GATEWAY, "invalid_export", "The linked computer sent invalid export data"))?;
            received = received.saturating_add(bytes.len() as u64);
            if received > git::MAX_BUNDLE_BYTES || received > exported.size { return Err(refused(StatusCode::PAYLOAD_TOO_LARGE, "bundle_too_large", "The linked computer's export exceeded its declared or bounded size")); }
            tokio::io::AsyncWriteExt::write_all(&mut sink, &bytes).await.map_err(|_| refused(StatusCode::INTERNAL_SERVER_ERROR, "write_failed", "The return bundle could not be written"))?;
            if page.eof { break; }
            index += 1;
            if index > git::MAX_BUNDLE_BYTES / UPLOAD_CHUNK_BYTES as u64 + 2 { return Err(refused(StatusCode::BAD_GATEWAY, "invalid_export", "The export did not end within its bounded chunk count")); }
        }
        // Tokio's `write_all` returns while the last write is still on its way, and dropping the file does
        // not wait for it: without this the digest below could read a file missing its end.
        tokio::io::AsyncWriteExt::flush(&mut sink).await.map_err(|_| refused(StatusCode::INTERNAL_SERVER_ERROR, "write_failed", "The return bundle could not be written"))?;
        drop(sink);
        if received != exported.size { return Err(refused(StatusCode::BAD_GATEWAY, "truncated_export", format!("The export delivered {received} of {} bytes", exported.size))); }
        if git::sha256(&file).await.map_err(|error| refused(StatusCode::INTERNAL_SERVER_ERROR, "hash_failed", error.to_string()))? != exported.sha256 { return Err(refused(StatusCode::BAD_GATEWAY, "digest_mismatch", "The export did not match its declared digest")); }
        let reference = git::fetch_return(&local_repo, &file, &record.fingerprint, &exported.head).await.map_err(|error| refused(StatusCode::UNPROCESSABLE_ENTITY, "return_refused", error.to_string()))?;
        drop(cleanup);
        Ok(json!({"ref":reference,"head":exported.head,"size":exported.size}))
    }

    /// Resolve the destination from the recorded source chat before any remote export. A path in a
    /// different repository cannot read its bundle or write a return ref, even inside a granted root.
    async fn return_repo(&self, source: &awui_harness::chats::Chat, body: &Value) -> Result<PathBuf, ComputerError> {
        let workspace = awui_core::platform::real_path(&source.workspace.path).map_err(|_| refused(StatusCode::NOT_FOUND, "workspace_missing", "The source chat's workspace no longer exists"))?;
        if !self.state.workspaces().root_list().iter().any(|root| workspace.starts_with(root)) {
            return Err(refused(StatusCode::FORBIDDEN, "folder_refused", "The returned ref must stay in the source chat's configured workspace roots"));
        }
        let source_repo = git::repository_root(&workspace).await.map_err(|error| refused(StatusCode::UNPROCESSABLE_ENTITY, "workspace_unsupported", error.to_string()))?;
        let source_repo = awui_core::platform::real_path(&source_repo).map_err(|_| refused(StatusCode::NOT_FOUND, "repo_missing", "The source repository no longer exists"))?;
        if !self.state.workspaces().root_list().iter().any(|root| source_repo.starts_with(root)) {
            return Err(refused(StatusCode::FORBIDDEN, "folder_refused", "The returned ref must stay in the source repository's configured workspace roots"));
        }
        let requested = body.get("repo").or_else(|| body.get("targetRepo")).and_then(Value::as_str).map(PathBuf::from).unwrap_or_else(|| workspace.clone());
        let requested = awui_core::platform::real_path(&requested).map_err(|_| refused(StatusCode::BAD_REQUEST, "repo_missing", "The local repository does not exist"))?;
        let requested_repo = git::repository_root(&requested).await.map_err(|error| refused(StatusCode::UNPROCESSABLE_ENTITY, "workspace_unsupported", error.to_string()))?;
        let requested_repo = awui_core::platform::real_path(&requested_repo).map_err(|_| refused(StatusCode::NOT_FOUND, "repo_missing", "The local repository no longer exists"))?;
        if requested_repo != source_repo || !requested.starts_with(&source_repo) {
            return Err(refused(StatusCode::FORBIDDEN, "folder_refused", "The returned ref must stay in the source chat's repository"));
        }
        Ok(source_repo)
    }
}

fn requested_repo(body: &Value) -> Option<PathBuf> { body.get("sourceRepo").or_else(|| body.get("repo")).and_then(Value::as_str).map(PathBuf::from) }
async fn git_output(repo: &Path, args: &[&str]) -> Result<String, ComputerError> {
    let args = args.iter().map(|arg| (*arg).to_string()).collect::<Vec<_>>();
    let out = awui_core::git::run(Path::new("git"), repo, &args, awui_core::git::Options { timeout: Duration::from_secs(30), index_file: None, ..Default::default() }).await.map_err(|error| refused(StatusCode::UNPROCESSABLE_ENTITY, "workspace_unsupported", error.to_string()))?;
    Ok(awui_core::git::text(&out).trim().to_string())
}
struct Scratch(PathBuf);
impl Drop for Scratch { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
struct FileCleanup(PathBuf);
impl Drop for FileCleanup { fn drop(&mut self) { let _ = std::fs::remove_file(&self.0); } }

impl Computers {
    pub(super) async fn call_long<P: serde::Serialize, R: serde::de::DeserializeOwned>(&self, id: &str, method: LinkMethod, params: &P, timeout: Duration) -> Result<R, ComputerError> {
        self.held_back(id, method)?;
        let rpc = self.connection(id)?;
        let request = rpc.request_typed(method, params);
        match tokio::time::timeout(timeout, request).await {
            Ok(Ok(reply)) => Ok(reply),
            Ok(Err(error)) => Err(ComputerError::new(StatusCode::BAD_GATEWAY, "link_call_failed", match &error { awui_link::rpc::RpcError::Link(link) => format!("{}: {}", link.code.as_str(), link.message), _ => error.to_string() })),
            Err(_) => Err(ComputerError::new(StatusCode::GATEWAY_TIMEOUT, "link_call_timeout", "The linked computer did not answer this transfer in time")),
        }
    }
}

pub async fn continue_chat(State(state): State<AppState>, HttpPath((chat_id, computer)): HttpPath<(String, String)>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") { return refusal; }
    let body = match object_body(req, 32 * 1024).await { Ok(body) => body, Err(response) => return response };
    let Some(service) = state.computers().cloned() else { return error_response(StatusCode::NOT_FOUND, "computers_off", "Linked computers are not enabled", None) };
    match service.continue_chat(&chat_id, &computer, body).await { Ok(response) => (StatusCode::CREATED, Json(response)).into_response(), Err(error) => error.into_response() }
}
pub async fn bring_back(State(state): State<AppState>, HttpPath(chat_id): HttpPath<String>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.write") { return refusal; }
    let body = match object_body(req, 32 * 1024).await { Ok(body) => body, Err(response) => return response };
    let Some(service) = state.computers().cloned() else { return error_response(StatusCode::NOT_FOUND, "computers_off", "Linked computers are not enabled", None) };
    match service.bring_back(&chat_id, body).await { Ok(response) => Json(response).into_response(), Err(error) => error.into_response() }
}

async fn writer_brief(state: &AppState, source: &std::sync::Arc<awui_harness::chats::Chat>, seed: &awui_harness::handoff::Seed, choice: Option<&Value>) -> Option<(String, String)> {
    let harness = choice.and_then(|value| value.get("harness").and_then(Value::as_str)).unwrap_or(&source.harness_id);
    let adapter = state.adapter_for(harness)?;
    if !adapter.capabilities().supports_read_only_open { return None; }
    let writer = state.chats().create_read_only(adapter.as_ref(), source.workspace.clone());
    writer.hide();
    writer.mark_purpose();
    if let Some(model) = choice.and_then(|value| value.get("model")).and_then(Value::as_str) { let _ = writer.set_config(&json!({"model":model})); }
    writer.send(&awui_harness::handoff::writer_prompt(seed, adapter.display_name(), &source.workspace.name));
    let deadline = std::time::Instant::now() + Duration::from_secs(120);
    let result = loop {
        if matches!(writer.status(), awui_harness::chats::Status::Idle | awui_harness::chats::Status::Error | awui_harness::chats::Status::Disposed) {
            let answer = writer.items().into_iter().rev().find(|item| item.get("kind").and_then(Value::as_str) == Some("assistant"));
            let text = answer.as_ref().and_then(|item| item.get("text").and_then(Value::as_str)).unwrap_or("");
            break (awui_harness::handoff::briefing_problem(text).is_none()).then(|| (awui_harness::handoff::cut_briefing(text.trim()), adapter.display_name().to_string()));
        }
        if std::time::Instant::now() > deadline || !writer.pending_requests().is_empty() { break None; }
        tokio::time::sleep(Duration::from_millis(25)).await;
    };
    writer.abort(); writer.dispose("Continuation brief written"); state.chats().remove(&writer.chat_id);
    result
}

fn refused(status: StatusCode, code: &'static str, message: impl Into<String>) -> ComputerError { ComputerError::new(status, code, message) }
