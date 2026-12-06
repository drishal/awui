// Synthetic demo data: 300 inbox rows and the rotating message script.
// Same content both spikes show; timing (40 tok/s, 6 s/message, cap 200)
// is enforced by the tick in app.rs.
use std::time::Duration;

pub const TICK: Duration = Duration::from_millis(25);
/// Characters appended per tick: 4 chars x 40 ticks/s = 160 chars/s ~= 40 tok/s.
pub const CHARS_PER_TICK: usize = 4;
pub const MAX_MESSAGES: usize = 200;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RowState {
    Working,
    Asking,
    Done,
    Idle,
}

pub struct InboxRow {
    pub title: String,
    pub subtitle: String,
    pub time: String,
    pub state: RowState,
}

const HARNESSES: [&str; 5] = ["pi", "omp", "claude", "codex", "opencode"];
const SUBJECTS: [&str; 12] = [
    "sidebar filter",
    "composer glass",
    "effort slider",
    "turn reducer",
    "SSE replay",
    "checkpoint undo",
    "PR tour",
    "terminal replay",
    "guest links",
    "routines timer",
    "board rooms",
    "theme library",
];
const VERBS: [&str; 8] = [
    "Add", "Fix", "Split", "Tighten", "Measure", "Restyle", "Rethink", "Ship",
];
const NOUNS: [&str; 8] = [
    "the header row",
    "an empty state",
    "the sticky prompt",
    "a diff fold",
    "the context ring",
    "the review pane",
    "a queued prompt",
    "the approval card",
];
const AGE: [&str; 10] = [
    "now", "2m", "9m", "24m", "1h", "3h", "yesterday", "2d", "5d", "1w",
];

/// Cheap deterministic hash, same as the rune spike: row i reads the same
/// on every launch and every machine, so both screens show the same content.
fn mix(mut x: u32) -> u32 {
    x = x.wrapping_mul(0x9E37_79B9);
    x ^= x >> 15;
    x = x.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 13;
    x
}

/// The demo inbox: 300 rows, three of them working (2, 9, 21) and pulsing.
pub fn inbox_rows() -> Vec<InboxRow> {
    (0..300)
        .map(|i| {
            let h = mix(i as u32 + 1);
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
            InboxRow {
                title: format!("{verb} {noun}"),
                subtitle: format!("{harness} · {subject}"),
                time: AGE[((h >> 19) % 10) as usize].to_string(),
                state,
            }
        })
        .collect()
}

/// One tick of the synthetic stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Append these characters to the last message.
    Append(String),
    /// Append these characters, then open a NEW empty message: the script ended, so the next turn
    /// can never be written into the same message as this one.
    Done(String),
}

/// The streaming clock: how far into which script the demo is. It lands `CHARS_PER_TICK`
/// characters a tick and never splits a character, so re-joining a script's chunks is the script.
#[derive(Clone, Debug, Default)]
pub struct Feed {
    script: usize,
    bytes: usize,
}

impl Feed {
    pub fn new() -> Feed {
        Feed::default()
    }

    /// How far into the current script the stream is.
    pub fn progress(&self) -> usize {
        self.bytes
    }

    fn step_in(&mut self, script: &str) -> Step {
        let rest = &script[self.bytes.min(script.len())..];
        let chunk: String = rest.chars().take(CHARS_PER_TICK).collect();
        self.bytes += chunk.len();
        if self.bytes >= script.len() {
            self.bytes = 0;
            Step::Done(chunk)
        } else {
            Step::Append(chunk)
        }
    }

    /// One tick against the demo's script, advancing to the next script when the current one ends.
    pub fn step(&mut self) -> Step {
        let script = SCRIPT[self.script % SCRIPT.len()];
        let step = self.step_in(script);
        if matches!(step, Step::Done(_)) {
            self.script += 1;
        }
        step
    }
}

pub const SCRIPT: &[&str] = &[
    "# Streaming render\n\nThe transcript appends **synthetic tokens** at *40 tokens/s* with `inline code`, lists, and fenced blocks:\n\n- headings, **bold**, *italic*, `code`\n- a Rust block with keyword colours\n- a small diff block\n\n```rust\npub fn tick(&mut self, cx: &mut Context<Self>) {\n    // append the next slice of tokens\n    let span = self.feed.next(4);\n    self.text.push_str(span);\n    cx.notify();\n}\n```\n\n```diff\n-    --dur-spring: 0.38s;\n+    --dur-spring: 0.38s; // sampled stops\n```\n",
    "## Second opinion\n\nThe *reviewer* asked for **evidence** over adjectives. Findings so far:\n\n- FPS overlay reads the kit's own `refresh_interval`\n- IME rides `zwp_text_input_v3` on Wayland\n- `PlatformHeadlessRenderer` is test-gated, so `--shot` captures the window\n\n```rust\nlet hz = window.refresh_interval(cx).map(|d| 1.0 / d.as_secs_f64());\n```\n\n```diff\n- hard / L-XL (hand-built flight managers)\n+ close / M (matched geometry)\n```\n",
    "# Effort check\n\nDrag the **effort slider** in the right column. The sim runs at *120 Hz* with a lagging droplet, a wetting front, and a `neckPath` union:\n\n- `THUMB` / `TAIL` / `WOBBLE` spring pairs\n- landing wobble on release\n- meniscus + surface wave on the bar\n\n```rust\nlet x = step_spring(x, v, target, STIFFNESS, DAMPING, DT);\n```\n\nDone streaming this turn.\n",
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything a run of ticks lands, in order, and how many messages it opened.
    fn run(feed: &mut Feed, ticks: usize) -> (Vec<String>, usize) {
        let mut messages = vec![String::new()];
        for _ in 0..ticks {
            match feed.step() {
                Step::Append(chunk) => messages.last_mut().unwrap().push_str(&chunk),
                Step::Done(chunk) => {
                    messages.last_mut().unwrap().push_str(&chunk);
                    messages.push(String::new());
                }
            }
        }
        (messages, 0)
    }

    #[test]
    fn a_turn_lands_its_script_exactly_once() {
        // Enough ticks for the shortest script, and then some: the first message holds it whole.
        let (messages, _) = run(&mut Feed::new(), 400);
        assert_eq!(messages[0], SCRIPT[0], "the whole script, byte for byte");
        assert_eq!(messages[0].matches("# Streaming render").count(), 1, "no duplicated section");
        assert_eq!(messages[1], SCRIPT[1], "the next turn is its own message");
        assert_eq!(messages[1].matches("## Second opinion").count(), 1);
    }

    #[test]
    fn two_turns_never_share_a_message_text() {
        let (messages, _) = run(&mut Feed::new(), 400);
        for chunk in messages.iter().take(2) {
            assert!(chunk.starts_with('#'), "each message starts at its own script's first char: {chunk:.20?}");
            assert!(!chunk.contains("## Second opinion") || chunk.starts_with("## Second opinion"));
        }
        assert_eq!(messages[0].len(), SCRIPT[0].len(), "no tail of the next turn glued on");
    }

    #[test]
    fn chunks_never_split_a_character() {
        let mut feed = Feed::new();
        let src = "naïve café — 中間 test 👋 more";
        let mut landed = String::new();
        while landed.len() < src.len() {
            match feed.step_in(src) {
                Step::Append(chunk) | Step::Done(chunk) => landed.push_str(&chunk),
            }
        }
        assert_eq!(landed, src, "re-joins byte for byte");
        assert!(src.is_char_boundary(landed.len()));
    }

    #[test]
    fn every_script_is_short_enough_to_stream_in_a_few_seconds() {
        // 160 chars a second: a script must not take longer than a turn of the demo may last.
        for script in SCRIPT {
            let seconds = script.len() as f32 / (CHARS_PER_TICK * 40) as f32;
            assert!(seconds < 12.0, "{seconds} s for a script");
            assert!(!script.is_empty());
        }
    }
}
