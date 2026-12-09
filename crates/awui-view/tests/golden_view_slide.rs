//! `src/web/view-slide.ts` against `awui_view::view_slide`.
mod common;
use awui_view::view_slide as slide;
use common::{check, str};
use serde_json::json;

#[test]
fn view_slide_answers_as_the_web_does() {
    check("view-slide", |fun, args| Some(match fun {
        "viewSlideDirection" => json!(slide::view_slide_direction(str(args, 0), str(args, 1))),
        "slideMs" => json!(slide::VIEW_SLIDE_MS),
        "slideOffset" => json!(slide::VIEW_SLIDE_OFFSET),
        _ => return None,
    }));
}
