//! `src/web/paste-ranges.ts` against `awui_view::paste_ranges`.
mod common;
use awui_view::paste_ranges as p;
use common::{arg, check, num, str};
use serde_json::json;

#[test]
fn paste_ranges_answer_as_the_web_does() {
    check("paste-ranges", |fun, args| Some(match fun {
        "pasteLines" => json!(p::paste_lines(str(args, 0))),
        "isLongPaste" => json!(p::is_long_paste(str(args, 0))),
        "pasteLabel" => json!(p::paste_label(str(args, 0))),
        "usableRanges" => json!(p::usable_ranges(str(args, 0), &arg::<Vec<p::PasteRange>>(args, 1))),
        "addRange" => json!(p::add_range(&arg::<Vec<p::PasteRange>>(args, 0), arg(args, 1))),
        "shiftRanges" => json!(p::shift_ranges(&arg::<Vec<p::PasteRange>>(args, 0), num(args, 1) as i64, num(args, 2) as i64, num(args, 3) as i64)),
        "shiftRangesDiff" => json!(p::shift_ranges_diff(&arg::<Vec<p::PasteRange>>(args, 0), str(args, 1), str(args, 2))),
        _ => return None,
    }));
}
