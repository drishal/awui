//! The theme library as the UI offers it: one list of choices (the built-in System, Light, and Dark, then
//! theme.yml and every library scheme) shared by the theme menu, palette, and Settings. This is the pure half of
//! `src/web/themes.ts`; fetching the library, previewing colours, and saving the selection belong to the host.

pub use awui_client::ThemeChoice;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The scheme's key in the theme lists.
pub fn scheme_key(id: Option<&str>) -> String { format!("scheme:{}", id.unwrap_or("")) }

/// A scheme's reported light or dark polarity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Polarity { Dark, Light }

/// Fonts a theme supplies.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeFonts {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sans: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mono: Option<String>,
}

/// One scheme the theme picker offers: a library file, or theme.yml (`id` null).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeEntry {
    pub id: Option<String>,
    pub name: String,
    pub polarity: Polarity,
    pub palette: BTreeMap<String, String>,
    pub vars: BTreeMap<String, String>,
    pub theme_color: Option<String>,
    #[serde(default)]
    pub fonts: ThemeFonts,
    pub read_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// One thing the theme menu offers. `key` is stable across lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeOption {
    pub key: String,
    pub label: String,
    /// The values config.yml holds once this option is chosen.
    pub theme: ThemeChoice,
    pub theme_scheme: Option<String>,
    /// Set for a scheme: its colours, for the swatch and preview.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<ThemeEntry>,
    /// Where the option comes from, for a hint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Every choice, built-ins first. A scheme that cannot be used is left out.
pub fn theme_options(entries: Option<&[ThemeEntry]>) -> Vec<ThemeOption> {
    let builtin = |key: &str, label: &str, theme: ThemeChoice, note: Option<&str>| ThemeOption {
        key: key.into(), label: label.into(), theme, theme_scheme: None, entry: None, note: note.map(str::to_string),
    };
    let mut out = vec![
        builtin("system", "System", ThemeChoice::System, Some("follows the device")),
        builtin("light", "Light", ThemeChoice::Light, None),
        builtin("dark", "Dark", ThemeChoice::Dark, None),
    ];
    for entry in entries.unwrap_or(&[]) {
        if entry.problem.as_ref().is_some_and(|problem| !problem.is_empty()) { continue; }
        let note = if entry.id.is_none() { Some("theme.yml") } else if entry.read_only { Some("read-only") } else { None };
        out.push(ThemeOption {
            key: scheme_key(entry.id.as_deref()), label: entry.name.clone(), theme: ThemeChoice::Base16,
            theme_scheme: entry.id.clone(), entry: Some(entry.clone()), note: note.map(str::to_string),
        });
    }
    out
}

/// The mode as it is painted, with a scheme distinct from theme.yml's base16 choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode { System, Light, Dark, Scheme }

/// Only the theme configuration the current key reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeSelection {
    pub theme: ThemeChoice,
    pub theme_scheme: Option<String>,
}

/// The choice config.yml holds now: the library pick for a scheme, the bare mode otherwise.
pub fn current_theme_key(ui: Option<&ThemeSelection>, mode: ThemeMode) -> String {
    if mode == ThemeMode::Scheme { scheme_key(ui.and_then(|ui| ui.theme_scheme.as_deref())) } else { mode.as_str().into() }
}

impl ThemeMode {
    fn as_str(self) -> &'static str {
        match self { Self::System => "system", Self::Light => "light", Self::Dark => "dark", Self::Scheme => "scheme" }
    }
}

/// A scheme as the page applies it (the same shape `/api/theme` answers).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeInfo {
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scheme: Option<String>,
    pub name: String,
    pub polarity: Polarity,
    pub vars: BTreeMap<String, String>,
    pub theme_color: Option<String>,
    pub fonts: ThemeFonts,
}

/// A library entry as the page applies it.
pub fn entry_info(entry: &ThemeEntry) -> ThemeInfo {
    ThemeInfo {
        source: "file".into(), scheme: entry.id.clone(), name: entry.name.clone(), polarity: entry.polarity,
        vars: entry.vars.clone(), theme_color: entry.theme_color.clone(), fonts: entry.fonts.clone(),
    }
}

/// What a choice paints: its mode, and the scheme behind `scheme`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OptionLook {
    pub mode: ThemeMode,
    pub info: Option<ThemeInfo>,
}

/// A choice's preview, from its own entry rather than the current theme.
pub fn option_look(option: &ThemeOption) -> OptionLook {
    match &option.entry {
        Some(entry) => OptionLook { mode: ThemeMode::Scheme, info: Some(entry_info(entry)) },
        None => OptionLook {
            mode: match option.theme { ThemeChoice::Light => ThemeMode::Light, ThemeChoice::Dark => ThemeMode::Dark, _ => ThemeMode::System },
            info: None,
        },
    }
}

/// The palette keys a swatch shows as chips, in order: red, yellow, green, cyan, blue, purple.
pub const CHIP_KEYS: [&str; 6] = ["base08", "base0A", "base0B", "base0C", "base0D", "base0E"];

/// A downloaded theme's file name: its id, else an ASCII slug of its name.
pub fn theme_file_name(id: Option<&str>, name: &str) -> String {
    let lower = name.chars().flat_map(char::to_lowercase).collect::<String>();
    let mut slug = String::new();
    let mut dash = false;
    for ch in lower.chars() {
        if ch.is_ascii_alphanumeric() {
            if dash && !slug.is_empty() { slug.push('-'); }
            slug.push(ch);
            dash = false;
        } else { dash = true; }
    }
    format!("{}.yml", id.unwrap_or(if slug.is_empty() { "theme" } else { &slug }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn entry(over: serde_json::Value) -> ThemeEntry {
        let mut value = json!({"id":"gruvbox-dark","name":"Gruvbox Dark","polarity":"dark","palette":{"base00":"#282828"},"vars":{"--bg":"#282828"},"themeColor":"#282828","fonts":{},"readOnly":false});
        value.as_object_mut().unwrap().extend(over.as_object().unwrap().clone());
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn offers_builtins_then_usable_schemes() {
        assert_eq!(theme_options(None).iter().map(|o| o.key.as_str()).collect::<Vec<_>>(), ["system", "light", "dark"]);
        let options = theme_options(Some(&[entry(json!({"id":null,"name":"Stylix","readOnly":true})), entry(json!({})), entry(json!({"id":"linked","readOnly":true})), entry(json!({"problem":"no palette"}))]));
        assert_eq!(options.iter().map(|o| o.key.as_str()).collect::<Vec<_>>(), ["system", "light", "dark", "scheme:", "scheme:gruvbox-dark", "scheme:linked"]);
        assert_eq!(options[3].note.as_deref(), Some("theme.yml"));
        assert_eq!(options[4].note, None);
        assert_eq!(options[5].note.as_deref(), Some("read-only"));
    }

    #[test]
    fn current_key_and_look_select_their_own_scheme() {
        let ui = ThemeSelection { theme: ThemeChoice::Base16, theme_scheme: Some("nord".into()) };
        assert_eq!(current_theme_key(Some(&ui), ThemeMode::Scheme), "scheme:nord");
        assert_eq!(current_theme_key(None, ThemeMode::Scheme), "scheme:");
        assert_eq!(current_theme_key(None, ThemeMode::Dark), "dark");
        let options = theme_options(Some(&[entry(json!({}))]));
        assert_eq!(option_look(&options[0]), OptionLook { mode: ThemeMode::System, info: None });
        assert_eq!(option_look(&options[3]), OptionLook { mode: ThemeMode::Scheme, info: Some(entry_info(&options[3].entry.clone().unwrap())) });
        assert_eq!(entry_info(&entry(json!({"id":null}))).scheme, None);
    }

    #[test]
    fn file_names_use_an_id_or_ascii_slug() {
        assert_eq!(theme_file_name(Some("nord"), "Nord"), "nord.yml");
        assert_eq!(theme_file_name(None, "Stylix: My Scheme!"), "stylix-my-scheme.yml");
        assert_eq!(theme_file_name(None, "!!!"), "theme.yml");
        assert_eq!(theme_file_name(None, "  --A__B--  "), "a-b.yml");
        assert_eq!(theme_file_name(None, "Straße"), "stra-e.yml");
    }
}
