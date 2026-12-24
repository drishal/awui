//! The memory book: pi-book's plain-Markdown directory format, ported so the
//! Rust server reads and writes the same bytes as the TypeScript server and the
//! user's pi-book extension. Parse keeps each file's raw text, so serializing
//! an unedited file returns it byte for byte, unknown lines included.
pub mod archive;
pub mod book;
pub mod capture;
pub mod recall;
pub mod tool;
pub mod privacy;
pub mod service;
pub mod search;
pub mod store;
pub mod text;
