//! Small target-side service boundary for the legacy awui-mesh/1 protocol.
//! Discovery reports admitted harnesses; bounded file reads never cross a policy root
//! or open a final symlink. Task execution lives behind a separate, later host.

use std::{future::Future, path::{Path, PathBuf}, pin::Pin};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::Deserialize;
use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _};
use crate::policy::{Policy, RootResolution, resolve_in_roots};
use crate::rpc::MeshError;

const MAX_READ_BYTES: usize = 512 * 1024;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FsReadParams {
    pub path: String,
    #[serde(default)] pub offset: Option<u64>,
    #[serde(default)] pub length: Option<usize>,
}

/// The serving dispatcher's only discovery dependency. No harness is started by this trait.
pub trait Discovery: Send + Sync {
    fn available<'a>(&'a self, harness: &'a str) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct NoHarnesses;
impl Discovery for NoHarnesses {
    fn available<'a>(&'a self, _harness: &'a str) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> { Box::pin(async { false }) }
}

pub async fn peer_info(policy: &Policy, name: &str, node_id: &str, discovery: &dyn Discovery) -> Result<serde_json::Value, MeshError> {
    let mut harnesses = Vec::new();
    for id in &policy.harnesses {
        if discovery.available(id).await { harnesses.push(id.clone()); }
    }
    Ok(serde_json::json!({
        "name": name,
        "nodeId": node_id,
        "harnesses": harnesses,
        "roots": policy.roots,
        "ceiling": policy.permission_ceiling,
        "approvalsAt": policy.approvals_at,
        "maxTasks": policy.max_tasks,
        "caps": { "allow": policy.caps, "ask": policy.ask },
    }))
}

fn fs_error(error: &std::io::Error, fallback: MeshError) -> MeshError {
    if error.kind() == std::io::ErrorKind::NotFound { MeshError::new("not_found", "no such path inside the policy's roots") } else { fallback }
}

/// Resolve the named entry and its parent separately. The final component stays an entry,
/// not a symlink referent; the open below then refuses both a standing link and a swap.
fn read_entry(policy: &Policy, requested: &str, home: &Path) -> Result<PathBuf, MeshError> {
    let requested_path = Path::new(requested);
    let full = match resolve_in_roots(policy, requested_path, home) {
        RootResolution::Allowed { real, .. } => real,
        RootResolution::Refused(reason) => return Err(MeshError::new("denied", format!("the requested path is refused: {reason}"))),
    };
    let parent = requested_path.parent().unwrap_or(requested_path);
    if parent != requested_path {
        if let RootResolution::Allowed { real, .. } = resolve_in_roots(policy, parent, home) {
            if let Some(name) = requested_path.file_name() { return Ok(real.join(name)); }
        }
    }
    // A policy root itself has no parent inside that same root.
    if policy.roots.iter().any(|root| {
        let expanded = if root == "~" { home.to_path_buf() } else if let Some(tail) = root.strip_prefix("~/") { home.join(tail) } else { PathBuf::from(root) };
        std::fs::canonicalize(expanded).ok().is_some_and(|root| root == full)
    }) { return Ok(full); }
    Err(MeshError::new("denied", "the directory holding the requested path is outside the policy's roots"))
}

/// One base64 file slice, capped at 512 KiB so its response remains below one wire line.
pub async fn fs_read(policy: &Policy, params: FsReadParams, home: &Path) -> Result<serde_json::Value, MeshError> {
    if params.path.is_empty() || params.path.len() > 4096 || params.length == Some(0) { return Err(MeshError::new("invalid_params", "fs.read params were not the promised shape")); }
    if params.length.unwrap_or(MAX_READ_BYTES) > MAX_READ_BYTES { return Err(MeshError::new("limit", "one fs.read is bounded to 524288 bytes; page through the file instead")); }
    let entry = read_entry(policy, &params.path, home)?;
    let before = tokio::fs::symlink_metadata(&entry).await.map_err(|error| fs_error(&error, MeshError::new("internal_error", "the path could not be inspected")))?;
    if before.file_type().is_symlink() { return Err(MeshError::new("denied", "fs.read never follows the final symlink")); }
    if !before.is_file() { return Err(MeshError::new("denied", "fs.read reads regular files; this path is not one")); }
    let mut options = tokio::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        let mut raw = std::fs::OpenOptions::new();
        raw.read(true);
        // libc's O_NOFOLLOW on Linux. A future non-Linux port must disable this flag.
        raw.custom_flags(0x20000);
        options = tokio::fs::OpenOptions::from(raw);
    }
    let mut file = options.open(&entry).await.map_err(|error| fs_error(&error, MeshError::new("denied", "the file could not be opened without following links")))?;
    let opened = file.metadata().await.map_err(|error| fs_error(&error, MeshError::new("internal_error", "the opened file could not be inspected")))?;
    if !opened.is_file() { return Err(MeshError::new("denied", "fs.read reads regular files; the opened path is not one")); }
    #[cfg(unix)]
    if std::os::unix::fs::MetadataExt::dev(&before) != std::os::unix::fs::MetadataExt::dev(&opened) || std::os::unix::fs::MetadataExt::ino(&before) != std::os::unix::fs::MetadataExt::ino(&opened) {
        return Err(MeshError::new("denied", "the file was replaced while it was being opened; read it again"));
    }
    let offset = params.offset.unwrap_or(0);
    let size = opened.len();
    if offset >= size { return Ok(serde_json::json!({ "data": "", "size": size, "eof": true })); }
    file.seek(std::io::SeekFrom::Start(offset)).await.map_err(|_| MeshError::new("internal_error", "the file offset could not be selected"))?;
    let want = params.length.unwrap_or(MAX_READ_BYTES).min((size - offset) as usize);
    let mut data = vec![0; want];
    let read = file.read(&mut data).await.map_err(|_| MeshError::new("internal_error", "the file could not be read"))?;
    data.truncate(read);
    Ok(serde_json::json!({ "data": STANDARD.encode(data), "size": size, "eof": offset.saturating_add(read as u64) >= size }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use crate::policy::{RawPolicy, resolve_policies};

    fn policy(root: &Path, caps: &[&str]) -> Policy {
        resolve_policies(&BTreeMap::from([("test".into(), RawPolicy { caps: Some(caps.iter().map(|cap| cap.to_string()).collect()), ask: Some(vec![]), roots: Some(vec![root.to_string_lossy().into()]), harnesses: Some(vec!["fake".into(), "unavailable".into()]), ..Default::default() })])).unwrap().remove("test").unwrap()
    }

    struct FakeDiscovery;
    impl Discovery for FakeDiscovery {
        fn available<'a>(&'a self, harness: &'a str) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> { Box::pin(async move { harness == "fake" }) }
    }

    #[tokio::test]
    async fn discovery_and_reads_keep_the_legacy_shapes_and_page_bounds() {
        let root = std::env::temp_dir().join(format!("awui-mesh-host-{}", rand::random::<u64>()));
        tokio::fs::create_dir_all(&root).await.unwrap();
        tokio::fs::write(root.join("data.bin"), b"0123456789").await.unwrap();
        let policy = policy(&root, &["discover", "fs.read"]);
        let info = peer_info(&policy, "target-box", "node-target", &FakeDiscovery).await.unwrap();
        assert_eq!(info, serde_json::json!({"name":"target-box","nodeId":"node-target","harnesses":["fake"],"roots":[root.to_string_lossy()],"ceiling":"read-only","approvalsAt":"target","maxTasks":1,"caps":{"allow":["discover","fs.read"],"ask":[]}}));
        let path = root.join("data.bin").to_string_lossy().into_owned();
        let page: serde_json::Value = fs_read(&policy, FsReadParams { path: path.clone(), offset: Some(3), length: Some(4) }, Path::new("/unused")).await.unwrap();
        assert_eq!(page, serde_json::json!({"data":"MzQ1Ng==","size":10,"eof":false}));
        let tail = fs_read(&policy, FsReadParams { path: path.clone(), offset: Some(10), length: None }, Path::new("/unused")).await.unwrap();
        assert_eq!(tail, serde_json::json!({"data":"","size":10,"eof":true}));
        assert_eq!(fs_read(&policy, FsReadParams { path, offset: None, length: Some(MAX_READ_BYTES + 1) }, Path::new("/unused")).await.unwrap_err().code(), "limit");
        assert_eq!(fs_read(&policy, FsReadParams { path: "/outside".into(), offset: None, length: None }, Path::new("/unused")).await.unwrap_err().code(), "denied");
        tokio::fs::remove_dir_all(root).await.unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn final_symlinks_are_never_opened_even_when_they_stay_inside_a_root() {
        let root = std::env::temp_dir().join(format!("awui-mesh-host-link-{}", rand::random::<u64>()));
        tokio::fs::create_dir_all(&root).await.unwrap();
        tokio::fs::write(root.join("secret.txt"), b"do not disclose").await.unwrap();
        std::os::unix::fs::symlink(root.join("secret.txt"), root.join("alias")).unwrap();
        let policy = policy(&root, &["fs.read"]);
        let error = fs_read(&policy, FsReadParams { path: root.join("alias").to_string_lossy().into(), offset: None, length: None }, Path::new("/unused")).await.unwrap_err();
        assert_eq!(error.code(), "denied");
        tokio::fs::remove_dir_all(root).await.unwrap();
    }
}
