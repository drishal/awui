//! `src/web/sidebar-view.ts` against `awui_view::sidebar_view`.
mod common;
use awui_view::sidebar_view;
use common::{arg, check, str};
use serde_json::json;

#[test]
fn sidebar_view_answers_as_the_web_does() {
    check("sidebar-view", |fun, args| {
        Some(match fun {
            "readSidebarView" => json!(sidebar_view::read_sidebar_view(args[0].as_str())),
            "storedSidebarView" => json!(sidebar_view::stored_sidebar_view(arg(args, 0))),
            "effectiveSidebarView" => json!(sidebar_view::effective_sidebar_view(arg(args, 0), args[1].as_str(), &arg::<Vec<sidebar_view::HarnessId>>(args, 2))),
            _ => return None,
        })
    });
}

#[test]
fn storage_key_is_the_web_key() {
    assert_eq!(sidebar_view::SIDEBAR_STORAGE_KEY, str(&[json!("sidebarView")], 0));
}
