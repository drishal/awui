//! Small JSON files in the state folder (endpoint, signed-out list, theme picks):
//! read leniently, written whole through a temp file and a rename with mode 0600.
use std::path::Path;

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Parse one of the folder's JSON files. None when it is missing or not JSON:
/// a stale or half-written file is expected after a crash.
pub async fn read_json<T: DeserializeOwned>(file: Option<&Path>) -> Option<T> {
    let file = file?;
    let text = tokio::fs::read_to_string(file).await.ok()?;
    serde_json::from_str(&text).ok()
}

/// Write a file whole: a temp file beside it, then a rename over the target.
pub async fn write_json<T: Serialize>(file: &Path, data: &T) -> std::io::Result<()> {
    if let Some(parent) = file.parent() {
        tokio::fs::create_dir_all(parent).await?;
        set_dir_private(parent).await;
    }
    let text = serde_json::to_string(data).map_err(std::io::Error::other)?;
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    write_private(&tmp, text.as_bytes()).await?;
    tokio::fs::rename(&tmp, file).await
}

/// Create or replace a file whose content only this account may read.
pub async fn write_private(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    tokio::fs::write(file, bytes).await?;
    set_file_private(file).await;
    Ok(())
}

/// The state folder is 0700: nothing in it is another account's business.
pub async fn set_dir_private(dir: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = tokio::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).await;
    }
    #[cfg(not(unix))]
    let _ = dir;
}

/// A settings or state file with a secret in it is 0600.
pub async fn set_file_private(file: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = tokio::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600)).await;
    }
    #[cfg(not(unix))]
    let _ = file;
}

/// Whether a path exists (a missing file is not an error).
pub async fn exists(file: &Path) -> bool {
    tokio::fs::metadata(file).await.is_ok()
}
