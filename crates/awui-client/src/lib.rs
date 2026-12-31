//! Blocking native HTTP and SSE client for terminal and headless interfaces.
//! Protocol and stream policy belongs to `awui-api`; this crate owns ureq and its reader thread.
mod client;
mod computer_calls;
mod stream;

pub use awui_api::*;
pub use client::{BringBackResult, Client, ClientBuilder, ClientError, ContinueOnResult, FallbackAnswer, HandoffResult, Interrupter, StartChatError, TerminalCreated, keep_alive};
mod terminal;

pub use stream::{ChatStream, StopHandle, StreamEvent, spawn_chat_stream, spawn_chat_stream_with_client};
pub use terminal::{TerminalStream, TerminalStreamStop};
