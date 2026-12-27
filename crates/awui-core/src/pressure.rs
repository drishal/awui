//! The machine's own pressure, as `/api/health` reports it for `awui doctor`
//! (`src/server/pressure.ts`): load per core and memory share, sampled on a
//! cadence, warning after three high samples and recovering after six low ones.
use std::sync::{Arc, Mutex};

/// Load per core past which a sample reads high; memory share past which it does.
pub const LIMIT_LOAD: f64 = 1.25;
pub const LIMIT_MEMORY: f64 = 0.95;
/// Consecutive high samples before a warning (3 at the 15 s cadence is 45 s of hot).
pub const HIGH_TO_WARN: u32 = 3;
/// Consecutive low samples after a warning before the recovery (6 is 90 s of cool).
pub const LOW_TO_RECOVER: u32 = 6;
/// No two toasts closer than this, whatever the samples do.
pub const COOLDOWN_MS: i64 = 60_000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    pub load_per_core: f64,
    pub mem_share: f64,
}

/// A machine sample as the OS reports it right now.
pub fn read() -> Reading {
    let cores = std::thread::available_parallelism()
        .map(|n| n.get() as f64)
        .unwrap_or(1.0)
        .max(1.0);
    Reading {
        load_per_core: load_average() / cores,
        mem_share: mem_share(),
    }
}

/// The 1-minute load average (`/proc/loadavg`, else `getloadavg`).
fn load_average() -> f64 {
    #[cfg(unix)]
    {
        let mut averages = [0f64; 3];
        // SAFETY: getloadavg writes at most the three doubles the array holds.
        if unsafe { libc::getloadavg(averages.as_mut_ptr(), 3) } > 0 {
            return averages[0];
        }
    }
    0.0
}

/// The memory share in use, as Windows itself counts it.
#[cfg(windows)]
fn mem_share() -> f64 {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: the struct is plain numbers, and the call needs only its length filled in.
    let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 || status.ullTotalPhys == 0 { return 0.0; }
    1.0 - status.ullAvailPhys as f64 / status.ullTotalPhys as f64
}

/// The memory share in use, from `/proc/meminfo`'s MemFree (what Node's os.freemem reports).
#[cfg(not(windows))]
fn mem_share() -> f64 {
    let Ok(text) = std::fs::read_to_string("/proc/meminfo") else {
        return 0.0;
    };
    let mut total = 0f64;
    let mut free = 0f64;
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let key = parts.next().unwrap_or("");
        let value: f64 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
        match key {
            "MemTotal:" => total = value,
            "MemFree:" => free = value,
            _ => {}
        }
    }
    if total <= 0.0 {
        0.0
    } else {
        1.0 - free / total
    }
}

pub fn is_high(reading: Reading) -> bool {
    reading.load_per_core >= LIMIT_LOAD || reading.mem_share >= LIMIT_MEMORY
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Warn,
    Recover,
}

#[derive(Debug, Clone, serde::Serialize, PartialEq, Eq)]
pub struct PressureStatus {
    pub state: &'static str,
    #[serde(rename = "highSamples")]
    pub high_samples: u32,
    #[serde(rename = "lowSamples")]
    pub low_samples: u32,
    #[serde(rename = "lastToastAt")]
    pub last_toast_at: Option<i64>,
}

/// The sampler's state: the current verdict and the streak behind it.
#[derive(Debug, Default)]
pub struct PressureMonitor {
    high: u32,
    low: u32,
    warned: bool,
    last_toast_at: Option<i64>,
}

impl PressureMonitor {
    pub fn new() -> Self {
        Self::default()
    }

    /// A machine sample; Some when the verdict changed and a note is due.
    pub fn push(&mut self, reading: Reading, now: i64) -> Option<Verdict> {
        if is_high(reading) {
            self.high += 1;
            self.low = 0;
            if self.warned || self.high < HIGH_TO_WARN {
                return None;
            }
            self.warned = true;
        } else {
            self.low += 1;
            self.high = 0;
            if !self.warned || self.low < LOW_TO_RECOVER {
                return None;
            }
            self.warned = false;
        }
        if let Some(last) = self.last_toast_at
            && now - last < COOLDOWN_MS
        {
            return None;
        }
        self.last_toast_at = Some(now);
        Some(if self.warned {
            Verdict::Warn
        } else {
            Verdict::Recover
        })
    }

    pub fn status(&self) -> PressureStatus {
        PressureStatus {
            state: if self.warned { "warn" } else { "ok" },
            high_samples: self.high,
            low_samples: self.low,
            last_toast_at: self.last_toast_at,
        }
    }
}

/// A monitor another route can read while the sampler writes it.
#[derive(Debug, Clone, Default)]
pub struct SharedPressure(Arc<Mutex<PressureMonitor>>);

impl SharedPressure {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&self, reading: Reading, now: i64) -> Option<Verdict> {
        self.0
            .lock()
            .map(|mut held| held.push(reading, now))
            .unwrap_or(None)
    }

    pub fn status(&self) -> PressureStatus {
        self.0
            .lock()
            .map(|held| held.status())
            .unwrap_or(PressureStatus {
                state: "ok",
                high_samples: 0,
                low_samples: 0,
                last_toast_at: None,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn high() -> Reading {
        Reading {
            load_per_core: 4.0,
            mem_share: 0.5,
        }
    }

    fn low() -> Reading {
        Reading {
            load_per_core: 0.1,
            mem_share: 0.2,
        }
    }

    #[test]
    fn warns_after_three_and_recovers_after_six() {
        let mut monitor = PressureMonitor::new();
        assert_eq!(monitor.push(high(), 0), None);
        assert_eq!(monitor.push(high(), 15), None);
        assert_eq!(monitor.push(high(), 30), Some(Verdict::Warn));
        assert_eq!(monitor.status().state, "warn");
        for i in 0..5 {
            assert_eq!(monitor.push(low(), 120_000 + i), None);
        }
        assert_eq!(monitor.push(low(), 200_000), Some(Verdict::Recover));
        assert_eq!(monitor.status().state, "ok");
    }
}
