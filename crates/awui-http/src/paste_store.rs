// Pasted text and images parked as files under the system temp folder, so a huge paste does
// not pin the prompt field, and every image has a path the agent can read
// (`src/server/paste-store.ts`, `src/server/prompt-images.ts`).
//
// One directory per chat, ids random, files private. Nothing here names a user path to the
// browser beyond the file the server itself issued, and nothing reads a project file: the
// only paths this module ever resolves are its own, under one chat's directory.
//
// The retention is the point of parking them at all: an agent reads these paths on later
// turns, so they live a bounded week and then go. An expired text paste is a refusal that
// says so, not a missing file.

use std::path::{Path, PathBuf};

use base64::Engine as _;
use serde_json::{Value, json};

/// A paste is one prompt's worth of text: the composer's own file limit.
const MAX_PASTE_BYTES: usize = 1024 * 1024;
/// Agents read these paths on later turns, so keep them for a bounded week.
const PASTE_TTL_MS: i64 = 7 * 24 * 60 * 60_000;
/// One sweep touches at most this many files, so a full directory cannot stall startup.
const SWEEP_MAX: usize = 200;

/// A refusal the routes turn into an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasteProblem {
    pub status: u16,
    pub code: &'static str,
    pub message: String,
}

fn problem(status: u16, code: &'static str, message: impl Into<String>) -> PasteProblem {
    PasteProblem {
        status,
        code,
        message: message.into(),
    }
}

/// The folder pastes live in: one root, shared by every chat this server has served.
fn root() -> PathBuf {
    std::env::temp_dir().join("awui-pastes")
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// A chat's id is a v4 uuid, which is also what keeps it a safe directory name.
fn safe_chat(chat_id: &str) -> bool {
    chat_id.len() == 36
        && chat_id.chars().enumerate().all(|(at, c)| match at {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit() && !c.is_ascii_uppercase(),
        })
}

/// An attachment id: 8 to 40 characters of the alphabet base64url uses.
fn safe_paste(id: &str) -> bool {
    (8..=40).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn new_id() -> String {
    let bytes: [u8; 9] = rand::random();
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Store one pasted blob for a chat, returning its attachment handle.
pub fn store_paste(chat_id: &str, text: &str) -> Result<Value, PasteProblem> {
    if !safe_chat(chat_id) {
        return Err(problem(400, "bad_chat", "Unknown chat"));
    }
    let bytes = text.len();
    if bytes > MAX_PASTE_BYTES {
        return Err(problem(413, "paste_too_big", "That paste is larger than the 1 MiB file limit"));
    }
    let dir = root().join(chat_id);
    std::fs::create_dir_all(&dir).map_err(|_| problem(500, "paste_failed", "That paste could not be stored"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    let id = new_id();
    let file = dir.join(format!("{id}.txt"));
    write_private(&file, text)
        .map_err(|_| problem(500, "paste_failed", "That paste could not be stored"))?;
    Ok(json!({
        "id": id,
        "path": file.to_string_lossy(),
        "bytes": bytes,
        "lines": text.split('\n').count(),
    }))
}

const MAX_IMAGE_BYTES: usize = 20 * 1024 * 1024;

/// The kind the bytes really are, not the type a client says they are.
fn sniff_image(mime: &str, bytes: &[u8]) -> bool {
    match mime {
        "image/png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "image/jpeg" => bytes.starts_with(&[0xff, 0xd8, 0xff]),
        "image/gif" => matches!(bytes.get(..6), Some(b"GIF87a") | Some(b"GIF89a")),
        "image/webp" => bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"),
        _ => false,
    }
}

/// Refuse a picture that is not what it says before anything is made for it: its first bytes are enough to tell.
pub fn check_images(images: &[Value]) -> Result<(), PasteProblem> {
    let honest = |image: &Value| {
        let head = image.get("data").and_then(Value::as_str).unwrap_or_default();
        base64::engine::general_purpose::STANDARD.decode(head.get(..16).unwrap_or(head)).is_ok_and(|bytes| sniff_image(image.get("mimeType").and_then(Value::as_str).unwrap_or_default(), &bytes))
    };
    if images.iter().all(honest) { Ok(()) } else { Err(problem(400, "bad_image", "An attachment is not the image type it claims to be")) }
}

/// Save a verified raster image with an exclusive create, returning its private path.
pub fn store_image(chat_id: &str, mime: &str, data: &str) -> Result<PathBuf, PasteProblem> {
    if !safe_chat(chat_id) {
        return Err(problem(400, "bad_chat", "Unknown chat"));
    }
    let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(data) else {
        return Err(problem(400, "bad_image", "An attachment is not valid base64"));
    };
    if !sniff_image(mime, &bytes) {
        return Err(problem(400, "bad_image", "An attachment is not the image type it claims to be"));
    }
    if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
        return Err(problem(413, "image_too_big", "That image is larger than the 20 MiB file limit"));
    }
    let dir = root().join(chat_id);
    std::fs::create_dir_all(&dir).map_err(|_| problem(500, "image_failed", "That image could not be stored"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    let extension = match mime {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        _ => unreachable!(),
    };
    let file = dir.join(format!("{}.{extension}", new_id()));
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut created = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&file)
            .map_err(|_| problem(500, "image_failed", "That image could not be stored"))?;
        created.write_all(&bytes).map_err(|_| problem(500, "image_failed", "That image could not be stored"))?;
    }
    #[cfg(not(unix))]
    {
        use std::io::Write;
        let mut created = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&file)
            .map_err(|_| problem(500, "image_failed", "That image could not be stored"))?;
        created.write_all(&bytes).map_err(|_| problem(500, "image_failed", "That image could not be stored"))?;
    }
    Ok(file)
}

/// A prompt with every image named, and inline content only for a model that takes it.
pub fn prepare_images(chat_id: &str, text: &str, images: &[Value], config: &Value) -> Result<(String, Vec<Value>), PasteProblem> {
    let mut files = Vec::new();
    let mut references = Vec::new();
    for image in images {
        let mime = image.get("mimeType").and_then(Value::as_str).unwrap_or_default();
        let data = image.get("data").and_then(Value::as_str).unwrap_or_default();
        files.push(store_image(chat_id, mime, data)?);
        let Some(reference) = awui_core::image_store::remember_image(mime, data) else {
            return Err(problem(400, "bad_image", "An attachment is not valid base64"));
        };
        references.push(reference);
    }
    let vision = config.get("models").and_then(Value::as_array).into_iter().flatten()
        .find(|model| model.get("key").and_then(Value::as_str) == config.get("model").and_then(Value::as_str))
        .and_then(|model| model.get("vision").and_then(Value::as_bool));
    let inline = if vision == Some(false) { Vec::new() } else { references };
    if files.is_empty() {
        return Ok((text.to_string(), inline));
    }
    let lines = files.into_iter().map(|file| format!("[Image is saved as {}. Read that file with your tools rather than asking me to resend it.]", file.to_string_lossy())).collect::<Vec<_>>().join("\n");
    // After the person's words, so the session's title stays their first line.
    Ok((if text.is_empty() { lines } else { format!("{text}\n\n{lines}") }, inline))
}

fn write_private(file: &Path, text: &str) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut created = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(file)?;
        created.write_all(text.as_bytes())?;
        return Ok(());
    }
    #[cfg(not(unix))]
    std::fs::write(file, text)
}

/// Resolve a client-supplied paste id back to its file, confined to that chat's directory.
pub fn resolve_paste(chat_id: &str, id: &str) -> Result<PathBuf, PasteProblem> {
    if !safe_chat(chat_id) {
        return Err(problem(400, "bad_chat", "Unknown chat"));
    }
    if !safe_paste(id) {
        return Err(problem(400, "bad_paste", "Unknown attachment"));
    }
    confined(chat_id, id)
}

/// `text` with a line in front for each paste the body's `attachments` name: the agent is told where the words are, since
/// the message itself carries only their ids.
pub fn name_pastes(chat_id: &str, attachments: Option<&Value>, text: &str) -> Result<String, PasteProblem> {
    let pastes = match attachments {
        None => return Ok(text.to_string()),
        Some(Value::Array(pastes)) if pastes.len() <= 4 => pastes,
        Some(_) => return Err(problem(400, "invalid_request", "attachments: at most 4 are accepted")),
    };
    let mut parts = Vec::new();
    for paste in pastes {
        let file = resolve_paste(chat_id, paste.get("id").and_then(Value::as_str).unwrap_or_default())?;
        let lines = std::fs::read(&file).map_err(|_| problem(404, "paste_gone", "That attachment is no longer on disk"))?.iter().filter(|byte| **byte == b'\n').count() + 1;
        let digits = lines.to_string();
        // "12,345", as the reference's toLocaleString writes it.
        let grouped = digits.char_indices().flat_map(|(i, digit)| (i > 0 && (digits.len() - i) % 3 == 0).then_some(',').into_iter().chain([digit])).collect::<String>();
        parts.push(format!("[Pasted content is saved as {} ({grouped} lines). Read that file with your tools rather than asking me to resend it.]", file.to_string_lossy()));
    }
    parts.push(text.to_string());
    Ok(parts.join("\n\n"))
}

/// The file a paste id names, when it is really inside that chat's folder and still fresh.
fn confined(chat_id: &str, id: &str) -> Result<PathBuf, PasteProblem> {
    let dir = root().join(chat_id);
    let file = dir.join(format!("{id}.txt"));
    // The resolved path must still sit inside the chat's own folder: a link placed there
    // may not point anywhere else.
    let real = awui_core::platform::real_path(&file).map_err(|_| problem(404, "paste_gone", "That attachment is no longer on disk"))?;
    let Ok(real_dir) = awui_core::platform::real_path(&dir) else {
        return Err(problem(404, "paste_gone", "That attachment is no longer on disk"));
    };
    if !real.starts_with(&real_dir) {
        return Err(problem(404, "paste_gone", "That attachment is no longer on disk"));
    }
    let Ok(info) = std::fs::metadata(&real) else {
        return Err(problem(404, "paste_gone", "That attachment is no longer on disk"));
    };
    if !info.is_file() {
        return Err(problem(404, "paste_gone", "That attachment is no longer on disk"));
    }
    if let Ok(modified) = info.modified()
        && let Ok(since) = modified.duration_since(std::time::UNIX_EPOCH)
        && (since.as_millis() as i64) + PASTE_TTL_MS < now_ms()
    {
        let _ = std::fs::remove_file(&real);
        return Err(problem(
            410,
            "paste_expired",
            "That paste expired after seven days. Attach it again so the agent can read it.",
        ));
    }
    Ok(real)
}

/// Drop an unsent attachment, never a project file and never a path sent to a harness.
pub fn delete_paste(chat_id: &str, id: &str) -> Result<(), PasteProblem> {
    if !safe_chat(chat_id) {
        return Err(problem(400, "bad_chat", "Unknown chat"));
    }
    if !safe_paste(id) {
        return Err(problem(400, "bad_paste", "Unknown attachment"));
    }
    let real = confined(chat_id, id)?;
    std::fs::remove_file(&real).map_err(|_| problem(404, "paste_gone", "That attachment is no longer here"))?;
    // The directory goes with its last file, so a finished chat leaves nothing behind.
    let _ = std::fs::remove_dir(root().join(chat_id));
    Ok(())
}

/// Remove stale plaintext on a bounded sweep, keeping everything inside the active week.
pub fn cleanup_pastes() {
    let Ok(dirs) = std::fs::read_dir(root()) else { return };
    let mut done = 0usize;
    for dir in dirs.flatten() {
        if done >= SWEEP_MAX {
            break;
        }
        let path = dir.path();
        let name = dir.file_name().to_string_lossy().to_string();
        if !path.is_dir() || !safe_chat(&name) {
            continue;
        }
        let Ok(files) = std::fs::read_dir(&path) else { continue };
        for file in files.flatten() {
            if done >= SWEEP_MAX {
                break;
            }
            let target = file.path();
            let file_name = file.file_name().to_string_lossy().to_string();
            let Some(id) = file_name.split_once('.').map(|(id, _)| id).filter(|_| file_name.ends_with(".txt") || file_name.ends_with(".png") || file_name.ends_with(".jpg") || file_name.ends_with(".gif") || file_name.ends_with(".webp")) else { continue };
            if !safe_paste(id) {
                continue;
            }
            let Ok(info) = std::fs::metadata(&target) else { continue };
            if !info.is_file() {
                continue;
            }
            let fresh = info
                .modified()
                .ok()
                .and_then(|modified| modified.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|since| (since.as_millis() as i64) + PASTE_TTL_MS >= now_ms())
                .unwrap_or(true);
            if fresh {
                continue;
            }
            let _ = std::fs::remove_file(&target);
            done += 1;
        }
        let _ = std::fs::remove_dir(&path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat() -> String {
        awui_harness::chats::uuid_v4()
    }

    #[test]
    fn a_stored_paste_is_private_and_resolves_back() {
        let id = chat();
        let stored = store_paste(&id, "one\ntwo\n").expect("a paste");
        let paste = stored["id"].as_str().expect("an id");
        let path = stored["path"].as_str().expect("a path");
        assert_eq!(stored["bytes"], 8);
        assert_eq!(stored["lines"], 3, "a trailing newline ends a third line");
        assert!(path.contains(paste), "the path names the id: {path}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "only this account may read a paste");
        }
        assert_eq!(resolve_paste(&id, paste).expect("resolves"), PathBuf::from(path));
        delete_paste(&id, paste).expect("deletes");
        assert!(resolve_paste(&id, paste).is_err(), "a deleted paste is gone");
    }

    #[test]
    fn a_paste_over_the_limit_is_refused_before_it_is_written() {
        let id = chat();
        let big = "x".repeat(MAX_PASTE_BYTES + 1);
        let refusal = store_paste(&id, &big).unwrap_err();
        assert_eq!((refusal.status, refusal.code), (413, "paste_too_big"));
        // The chat's folder is only made for a paste that is kept.
        assert!(!root().join(&id).exists());
    }

    #[test]
    fn an_id_that_climbs_out_of_the_chat_is_refused() {
        let id = chat();
        for bad in ["../../etc/passwd", "short", "has/slash", "has space", ""] {
            let refusal = resolve_paste(&id, bad).unwrap_err();
            assert_eq!(refusal.code, "bad_paste", "{bad:?}");
        }
        // And a chat id that is not a uuid is not a folder name either.
        let refusal = store_paste("../../tmp", "x").unwrap_err();
        assert_eq!((refusal.status, refusal.code), (400, "bad_chat"));
    }

    #[test]
    fn a_link_planted_in_the_folder_does_not_resolve() {
        // A file that links outside the chat's own folder is not one of its pastes.
        #[cfg(unix)]
        {
            let id = chat();
            let dir = root().join(&id);
            std::fs::create_dir_all(&dir).unwrap();
            let outside = std::env::temp_dir().join(format!("awui-paste-outside-{}", std::process::id()));
            std::fs::write(&outside, "not a paste").unwrap();
            let id_ok = "abcdefgh";
            let _ = std::os::unix::fs::symlink(&outside, dir.join(format!("{id_ok}.txt")));
            let refusal = resolve_paste(&id, id_ok).unwrap_err();
            assert_eq!(refusal.status, 404, "a link out of the folder is refused");
            let _ = std::fs::remove_file(&outside);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn an_expired_paste_is_refused_and_removed() {
        let id = chat();
        let stored = store_paste(&id, "old").expect("a paste");
        let paste = stored["id"].as_str().expect("an id").to_string();
        let path = PathBuf::from(stored["path"].as_str().expect("a path"));
        // Backdate the file by more than the week it is kept for.
        #[cfg(unix)]
        {
            use std::fs::FileTimes;
            let old = std::time::SystemTime::now() - std::time::Duration::from_millis((PASTE_TTL_MS + 60_000) as u64);
            let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
            file.set_times(FileTimes::new().set_modified(old)).unwrap();
        }
        let refusal = resolve_paste(&id, &paste).unwrap_err();
        assert_eq!((refusal.status, refusal.code), (410, "paste_expired"));
        assert!(!path.exists(), "an expired paste is deleted on the way out");
    }
}
