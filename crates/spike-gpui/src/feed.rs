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

pub const SCRIPT: &[&str] = &[
    "# Streaming render\n\nThe transcript appends **synthetic tokens** at *40 tokens/s* with `inline code`, lists, and fenced blocks:\n\n- headings, **bold**, *italic*, `code`\n- a Rust block with keyword colours\n- a small diff block\n\n```rust\npub fn tick(&mut self, cx: &mut Context<Self>) {\n    // append the next slice of tokens\n    let span = self.feed.next(4);\n    self.text.push_str(span);\n    cx.notify();\n}\n```\n\n```diff\n-    --dur-spring: 0.38s;\n+    --dur-spring: 0.38s; // sampled stops\n```\n",
    "## Second opinion\n\nThe *reviewer* asked for **evidence** over adjectives. Findings so far:\n\n- FPS overlay reads the kit's own `refresh_interval`\n- IME rides `zwp_text_input_v3` on Wayland\n- `PlatformHeadlessRenderer` is test-gated, so `--shot` captures the window\n\n```rust\nlet hz = window.refresh_interval(cx).map(|d| 1.0 / d.as_secs_f64());\n```\n\n```diff\n- hard / L-XL (hand-built flight managers)\n+ close / M (matched geometry)\n```\n",
    "# Effort check\n\nDrag the **effort slider** in the right column. The sim runs at *120 Hz* with a lagging droplet, a wetting front, and a `neckPath` union:\n\n- `THUMB` / `TAIL` / `WOBBLE` spring pairs\n- landing wobble on release\n- meniscus + surface wave on the bar\n\n```rust\nlet x = step_spring(x, v, target, STIFFNESS, DAMPING, DT);\n```\n\nDone streaming this turn.\n",
];
