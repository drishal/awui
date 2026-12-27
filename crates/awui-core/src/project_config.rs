//! A project's own `awui.yml` (`src/server/project-config.ts`): the base ref a new worktree
//! starts from, gitignored folders it shares, and one setup command. It is UNTRUSTED input — a
//! repository anyone can propose a change to — so the command never runs on its own: awui
//! records the file's hash in its own state folder once a person trusts that exact file, and a
//! run needs both the trust and an explicit request. Nothing here writes to the repository.
use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

/// The file a repository declares its own worktree behaviour in.
pub const PROJECT_CONFIG_FILE: &str = "awui.yml";
/// The most of it awui reads: a settings file, not a script or a dataset.
const MAX_CONFIG_BYTES: u64 = 64 * 1024;
const MAX_SHARED_ENTRIES: usize = 32;
const MAX_ENTRY_CHARS: usize = 256;
const MAX_SETUP_CHARS: usize = 1_000;
const MAX_SKILL_ENTRIES: usize = 32;
const MAX_SKILL_CHARS: usize = 4_000;

/// A file as read: its short hash, its settings, and why they were refused when they were.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectConfigFile {
    pub hash: String,
    pub config: Value,
    pub problem: Option<String>,
}

fn short_hash(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().take(8).map(|byte| format!("{byte:02x}")).collect()
}

/// A path a repository may name: project-relative, never absolute and never through `..`.
fn contained(entry: &str) -> bool {
    !crate::platform::leaves_project(entry) && !entry.split('\\').any(|part| part == "..")
}

fn bounded_string(value: Option<&Value>, cap: usize) -> Option<String> {
    let text = value?.as_str()?.trim();
    (!text.is_empty() && text.chars().count() <= cap).then(|| text.to_string())
}

/// Read the project's `awui.yml`: its settings, its hash, or (a bad or oversized file) the
/// problem and no settings. A missing file is None.
pub fn read(root: &Path) -> Option<ProjectConfigFile> {
    let bytes = std::fs::read(root.join(PROJECT_CONFIG_FILE)).ok()?;
    let hash = short_hash(&bytes);
    if bytes.len() as u64 > MAX_CONFIG_BYTES {
        return Some(ProjectConfigFile {
            hash,
            config: json!({}),
            problem: Some(format!("{PROJECT_CONFIG_FILE} is larger than {} KB", MAX_CONFIG_BYTES / 1024)),
        });
    }
    let text = String::from_utf8_lossy(&bytes);
    let doc: serde_norway::Value = match serde_norway::from_str(&text) {
        Ok(doc) => doc,
        Err(error) => {
            return Some(ProjectConfigFile { hash, config: json!({}), problem: Some(format!("{PROJECT_CONFIG_FILE}: {error}")) });
        }
    };
    let Some(map) = doc.as_mapping() else {
        return Some(ProjectConfigFile { hash, config: json!({}), problem: Some(format!("{PROJECT_CONFIG_FILE} must be an object")) });
    };
    let mut config = Map::new();
    for (key, value) in map {
        let Some(name) = key.as_str() else {
            return Some(ProjectConfigFile { hash, config: json!({}), problem: Some("a key is not a string".to_string()) });
        };
        match name {
            "base" => match bounded_string(Some(&yaml_json(value)), MAX_ENTRY_CHARS) {
                Some(base) if contained(&base) => {
                    config.insert("base".into(), json!(base));
                }
                Some(_) => return Some(ProjectConfigFile { hash, config: json!({}), problem: Some("base: must be a ref inside the repository".to_string()) }),
                None => return Some(ProjectConfigFile { hash, config: json!({}), problem: Some("base: must be a non-empty string".to_string()) }),
            },
            "shared" => {
                let Some(list) = value.as_sequence() else {
                    return Some(ProjectConfigFile { hash, config: json!({}), problem: Some("shared: must be a list".to_string()) });
                };
                if list.len() > MAX_SHARED_ENTRIES {
                    return Some(ProjectConfigFile { hash, config: json!({}), problem: Some(format!("shared: at most {MAX_SHARED_ENTRIES} entries")) });
                }
                let mut out = Vec::new();
                for entry in list {
                    let Some(path) = bounded_string(Some(&yaml_json(entry)), MAX_ENTRY_CHARS).filter(|path| contained(path)) else {
                        return Some(ProjectConfigFile { hash, config: json!({}), problem: Some("shared: each entry must stay inside the project".to_string()) });
                    };
                    out.push(json!(path));
                }
                config.insert("shared".into(), Value::Array(out));
            }
            "setup" => match bounded_string(Some(&yaml_json(value)), MAX_SETUP_CHARS) {
                Some(setup) => {
                    config.insert("setup".into(), json!(setup));
                }
                None => return Some(ProjectConfigFile { hash, config: json!({}), problem: Some("setup: must be a non-empty string".to_string()) }),
            },
            "skills" => {
                let Some(entries) = value.as_mapping() else {
                    return Some(ProjectConfigFile { hash, config: json!({}), problem: Some("skills: must be a map".to_string()) });
                };
                if entries.len() > MAX_SKILL_ENTRIES {
                    return Some(ProjectConfigFile { hash, config: json!({}), problem: Some(format!("skills: at most {MAX_SKILL_ENTRIES} entries")) });
                }
                let mut skills = BTreeMap::new();
                for (key, text) in entries {
                    let (Some(name), Some(text)) = (key.as_str(), bounded_string(Some(&yaml_json(text)), MAX_SKILL_CHARS)) else {
                        return Some(ProjectConfigFile { hash, config: json!({}), problem: Some("skills: each is a name and a text".to_string()) });
                    };
                    if name.is_empty() || name.chars().count() > 64 || !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
                        return Some(ProjectConfigFile { hash, config: json!({}), problem: Some(format!("skills: \"{name}\" is not a name")) });
                    }
                    skills.insert(name.to_string(), text);
                }
                config.insert("skills".into(), serde_json::to_value(skills).unwrap_or(Value::Null));
            }
            other => {
                return Some(ProjectConfigFile { hash, config: json!({}), problem: Some(format!("{other}: is not a setting awui.yml may name")) });
            }
        }
    }
    Some(ProjectConfigFile { hash, config: Value::Object(config), problem: None })
}

/// serde_norway's value as the JSON the rest of the server speaks.
fn yaml_json(value: &serde_norway::Value) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

/// The trust a person gave one exact version of one project's file, in the state folder.
pub struct Trust {
    file: Option<std::path::PathBuf>,
    trusted: std::sync::Mutex<std::collections::HashMap<String, String>>,
}

impl Trust {
    pub fn open(state_dir: &Path) -> Self {
        let file = state_dir.join("project-config-trust.json");
        let mut map = std::collections::HashMap::new();
        if let Ok(text) = std::fs::read_to_string(&file)
            && let Ok(Value::Object(rows)) = serde_json::from_str::<Value>(&text)
        {
            for (root, hash) in rows {
                if let Some(hash) = hash.as_str().filter(|hash| !hash.is_empty()) {
                    map.insert(root, hash.to_string());
                }
            }
        }
        Self { file: Some(file), trusted: std::sync::Mutex::new(map) }
    }

    pub fn is_trusted(&self, root: &str, hash: &str) -> bool {
        self.trusted.lock().is_ok_and(|map| map.get(root).is_some_and(|known| known == hash))
    }

    pub fn trust(&self, root: &str, hash: &str) {
        if let Ok(mut map) = self.trusted.lock() {
            map.insert(root.to_string(), hash.to_string());
            if let Some(file) = &self.file {
                let body: Value = Value::Object(map.iter().map(|(root, hash)| (root.clone(), json!(hash))).collect());
                let text = serde_json::to_string(&body).unwrap_or_default();
                let tmp = file.with_extension("json.tmp");
                if std::fs::write(&tmp, text.as_bytes()).is_ok() {
                    let _ = std::fs::rename(&tmp, file);
                }
            }
        }
    }
}
