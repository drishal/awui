//! The Usage panel's heatmap of days (`src/web/heatmap.ts`, ported): report days laid out as weeks by weekday,
//! each shaded in one of five levels by tokens or cost. The report's day names are already the browser's local
//! days, so the layout reads them as calendar dates at noon UTC: a daylight-saving week is still seven days,
//! and no hour is ever added up. Pure and timezone-independent.

use serde::{Deserialize, Serialize};

/// A supported heatmap metric.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HeatMetric { Tokens, Cost }

/// One report day. Both metrics are retained as data on every cell.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeatDay {
    pub day: String,
    pub tokens: f64,
    pub cost: f64,
}

/// A day in its week column and Sunday-first weekday row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeatCell {
    pub day: String,
    pub tokens: f64,
    pub cost: f64,
    /// The shown metric's value for the day.
    pub value: f64,
    /// 0 for nothing, 1 to 4 for the lightest to the darkest shade.
    pub level: u8,
    /// The week column, from 0, and the row, 0 = Sunday.
    pub col: i64,
    pub row: i64,
}

/// The heatmap cells and the thresholds the legend uses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Heatmap {
    pub cells: Vec<HeatCell>,
    pub weeks: i64,
    pub thresholds: [f64; 3],
}

/// A short month label over a week column.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeatMonth { pub col: i64, pub label: String }

const DAY_MS: f64 = 86_400_000.0;

/// Noon UTC for a "YYYY-MM-DD" report day. Howard Hinnant's civil-from-days avoids every local timezone.
fn noon(day: &str) -> f64 {
    let mut parts = day.split('-');
    let year = parts.next().and_then(|n| n.parse::<i64>().ok()).unwrap_or(1970);
    let month = parts.next().and_then(|n| n.parse::<i64>().ok()).unwrap_or(1);
    let day = parts.next().and_then(|n| n.parse::<i64>().ok()).unwrap_or(1);
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    ((era * 146_097 + doe - 719_468) * 86_400_000 + 12 * 3_600_000) as f64
}

fn weekday(noon: f64) -> i64 { ((noon / DAY_MS) as i64 + 4).rem_euclid(7) }

/// The upper edges of shades 1 to 3: quartiles of the days that have any use (`heatThresholds`).
pub fn heat_thresholds(values: &[f64]) -> [f64; 3] {
    let mut used: Vec<f64> = values.iter().copied().filter(|value| *value > 0.0).collect();
    used.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    if used.is_empty() { return [0.0, 0.0, 0.0]; }
    let at = |q: f64| used[((q * used.len() as f64).ceil() as usize).saturating_sub(1).min(used.len() - 1)];
    [at(0.25), at(0.5), at(0.75)]
}

/// A value's shade: nothing is 0; otherwise the first edge that holds it, and 4 above the third edge (`heatLevel`).
pub fn heat_level(value: f64, thresholds: [f64; 3]) -> u8 {
    if !(value > 0.0) { return 0; }
    if value <= thresholds[0] { return 1; }
    if value <= thresholds[1] { return 2; }
    if value <= thresholds[2] { return 3; }
    4
}

/// The days as grid cells, in the report's order (`heatmapCells`). The busiest day is always darkest, and every
/// busy day is darkest if all used values are the same, even when zero is a lower threshold.
pub fn heatmap_cells(days: &[HeatDay], metric: HeatMetric) -> Heatmap {
    let Some(first) = days.first() else { return Heatmap { cells: vec![], weeks: 0, thresholds: [0.0, 0.0, 0.0] } };
    let values: Vec<f64> = days.iter().map(|day| if metric == HeatMetric::Cost { day.cost } else { day.tokens }).collect();
    let thresholds = heat_thresholds(&values);
    let flat = thresholds[0] == thresholds[2];
    let top = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let first_noon = noon(&first.day);
    let start = first_noon - weekday(first_noon) as f64 * DAY_MS;
    let mut cells = Vec::with_capacity(days.len());
    for (i, day) in days.iter().enumerate() {
        let at = noon(&day.day);
        let value = values[i];
        cells.push(HeatCell {
            day: day.day.clone(), tokens: day.tokens, cost: day.cost, value,
            level: if value > 0.0 && (flat || value == top) { 4 } else { heat_level(value, thresholds) },
            col: (((at - start) / DAY_MS).round() as i64).div_euclid(7), row: weekday(at),
        });
    }
    let weeks = cells.last().map_or(0, |cell| cell.col) + 1;
    Heatmap { cells, weeks, thresholds }
}

/// The month names over the columns: each month's first day plus the first cell, no closer than `gap` (`heatMonths`).
pub fn heat_months(cells: &[HeatCell], gap: i64) -> Vec<HeatMonth> {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let mut out = Vec::<HeatMonth>::new();
    for (i, cell) in cells.iter().enumerate() {
        if i > 0 && !cell.day.ends_with("-01") { continue; }
        if out.last().is_some_and(|last| cell.col - last.col < gap) { continue; }
        let month = cell.day.split('-').nth(1).and_then(|m| m.parse::<usize>().ok()).unwrap_or(1);
        out.push(HeatMonth { col: cell.col, label: MONTHS[(month.saturating_sub(1)).clamp(0, 11)].into() });
    }
    out
}

/// The cell a key moves to: left/right a week, up/down a day, or first/last. Null when it stays (`heatStep`).
pub fn heat_step(i: i64, key: &str, count: i64) -> Option<i64> {
    let to = match key {
        "ArrowLeft" => i - 7, "ArrowRight" => i + 7, "ArrowUp" => i - 1, "ArrowDown" => i + 1,
        "Home" => 0, "End" => count - 1, _ => return None,
    };
    // TypeScript min(count - 1, to) chooses between these, not a two-sided clamp over zero.
    let clamped = to.min(count - 1).max(0);
    (clamped != i).then_some(clamped)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(first: &str, tokens: &[f64]) -> Vec<HeatDay> {
        let start = noon(first) as i64;
        tokens.iter().enumerate().map(|(i, tokens)| {
            let days = (start + i as i64 * DAY_MS as i64) / DAY_MS as i64 + 719_468;
            let era = days.div_euclid(146_097);
            let doe = days - era * 146_097;
            let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
            let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
            let mp = (5 * doy + 2) / 153;
            let day = doy - (153 * mp + 2) / 5 + 1;
            let month = if mp < 10 { mp + 3 } else { mp - 9 };
            let year = yoe + era * 400 + i64::from(month <= 2);
            HeatDay { day: format!("{year:04}-{month:02}-{day:02}"), tokens: *tokens, cost: *tokens / 1000.0 }
        }).collect()
    }

    #[test]
    fn has_no_cells_for_no_days() {
        assert_eq!(heatmap_cells(&[], HeatMetric::Tokens), Heatmap { cells: vec![], weeks: 0, thresholds: [0.0, 0.0, 0.0] });
        assert_eq!(heat_thresholds(&[0.0, 0.0]), [0.0, 0.0, 0.0]);
    }

    #[test]
    fn sunday_starts_the_week_and_thursday_the_epoch() {
        assert_eq!(weekday(noon("1970-01-01")), 4);
        assert_eq!(weekday(noon("2026-10-11")), 0);
        assert_eq!(weekday(noon("2026-10-14")), 3);
    }

    #[test]
    fn shades_one_busy_day_darkest_and_an_idle_day_not_at_all() {
        let map = heatmap_cells(&run("2026-10-14", &[500.0]), HeatMetric::Tokens);
        assert_eq!(map.cells.len(), 1);
        assert_eq!((map.cells[0].level, map.cells[0].col, map.cells[0].row), (4, 0, 3));
        assert_eq!(map.weeks, 1);
        assert_eq!(heatmap_cells(&run("2026-10-14", &[0.0]), HeatMetric::Tokens).cells[0].level, 0);
    }

    #[test]
    fn puts_weeks_in_columns_sunday_in_row_zero_and_the_busiest_day_darkest() {
        let map = heatmap_cells(&run("2026-10-11", &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 100.0]), HeatMetric::Tokens);
        assert_eq!(map.cells.iter().map(|c| (c.col, c.row)).collect::<Vec<_>>(), vec![(0,0),(0,1),(0,2),(0,3),(0,4),(0,5),(0,6),(1,0),(1,1),(1,2)]);
        assert_eq!(map.weeks, 2);
        assert_eq!(map.cells[0].level, 0);
        assert_eq!(map.cells[9].level, 4);
        assert_eq!(map.cells[1].level, 1);
    }

    #[test]
    fn starts_the_first_column_part_way_down_the_week() {
        let map = heatmap_cells(&run("2026-10-14", &[1.0; 5]), HeatMetric::Tokens);
        assert_eq!(map.cells.iter().map(|c| (c.col, c.row)).collect::<Vec<_>>(), vec![(0,3),(0,4),(0,5),(0,6),(1,0)]);
    }

    #[test]
    fn keeps_a_daylight_saving_week_seven_days() {
        for first in ["2026-03-04", "2026-10-28"] {
            let map = heatmap_cells(&run(first, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0]), HeatMetric::Tokens);
            let dow = weekday(noon(first));
            assert_eq!(map.cells.iter().map(|c| c.row).collect::<Vec<_>>(), (0..10).map(|i| (dow + i) % 7).collect::<Vec<_>>());
            assert_eq!(map.cells.iter().map(|c| c.col).collect::<Vec<_>>(), (0..10).map(|i| (dow + i) / 7).collect::<Vec<_>>());
            assert_eq!(map.weeks, (dow + 9) / 7 + 1);
        }
    }

    #[test]
    fn shades_by_cost_when_asked() {
        let days = vec![HeatDay { day: "2026-10-12".into(), tokens: 900.0, cost: 0.0 }, HeatDay { day: "2026-10-13".into(), tokens: 1.0, cost: 5.0 }];
        assert_eq!(heatmap_cells(&days, HeatMetric::Tokens).cells.iter().map(|c| c.level).collect::<Vec<_>>(), vec![4, 1]);
        assert_eq!(heatmap_cells(&days, HeatMetric::Cost).cells.iter().map(|c| c.level).collect::<Vec<_>>(), vec![0, 4]);
    }

    #[test]
    fn cuts_shades_at_the_busy_days_quartiles() {
        let t = heat_thresholds(&[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]);
        assert_eq!(t, [2.0, 4.0, 6.0]);
        assert_eq!([0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0].map(|value| heat_level(value, t)), [0,1,1,2,2,3,3,4,4]);
    }

    #[test]
    fn names_a_month_where_it_starts_not_twice_in_a_row() {
        let short = heatmap_cells(&run("2026-09-28", &[1.0; 8]), HeatMetric::Tokens).cells;
        assert_eq!(heat_months(&short, 3), vec![HeatMonth { col: 0, label: "Sep".into() }]);
        let long = heatmap_cells(&run("2026-09-06", &[1.0; 50]), HeatMetric::Tokens).cells;
        assert_eq!(heat_months(&long, 3).iter().map(|m| m.label.clone()).collect::<Vec<_>>(), vec!["Sep", "Oct"]);
    }

    #[test]
    fn steps_a_week_sideways_and_a_day_vertically_staying_put_at_ends() {
        assert_eq!(heat_step(10, "ArrowRight", 30), Some(17));
        assert_eq!(heat_step(10, "ArrowLeft", 30), Some(3));
        assert_eq!(heat_step(10, "ArrowDown", 30), Some(11));
        assert_eq!(heat_step(0, "ArrowUp", 30), None);
        assert_eq!(heat_step(25, "ArrowRight", 30), Some(29));
        assert_eq!(heat_step(10, "a", 30), None);
        assert_eq!(heat_step(10, "End", 30), Some(29));
        assert_eq!(heat_step(0, "ArrowLeft", 0), None);
        assert_eq!(heat_step(0, "ArrowRight", 0), None);
        assert_eq!(heat_step(0, "End", 0), None);

    }
}
