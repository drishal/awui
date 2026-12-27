//! How long something took or how long ago it was, and a path as a row shows it: `src/shared/time-words.ts` and
//! `src/shared/relative-path.ts`, ported. Every client words a time and shortens a path the way the web does; the golden
//! cases in `tests/fixtures/view` hold both to the same answers.

/// JavaScript's `Math.round`: halves go up (towards +∞), so -2.5 rounds to -2, unlike Rust's `round` (away from zero).
pub fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// JavaScript's `Number.prototype.toFixed(digits)` for ordinary magnitudes: the double's exact decimal value rounded half
/// up at `digits` places. Rust's `{:.N}` rounds that same exact value half to even, so 1.25 gives "1.2" there and "1.3"
/// here, while 0.95 (stored as 0.9499…) gives "0.9" in both.
pub fn js_to_fixed(x: f64, digits: usize) -> String {
    let negative = x < 0.0;
    // Far more places than a double holds: the printed digits are its exact value, so the digit after `digits` decides.
    let exact = format!("{:.*}", digits + 30, x.abs());
    let (whole, fraction) = exact.split_once('.').unwrap_or((exact.as_str(), ""));
    let mut kept: Vec<u8> = whole.bytes().chain(fraction.bytes().take(digits)).map(|b| b - b'0').collect();
    if fraction.as_bytes().get(digits).is_some_and(|b| *b >= b'5') {
        let mut i = kept.len();
        loop {
            if i == 0 {
                kept.insert(0, 1);
                break;
            }
            i -= 1;
            if kept[i] == 9 {
                kept[i] = 0;
            } else {
                kept[i] += 1;
                break;
            }
        }
    }
    let split = kept.len() - digits;
    let mut out: String = kept[..split].iter().map(|d| char::from(b'0' + d)).collect();
    if digits > 0 {
        out.push('.');
        out.extend(kept[split..].iter().map(|d| char::from(b'0' + d)));
    }
    // toFixed keeps the sign of a value that rounds to zero ("-0.0"); none of the callers here pass one.
    if negative && kept.iter().any(|d| *d != 0) {
        out.insert(0, '-');
    }
    out
}

/// The shortest decimal that preserves a JavaScript double, with ECMAScript's fixed/scientific cutoff.
/// This covers the counting arithmetic in list markers without implementing a second number parser.
pub fn js_number_to_string(x: f64) -> String {
    if x.is_nan() { return "NaN".into(); }
    if x == 0.0 { return "0".into(); }
    if x.is_infinite() { return if x < 0.0 { "-Infinity".into() } else { "Infinity".into() }; }
    if x < 0.0 { return format!("-{}", js_number_to_string(-x)); }
    // A lower-exponent `e` formatting is the same shortest-roundtrip decimal with a two-digit exponent.
    let scientific = format!("{x:e}");
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((scientific.as_str(), "0"));
    let exponent = exponent.parse::<i32>().unwrap_or(0);
    let digits = mantissa.chars().filter(|c| c.is_ascii_digit()).collect::<String>();
    if exponent < -6 || exponent >= 21 {
        return format!("{}e{}{}{}", mantissa, if exponent >= 0 { "+" } else { "" }, exponent, "");
    }
    if exponent >= 0 {
        let decimal = (exponent + 1) as usize;
        if digits.len() <= decimal { return format!("{}{}", digits, "0".repeat(decimal - digits.len())); }
        format!("{}.{}", &digits[..decimal], &digits[decimal..])
    } else {
        format!("0.{}{}", "0".repeat((-exponent - 1) as usize), digits)
    }
}
/// "2m 5s" for a duration, "<1s" under half a second, "1h 3m" past the hour (`formatDuration`).
pub fn format_duration(ms: f64) -> String {
    let s = js_round(ms / 1000.0).max(0.0) as u64;
    // A sub-second run reads as "<1s": "0s" reads as the letter O, and a tally that rounds to zero is not a time.
    if s == 0 {
        return "<1s".into();
    }
    if s < 60 {
        return format!("{s}s");
    }
    let (m, rest) = (s / 60, s % 60);
    if m < 60 {
        return if rest > 0 { format!("{m}m {rest}s") } else { format!("{m}m") };
    }
    format!("{}h {}m", m / 60, m % 60)
}

/// Tenths of a second under ten seconds ("1.2s"), where a whole second hides what is worth seeing, else the duration (`formatSpan`).
pub fn format_span(ms: f64) -> String {
    if ms < 10_000.0 { format!("{}s", js_to_fixed(ms.max(0.0) / 1000.0, 1)) } else { format_duration(ms) }
}

/// "just now", "3m ago", "2h ago", "4d ago" (`ago`). Past thirty days the web shows the locale's date; a native client has
/// no locale to borrow, so it says the ISO day instead, the one deliberate difference (and outside the golden cases).
pub fn ago(at_ms: f64, now_ms: f64) -> String {
    let min = js_round((now_ms - at_ms) / 60_000.0).max(0.0);
    if min < 1.0 {
        return "just now".into();
    }
    if min < 60.0 {
        return format!("{min}m ago");
    }
    let h = js_round(min / 60.0);
    if h < 24.0 {
        return format!("{h}h ago");
    }
    let d = js_round(h / 24.0);
    if d < 30.0 {
        return format!("{d}d ago");
    }
    iso_day(at_ms)
}

/// `YYYY-MM-DD` (UTC) for a time in milliseconds: Howard Hinnant's days-to-civil.
fn iso_day(ms: f64) -> String {
    let days = (ms / 86_400_000.0).floor() as i64 + 719_468;
    let era = days.div_euclid(146_097);
    let doe = days - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// A path workspace-relative when the file is inside the project, as given when it is not (`relativePath`). A Windows
/// folder is told by its drive: its paths come with either slash and any case, on whichever computer they are shown.
pub fn relative_path<'a>(path: &'a str, workspace: &str) -> std::borrow::Cow<'a, str> {
    if let [drive, b':', b'/' | b'\\', ..] = workspace.as_bytes() && drive.is_ascii_alphabetic() {
        let base = format!("{}/", workspace.replace('\\', "/").trim_end_matches('/')).to_lowercase();
        let forward = path.replace('\\', "/");
        // Lowercasing can change a letter's length, so the cut is found by walking the path itself.
        let mut matched = base.as_str();
        for (at, letter) in forward.char_indices() {
            if matched.is_empty() { return std::borrow::Cow::Owned(forward[at..].to_string()); }
            match matched.strip_prefix(letter.to_lowercase().collect::<String>().as_str()) { Some(rest) => matched = rest, None => break }
        }
        return if matched.is_empty() { std::borrow::Cow::Owned(String::new()) } else { std::borrow::Cow::Borrowed(path) };
    }
    let base = if workspace.ends_with('/') { workspace.to_string() } else { format!("{workspace}/") };
    match path.strip_prefix(base.as_str()) {
        Some(rest) => std::borrow::Cow::Owned(rest.to_string()),
        None => std::borrow::Cow::Borrowed(path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_print_as_javascript_prints_them() {
        for (value, words) in [(0.9, "0.9"), (0.85, "0.85"), (0.1, "0.1"), (0.05, "0.05"), (0.000001, "0.000001"), (0.0000001, "1e-7"), (1.0, "1"), (1.5, "1.5"), (12.25, "12.25"), (100.0, "100"), (-0.5, "-0.5"), (1e21, "1e+21")] {
            assert_eq!(js_number_to_string(value), words);
        }
    }

    #[test]
    fn to_fixed_rounds_the_exact_value_half_up() {
        assert_eq!(js_to_fixed(1.25, 1), "1.3");
        assert_eq!(js_to_fixed(0.95, 1), "0.9");
        assert_eq!(js_to_fixed(9.96, 1), "10.0");
        assert_eq!(js_to_fixed(0.0, 1), "0.0");
        assert_eq!(js_to_fixed(2.5, 0), "3");
    }

    #[test]
    fn a_month_old_time_is_its_day() {
        assert_eq!(iso_day(1_765_000_000_000.0), "2025-12-06");
        assert_eq!(ago(0.0, 40.0 * 86_400_000.0), "1970-01-01");
    }
}
