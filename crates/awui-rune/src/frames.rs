//! The performance HUD's rolling window of drawn frames.

use std::collections::VecDeque;

/// The window the summary covers, in seconds.
pub const WINDOW_SECONDS: f64 = 2.0;

/// One drawn frame's report.
#[derive(Clone, Copy, Debug)]
struct FrameSample {
    /// Seconds since the HUD started collecting frames.
    at: f64,
    /// The interval since the previous drawn frame, in milliseconds, or 0 for the first.
    interval_ms: f64,
    work: FrameWork,
}

/// CPU wall time spent in the chat fold and view builder during one frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameWork {
    pub fold_ms: f64,
    pub view_ms: f64,
}

/// The frame-time summary drawn by the overlay.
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
    pub fold_ms: [f64; 2],
    pub view_ms: [f64; 2],
    pub intervals_ms: Vec<f64>,
}

/// The last two seconds of intervals, plus a lifetime missed-frame count.
#[derive(Debug)]
pub struct FrameStats {
    /// `(at, interval_ms)` for the last few seconds; older samples are dropped on push.
    samples: VecDeque<FrameSample>,
    missed: u64,
    last: Option<(f64, bool)>,
    refresh_hz: Option<f64>,
}

impl FrameStats {
    pub fn new() -> FrameStats {
        FrameStats {
            samples: VecDeque::with_capacity(256),
            missed: 0,
            last: None,
            refresh_hz: None,
        }
    }

    /// Record one drawn frame at `at` seconds on the frame clock.
    pub fn push(&mut self, at: f64, refresh_hz: Option<f64>, idle: bool, work: FrameWork) {
        self.refresh_hz = refresh_hz;
        let interval = self.last.map_or(0.0, |(prev, was_idle)| {
            let gap = at - prev;
            // A gap after an isolated idle redraw starts a fresh cadence.
            let max_gap = if idle || was_idle { 0.1 } else { WINDOW_SECONDS };
            if gap > 0.0 && gap <= max_gap { gap * 1000.0 } else { 0.0 }
        });
        self.last = Some((at, idle));
        if interval > 0.0 {
            let period = refresh_hz.filter(|hz| *hz > 1.0).map(|hz| 1000.0 / hz);
            if let Some(period) = period {
                // A frame that took more than one and a half refresh periods missed at least one.
                if interval > period * 1.5 {
                    self.missed += (interval / period).round().max(2.0) as u64 - 1;
                }
            }
        }
        self.samples.push_back(FrameSample { at, interval_ms: interval, work });
        self.expire(at);
    }

    fn expire(&mut self, at: f64) {
        while self.samples.front().is_some_and(|s| s.at < at - WINDOW_SECONDS) {
            self.samples.pop_front();
        }
    }

    pub fn snapshot(&mut self, at: f64) -> Snapshot {
        self.expire(at);
        let intervals_ms: Vec<_> = self.samples.iter().map(|s| s.interval_ms).filter(|ms| *ms > 0.0).collect();
        let mut sorted = intervals_ms.clone();
        sorted.sort_by(f64::total_cmp);
        let sum: f64 = sorted.iter().sum();
        let work_percentiles = |sample: fn(&FrameSample) -> f64| {
            let mut times: Vec<_> = self.samples.iter().map(sample).collect();
            times.sort_by(f64::total_cmp);
            [pick(&times, 0.50), pick(&times, 0.95)]
        };
        Snapshot {
            frames: sorted.len(),
            p50_ms: pick(&sorted, 0.50),
            p95_ms: pick(&sorted, 0.95),
            p99_ms: pick(&sorted, 0.99),
            max_ms: sorted.last().copied().unwrap_or(0.0),
            missed: self.missed,
            avg_fps: if sum > 0.0 { 1000.0 * sorted.len() as f64 / sum } else { 0.0 },
            refresh_hz: self.refresh_hz,
            fold_ms: work_percentiles(|s| s.work.fold_ms),
            view_ms: work_percentiles(|s| s.work.view_ms),
            intervals_ms,
        }
    }
}

fn pick(sorted: &[f64], q: f64) -> f64 {
    let i = (sorted.len().saturating_sub(1) as f64 * q).round() as usize;
    sorted.get(i).copied().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_read_the_intervals_that_landed() {
        let mut s = FrameStats::new();
        for i in 0..100 {
            s.push(i as f64 * 0.010, Some(60.0), false, FrameWork::default());
        }
        let snap = s.snapshot(0.99);
        // 0.99 s of samples fall inside the two-second window, minus the first frame's zero.
        assert_eq!(snap.frames, 99);
        assert!((snap.p50_ms - 10.0).abs() < 0.01, "p50 {}", snap.p50_ms);
        assert!((snap.max_ms - 10.0).abs() < 0.01, "max {}", snap.max_ms);
        assert!((snap.avg_fps - 100.0).abs() < 1.0, "fps {}", snap.avg_fps);
    }

    #[test]
    fn a_long_gap_counts_the_refresh_periods_it_missed() {
        let mut s = FrameStats::new();
        s.push(0.0, Some(60.0), false, FrameWork::default());
        s.push(1.0 / 60.0, Some(60.0), false, FrameWork::default());
        // 100 ms at 60 Hz is six periods: one drawn, five missed.
        s.push(1.0 / 60.0 + 0.1, Some(60.0), false, FrameWork::default());
        assert_eq!(s.snapshot(0.12).missed, 5);
    }

    #[test]
    fn the_window_keeps_the_last_two_seconds_at_any_rate() {
        for rate in [60.0f64, 120.0] {
            let mut s = FrameStats::new();
            let frames = (10.0 * rate) as usize;
            for i in 0..frames {
                s.push(i as f64 / rate, Some(rate), false, FrameWork::default());
            }
            let n = s.snapshot((frames - 1) as f64 / rate).frames;
            assert!((n as f64 - 2.0 * rate).abs() <= 2.0, "{rate} Hz keeps two seconds: {n} frames");
        }
    }

    #[test]
    fn an_empty_window_reports_zeroes_rather_than_nan() {
        let s = FrameStats::new().snapshot(0.0);
        assert_eq!(s.frames, 0);
        assert_eq!(s.avg_fps, 0.0);
        assert_eq!(s.max_ms, 0.0);
    }
}
