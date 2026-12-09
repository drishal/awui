//! `src/web/project-icons.ts` against `awui_view::project_icons`.
mod common;
use awui_view::project_icons;
use common::{arg, check};
use serde_json::{Map, Value, json};

#[test]
fn project_icons_answer_as_the_web_does() {
    check("project-icons", |fun, args| {
        Some(match fun {
            "mergeProjectIcons" => json!(project_icons::merge_project_icons(&arg::<Map<String, Value>>(args, 0), &arg::<Map<String, Value>>(args, 1))),
            "legacyIconMigrations" => json!(project_icons::legacy_icon_migrations(&arg::<Map<String, Value>>(args, 0), &arg::<Map<String, Value>>(args, 1))),
            _ => return None,
        })
    });
}
