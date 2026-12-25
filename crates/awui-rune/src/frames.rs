//! The performance HUD's rolling window of drawn frames.

use std::collections::VecDeque;

/// The window the summary covers, in seconds.
pub const WINDOW_SECONDS: f64 = 2.0;

/// One drawn frame's report.
#[derive(Clone, Copy, Debug)]
struct FrameSample {
    /// Seconds since the HUD started collecting frames.
    at: f64,
    work: FrameWork,
}

/// What one frame cost on the UI thread, in milliseconds of wall time.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameWork {
    /// The whole redraw: waiting for a drawable, building, encoding and presenting.
    pub frame_ms: f64,
    pub fold_ms: f64,
    pub view_ms: f64,
    /// From the latest input's dispatch until its frame was encoded, when input caused it.
    pub input_ms: Option<f64>,
}

/// The frame summary drawn by the overlay.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub frames: usize,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
    pub missed: u64,
    pub drawn_per_second: f64,
    pub refresh_hz: Option<f64>,
    pub fold_ms: [f64; 2],
    pub view_ms: [f64; 2],
    pub input_ms: Option<[f64; 2]>,
    pub frames_ms: Vec<f64>,
}

/// The last two seconds of frames, plus a lifetime missed-refresh count.
///
/// The app draws only when something changes, so the gap between two frames is mostly the pause
/// between two key presses. A frame is judged by what it took, never by how long nothing changed.
#[derive(Debug)]
pub struct FrameStats {
    samples: VecDeque<FrameSample>,
    missed: u64,
    refresh_hz: Option<f64>,
}

impl FrameStats {
    pub fn new() -> FrameStats {
        FrameStats { samples: VecDeque::with_capacity(256), missed: 0, refresh_hz: None }
    }

    /// Record one drawn frame at `at` seconds on the frame clock.
    pub fn push(&mut self, at: f64, refresh_hz: Option<f64>, work: FrameWork) {
        self.refresh_hz = refresh_hz;
        if let Some(period) = refresh_hz.filter(|hz| *hz > 1.0).map(|hz| 1000.0 / hz) {
            // A frame that took more than one and a half refresh periods missed at least one.
            if work.frame_ms > period * 1.5 {
                self.missed += (work.frame_ms / period).round().max(2.0) as u64 - 1;
            }
        }
        self.samples.push_back(FrameSample { at, work });
        self.expire(at);
    }

    fn expire(&mut self, at: f64) {
        while self.samples.front().is_some_and(|s| s.at < at - WINDOW_SECONDS) {
            self.samples.pop_front();
        }
    }

    pub fn snapshot(&mut self, at: f64) -> Snapshot {
        self.expire(at);
        let sorted = |mut times: Vec<f64>| {
            times.sort_by(f64::total_cmp);
            times
        };
        let work = |sample: fn(&FrameWork) -> f64| sorted(self.samples.iter().map(|s| sample(&s.work)).collect());
        let pair = |times: &[f64]| [pick(times, 0.50), pick(times, 0.95)];
        let frames = work(|w| w.frame_ms);
        let input = sorted(self.samples.iter().filter_map(|s| s.work.input_ms).collect());
        Snapshot {
            frames: frames.len(),
            p50_ms: pick(&frames, 0.50),
            p95_ms: pick(&frames, 0.95),
            p99_ms: pick(&frames, 0.99),
            max_ms: frames.last().copied().unwrap_or(0.0),
            missed: self.missed,
            drawn_per_second: if at > 0.0 { frames.len() as f64 / at.min(WINDOW_SECONDS) } else { 0.0 },
            refresh_hz: self.refresh_hz,
            fold_ms: pair(&work(|w| w.fold_ms)),
            view_ms: pair(&work(|w| w.view_ms)),
            input_ms: (!input.is_empty()).then(|| pair(&input)),
            frames_ms: self.samples.iter().map(|s| s.work.frame_ms).collect(),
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

    fn took(frame_ms: f64) -> FrameWork {
        FrameWork { frame_ms, ..Default::default() }
    }

    #[test]
    fn pauses_between_key_presses_are_not_slow_frames() {
        let mut s = FrameStats::new();
        // Eight keys a second on a 160 Hz display, each drawn in 2 ms, 3 ms after it was pressed.
        for i in 0..16 {
            s.push(f64::from(i) * 0.125, Some(160.0), FrameWork { input_ms: Some(3.0), ..took(2.0) });
        }
        let snap = s.snapshot(2.0);
        assert_eq!((snap.missed, snap.p50_ms, snap.max_ms), (0, 2.0, 2.0));
        assert_eq!(snap.input_ms, Some([3.0, 3.0]));
        assert_eq!(snap.drawn_per_second, 8.0);
    }

    #[test]
    fn a_slow_frame_counts_the_refresh_periods_it_missed() {
        let mut s = FrameStats::new();
        s.push(0.0, Some(60.0), took(4.0));
        // 100 ms at 60 Hz is six periods: one drawn, five missed.
        s.push(0.1, Some(60.0), took(100.0));
        let snap = s.snapshot(0.12);
        assert_eq!((snap.missed, snap.max_ms), (5, 100.0));
        assert_eq!(snap.input_ms, None, "no input caused these");
    }

    #[test]
    fn the_window_keeps_the_last_two_seconds_at_any_rate() {
        for rate in [60.0f64, 120.0] {
            let mut s = FrameStats::new();
            let frames = (10.0 * rate) as usize;
            for i in 0..frames {
                s.push(i as f64 / rate, Some(rate), took(1.0));
            }
            let n = s.snapshot((frames - 1) as f64 / rate).frames;
            assert!((n as f64 - 2.0 * rate).abs() <= 2.0, "{rate} Hz keeps two seconds: {n} frames");
        }
    }

    #[test]
    fn an_empty_window_reports_zeroes_rather_than_nan() {
        let s = FrameStats::new().snapshot(0.0);
        assert_eq!(s.frames, 0);
        assert_eq!(s.drawn_per_second, 0.0);
        assert_eq!(s.max_ms, 0.0);
    }
}
