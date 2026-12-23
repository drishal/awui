//! Append-only Pi-family session files. A fork or handoff creates a new private JSONL file with
//! exclusive creation and a temporary-file rename; an existing session is never rewritten (rule 1).
//! Branch selection lives in session_branches.rs; this module owns the serialized copy.
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use serde_json::{Value, json};

/// New Pi/omp sessions use UUIDv7 ordering, with a random tail.
pub fn uuidv7(now_ms: i64) -> String {
    let mut bytes: [u8; 16] = rand::random();
    let time = now_ms as u64;
    for (index, byte) in bytes.iter_mut().take(6).enumerate() { *byte = (time >> (8 * (5 - index))) as u8; }
    bytes[6] = (bytes[6] & 0x0f) | 0x70;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    uuid_hex(bytes)
}

/// A session's initial model and reasoning level, from its trusted `get_state` answer.
pub fn default_model_of(state: &Value) -> Option<Value> {
    Some(json!({"model":model_key(state)?,"thinkingLevel":state.get("thinkingLevel").cloned().unwrap_or(Value::Null)}))
}
/// The model a Pi-family state names. With nobody signed in Pi reports the placeholder `unknown/unknown`,
/// which is no model at all.
pub fn model_key(state: &Value) -> Option<String> {
    let model = state.get("model")?;
    let (provider, id) = (model.get("provider")?.as_str()?, model.get("id")?.as_str()?);
    (provider != "unknown" || id != "unknown").then(|| format!("{provider}/{id}"))
}

pub fn uuid_v4() -> String { crate::chats::uuid_v4() }

fn uuid_hex(bytes: [u8; 16]) -> String {
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

pub fn session_file_timestamp(now_ms: i64) -> String {
    iso_time(now_ms).replace([':', '.'], "-")
}

/// The session format's RFC-3339 timestamp, without introducing a time crate for one writer.
pub fn iso_time(now_ms: i64) -> String {
    let seconds = now_ms.div_euclid(1000);
    let millis = now_ms.rem_euclid(1000);
    let days = seconds.div_euclid(86_400);
    let time = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{millis:03}Z", time / 3600, (time % 3600) / 60, time % 60)
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    (if mp < 10 { y } else { y + 1 }, if mp < 10 { mp + 3 } else { mp - 9 }, doy - (153 * mp + 2) / 5 + 1)
}

pub fn read_entries(file: &Path) -> std::io::Result<Vec<Value>> {
    let metadata = std::fs::symlink_metadata(file)?;
    if !metadata.file_type().is_file() { return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput,"a session file must be a regular file, never a symlink or directory")) }
    let mut whole = String::new();
    std::fs::File::open(file)?.read_to_string(&mut whole)?;
    Ok(whole.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok()).collect())
}

fn active_branch(entries: &[Value]) -> Vec<Value> {
    let chain = Vec::new();
    let Some(last) = entries.iter().rev().find(|entry| entry.get("id").and_then(Value::as_str).is_some()) else { return chain };
    let leaf = last.get("id").and_then(Value::as_str).unwrap_or("");
    crate::session_branches::chain_to(entries, leaf)
}

/// Serialize a turn or explicit-leaf fork. `leaf_id` overrides the Nth-turn boundary for omp and Pi.
pub fn fork_session_text(entries: &[Value], through_turns: u32, leaf_id: Option<&str>, id: &str, now_ms: i64, cwd: &str, parent_session: &str, remap_pi_ids: bool, source_path: &Path) -> Result<String, String> {
    let slot = entries.iter().take_while(|entry| entry.get("type").and_then(Value::as_str) != Some("session")).find(|entry| entry.get("type").and_then(Value::as_str) == Some("title"));
    let header = entries.iter().find(|entry| entry.get("type").and_then(Value::as_str) == Some("session")).ok_or_else(|| "Session file has no header".to_string())?;
    let body: Vec<Value> = entries.iter().filter(|entry| !matches!(entry.get("type").and_then(Value::as_str),Some("title"|"session"))).cloned().collect();
    let branch = if let Some(leaf) = leaf_id { crate::session_branches::chain_to(entries, leaf) } else { active_branch(&body) };
    if branch.is_empty() { return Err("That branch is not in the session".to_string()) }
    let mut cut = branch.len();
    let mut turn = 0;
    if leaf_id.is_none() {
        for (at, entry) in branch.iter().enumerate() {
            if entry.get("type").and_then(Value::as_str) == Some("message") && entry.get("message").and_then(|message| message.get("role")).and_then(Value::as_str) == Some("user") {
                turn += 1;
                if turn > through_turns { cut = at; break }
            }
        }
    }
    let branch = &branch[..cut];
    let kept_ids: HashSet<&str> = branch.iter().filter_map(|entry| entry.get("id").and_then(Value::as_str)).collect();
    let mut remap = HashMap::new();
    if remap_pi_ids { for old in &kept_ids { remap.insert((*old).to_string(), uuid_v4()); } }
    let mut lines = Vec::new();
    if let Some(title) = slot { lines.push(serde_json::to_string(title).map_err(|error| error.to_string())?); }
    let mut head = json!({
        "type":"session", "version":header.get("version").cloned().unwrap_or(json!(3)), "id":id,
        "timestamp":iso_time(now_ms),"cwd":cwd,"parentSession":if remap_pi_ids { source_path.to_string_lossy().to_string() } else { parent_session.to_string() },
    });
    for key in ["title", "titleSource", "providerPromptCacheKey"] {
        if let Some(value) = header.get(key) { head[key] = value.clone(); }
    }
    if remap_pi_ids && head.get("title").is_some() && head.get("titleSource").is_none() { head["titleSource"] = json!("auto"); }
    lines.push(serde_json::to_string(&head).map_err(|error| error.to_string())?);
    for original in branch {
        if ["firstKeptEntryId", "fromId", "targetId", "parentId"].iter().any(|key| original.get(*key).and_then(Value::as_str).is_some_and(|id| !kept_ids.contains(id))) { continue }
        let mut copy = original.clone();
        if let Some(old) = copy.get("id").and_then(Value::as_str) {
            if let Some(new) = remap.get(old) { copy["id"] = json!(new); }
        }
        for key in ["parentId", "fromId", "targetId", "firstKeptEntryId"] {
            if let Some(old) = copy.get(key).and_then(Value::as_str) {
                match remap.get(old) {
                    Some(new) => copy[key] = json!(new),
                    None if remap_pi_ids && key == "firstKeptEntryId" => { copy.as_object_mut().expect("entry is an object").remove(key); }
                    None => {}
                }
            }
        }
        lines.push(serde_json::to_string(&copy).map_err(|error| error.to_string())?);
    }
    if lines.len() <= 1 + usize::from(slot.is_some()) { return Err("There is nothing before that turn to fork".to_string()) }
    Ok(format!("{}\n", lines.join("\n")))
}

/// A handoff transcript is a new session in Pi's v3 layout. Tool records become labelled prose;
/// no foreign provider call is replayed as if the new model made it.
pub fn seed_session_text(id: &str, cwd: &str, now_ms: i64, seed_entries: &[Value]) -> String {
    let mut lines = vec![serde_json::to_string(&json!({"type":"session","version":3,"id":id,"timestamp":iso_time(now_ms),"cwd":cwd})).expect("serializing a static header")];
    let mut parent = Value::Null;
    for (at, entry) in seed_entries.iter().enumerate() {
        let old_id: [u8; 4] = rand::random();
        let entry_id = old_id.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
        let timestamp = now_ms + at as i64;
        let mut next = entry.clone();
        next["id"] = json!(entry_id);
        next["parentId"] = parent;
        next["timestamp"] = json!(iso_time(timestamp));
        // Pi-family message entries carry an epoch timestamp in the nested message too, unlike
        // the RFC-3339 entry timestamp. Usage and handoff attribution read these native fields.
        if let Some(message) = next.get_mut("message") { message["timestamp"] = json!(timestamp); }
        parent = json!(entry_id);
        lines.push(serde_json::to_string(&next).unwrap_or_default());
    }
    format!("{}\n", lines.join("\n"))
}

/// Create one new session file, keeping the source untouched. The caller chooses its private dir.
/// omp's native `seedChat` names a new file, then links the seed into that exact name. The helper
/// below owns the same private, exclusive-creation guarantee for Pi/omp, never overwrites a source.
pub fn link_new_session(target:&Path,body:&str)->std::io::Result<()>{
    let Some(dir)=target.parent()else{return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput,"a session file needs a directory"))};
    std::fs::create_dir_all(dir)?;
    let tmp=target.with_extension(format!("jsonl.{}.tmp",std::process::id()));
    {
        #[allow(unused_imports)]
        use std::os::unix::fs::OpenOptionsExt;
        let mut options=std::fs::OpenOptions::new();options.write(true).create_new(true);
        #[cfg(unix)]options.mode(0o600);
        let mut file=options.open(&tmp)?;file.write_all(body.as_bytes())?;file.sync_all()?;
    }
    // Hard link holds the sole native name; replacing an already-existing target is forbidden.
    let linked=std::fs::hard_link(&tmp,target).and_then(|_|std::fs::remove_file(&tmp));
    if linked.is_err(){let _=std::fs::remove_file(&tmp);}
    linked
}

pub fn write_new_session(dir: &Path, prefix: &str, id: &str, body: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)] {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    let target = dir.join(format!("{prefix}_{id}.jsonl"));
    let tmp = dir.join(format!(".{prefix}_{id}.{}.tmp", std::process::id()));
    {
        #[allow(unused_imports)]
        use std::os::unix::fs::OpenOptionsExt;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)] options.mode(0o600);
        let mut file = options.open(&tmp)?;
        file.write_all(body.as_bytes())?;
        file.sync_all()?;
    }
    if target.exists() { let _ = std::fs::remove_file(&tmp); return Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists,"refusing to replace an existing session file")) }
    // The target path did not exist. Session writers never rename over a live source.
    std::fs::rename(&tmp, &target)?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pi_with_nobody_signed_in_has_no_default_model() {
        assert_eq!(default_model_of(&json!({"model":{"provider":"unknown","id":"unknown"},"thinkingLevel":"medium"})), None);
        assert_eq!(default_model_of(&json!({"model":{"provider":"p","id":"m"},"thinkingLevel":"high"})), Some(json!({"model":"p/m","thinkingLevel":"high"})));
    }
    #[test]
    fn forks_follow_the_active_branch_and_never_the_abandoned_answer() {
        let entries = vec![
            json!({"type":"title","title":"kept"}),
            json!({"type":"session","id":"source","version":3,"cwd":"/p","title":"kept"}),
            json!({"type":"message","id":"u1","parentId":null,"message":{"role":"user","content":"one"}}),
            json!({"type":"message","id":"old","parentId":"u1","message":{"role":"assistant","content":"old"}}),
            json!({"type":"message","id":"new","parentId":"u1","message":{"role":"assistant","content":"new"}}),
            json!({"type":"message","id":"u2","parentId":"new","message":{"role":"user","content":"two"}}),
        ];
        let body = fork_session_text(&entries, 1, None, "copy", 0, "/p", "source", false, Path::new("source.jsonl")).unwrap();
        assert!(body.contains("\"id\":\"u1\""));
        assert!(!body.contains("\"u2\""));
        assert!(!body.contains("\"old\""));
        assert!(body.contains("\"new\""));
        assert!(body.contains("\"parentSession\":\"source\""));
        assert!(fork_session_text(&entries, 0, None, "copy", 0, "/p", "source", false, Path::new("source.jsonl")).is_err());
    }

    #[test]
    fn an_explicit_leaf_forks_a_path_other_than_the_active_one() {
        let entries = vec![json!({"type":"session","id":"source"}),json!({"type":"message","id":"u","parentId":null,"message":{"role":"user","content":"one"}}),json!({"type":"message","id":"a","parentId":"u","message":{"role":"assistant","content":"old"}}),json!({"type":"message","id":"b","parentId":"u","message":{"role":"assistant","content":"new"}})];
        let body = fork_session_text(&entries, 0, Some("a"), "copy", 0, "/p", "source", true, Path::new("source.jsonl")).unwrap();
        let parsed: Vec<Value> = body.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        // Branch `a` has one ancestor prompt; Pi's copy has a header and those two body entries.
        assert_eq!(parsed.len(),3);
        let new_u = parsed[1]["id"].as_str().unwrap();
        assert_ne!(new_u,"u");
        assert_eq!(parsed[2]["parentId"],new_u);
        assert!(body.contains("source.jsonl"));
    }

    #[test]
    fn new_files_are_private_and_have_the_native_timestamp_shape() {
        let id = uuidv7(1_792_579_200_123);
        assert_eq!(id.len(), 36);
        assert_eq!(&id[14..15], "7");
        assert_eq!(session_file_timestamp(0), "1970-01-01T00-00-00-000Z");
        let root = std::env::temp_dir().join(format!("awui-session-write-{}", rand::random::<u64>()));
        let file = write_new_session(&root,"session","s","{}\n").unwrap();
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(root);
    }
}
