//! Target-side linked filesystem methods. Paths name entries, never symlink referents.
//! Reads use O_NOFOLLOW and identity checks; writes are private temp files, fsynced and renamed.
//! The target owns all limits, including 32 writes in a sliding minute per authenticated computer.

use std::{collections::{HashMap, VecDeque}, path::{Path, PathBuf}, sync::{Arc, Mutex}};
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};

use base64::Engine as _;
use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _, AsyncWriteExt as _};
use awui_link::protocol::*;

use super::local_host::{LocalComputerHost, refusal};

const READ_DEFAULT: usize = MAX_FS_BYTES;
const LIST_DEFAULT: usize = 500;
const MAX_SCAN_ENTRIES: usize = 10_000;
const WRITES_PER_MINUTE: usize = 32;

#[derive(Clone)]
pub(crate) struct WritePace {
    calls: Arc<Mutex<HashMap<String, VecDeque<i64>>>>,
    clock: Arc<dyn Fn() -> i64 + Send + Sync>,
}
impl Default for WritePace { fn default() -> Self { Self { calls: Arc::new(Mutex::new(HashMap::new())), clock: Arc::new(now_ms) } } }
impl WritePace {
    #[cfg(test)]
    pub(crate) fn with_clock(clock: Arc<dyn Fn() -> i64 + Send + Sync>) -> Self { Self { calls: Default::default(), clock } }
    fn take(&self, caller: &str) -> Result<(), LinkError> {
        let now = (self.clock)();
        let mut calls = self.calls.lock().unwrap_or_else(|error| error.into_inner());
        let call = calls.entry(caller.into()).or_default();
        while call.front().is_some_and(|at| now.saturating_sub(*at) >= 60_000) { call.pop_front(); }
        if call.len() >= WRITES_PER_MINUTE { return Err(refusal(ErrorCode::Limit, "This computer already wrote 32 files in the last minute")); }
        call.push_back(now);
        Ok(())
    }
}
fn now_ms() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.as_millis() as i64) }

impl LocalComputerHost {
    async fn entry(&self, path: &Path, capability: Capability, method: &str) -> Result<PathBuf, LinkError> {
        if path.as_os_str().is_empty() || !path.is_absolute() || path.as_os_str().len() > 4096 {
            return Err(refusal(ErrorCode::InvalidParams, "A linked filesystem path must be an absolute path of at most 4096 bytes"));
        }
        // Resolve the named entry itself for confinement, then resolve the parent separately. An
        // fs.stat may describe a final symlink, but reads and writes never follow that component.
        let full = super::asks::require_path(&self.state, &self.grant, self.caller.as_deref(), capability, method, path).await?;
        let parent = path.parent().unwrap_or(path);
        let above = super::asks::require_path(&self.state, &self.grant, self.caller.as_deref(), capability, method, parent).await?;
        let name = path.file_name().map(std::ffi::OsString::from).or_else(|| full.file_name().map(std::ffi::OsString::from));
        match name { Some(name) if parent != path => Ok(above.join(name)), _ => Ok(full) }
    }

    pub(crate) async fn fs_stat_call(&self, request: FsStatRequest) -> Result<FsStatResponse, LinkError> {
        self.require(Capability::FsRead)?;
        let path = self.entry(Path::new(&request.path), Capability::FsRead, "fs.stat").await?;
        let metadata = tokio::fs::symlink_metadata(&path).await.map_err(|error| fs_error(error, ErrorCode::NotFound, "the path could not be inspected"))?;
        Ok(stat(&metadata))
    }

    pub(crate) async fn fs_list_call(&self, request: FsListRequest) -> Result<FsListResponse, LinkError> {
        self.require(Capability::FsRead)?;
        if request.limit == Some(0) || request.limit.is_some_and(|limit| limit > MAX_FS_ENTRIES) { return Err(refusal(ErrorCode::InvalidParams, "fs.list's limit must be between 1 and 1000")); }
        let path = self.entry(Path::new(&request.path), Capability::FsRead, "fs.list").await?;
        let metadata = tokio::fs::symlink_metadata(&path).await.map_err(|error| fs_error(error, ErrorCode::NotFound, "the directory could not be inspected"))?;
        if !metadata.is_dir() { return Err(refusal(ErrorCode::Forbidden, "fs.list lists a directory and never follows the final symlink")); }
        let mut entries = Vec::new();
        let mut reader = tokio::fs::read_dir(&path).await.map_err(|error| fs_error(error, ErrorCode::Forbidden, "the directory could not be listed"))?;
        while entries.len() < MAX_SCAN_ENTRIES {
            let Some(entry) = reader.next_entry().await.map_err(|error| fs_error(error, ErrorCode::InternalError, "the directory could not be listed"))? else { break };
            let kind = entry.file_type().await.map(entry_kind).unwrap_or(FsEntryType::Other);
            let size = tokio::fs::symlink_metadata(entry.path()).await.map_or(0, |metadata| metadata.len());
            let name = entry.file_name().into_string().map_err(|_| refusal(ErrorCode::InvalidParams, "A linked filename must be valid UTF-8"))?;
            entries.push(FsListEntry { name, kind, size });
        }
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        let limit = request.limit.unwrap_or(LIST_DEFAULT);
        let truncated = entries.len() > limit || entries.len() >= MAX_SCAN_ENTRIES;
        entries.truncate(limit);
        Ok(FsListResponse { entries, truncated })
    }

    pub(crate) async fn fs_read_call(&self, request: FsReadRequest) -> Result<FsReadResponse, LinkError> {
        self.require(Capability::FsRead)?;
        request.validate()?;
        let path = self.entry(Path::new(&request.path), Capability::FsRead, "fs.read").await?;
        let before = tokio::fs::symlink_metadata(&path).await.map_err(|error| fs_error(error, ErrorCode::NotFound, "the file could not be inspected"))?;
        if before.file_type().is_symlink() { return Err(refusal(ErrorCode::Forbidden, "fs.read never follows the final symlink")); }
        if !before.is_file() { return Err(refusal(ErrorCode::Forbidden, "fs.read reads regular files only")); }
        let mut options = tokio::fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            options.custom_flags(libc::O_NOFOLLOW);
        }
        let mut file = options.open(&path).await.map_err(|error| fs_error(error, ErrorCode::Forbidden, "the file could not be opened without following links"))?;
        let opened = file.metadata().await.map_err(|error| fs_error(error, ErrorCode::Forbidden, "the opened file could not be inspected"))?;
        #[cfg(unix)]
        if std::os::unix::fs::MetadataExt::dev(&before) != std::os::unix::fs::MetadataExt::dev(&opened) || std::os::unix::fs::MetadataExt::ino(&before) != std::os::unix::fs::MetadataExt::ino(&opened) {
            return Err(refusal(ErrorCode::Conflict, "the file was replaced while it was being opened"));
        }
        if !opened.is_file() { return Err(refusal(ErrorCode::Forbidden, "fs.read reads regular files only")); }
        let offset = request.offset.unwrap_or(0);
        let size = opened.len();
        if offset >= size { return Ok(FsReadResponse { data: String::new(), size, eof: true }); }
        file.seek(std::io::SeekFrom::Start(offset)).await.map_err(|error| fs_error(error, ErrorCode::InternalError, "the file offset could not be selected"))?;
        let length = request.length.unwrap_or(READ_DEFAULT).min((size - offset) as usize);
        let mut data = vec![0u8; length];
        let read = file.read(&mut data).await.map_err(|error| fs_error(error, ErrorCode::InternalError, "the file could not be read"))?;
        data.truncate(read);
        let eof = offset.saturating_add(read as u64) >= size;
        Ok(FsReadResponse { data: base64::engine::general_purpose::STANDARD.encode(data), size, eof })
    }

    pub(crate) async fn fs_write_call(&self, request: FsWriteRequest) -> Result<FsWriteResponse, LinkError> {
        self.require(Capability::FsWrite)?;
        // A failed write spends a slot too: a caller cannot keep retrying a costly operation for free.
        self.pace().take(self.caller.as_deref().unwrap_or("unknown"))?;
        if request.data.len() > MAX_FS_BYTES.div_ceil(3) * 4 + 4 { return Err(refusal(ErrorCode::Limit, "One fs.write is bounded to 512 KiB; split the file")); }
        let data = base64::engine::general_purpose::STANDARD.decode(&request.data).map_err(|_| refusal(ErrorCode::InvalidParams, "fs.write data must be standard base64"))?;
        if data.len() > MAX_FS_BYTES { return Err(refusal(ErrorCode::Limit, "One fs.write is bounded to 512 KiB; split the file")); }
        let path = self.entry(Path::new(&request.path), Capability::FsWrite, "fs.write").await?;
        let parent = path.parent().ok_or_else(|| refusal(ErrorCode::Forbidden, "the path has no destination directory"))?;
        let before_parent = tokio::fs::metadata(parent).await.map_err(|_| refusal(ErrorCode::NotFound, "the destination directory does not exist"))?;
        if !before_parent.is_dir() { return Err(refusal(ErrorCode::NotFound, "the destination parent is not a directory")); }
        let current = tokio::fs::symlink_metadata(&path).await.ok();
        let mut mode = 0o644;
        match (&current, request.mode) {
            (None, FsWriteMode::Create) if request.expect_mtime_ms.is_some() => return Err(refusal(ErrorCode::Conflict, "changed since read")),
            (None, FsWriteMode::Create) => {}
            (None, FsWriteMode::Overwrite) => return Err(refusal(ErrorCode::NotFound, "there is no file to overwrite")),
            (Some(_), FsWriteMode::Create) => return Err(refusal(ErrorCode::Conflict, "create never replaces an existing file")),
            (Some(metadata), FsWriteMode::Overwrite) => {
                if metadata.file_type().is_symlink() { return Err(refusal(ErrorCode::Forbidden, "fs.write never follows or replaces the final symlink")); }
                if !metadata.is_file() { return Err(refusal(ErrorCode::Forbidden, "fs.write overwrites regular files only")); }
                if request.expect_mtime_ms.is_some_and(|expected| expected != mtime(&metadata)) { return Err(refusal(ErrorCode::Conflict, "changed since read")); }
                #[cfg(unix)]
                { mode = std::os::unix::fs::PermissionsExt::mode(&metadata.permissions()) & 0o777; }
            }
        }
        let name = path.file_name().ok_or_else(|| refusal(ErrorCode::InvalidParams, "the destination must name a file"))?.to_string_lossy();
        let temporary = parent.join(format!(".{name}.awui-{:016x}.tmp", rand::random::<u64>()));
        let mut options = tokio::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        let result = async {
            let mut file = options.open(&temporary).await.map_err(|error| fs_error(error, ErrorCode::Forbidden, "the temporary file could not be created"))?;
            file.write_all(&data).await.map_err(|error| fs_error(error, ErrorCode::InternalError, "the temporary file could not be written"))?;
            file.sync_all().await.map_err(|error| fs_error(error, ErrorCode::InternalError, "the temporary file could not be synced"))?;
            #[cfg(unix)]
            file.set_permissions(std::fs::Permissions::from_mode(mode)).await.map_err(|error| fs_error(error, ErrorCode::InternalError, "the temporary mode could not be set"))?;
            let after = tokio::fs::metadata(parent).await.map_err(|_| refusal(ErrorCode::Forbidden, "the destination directory changed"))?;
            #[cfg(unix)]
            if std::os::unix::fs::MetadataExt::dev(&before_parent) != std::os::unix::fs::MetadataExt::dev(&after) || std::os::unix::fs::MetadataExt::ino(&before_parent) != std::os::unix::fs::MetadataExt::ino(&after) {
                return Err(refusal(ErrorCode::Conflict, "the destination directory changed while writing"));
            }
            // Stand-in final entry changes need checking again, not overwriting by mistake after an await.
            match tokio::fs::symlink_metadata(&path).await.ok() {
                Some(metadata) if metadata.file_type().is_symlink() => return Err(refusal(ErrorCode::Forbidden, "fs.write never follows or replaces the final symlink")),
                Some(metadata) if request.expect_mtime_ms.is_some_and(|expected| expected != mtime(&metadata)) => return Err(refusal(ErrorCode::Conflict, "changed since read")),
                Some(_) if request.mode == FsWriteMode::Create => return Err(refusal(ErrorCode::Conflict, "create never replaces an existing file")),
                None if request.mode == FsWriteMode::Overwrite => return Err(refusal(ErrorCode::Conflict, "the file disappeared while writing")),
                _ => {}
            }
            tokio::fs::rename(&temporary, &path).await.map_err(|error| fs_error(error, ErrorCode::InternalError, "the temporary file could not be renamed"))?;
            let metadata = tokio::fs::symlink_metadata(&path).await.map_err(|error| fs_error(error, ErrorCode::InternalError, "the written file could not be inspected"))?;
            Ok(FsWriteResponse { size: metadata.len(), mtime_ms: mtime(&metadata) })
        }.await;
        if result.is_err() { let _ = tokio::fs::remove_file(&temporary).await; }
        result
    }
}

fn mtime(metadata: &std::fs::Metadata) -> i64 { metadata.modified().ok().and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok()).map_or(1, |duration| duration.as_millis() as i64) }
fn stat(metadata: &std::fs::Metadata) -> FsStatResponse {
    let kind = entry_kind(metadata.file_type());
    #[cfg(unix)]
    let mode = std::os::unix::fs::PermissionsExt::mode(&metadata.permissions());
    #[cfg(not(unix))]
    let mode = 0;
    FsStatResponse { kind, size: metadata.len(), mtime_ms: mtime(metadata), mode }
}
fn entry_kind(kind: std::fs::FileType) -> FsEntryType { if kind.is_file() { FsEntryType::File } else if kind.is_dir() { FsEntryType::Dir } else if kind.is_symlink() { FsEntryType::Symlink } else { FsEntryType::Other } }
fn fs_error(error: std::io::Error, fallback: ErrorCode, message: &'static str) -> LinkError {
    let code = if error.kind() == std::io::ErrorKind::NotFound { ErrorCode::NotFound } else { fallback };
    refusal(code, message)
}
