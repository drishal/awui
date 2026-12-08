//! Incremental SSE frames, bounded per frame, independent of transport chunk boundaries.
//! A transport calls push for data and next for events; partial frame bytes are never evaluated.
use crate::http::ApiError;
use std::collections::VecDeque;

pub const MAX_FRAME_BYTES: usize = 4 * 1024 * 1024;

/// One complete size-bounded SSE message. Data lines join with a newline per SSE.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseFrame {
    pub id: Option<String>,
    pub event: String,
    pub data: String,
    pub retry_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseOutcome { Frame(SseFrame), None }

#[derive(Debug, Default)]
pub struct FrameParser {
    buffered: Vec<u8>,
    ready: VecDeque<SseFrame>,
    scanned: usize,
    limit: usize,
}

impl FrameParser {
    pub fn new() -> Self { Self::with_limit(MAX_FRAME_BYTES) }

    pub fn with_limit(limit: usize) -> Self { Self { buffered: Vec::new(), ready: VecDeque::new(), scanned: 0, limit } }

    pub fn bytes_remaining(&self) -> usize { self.limit.saturating_add(1).saturating_sub(self.buffered.len()) }

    pub fn buffered_len(&self) -> usize { self.buffered.len() }

    pub fn is_empty(&self) -> bool { self.buffered.is_empty() }

    /// Extract complete prefix frames, then reject an unfinished over-cap tail. An incomplete
    /// frame is never read as a complete one, and a valid prefix survives a later error.
    pub fn push(&mut self, bytes: &[u8]) -> Result<(), ApiError> {
        let remaining = self.limit.saturating_add(1).saturating_sub(self.buffered.len());
        self.buffered.extend_from_slice(&bytes[..bytes.len().min(remaining)]);
        // Drain every complete frame, rescanning only the unscanned tail (a delimiter may straddle the
        // previous chunk by up to three bytes). After a drain the buffer starts at a frame boundary, so
        // the scan restarts from zero.
        loop {
            let prefix = self.scanned.saturating_sub(3);
            let Some(length) = frame_end(&self.buffered[prefix..]).map(|length| prefix + length) else {
                self.scanned = self.buffered.len();
                break;
            };
            if length > self.limit {
                self.buffered.clear();
                self.scanned = 0;
                return Err(ApiError::Decode(format!("SSE frame exceeds 4 MiB ({} bytes)", self.limit)));
            }
            let frame = self.buffered.drain(..length).collect::<Vec<_>>();
            self.scanned = 0;
            self.ready.push_back(parse_frame(&frame)?);
        }
        if self.buffered.len() > self.limit {
            self.buffered.clear();
            self.scanned = 0;
            return Err(ApiError::Decode(format!("SSE frame exceeds 4 MiB ({} bytes)", self.limit)));
        }
        Ok(())
    }

    pub fn next(&mut self) -> Result<ParseOutcome, ApiError> {
        self.push(&[])?;
        Ok(self.ready.pop_front().map_or(ParseOutcome::None, ParseOutcome::Frame))
    }

    /// A partial final frame is not valid JSON, even if its bytes happen to contain a delimiter.
    pub fn finish(&mut self) -> Result<ParseOutcome, ApiError> {
        match self.next()? {
            ParseOutcome::Frame(frame) => Ok(ParseOutcome::Frame(frame)),
            ParseOutcome::None if self.buffered.is_empty() => Ok(ParseOutcome::None),
            ParseOutcome::None => {
                self.buffered.clear();
                self.scanned = 0;
                Err(ApiError::Decode("SSE frame ended before its blank line".into()))
            }
        }
    }

    pub fn reset(&mut self) {
        self.buffered.clear();
        self.scanned = 0;
        self.ready.clear();
    }
}

/// Locate an actual empty SSE line, allowing CRLF and LF, and chunk splits in either.
/// CRLF takes precedence if it contains the second LF of a shorter LF+LF match.
fn frame_end(bytes: &[u8]) -> Option<usize> {
    let lf = bytes.windows(2).position(|pair| pair == b"\n\n").map(|at| (at, 2));
    let crlf = bytes.windows(4).position(|window| window == b"\r\n\r\n").map(|at| (at, 4));
    match (lf, crlf) {
        (Some(a), Some(b)) if a.0 < b.0 => Some(a.0 + a.1),
        (_, Some(b)) => Some(b.0 + b.1),
        (Some(a), None) => Some(a.0 + a.1),
        (None, None) => None,
    }
}

fn parse_frame(bytes: &[u8]) -> Result<SseFrame, ApiError> {
    let text = std::str::from_utf8(bytes).map_err(|error| ApiError::Decode(format!("SSE is not UTF-8: {error}")))?;
    let mut id = None;
    let mut event = String::from("message");
    let mut data = Vec::new();
    let mut retry_ms = None;
    for line in text.split('\n').flat_map(|line| line.split('\r')) {
        if line.starts_with(':') { continue; }
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "id" if !value.contains('\0') => id = Some(value.to_string()),
            "event" => event = value.to_string(),
            "data" => data.push(value),
            "retry" => retry_ms = value.parse().ok(),
            _ => {}
        }
    }
    Ok(SseFrame { id, event, data: data.join("\n"), retry_ms })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drain(parser: &mut FrameParser) -> Result<Vec<SseFrame>, ApiError> {
        let mut frames = Vec::new();
        loop {
            match parser.next()? {
                ParseOutcome::Frame(frame) => frames.push(frame),
                ParseOutcome::None => return Ok(frames),
            }
        }
    }

    #[test]
    fn arbitrary_chunk_splits_preserve_all_frames() {
        let wire = b": keepalive\r\nretry: 2000\r\n\r\nid: 7\nevent: chat\ndata: {\"text\":\"h\ndata: ello\"}\n\nid: 8\nevent: heartbeat\ndata:\n\n";
        for size in [1, 2, 3, 4, 5, 7, 11, 31, 127, wire.len()] {
            let mut parser = FrameParser::new();
            let mut frames = Vec::new();
            for chunk in wire.chunks(size) {
                parser.push(chunk).unwrap();
                frames.extend(drain(&mut parser).unwrap());
            }
            assert_eq!(frames.len(), 3, "chunk size {size}: {frames:?}");
            assert_eq!(frames[0].retry_ms, Some(2000));
            assert_eq!(frames[1].id.as_deref(), Some("7"));
            assert_eq!(frames[1].event, "chat");
            assert_eq!(frames[1].data, "{\"text\":\"h\nello\"}");
            assert_eq!(frames[2].id.as_deref(), Some("8"));
            assert_eq!(frames[2].event, "heartbeat");
            assert!(parser.is_empty());
        }
    }

    #[test]
    fn prefix_frame_survives_unfinished_over_cap_error() {
        let mut parser = FrameParser::with_limit(64);
        parser.push(b"data: first\n\n").unwrap();
        assert!(matches!(parser.next().unwrap(), ParseOutcome::Frame(_)));
        assert!(parser.push(&vec![b'x'; 65]).is_err());
        assert_eq!(parser.next().unwrap(), ParseOutcome::None);
    }

    #[test]
    fn multiline_data_id_and_comments_preserve_their_sse_meaning() {
        let mut parser = FrameParser::new();
        parser.push(b"id: 42\r\nevent: chat\r\ndata: {\"type\":\"title\",\r\ndata: \"title\":\"Hi\"}\r\n\r\n").unwrap();
        let frame = drain(&mut parser).unwrap().remove(0);
        assert_eq!(frame.id.as_deref(), Some("42"));
        assert_eq!(frame.data, "{\"type\":\"title\",\n\"title\":\"Hi\"}");
    }

    #[test]
    fn incomplete_frame_is_rejected_and_reset_clears_connection_state() {
        let mut parser = FrameParser::new();
        parser.push(b"id: 999\nevent: chat\ndata: unfinished").unwrap();
        assert!(parser.finish().is_err());
        parser.push(b"event: heartbeat\ndata:\n\n").unwrap();
        assert!(parser.finish().is_ok());
        parser.reset();
        assert!(parser.is_empty());
    }

    #[test]
    fn capped_push_fails_before_the_connection_is_read_to_eof() {
        let mut parser = FrameParser::new();
        assert!(parser.push(&vec![b'x'; MAX_FRAME_BYTES + 1]).is_err());
    }
}
