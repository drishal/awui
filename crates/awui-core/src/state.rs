//! Small JSON files in the state folder (endpoint, signed-out list, theme picks):
//! read leniently, written whole through a temp file and a rename with mode 0600.
use std::path::Path;
#[cfg(unix)]
use std::io::Write;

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
pub async fn write_json<T: Serialize + ?Sized>(file: &Path, data: &T) -> std::io::Result<()> {
    if let Some(parent) = file.parent() {
        tokio::fs::create_dir_all(parent).await?;
        set_dir_private(parent).await;
    }
    let text = serde_json::to_string(data).map_err(std::io::Error::other)?;
    let tmp = file.with_extension(format!("{}.{}.tmp", std::process::id(), rand::random::<u64>()));
    write_private(&tmp, text.as_bytes()).await?;
    tokio::fs::rename(&tmp, file).await
}

/// The synchronous small-state stores already tolerate blocking on a short disk write.
/// It uses the same atomic path, random sibling temporary name, and private mode as `write_json`.
pub fn write_json_sync<T: Serialize + ?Sized>(file: &Path, data: &T) -> std::io::Result<()> {
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        }
    }
    let text = serde_json::to_string(data).map_err(std::io::Error::other)?;
    let tmp = file.with_extension(format!("{}.{}.tmp", std::process::id(), rand::random::<u64>()));
    #[cfg(unix)] {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        std::fs::OpenOptions::new().create(true).truncate(true).write(true).mode(0o600).open(&tmp)?.write_all(text.as_bytes())?;
        std::fs::rename(&tmp, file)?;
        std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    {
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, file)?;
    }
    Ok(())
}

/// A writer killed between its temp file and the rename leaves the temp file for good, a whole copy of the target
/// (1.5 MB for the model catalog). One an hour old belongs to nobody. Only the folder's own files, never a link.
pub async fn remove_stale_temporaries(dir: &Path) {
    const STALE: std::time::Duration = std::time::Duration::from_secs(60 * 60);
    let Ok(mut entries) = tokio::fs::read_dir(dir).await else { return };
    while let Ok(Some(entry)) = entries.next_entry().await {
        if !entry.file_name().to_string_lossy().ends_with(".tmp") { continue }
        let Ok(meta) = entry.metadata().await else { continue };
        let stale = meta.modified().ok().and_then(|at| at.elapsed().ok()).is_some_and(|age| age > STALE);
        if meta.is_file() && stale { let _ = tokio::fs::remove_file(entry.path()).await; }
    }
}

/// Create or replace a file whose content only this account may read.
pub async fn write_private(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use tokio::io::AsyncWriteExt;
        #[allow(unused_imports)]
        use std::os::unix::fs::OpenOptionsExt;
        let mut options = tokio::fs::OpenOptions::new();
        // Create the file private from the outset; chmod only fixes an existing temp file.
        options.write(true).create(true).truncate(true).mode(0o600);
        let mut created = options.open(file).await?;
        created.write_all(bytes).await?;
        created.flush().await?;
    }
    #[cfg(not(unix))]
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::Mutex;

    static UMASK: Mutex<()> = Mutex::new(());

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("awui-state-test-{}", rand::random::<u64>()));
            std::fs::create_dir(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A permissive umask makes default creation public, so mode 0600 must come
    /// from open(2), not a later chmod. The process-wide lock keeps tests serial.
    struct PermissiveUmask(libc::mode_t);

    impl PermissiveUmask {
        unsafe fn new() -> Self {
            Self(unsafe { libc::umask(0) })
        }
    }

    impl Drop for PermissiveUmask {
        fn drop(&mut self) {
            unsafe { libc::umask(self.0) };
        }
    }

    #[test]
    fn only_old_temporaries_of_the_folder_itself_are_removed() {
        let dir = TestDir::new();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 60 * 60);
        for (name, aged) in [("model-catalog.json.31710.tmp", true), ("pins.9.1.tmp", false), ("pins.json", true)] {
            let file = std::fs::File::create(dir.path().join(name)).unwrap();
            if aged { file.set_modified(old).unwrap(); }
        }
        std::fs::create_dir(dir.path().join("folder.tmp")).unwrap();
        tokio::runtime::Runtime::new().unwrap().block_on(remove_stale_temporaries(dir.path()));
        let mut left: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left, ["folder.tmp", "pins.9.1.tmp", "pins.json"]);
    }

    #[test]
    fn private_files_are_private_even_with_a_permissive_umask() {
        let _serial = UMASK.lock().unwrap();
        let _umask = unsafe { PermissiveUmask::new() };
        let dir = TestDir::new();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let file = dir.path().join("private");
            write_private(&file, b"secret").await.unwrap();
            assert_eq!(std::fs::read(&file).unwrap(), b"secret");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
            }

            let json = dir.path().join("record.json");
            write_json(&json, &vec!["saved"]).await.unwrap();
            assert_eq!(read_json::<Vec<String>>(Some(&json)).await.unwrap(), vec!["saved"]);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(std::fs::metadata(&json).unwrap().permissions().mode() & 0o777, 0o600);
            }
        });
    }
}

/// Whether a path exists (a missing file is not an error).
pub async fn exists(file: &Path) -> bool {
    tokio::fs::metadata(file).await.is_ok()
}
