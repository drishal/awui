//! `src/web/sparkline.ts` against `awui_view::sparkline`.
mod common;
use awui_view::sparkline::{self, SparkPoint, Thinned};
use common::{arg, check, num};
use serde_json::{json, Value};

fn points(args: &[Value]) -> Vec<awui_client::ContextPoint> { arg(args, 0) }

#[test]
fn sparkline_answers_as_the_web_does() {
    check("sparkline", |fun, args| {
        Some(match fun {
            "percents" => json!(sparkline::percents(&points(args))),
            "downsample" => json!(sparkline::downsample(&arg::<Vec<f64>>(args, 0), args.get(1).and_then(Value::as_u64).unwrap_or(sparkline::SPARK_MAX_POINTS as u64) as usize).into_iter().map(|Thinned { value, drop }| json!({"value": value, "drop": drop})).collect::<Vec<_>>()),
            "sparkline" => json!(sparkline::sparkline(&points(args)).map(|spark| json!({
                "points": spark.points.iter().map(|SparkPoint { x, y, drop }| json!({"x": x, "y": y, "drop": drop})).collect::<Vec<_>>(),
                "path": spark.path,
                "area": spark.area,
                "end": {"x": spark.end.x, "y": spark.end.y},
                "warnY": spark.warn_y,
                "label": spark.label,
            })).unwrap_or(Value::Null)),
            "sparkW" => json!(sparkline::SPARK_W),
            "sparkH" => json!(sparkline::SPARK_H),
            "sparkMaxPoints" => json!(sparkline::SPARK_MAX_POINTS),
            "compactDrop" => json!(sparkline::COMPACT_DROP),
            _ => return None,
        })
    });
}
