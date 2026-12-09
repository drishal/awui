//! The terminal review's line cursor and gap helpers against the atui golden cases.
mod common;
use awui_view::atui_review::*;
use common::{arg, check};

fn changes() -> Vec<awui_view::review::FileChanges> {
    let tools: Vec<awui_view::turns::ChatItem> = serde_json::from_value(serde_json::json!([
        {"kind":"user","id":"u1","text":"edit"},
        {"kind":"tool","id":"edit-1","name":"edit","category":"edit","status":"done","args":"{}","output":"","truncated":false,"summary":"src/a.ts","paths":["/p/src/a.ts"],"diff":{"added":2,"removed":1,"lines":[{"kind":"ctx","line":1,"text":"before"},{"kind":"gap","text":"2 unchanged lines"},{"kind":"add","line":4,"text":"const total = quantity;"}]}},
        {"kind":"tool","id":"edit-2","name":"edit","category":"edit","status":"done","args":"{}","output":"","truncated":false,"summary":"src/b.ts","paths":["/p/src/b.ts"],"diff":{"added":0,"removed":1,"lines":[{"kind":"del","line":8,"text":"gone"}]}}
    ])).unwrap();
    awui_view::review::collect_changes(&tools, "/p")
}

#[test]
fn terminal_rows_move_like_atui_does() {
    let files = changes();
    let rows = review_rows(&files);
    check("atui-review", |fun, args| {
        let rows = if fun == "firstStop" { &rows } else if fun == "windowStart" { &rows } else { &serde_json::from_value::<Vec<ReviewRow>>(args[0].clone()).unwrap() };
        let at = args.get(1).and_then(|arg| arg.as_i64()).unwrap_or(0) as isize;
        let by = args.get(2).and_then(|arg| arg.as_i64()).unwrap_or(0) as i32;
        Some(match fun {
            "firstStop" => serde_json::json!(first_stop(&rows)),
            "moveCursor" => serde_json::json!(move_cursor(&rows, at, by)),
            "moveFile" => serde_json::json!(move_file(&rows, at, by)),
            "gapSpan" => serde_json::to_value(gap_span(&rows, at.max(0) as usize)).unwrap(),
            "nearestGap" => serde_json::json!(nearest_gap(&rows, at)),
            "openGaps" => {
                let opened: std::collections::BTreeMap<String, Vec<String>> = arg(args, 1);
                serde_json::to_value(open_gaps(&rows, &opened)).unwrap()
            }
            "windowStart" => serde_json::json!(window_start(rows.len(), at, args.get(2).and_then(|arg| arg.as_u64()).unwrap_or(0) as usize)),
            _ => return None,
        })
    });
}
