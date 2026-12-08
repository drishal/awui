//! The demo's synthetic content and its streaming clock: a 300-row inbox and a transcript that
//! grows at a word every 25 ms (about 40 tokens a second) and starts its next turn only after
//! the answer has settled plus a pause, capped at 200 messages. [`Player`] is the whole clock, so
//! the cadence, the pause and the cap are testable without a window.
//!
//! Nothing here draws. The view reads these values, and `poll` advances them, so the streaming
//! speed and the caps are testable without a window.

use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};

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
    /// The server's session id, and the chat that is live for it (empty in the invented inbox).
    pub id: String,
    pub live_chat: Option<String>,
    /// The project the session belongs to, for a new chat beside it.
    pub workspace: String,
    /// The harness's own id (`pi`, `claude`), for resuming the session.
    pub harness_id: String,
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
                id: String::new(),
                live_chat: None,
                workspace: String::new(),
                harness_id: String::new(),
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

/// The sidebar's three groups, in the order they are listed: what is live, what finished, what sleeps.
pub const GROUPS: [&str; 3] = ["Needs you", "Today", "Earlier"];

/// Which group a row belongs to: what needs the person first (the inbox rule), then the day's work,
/// then what is older. A running session is still today's work, so it sits in "Today" and says
/// "Working" at its end.
pub fn group_of(row: &Row) -> usize {
    if row.state == RowState::Asking {
        return 0;
    }
    let t = row.time.as_str();
    if t == "now" || t.ends_with('m') || t.ends_with('h') || row.state == RowState::Working {
        1
    } else {
        2
    }
}

/// One item of the sidebar's list: a group's head, or one session by its inbox index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidebarItem {
    GroupHead { group: usize, count: usize },
    Session(usize),
}

/// The sidebar's list: three folded groups over the same 300 rows, so the heads scroll with their
/// sessions and the list stays one virtual list.
pub fn sidebar_items(rows: &[Row], folded: [bool; 3]) -> Vec<SidebarItem> {
    let mut items = Vec::with_capacity(rows.len() + GROUPS.len());
    for group in 0..GROUPS.len() {
        let count = rows.iter().filter(|r| group_of(r) == group).count();
        items.push(SidebarItem::GroupHead { group, count });
        if folded.get(group).copied().unwrap_or(false) {
            continue;
        }
        for (i, r) in rows.iter().enumerate() {
            if group_of(r) == group {
                items.push(SidebarItem::Session(i));
            }
        }
    }
    items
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

/// One message in the transcript. The id stays with the message when the cap drains the front, so
/// a running stream always lands its tokens in its own message and never in a later one.
#[derive(Clone, Debug)]
pub struct Message {
    pub id: u64,
    pub user: bool,
    pub parts: Vec<Part>,
}

/// Ids are unique for the process; the transcript is the only thing that orders them.
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn next_id() -> u64 {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

impl Message {
    pub fn new(user: bool, parts: Vec<Part>) -> Message {
        Message { id: next_id(), user, parts }
    }

    /// A finished answer, used by the transcript's tests.
    #[allow(dead_code)]
    pub fn assistant(text: &str) -> Message {
        Message::new(false, vec![Part::Markdown(text.to_string())])
    }

    /// The message a turn starts with: no text yet, so the stream fills it and nothing is doubled.
    pub fn pending_answer() -> Message {
        Message::new(false, vec![Part::Markdown(String::new())])
    }

    pub fn prompt(text: &str) -> Message {
        Message::new(true, vec![Part::Markdown(text.to_string())])
    }

    /// The Markdown part a settled message still grows, adding one at the tail if the message ended
    /// in a tool result.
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

/// The message `id`, wherever it now sits in the transcript.
pub fn message_mut(messages: &mut [Message], id: u64) -> Option<&mut Message> {
    messages.iter_mut().find(|m| m.id == id)
}

/// The Markdown part of the message `id`: a prompt pushed after a running answer must never take
/// that answer's tokens.
pub fn markdown_mut<'a>(messages: &'a mut [Message], id: u64) -> Option<&'a mut String> {
    message_mut(messages, id).map(Message::tail_markdown)
}

const ANSWER_A: &str = "\
## The blur gate is the interesting part

The composer keeps a 12 px backdrop blur over the moving transcript, and it **drops the blur** while anything streams or scrolls. Three things matter:

- the gate is a *live* read of two booleans, so it never re-renders the draft;
- the restore is a 600 ms settle timer, not a spring;
- a card that collapses mid-flight keeps its measured height until the fold lands.

| Step | Cost | Where |
| --- | --- | --- |
| read the two booleans | 0.02 ms | every frame |
| arm the settle timer | 600 ms | after a scroll |
| restore the blur | 1 frame | no spring |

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
        Message::new(
            false,
            vec![Part::Markdown(ANSWER_A.to_string()), Part::Diff(demo_diff())],
        ),
    ]
}

/// The text of one turn: its prompt and the answer the stream types out.
pub fn turn_source(turn: usize) -> (&'static str, &'static str) {
    if turn % 2 == 0 { (PROMPT_A, ANSWER_A) } else { (PROMPT_B, ANSWER_B) }
}

/// Start one turn: push its prompt, then an EMPTY answer, and return the stream that fills it.
/// The prompt and the answer are separate messages with their own ids, so no token can touch the
/// other's text and the next message can never start where this one stopped.
pub fn start_turn(messages: &mut Vec<Message>, turn: usize) -> Stream {
    let (prompt, answer) = turn_source(turn);
    push_capped(messages, Message::prompt(prompt));
    let pending = Message::pending_answer();
    let target = pending.id;
    push_capped(messages, pending);
    Stream::new(target, turn, answer)
}

/// Tokens a second, as the spec asks (~40).
pub const TOKENS_PER_SECOND: f32 = 40.0;
/// The pause after a settled answer before the next prompt lands. It is a gap, not a cadence: a
/// turn never starts while the previous answer is still streaming.
pub const TURN_GAP_SECONDS: f64 = 2.0;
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

/// A running answer: the message it fills, the turn it belongs to, its chunks, and the fractional
/// token accumulator.
#[derive(Clone, Debug)]
pub struct Stream {
    pub target: u64,
    pub turn: usize,
    pub chunks: Vec<String>,
    pub next: usize,
    pub acc: f32,
}

impl Stream {
    pub fn new(target: u64, turn: usize, src: &str) -> Stream {
        Stream { target, turn, chunks: chunks(src), next: 0, acc: 0.0 }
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
}

/// The demo's whole stream clock. One `tick` per frame lands the tokens that frame bought and
/// starts the next turn only after the previous answer settled plus [`TURN_GAP_SECONDS`]. A paused
/// or idle player moves nothing, so a pause can never dump the rest of an answer and resume
/// continues where it stopped.
#[derive(Clone, Debug)]
pub struct Player {
    pub stream: Option<Stream>,
    pub turn: usize,
    pub next_turn_at: f64,
    pub paused: bool,
    pub no_stream: bool,
}

impl Default for Player {
    fn default() -> Player {
        Player::new()
    }
}

impl Player {
    pub fn new() -> Player {
        Player { stream: None, turn: 0, next_turn_at: 0.0, paused: false, no_stream: false }
    }

    /// True while an answer is still being typed. A paused run types nothing.
    pub fn typing(&self) -> bool {
        self.stream.is_some() && !self.paused
    }

    /// The message a running stream fills.
    pub fn target(&self) -> Option<u64> {
        self.stream.as_ref().map(|s| s.target)
    }

    /// One frame. Returns true when the transcript changed.
    pub fn tick(&mut self, messages: &mut Vec<Message>, t: f64, dt: f32) -> bool {
        if self.no_stream || self.paused {
            return false;
        }
        if let Some(mut stream) = self.stream.take() {
            let done = match markdown_mut(messages, stream.target) {
                Some(text) => stream.advance(dt, text),
                None => true,
            };
            if done {
                settle(messages, &stream);
                self.next_turn_at = t + TURN_GAP_SECONDS;
            } else {
                self.stream = Some(stream);
            }
            true
        } else if t >= self.next_turn_at {
            self.stream = Some(start_turn(messages, self.turn));
            self.turn += 1;
            true
        } else {
            false
        }
    }
}

/// The tool result a settled answer carries: the even turns end with the small diff.
fn settle(messages: &mut [Message], stream: &Stream) {
    if stream.turn % 2 != 0 {
        return;
    }
    if let Some(m) = message_mut(messages, stream.target) {
        if m.parts.len() == 1 {
            m.parts.push(Part::Diff(demo_diff()));
        }
    }
}

/// The part of a streaming answer that is safe to parse as Markdown, and the in-progress tail line
/// the view draws as plain text.
///
/// Only a complete line can change the block structure, so a half-typed `**bold`, a half list
/// marker or a fenced block that has one more line to come never re-parses the blocks above it.
/// Inside an open fence the tail is handed to the Markdown source instead: the parser closes an
/// unclosed fence at the end of its input, so the code panel grows a line at a time.
pub fn split_for_render(src: &str) -> (&str, &str) {
    let Some(i) = src.rfind('\n') else {
        return ("", src);
    };
    let (stable, tail) = (&src[..=i], &src[i + 1..]);
    if fence_open(stable) { (src, "") } else { (stable, tail) }
}

/// True when the source ends inside a fenced block: an odd number of fence lines.
fn fence_open(src: &str) -> bool {
    src.lines()
        .filter(|line| line.trim_start().starts_with("```"))
        .count()
        % 2
        == 1
}
/// One drawn block of a message: prose goes to the Markdown parser, a fence to a numbered code panel
/// and a pipe table to the table renderer, so a block that is still arriving never redraws the ones
/// above it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Prose(String),
    Code { lang: String, lines: Vec<String> },
    Table { head: Vec<String>, rows: Vec<Vec<String>> },
}

/// Split a message into blocks for drawing. While `streaming`, the line still being typed comes back
/// separately as plain text; inside an open fence it stays a code line, so the panel grows a line at
/// a time instead of flickering between plain text and code.
pub fn blocks(src: &str, streaming: bool) -> (Vec<Block>, String) {
    let (body, tail) = if streaming { split_for_render(src) } else { (src, "") };
    (parse_blocks(body), tail.to_string())
}

/// One line's cells, trimmed: `| a | b |` reads as `["a", "b"]`.
fn split_cells(line: &str) -> Vec<String> {
    line.trim()
        .trim_start_matches('|')
        .trim_end_matches('|')
        .split('|')
        .map(|cell| cell.trim().to_string())
        .collect()
}

/// The `|---|---|` row under a table's header: no cell has anything but rules and alignment colons.
fn is_delimiter_row(cells: &[String]) -> bool {
    !cells.is_empty()
        && cells
            .iter()
            .all(|cell| !cell.is_empty() && cell.chars().all(|c| c == '-' || c == ':'))
}

fn parse_blocks(src: &str) -> Vec<Block> {
    fn flush_prose(prose: &mut String, out: &mut Vec<Block>) {
        let text = std::mem::take(prose);
        if !text.trim().is_empty() {
            out.push(Block::Prose(text));
        }
    }
    fn flush_table(table: &mut Option<(Vec<String>, Vec<Vec<String>>)>, out: &mut Vec<Block>) {
        if let Some((head, rows)) = table.take() {
            out.push(Block::Table { head, rows });
        }
    }

    let mut out = Vec::new();
    let mut prose = String::new();
    let mut code: Option<(String, Vec<String>)> = None;
    let mut table: Option<(Vec<String>, Vec<Vec<String>>)> = None;
    for line in src.lines() {
        if let Some((lang, lines)) = &mut code {
            if line.trim_start().starts_with("```") {
                let lang = std::mem::take(lang);
                let lines = std::mem::take(lines);
                out.push(Block::Code { lang, lines });
                code = None;
            } else {
                lines.push(line.to_string());
            }
            continue;
        }
        if line.trim_start().starts_with("```") {
            flush_prose(&mut prose, &mut out);
            flush_table(&mut table, &mut out);
            let lang = line.trim().trim_start_matches('`').trim().to_string();
            code = Some((lang, Vec::new()));
            continue;
        }
        if line.trim_start().starts_with('|') {
            flush_prose(&mut prose, &mut out);
            let cells = split_cells(line);
            match &mut table {
                Some((_, rows)) if !is_delimiter_row(&cells) => rows.push(cells),
                Some(_) => {}
                None => table = Some((cells, Vec::new())),
            }
            continue;
        }
        flush_table(&mut table, &mut out);
        prose.push_str(line);
        prose.push('\n');
    }
    // A fence or a table still open at the end of the input is drawn as it stands.
    if let Some((lang, lines)) = code.take() {
        out.push(Block::Code { lang, lines });
    }
    flush_table(&mut table, &mut out);
    flush_prose(&mut prose, &mut out);
    out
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

    /// The answer's text, by the id the stream fills.
    fn text_of(messages: &[Message], id: u64) -> String {
        match message_id(messages, id).and_then(|m| m.parts.first()) {
            Some(Part::Markdown(s)) => s.clone(),
            _ => panic!("no Markdown part for message {id}"),
        }
    }

    fn message_id(messages: &[Message], id: u64) -> Option<&Message> {
        messages.iter().find(|m| m.id == id)
    }

    /// Tick at 60 Hz until `stop` is true, and return the time it took.
    fn run_until(player: &mut Player, msgs: &mut Vec<Message>, mut t: f64, secs: f64, mut stop: impl FnMut(&Player, &Vec<Message>) -> bool) -> f64 {
        let end = t + secs;
        while t < end {
            player.tick(msgs, t, 0.016);
            t += 0.016;
            if stop(player, msgs) {
                return t;
            }
        }
        panic!("stopped after {secs} s without reaching the condition");
    }

    #[test]
    fn a_stream_lands_forty_tokens_a_second() {
        let src = "a b c d e f g h i j k l m n o p q r s t u v w x y z a b c d";
        let mut text = String::new();
        let mut st = Stream::new(1, 0, src);
        assert!(!st.advance(0.5, &mut text), "20 tokens in half a second");
        assert_eq!(text.split_whitespace().count(), 20, "40 tokens a second: {text:?}");
        assert!(st.advance(0.5, &mut text), "and the rest by one second");
        assert_eq!(text, src, "re-joins byte for byte");
    }

    #[test]
    fn a_finished_stream_adds_nothing_more() {
        let mut text = String::new();
        let mut st = Stream::new(1, 0, "only this");
        assert!(st.advance(10.0, &mut text), "one step lands the whole answer");
        assert!(st.advance(10.0, &mut text));
        assert_eq!(text, "only this", "exactly once");
    }

    #[test]
    fn a_turn_starts_with_an_empty_answer_of_its_own() {
        let mut msgs = seed_transcript();
        let len = msgs.len();
        let stream = start_turn(&mut msgs, 0);
        assert_eq!(msgs.len(), len + 2, "the prompt and the answer");
        assert!(msgs[len].user, "the prompt comes first");
        assert!(!msgs[len + 1].user);
        assert_ne!(msgs[len].id, msgs[len + 1].id, "two messages, two ids");
        assert_eq!(stream.target, msgs[len + 1].id, "the stream fills the answer");
        assert_eq!(text_of(&msgs, stream.target), "", "the answer starts empty");
    }

    #[test]
    fn a_streamed_answer_equals_the_source_exactly_once() {
        let mut msgs = Vec::new();
        let mut player = Player::new();
        player.tick(&mut msgs, 0.0, 0.016);
        let target = player.target().expect("a turn started");
        run_until(&mut player, &mut msgs, 0.016, 60.0, |_, m| text_of(m, target) == ANSWER_A);
        let text = text_of(&msgs, target);
        assert_eq!(text, ANSWER_A, "the whole answer, byte for byte");
        assert_eq!(text.matches("## The blur gate is the interesting part").count(), 1, "no duplicated section: {text}");
        assert!(
            msgs.iter().filter(|m| matches!(&m.parts[0], Part::Markdown(s) if s.contains("The blur gate"))).count() == 1,
            "one message holds it"
        );
    }

    #[test]
    fn the_next_turn_waits_for_the_answer_to_settle_plus_a_gap() {
        let mut msgs = Vec::new();
        let mut player = Player::new();
        let mut t = run_until(&mut player, &mut msgs, 0.0, 1.0, |p, _| p.turn == 1);
        let first = player.target().expect("the first answer is streaming");
        // Keep ticking until the second turn starts: the first answer must be complete by then.
        let started_at = t;
        t = run_until(&mut player, &mut msgs, t, 120.0, |p, _| p.turn == 2);
        assert_eq!(text_of(&msgs, first), ANSWER_A, "the first answer settled before the next turn");
        // About 25 s of answer at 40 tokens/s, then the gap.
        let answer_at = started_at + chunks(ANSWER_A).len() as f64 / f64::from(TOKENS_PER_SECOND);
        assert!(t >= answer_at + TURN_GAP_SECONDS - 0.1, "waited for the answer then the gap: {t} vs {answer_at}");
        // And the second turn is its own pair of messages.
        let tail = &msgs[msgs.len() - 2..];
        assert!(tail[0].user && !tail[1].user);
        assert_eq!(text_of(&msgs, tail[1].id), "", "the new answer starts empty");
    }

    #[test]
    fn a_later_prompt_cannot_take_the_running_answers_tokens() {
        let mut msgs = Vec::new();
        let mut player = Player::new();
        player.tick(&mut msgs, 0.0, 0.016);
        let target = player.target().expect("a turn started");
        run_until(&mut player, &mut msgs, 0.016, 3.0, |_, m| !text_of(m, target).is_empty());
        let before = text_of(&msgs, target);
        // A prompt lands after the answer while it still streams.
        push_capped(&mut msgs, Message::prompt("typed while the answer runs"));
        let prompt_id = msgs.last().expect("the prompt").id;
        run_until(&mut player, &mut msgs, 3.1, 2.0, |_, m| text_of(m, target).len() > before.len() + 40);
        assert!(text_of(&msgs, target).starts_with(&before), "the answer kept growing in place");
        assert_eq!(text_of(&msgs, prompt_id), "typed while the answer runs", "the prompt never grows");
    }

    #[test]
    fn pausing_does_not_dump_the_stream_and_resume_continues() {
        let mut msgs = Vec::new();
        let mut player = Player::new();
        player.tick(&mut msgs, 0.0, 0.016);
        let target = player.target().expect("a turn started");
        let t = run_until(&mut player, &mut msgs, 0.016, 3.0, |_, m| !text_of(m, target).is_empty());
        let paused_text = text_of(&msgs, target);
        let remaining = player.stream.as_ref().expect("streaming").chunks.len() - player.stream.as_ref().expect("streaming").next;
        assert!(remaining > 0, "the answer is unfinished");
        player.paused = true;
        for i in 0..60 {
            assert!(!player.tick(&mut msgs, t + f64::from(i) * 0.016, 0.016), "a paused player moves nothing");
        }
        assert_eq!(text_of(&msgs, target), paused_text, "no dump: {remaining} chunks still to come");
        assert!(!player.typing());
        player.paused = false;
        for i in 0..20 {
            player.tick(&mut msgs, t + 1.0 + f64::from(i) * 0.016, 0.016);
        }
        assert!(text_of(&msgs, target).len() > paused_text.len(), "resume continues");
    }

    #[test]
    fn mid_stream_text_splits_at_line_boundaries() {
        let src = ANSWER_A;
        let mut text = String::new();
        let mut st = Stream::new(1, 0, src);
        let mut checked = 0;
        while !st.done() {
            st.advance(0.25, &mut text);
            let (stable, tail) = split_for_render(&text);
            assert!(text.starts_with(stable), "the stable part is a prefix: {stable:?}");
            // Inside an open fence the whole text is the code panel, so its tail is a code line.
            assert!(
                stable.is_empty() || stable.ends_with('\n') || (tail.is_empty() && fence_open(&stable)),
                "the stable part ends on a line boundary: {stable:?}"
            );
            assert!(!tail.contains('\n'), "the tail is one line: {tail:?}");
            assert_eq!(stable.len() + tail.len(), text.len(), "nothing is dropped: {text:?}");
            checked += 1;
        }
        assert!(checked > 10, "several frames were looked at: {checked}");
        assert_eq!(text, src);
    }

    #[test]
    fn an_open_fence_stays_one_markdown_source() {
        let partial = "Prose.\n\n```rust\nfn live() -> bool {";
        let (stable, tail) = split_for_render(partial);
        assert_eq!(tail, "", "an unclosed fence keeps its last line in the code block");
        assert_eq!(stable, partial, "the parser closes the fence at the end of its input");
        // Half a marker on the last line is plain text, not a broken block.
        let (stable, tail) = split_for_render("Prose.\n\nA **half-typed bon");
        assert_eq!(stable, "Prose.\n\n");
        assert_eq!(tail, "A **half-typed bon");
        // Half a list item never re-parses the list above it.
        let (_, tail) = split_for_render("- one\n- two\n- thr");
        assert_eq!(tail, "- thr");
    }

    #[test]
    fn chunks_never_split_a_character_or_a_word() {
        let src = "naïve café — 中間 test 👋 more\ntail";
        let parts = chunks(src);
        let mut at = 0;
        for (i, part) in parts.iter().enumerate() {
            let start = at;
            at += part.len();
            assert!(src.is_char_boundary(start) && src.is_char_boundary(at), "chunk boundary inside a character: {part:?}");
            // Every chunk but the last ends at a space or a newline, so no word is cut in half.
            if i + 1 < parts.len() {
                assert!(part.ends_with(' ') || part.ends_with('\n'), "split inside a word: {part:?}");
            }
        }
        assert_eq!(parts.concat(), src, "byte for byte");
    }

    #[test]
    fn the_sidebar_lists_three_groups_and_folds_one_away() {
        let rows = inbox(300);
        let items = sidebar_items(&rows, [false; 3]);
        // Three heads plus every session.
        assert_eq!(items.len(), 300 + 3);
        let counts: Vec<usize> = items
            .iter()
            .filter_map(|i| match i {
                SidebarItem::GroupHead { count, .. } => Some(*count),
                _ => None,
            })
            .collect();
        assert_eq!(counts[0], 1, "only the one asking row needs the person; running rows are today's work");
        assert_eq!(counts.iter().sum::<usize>(), 300);
        // Folding the first group keeps its head and drops its sessions.
        let folded = sidebar_items(&rows, [true, false, false]);
        assert_eq!(folded.len(), items.len() - counts[0]);
        assert!(matches!(folded[0], SidebarItem::GroupHead { group: 0, count: 1 }));
        assert!(matches!(folded[1], SidebarItem::GroupHead { group: 1, .. }), "the next head follows its own");
        // Every session appears exactly once, in its own group.
        let shown: Vec<usize> = items
            .iter()
            .filter_map(|i| match i {
                SidebarItem::Session(i) => Some(*i),
                _ => None,
            })
            .collect();
        assert_eq!(shown.len(), 300);
        let mut sorted = shown.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, (0..300).collect::<Vec<_>>(), "every session is listed once");
    }

    #[test]
    fn a_message_splits_into_prose_a_code_panel_and_a_table() {
        let (blocks, tail) = blocks(ANSWER_A, false);
        assert_eq!(tail, "");
        let code = blocks.iter().find_map(|b| match b {
            Block::Code { lang, lines } => Some((lang.as_str(), lines.clone())),
            _ => None,
        });
        let (lang, lines) = code.expect("the Rust fence is its own panel");
        assert_eq!(lang, "rust");
        assert_eq!(lines.len(), 5, "{lines:?}");
        assert!(lines[0].starts_with("fn live"));
        let table = blocks.iter().find_map(|b| match b {
            Block::Table { head, rows } => Some((head.clone(), rows.clone())),
            _ => None,
        });
        let (head, rows) = table.expect("the pipe table is its own block");
        assert_eq!(head, ["Step", "Cost", "Where"]);
        assert_eq!(rows.len(), 3, "the delimiter row is not data: {rows:?}");
        assert_eq!(rows[0], ["read the two booleans", "0.02 ms", "every frame"]);
        // The prose either side of them still reaches the Markdown parser.
        let prose: String = blocks
            .iter()
            .filter_map(|b| match b {
                Block::Prose(s) => Some(s.as_str()),
                _ => None,
            })
            .collect();
        assert!(prose.contains("## The blur gate"), "the heading stays prose");
        assert!(!prose.contains("fn live"), "the fence is never parsed as prose");
    }

    #[test]
    fn a_block_still_arriving_never_redraws_the_ones_above_it() {
        // Half a bold marker on the last line is plain text, not a broken block.
        let (prose, tail) = blocks("Prose.\n\nA **half-typed bon", true);
        assert_eq!(prose.len(), 1);
        assert_eq!(tail, "A **half-typed bon");
        // An open fence keeps its last line in the panel, so the code grows line by line.
        let (fence, tail) = blocks("Prose.\n\n```rust\nfn live() -> bool {", true);
        assert_eq!(tail, "");
        match fence.last() {
            Some(Block::Code { lines, .. }) => assert_eq!(lines, &["fn live() -> bool {"]),
            other => panic!("the open fence is a code panel: {other:?}"),
        }
        // A table row that is still being typed is the tail, never a new column count.
        let (table, tail) = blocks("| a | b |\n| --- | --- |\n| one | tw", true);
        assert_eq!(tail, "| one | tw");
        match table.last() {
            Some(Block::Table { head, rows }) => {
                assert_eq!(head, &["a", "b"]);
                assert!(rows.is_empty());
            }
            other => panic!("the table header is already a block: {other:?}"),
        }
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
        let mut m = Message::new(false, vec![Part::Diff(demo_diff())]);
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
