// Frame-time ring buffer for the overlay and --bench JSON.
use std::collections::VecDeque;
use std::time::Duration;

pub struct FrameStats {
    deltas: VecDeque<f64>,
    first: Option<std::time::Instant>,
    last: Option<std::time::Instant>,
    pub missed: u64,
    cap: usize,
}

impl FrameStats {
    pub fn new() -> Self {
        FrameStats {
            deltas: VecDeque::with_capacity(512),
            first: None,
            last: None,
            missed: 0,
            cap: 512,
        }
    }

    pub fn push(&mut self, now: std::time::Instant, refresh: Option<Duration>) {
        if let Some(last) = self.last {
            let dt = (now - last).as_secs_f64();
            if dt > 0.0 {
                if self.deltas.len() == self.cap {
                    self.deltas.pop_front();
                }
                self.deltas.push_back(dt);
                if let Some(iv) = refresh {
                    let expect = iv.as_secs_f64();
                    if expect > 0.0 && dt > 1.5 * expect {
                        self.missed += (dt / expect).round() as u64 - 1;
                    }
                }
            }
        } else {
            self.first = Some(now);
        }
        self.last = Some(now);
    }

    fn sorted_ms(&self) -> Vec<f64> {
        let mut v: Vec<f64> = self.deltas.iter().map(|d| d * 1000.0).collect();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        v
    }

    fn quantile(sorted_ms: &[f64], q: f64) -> f64 {
        if sorted_ms.is_empty() {
            return 0.0;
        }
        let i = ((sorted_ms.len() as f64 - 1.0) * q).round() as usize;
        sorted_ms[i.min(sorted_ms.len() - 1)]
    }

    pub fn fps(&self) -> f64 {
        // Frames in the trailing 1 s window.
        let now_ms: f64 = self.deltas.iter().sum::<f64>() * 1000.0;
        if now_ms <= 0.0 {
            return 0.0;
        }
        let mut acc = 0.0;
        let mut n = 0;
        for d in self.deltas.iter().rev() {
            acc += d * 1000.0;
            if acc > 1000.0 {
                break;
            }
            n += 1;
        }
        n as f64
    }

    pub fn elapsed_s(&self) -> f64 {
        match (self.first, self.last) {
            (Some(a), Some(b)) => (b - a).as_secs_f64(),
            _ => 0.0,
        }
    }

    pub fn summary(&self) -> FrameSummary {
        let s = self.sorted_ms();
        let worst_2s: Vec<f64> = self
            .deltas
            .iter()
            .rev()
            .scan(0.0, |acc, d| {
                *acc += d * 1000.0;
                Some((*acc, *d * 1000.0))
            })
            .take_while(|(acc, _)| *acc <= 2000.0)
            .map(|(_, d)| d)
            .collect();
        let mut w = worst_2s;
        w.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        FrameSummary {
            fps: self.fps(),
            p50_ms: Self::quantile(&s, 0.50),
            p95_ms: Self::quantile(&s, 0.95),
            p99_ms: Self::quantile(&s, 0.99),
            max_ms: s.last().copied().unwrap_or(0.0),
            win_p50_ms: Self::quantile(&w, 0.50),
            win_p95_ms: Self::quantile(&w, 0.95),
            win_max_ms: w.last().copied().unwrap_or(0.0),
            missed: self.missed,
            frames: self.deltas.len(),
        }
    }
}

pub struct FrameSummary {
    pub fps: f64,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
    pub win_p50_ms: f64,
    pub win_p95_ms: f64,
    pub win_max_ms: f64,
    pub missed: u64,
    pub frames: usize,
}
