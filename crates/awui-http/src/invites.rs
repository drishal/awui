//! Additive grants for limited remote sessions (`src/server/grants.ts`). A password
//! sign-in is full access; an invitation's own one-time secret mints a session whose
//! cookie carries only the invitation's id, so an edit or a revocation applies on
//! the next request. Only the secret's hash is stored.
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::security::now_millis;

const B64: base64::engine::general_purpose::GeneralPurpose =
    base64::engine::general_purpose::URL_SAFE_NO_PAD;

/// The fixed grant vocabulary. Never extend it without a route that checks it.
pub const GRANTS: [&str; 7] = [
    "chat.read",
    "chat.write",
    "chat.approve",
    "settings.manage",
    "workspaces.manage",
    "routines.manage",
    "boards.manage",
];

/// Invitations remembered at once; each is a few dozen bytes.
const MAX_INVITES: usize = 200;

pub fn is_grant(value: &str) -> bool {
    GRANTS.contains(&value)
}

/// An invitation as the panel sees it: never the secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Invite {
    pub id: String,
    pub name: String,
    pub grants: Vec<String>,
    #[serde(rename = "createdAt")]
    pub created_at: i64,
}

/// A stored invitation: the panel's view plus the one-way hash of its sign-in secret.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct InviteRecord {
    id: String,
    name: String,
    grants: Vec<String>,
    #[serde(rename = "createdAt")]
    created_at: i64,
    #[serde(rename = "secretHash")]
    secret_hash: String,
}

impl InviteRecord {
    fn view(&self) -> Invite {
        Invite {
            id: self.id.clone(),
            name: self.name.clone(),
            grants: self.grants.clone(),
            created_at: self.created_at,
        }
    }
}

/// A secret at rest: 256 random bits, so a plain SHA-256 is enough to verify one.
fn hash_secret(secret: &str) -> String {
    Sha256::digest(secret.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The invitations this server knows, kept in the state folder beside the signed-out list.
#[derive(Debug)]
pub struct InviteStore {
    invites: Mutex<BTreeMap<String, InviteRecord>>,
    file: Option<std::path::PathBuf>,
}

impl InviteStore {
    /// Read the file once (a status check per request then never waits).
    pub fn open(file: Option<std::path::PathBuf>) -> Self {
        let mut invites = BTreeMap::new();
        if let Some(file) = &file
            && let Ok(text) = std::fs::read_to_string(file)
            && let Ok(data) = serde_json::from_str::<BTreeMap<String, serde_json::Value>>(&text)
        {
            for (id, raw) in data {
                if invites.len() >= MAX_INVITES {
                    break;
                }
                if let Ok(record) = serde_json::from_value::<InviteRecord>(raw) {
                    if record.name.is_empty()
                        || record.secret_hash.len() != 64
                        || record.grants.is_empty()
                    {
                        continue;
                    }
                    let grants: Vec<String> =
                        record.grants.into_iter().filter(|g| is_grant(g)).collect();
                    if grants.is_empty() {
                        continue;
                    }
                    invites.insert(id, InviteRecord { grants, ..record });
                }
            }
        }
        Self {
            invites: Mutex::new(invites),
            file,
        }
    }

    /// Newest first, as the panel lists them.
    pub fn list(&self) -> Vec<Invite> {
        let Ok(held) = self.invites.lock() else {
            return Vec::new();
        };
        let mut out: Vec<InviteRecord> = held.values().cloned().collect();
        out.sort_by_key(|record| std::cmp::Reverse(record.created_at));
        out.iter().map(InviteRecord::view).collect()
    }

    pub fn get(&self, id: &str) -> Option<Invite> {
        self.invites
            .lock()
            .ok()
            .and_then(|held| held.get(id).map(InviteRecord::view))
    }

    /// A new invitation and the secret that signs it in, shown once.
    pub fn create(&self, name: &str, grants: &[String]) -> (Invite, String) {
        let id: [u8; 16] = rand::random();
        let secret: [u8; 32] = rand::random();
        let secret = B64.encode(secret);
        let record = InviteRecord {
            id: id.iter().map(|b| format!("{b:02x}")).collect(),
            name: name.to_string(),
            grants: grants.to_vec(),
            created_at: now_millis(),
            secret_hash: hash_secret(&secret),
        };
        let view = record.view();
        if let Ok(mut held) = self.invites.lock() {
            held.insert(record.id.clone(), record);
            while held.len() > MAX_INVITES {
                let Some(oldest) = held
                    .values()
                    .min_by_key(|r| r.created_at)
                    .map(|r| r.id.clone())
                else {
                    break;
                };
                held.remove(&oldest);
            }
        }
        self.persist();
        (view, secret)
    }

    /// Whether a presented secret is the one this invitation was created with.
    pub fn verify_secret(&self, id: &str, secret: &str) -> bool {
        let Ok(held) = self.invites.lock() else {
            return false;
        };
        let Some(record) = held.get(id) else {
            return false;
        };
        if secret.is_empty() {
            return false;
        }
        let given = hash_secret(secret);
        given.len() == record.secret_hash.len()
            && bool::from(given.as_bytes().ct_eq(record.secret_hash.as_bytes()))
    }

    /// Edit one invitation in place; a revoked id stops resolving at once.
    pub fn update(
        &self,
        id: &str,
        name: Option<&str>,
        grants: Option<Vec<String>>,
    ) -> Option<Invite> {
        let Ok(mut held) = self.invites.lock() else {
            return None;
        };
        let record = held.get_mut(id)?;
        if let Some(name) = name.filter(|n| !n.trim().is_empty()) {
            record.name = name.trim().chars().take(80).collect();
        }
        if let Some(grants) = grants {
            record.grants = grants;
        }
        let view = record.view();
        drop(held);
        self.persist();
        Some(view)
    }

    pub fn remove(&self, id: &str) -> bool {
        let gone = self
            .invites
            .lock()
            .map(|mut held| held.remove(id).is_some())
            .unwrap_or(false);
        if gone {
            self.persist();
        }
        gone
    }

    /// The grants an invitation's session holds; an empty list once it is revoked.
    pub fn grants_of(&self, id: &str) -> Vec<String> {
        self.invites
            .lock()
            .ok()
            .and_then(|held| held.get(id).map(|r| r.grants.clone()))
            .unwrap_or_default()
    }

    fn persist(&self) {
        let Some(file) = &self.file else { return };
        let Ok(held) = self.invites.lock() else {
            return;
        };
        let data: BTreeMap<String, InviteRecord> = held
            .iter()
            .map(|(id, record)| (id.clone(), record.clone()))
            .collect();
        let data = serde_json::to_value(data).unwrap_or(serde_json::Value::Null);
        let file = file.to_path_buf();
        drop(held);
        tokio::spawn(async move {
            let _ = awui_core::state::write_json(&file, &data).await;
        });
    }
}

/// `invites.json` in the state folder.
pub fn invites_file_of(state_dir: &Path) -> std::path::PathBuf {
    state_dir.join("invites.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_checked_and_edits_apply_at_once() {
        let store = InviteStore::open(None);
        let (invite, secret) = store.create("Phone", &["chat.read".to_string()]);
        assert!(store.verify_secret(&invite.id, &secret));
        assert!(!store.verify_secret(&invite.id, "wrong"));
        assert_eq!(store.grants_of(&invite.id), vec!["chat.read".to_string()]);
        store.update(
            &invite.id,
            None,
            Some(vec!["chat.read".to_string(), "settings.manage".to_string()]),
        );
        assert_eq!(store.grants_of(&invite.id).len(), 2);
        assert!(store.remove(&invite.id));
        assert!(store.grants_of(&invite.id).is_empty());
        assert!(!store.verify_secret(&invite.id, &secret));
    }
}
