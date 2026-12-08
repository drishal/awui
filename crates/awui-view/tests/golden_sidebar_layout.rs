//! `src/web/components/SidebarResizer.tsx` against `awui_view::sidebar_layout`.
mod common;
use awui_view::sidebar_layout;
use common::{check, num};
use serde_json::json;

#[test]
fn sidebar_layout_answers_as_the_web_does() {
    check("sidebar-layout", |fun, args| {
        Some(match fun {
            "sidebarMax" => json!(sidebar_layout::sidebar_max(num(args, 0))),
            "sidebarRestored" => json!(sidebar_layout::clamp_sidebar(num(args, 0), num(args, 1))),
            _ => return None,
        })
    });
}
