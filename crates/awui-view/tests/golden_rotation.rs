//! `src/web/rotation.ts` against `awui_view::rotation`.
mod common;
use awui_view::rotation;
use common::{arg, check};
use serde_json::json;

#[test]
fn rotation_answers_as_the_web_does() {
    check("rotation", |fun, args| {
        Some(match fun {
            "rotationHint" => json!(rotation::rotation_hint(&arg(args, 0))),
            "rotationText" => json!(rotation::rotation_text(&arg(args, 0))),
            "rotationSupported" => json!(rotation::rotation_supported(&arg(args, 0))),
            "chatRotation" => json!(rotation::chat_rotation(&arg(args, 0), args[1]["off"].as_bool(), args[1]["now"].as_f64().unwrap())),
            "lastActivity" => json!(rotation::last_activity(&arg::<Vec<awui_view::turns::ChatItem>>(args, 0))),
            "constants" => json!({"percent": rotation::ROTATION_PERCENT, "offKey": rotation::ROTATION_OFF_KEY}),
            _ => return None,
        })
    });
}
