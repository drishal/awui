//! The context panel's sparkline (`src/web/sparkline.ts`, ported): the chat's context readings (percent,
//! oldest first) as points in a small box. Pure: downsampling to at most 60 points (a drop is kept when it
//! falls between two kept readings, so a compaction never disappears), scaling on a fixed 0-100 % axis so
//! the 90 % line sits still, and the sentence a screen reader gets. The ring only draws what this returns.

use awui_client::ContextPoint;
use serde::{Deserialize, Serialize};

/// The box's width and height, in px (`SPARK_W`, `SPARK_H`).
pub const SPARK_W: f64 = 120.0;
pub const SPARK_H: f64 = 28.0;
const PAD: f64 = 3.0;
/// The most points drawn; a longer history is thinned to this many (`SPARK_MAX_POINTS`).
pub const SPARK_MAX_POINTS: usize = 60;
/// A fall of this many percentage points between readings is a compaction (the context does not shrink otherwise).
pub const COMPACT_DROP: f64 = 5.0;

/// One point of the line (`SparkPoint`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SparkPoint {
    pub x: f64,
    pub y: f64,
    /// The context fell here: a compaction.
    pub drop: bool,
}

/// The sparkline the ring draws (`Spark`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Spark {
    pub points: Vec<SparkPoint>,
    /// SVG path data of the line.
    pub path: String,
    /// The same line closed down to the box's floor, for the soft area the full view fills under it.
    pub area: String,
    /// The latest reading, where the full view draws its dot.
    pub end: SparkPoint,
    /// Where the 90 % line sits.
    pub warn_y: f64,
    pub label: String,
}

/// One thinned reading, with where a compaction fell in the stretch it stands for (`downsample`'s row).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Thinned {
    pub value: f64,
    pub drop: bool,
}

/// The readings that carry a percent, as plain numbers clamped into the box's axis (`percents`).
pub fn percents(history: &[ContextPoint]) -> Vec<f64> {
    history
        .iter()
        .filter_map(|point| point.percent)
        .filter(|percent| percent.is_finite())
        .map(|percent| percent.clamp(0.0, 100.0))
        .collect()
}

/// Thin a series to at most `max` readings, always keeping the first and last; `drop` marks where a
/// compaction fell in the stretch a kept reading stands for (`downsample`).
pub fn downsample(values: &[f64], max: usize) -> Vec<Thinned> {
    let dropped_at: Vec<bool> = values
        .iter()
        .enumerate()
        .map(|(i, value)| i > 0 && values[i - 1] - value >= COMPACT_DROP)
        .collect();
    if values.len() <= max {
        return values
            .iter()
            .enumerate()
            .map(|(i, value)| Thinned { value: *value, drop: dropped_at[i] })
            .collect();
    }
    let mut out: Vec<Thinned> = Vec::new();
    let mut previous: usize = 0;
    let mut started = false;
    for k in 0..max {
        let i = crate::words::js_round((k as f64 * (values.len() as f64 - 1.0)) / (max as f64 - 1.0)) as usize;
        let mut drop = false;
        let mut j = if started { previous + 1 } else { 0 };
        while j <= i {
            if dropped_at[j] {
                drop = true;
            }
            j += 1;
        }
        out.push(Thinned { value: values[i], drop });
        previous = i;
        started = true;
    }
    out
}

/// The sparkline for a history, or `None` while there are fewer than two readings to join (`sparkline`).
pub fn sparkline(history: &[ContextPoint]) -> Option<Spark> {
    let thin = downsample(&percents(history), SPARK_MAX_POINTS);
    if thin.len() < 2 {
        return None;
    }
    let inner = SPARK_H - PAD * 2.0;
    // JavaScript's `+(expr).toFixed(2)`: a hundredth of a px is far below a cell, so two printed decimals is its value.
    let y = |pct: f64| crate::words::js_to_fixed(PAD + inner * (1.0 - pct / 100.0), 2).parse::<f64>().unwrap_or(PAD);
    let points: Vec<SparkPoint> = thin
        .iter()
        .enumerate()
        .map(|(i, p)| SparkPoint {
            x: crate::words::js_to_fixed(PAD + (SPARK_W - PAD * 2.0) * i as f64 / (thin.len() as f64 - 1.0), 2).parse::<f64>().unwrap_or(PAD),
            y: y(p.value),
            drop: p.drop,
        })
        .collect();
    let head = points.first().cloned()?;
    let end = points.last().cloned()?;
    let path = points
        .iter()
        .enumerate()
        .map(|(i, p)| format!("{}{} {}", if i == 0 { "M" } else { "L" }, crate::words::js_number_to_string(p.x), crate::words::js_number_to_string(p.y)))
        .collect::<Vec<_>>()
        .join(" ");
    let area = format!("{path} L{} {} L{} {} Z", crate::words::js_number_to_string(end.x), SPARK_H as i64 - 3, crate::words::js_number_to_string(head.x), SPARK_H as i64 - 3);
    let first = crate::words::js_round(thin.first()?.value) as i64;
    let last = crate::words::js_round(thin.last()?.value) as i64;
    let compactions = thin.iter().filter(|p| p.drop).count();
    let label = if compactions > 0 {
        format!("Context per turn: {first}% … {last}%, compacted {compactions} {}", if compactions == 1 { "time" } else { "times" })
    } else {
        format!("Context per turn: {first}% … {last}%")
    };
    Some(Spark { points, path, area, end: SparkPoint { x: end.x, y: end.y, drop: end.drop }, warn_y: y(90.0), label })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn point(value: serde_json::Value) -> ContextPoint { serde_json::from_value(value).unwrap() }
    fn pts(list: &[f64]) -> Vec<ContextPoint> { list.iter().map(|p| point(json!({"percent": p, "tokens": null}))).collect() }

    #[test]
    fn needs_two_readings_with_a_percent() {
        assert!(sparkline(&[]).is_none());
        assert!(sparkline(&pts(&[10.0])).is_none());
        assert!(sparkline(&[point(json!({"percent": 10, "tokens": null})), point(json!({"percent": null, "tokens": null}))]).is_none());
        assert_eq!(percents(&[point(json!({"percent": 10, "tokens": null})), point(json!({"percent": null, "tokens": null})), point(json!({"percent": 30, "tokens": null}))]), vec![10.0, 30.0]);
    }

    #[test]
    fn scales_on_a_fixed_axis_inside_the_box() {
        let s = sparkline(&pts(&[0.0, 100.0])).unwrap();
        assert_eq!(s.points[0].x, 3.0);
        assert_eq!(s.points[0].y, SPARK_H - 3.0);
        assert_eq!(s.points[1].x, SPARK_W - 3.0);
        assert_eq!(s.points[1].y, 3.0);
        assert!(s.warn_y > 3.0);
        assert!(s.warn_y < 6.0);
        assert!(s.path.starts_with("M3 25 L117 3"), "{}", s.path);
    }

    #[test]
    fn closes_the_line_down_to_the_floor_for_the_full_view_s_area_and_names_where_it_ends() {
        let s = sparkline(&pts(&[0.0, 100.0])).unwrap();
        assert_eq!(s.end.x, SPARK_W - 3.0);
        assert_eq!(s.end.y, 3.0);
        assert_eq!(s.area, format!("{} L{} 25 L3 25 Z", s.path, SPARK_W as i64 - 3));
    }

    #[test]
    fn thins_a_long_history_to_60_points_keeping_the_ends() {
        let values: Vec<f64> = (0..500).map(|i| i as f64 / 5.0).collect();
        let out = downsample(&values, SPARK_MAX_POINTS);
        assert_eq!(out.len(), SPARK_MAX_POINTS);
        assert_eq!(out[0].value, 0.0);
        assert_eq!(out.last().unwrap().value, 99.8);
    }

    #[test]
    fn keeps_a_compaction_that_falls_between_kept_readings() {
        let values: Vec<f64> = (0..300).map(|i| if i < 151 { i as f64 / 4.0 } else { (i - 151) as f64 / 4.0 }).collect();
        let out = downsample(&values, SPARK_MAX_POINTS);
        assert_eq!(out.iter().filter(|p| p.drop).count(), 1);
        let s = sparkline(&pts(&values)).unwrap();
        assert_eq!(s.points.len(), 60);
        assert_eq!(s.label, "Context per turn: 0% … 37%, compacted 1 time");
    }

    #[test]
    fn does_not_call_a_small_wobble_a_compaction() {
        assert!(!downsample(&[40.0, 38.0, 41.0], SPARK_MAX_POINTS).iter().any(|p| p.drop));
    }
}
