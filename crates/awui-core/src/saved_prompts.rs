//! Saved prompts (`src/server/saved-prompts.ts`): the server's one list for every
//! device, names unique, bounded, in the state folder.
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

/// Prompts kept at once; each is a line or a few of text.
pub const MAX_PROMPTS: usize = 300;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedPrompt {
    pub id: String,
    pub name: String,
    pub text: String,
    #[serde(rename = "createdAt")]
    pub created_at: i64,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// A prompt refusal with the status and code its route sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptError {
    pub status: u16,
    pub code: &'static str,
    pub message: String,
}

/// The saved prompts this server keeps.
#[derive(Debug)]
pub struct SavedPrompts {
    prompts: Mutex<Vec<SavedPrompt>>,
    file: Option<PathBuf>,
}

impl SavedPrompts {
    pub fn open(file: Option<PathBuf>) -> Self {
        let mut prompts = Vec::new();
        if let Some(file) = &file
            && let Ok(text) = std::fs::read_to_string(file)
            && let Ok(list) = serde_json::from_str::<Vec<SavedPrompt>>(&text)
        {
            prompts = list.into_iter().take(MAX_PROMPTS).collect();
        }
        Self {
            prompts: Mutex::new(prompts),
            file,
        }
    }

    pub fn list(&self) -> Vec<SavedPrompt> {
        self.prompts
            .lock()
            .map(|prompts| prompts.clone())
            .unwrap_or_default()
    }

    pub fn created(&self, name: &str, text: &str) -> Result<SavedPrompt, PromptError> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 80 {
            return Err(PromptError {
                status: 400,
                code: "invalid_request",
                message: "name: must be 1-80 characters".to_string(),
            });
        }
        if text.trim().is_empty() || text.chars().count() > 100_000 {
            return Err(PromptError {
                status: 400,
                code: "invalid_request",
                message: "text: must be 1-100000 characters".to_string(),
            });
        }
        let Ok(mut prompts) = self.prompts.lock() else {
            return Err(PromptError {
                status: 500,
                code: "internal",
                message: "The prompt list is unavailable".to_string(),
            });
        };
        if prompts
            .iter()
            .any(|prompt| prompt.name.eq_ignore_ascii_case(name))
        {
            return Err(PromptError {
                status: 409,
                code: "prompt_name_taken",
                message: "A saved prompt already has that name".to_string(),
            });
        }
        if prompts.len() >= MAX_PROMPTS {
            return Err(PromptError {
                status: 409,
                code: "prompt_limit",
                message: "Delete a saved prompt before saving another".to_string(),
            });
        }
        let random: [u8; 8] = rand::random();
        let prompt = SavedPrompt {
            id: random.iter().map(|b| format!("{b:02x}")).collect(),
            name: name.to_string(),
            text: text.to_string(),
            created_at: now_ms(),
        };
        prompts.push(prompt.clone());
        drop(prompts);
        self.save();
        Ok(prompt)
    }

    pub fn remove(&self, id: &str) -> bool {
        let gone = self
            .prompts
            .lock()
            .map(|mut prompts| {
                let before = prompts.len();
                prompts.retain(|prompt| prompt.id != id);
                prompts.len() != before
            })
            .unwrap_or(false);
        if gone {
            self.save();
        }
        gone
    }

    fn save(&self) {
        let Some(file) = &self.file else { return };
        let Ok(prompts) = self.prompts.lock() else {
            return;
        };
        let data = prompts.clone();
        let file = file.clone();
        drop(prompts);
        tokio::spawn(async move {
            let _ = crate::state::write_json(&file, &data).await;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_unique_and_removal_needs_a_real_id() {
        let store = SavedPrompts::open(None);
        let made = store.created("contract", "hello").unwrap();
        assert!(store.created("contract", "again").is_err());
        assert!(store.remove(&made.id));
        assert!(!store.remove(&made.id));
    }
}
