//! Rune's microphone capture (`voice-input-design.md` section 8): cpal records mono PCM on its own
//! thread, and stop or cancel always drops the stream and joins that thread, so the device is never
//! held after a recording. The WAV is encoded in memory and never written to disk; a five-minute or
//! 12 MB cap bounds the buffer. Tests and scenes use the fake recorder and never open a real mic.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample, StreamConfig};

/// The server's accepted recording length (`VOICE_MAX_SECONDS`).
pub const MAX_SECONDS: u32 = 300;
/// The server's accepted upload size (`VOICE_MAX_BYTES`).
pub const MAX_WAV_BYTES: usize = 12 * 1024 * 1024;
/// The preferred mono input rate; the server accepts the WAV regardless of rate.
pub const SAMPLE_RATE: u32 = 16_000;
/// The smallest WAV the server takes: a (fractional) second, as the web's `durationMs` starts at 1.
pub const HEADER_BYTES: usize = 44;

/// Why dictation could not record; each variant maps to the web's `microphoneError` wording.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureError {
    Denied,
    NoDevice,
    Busy,
    Failed(String),
}

impl CaptureError {
    pub fn message(&self) -> String {
        match self {
            CaptureError::Denied => "Microphone permission was denied".into(),
            CaptureError::NoDevice => "No microphone was found".into(),
            CaptureError::Busy => "The microphone is in use or unavailable".into(),
            CaptureError::Failed(detail) => {
                if detail.is_empty() { "Could not record from the microphone".into() } else { format!("Could not record from the microphone: {detail}") }
            }
        }
    }

    fn from_device<T: std::fmt::Display>(error: T) -> Self {
        let words = error.to_string().to_ascii_lowercase();
        if words.contains("permission") || words.contains("denied") || words.contains("access") { CaptureError::Denied }
        else if words.contains("busy") || words.contains("in use") { CaptureError::Busy }
        else { CaptureError::Failed(error.to_string()) }
    }
}

/// The largest mono sample count that keeps a 16-bit WAV under both caps at `sample_rate`.
fn sample_cap(sample_rate: u32) -> usize {
    let by_time = sample_rate.saturating_mul(MAX_SECONDS) as usize;
    let by_bytes = (MAX_WAV_BYTES - HEADER_BYTES) / 2;
    by_time.min(by_bytes)
}

/// A standard PCM16 mono WAV over the samples, in memory.
pub fn wav_pcm16(sample_rate: u32, samples: &[i16]) -> Vec<u8> {
    let cap = sample_cap(sample_rate);
    let samples = &samples[..samples.len().min(cap)];
    let data_len = (samples.len() * 2) as u32;
    let mut wav = Vec::with_capacity(HEADER_BYTES + samples.len() * 2);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    wav
}

/// The recording's duration in milliseconds, clamped to the server's 1..=300000 window.
#[allow(dead_code)]
pub fn duration_ms(sample_rate: u32, samples: usize) -> u32 {
    let ms = (samples as u64 * 1000 / u64::from(sample_rate.max(1))) as u32;
    ms.clamp(1, MAX_SECONDS * 1000)
}

/// A running capture: the stream lives on its own thread and is dropped when that thread ends.
pub struct Recorder {
    stop: Arc<AtomicBool>,
    sample_rate: Arc<AtomicU32>,
    samples: Arc<Mutex<Vec<i16>>>,
    error: Arc<Mutex<Option<CaptureError>>>,
    handle: Option<JoinHandle<()>>,
}

impl Recorder {
    /// Start a real microphone capture on a dedicated thread. Device errors are reported from `stop`.
    pub fn start() -> Recorder {
        Self::spawn("capture", false)
    }

    /// Start a silent fake capture: it appends zeros until stopped, never touching a device.
    pub fn fake() -> Recorder { Self::spawn("fake", true) }

    fn spawn(_name: &str, fake: bool) -> Recorder {
        let stop = Arc::new(AtomicBool::new(false));
        let sample_rate = Arc::new(AtomicU32::new(SAMPLE_RATE));
        let samples = Arc::new(Mutex::new(Vec::new()));
        let error = Arc::new(Mutex::new(None));
        let (s, r, b, e) = (stop.clone(), sample_rate.clone(), samples.clone(), error.clone());
        let handle = std::thread::spawn(move || {
            if fake {
                fake_capture(&s, &r, &b);
                return;
            }
            if let Err(failure) = capture(s, r, b) {
                if let Ok(mut slot) = e.lock() { *slot = Some(failure); }
            }
        });
        Recorder { stop, sample_rate, samples, error, handle: Some(handle) }
    }

    /// How long this recording has run, from the captured samples.
    #[allow(dead_code)]
    pub fn elapsed_ms(&self) -> u32 {
        let len = self.samples.lock().map(|s| s.len()).unwrap_or(0);
        duration_ms(self.sample_rate.load(Ordering::Relaxed), len)
    }

    /// How loud the last `ms` were, 0 to 1, for the island's bars.
    pub fn level(&self, ms: u32) -> f32 {
        let window = (self.sample_rate.load(Ordering::Relaxed) as usize * ms as usize / 1000).max(1);
        self.samples.lock().map(|samples| awui_view::voice::sound_level(&samples[samples.len().saturating_sub(window)..])).unwrap_or(0.0)
    }

    /// Whether the capture finished by itself: it could not start, the device failed, or a cap was reached.
    pub fn ended(&self) -> bool { self.handle.as_ref().is_none_or(JoinHandle::is_finished) }

    /// Stop the capture, release the device, and return the WAV bytes (never written to disk).
    pub fn stop(mut self) -> Result<Vec<u8>, CaptureError> {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() { let _ = handle.join(); }
        if let Some(failure) = self.error.lock().ok().and_then(|mut slot| slot.take()) { return Err(failure); }
        let rate = self.sample_rate.load(Ordering::Relaxed);
        let samples = self.samples.lock().map(|mut s| std::mem::take(&mut *s)).unwrap_or_default();
        if samples.is_empty() { return Err(CaptureError::Failed("The microphone stopped recording".into())); }
        Ok(wav_pcm16(rate, &samples))
    }
}

impl Drop for Recorder {
    /// Cancelling, quitting or dropping a live recorder releases the device: the thread sees `stop`, drops its
    /// stream and device, and the join completes before the handle goes away.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() { let _ = handle.join(); }
    }
}

/// The fake capture's clock: fills the bounded buffer at 16 kHz and stops on the flag.
fn fake_capture(stop: &AtomicBool, rate: &AtomicU32, samples: &Mutex<Vec<i16>>) {
    let sample_rate = SAMPLE_RATE;
    rate.store(sample_rate, Ordering::Relaxed);
    let cap = sample_cap(sample_rate);
    // 20 ms of zeros per tick, bounded by the same cap a device would hit.
    let step = (sample_rate / 50).max(1) as usize;
    while !stop.load(Ordering::SeqCst) {
        let mut buffer = samples.lock().unwrap_or_else(|e| e.into_inner());
        let room = cap.saturating_sub(buffer.len());
        if room == 0 { break; }
        buffer.extend(std::iter::repeat_n(0i16, room.min(step)));
        drop(buffer);
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Open the default input device, stream into the shared buffer, and return when `stop` is set or
/// the cap is reached. The stream and device drop inside this function before the thread ends.
fn capture(stop: Arc<AtomicBool>, rate_out: Arc<AtomicU32>, samples: Arc<Mutex<Vec<i16>>>) -> Result<(), CaptureError> {
    let host = cpal::default_host();
    let device = host.default_input_device().ok_or(CaptureError::NoDevice)?;
    // Prefer a 16 kHz mono config when the device offers one; otherwise use its own default.
    let supported = device
        .supported_input_configs()
        .ok()
        .and_then(|configs| configs
            .filter(|range| range.channels() == 1 && range.min_sample_rate() <= SAMPLE_RATE && range.max_sample_rate() >= SAMPLE_RATE)
            // ALSA lists 8-bit formats first, and speech recorded at eight bits is mostly hiss.
            .max_by_key(|range| match range.sample_format() { SampleFormat::I16 => 3, SampleFormat::F32 => 2, SampleFormat::I32 => 1, _ => 0 })
            .and_then(|range| range.try_with_sample_rate(SAMPLE_RATE)))
        .or_else(|| device.default_input_config().ok())
        .ok_or_else(|| CaptureError::from_device("no input configuration"))?;
    let sample_rate = supported.sample_rate();
    let channels = supported.channels() as usize;
    let format = supported.sample_format();
    rate_out.store(sample_rate, Ordering::Relaxed);
    let cap = sample_cap(sample_rate);
    let config = StreamConfig { channels: supported.channels(), sample_rate, buffer_size: cpal::BufferSize::Default };
    let push_stop = stop.clone();
    let push_samples = samples.clone();
    let push = move |data: &cpal::Data, _info: &cpal::InputCallbackInfo| {
        if push_stop.load(Ordering::SeqCst) { return; }
        let mut buffer = push_samples.lock().unwrap_or_else(|e| e.into_inner());
        let room = cap.saturating_sub(buffer.len());
        if room == 0 { return; }
        // Mix every format to f32, average interleaved channels to mono, and scale to PCM16.
        match format {
            SampleFormat::F32 => append::<f32>(&mut buffer, data, channels, room),
            SampleFormat::F64 => append::<f64>(&mut buffer, data, channels, room),
            SampleFormat::I16 => append::<i16>(&mut buffer, data, channels, room),
            SampleFormat::U16 => append::<u16>(&mut buffer, data, channels, room),
            SampleFormat::I32 => append::<i32>(&mut buffer, data, channels, room),
            SampleFormat::U32 => append::<u32>(&mut buffer, data, channels, room),
            SampleFormat::I8 => append::<i8>(&mut buffer, data, channels, room),
            SampleFormat::U8 => append::<u8>(&mut buffer, data, channels, room),
            SampleFormat::I64 => append::<i64>(&mut buffer, data, channels, room),
            SampleFormat::U64 => append::<u64>(&mut buffer, data, channels, room),
            _ => {}
        }
    };
    let on_error_stop = stop.clone();
    let stream = device
        .build_input_stream_raw(config, format, push, move |_error: cpal::Error| on_error_stop.store(true, Ordering::SeqCst), None)
        .map_err(CaptureError::from_device)?;
    stream.play().map_err(CaptureError::from_device)?;
    while !stop.load(Ordering::SeqCst) {
        let full = samples.lock().map(|s| s.len() >= cap).unwrap_or(true);
        if full { break; }
        std::thread::sleep(Duration::from_millis(10));
    }
    // Dropping the stream before returning releases the input device with its thread.
    drop(stream);
    Ok(())
}

/// Append one device buffer as mono i16, mixing interleaved channels and converting any PCM format
/// cpal delivers to f32 first so every format shares one path.
fn append<T: SizedSample + Sample>(out: &mut Vec<i16>, data: &cpal::Data, channels: usize, room: usize) where f32: FromSample<T> {
    let Some(slice) = data.as_slice::<T>() else { return };
    for frame in slice.chunks(channels.max(1)).take(room) {
        let mean = frame.iter().map(|sample| f32::from_sample(*sample)).sum::<f32>() / frame.len().max(1) as f32;
        out.push((mean.clamp(-1.0, 1.0) * i16::MAX as f32) as i16);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_bytes_are_a_pcm16_mono_header_over_the_samples() {
        let wav = wav_pcm16(16_000, &[0, 1, -1, i16::MAX]);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(wav[4..8].try_into().unwrap()) as usize, wav.len() - 8);
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        assert_eq!(u16::from_le_bytes(wav[20..22].try_into().unwrap()), 1, "PCM");
        assert_eq!(u16::from_le_bytes(wav[22..24].try_into().unwrap()), 1, "mono");
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 16_000);
        assert_eq!(u32::from_le_bytes(wav[28..32].try_into().unwrap()), 32_000, "byte rate");
        assert_eq!(u16::from_le_bytes(wav[32..34].try_into().unwrap()), 2, "block align");
        assert_eq!(u16::from_le_bytes(wav[34..36].try_into().unwrap()), 16, "bits");
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 8);
        assert_eq!(wav.len(), 44 + 8);
        assert_eq!(i16::from_le_bytes(wav[44..46].try_into().unwrap()), 0);
        assert_eq!(i16::from_le_bytes(wav[50..52].try_into().unwrap()), i16::MAX);
    }

    #[test]
    fn the_five_minute_and_twelve_megabyte_caps_bound_the_wav() {
        let long = vec![7i16; 16_000 * 301];
        let wav = wav_pcm16(16_000, &long);
        assert_eq!(wav.len(), 44 + 16_000 * 300 * 2, "five minutes at 16 kHz mono");
        assert!(wav.len() <= MAX_WAV_BYTES);
        // A high-rate device is capped by the byte budget as well.
        let fast = vec![1i16; 192_000 * 300];
        let wav = wav_pcm16(192_000, &fast);
        assert!(wav.len() <= MAX_WAV_BYTES, "byte cap: {}", wav.len());
        assert_eq!(duration_ms(16_000, 16_000 * 301), 300_000, "reported duration caps too");
        assert_eq!(duration_ms(16_000, 0), 1, "at least one millisecond");
        assert_eq!(duration_ms(16_000, 16_000), 1_000);
    }

    /// The real cpal path. Point `ALSA_CONFIG_PATH` at a file holding `pcm.!default { type null }` to run it without a microphone.
    #[test]
    #[ignore = "opens the default input device"]
    fn a_real_device_records_and_lets_go() {
        let recorder = Recorder::start();
        std::thread::sleep(Duration::from_millis(500));
        let ended = recorder.ended();
        let wav = recorder.stop().expect("a recording");
        assert!(!ended, "still running until stopped");
        assert!(wav.len() > HEADER_BYTES);
    }

    #[test]
    fn fake_capture_stops_and_releases_its_thread() {
        let recorder = Recorder::fake();
        std::thread::sleep(Duration::from_millis(60));
        assert!(recorder.elapsed_ms() >= 1, "the fake capture fills the buffer");
        let wav = recorder.stop().expect("the fake recording");
        assert_eq!(&wav[0..4], b"RIFF");
        assert!(wav.len() > 44, "samples came back in the WAV");
        assert!(wav.len() <= MAX_WAV_BYTES);
        let dropped = Recorder::fake();
        std::thread::sleep(Duration::from_millis(25));
        drop(dropped);
    }
}
