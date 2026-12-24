//! Rune's read-aloud playback: a WAV from the server's speech endpoint, played on the default output device through
//! cpal. 16-bit PCM, mono or stereo, any rate; a streamed file may say 0 or 0xFFFFFFFF as its data size, so the
//! bytes that are there are played.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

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

/// One WAV on its way to a device: read at the device's rate as it is asked for, so a long piece is never unpacked whole.
struct Source {
    wav: Wav,
    /// Where the next output frame falls in the file, in frames, and how far each one moves.
    at: f64,
    step: f64,
}

impl Source {
    fn new(wav: Wav, device_rate: u32) -> Source {
        let step = f64::from(wav.sample_rate) / f64::from(device_rate.max(1));
        Source { wav, at: 0.0, step }
    }

    /// One frame of the file as mono between -1 and 1.
    fn mono(&self, frame: usize) -> Option<f32> {
        let channels = usize::from(self.wav.channels);
        let samples = self.wav.samples.get(frame * channels..(frame + 1) * channels)?;
        Some(samples.iter().map(|sample| f32::from(*sample) / 32768.0).sum::<f32>() / channels as f32)
    }

    /// Fill a device buffer, the same sound in every channel and silence past the end; `true` once the file is played out.
    fn fill<T: Sample + cpal::FromSample<f32>>(&mut self, buffer: &mut [T], channels: usize) -> bool {
        let mut ended = false;
        for frame in buffer.chunks_mut(channels) {
            let index = self.at as usize;
            let value = self.mono(index).map(|here| here + (self.mono(index + 1).unwrap_or(here) - here) * self.at.fract() as f32);
            ended |= value.is_none();
            frame.fill(T::from_sample(value.unwrap_or(0.0)));
            self.at += self.step;
        }
        ended
    }
}

/// A piece being played. Its device is opened, fed and closed on its own thread, which never makes the window wait.
pub struct Player {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Result<(), PlayError>>>,
}

impl Player {
    pub fn start(bytes: Vec<u8>) -> Player { Player::on_thread(move |stop| play(parse_wav(&bytes)?, stop)) }

    /// A silent player for tests: as long as its WAV, with no device.
    pub fn fake(bytes: Vec<u8>) -> Player {
        Player::on_thread(move |stop| {
            let until = Instant::now() + Duration::from_millis(parse_wav(&bytes)?.duration_ms());
            while Instant::now() < until && !stop.load(Ordering::Relaxed) { std::thread::sleep(TICK); }
            Ok(())
        })
    }

    fn on_thread(work: impl FnOnce(&Arc<AtomicBool>) -> Result<(), PlayError> + Send + 'static) -> Player {
        let stop = Arc::new(AtomicBool::new(false));
        let seen = stop.clone();
        Player { stop, thread: Some(std::thread::spawn(move || work(&seen))) }
    }

    /// `None` while it plays, then how it ended.
    pub fn ended(&mut self) -> Option<Result<(), PlayError>> {
        if self.thread.as_ref().is_some_and(|thread| !thread.is_finished()) { return None; }
        Some(self.thread.take().map_or(Ok(()), |thread| thread.join().unwrap_or_else(|_| Err(PlayError::Failed("the player stopped".into())))))
    }
}

impl Drop for Player {
    /// The device's next buffer is silent, and the thread closes it.
    fn drop(&mut self) { self.stop.store(true, Ordering::Relaxed); }
}

const TICK: Duration = Duration::from_millis(10);
/// How long a device may still be sounding the last buffer it was given.
const DRAIN: Duration = Duration::from_millis(200);

fn play(wav: Wav, stop: &Arc<AtomicBool>) -> Result<(), PlayError> {
    let failed = |error: cpal::Error| PlayError::Failed(error.to_string());
    let device = cpal::default_host().default_output_device().ok_or(PlayError::NoDevice)?;
    let supported = device.default_output_config().map_err(failed)?;
    let (config, format, channels) = (supported.config(), supported.sample_format(), usize::from(supported.channels().max(1)));
    let mut source = Source::new(wav, config.sample_rate);
    let played = Arc::new(AtomicBool::new(false));
    let broken = Arc::new(Mutex::new(None));
    let (silent, done, fault) = (stop.clone(), played.clone(), broken.clone());
    let callback = move |data: &mut cpal::Data, _: &cpal::OutputCallbackInfo| {
        if silent.load(Ordering::Relaxed) { source.at = f64::MAX; }
        macro_rules! fill { ($($name:ident $sample:ty),*) => { match format {
            $(SampleFormat::$name => data.as_slice_mut::<$sample>().is_none_or(|buffer| source.fill(buffer, channels)),)*
            _ => true,
        } } }
        if fill!(F32 f32, F64 f64, I8 i8, I16 i16, I32 i32, I64 i64, U8 u8, U16 u16, U32 u32, U64 u64) { done.store(true, Ordering::Relaxed); }
    };
    // An underrun or a rerouted device plays on; only a lost stream ends the reading.
    let on_error = move |error: cpal::Error| {
        use cpal::ErrorKind::{DeviceNotAvailable, HostUnavailable, StreamInvalidated};
        if matches!(error.kind(), DeviceNotAvailable | HostUnavailable | StreamInvalidated) { *fault.lock().unwrap_or_else(|e| e.into_inner()) = Some(error.to_string()); }
    };
    let stream = device.build_output_stream_raw(config, format, callback, on_error, None).map_err(failed)?;
    stream.play().map_err(failed)?;
    let mut drained = None;
    while !stop.load(Ordering::Relaxed) && drained.is_none_or(|until| Instant::now() < until) {
        if let Some(reason) = broken.lock().unwrap_or_else(|e| e.into_inner()).take() { return Err(PlayError::Failed(reason)); }
        if drained.is_none() && played.load(Ordering::Relaxed) { drained = Some(Instant::now() + DRAIN); }
        std::thread::sleep(TICK);
    }
    Ok(())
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
    fn a_source_follows_the_device_rate_and_says_when_it_is_played_out() {
        let stereo = Wav { sample_rate: 4, channels: 2, samples: vec![100, 300, -100, -300] };
        let mut source = Source::new(stereo, 8);
        let mut buffer = [0.0f32; 6];
        assert!(!source.fill(&mut buffer, 2), "two frames at half the rate are four");
        assert_eq!(buffer.map(|value| (value * 32768.0).round() as i32), [200, 200, 0, 0, -200, -200]);
        assert!(source.fill(&mut buffer, 2));
        assert_eq!(buffer[2..], [0.0; 4], "silence past the end");
        source.at = f64::MAX;
        assert!(source.fill(&mut [0i16; 4], 1), "a stopped source is played out");
    }

    #[test]
    fn a_player_ends_with_its_wav_or_says_why_it_could_not_play() {
        let wait = |mut player: Player| loop {
            if let Some(ended) = player.ended() { break ended; }
            std::thread::sleep(Duration::from_millis(1));
        };
        let started = Instant::now();
        assert_eq!(wait(Player::fake(wav_bytes(1_000, 1, 16, 1, &[0; 30]))), Ok(()));
        assert!(started.elapsed() >= Duration::from_millis(30));
        assert!(matches!(wait(Player::start(b"not a wav".to_vec())), Err(PlayError::BadWav(_))));
    }
}
