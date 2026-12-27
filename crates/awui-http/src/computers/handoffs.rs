//! Target-owned continue-on uploads and bring-back exports.
//! File size, identity, grammar, chunk order, and count limits are enforced again here on arrival.
//! Temporary bundle bytes live only under this target's private link state directory.

use std::{collections::HashMap, path::{Path, PathBuf}};

use base64::Engine as _;
use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _, AsyncWriteExt as _};
use awui_core::bundle as git;
use awui_link::protocol::*;

use super::local_host::{LocalComputerHost, refusal};

pub const MAX_UPLOADS_PER_COMPUTER: usize = 2;
pub const UPLOAD_REAP_MS: i64 = 15 * 60 * 1_000;
pub const EXPORT_TTL_MS: i64 = UPLOAD_REAP_MS;
const BEGINS_PER_MINUTE: usize = 10;

#[derive(Clone, Default)]
pub(crate) struct Store {
    pub(crate) inner: std::sync::Arc<tokio::sync::Mutex<Inner>>,
}
#[derive(Default)]
pub(crate) struct Inner {
    uploads: HashMap<String, Upload>,
    exports: HashMap<String, Export>,
    begins: HashMap<String, Vec<i64>>,
    landed: HashMap<String, Landed>,
    clock: Option<Clock>,
    cap: Option<u64>,
}
type Clock = std::sync::Arc<dyn Fn() -> i64 + Send + Sync>;
pub(crate) struct Upload { owner: String, repo: PathBuf, file: PathBuf, size: u64, sha256: String, next: u64, written: u64, pub(crate) started: i64 }
struct Landed { owner: String, worktree: PathBuf }
pub(crate) struct Export { owner: String, file: PathBuf, size: u64, next: u64, created: i64 }

impl Store {
    /// Test-only way to shrink the target's cap without allocating a 256 MiB repository.
    pub(crate) fn test_limits(cap: u64, clock: impl Fn() -> i64 + Send + Sync + 'static) -> Self {
        let store = Self::default();
        if let Ok(mut inner) = store.inner.try_lock() { inner.cap = Some(cap); inner.clock = Some(std::sync::Arc::new(clock)); }
        store
    }
    async fn cap(&self) -> u64 { self.inner.lock().await.cap.unwrap_or(git::MAX_BUNDLE_BYTES) }
    async fn now(&self) -> i64 { self.inner.lock().await.clock.clone().map_or_else(now_ms, |clock| clock()) }
    pub(crate) async fn reap_now(&self) { let now=self.now().await;let mut inner=self.inner.lock().await;Self::reap(&mut inner,now).await; }
    pub(crate) async fn sweep(&self, state_dir: &Path, now: i64, keep_ms: i64) -> Result<git::Sweep, git::Error> {
        git::sweep(&records_file(state_dir), now, keep_ms, None, false).await
    }
    fn directory(state_dir: &Path) -> PathBuf { state_dir.join("link").join("handoff") }
    fn fresh_id() -> String { format!("ho_{}", rand::random::<[u8; 8]>().iter().map(|byte| format!("{byte:02x}")).collect::<String>()) }
    async fn reap(inner: &mut Inner, now: i64) {
        let uploads = inner.uploads.values().filter(|upload| now.saturating_sub(upload.started) > UPLOAD_REAP_MS).map(|upload| upload.file.clone()).collect::<Vec<_>>();
        let exports = inner.exports.values().filter(|export| now.saturating_sub(export.created) > EXPORT_TTL_MS).map(|export| export.file.clone()).collect::<Vec<_>>();
        inner.uploads.retain(|_, upload| now.saturating_sub(upload.started) <= UPLOAD_REAP_MS);
        inner.exports.retain(|_, export| now.saturating_sub(export.created) <= EXPORT_TTL_MS);
        for file in uploads.into_iter().chain(exports) { let _ = tokio::fs::remove_file(file).await; }
    }
}
fn now_ms() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.as_millis() as i64) }
fn records_file(state_dir: &Path) -> PathBuf { state_dir.join("link").join("handoffs.json") }

impl LocalComputerHost {
    pub(crate) fn handoffs(&self) -> Result<Store, LinkError> { self.state.computers().map(|service| service.handoffs.lock().unwrap_or_else(|error|error.into_inner()).clone()).ok_or_else(|| refusal(ErrorCode::Conflict, "Linked-computer handoffs are unavailable")) }
    async fn repo(&self, requested: &str, capability: Capability, method: &str) -> Result<PathBuf, LinkError> {
        let path = super::asks::require_path(&self.state, &self.grant, self.caller.as_deref(), capability, method, Path::new(requested)).await?;
        if !tokio::fs::metadata(&path).await.is_ok_and(|metadata| metadata.is_dir()) { return Err(refusal(ErrorCode::Forbidden, "the requested repository is not an existing directory")); }
        let root = git::repository_root(&path).await.map_err(|_| refusal(ErrorCode::Forbidden, "the requested repository is not a git work tree"))?;
        let top = super::asks::require_path(&self.state, &self.grant, self.caller.as_deref(), capability, method, &root).await?;
        if awui_core::platform::real_path_async(&root).await.ok() != awui_core::platform::real_path_async(&top).await.ok() { return Err(refusal(ErrorCode::Forbidden, "the requested repository's toplevel changed")); }
        Ok(root)
    }
    pub(crate) async fn handoff_begin_call(&self, request: HandoffBeginRequest) -> Result<HandoffBeginResponse, LinkError> {
        self.require(Capability::TaskRun)?;
        let caller = self.handoffs().and_then(|_| Self::caller_of(self))?;
        let repo = self.repo(&request.repo_cwd, Capability::FsWrite, "handoff.begin").await?;
        let store = self.handoffs()?;
        let cap = store.cap().await;
        if request.size == 0 || request.size > cap { return Err(refusal(ErrorCode::Limit, format!("a handoff bundle is bounded to {cap} bytes; this one claims {}", request.size))); }
        if request.sha256.len() != 64 || !request.sha256.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)) { return Err(refusal(ErrorCode::InvalidParams, "sha256 must be 64 lowercase hex characters")); }
        let now = store.now().await;
        self.handoff_pace(&caller, now).await?;
        let records = records_file(&self.state.config().state_dir);
        if git::live_count(&records, &caller, &repo).await >= git::MAX_TREES_PER_COMPUTER {
            let _ = git::sweep(&records, now, git::DEFAULT_KEEP_MS, Some(&repo), false).await;
            if git::live_count(&records, &caller, &repo).await >= git::MAX_TREES_PER_COMPUTER { return Err(refusal(ErrorCode::Limit, "this computer already holds 10 continue-on worktrees in this repository; prune its clean old trees first")); }
        }
        let directory = Store::directory(&self.state.config().state_dir);
        tokio::fs::create_dir_all(&directory).await.map_err(|_| refusal(ErrorCode::InternalError, "the handoff scratch directory could not be created"))?;
        awui_core::state::set_dir_private(&directory).await;
        let id = Store::fresh_id();
        let file = directory.join(format!("{id}.part"));
        let upload = Upload { owner: caller.clone(), repo, file: file.clone(), size: request.size, sha256: request.sha256, next: 0, written: 0, started: now };
        let mut inner = store.inner.lock().await;
        Store::reap(&mut inner, now).await;
        if inner.uploads.values().filter(|upload| upload.owner == caller).count() >= MAX_UPLOADS_PER_COMPUTER { return Err(refusal(ErrorCode::Limit, "this computer already holds two open handoff uploads")); }
        let mut options = tokio::fs::OpenOptions::new(); options.write(true).create_new(true);
        #[cfg(unix)]
        { options.mode(0o600).custom_flags(libc::O_NOFOLLOW); }
        options.open(&file).await.map_err(|_| refusal(ErrorCode::InternalError, "the handoff part file could not be created"))?;
        inner.uploads.insert(id.clone(), upload);
        Ok(HandoffBeginResponse { upload_id: id })
    }
    async fn handoff_pace(&self, caller: &str, now: i64) -> Result<(), LinkError> {
        let store = self.handoffs()?;
        let mut inner = store.inner.lock().await;
        let begins = inner.begins.entry(caller.into()).or_default();
        begins.retain(|at| now.saturating_sub(*at) < 60_000);
        if begins.len() >= BEGINS_PER_MINUTE { return Err(refusal(ErrorCode::Limit, "this computer already began ten handoffs in the last minute")); }
        begins.push(now);
        Ok(())
    }
    pub(crate) async fn handoff_chunk_call(&self, request: HandoffChunkRequest) -> Result<EmptyResponse, LinkError> {
        self.require(Capability::FsWrite)?;
        let caller = Self::caller_of(self)?;
        if request.data.len() > MAX_FS_BYTES.div_ceil(3) * 4 + 4 { return Err(refusal(ErrorCode::Limit, "one handoff chunk is bounded to 512 KiB")); }
        let bytes = base64::engine::general_purpose::STANDARD.decode(&request.data).map_err(|_| refusal(ErrorCode::InvalidParams, "handoff chunks use standard base64"))?;
        if bytes.len() > MAX_FS_BYTES { return Err(refusal(ErrorCode::Limit, "one handoff chunk is bounded to 512 KiB")); }
        let store = self.handoffs()?;
        let now = store.now().await;
        let mut inner = store.inner.lock().await;
        Store::reap(&mut inner, now).await;
        let Some(upload) = inner.uploads.get_mut(&request.upload_id) else { return Err(refusal(ErrorCode::NotFound, "no such upload is open for this computer")); };
        if upload.owner != caller { return Err(refusal(ErrorCode::NotFound, "no such upload is open for this computer")); }
        if upload.next != request.index { return Err(refusal(ErrorCode::InvalidParams, format!("handoff chunks must arrive in order: expected index {}, not {}", upload.next, request.index))); }
        if upload.written.saturating_add(bytes.len() as u64) > upload.size {
            let file = upload.file.clone(); inner.uploads.remove(&request.upload_id); let _ = tokio::fs::remove_file(file).await;
            return Err(refusal(ErrorCode::InvalidParams, "this chunk would exceed the upload's declared size"));
        }
        let file = upload.file.clone();
        let offset = upload.written;
        upload.next += 1; upload.written += bytes.len() as u64;
        let mut options = tokio::fs::OpenOptions::new(); options.write(true);
        let result = async {
            let mut file = options.open(file).await.map_err(|_| refusal(ErrorCode::InternalError, "the handoff chunk could not be written"))?;
            file.seek(std::io::SeekFrom::Start(offset)).await.map_err(|_| refusal(ErrorCode::InternalError, "the handoff chunk could not be positioned"))?;
            file.write_all(&bytes).await.map_err(|_| refusal(ErrorCode::InternalError, "the handoff chunk could not be written"))?;
            file.sync_all().await.map_err(|_| refusal(ErrorCode::InternalError, "the handoff chunk could not be synced"))?;
            Ok(())
        }.await;
        if result.is_err() { inner.uploads.remove(&request.upload_id); }
        result.map(|_: ()| EmptyResponse {})
    }
    pub(crate) async fn handoff_abort_call(&self, request: HandoffAbortRequest) -> Result<EmptyResponse, LinkError> {
        self.require(Capability::FsWrite)?;
        let caller = Self::caller_of(self)?;
        let store = self.handoffs()?;
        let mut inner = store.inner.lock().await;
        let Some(upload) = inner.uploads.get(&request.upload_id).filter(|upload| upload.owner == caller) else { return Err(refusal(ErrorCode::NotFound, "no such upload is open for this computer")); };
        let file = upload.file.clone();
        inner.uploads.remove(&request.upload_id);
        let _ = tokio::fs::remove_file(file).await;
        Ok(EmptyResponse {})
    }
    pub(crate) async fn handoff_finish_call(&self, request: HandoffFinishRequest) -> Result<HandoffFinishResponse, LinkError> {
        self.require(Capability::FsWrite)?;
        let caller = Self::caller_of(self)?;
        let store = self.handoffs()?;
        let mut inner = store.inner.lock().await;
        let Some(upload) = inner.uploads.remove(&request.upload_id) else { return Err(refusal(ErrorCode::NotFound, "no such upload is open for this computer")); };
        if upload.owner != caller { return Err(refusal(ErrorCode::NotFound, "no such upload is open for this computer")); }
        // During the verified git work the upload no longer holds a resumable slot. Its part file
        // is deleted on every return path; an interrupted finish is retried as a fresh upload.
        let file = upload.file.clone();
        let result = async {
            if upload.written != upload.size { return Err(refusal(ErrorCode::InvalidParams, format!("size mismatch: the upload claims {} bytes and received {}", upload.size, upload.written))); }
            if git::sha256(&file).await.map_err(|_| refusal(ErrorCode::InternalError, "the handoff could not be hashed"))? != upload.sha256 { return Err(refusal(ErrorCode::Forbidden, "sha256 mismatch: the received bundle does not match its declared digest")); }
            let (worktree, reference) = git::receive_handoff(&upload.repo, &file).await.map_err(|error| refusal(ErrorCode::Forbidden, format!("the handoff could not land: {error}")))?;
            Ok((worktree, reference))
        }.await;
        drop(inner);
        let _ = tokio::fs::remove_file(&file).await;
        let (worktree, reference) = result?;
        let upload_id=request.upload_id.clone();
        let id = reference.strip_prefix("refs/awui/handoff/").expect("validated handoff ref").to_string();
        let record = git::Record { id: id.clone(), computer: caller.clone(), repo: upload.repo, worktree: worktree.clone(), reference, created_at: store.now().await };
        let mut records = git::read_records(&records_file(&self.state.config().state_dir)).await.unwrap_or_default();
        records.retain(|known| known.id != record.id);
        records.push(record.clone());
        // A landed worktree is valid even if its bookkeeping write fails. Never delete work to hide that.
        let _ = git::write_records(&records_file(&self.state.config().state_dir), records).await;
        store.inner.lock().await.landed.insert(upload_id.clone(),Landed{owner:caller,worktree:worktree.clone()});
        Ok(HandoffFinishResponse { worktree: worktree.to_string_lossy().into_owned(), upload_id, continuation_id:id.into() })
    }

    pub(crate) async fn continued_workspace(&self, request:&SessionOpenRequest)->Result<Option<PathBuf>,LinkError> {
        let Some(id)=request.continued_upload_id.as_deref() else {
            return Self::caller_of(self).map(|_|None);
        };
        self.require(Capability::FsWrite)?;
        let caller=Self::caller_of(self)?;
        if request.continuation_id.as_deref().is_none_or(|id|id.is_empty()) {return Err(refusal(ErrorCode::InvalidParams,"A continuation requires its target-issued id"));}
        let landed={self.handoffs()?.inner.lock().await.landed.get(id).filter(|landed|landed.owner==caller).map(|landed|landed.worktree.clone())}.ok_or_else(||refusal(ErrorCode::Forbidden,"that continue-on worktree was not created for this computer"))?;
        if Path::new(&request.workspace_path)!=landed {return Err(refusal(ErrorCode::Forbidden,"session.open must use the worktree selected by handoff.finish"));}
        Ok(Some(landed.clone()))
    }
    pub(crate) async fn continued_record_for_read(&self,id:&str)->Result<String,LinkError> {
        let caller=Self::caller_of(self)?;
        let records=git::read_records(&records_file(&self.state.config().state_dir)).await.map_err(|_|refusal(ErrorCode::NotFound,"that continuation record is not available"))?;
        let record=records.into_iter().find(|record|record.id==id&&record.computer==caller).ok_or_else(||refusal(ErrorCode::NotFound,"that continuation record is not available"))?;
        let worktree=self.repo(&record.worktree.to_string_lossy(),Capability::FsRead,"handoff.continued").await?;
        if worktree!=record.worktree {return Err(refusal(ErrorCode::Forbidden,"the continuation record is outside its managed worktree location"));}
        Ok(worktree.to_string_lossy().into_owned())
    }
    pub(crate) async fn handoff_export_call(&self, request: HandoffExportRequest) -> Result<HandoffExportResponse, LinkError> {
        self.require(Capability::FsRead)?;
        let caller = Self::caller_of(self)?;
        let records=git::read_records(&records_file(&self.state.config().state_dir)).await.unwrap_or_default();
        let requested=Path::new(&request.worktree);
        if !records.iter().any(|record|record.computer==caller&&record.worktree==requested) {return Err(refusal(ErrorCode::Forbidden,"only a worktree created for this computer may be exported"));}
        let worktree = self.repo(&request.worktree, Capability::FsRead, "handoff.export").await?;
        let store = self.handoffs()?;
        let directory = Store::directory(&self.state.config().state_dir);
        let bundle = git::create_export(&worktree, &directory, store.cap().await).await.map_err(|error| refusal(ErrorCode::Limit, error.to_string()))?;
        let id = Store::fresh_id();
        let file = directory.join(format!("{id}.export"));
        tokio::fs::rename(&bundle.file, &file).await.map_err(|_| refusal(ErrorCode::InternalError, "the export could not be recorded"))?;
        let head = git::head(&worktree).await.map_err(|_| refusal(ErrorCode::Forbidden, "the worktree has no commits to export"))?;
        let export = Export { owner: caller, file, size: bundle.size, next: 0, created: store.now().await };
        store.inner.lock().await.exports.insert(id.clone(), export);
        Ok(HandoffExportResponse { export_id: id, size: bundle.size, sha256: bundle.sha256, head })
    }
    pub(crate) async fn handoff_read_call(&self, request: HandoffReadRequest) -> Result<HandoffReadResponse, LinkError> {
        self.require(Capability::FsRead)?;
        let caller = Self::caller_of(self)?;
        let store = self.handoffs()?;
        let now = store.now().await;
        let mut inner = store.inner.lock().await;
        Store::reap(&mut inner, now).await;
        let Some(export) = inner.exports.get_mut(&request.export_id).filter(|export| export.owner == caller) else { return Err(refusal(ErrorCode::NotFound, "no such export is open for this computer")); };
        if export.next != request.index { return Err(refusal(ErrorCode::InvalidParams, format!("export chunks must arrive in order: expected index {}, not {}", export.next, request.index))); }
        let offset = export.next.saturating_mul(MAX_FS_BYTES as u64);
        let want = export.size.saturating_sub(offset).min(MAX_FS_BYTES as u64) as usize;
        let mut data = vec![0u8; want];
        let mut file = tokio::fs::File::open(&export.file).await.map_err(|_| refusal(ErrorCode::InternalError, "the export could not be read"))?;
        file.seek(std::io::SeekFrom::Start(offset)).await.map_err(|_| refusal(ErrorCode::InternalError, "the export offset could not be selected"))?;
        let read = file.read(&mut data).await.map_err(|_| refusal(ErrorCode::InternalError, "the export could not be read"))?;
        data.truncate(read);
        export.next += 1;
        let eof = offset.saturating_add(read as u64) >= export.size;
        let file = export.file.clone();
        if eof { inner.exports.remove(&request.export_id); let _ = tokio::fs::remove_file(file).await; }
        Ok(HandoffReadResponse { data: base64::engine::general_purpose::STANDARD.encode(data), eof })
    }

    /// `handoff.source`: the source chat a continuation names, only for the computer it was made for.
    pub(crate) async fn handoff_source_call(&self, request: HandoffSourceRequest) -> Result<HandoffSourceResponse, LinkError> {
        self.require(Capability::SessionsRead)?;
        let caller = Self::caller_of(self)?;
        let id = request.continuation_id.trim();
        if id.is_empty() || id.len() > 128 { return Err(refusal(ErrorCode::InvalidParams, "continuationId must be 1-128 characters")); }
        let Some(record) = self.state.handoff_sources().for_computer(id, &caller) else {
            return Err(refusal(ErrorCode::Forbidden, "This computer has no continuation with that id for the calling computer"));
        };
        let items = if let Some(live) = self.state.chats().live_for(&record.source_harness, &record.source_native_id) {
            live.whole_items()
        } else {
            let Some(adapter) = self.state.adapter_for(&record.source_harness) else {
                return Err(refusal(ErrorCode::NotFound, "The conversation this chat came from can no longer be read"));
            };
            let cwd = PathBuf::from(&record.cwd);
            let native = record.source_native_id.clone();
            let read = tokio::task::spawn_blocking(move || crate::handoff_source::stored_conversation(adapter.as_ref(), &cwd, &native)).await.ok();
            let Some(items) = read.filter(|items| !items.is_empty()) else {
                return Err(refusal(ErrorCode::NotFound, "The conversation this chat came from can no longer be read"));
            };
            items
        };
        let turn = request.turn.map(|turn| usize::try_from(turn).unwrap_or(usize::MAX));
        let before = request.page.map(|page| usize::try_from(page).unwrap_or(usize::MAX));
        let limit = request.limit.map(|limit| usize::try_from(limit).unwrap_or(usize::MAX));
        let answer = crate::handoff_source::answer(&items, &record.from, turn, before, limit).map_err(|crate::handoff_source::AnswerError::NoSuchTurn(turn)| {
            refusal(ErrorCode::NotFound, format!("The conversation has no turn {turn}"))
        })?;
        let text = answer.text;
        let wire_ok = serde_json::to_vec(&HandoffSourceResponse { text: text.clone(), items: answer.items.clone(), truncated: answer.truncated }).map_or(usize::MAX, |bytes| bytes.len()) <= MAX_SOURCE_BYTES;
        if !wire_ok { return Err(refusal(ErrorCode::Limit, "One handoff.source answer is bounded to 640 KiB")); }
        Ok(HandoffSourceResponse { text, items: answer.items, truncated: answer.truncated })
    }
}
