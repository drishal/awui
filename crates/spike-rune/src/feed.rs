//! The demo's synthetic content and its streaming clock: a 300-row inbox and a transcript that
//! grows at about 40 tokens a second, one new turn every six seconds, capped at 200 messages.
//!
//! Nothing here draws. The view reads these values, and `poll` advances them, so the streaming
//! speed and the caps are testable without a window.

use std::fmt::Write as _;

/// One inbox row's status: only `Working` rows pulse (three of them, as in awui's sidebar).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowState {
    Working,
    Asking,
    Done,
    Idle,
}

/// One row of the left inbox.
#[derive(Clone, Debug)]
pub struct Row {
    pub title: String,
    pub subtitle: String,
    pub time: String,
    pub state: RowState,
    /// The harness that owns the session, short as a sidebar mark.
    pub harness: &'static str,
}

const HARNESSES: [&str; 5] = ["pi", "omp", "claude", "codex", "opencode"];
const SUBJECTS: [&str; 12] = [
    "sidebar filter", "composer glass", "effort slider", "turn reducer", "SSE replay",
    "checkpoint undo", "PR tour", "terminal replay", "guest links", "routines timer",
    "board rooms", "theme library",
];
const VERBS: [&str; 8] = [
    "Add", "Fix", "Split", "Tighten", "Measure", "Restyle", "Rethink", "Ship",
];
const NOUNS: [&str; 8] = [
    "the header row", "an empty state", "the sticky prompt", "a diff fold",
    "the context ring", "the review pane", "a queued prompt", "the approval card",
];
const AGE: [&str; 10] = ["now", "2m", "9m", "24m", "1h", "3h", "yesterday", "2d", "5d", "1w"];

/// A cheap deterministic hash, so row 137 reads the same on every launch and every machine.
fn mix(mut x: u32) -> u32 {
    x = x.wrapping_mul(0x9E37_79B9);
    x ^= x >> 15;
    x = x.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 13;
    x
}

/// The demo inbox: 300 rows, three of them working (and pulsing).
pub fn inbox(count: usize) -> Vec<Row> {
    (0..count)
        .map(|i| {
            let i = i as u32;
            let h = mix(i + 1);
            let harness = HARNESSES[(h % 5) as usize];
            let subject = SUBJECTS[((h >> 3) % 12) as usize];
            let verb = VERBS[((h >> 7) % 8) as usize];
            let noun = NOUNS[((h >> 11) % 8) as usize];
            let state = match i {
                2 | 9 | 21 => RowState::Working,
                5 => RowState::Asking,
                _ if (h >> 17) % 3 == 0 => RowState::Done,
                _ => RowState::Idle,
            };
            Row {
                title: format!("{verb} {noun}"),
                subtitle: subject.to_string(),
                time: AGE[((h >> 19) % 10) as usize].to_string(),
                state,
                harness,
            }
        })
        .collect()
}

/// One handwritten diff line, coloured by [`DiffKind`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffKind {
    Add,
    Remove,
    Context,
    Hunk,
}

/// A line of the small diff block the transcript shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffKind,
    pub text: &'static str,
}

/// The diff a tool card returns: the composer's blur gate, one line removed and two added.
pub fn demo_diff() -> Vec<DiffLine> {
    use DiffKind::{Add, Context, Hunk, Remove};
    vec![
        DiffLine { kind: Hunk, text: "@@ -12,7 +12,8 @@ fn live(&self) -> bool" },
        DiffLine { kind: Context, text: "    let moving = self.streaming || self.scrolling;" },
        DiffLine { kind: Remove, text: "    moving" },
        DiffLine { kind: Add, text: "    let settle = self.since_scroll < SETTLE_MS;" },
        DiffLine { kind: Add, text: "    moving || settle" },
        DiffLine { kind: Context, text: "}" },
    ]
}

/// One piece of a message. The streamed answer is Markdown; a settled answer may also carry the
/// tool result's diff.
#[derive(Clone, Debug)]
pub enum Part {
    Markdown(String),
    Diff(Vec<DiffLine>),
}

/// One message in the transcript.
#[derive(Clone, Debug)]
pub struct Message {
    pub user: bool,
    pub parts: Vec<Part>,
}

impl Message {
    pub fn assistant(text: &str) -> Message {
        Message { user: false, parts: vec![Part::Markdown(text.to_string())] }
    }

    pub fn prompt(text: &str) -> Message {
        Message { user: true, parts: vec![Part::Markdown(text.to_string())] }
    }

    /// The Markdown part a running answer appends its tokens to, adding one at the tail if the
    /// message ended in a tool result.
    pub fn tail_markdown(&mut self) -> &mut String {
        if !matches!(self.parts.last(), Some(Part::Markdown(_))) {
            self.parts.push(Part::Markdown(String::new()));
        }
        match self.parts.last_mut() {
            Some(Part::Markdown(s)) => s,
            _ => unreachable!("just pushed a Markdown part"),
        }
    }
}

const ANSWER_A: &str = "\
## The blur gate is the interesting part

The composer keeps a 12 px backdrop blur over the moving transcript, and it **drops the blur** while anything streams or scrolls. Three things matter:

- the gate is a *live* read of two booleans, so it never re-renders the draft;
- the restore is a 600 ms settle timer, not a spring;
- a card that collapses mid-flight keeps its measured height until the fold lands.

Inline `code` stays sharp, because the filter applies to the layer and not the glyphs.

```rust
fn live(&self) -> bool {
    let moving = self.streaming || self.scrolling;
    let settle = self.since_scroll < SETTLE_MS;
    moving || settle
}
```

If the kit cannot blur, the solid tier is the honest fallback: same tint, no filter, and a small `no blur` tag in the corner.";

const ANSWER_B: &str = "\
Two findings from the replay:

1. `Last-Event-ID` resumes from the last *sent* event, not the last one the page painted, so a reconnect can replay a chunk the page already folded. The reducer is idempotent, so it lands once.
2. A run is finished only when the harness says it settled. A message end is not the end: pi sends `agent_settled` after the last tool result, and omp sends `session_settled`.

- [x] keep the event log bounded
- [ ] drop the replay buffer on `exit`
- [ ] measure the 144 Hz case on the box

The 40 token/s pace above is synthetic; the real stream arrives in bursts of up to 8 KB per event.";

const PROMPT_A: &str = "The composer's blur keeps flickering while a run streams. Can you gate it the way backdrop-live does?";
const PROMPT_B: &str = "Walk the SSE reconnect path and check for double-folded events.";

/// The seeded transcript: two turns, so the first screen already shows prose, a list, a fenced
/// Rust block with syntax colours and a tool card's diff.
pub fn seed_transcript() -> Vec<Message> {
    vec![
        Message::prompt(PROMPT_A),
        Message {
            user: false,
            parts: vec![
                Part::Markdown(ANSWER_A.to_string()),
                Part::Diff(demo_diff()),
            ],
        },
    ]
}

/// The turns the streamer cycles through: a prompt and the answer that follows it.
pub fn next_turn(turn: usize) -> (Message, Message) {
    match turn % 2 {
        0 => (Message::prompt(PROMPT_A), Message::assistant(ANSWER_A)),
        _ => (Message::prompt(PROMPT_B), Message::assistant(ANSWER_B)),
    }
}

/// Tokens a second, as the spec asks (~40).
pub const TOKENS_PER_SECOND: f32 = 40.0;
/// A new turn every six seconds.
pub const TURN_SECONDS: f64 = 6.0;
/// The transcript keeps at most this many messages.
pub const MAX_MESSAGES: usize = 200;

/// Split text into stream-sized chunks: a word and the space that follows it, so the re-joined
/// text is byte-identical to the source and no word arrives in halves.
pub fn chunks(src: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, c) in src.char_indices() {
        if c == ' ' || c == '\n' {
            out.push(src[start..=i].to_string());
            start = i + 1;
        }
    }
    if start < src.len() {
        out.push(src[start..].to_string());
    }
    out
}

/// A running answer: its chunks, how many have landed, and the fractional token accumulator.
#[derive(Clone, Debug)]
pub struct Stream {
    pub chunks: Vec<String>,
    pub next: usize,
    pub acc: f32,
}

impl Stream {
    pub fn new(src: &str) -> Stream {
        Stream { chunks: chunks(src), next: 0, acc: 0.0 }
    }

    /// Land the tokens `dt` seconds buy, appending them to `text`. Returns true when the stream
    /// finished in this step.
    pub fn advance(&mut self, dt: f32, text: &mut String) -> bool {
        self.acc += dt * TOKENS_PER_SECOND;
        while self.acc >= 1.0 && self.next < self.chunks.len() {
            self.acc -= 1.0;
            if let Some(c) = self.chunks.get(self.next) {
                text.push_str(c);
            }
            self.next += 1;
        }
        self.done()
    }

    pub fn done(&self) -> bool {
        self.next >= self.chunks.len()
    }

    /// Land every remaining token at once (a pause, or a shutdown).
    pub fn finish(&mut self, text: &mut String) {
        while let Some(c) = self.chunks.get(self.next) {
            text.push_str(c);
            self.next += 1;
        }
        self.acc = 0.0;
    }
}

/// Push `msg`, dropping the oldest messages past [`MAX_MESSAGES`].
pub fn push_capped(messages: &mut Vec<Message>, msg: Message) {
    messages.push(msg);
    let extra = messages.len().saturating_sub(MAX_MESSAGES);
    if extra > 0 {
        messages.drain(..extra);
    }
}

/// The overlay's copy-pasteable status line, used by `--bench` too.
pub fn bench_line(p50: f64, p95: f64, p99: f64, max: f64, missed: u64, fps: f64) -> String {
    let mut s = String::new();
    let _ = write!(
        s,
        "{{\"frame_ms\":{{\"p50\":{p50:.3},\"p95\":{p95:.3},\"p99\":{p99:.3},\"max\":{max:.3}}},\"missed_frames\":{missed},\"avg_fps\":{fps:.2}}}"
    );
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_inbox_has_three_working_rows_among_three_hundred() {
        let rows = inbox(300);
        assert_eq!(rows.len(), 300);
        let working = rows.iter().filter(|r| r.state == RowState::Working).count();
        assert_eq!(working, 3, "three rows carry the 2.6 s working pulse");
        let asking = rows.iter().filter(|r| r.state == RowState::Asking).count();
        assert_eq!(asking, 1);
        // Deterministic: the same row reads the same twice.
        assert_eq!(rows[137].title, inbox(300)[137].title);
        assert!(!rows[0].title.is_empty() && !rows[0].subtitle.is_empty());
    }

    #[test]
    fn chunks_rejoin_to_the_source_byte_for_byte() {
        for src in [ANSWER_A, ANSWER_B, "one", "two  spaces\nnewline", ""] {
            let joined: String = chunks(src).concat();
            assert_eq!(joined, src);
        }
    }

    #[test]
    fn a_stream_lands_forty_tokens_a_second() {
        let src = "a b c d e f g h i j k l m n o p q r s t u v w x y z a b c d";
        let mut text = String::new();
        let mut st = Stream::new(src);
        assert!(!st.advance(0.5, &mut text), "20 tokens in half a second");
        assert_eq!(text.split_whitespace().count(), 20, "40 tokens a second: {text:?}");
        assert!(st.advance(0.5, &mut text), "and the rest by one second");
        assert_eq!(text, src, "re-joins byte for byte");
    }

    #[test]
    fn a_finished_stream_adds_nothing_more() {
        let mut text = String::new();
        let mut st = Stream::new("only this");
        st.finish(&mut text);
        st.advance(10.0, &mut text);
        assert_eq!(text, "only this");
    }

    #[test]
    fn the_transcript_keeps_at_most_two_hundred_messages() {
        let mut msgs = Vec::new();
        for i in 0..250 {
            push_capped(&mut msgs, Message::assistant(&format!("message {i}")));
        }
        assert_eq!(msgs.len(), MAX_MESSAGES);
        match &msgs[0].parts[0] {
            Part::Markdown(s) => assert_eq!(s, "message 50", "the oldest were dropped"),
            _ => panic!("markdown"),
        }
    }

    #[test]
    fn a_settled_answer_can_grow_more_markdown_after_a_diff() {
        let mut m = Message { user: false, parts: vec![Part::Diff(demo_diff())] };
        m.tail_markdown().push_str("after");
        assert_eq!(m.parts.len(), 2);
    }

    #[test]
    fn the_bench_line_is_json() {
        let line = bench_line(16.6, 18.2, 21.0, 40.0, 3, 59.9);
        assert!(line.starts_with("{\"frame_ms\""));
        assert!(line.contains("\"missed_frames\":3"));
        assert!(line.ends_with('}') && line.matches('{').count() == 2, "balanced: {line}");
        assert!(line.contains("\"avg_fps\":59.90"));
    }
}
