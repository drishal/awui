//! `src/web/hero-grid.ts` against `awui_view::hero_grid`.
mod common;
use awui_view::hero_grid;
use common::{check, num};
use serde_json::json;

#[test]
fn hero_grid_answers_as_the_web_does() {
    check("hero-grid", |fun, args| {
        Some(match fun {
            "sheetOffset" => json!(hero_grid::sheet_offset(num(args, 0))),
            "linePositions" => json!(hero_grid::line_positions(num(args, 0), num(args, 1))),
            "sheetSize" => json!(hero_grid::SHEET_SIZE),
            "cell" => json!(hero_grid::CELL),
            "speed" => json!(hero_grid::SPEED),
            _ => return None,
        })
    });
}
