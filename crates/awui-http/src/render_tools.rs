//! The render tool catalogue shared with TypeScript's `src/shared/render-tools.ts`.
//! The checked-in fixture is generated from that source of truth and served
//! byte-for-byte by `GET /api/render/tools`; the same bytes are written to
//! `<state>/render/tools.json` before a harness child spawns. Tool names,
//! marker and bounds stay here so the call route and the extension agree.
use serde::{Deserialize, Serialize};

pub const RENDER_TOOL_NAME: &str = "render_html";
pub const BROWSER_ACTION_TOOL_NAME: &str = "browser_action";
pub const RENDER_MARKER: &str = "awui-html-render:";
/// Frame height when the model omits one (`HTML_RENDER_DEFAULT_HEIGHT`).
pub const DEFAULT_HEIGHT: f64 = 320.0;
/// The exact JSON document TypeScript's `JSON.stringify({ tools, instructions })` produced.
pub const CATALOGUE_JSON: &str = include_str!("../tests/fixtures/render-tools.json");

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenderTool {
    pub name: String,
    pub description: String,
    pub parameters: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogueDocument {
    pub tools: Vec<RenderTool>,
    pub instructions: String,
}

pub fn catalogue() -> CatalogueDocument {
    serde_json::from_str(CATALOGUE_JSON).expect("checked-in render catalogue JSON")
}

/// A page title as `htmlRenderTitle` produces it: trimmed, at most 200
/// characters, and "HTML" when nothing usable remains.
pub fn html_render_title(title: Option<&str>) -> String {
    let Some(title) = title else {
        return "HTML".to_string();
    };
    let trimmed = title.trim();
    let cut: String = trimmed.chars().take(awui_view::rendered_page::MAX_TITLE).collect();
    if cut.is_empty() {
        "HTML".to_string()
    } else {
        cut
    }
}

/// Write the catalogue atomically with mode 0600, creating the render folder.
pub fn write_catalogue(path: &std::path::Path) -> Result<(), String> {
    let directory = path.parent().ok_or_else(|| "render catalogue has no folder".to_string())?;
    std::fs::create_dir_all(directory).map_err(|error| error.to_string())?;
    let tmp = path.with_extension(format!("json.{}.{:x}.tmp", std::process::id(), rand::random::<u64>()));
    std::fs::write(&tmp, CATALOGUE_JSON).map_err(|error| error.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600)).map_err(|error| error.to_string())?;
    }
    std::fs::rename(tmp, path).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn golden_catalogue_is_byte_for_byte_identical_to_typescript_output() {
        let expected = include_bytes!("../tests/fixtures/render-tools.json");
        assert_eq!(serde_json::to_vec(&catalogue()).unwrap(), expected);
        assert_eq!(CATALOGUE_JSON.as_bytes(), expected);
        let tools = catalogue().tools;
        assert_eq!(tools.len(), 2);
        assert_eq!(tools[0].name, RENDER_TOOL_NAME);
        assert_eq!(tools[1].name, BROWSER_ACTION_TOOL_NAME);
        assert!(catalogue().instructions.contains(RENDER_TOOL_NAME));
    }

    #[test]
    fn titles_trim_default_and_bound_like_typescript() {
        assert_eq!(html_render_title(None), "HTML");
        assert_eq!(html_render_title(Some("   ")), "HTML");
        assert_eq!(html_render_title(Some("  My Page  ")), "My Page");
        assert_eq!(html_render_title(Some(&"x".repeat(250))).chars().count(), 200);
    }

    #[test]
    fn the_catalogue_file_is_written_privately_and_byte_identical() {
        let root = std::env::temp_dir().join(format!("awui-render-tools-{}", rand::random::<u64>()));
        let file = root.join("render/tools.json");
        write_catalogue(&file).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), CATALOGUE_JSON.as_bytes());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(root);
    }
}
