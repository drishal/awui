//! The pure `src/web/status-place.ts` rules against `awui_view::status_place`.
mod common;
use awui_client::StatusPlace;
use awui_view::status_place::{self, DockContents};
use common::{arg, check};
use serde_json::json;

#[test]
fn status_place_answers_as_the_web_does() {
    check("status-place", |fun, args| {
        Some(match fun {
            "statusInPanel" => json!(status_place::status_in_panel(if args[0].is_null() { StatusPlace::Auto } else { arg(args, 0) }, args[1].as_bool().unwrap())),
            "dockSlotFor" => json!(status_place::dock_slot_for(args[0].as_str(), args[1].as_str())),
            "dockContents" => {
                let before: Option<DockContents> = arg(args, 0);
                let after: DockContents = arg(args, 1);
                json!({"changed": status_place::dock_contents_changed(before, after), "kept": status_place::dock_contents_kept(after)})
            }
            _ => return None,
        })
    });
}
