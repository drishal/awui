//! The deterministic stand-in (`src/server/harness/fake.ts`): a chat that answers
//! a prompt from a script chosen by the words in it, so routes and clients are
//! tested without a model, a CLI, or a network.
use std::time::Duration;

use tokio::sync::mpsc;

use crate::types::{Capabilities, DeltaField, HarnessEvent, HarnessStatus, NoticeLevel};

/// A fake chat's model, as the harness names it.
pub const FAKE_MODEL: &str = "fake-model";
/// How long each streamed chunk waits: enough for a live run to be observed, short
/// enough that a test never waits on it (the launcher sets AWUI_FAKE_DELAY_MS=0).
fn chunk_delay() -> Duration {
    match std::env::var("AWUI_FAKE_DELAY_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
    {
        Some(0) => Duration::ZERO,
        Some(ms) => Duration::from_millis(ms),
        None => Duration::from_millis(15),
    }
}

/// A harness whose chats run scripts.
#[derive(Debug, Clone)]
pub struct FakeAdapter {
    pub id: String,
    pub display_name: String,
}

impl Default for FakeAdapter {
    fn default() -> Self {
        Self {
            id: "fake".to_string(),
            display_name: "Fake".to_string(),
        }
    }
}

impl FakeAdapter {
    pub fn new(id: Option<&str>, display_name: Option<&str>) -> Self {
        Self {
            id: id.unwrap_or("fake").to_string(),
            display_name: display_name.unwrap_or("Fake").to_string(),
        }
    }

    /// The status row: always available, and the accent the registry gives the first adapter.
    pub fn status(&self) -> HarnessStatus {
        HarnessStatus {
            id: self.id.clone(),
            display_name: self.display_name.clone(),
            available: true,
            version: Some("fake-1".to_string()),
            version_detail: None,
            reason: None,
            warnings: Vec::new(),
            capabilities: Capabilities::default(),
            overrides: serde_json::Map::new(),
            accent: "link".to_string(),
        }
    }

    /// Open a chat: the session id exists before the first prompt, as it does for a
    /// harness that assigns one at launch.
    pub fn open(&self, resume: Option<&str>) -> (FakeChat, mpsc::UnboundedReceiver<HarnessEvent>) {
        let native_id = resume.map(str::to_string).unwrap_or_else(new_session_id);
        let (tx, rx) = mpsc::unbounded_channel();
        (
            FakeChat {
                adapter: self.clone(),
                native_id,
                tx,
            },
            rx,
        )
    }
}

fn new_session_id() -> String {
    let bytes: [u8; 8] = rand::random();
    format!(
        "fake-{}",
        bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
    )
}

/// One live fake chat: it streams a scripted answer for every prompt.
#[derive(Debug, Clone)]
pub struct FakeChat {
    pub adapter: FakeAdapter,
    pub native_id: String,
    tx: mpsc::UnboundedSender<HarnessEvent>,
}

impl FakeChat {
    /// Run one prompt's script: this returns once accepted, the events follow.
    pub fn prompt(&self, text: String, source: Option<&'static str>) {
        let tx = self.tx.clone();
        let says_tool = word(&text, "tool") || word(&text, "big");
        let big = word(&text, "big");
        let silent = word(&text, "silent");
        let fails = word(&text, "fail");
        tokio::spawn(async move {
            let send = |event: HarnessEvent| {
                let _ = tx.send(event);
            };
            send(HarnessEvent::UserMessage {
                text: text.clone(),
                image_count: None,
                source,
            });
            send(HarnessEvent::Busy);
            if fails {
                send(HarnessEvent::Notice {
                    level: NoticeLevel::Error,
                    text: "The fake harness was told to fail this run.".to_string(),
                });
                send(HarnessEvent::AssistantStart {
                    model: Some(FAKE_MODEL.to_string()),
                });
                send(HarnessEvent::AssistantEnd {
                    text: String::new(),
                    thinking: String::new(),
                    error: Some("The fake harness failed this run".to_string()),
                    usage: None,
                });
                send(HarnessEvent::Settled);
                return;
            }
            if silent {
                send(HarnessEvent::AssistantStart {
                    model: Some(FAKE_MODEL.to_string()),
                });
                send(HarnessEvent::AssistantEnd {
                    text: String::new(),
                    thinking: String::new(),
                    error: None,
                    usage: None,
                });
                send(HarnessEvent::Settled);
                return;
            }
            if says_tool {
                send(HarnessEvent::ToolStart {
                    tool_call_id: "fake-call-1".to_string(),
                    name: "read".to_string(),
                    args: serde_json::json!({ "path": "README.md" }),
                });
                send(HarnessEvent::ToolUpdate {
                    tool_call_id: "fake-call-1".to_string(),
                    output: if big {
                        "x".repeat(200_000)
                    } else {
                        "# Fake README\nhello".to_string()
                    },
                });
                send(HarnessEvent::ToolEnd {
                    tool_call_id: "fake-call-1".to_string(),
                    output: if big {
                        "x".repeat(200_000)
                    } else {
                        "# Fake README\nhello".to_string()
                    },
                    is_error: false,
                });
                tokio::time::sleep(chunk_delay()).await;
            }
            send(HarnessEvent::AssistantStart {
                model: Some(FAKE_MODEL.to_string()),
            });
            let thinking = format!("Considering: {}", text.chars().take(40).collect::<String>());
            for chunk in chunks(&thinking, 3) {
                tokio::time::sleep(chunk_delay()).await;
                send(HarnessEvent::AssistantDelta {
                    field: DeltaField::Thinking,
                    delta: chunk,
                });
            }
            let body = format!("Echo: {text}\n\n- line 1 with **markdown**");
            for chunk in chunks(&body, 8) {
                tokio::time::sleep(chunk_delay()).await;
                send(HarnessEvent::AssistantDelta {
                    field: DeltaField::Text,
                    delta: chunk,
                });
            }
            let usage = crate::types::StepUsage {
                input: 1200,
                output: (body.len() as u64).div_ceil(4),
                cache_read: 0,
                cache_write: 0,
            };
            send(HarnessEvent::AssistantEnd {
                text: body,
                thinking,
                error: None,
                usage: Some(usage),
            });
            send(HarnessEvent::Settled);
        });
    }
}

fn word(text: &str, wanted: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_')
        .any(|word| word.eq_ignore_ascii_case(wanted))
}

/// Split a body into pieces of at most `size` characters, at character boundaries.
fn chunks(body: &str, size: usize) -> Vec<String> {
    let chars: Vec<char> = body.chars().collect();
    chars
        .chunks(size.max(1))
        .map(|piece| piece.iter().collect())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_plain_prompt_streams_an_answer_and_settles() {
        let adapter = FakeAdapter::default();
        let (chat, mut rx) = adapter.open(None);
        chat.prompt("hello".to_string(), None);
        let mut text = String::new();
        let mut settled = false;
        while let Some(event) = rx.recv().await {
            match event {
                HarnessEvent::AssistantDelta {
                    field: DeltaField::Text,
                    delta,
                } => text.push_str(&delta),
                HarnessEvent::AssistantEnd { text: ended, .. } => text = ended,
                HarnessEvent::Settled => {
                    settled = true;
                    break;
                }
                _ => {}
            }
        }
        assert!(settled);
        assert!(text.starts_with("Echo: hello"));
    }

    #[test]
    fn a_word_decides_the_script() {
        assert!(word("please run the tool now", "tool"));
        assert!(!word("toolbox", "tool"));
        assert!(word("BIG output", "big"));
    }
}
