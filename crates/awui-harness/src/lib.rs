//! The harness boundary (`src/server/harness/`): what an agent's chat tells the
//! server, in one normalized vocabulary, and the deterministic stand-in the tests
//! drive. SDK and wire shapes stay inside an adapter.
pub mod acp;
pub mod acp_updates;

pub mod dsh_transcript;
pub mod grok_transcript;
pub mod grok_host;
pub mod grok;
pub mod dsh;
pub mod opencode_tools;
pub mod registry;
pub mod discovery;
pub mod launch;
pub mod chats;
mod context_reading;
pub mod codemode;
pub mod checkpoints;
pub mod deferred;
pub mod fake;
pub mod hermes;
pub mod hermes_canonical;
pub mod hermes_gateway;
pub mod http;
pub mod job_files;
pub mod jobs;
pub mod opencode;
pub mod opencode_children;
pub mod opencode_messages;
pub mod opencode_updates;
pub mod output_facts;
pub mod history;
pub mod handoff;
pub mod subagents;
mod streamed_input;
pub mod suggestion;
pub mod pi;
pub mod pi_events;
pub mod pi_rpc;
pub mod pi_sessions;
pub mod render_token;
pub mod render_transport;
pub mod session_branches;
pub mod session_files;
mod stderr_tail;
mod listing_cache;
pub mod jsonl;
pub mod jsonrpc;
pub mod todos;
pub mod tool_diff;
pub mod tool_kind;
pub mod tool_launch;
pub mod transcript_cache;
pub mod file_cache;
pub mod types;
pub mod version;
pub mod claude;
pub mod codex;
pub mod codex_exec;
pub mod codex_socket;
pub mod codex_transcript;
pub mod claude_sessions;

pub mod normalizer;
#[cfg(test)]
mod history_golden;
#[cfg(test)]
pub mod testing;
