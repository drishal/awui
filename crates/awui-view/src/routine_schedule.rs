//! When a routine next runs, from `src/shared/routine-schedule.ts`. A cadence is a wall-clock reading; the clock and IANA
//! timezone name are explicit arguments, never `Date.now()` or the host's implicit local timezone. `next_run_at_with`
//! accepts an explicit zone provider. `SystemTimeZone` reads the named platform TZif database (not its local zone setting).
//! Empty timezone means UTC here: a native host wanting its machine wall clock supplies that through `ZoneLookup`.
//! One-time labels are explicit locale strings so the crate never owns a locale or clock.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::PathBuf;

const MIN: f64 = 60_000.0;
const DAY: f64 = 86_400_000.0;
const HORIZON: f64 = 366.0 * DAY;
pub const MAX_CRON_CHARS: usize = 120;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum RoutineCadence {
    Hourly { minute: f64 },
    Daily { hour: f64, minute: f64 },
    Weekdays { hour: f64, minute: f64 },
    Weekly { weekday: f64, hour: f64, minute: f64 },
    Cron { expr: String },
    Once { at: f64 },
}

/// Offset in milliseconds east of UTC at an instant, or `None` for a name the provider does not know.
pub trait ZoneLookup { fn offset_ms(&self, zone: &str, at_ms: f64) -> Option<f64>; }

/// A zoneinfo directory. Its contents are data, not an ambient clock choice. The default is where this machine keeps it:
/// `$TZDIR` first, then `/usr/share/zoneinfo`, then `/etc/zoneinfo` (NixOS has no `/usr/share`).
#[derive(Debug, Clone)]
pub struct SystemTimeZone { root: PathBuf }
impl Default for SystemTimeZone {
    fn default() -> Self {
        let named = std::env::var_os("TZDIR").map(PathBuf::from).filter(|dir| dir.is_absolute());
        Self { root: first_folder(named.into_iter().chain(["/usr/share/zoneinfo".into(), "/etc/zoneinfo".into()])) }
    }
}
/// The first candidate that exists, else the conventional one, which then knows no zone.
fn first_folder(candidates: impl IntoIterator<Item = PathBuf>) -> PathBuf {
    candidates.into_iter().find(|dir| dir.is_dir()).unwrap_or_else(|| "/usr/share/zoneinfo".into())
}
impl SystemTimeZone { pub fn new(root: impl Into<PathBuf>) -> Self { Self { root: root.into() } } }

fn zone_name(zone: &str) -> bool { !zone.is_empty() && !zone.starts_with('/') && !zone.contains('\0') && !zone.contains('\\') && zone.split('/').all(|part| !part.is_empty() && part != "." && part != "..") }

fn be_u32(data: &[u8], at: usize) -> Option<u32> { Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?)) }
fn be_i32(data: &[u8], at: usize) -> Option<i32> { Some(i32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?)) }

/// TZif version 2/3, the 64-bit transition table. Later POSIX-footer rules are outside this small reader's scope.
fn tzif_offset(data: &[u8], at_ms: f64) -> Option<f64> {
    if data.len() < 44 || data.starts_with(b"TZif") == false { return None; }
    let header = |at: usize| -> Option<(usize, usize, usize, usize, usize, usize)> {
        if data.get(at..at + 4)? != b"TZif" { return None; }
        Some((be_u32(data, at + 20)? as usize, be_u32(data, at + 24)? as usize, be_u32(data, at + 28)? as usize, be_u32(data, at + 32)? as usize, be_u32(data, at + 36)? as usize, be_u32(data, at + 40)? as usize))
    };
    let first = header(0)?;
    let old_size = first.3 * 5 + first.4 * 6 + first.5 + first.2 * 8 + first.0 + first.1;
    let at = 44 + old_size;
    let second = if data[4] >= b'2' { header(at)? } else { first };
    let start = if data[4] >= b'2' { at + 44 } else { 44 };
    let (timecnt, typecnt) = (second.3, second.4);
    if typecnt == 0 || data.get(4) == Some(&b'4') { return None; }
    let times_end = start + timecnt * 8;
    let types_end = times_end + timecnt;
    let info_end = types_end + typecnt * 6;
    let indices = data.get(times_end..types_end)?;
    let infos = data.get(types_end..info_end)?;
    let times = (0..timecnt).filter_map(|i| {
        let at = start + i * 8;
        Some(i64::from_be_bytes(data.get(at..at + 8)?.try_into().ok()?))
    }).collect::<Vec<_>>();
    let at = (at_ms / 1000.0).floor() as i64;
    let selected = match times.iter().position(|time| *time > at) {
        Some(0) => {
            // TZif specifies the first standard-time type for timestamps before the first transition.
            (0..typecnt).find(|kind| infos[kind * 6 + 4] == 0).unwrap_or(0)
        }
        Some(next) => *indices.get(next - 1)? as usize,
        None => indices.last().map_or(0, |index| *index as usize),
    };
    Some(be_i32(infos, selected * 6)? as f64 * 1000.0)
}

impl ZoneLookup for SystemTimeZone {
    fn offset_ms(&self, zone: &str, at_ms: f64) -> Option<f64> {
        if zone.is_empty() { return Some(0.0); }
        if !zone_name(zone) { return None; }
        tzif_offset(&std::fs::read(self.root.join(zone)).ok()?, at_ms)
    }
}

/// Why this timezone name cannot be used, or `None` when it can.
pub fn zone_problem_with(timezone: &str, zones: &impl ZoneLookup) -> Option<String> {
    if timezone.is_empty() { return None; }
    if timezone.encode_utf16().count() > 64 { return Some("a timezone name is at most 64 characters".into()); }
    if zones.offset_ms(timezone, 0.0).is_some() { None } else { Some(format!("\"{timezone}\" is not a timezone name this machine knows (try Europe/Berlin)")) }
}

/// Why this timezone name cannot be used on the platform TZif database.
pub fn zone_problem(timezone: &str) -> Option<String> { zone_problem_with(timezone, &SystemTimeZone::default()) }

#[derive(Debug, Clone, Copy)]
struct Parts { year: i64, month: u32, day: u32, hour: u32, minute: u32, weekday: u32 }
fn days_from_civil(year: i64, month: u32, day: i64) -> i64 {
    let year = year + (month as i64 - 1).div_euclid(12) - i64::from(month <= 2);
    let month = ((month as i64 - 1).rem_euclid(12) + 1) as u32;
    let era = year.div_euclid(400);
    let yoe = year - era * 400;
    let m = month as i64;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}
fn utc_ms(year: i64, month: u32, day: i64, hour: f64, minute: f64) -> f64 { days_from_civil(year, month, day) as f64 * DAY + hour * 3_600_000.0 + minute * MIN }
fn parts(at: f64) -> Parts {
    let days = (at / DAY).floor() as i64;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    let minute_of_day = ((at / MIN).floor() as i64).rem_euclid(1440);
    Parts { year, month, day, hour: (minute_of_day / 60) as u32, minute: (minute_of_day % 60) as u32, weekday: (days + 4).rem_euclid(7) as u32 }
}
fn offset_at(at: f64, timezone: &str, zones: &impl ZoneLookup) -> Option<f64> { zones.offset_ms(timezone, (at / MIN).floor() * MIN) }
fn wall_at(at: f64, timezone: &str, zones: &impl ZoneLookup) -> Option<f64> { let offset = offset_at(at, timezone, zones)?; Some((at / MIN).floor() * MIN + offset) }
fn wall_to_epoch(wall: f64, timezone: &str, zones: &impl ZoneLookup) -> Option<f64> {
    if !wall.is_finite() { return None; }
    let guess = wall - offset_at(wall, timezone, zones)?;
    Some(wall - offset_at(guess, timezone, zones)?)
}

#[derive(Debug, Clone)]
struct CronFields { minutes: BTreeSet<i64>, hours: BTreeSet<u32>, days: BTreeSet<u32>, months: BTreeSet<u32>, weekdays: BTreeSet<u32>, days_only: bool, weekdays_only: bool }
fn cron_field(text: &str, low: i64, high: i64) -> Option<BTreeSet<i64>> {
    let mut out = BTreeSet::new();
    for item in text.split(',') {
        let (base, step) = item.split_once('/').map_or((item, None), |(base, step)| (base, Some(step)));
        if base.split('/').count() != 1 || step.is_some_and(|step| step.is_empty() || !step.bytes().all(|byte| byte.is_ascii_digit())) { return None; }
        let step = step.and_then(|step| step.parse::<i64>().ok()).unwrap_or(1);
        if step < 1 { return None; }
        let number = |text: &str| (!text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())).then(|| text.parse::<i64>().ok()).flatten();
        let (from, to) = if base == "*" { (low, high) } else if let Some((a, b)) = base.split_once('-') { (number(a)?, number(b)?) } else { let n = number(base)?; (n, n) };
        if from < low || to > high || from > to { return None; }
        for number in (from..=to).step_by(step as usize) { out.insert(number); }
    }
    (!out.is_empty()).then_some(out)
}
fn cron_parse(expr: &str) -> Option<CronFields> {
    let text = expr.split_whitespace().collect::<Vec<_>>();
    if text.len() != 5 { return None; }
    let minutes = cron_field(text[0], 0, 59)?;
    let hours = cron_field(text[1], 0, 23)?.into_iter().map(|n| n as u32).collect();
    let days = cron_field(text[2], 1, 31)?.into_iter().map(|n| n as u32).collect();
    let months = cron_field(text[3], 1, 12)?.into_iter().map(|n| n as u32).collect();
    let mut weekdays = cron_field(text[4], 0, 7)?;
    if weekdays.remove(&7) { weekdays.insert(0); }
    let weekdays = weekdays.into_iter().map(|n| n as u32).collect();
    Some(CronFields { minutes, hours, days, months, weekdays, days_only: text[2] != "*", weekdays_only: text[4] != "*" })
}

/// Why a cron expression cannot run, or `None` when it is one this server understands.
pub fn cron_problem(expr: &str) -> Option<String> {
    if expr.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}').is_empty() { return Some("a cron expression is five fields, e.g. 0 9 * * 1-5".into()); }
    if expr.encode_utf16().count() > MAX_CRON_CHARS { return Some(format!("a cron expression is at most {MAX_CRON_CHARS} characters")); }
    if cron_parse(expr).is_none() { return Some("a cron expression is five fields of numbers: minute hour day-of-month month day-of-week (with *, a-b, */n and comma lists)".into()); } else { None }
}

fn cron_next(fields: &CronFields, from: f64) -> Option<f64> {
    let end = from + HORIZON;
    let mut at = (from / MIN).floor() * MIN + MIN;
    while at <= end {
        let d = parts(at);
        if !fields.months.contains(&d.month) { at = utc_ms(d.year, d.month + 1, 1, 0.0, 0.0); continue; }
        let weekday = fields.weekdays.contains(&d.weekday);
        let day_of_month = fields.days.contains(&d.day);
        let matches_day = match (fields.days_only, fields.weekdays_only) { (true, true) => day_of_month || weekday, (true, false) => day_of_month, (false, true) => weekday, _ => true };
        if !matches_day { at = utc_ms(d.year, d.month, d.day as i64 + 1, 0.0, 0.0); continue; }
        if !fields.hours.contains(&d.hour) { at = utc_ms(d.year, d.month, d.day as i64, d.hour as f64 + 1.0, 0.0); continue; }
        if !fields.minutes.contains(&(d.minute as i64)) { at += MIN; continue; }
        return Some(at);
    }
    None
}

fn wall_next(cadence: &RoutineCadence, wall: f64) -> Option<f64> {
    let from = parts(wall);
    let hour = match cadence { RoutineCadence::Daily { hour, .. } | RoutineCadence::Weekdays { hour, .. } | RoutineCadence::Weekly { hour, .. } => *hour, _ => 0.0 };
    let same_day = |offset: i64| utc_ms(from.year, from.month, from.day as i64 + offset, hour, match cadence { RoutineCadence::Daily { minute, .. } | RoutineCadence::Weekdays { minute, .. } | RoutineCadence::Weekly { minute, .. } => *minute, _ => 0.0 });
    match cadence {
        RoutineCadence::Hourly { minute } => {
            let at = utc_ms(from.year, from.month, from.day as i64, from.hour as f64, *minute);
            Some(if at > wall { at } else { utc_ms(from.year, from.month, from.day as i64, from.hour as f64 + 1.0, *minute) })
        }
        RoutineCadence::Daily { .. } => Some(if same_day(0) > wall { same_day(0) } else { same_day(1) }),
        RoutineCadence::Weekdays { .. } | RoutineCadence::Weekly { .. } => (0..8).map(same_day).find(|at| {
            if *at <= wall { return false; }
            let weekday = parts(*at).weekday;
            if matches!(cadence, RoutineCadence::Weekdays { .. }) { (1..=5).contains(&weekday) } else { matches!(cadence, RoutineCadence::Weekly { weekday: wanted, .. } if *wanted == weekday as f64) }
        }),
        RoutineCadence::Cron { expr } => cron_parse(expr).and_then(|fields| cron_next(&fields, wall)),
        RoutineCadence::Once { .. } => unreachable!(),
    }
}

/// The first run strictly after `now`, using an explicit zone provider. UTC is used for an empty timezone name.
pub fn next_run_at_with(cadence: &RoutineCadence, now: f64, timezone: &str, zones: &impl ZoneLookup) -> Option<f64> {
    if let RoutineCadence::Once { at } = cadence { return (*at > now).then_some(*at); }
    let mut cursor = now;
    for _ in 0..4 {
        let wall = wall_next(cadence, wall_at(cursor, timezone, zones)?)?;
        let at = wall_to_epoch(wall, timezone, zones)?;
        if at.is_finite() && at > now { return Some(at); }
        cursor = if at.is_finite() { at + MIN } else { cursor + MIN };
    }
    None
}

/// The first run strictly after `now`, using the explicitly named timezone in the platform zoneinfo database.
pub fn next_run_at(cadence: &RoutineCadence, now: f64, timezone: &str) -> Option<f64> { next_run_at_with(cadence, now, timezone, &SystemTimeZone::default()) }

/// Why this cadence cannot run: a bad zone, invalid cron, an elapsed one-off, or no run in the next year.
pub fn cadence_problem_with(cadence: &RoutineCadence, now: f64, timezone: &str, zones: &impl ZoneLookup) -> Option<String> {
    if let Some(zone) = zone_problem_with(timezone, zones) { return Some(zone); }
    if let RoutineCadence::Cron { expr } = cadence { if let Some(problem) = cron_problem(expr) { return Some(problem); } }
    if let RoutineCadence::Once { at } = cadence { return if *at > now { None } else { Some("a one-time run has to be in the future".into()) }; }
    if next_run_at_with(cadence, now, timezone, zones).is_none() { Some("that schedule has no run in the next year".into()) } else { None }
}

/// Validate a cadence using the platform's explicitly named IANA zone.
pub fn cadence_problem(cadence: &RoutineCadence, now: f64, timezone: &str) -> Option<String> { cadence_problem_with(cadence, now, timezone, &SystemTimeZone::default()) }

/// The dialog's own words for a cadence. `once_label` is the host's locale string for that instant.
pub fn cadence_label(cadence: &RoutineCadence, once_label: &str) -> String {
    let time = |hour: f64, minute: f64| format!("{:02}:{:02}", hour, minute);
    match cadence {
        RoutineCadence::Hourly { minute } => format!("every hour at :{:02}", minute),
        RoutineCadence::Daily { hour, minute } => format!("every day at {}", time(*hour, *minute)),
        RoutineCadence::Weekdays { hour, minute } => format!("weekdays at {}", time(*hour, *minute)),
        RoutineCadence::Weekly { weekday, hour, minute } => format!("{}s at {}", ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"].get(*weekday as usize).copied().unwrap_or("?"), time(*hour, *minute)),
        RoutineCadence::Cron { expr } => format!("cron {expr}"),
        RoutineCadence::Once { .. } => format!("once at {once_label}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const WEEK: &str = "Europe/Berlin";
    fn at(day: i64, hour: f64, minute: f64) -> f64 { utc_ms(2026, 10, day, hour, minute) }

    #[test]
    fn the_zone_folder_is_the_first_that_exists() {
        let (missing, here) = (PathBuf::from("/nowhere/zoneinfo"), std::env::temp_dir());
        assert_eq!(first_folder([missing.clone(), here.clone(), "/".into()]), here);
        assert_eq!(first_folder([missing]), PathBuf::from("/usr/share/zoneinfo"));
    }

    #[test]
    fn recurrence_is_strictly_after_now_and_calendar_days_not_elapsed_days() {
        assert_eq!(next_run_at(&RoutineCadence::Hourly { minute: 30.0 }, at(9, 10.0, 45.0), ""), Some(at(9, 11.0, 30.0)));
        assert_eq!(next_run_at(&RoutineCadence::Hourly { minute: 30.0 }, at(9, 10.0, 30.0), ""), Some(at(9, 11.0, 30.0)));
        assert_eq!(next_run_at(&RoutineCadence::Daily { hour: 9.0, minute: 0.0 }, at(9, 8.0, 0.0), ""), Some(at(9, 9.0, 0.0)));
        assert_eq!(next_run_at(&RoutineCadence::Daily { hour: 9.0, minute: 0.0 }, at(9, 9.0, 0.0), ""), Some(at(10, 9.0, 0.0)));
        assert_eq!(next_run_at(&RoutineCadence::Weekdays { hour: 9.0, minute: 0.0 }, at(10, 10.0, 0.0), ""), Some(at(12, 9.0, 0.0)));
        assert_eq!(next_run_at(&RoutineCadence::Weekly { weekday: 1.0, hour: 9.0, minute: 0.0 }, at(12, 9.0, 30.0), ""), Some(at(19, 9.0, 0.0)));
    }

    #[test]
    fn cron_fields_ranges_steps_vixie_days_and_failures_are_identical() {
        assert_eq!(next_run_at(&RoutineCadence::Cron { expr: "0 9 * * *".into() }, at(9, 8.0, 7.0), ""), Some(at(9, 9.0, 0.0)));
        assert_eq!(next_run_at(&RoutineCadence::Cron { expr: "*/15 * * * *".into() }, at(9, 8.0, 7.0), ""), Some(at(9, 8.0, 15.0)));
        assert_eq!(next_run_at(&RoutineCadence::Cron { expr: "30 8 * * 1-5".into() }, at(10, 9.0, 0.0), ""), Some(at(12, 8.0, 30.0)));
        assert_eq!(next_run_at(&RoutineCadence::Cron { expr: "0 12 1 * 0".into() }, at(9, 8.0, 7.0), ""), Some(at(11, 12.0, 0.0)));
        assert!(cadence_problem(&RoutineCadence::Cron { expr: "0 9 * *".into() }, at(9, 8.0, 0.0), "").unwrap().contains("five fields"));
        assert!(cadence_problem(&RoutineCadence::Cron { expr: "0 9 30 2 *".into() }, at(9, 8.0, 0.0), "").unwrap().contains("no run"));
        assert!(cadence_problem(&RoutineCadence::Once { at: 1000.0 }, 2000.0, "").unwrap().contains("future"));
    }

    #[test]
    fn berlin_wall_clock_survives_dst_and_unknown_zones_fail_explicitly() {
        let winter = utc_ms(2026, 1, 15, 6.0, 0.0);
        assert_eq!(next_run_at(&RoutineCadence::Daily { hour: 9.0, minute: 0.0 }, winter, WEEK), Some(utc_ms(2026, 1, 15, 8.0, 0.0)));
        let summer = utc_ms(2026, 7, 15, 5.5, 0.0);
        assert_eq!(next_run_at(&RoutineCadence::Daily { hour: 9.0, minute: 0.0 }, summer, WEEK), Some(utc_ms(2026, 7, 15, 7.0, 0.0)));
        assert!(zone_problem("").is_none() && zone_problem(WEEK).is_none());
        assert!(zone_problem("Mars/Olympus").unwrap().contains("not a timezone"));
    }

    #[test]
    fn labels_and_one_offs_use_the_host_supplied_locale_boundary() {
        assert_eq!(cadence_label(&RoutineCadence::Hourly { minute: 5.0 }, ""), "every hour at :05");
        assert_eq!(cadence_label(&RoutineCadence::Weekly { weekday: 1.0, hour: 9.0, minute: 0.0 }, ""), "Mondays at 09:00");
        assert_eq!(cadence_label(&RoutineCadence::Once { at: 0.0 }, "1/1/1970"), "once at 1/1/1970");
        assert_eq!(next_run_at(&RoutineCadence::Once { at: 1000.0 }, 1000.0, ""), None);
    }
}
