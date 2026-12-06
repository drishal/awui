// Synthetic demo data: 300 inbox rows and the rotating message script.
// Same content both spikes show; timing (40 tok/s, 6 s/message, cap 200)
// is enforced by the tick in app.rs.
use std::time::Duration;

pub const TICK: Duration = Duration::from_millis(25);
/// Characters appended per tick: 4 chars x 40 ticks/s = 160 chars/s ~= 40 tok/s.
pub const CHARS_PER_TICK: usize = 4;
pub const MAX_MESSAGES: usize = 200;

pub struct InboxRow {
    pub title: String,
    pub subtitle: String,
    pub time: String,
    pub working: bool,
}

const TOPICS: &[(&str, &str)] = &[
    ("Fix flaky e2e shard", "tests/e2e/app.spec.ts retries on CI"),
    ("Polish composer pills", "status_place auto vs panel"),
    ("Review model-morph", "popup must glide along its edge"),
    ("Hermes gateway attach", "session-ticket handshake verdict"),
    ("Cheap context rotation", "80% offer and the cold-resume hint"),
    ("Worktree prune dry-run", "refuses a dirty tree, archives merged"),
    ("Guest link expiry", "SHA-256 token, one browser bind"),
    ("Blur direction", "blur-replace vs solid tier"),
    ("Ripple parity", "pointer vs keyboard ink"),
    ("Bench lavapipe numbers", "software rendering, not a GPU"),
];

pub fn inbox_rows() -> Vec<InboxRow> {
    (0..300)
        .map(|i| {
            let (t, s) = TOPICS[i % TOPICS.len()];
            let h = 9 + (i * 7 % 10);
            let m = (i * 13) % 60;
            InboxRow {
                title: format!("Session {} — {t}", 1000 + i),
                subtitle: s.to_string(),
                time: format!("{h:02}:{m:02}"),
                // Three rows carry the 2.6 s working pulse.
                working: i == 2 || i == 47 || i == 213,
            }
        })
        .collect()
}

pub const SCRIPT: &[&str] = &[
    "# Streaming render\n\nThe transcript appends **synthetic tokens** at *40 tokens/s* with `inline code`, lists, and fenced blocks:\n\n- headings, **bold**, *italic*, `code`\n- a Rust block with keyword colours\n- a small diff block\n\n```rust\npub fn tick(&mut self, cx: &mut Context<Self>) {\n    // append the next slice of tokens\n    let span = self.feed.next(4);\n    self.text.push_str(span);\n    cx.notify();\n}\n```\n\n```diff\n-    --dur-spring: 0.38s;\n+    --dur-spring: 0.38s; // sampled stops\n```\n",
    "## Second opinion\n\nThe *reviewer* asked for **evidence** over adjectives. Findings so far:\n\n- FPS overlay reads the kit's own `refresh_interval`\n- IME rides `zwp_text_input_v3` on Wayland\n- `PlatformHeadlessRenderer` is test-gated, so `--shot` captures the window\n\n```rust\nlet hz = window.refresh_interval(cx).map(|d| 1.0 / d.as_secs_f64());\n```\n\n```diff\n- hard / L-XL (hand-built flight managers)\n+ close / M (matched geometry)\n```\n",
    "# Effort check\n\nDrag the **effort slider** in the right column. The sim runs at *120 Hz* with a lagging droplet, a wetting front, and a `neckPath` union:\n\n- `THUMB` / `TAIL` / `WOBBLE` spring pairs\n- landing wobble on release\n- meniscus + surface wave on the bar\n\n```rust\nlet x = step_spring(x, v, target, STIFFNESS, DAMPING, DT);\n```\n\nDone streaming this turn.\n",
];
