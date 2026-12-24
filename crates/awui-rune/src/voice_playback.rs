//! Rune's read-aloud playback: a WAV from the server's speech endpoint plays on the default output
//! device through cpal, on its own thread, so the UI thread never blocks on the audio device. Dropping
//! the player stops the sound at once (the callback sees the stop flag on its next buffer). `Player::fake`
//! is for tests and scenes and never opens a device. WAV parsing is split out so its rules stay tested
//! without audio hardware: 16-bit PCM, mono or stereo, any rate; a streamed file may say 0 or
//! 0xFFFFFFFF as its data size, so the bytes that are there are played.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Sample, SampleFormat};

/// A decoded 16-bit PCM WAV: interleaved samples and the container's own rate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wav {
    pub sample_rate: u32,
    pub channels: u16,
    pub samples: Vec<i16>,
}

impl Wav {
    /// Frames of audio in the file at its own rate; a fake player uses this for its clock.
    pub fn duration_ms(&self) -> u64 {
        let frames = self.samples.len() / usize::from(self.channels.max(1));
        frames as u64 * 1000 / u64::from(self.sample_rate.max(1))
    }
}

/// Why a WAV could not be played; the message is shown to the person as a toast.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlayError {
    BadWav(String),
    NoDevice,
    Failed(String),
}

impl PlayError {
    pub fn message(&self) -> String {
        match self {
            PlayError::BadWav(reason) => format!("The reading could not be played: {reason}"),
            PlayError::NoDevice => "No audio output device was found".into(),
            PlayError::Failed(detail) => format!("The reading could not be played: {detail}"),
        }
    }
}

fn four(bytes: &[u8], at: usize) -> Option<u32> {
    bytes.get(at..at + 4).map(|part| u32::from_le_bytes(part.try_into().expect("four bytes")))
}

fn two(bytes: &[u8], at: usize) -> Option<u16> {
    bytes.get(at..at + 2).map(|part| u16::from_le_bytes(part.try_into().expect("two bytes")))
}

/// Parses a RIFF/WAVE file into 16-bit PCM. Any chunk order is accepted; the `fmt ` chunk must be
/// PCM (format tag 1) with 16-bit samples, 1 or 2 channels. A data size of 0 or `u32::MAX` means
/// "until the end of the file", as streamed WAVs carry before their length is known.
pub fn parse_wav(bytes: &[u8]) -> Result<Wav, PlayError> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(PlayError::BadWav("not a RIFF WAVE file".into()));
    }
    let mut at = 12;
    let mut format: Option<(u16, u16, u32, u16)> = None;
    let mut data: Option<(usize, usize)> = None;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = four(bytes, at + 4).unwrap_or(0) as usize;
        let content = at + 8;
        if id == b"fmt " {
            if size < 16 || content + 16 > bytes.len() {
                return Err(PlayError::BadWav("the fmt chunk is too short".into()));
            }
            let tag = two(bytes, content).unwrap_or(0);
            let channels = two(bytes, content + 2).unwrap_or(0);
            let rate = four(bytes, content + 4).unwrap_or(0);
            let bits = two(bytes, content + 14).unwrap_or(0);
            format = Some((tag, channels, rate, bits));
        } else if id == b"data" {
            let available = bytes.len().saturating_sub(content);
            let declared = if size == 0 || size == u32::MAX as usize { available } else { size.min(available) };
            data = Some((content, declared));
        }
        // Chunks are word-aligned: an odd size has a pad byte after it. A streamed file's last
        // chunk may be shorter than declared, so the next chunk is read only when the size fits.
        let next = content.checked_add(size).and_then(|end| end.checked_add(size % 2));
        match next {
            Some(next) if next <= bytes.len() && next > at => at = next,
            _ => break,
        }
    }
    let (tag, channels, sample_rate, bits) = format.ok_or_else(|| PlayError::BadWav("no fmt chunk".into()))?;
    if tag != 1 {
        return Err(PlayError::BadWav("the audio is not PCM".into()));
    }
    if bits != 16 {
        return Err(PlayError::BadWav("only 16-bit audio is supported".into()));
    }
    if channels != 1 && channels != 2 {
        return Err(PlayError::BadWav("only mono and stereo audio are supported".into()));
    }
    if sample_rate == 0 {
        return Err(PlayError::BadWav("the sample rate is zero".into()));
    }
    let (start, len) = data.ok_or_else(|| PlayError::BadWav("no data chunk".into()))?;
    let frame_bytes = usize::from(channels) * 2;
    let whole = len / frame_bytes * frame_bytes;
    let slice = &bytes[start..start + whole];
    let samples = slice.chunks_exact(2).map(|pair| i16::from_le_bytes([pair[0], pair[1]])).collect();
    Ok(Wav { sample_rate, channels, samples })
}

/// Linearly resamples one channel to `target`, and opens stereo back to mono by averaging.
fn resample(mono: &[f32], source: u32, target: u32) -> Vec<f32> {
    if mono.is_empty() || source == 0 || target == 0 {
        return Vec::new();
    }
    if source == target {
        return mono.to_vec();
    }
    let ratio = f64::from(target) / f64::from(source);
    let frames = ((mono.len() as f64) * ratio).ceil() as usize;
    let mut out = Vec::with_capacity(frames);
    for i in 0..frames {
        let at = i as f64 / ratio;
        let index = at.floor() as usize;
        let frac = (at - index as f64) as f32;
        let a = mono.get(index).copied().unwrap_or(0.0);
        let b = mono.get(index + 1).copied().unwrap_or(a);
        out.push(a + (b - a) * frac);
    }
    out
}

struct PlaybackSource {
    /// Interleaved stereo frames at the device's rate, between -1 and 1.
    frames: Vec<f32>,
    at: usize,
}
fn source_of(wav: &Wav, device_rate: u32) -> Vec<f32> {
    let channels = usize::from(wav.channels.max(1));
    let frames = wav.samples.len() / channels;
    let mut mono = Vec::with_capacity(frames);
    for frame in wav.samples.chunks_exact(channels) {
        let mean = frame.iter().map(|sample| f32::from(*sample) / 32768.0).sum::<f32>() / channels as f32;
        mono.push(mean);
    }
    let resampled = resample(&mono, wav.sample_rate, device_rate);
    let mut stereo = Vec::with_capacity(resampled.len() * 2);
    for sample in resampled {
        stereo.push(sample);
        stereo.push(sample);
    }
    stereo
}

/// A running playback: the stream lives on its own thread and is dropped when the thread ends.
pub struct Player {
    stop: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    /// A fake player's clock runs from its WAV's own duration instead of a device.
    fake_ms: Option<u64>,
    started: std::time::Instant,
}

impl Player {
    /// Play one WAV on the default output device. The parser runs here, so a bad file fails before any
    /// device is touched; the device and stream are opened on the player's own thread.
    pub fn start(bytes: Vec<u8>) -> Result<Player, PlayError> {
        let wav = parse_wav(&bytes)?;
        let stop = Arc::new(AtomicBool::new(false));
        let finished = Arc::new(AtomicBool::new(false));
        let (ready, ready_rx) = std::sync::mpsc::channel::<Result<(), PlayError>>();
        let (s, f) = (stop.clone(), finished.clone());
        let handle = std::thread::spawn(move || {
            if let Err(error) = play(wav, s.clone(), f.clone(), Some(&ready)) {
                let _ = ready.send(Err(error));
            }
        });
        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Player { stop, finished, handle: Some(handle), fake_ms: None, started: std::time::Instant::now() }),
            Ok(Err(error)) => { let _ = handle.join(); Err(error) }
            // The thread ended before reporting ready: it finished playing an empty file at once.
            Err(_) => Ok(Player { stop, finished, handle: Some(handle), fake_ms: None, started: std::time::Instant::now() }),
        }
    }

    /// A silent player for tests and scenes: finishes after the WAV's own duration and never opens a device.
    pub fn fake(bytes: &[u8]) -> Player {
        let duration = parse_wav(bytes).map(|wav| wav.duration_ms()).unwrap_or(0);
        Player { stop: Arc::new(AtomicBool::new(false)), finished: Arc::new(AtomicBool::new(false)), handle: None, fake_ms: Some(duration), started: std::time::Instant::now() }
    }

    /// Whether the piece has played out or been stopped.
    pub fn finished(&self) -> bool {
        if let Some(ms) = self.fake_ms {
            return self.stop.load(Ordering::SeqCst) || self.started.elapsed() >= std::time::Duration::from_millis(ms);
        }
        self.finished.load(Ordering::SeqCst) || self.stop.load(Ordering::SeqCst)
    }
}

impl Drop for Player {
    /// Dropping the player stops the sound at once: the callback sees `stop` on its next buffer.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() { let _ = handle.join(); }
    }
}

fn play(wav: Wav, stop: Arc<AtomicBool>, finished: Arc<AtomicBool>, ready: Option<&std::sync::mpsc::Sender<Result<(), PlayError>>>) -> Result<(), PlayError> {
    if wav.samples.is_empty() {
        finished.store(true, Ordering::SeqCst);
        if let Some(ready) = ready { let _ = ready.send(Ok(())); }
        return Ok(());
    }
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or(PlayError::NoDevice)?;
    let supported = device.default_output_config().map_err(|error| PlayError::Failed(error.to_string()))?;
    let sample_rate = supported.sample_rate();
    let channels = usize::from(supported.channels().max(1));
    let format = supported.sample_format();
    let frames = source_of(&wav, sample_rate);
    let source = Arc::new(Mutex::new(PlaybackSource { frames, at: 0 }));
    let config = cpal::StreamConfig { channels: supported.channels(), sample_rate, buffer_size: cpal::BufferSize::Default };
    let callback_source = source.clone();
    let callback_stop = stop.clone();
    let callback_finished = finished.clone();
    let callback = move |data: &mut cpal::Data, _info: &cpal::OutputCallbackInfo| {
        let mut source = callback_source.lock().unwrap_or_else(|e| e.into_inner());
        write_output(data, &mut source, channels, &callback_stop, &callback_finished);
    };
    let error_stop = stop.clone();
    let stream = device
        .build_output_stream_raw(config, format, callback, move |_error: cpal::Error| error_stop.store(true, Ordering::SeqCst), None)
        .map_err(|error| PlayError::Failed(error.to_string()))?;
    stream.play().map_err(|error| PlayError::Failed(error.to_string()))?;
    if let Some(ready) = ready { let _ = ready.send(Ok(())); }
    while !stop.load(Ordering::SeqCst) && !finished.load(Ordering::SeqCst) {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // Dropping the stream before returning releases the output device with its thread.
    drop(stream);
    finished.store(true, Ordering::SeqCst);
    Ok(())
}

/// Fill one device buffer from the stereo source in the device's channel count, writing silence once
/// the frames run out. Sets `finished` when the last frame has been handed over.
fn write_output(data: &mut cpal::Data, source: &mut PlaybackSource, channels: usize, stop: &AtomicBool, finished: &AtomicBool) {
    let mut write = |slice: &mut [f32]| {
        let mut ended = true;
        for frame in slice.chunks_mut(channels) {
            for (channel, cell) in frame.iter_mut().enumerate() {
                let (l, r) = if stop.load(Ordering::SeqCst) { (0.0, 0.0) } else { source.frame(source.at) };
                *cell = if channels == 1 { (l + r) * 0.5 } else if channel % 2 == 0 { l } else { r };
            }
            if !stop.load(Ordering::SeqCst) {
                if source.next() { ended = false; }
            }
        }
        if ended { finished.store(true, Ordering::SeqCst); }
    };
    let format = data.sample_format();
    macro_rules! fill {
        ($t:ty) => {
            if let Some(slice) = data.as_slice_mut::<$t>() {
                let mut scratch = vec![0.0f32; slice.len()];
                write(&mut scratch);
                for (cell, value) in slice.iter_mut().zip(scratch) { *cell = Sample::from_sample(value); }
            }
        };
    }
    match format {
        SampleFormat::F32 => fill!(f32),
        SampleFormat::F64 => fill!(f64),
        SampleFormat::I16 => fill!(i16),
        SampleFormat::U16 => fill!(u16),
        SampleFormat::I32 => fill!(i32),
        SampleFormat::U32 => fill!(u32),
        SampleFormat::I8 => fill!(i8),
        SampleFormat::U8 => fill!(u8),
        SampleFormat::I64 => fill!(i64),
        SampleFormat::U64 => fill!(u64),
        _ => {}
    }
}


impl PlaybackSource {
    fn frame(&self, at: usize) -> (f32, f32) {
        let l = self.frames.get(at * 2).copied().unwrap_or(0.0);
        let r = self.frames.get(at * 2 + 1).copied().unwrap_or(0.0);
        (l, r)
    }
    /// Advance one frame; true while frames remain.
    fn next(&mut self) -> bool {
        self.at += 1;
        self.at * 2 < self.frames.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav_bytes(rate: u32, channels: u16, bits: u16, tag: u16, data: &[i16]) -> Vec<u8> {
        let pcm: Vec<u8> = data.iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&tag.to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * u32::from(channels) * u32::from(bits) / 8).to_le_bytes());
        out.extend_from_slice(&(channels * bits / 8).to_le_bytes());
        out.extend_from_slice(&bits.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
        out.extend_from_slice(&pcm);
        out
    }

    #[test]
    fn parses_mono_and_stereo_and_any_rate() {
        let mono = parse_wav(&wav_bytes(16_000, 1, 16, 1, &[0, 100, -100, i16::MAX])).unwrap();
        assert_eq!(mono, Wav { sample_rate: 16_000, channels: 1, samples: vec![0, 100, -100, i16::MAX] });
        let stereo = parse_wav(&wav_bytes(48_000, 2, 16, 1, &[1, 2, 3, 4])).unwrap();
        assert_eq!(stereo.sample_rate, 48_000);
        assert_eq!(stereo.channels, 2);
        assert_eq!(stereo.samples, vec![1, 2, 3, 4]);
        assert_eq!(stereo.duration_ms(), 0);
    }

    #[test]
    fn a_streamed_file_with_unknown_or_zero_length_plays_what_is_there() {
        for unknown in [u32::MAX, 0] {
            let mut bytes = wav_bytes(8_000, 1, 16, 1, &[5, 6, 7, 8]);
            bytes[40..44].copy_from_slice(&unknown.to_le_bytes());
            let wav = parse_wav(&bytes).unwrap();
            assert_eq!(wav.samples, vec![5, 6, 7, 8], "unknown length {unknown}");
        }
    }

    #[test]
    fn a_non_pcm_header_is_an_error() {
        let float = parse_wav(&wav_bytes(16_000, 1, 16, 3, &[0, 0]));
        assert!(matches!(float, Err(PlayError::BadWav(_))));
        assert!(parse_wav(b"not a wav").is_err());
        let eight_bit = parse_wav(&wav_bytes(16_000, 1, 8, 1, &[0]));
        assert!(matches!(eight_bit, Err(PlayError::BadWav(_))));
        let three = parse_wav(&wav_bytes(16_000, 3, 16, 1, &[0, 1, 2]));
        assert!(matches!(three, Err(PlayError::BadWav(_))));
    }

    #[test]
    fn a_truncated_file_does_not_panic() {
        let full = wav_bytes(16_000, 2, 16, 1, &[1, 2, 3, 4, 5, 6]);
        for cut in 0..=full.len() {
            let _ = parse_wav(&full[..cut]);
        }
        let half = parse_wav(&full[..full.len() - 5]).unwrap();
        assert_eq!(half.samples, vec![1, 2], "a partial frame is dropped");
        // Truncated inside a chunk header or fmt must also be harmless.
        assert!(parse_wav(&full[..20]).is_err());
    }

    #[test]
    fn resamples_linearly_and_averages_stereo_to_mono() {
        let wav = Wav { sample_rate: 4, channels: 2, samples: vec![100, 300, -100, -300, 0, 0, 0, 0] };
        let source = source_of(&wav, 8);
        assert_eq!(source.len(), 16, "double the frames at double the rate, stereo spread");
        assert!((source[0] - 200.0 / 32768.0).abs() < 1e-5);
        assert!((source[1] - source[0]).abs() < 1e-6, "mono is spread over both channels");
        let same = source_of(&wav, 4);
        assert_eq!(same.len(), 8);
    }

    #[test]
    fn a_fake_player_finishes_by_its_wav_duration_without_a_device() {
        let bytes = wav_bytes(1_000, 1, 16, 1, &[0; 20]);
        let player = Player::fake(&bytes);
        assert!(!player.finished());
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert!(player.finished());
    }
}
