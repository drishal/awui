//! The shared memory book's wire types (`src/shared/memory.ts`), used by the native client's
//! Memory screen and Settings → Memory. Serde ignores fields a newer server adds.
use serde::{Deserialize, Serialize};

/// `GET /api/memory/status`: the book's live counts and feature switches.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MemoryStatus {
    pub enabled: bool,
    pub path: String,
    pub oversized: u32,
    pub chapters: u32,
    pub notes: u32,
    pub journal_digests: u32,
    pub appendices: u32,
    pub recall: MemoryRecallStatus,
    pub web: MemoryWebStatus,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MemoryRecallStatus {
    pub enabled: bool,
    pub budget_tokens: u32,
    pub max_chars: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MemoryWebStatus {
    pub enabled: bool,
}

/// `GET /api/memory/project`: the book's id for the open project, empty when unknown.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MemoryProject {
    pub project: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MemoryChapterRow {
    pub rel: String,
    pub scope: String,
    pub project: Option<String>,
    pub chapter: String,
    pub title: String,
    pub summary: String,
    pub sections: Vec<String>,
    pub notes: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MemoryAppendixRow {
    pub rel: String,
    pub scope: String,
    pub project: Option<String>,
    pub summary: String,
    pub date: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MemoryHitRow {
    pub rel: String,
    pub section: String,
    pub text: String,
    pub score: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MemoryList {
    pub chapters: Vec<MemoryChapterRow>,
    pub appendices: Vec<MemoryAppendixRow>,
    pub hits: Option<Vec<MemoryHitRow>>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MemoryChapterText {
    pub rel: String,
    pub text: String,
    pub hash: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MemoryChangeView {
    pub id: String,
    pub at: f64,
    pub kind: String,
    pub rel: String,
    pub note: String,
    pub undone: bool,
}

/// `GET /api/memory/changes`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MemoryChanges {
    pub changes: Vec<MemoryChangeView>,
}

/// `POST /api/memory/notes`: `ok` false carries the server's refusal sentence in `note`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MemoryNoteResult {
    pub ok: bool,
    pub rel: String,
    pub note: String,
    pub change_id: Option<String>,
    pub undo: Option<MemoryChangeView>,
}

/// `POST /api/memory/changes/:id/undo`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MemoryUndoResult {
    pub ok: bool,
    pub rel: String,
    pub text: Option<String>,
    pub state: MemoryChangeView,
}
