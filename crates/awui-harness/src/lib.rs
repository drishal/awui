//! The harness boundary (`src/server/harness/`): what an agent's chat tells the
//! server, in one normalized vocabulary, and the deterministic stand-in the tests
//! drive. SDK and wire shapes stay inside an adapter.
pub mod chats;
pub mod fake;
pub mod types;
