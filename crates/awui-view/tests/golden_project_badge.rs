//! `src/web/project-badge.ts` against `awui_view::project_badge`.
mod common;
use awui_view::project_badge;
use common::{arg, check, str};
use serde_json::{json, Value};

#[test]
fn project_badge_answers_as_the_web_does() {
    check("project-badge", |fun, args| {
        Some(match fun {
            "projectMonogram" => {
                let badge = project_badge::project_monogram(str(args, 0));
                json!({"letter": badge.letter, "slot": badge.slot})
            }
            "projectSlots" => {
                let names: Vec<String> = arg::<Vec<String>>(args, 0);
                json!(project_badge::project_slots(&names).into_iter().map(|(name, slot)| json!([name, slot])).collect::<Vec<_>>())
            }
            _ => return None,
        })
    });
}
