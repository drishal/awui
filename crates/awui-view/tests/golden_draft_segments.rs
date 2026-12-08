//! `src/web/draft-segments.ts` against `awui_view::draft_segments`.
mod common;
use awui_view::draft_segments as d;
use common::{arg, check, num, str};
use serde_json::json;

#[test]
fn draft_segments_answer_as_the_web_does() {
    check("draft-segments", |fun, args| Some(match fun {
        "fileReference" => json!(d::file_reference(str(args, 0), args.get(1).filter(|v| !v.is_null()).map(|_| num(args, 1) as u64))),
        "quoteBlock" => json!(d::quote_block(str(args, 0))),
        "serializeDraft" => json!(d::serialize_draft(&arg::<Vec<d::DraftSegment>>(args, 0))),
        _ => return None,
    }));
}
