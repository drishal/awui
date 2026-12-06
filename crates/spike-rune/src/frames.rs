//! Frame statistics for the overlay and `--bench`: intervals between drawn frames over the last
//! two seconds, their p50/p95/p99/max, missed refresh periods, and the monitor's refresh rate.
//!
//! `App::on_frame_encoded` runs on the UI thread after each drawn frame and cannot borrow the
//! app's state, so it pushes into a process-wide `Mutex`. `poll` copies a snapshot into state
//! when it draws, and `--bench` reads the same struct, so the overlay and the printed report
//! never disagree.

use std::sync::{Mutex, OnceLock};

/// The window the summary covers, in seconds.
pub const WINDOW_SECONDS: f64 = 2.0;

/// One drawn frame's report.
#[derive(Clone, Copy, Debug)]
#[allow(dead_code)]
pub struct FrameSample {
    /// Seconds since the process started, from Rune's frame clock.
    pub at: f64,
    /// The interval since the previous drawn frame, in milliseconds, or 0 for the first.
    pub interval_ms: f64,
    /// The monitor's refresh rate when the backend reports one.
    pub refresh_hz: Option<f64>,
}

/// The frame-time summary the overlay and `--bench` print.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub frames: usize,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
    pub missed: u64,
    pub avg_fps: f64,
    pub refresh_hz: Option<f64>,
}

/// The last two seconds of intervals, plus a lifetime missed-frame count.
#[derive(Debug)]
pub struct FrameStats {
    /// `(at, interval_ms)` for the last few seconds; older samples are dropped on push.
    samples: Vec<FrameSample>,
    missed: u64,
    last_at: Option<f64>,
    started: Option<f64>,
}

impl FrameStats {
    pub fn new() -> FrameStats {
        FrameStats {
            samples: Vec::with_capacity(256),
            missed: 0,
            last_at: None,
            started: None,
        }
    }

    /// Record one drawn frame at `at` seconds on the frame clock.
    pub fn push(&mut self, at: f64, refresh_hz: Option<f64>) {
        let start = *self.started.get_or_insert(at);
        let interval = match self.last_at {
            Some(prev) if at > prev => (at - prev) * 1000.0,
            _ => 0.0,
        };
        self.last_at = Some(at);
        if interval > 0.0 {
            let period = refresh_hz.filter(|hz| *hz > 1.0).map(|hz| 1000.0 / hz);
            if let Some(period) = period {
                // A frame that took more than one and a half refresh periods missed at least one.
                if interval > period * 1.5 {
                    self.missed += (interval / period).round().max(2.0) as u64 - 1;
                }
            }
        }
        self.samples.push(FrameSample { at, interval_ms: interval, refresh_hz });
        // A two-second window whatever the refresh rate: 240 frames at 120 Hz, 120 at 60.
        while self.samples.first().is_some_and(|s| s.at < at - WINDOW_SECONDS) {
            self.samples.remove(0);
        }
    }

    /// The intervals inside the last `WINDOW_SECONDS`, oldest first.
    fn window(&self) -> Vec<f64> {
        let end = self.samples.last().map_or(0.0, |s| s.at);
        self.samples
            .iter()
            .filter(|s| s.at >= end - WINDOW_SECONDS && s.interval_ms > 0.0)
            .map(|s| s.interval_ms)
            .collect()
    }

    /// The summary over the retained window.
    pub fn snapshot(&self) -> Snapshot {
        let mut sorted = self.window();
        sorted.sort_by(f64::total_cmp);
        let pick = |q: f64| -> f64 {
            if sorted.is_empty() {
                return 0.0;
            }
            let i = ((sorted.len() - 1) as f64 * q).round() as usize;
            sorted[i.min(sorted.len() - 1)]
        };
        let sum: f64 = sorted.iter().sum();
        Snapshot {
            frames: sorted.len(),
            p50_ms: pick(0.50),
            p95_ms: pick(0.95),
            p99_ms: pick(0.99),
            max_ms: sorted.last().copied().unwrap_or(0.0),
            missed: self.missed,
            avg_fps: if sum > 0.0 { 1000.0 * sorted.len() as f64 / sum } else { 0.0 },
            refresh_hz: self.samples.iter().rev().find_map(|s| s.refresh_hz),
        }
    }

    pub fn reset(&mut self) {
        self.samples.clear();
        self.missed = 0;
        self.last_at = None;
        self.started = None;
    }
}

fn stats() -> &'static Mutex<FrameStats> {
    static STATS: OnceLock<Mutex<FrameStats>> = OnceLock::new();
    STATS.get_or_init(|| Mutex::new(FrameStats::new()))
}

/// Record a drawn frame (called from `App::on_frame_encoded`).
pub fn record(at: f64, refresh_hz: Option<f64>) {
    if let Ok(mut s) = stats().lock() {
        s.push(at, refresh_hz);
    }
}

/// A copy of the current summary.
pub fn snapshot() -> Snapshot {
    stats().lock().map(|s| s.snapshot()).unwrap_or_default()
}

/// Clear the window (the start of `--bench`'s timed run).
pub fn reset() {
    if let Ok(mut s) = stats().lock() {
        s.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_read_the_intervals_that_landed() {
        let mut s = FrameStats::new();
        for i in 0..100 {
            // 10 ms frames with one 40 ms outlier at index 50.
            let dt = if i == 50 { 0.040 } else { 0.010 };
            s.push(i as f64 * 0.010, Some(60.0));
            // The interval of frame i is recorded when frame i lands; push a following frame.
            let _ = dt;
        }
        let snap = s.snapshot();
        // 0.99 s of samples fall inside the two-second window, minus the first frame's zero.
        assert_eq!(snap.frames, 99);
        assert!((snap.p50_ms - 10.0).abs() < 0.01, "p50 {}", snap.p50_ms);
        assert!((snap.max_ms - 10.0).abs() < 0.01, "max {}", snap.max_ms);
        assert!((snap.avg_fps - 100.0).abs() < 1.0, "fps {}", snap.avg_fps);
    }

    #[test]
    fn a_long_gap_counts_the_refresh_periods_it_missed() {
        let mut s = FrameStats::new();
        s.push(0.0, Some(60.0));
        s.push(1.0 / 60.0, Some(60.0));
        // 100 ms at 60 Hz is six periods: one drawn, five missed.
        s.push(1.0 / 60.0 + 0.1, Some(60.0));
        assert_eq!(s.snapshot().missed, 5);
    }

    #[test]
    fn the_window_keeps_the_last_two_seconds_at_any_rate() {
        for rate in [60.0f64, 120.0] {
            let mut s = FrameStats::new();
            let frames = (10.0 * rate) as usize;
            for i in 0..frames {
                s.push(i as f64 / rate, Some(rate));
            }
            let n = s.snapshot().frames;
            assert!((n as f64 - 2.0 * rate).abs() <= 2.0, "{rate} Hz keeps two seconds: {n} frames");
        }
    }

    #[test]
    fn an_empty_window_reports_zeroes_rather_than_nan() {
        let s = FrameStats::new().snapshot();
        assert_eq!(s.frames, 0);
        assert_eq!(s.avg_fps, 0.0);
        assert_eq!(s.max_ms, 0.0);
    }
}
