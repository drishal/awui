//! The server's theme-library shapes, shared by native theme choosers. Listing is read-only;
//! the write forms are POST/PUT/DELETE `/api/themes`, exactly as `ThemeLibrary.tsx` sends them.
//! Selection still goes through `PUT /api/settings`; no local theme file is read or edited.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeList {
    #[serde(default)]
    pub themes: Vec<ThemeEntry>,
    #[serde(default)]
    pub selected: Option<String>,
    #[serde(default)]
    pub writable: bool,
    #[serde(default)]
    pub max: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeEntry {
    pub id: Option<String>,
    pub name: String,
    pub polarity: ThemePolarity,
    #[serde(default)]
    pub palette: BTreeMap<String, String>,
    #[serde(default)]
    pub vars: BTreeMap<String, String>,
    pub theme_color: Option<String>,
    #[serde(default)]
    pub fonts: ThemeFonts,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePolarity { Dark, Light }

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeFonts {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sans: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mono: Option<String>,
}

impl ThemeFonts {
    fn is_empty(&self) -> bool { self.sans.is_none() && self.mono.is_none() }
}

/// A scheme as the create/update calls send it (`themeSchemeSchema`): the server checks it
/// again exactly as it checks a file, so palette keys and colour spelling stay the server's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeSchemeInput {
    pub name: String,
    pub variant: ThemePolarity,
    pub palette: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "ThemeFonts::is_empty")]
    pub fonts: ThemeFonts,
}

/// What DELETE `/api/themes/:id` answers: the id, and the YAML the file held so Undo can POST it back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeDeleted {
    pub id: String,
    pub yaml: String,
}
