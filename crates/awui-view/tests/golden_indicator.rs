//! `src/web/indicator.ts` against `awui_view::indicator`.
mod common;
use awui_view::indicator::{edge_insets, indicator_rect, leading_edge, IndicatorBox};
use common::{arg, check, num};
use serde_json::json;

#[test]
fn indicator_answers_as_the_web_does() {
    check("indicator", |fun, args| {
        Some(match fun {
            "indicatorRect" => json!(indicator_rect(&arg::<Vec<IndicatorBox>>(args, 0), num(args, 1) as usize, num(args, 2))),
            "leadingEdge" => json!(leading_edge(arg::<Option<IndicatorBox>>(args, 0), arg::<IndicatorBox>(args, 1))),
            "edgeInsets" => json!(edge_insets(arg::<IndicatorBox>(args, 0), num(args, 1))),
            _ => return None,
        })
    });
}
