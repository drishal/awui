//! `src/web/heatmap.ts` against `awui_view::heatmap`.
mod common;
use awui_view::heatmap::{self, HeatDay, HeatMetric};
use common::{arg, check, num, str};
use serde_json::{Value, json};

#[test]
fn heatmap_answers_as_the_web_does() {
    check("heatmap", |fun, args| {
        Some(match fun {
            "heatThresholds" => json!(heatmap::heat_thresholds(&arg::<Vec<f64>>(args, 0))),
            "heatLevel" => json!(heatmap::heat_level(num(args, 0), arg(args, 1))),
            "heatmapCells" => json!(heatmap::heatmap_cells(&arg::<Vec<HeatDay>>(args, 0), if str(args, 1) == "cost" { HeatMetric::Cost } else { HeatMetric::Tokens })),
            "heatMonths" => json!(heatmap::heat_months(&arg::<Vec<heatmap::HeatCell>>(args, 0), args.get(1).and_then(Value::as_i64).unwrap_or(3))),
            "heatStep" => json!(heatmap::heat_step(num(args, 0) as i64, str(args, 1), num(args, 2) as i64)),
            _ => return None,
        })
    });
}
