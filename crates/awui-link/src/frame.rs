//! One `u32` big-endian length prefix followed by a UTF-8 JSON value.
//! The reader owns partial input, so cancelling a read never discards a prefix or body.

use std::{io, time::Duration};

use serde::{Serialize, de::DeserializeOwned};
use thiserror::Error;
use tokio::{io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt}, time::Instant};

use crate::protocol::MAX_FRAME_BYTES;

/// Why a link frame cannot be completed; malformed wire input must not become a panic.
#[derive(Debug, Error)]
pub enum FrameError {
    /// Oversized input means the two ends no longer agree on framing; they cannot continue on this stream.
    #[error("frame length {length} exceeds the {MAX_FRAME_BYTES}-byte cap: close the connection")]
    TooLarge { length: usize },
    #[error("frame read deadline elapsed")]
    ReadTimeout {
        #[source]
        source: tokio::time::error::Elapsed,
    },
    #[error("frame write deadline elapsed")]
    WriteTimeout {
        #[source]
        source: tokio::time::error::Elapsed,
    },
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

/// A cancellation-safe reader for one stream of length-prefixed JSON frames.
/// Retain this value between reads: its buffer is the checkpoint that makes retrying after cancellation safe.
pub struct FrameReader<R> {
    reader: R,
    pending: Vec<u8>,
}

impl<R: AsyncRead + Unpin> FrameReader<R> {
    pub fn new(reader: R) -> Self {
        Self { reader, pending: Vec::new() }
    }

    /// Returns the underlying stream for callers that own its lifecycle.
    pub fn into_inner(self) -> R {
        self.reader
    }

    /// Borrows the underlying stream without consuming its buffered frame state.
    pub fn get_mut(&mut self) -> &mut R {
        &mut self.reader
    }

    /// Returns the number of bytes reserved for the next, not-yet-complete frame.
    pub fn buffered_bytes(&self) -> usize {
        self.pending.len()
    }

    /// Reads and decodes one JSON value within `deadline`.
    /// Cancellation leaves partial input in this reader; calling again resumes the same frame.
    /// Close the underlying stream after a framing or I/O error instead of attempting recovery.
    pub async fn read<T: DeserializeOwned>(&mut self, deadline: Duration) -> Result<T, FrameError> {
        let body = self.read_bytes(deadline).await?;
        serde_json::from_slice(&body).map_err(FrameError::from)
    }

    /// Reads one bounded JSON payload, allowing an envelope to be decoded by the RPC layer.
    pub async fn read_bytes(&mut self, deadline: Duration) -> Result<Vec<u8>, FrameError> {
        let deadline_at = Instant::now() + deadline;
        loop {
            if let Some(body) = self.take_frame()? {
                return Ok(body);
            }
            // A single read() consumes no bytes when dropped. The owned pending buffer, rather
            // than read_exact's future-local body, is what survives select! and timeout.
            let mut chunk = [0_u8; 16 * 1024];
            let count = tokio::time::timeout_at(deadline_at, self.reader.read(&mut chunk)).await.map_err(|source| FrameError::ReadTimeout { source })??;
            if count == 0 {
                if self.pending.is_empty() {
                    return Err(FrameError::Io(io::Error::new(io::ErrorKind::UnexpectedEof, "connection closed before the next frame")));
                }
                return Err(FrameError::Io(io::Error::new(io::ErrorKind::UnexpectedEof, "connection closed during a frame")));
            }
            self.pending.extend_from_slice(&chunk[..count]);
        }
    }

    fn take_frame(&mut self) -> Result<Option<Vec<u8>>, FrameError> {
        if self.pending.len() < 4 {
            return Ok(None);
        }
        // Length >= 4 is proven above, so slicing cannot turn attacker input into a panic.
        let prefix: [u8; 4] = [self.pending[0], self.pending[1], self.pending[2], self.pending[3]];
        let length = u32::from_be_bytes(prefix) as usize;
        // Reject the prefix here, before an attacker-selected length can reserve memory.
        if length > MAX_FRAME_BYTES {
            return Err(FrameError::TooLarge { length });
        }
        if self.pending.len() < length + 4 {
            return Ok(None);
        }
        let body = self.pending[4..length + 4].to_vec();
        self.pending.drain(..length + 4);
        Ok(Some(body))
    }
}

/// Encodes and writes one serializable JSON value within `deadline`.
///
/// # Errors
/// Returns a variant of [`FrameError`] for JSON encoding, I/O, the cap, or the deadline.
/// Cancelled writes and write timeouts require the caller to close the stream: Tokio cannot roll back a partial write.
pub async fn write_frame<W, T>(writer: &mut W, value: &T, deadline: Duration) -> Result<(), FrameError>
where
    W: AsyncWrite + Unpin,
    T: Serialize + ?Sized,
{
    let body = serde_json::to_vec(value)?;
    if body.len() > MAX_FRAME_BYTES {
        return Err(FrameError::TooLarge { length: body.len() });
    }
    let length = u32::try_from(body.len()).map_err(|_| FrameError::TooLarge { length: body.len() })?;
    tokio::time::timeout(deadline, async {
        writer.write_u32(length).await?;
        writer.write_all(&body).await?;
        writer.flush().await
    }).await.map_err(|source| FrameError::WriteTimeout { source })??;
    Ok(())
}
