//! The pure parts of `src/web/document-reader.ts` against `awui_view::document_reader`.
mod common;
use awui_view::document_reader;
use common::{arg, check, num, str};
use serde_json::json;

#[test]
fn document_reader_answers_as_the_web_does() {
    check("document-reader", |fun, args| {
        Some(match fun {
            "documentKind" => json!(document_reader::document_kind(str(args, 0))),
            "documentMatches" => json!(document_reader::document_matches(&arg::<Vec<String>>(args, 0), str(args, 1))),
            "documentHeadings" => json!(document_reader::document_headings(str(args, 0))),
            "formatByteCount" => json!(document_reader::format_byte_count(num(args, 0))),
            _ => return None,
        })
    });
}
