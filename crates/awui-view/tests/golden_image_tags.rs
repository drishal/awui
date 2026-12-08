//! `src/web/image-tags.ts` against `awui_view::image_tags`.
mod common;
use awui_view::image_tags as tags;
use awui_view::draft_chips::ImageRefRange;
use common::{arg, check, num, str};
use serde_json::json;

#[test]
fn image_tags_answer_as_the_web_does() {
    check("image-tags", |fun, args| Some(match fun {
        "normalizeImageTags" => json!(tags::normalize_image_tags(str(args, 0), &arg::<Vec<ImageRefRange>>(args, 1))),
        "removeImageRefAt" => json!(tags::remove_image_ref_at(str(args, 0), &arg::<Vec<ImageRefRange>>(args, 1), num(args, 2) as i64)),
        "removeImageRefAtError" => match tags::remove_image_ref_at(str(args, 0), &arg::<Vec<ImageRefRange>>(args, 1), num(args, 2) as i64) {
            Some(scope) => json!(scope), None => json!({ "error": "Unknown image-token range" }),
        },
        "refsAfterTextEdit" => json!(tags::refs_after_text_edit(&arg::<Vec<ImageRefRange>>(args, 0), str(args, 1), str(args, 2))),
        _ => return None,
    }));
}
