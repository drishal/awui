//! `src/shared/unified-diff.ts` against `awui_view::unified_diff`.
mod common;
use awui_view::unified_diff;
use common::{check, str};
use serde_json::json;

#[test]
fn unified_diff_answers_as_the_web_does() {
    check("unified-diff", |fun, args| Some(match fun {
        "parseUnified" => json!(unified_diff::parse_unified(str(args, 0))),
        _ => return None,
    }));
}
