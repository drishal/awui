//! A project's icon (`src/shared/protocol.ts`'s `ProjectIcon` / `ProjectIconPick`, `ProjectIconDialog.tsx`'s
//! save): the person's pick for every device, the repository's raster logo, or the glyph of what the folder
//! holds. The server is the only writer; a client names a workspace id and a pick, never a path.
use crate::http::{ApiError, Method, Req, path_segment};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// The glyphs a badge can draw, in the picker's order (`PROJECT_GLYPHS`).
pub const PROJECT_GLYPHS: [&str; 16] = [
    "folder", "nix", "home", "braces", "gear", "python", "box", "globe", "terminal", "book", "bot", "pi", "flask",
    "palette", "database", "spark",
];

/// What each glyph is, in words: the picker's accessible names (`GLYPH_NAMES`).
pub fn glyph_name(glyph: &str) -> &'static str {
    match glyph {
        "folder" => "Folder",
        "nix" => "Nix",
        "home" => "Home",
        "braces" => "Code",
        "gear" => "Gear",
        "python" => "Python",
        "box" => "Package",
        "globe" => "Web",
        "terminal" => "Terminal",
        "book" => "Notes",
        "bot" => "Agent",
        "pi" => "Pi",
        "flask" => "Lab",
        "palette" => "Design",
        "database" => "Data",
        "spark" => "Spark",
        _ => "Folder",
    }
}

/// One person's pick: a glyph or up to two characters, and one of the six badge hues. Never both glyph and text.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectIconPick {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glyph: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hue: Option<u8>,
}

/// A project's icon as the server folds it: the detected kind, whether a raster logo exists, and the pick.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectIcon {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub logo: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pick: Option<ProjectIconPick>,
}

/// `PUT`/`DELETE /api/workspaces/:id/icon`'s answer: the folded icon, or null when nothing shows but the letter.
/// `icon` is absent (not null) when the workspace itself has no detectable icon and no pick remains.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectIconReply {
    pub icon: Option<ProjectIcon>,
}

/// The workspaces' icons as one list carries them (`SessionsOverview.icons` values).
pub fn parse_icon(value: &serde_json::Value) -> Option<ProjectIcon> {
    serde_json::from_value(value.clone()).ok()
}

/// Save a project's pick for every device. Only the fields the pick sets travel, as the web's body does.
pub fn set_project_icon(workspace_id: &str, pick: &ProjectIconPick) -> Result<Req, ApiError> {
    let mut body = serde_json::Map::new();
    if let Some(glyph) = &pick.glyph {
        body.insert("glyph".into(), json!(glyph));
    }
    if let Some(text) = &pick.text {
        body.insert("text".into(), json!(text));
    }
    if let Some(hue) = pick.hue {
        body.insert("hue".into(), json!(hue));
    }
    Req::json(
        Method::Put,
        format!("/api/workspaces/{}/icon", path_segment(workspace_id)),
        &serde_json::Value::Object(body),
    )
}

/// Drop a project's pick: the badge goes back to the logo, the detected glyph, or its letter.
pub fn clear_project_icon(workspace_id: &str) -> Req {
    Req::delete(format!("/api/workspaces/{}/icon", path_segment(workspace_id)))
}

/// The repository's own raster logo bytes, when the server found one inside the project.
pub fn project_logo(workspace_id: &str) -> Req {
    Req::get(format!("/api/workspaces/{}/logo", path_segment(workspace_id)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_a_folded_icon_and_an_absent_one() {
        let icon: ProjectIcon = serde_json::from_value(json!({
            "kind": "nix", "logo": true, "pick": { "glyph": "flask", "hue": 3 }
        }))
        .unwrap();
        assert_eq!(icon.kind.as_deref(), Some("nix"));
        assert_eq!(icon.logo, Some(true));
        assert_eq!(icon.pick.as_ref().map(|pick| pick.glyph.as_deref()), Some(Some("flask")));
        let reply: ProjectIconReply = serde_json::from_value(json!({ "icon": null, "pick": { "text": "N" } })).unwrap();
        assert_eq!(reply.icon, None);
        assert_eq!(parse_icon(&json!({ "kind": "braces" })).map(|icon| icon.kind), Some(Some("braces".into())));
    }

    #[test]
    fn names_every_route_and_only_the_fields_a_pick_sets() {
        let put = set_project_icon("ws 1", &ProjectIconPick { glyph: Some("flask".into()), text: None, hue: Some(3) }).unwrap();
        assert_eq!((put.method, put.path.as_str()), (Method::Put, "/api/workspaces/ws%201/icon"));
        assert_eq!(put.body.as_deref(), Some(r#"{"glyph":"flask","hue":3}"#));
        let text = set_project_icon("ws", &ProjectIconPick { text: Some("Aa".into()), ..Default::default() }).unwrap();
        assert_eq!(text.body.as_deref(), Some(r#"{"text":"Aa"}"#));
        let delete = clear_project_icon("ws");
        assert_eq!((delete.method, delete.path.as_str(), delete.body.as_deref()), (Method::Delete, "/api/workspaces/ws/icon", None));
        assert_eq!(project_logo("ws").path, "/api/workspaces/ws/logo");
        assert_eq!(glyph_name("braces"), "Code");
        assert_eq!(PROJECT_GLYPHS.len(), 16);
    }
}
