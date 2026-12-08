//! `src/web/stream-tail.ts` against `awui_view::stream_tail`.
mod common;
use awui_view::stream_tail;
use common::{check, str};
use serde_json::json;

#[test]
fn stream_tail_answers_as_the_web_does() {
    check("stream-tail", |fun, args| {
        Some(match fun {
            "streamTail" => json!(stream_tail::stream_tail(str(args, 0))),
            _ => return None,
        })
    });
}
