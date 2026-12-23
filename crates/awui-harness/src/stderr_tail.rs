//! One child's stderr, kept to its tail, as the reason it died (`src/server/harness/child-process.ts`,
//! `StderrTail` and `stderrReason`).
//!
//! Harnesses print their refusals and tracebacks there and leave stdout at the protocol, so it is the only
//! place a reason appears. It is always piped: an inherited stderr put every child's warnings in the
//! server's own log with nothing saying whose they were, and a discarded one left "stopped unexpectedly"
//! with no why.

use std::io::Read;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Bounded because a chatty harness would otherwise grow it for as long as the chat lives.
const KEPT_BYTES: usize = 8_000;
/// A line longer than this reaches a watcher cut here.
const LINE_BYTES: usize = 4_096;
const REASON_LINES: usize = 3;
const REASON_CHARS: usize = 400;
/// How long an exit waits for the pipe's last bytes. The two pipes close together, but their readers do
/// not finish in that order, and a descendant holding the pipe must not hold the notice.
pub(crate) const GRACE: Duration = Duration::from_millis(500);

#[derive(Default)]
struct Tail { bytes: Vec<u8>, open: bool }

/// The default is a child that has no stderr to read.
#[derive(Clone, Default)]
pub(crate) struct StderrTail(Arc<(Mutex<Tail>, Condvar)>);

impl StderrTail {
    /// Read `stderr` to its end on a thread of its own.
    pub(crate) fn follow(stderr: impl Read + Send + 'static) -> StderrTail { Self::watch(stderr, |_| {}) }

    /// The same, showing each line to `line` as it comes.
    pub(crate) fn watch(mut stderr: impl Read + Send + 'static, mut line: impl FnMut(&str) + Send + 'static) -> StderrTail {
        let tail = StderrTail(Arc::new((Mutex::new(Tail { bytes: Vec::new(), open: true }), Condvar::new())));
        let kept = tail.clone();
        std::thread::spawn(move || {
            let mut chunk = [0u8; 4096];
            let mut current = Vec::new();
            loop {
                let read = match stderr.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(read) => read,
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                };
                if let Ok(mut held) = kept.0.0.lock() {
                    held.bytes.extend_from_slice(&chunk[..read]);
                    let over = held.bytes.len().saturating_sub(KEPT_BYTES);
                    held.bytes.drain(..over);
                }
                for &byte in &chunk[..read] {
                    if byte == b'\n' { line(&String::from_utf8_lossy(&current)); current.clear(); }
                    else if current.len() < LINE_BYTES { current.push(byte); }
                }
            }
            if !current.is_empty() { line(&String::from_utf8_lossy(&current)); }
            if let Ok(mut held) = kept.0.0.lock() { held.open = false; }
            kept.0.1.notify_all();
        });
        tail
    }

    /// What the child said last, or None when it said nothing. Waits up to `grace` for the pipe to close.
    pub(crate) fn reason(&self, grace: Duration) -> Option<String> {
        let (lock, closed) = &*self.0;
        let (held, _) = closed.wait_timeout_while(lock.lock().ok()?, grace, |held| held.open).ok()?;
        stderr_reason(&String::from_utf8_lossy(&held.bytes))
    }
}

/// The last few non-empty lines as one, a spinner's colour codes taken out, bounded.
fn stderr_reason(text: &str) -> Option<String> {
    let plain = without_escapes(text);
    let lines = plain.lines().map(str::trim).filter(|line| !line.is_empty()).collect::<Vec<_>>();
    let last = lines[lines.len().saturating_sub(REASON_LINES)..].join(" ");
    (!last.is_empty()).then(|| last.chars().take(REASON_CHARS).collect())
}

fn without_escapes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("\u{1b}[") {
        out.push_str(&rest[..at]);
        let code = &rest[at + 2..];
        let end = code.find(|ch: char| !(ch.is_ascii_digit() || ch == ';' || ch == '?')).unwrap_or(code.len());
        // Only a whole sequence is taken out: its last byte is a letter.
        rest = if code[end..].starts_with(|ch: char| ch.is_ascii_alphabetic()) { &code[end + 1..] } else { out.push_str("\u{1b}["); code };
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reason_is_the_last_lines_without_colour_and_bounded() {
        assert_eq!(stderr_reason("one\n\ntwo\n\u{1b}[31mthree\u{1b}[0m\n  four  \n").as_deref(), Some("two three four"));
        assert_eq!(stderr_reason(" \n\n"), None);
        assert_eq!(stderr_reason(&"é".repeat(900)).unwrap().chars().count(), REASON_CHARS);
    }

    #[test]
    fn only_the_tail_of_a_chatty_child_is_kept() {
        let mut said = "é".repeat(KEPT_BYTES).into_bytes();
        said.extend_from_slice(b"\nthe end\n");
        let tail = StderrTail::follow(std::io::Cursor::new(said));
        assert!(tail.reason(Duration::from_secs(5)).unwrap().ends_with("the end") || tail.0.0.lock().unwrap().bytes.ends_with(b"the end\n"));
        assert_eq!(tail.0.0.lock().unwrap().bytes.len(), KEPT_BYTES);
    }

    #[test]
    fn a_watcher_sees_every_line() {
        let (said, heard) = std::sync::mpsc::channel();
        let tail = StderrTail::watch(std::io::Cursor::new(b"first\nlast".to_vec()), move |line| said.send(line.to_string()).unwrap());
        assert_eq!(tail.reason(Duration::from_secs(5)).as_deref(), Some("first last"));
        assert_eq!(heard.iter().collect::<Vec<_>>(), ["first", "last"]);
    }
}
