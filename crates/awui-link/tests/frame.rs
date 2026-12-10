//! Framing boundaries are exercised as byte streams, including cancellation between the prefix and body.

use awui_link::{frame::{FrameError, FrameReader, write_frame}, protocol::MAX_FRAME_BYTES};
use serde_json::{Value, json};
use std::{io, time::Duration};
use tokio::io::{AsyncRead, AsyncWriteExt, DuplexStream};

const TIME: Duration = Duration::from_secs(1);
const CAP: usize = MAX_FRAME_BYTES;

fn framed(body: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(body.len() + 4);
    bytes.extend_from_slice(&u32::try_from(body.len()).expect("fixture fits u32").to_be_bytes());
    bytes.extend_from_slice(body);
    bytes
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn split_reads_and_coalesced_frames_keep_their_boundaries() {
    let (mut writer, reader) = tokio::io::duplex(64);
    let mut decoder = FrameReader::new(reader);
    let first = json!({"one":1});
    let second = json!({"two":2});
    let expected = vec![serde_json::to_vec(&first).unwrap(), serde_json::to_vec(&second).unwrap()];
    let batches = [3, 1, 2, usize::MAX];
    tokio::spawn(async move {
        for body in expected {
            let encoded = framed(&body);
            let mut offset = 0;
            for batch in batches {
                let count = batch.min(encoded.len() - offset);
                writer.write_all(&encoded[offset..offset + count]).await.unwrap();
                offset += count;
                if offset == encoded.len() { break; }
            }
        }
    });
    assert_eq!(decoder.read::<Value>(TIME).await.unwrap(), first);
    assert_eq!(decoder.read::<Value>(TIME).await.unwrap(), second);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn empty_payload_is_distinct_from_a_truncated_prefix() {
    let empty = 0_u32.to_be_bytes();
    let mut reader = FrameReader::new(&empty[..]);
    assert!(matches!(reader.read::<Value>(TIME).await, Err(FrameError::Json(_))));
    let mut reader = FrameReader::new(&[0, 0][..]);
    assert!(matches!(read_err(&mut reader).await, FrameError::Io(error) if error.kind() == io::ErrorKind::UnexpectedEof));
    let truncated = framed(br#"{"partial":true}"#);
    let mut reader = FrameReader::new(&truncated[..8]);
    assert!(matches!(read_err(&mut reader).await, FrameError::Io(error) if error.kind() == io::ErrorKind::UnexpectedEof));
    let mut reader = FrameReader::new(&[][..]);
    assert!(matches!(read_err(&mut reader).await, FrameError::Io(error) if error.kind() == io::ErrorKind::UnexpectedEof));
}

async fn read_err(reader: &mut FrameReader<impl AsyncRead + Unpin>) -> FrameError {
    reader.read::<Value>(TIME).await.expect_err("fixture is an invalid or incomplete frame")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn exact_cap_passes_and_one_more_byte_refuses_the_stream() {
    let body = vec![b' '; CAP];
    let maximum = framed(&body);
    let mut reader = FrameReader::new(&maximum[..]);
    assert_eq!(reader.read_bytes(TIME).await.unwrap(), body);
    let oversized = (CAP as u32 + 1).to_be_bytes();
    let mut reader = FrameReader::new(&oversized[..]);
    assert!(matches!(read_err(&mut reader).await, FrameError::TooLarge { length } if length == CAP + 1));
    assert_eq!(FrameError::TooLarge { length: CAP + 1 }.to_string(), "frame length 1048577 exceeds the 1048576-byte cap: close the connection");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn invalid_utf8_and_invalid_json_are_decoding_failures() {
    let invalid_utf8 = framed(&[0xff, 0xfe, 0xfd]);
    let mut reader = FrameReader::new(&invalid_utf8[..]);
    assert!(matches!(read_err(&mut reader).await, FrameError::Json(error) if error.is_syntax()));
    let invalid_json = framed(b"{not-json}");
    let mut reader = FrameReader::new(&invalid_json[..]);
    assert!(matches!(read_err(&mut reader).await, FrameError::Json(error) if error.is_syntax()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn writes_prefix_big_endian_and_refuses_an_oversized_body() {
    let mut bytes = Vec::new();
    write_frame(&mut bytes, &json!({"t":"ping"}), TIME).await.unwrap();
    assert_eq!(bytes[..4], 12_u32.to_be_bytes());
    assert_eq!(&bytes[4..], br#"{"t":"ping"}"#);
    let oversized = "x".repeat(MAX_FRAME_BYTES + 1);
    assert!(matches!(write_frame(&mut bytes, &oversized, TIME).await, Err(FrameError::TooLarge { .. })));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancellation_keeps_consumed_prefix_and_body_for_the_next_read() {
    let (mut writer, reader) = tokio::io::duplex(128);
    let mut reader = FrameReader::new(reader);
    writer.write_all(&framed(br#"{"t":"ping"}"#)[..6]).await.unwrap();
    tokio::select! {
        // Yielding first guarantees that the read has consumed the available prefix before
        // this future is dropped, unlike a timeout which could expire before its first poll.
        biased;
        _ = tokio::task::yield_now() => {}
        _ = reader.read::<Value>(TIME) => panic!("the incomplete body cannot finish"),
    }
    assert_eq!(reader.buffered_bytes(), 6);
    writer.write_all(&framed(br#"{"t":"ping"}"#)[6..]).await.unwrap();
    assert_eq!(reader.read::<Value>(TIME).await.unwrap(), json!({"t":"ping"}));
}

#[tokio::test]
async fn deadlines_are_parameters_for_both_sides() {
    let (_writer, reader) = tokio::io::duplex(64);
    let mut reader = FrameReader::new(reader);
    assert!(matches!(reader.read::<Value>(Duration::ZERO).await, Err(FrameError::ReadTimeout { .. })));
    let (mut writer, _reader) = tokio::io::duplex(1);
    assert!(matches!(write_frame(&mut writer, &json!({"data":"blocked"}), Duration::ZERO).await, Err(FrameError::WriteTimeout { .. })));
}

#[tokio::test]
async fn codec_works_over_a_generic_non_network_stream() {
    let (mut writer, reader) = tokio::io::duplex(64);
    let mut reader = accepts_async_stream(FrameReader::new(reader));
    write_frame(&mut writer, &json!({"t":"ping"}), TIME).await.unwrap();
    assert_eq!(reader.read::<Value>(TIME).await.unwrap(), json!({"t":"ping"}));
}

fn accepts_async_stream(reader: FrameReader<DuplexStream>) -> FrameReader<DuplexStream> { reader }
