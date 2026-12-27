//! Turns and requests for stills and for working without a server: the same shapes the fake harness
//! produces for `showcase`, `ask` and `slow tool`, so a screenshot of this app can be put beside one
//! of the web UI's own (`/tmp/awui-ref` in docs/ui.md's sandbox) and compared row for row.

/// Source-only project files for the two still scenes, embedded at compile time. A displayed
/// project path never becomes a filesystem read on the developer's checkout.
pub(crate) fn source(path: &str) -> Option<&'static str> {
    match path {
        "src/theme.rs" => Some(include_str!("theme.rs")),
        "src/appearance.rs" => Some("//! Appearance tokens for the file viewer.\npub fn code_bg(theme: Theme) -> Color {\n    theme.code_bg()\n}\n\n// Syntax colours come from the active scheme.\n"),
        _ => None,
    }
}

/// A new Rust file: the empty old hunk range and its addition rows are the actual model shape
/// of a full-file diff, rather than deriving a change from the FileChange count alone.
pub(crate) fn write_diff() -> Vec<DiffRow> {
    vec![
        row(DiffKind::Hunk, 0, 0, "@@ -0,0 +1,6 @@"),
        row(DiffKind::Add, 0, 1, "//! Appearance tokens for the file viewer."),
        row(DiffKind::Add, 0, 2, "pub fn code_bg(theme: Theme) -> Color {"),
        row(DiffKind::Add, 0, 3, "    theme.code_bg()"),
        row(DiffKind::Add, 0, 4, "}"),
        row(DiffKind::Add, 0, 5, ""),
        row(DiffKind::Add, 0, 6, "// Syntax colours come from the active scheme."),
    ]
}
use crate::model::{AgentRun, DiffKind, DiffRow, FileChange, Kind, Plan, Process, Request, RequestKind, Status, Step, Todo, ToolCall, Turn};

fn row(kind: DiffKind, old: u32, new: u32, text: &str) -> DiffRow {
    DiffRow { kind, old, new, text: text.to_string() }
}

/// The edit the showcase makes to `src/server.ts`: three lines in, two out.
fn server_diff() -> Vec<DiffRow> {
    vec![
        row(DiffKind::Hunk, 0, 0, "@@ -10,5 +10,6 @@"),
        row(DiffKind::Context, 10, 10, "import { createServer } from \"node:http\";"),
        row(DiffKind::Remove, 11, 0, "const port = 3000;"),
        row(DiffKind::Remove, 12, 0, "server.listen(port);"),
        row(DiffKind::Add, 0, 11, "const port = Number(process.env.PORT ?? 3000);"),
        row(DiffKind::Add, 0, 12, "const host = process.env.HOST ?? \"127.0.0.1\";"),
        row(DiffKind::Add, 0, 13, "server.listen(port, host);"),
        row(DiffKind::Context, 13, 14, ""),
    ]
}


/// Two real changes: the same TypeScript edit on another path, plus a whole Rust file.
pub(crate) fn review_turn() -> Turn {
    let mut turn = showcase();
    let Some(process) = &mut turn.process else { return turn; };
    let main = process.steps.pop();
    process.steps.push(crate::model::Step::Tool(ToolCall::new("theme-edit", Kind::Edit, "Edited", "src/main.rs").diff(server_diff())));
    if let Some(main) = main { process.steps.push(main); }
    process.steps.push(crate::model::Step::Tool(ToolCall::new("write", Kind::Write, "Wrote", "src/appearance.rs").diff(write_diff())));
    turn.files = vec![
        FileChange { dir: "src/".into(), name: "main.rs".into(), added: 3, removed: 2 },
        FileChange { dir: "src/".into(), name: "appearance.rs".into(), added: 6, removed: 0 },
    ];
    turn
}

/// The showcase run: one call of every kind, the way the fake harness answers `showcase`.
pub fn showcase() -> Turn {
    let steps = vec![
        Step::Tool(ToolCall::new("t1", Kind::Edit, "Edited", "src/server.ts").fact("+3 −2").diff(server_diff())),
        Step::Tool(ToolCall::new("t2", Kind::Write, "Wrote", "notes/todo.md").fact("+4").output("- [ ] bind to HOST\n- [ ] document PORT\n- [ ] add a health route\n- [ ] ship")),
        Step::Tool(
            ToolCall::new("t3", Kind::Test, "Ran", "npm test -- --run tool-diff")
                .fact("5 passed")
                .output("✓ tests/unit/tool-diff.test.ts (5)\n\n Test Files  1 passed (1)\n      Tests  5 passed (5)\n   Duration  412ms"),
        ),
        Step::Tool(ToolCall::new("t4", Kind::Search, "Searched for", "listen\\(").tail("in src").fact("2 results in 2 files").output("src/server.ts:13: server.listen(port, host);\nsrc/net.ts:42: net.listen(0);")),
        Step::Tool(ToolCall::new("t5", Kind::Read, "Read", "src/net.ts").fact("5 lines").output("export function bind(port: number) {\n  return net.createServer().listen(port);\n}")),
        Step::Tool(ToolCall::new("t6", Kind::Web, "Fetched", "example.com/docs/listen").output("server.listen([port[, host[, backlog]]][, callback])")),
        Step::Tool(ToolCall::new("t7", Kind::Plan, "Updated the plan", "")),
        Step::Tool(ToolCall::new("t8", Kind::Mcp, "Asked tracker:", "triage ticket").monogram('T')),
        Step::Thought { id: "th1".into(), text: "Considering: Echo: showcase".into(), took: None, streaming: false },
    ];
    Turn {
        id: "turn-showcase".into(),
        prompt: "showcase".into(),
        time: "9:28 am".into(),
        process: Some(Process { id: "p1".into(), label: "Worked for 1s".into(), steps, live: false }),
        work_after: None, pages: Vec::new(), model_switch: None,
        answer: "Echo: showcase\n\n- line 1 with **markdown**\n".into(),
        files: vec![
            FileChange { dir: "src/".into(), name: "server.ts".into(), added: 3, removed: 2 },
            FileChange { dir: "notes/".into(), name: "todo.md".into(), added: 4, removed: 0 },
        ],
        plan: None,
        running: false, answer_streaming: false, prompt_source: None, answer_error: None, ending: None, errors: Vec::new(), after: Vec::new(),
    }
}

/// A run that is still going: one call finished, one running, no answer yet.
pub fn running() -> Turn {
    let steps = vec![
        Step::Tool(ToolCall::new("t1", Kind::Read, "Read", "src/server.ts").fact("42 lines")),
        Step::Tool(ToolCall::new("t2", Kind::Search, "Searched for", "createServer").tail("in src").fact("3 results")),
        Step::Tool(ToolCall::new("t3", Kind::Test, "Running", "npm test -- --run tool-diff").status(Status::Running)),
    ];
    Turn {
        id: "turn-running".into(),
        prompt: "run the tool-diff tests and fix what fails".into(),
        time: "9:31 am".into(),
        process: Some(Process { id: "p1".into(), label: "Running tests".into(), steps, live: true }),
        work_after: None, pages: Vec::new(), model_switch: None,
        answer: String::new(),
        files: Vec::new(),
        plan: None,
        running: true, answer_streaming: false, prompt_source: None, answer_error: None, ending: None, errors: Vec::new(), after: Vec::new(),
    }
}

/// A run with a failed call: the row is marked and carries its reason, the card tallies it.
pub fn failed() -> Turn {
    let steps = vec![
        Step::Tool(ToolCall::new("t1", Kind::Command, "Ran", "cargo build -p awui-http").status(Status::Done).fact("exit 0")),
        Step::Tool(ToolCall::new("t2", Kind::Test, "Couldn't run", "cargo test -p awui-http").fact("exit 101").error("1 test failed: chat_sse::resumes_after_gap").output("running 82 tests\n...\ntest chat_sse::resumes_after_gap ... FAILED")),
    ];
    Turn {
        id: "turn-failed".into(),
        prompt: "build and test the http crate".into(),
        time: "9:40 am".into(),
        process: Some(Process { id: "p1".into(), label: "Worked for 12s".into(), steps, live: false }),
        work_after: None, pages: Vec::new(), model_switch: None,
        answer: "The build is clean, but one stream test fails: the resume test sees a gap it should replay as a snapshot.\n".into(),
        files: Vec::new(),
        plan: None,
        running: false, answer_streaming: false, prompt_source: None, answer_error: None, ending: None, errors: Vec::new(), after: Vec::new(),
    }
}

/// A plain-text turn with no tool use.
pub fn plain() -> Turn {
    Turn {
        id: "turn-plain".into(),
        prompt: "what does the effort slider do?".into(),
        time: "9:12 am".into(),
        process: None,
        work_after: None, pages: Vec::new(), model_switch: None,
        answer: "It sets how hard the model thinks before it answers. Five stops, from **none** to **max**; the bead settles on a stop with a small wobble, and the liquid track fills to it.\n".into(),
        files: Vec::new(),
        plan: None,
        running: false, answer_streaming: false, prompt_source: None, answer_error: None, ending: None, errors: Vec::new(), after: Vec::new(),
    }
}

/// Two background jobs the agent left running, and one that finished.
pub fn jobs() -> Vec<crate::model::BackgroundJob> {
    use crate::model::{BackgroundJob, JobKind, JobStatus};
    let job = |id: &str, kind, status, label: &str, title: Option<&str>, ms| BackgroundJob {
        id: id.into(),
        kind,
        status,
        label: label.into(),
        title: title.map(Into::into),
        started_at: None,
        ended_at: None,
        duration_ms: ms,
        exit_code: None,
        output: None,
    };
    vec![
        job("bg_1", JobKind::Shell, JobStatus::Running, "npm run dev", Some("Dev server"), Some(184_000)),
        job("bg_2", JobKind::Task, JobStatus::Running, "scout", Some("Find where the server starts"), None),
        job("bg_3", JobKind::Shell, JobStatus::Done, "cargo test --workspace", None, Some(41_000)),
    ]
}

/// A delegation: two agents ran in parallel and both finished.
pub fn agents() -> Turn {
    let steps = vec![
        Step::Agents {
            id: "a1".into(),
            title: "Ran 2 agents: scout, worker".into(),
            runs: vec![
                AgentRun { name: "scout".into(), task: "Find where the server starts".into(), meta: "1 tool · 2.3k tok · 1s · $0.0012".into(), done: true, computer: None },
                AgentRun { name: "worker".into(), task: "Summarize the startup path".into(), meta: "1 tool · 2.3k tok · 1s · $0.0012".into(), done: true, computer: None },
            ],
            jobs: Vec::new(),
        },
        Step::Thought { id: "th1".into(), text: "Considering: Echo: subagents".into(), took: None, streaming: false },
    ];
    Turn {
        id: "turn-agents".into(),
        prompt: "subagents".into(),
        time: "9:42 am".into(),
        process: Some(Process { id: "p1".into(), label: "Worked for 2s".into(), steps, live: false }),
        work_after: None, pages: Vec::new(), model_switch: None,
        answer: "Echo: subagents\n\n- line 1 with **markdown**\n".into(),
        files: Vec::new(),
        plan: None,
        running: false, answer_streaming: false, prompt_source: None, answer_error: None, ending: None, errors: Vec::new(), after: Vec::new(),
    }
}

/// A turn that ends with a plan the person can approve.
pub fn planned() -> Turn {
    Turn {
        id: "turn-planned".into(),
        prompt: "planned".into(),
        time: "9:44 am".into(),
        process: None,
        work_after: None, pages: Vec::new(), model_switch: None,
        answer: "Echo: planned\n".into(),
        files: Vec::new(),
        plan: Some(Plan {
            title: "Plan".into(),
            items: ["Read `src/app.ts`", "Split the handler", "Add a test", "Run the suite", "Update the README", "Check the build", "Tidy the imports", "Write the commit", "Push it", "Tell the user"]
                .iter()
                .map(|x| x.to_string())
                .collect(),
        }),
        running: false, answer_streaming: false, prompt_source: None, answer_error: None, ending: None, errors: Vec::new(), after: Vec::new(),
    }
}

/// An answer that exercises the Markdown the transcript draws: a heading, prose with inline code and a link, a
/// list, a fenced block and a table.
pub fn rich() -> Turn {
    Turn {
        id: "turn-rich".into(),
        prompt: "explain the resume path".into(),
        time: "9:50 am".into(),
        process: None,
        work_after: None, pages: Vec::new(), model_switch: None,
        answer: "## How a resume works\n\nA session with **no live chat** is opened through `POST /api/chats/resume`; see the [security notes](https://example.com) for what that checks.\n\n1. Look the session up by id\n2. Start the harness\n3. Replay its transcript\n\n```rust\nlet chat = client.resume_chat(&harness, &workspace, &session)?;\nprintln!(\"{chat}\");\n```\n\n| Harness | Resume |\n|---|---|\n| pi | rewind-to |\n| claude | session file |\n".into(),
        files: Vec::new(),
        plan: None,
        running: false, answer_streaming: false, prompt_source: None, answer_error: None, ending: None, errors: Vec::new(), after: Vec::new(),
    }
}

/// The checklist the status stack's Todos row holds.
pub fn todos() -> Vec<Todo> {
    vec![
        Todo { phase: None, text: "Normalize each harness's diff".into(), status: "completed".into(), done: true },
        Todo { phase: None, text: "Ship the diff view".into(), status: "in_progress".into(), done: false },
        Todo { phase: None, text: "Tidy the tool cards".into(), status: "pending".into(), done: false },
    ]
}

/// The approval the fake harness raises for `ask`.
pub fn approval() -> Request {
    Request {
        id: "q1".into(),
        kind: RequestKind::Approval,
        title: "Allow tool: read".into(),
        detail: String::new(),
        subject: "The fake agent wants to read README.md".into(),
        waited: 2,
        expires_at: None,
        details: Vec::new(),
        prefill: String::new(),
        placeholder: String::new(),
    }
}

/// The question the fake harness raises for `quiz`.
pub fn question() -> Request {
    Request {
        id: "q2".into(),
        kind: RequestKind::Question { choices: vec!["Rune (Recommended)".into(), "GPUI".into(), "Other (type your own)".into()] },
        title: "Which toolkit should the native client use? (1/2)".into(),
        detail: "Pick one; you can change it later.".into(),
        subject: String::new(),
        waited: 5,
        expires_at: None,
        details: vec!["Ours: one scene graph, the web's tokens.".into(), "Zed's toolkit, a second design language.".into(), String::new()],
        prefill: String::new(),
        placeholder: String::new(),
    }
}

/// The described question the fake harness raises for `quiz described` (Claude Code's AskUserQuestion).
pub fn question_described() -> Request {
    Request {
        id: "qd1".into(),
        kind: RequestKind::Question { choices: vec!["Both shared".into(), "Only text size".into(), "Neither".into()] },
        title: "Settings".into(),
        detail: String::new(),
        subject: "Should the theme and the text size both move into config.yml?".into(),
        waited: 0,
        expires_at: None,
        details: vec!["Every device gets the same look.".into(), "The theme stays per device.".into(), "Keep both in each browser.".into()],
        prefill: String::new(),
        placeholder: String::new(),
    }
}

/// The fake harness's exact `formquestion` document (`FAKE_FORM_HTML` in src/server/harness/fake.ts):
/// a checkbox group, a text field and a bounded number. Scenes with no server parse the same HTML the
/// live form route serves, so the native card and the web frame answer identical controls.
pub const FAKE_FORM_HTML: &str = r#"<form>
<p><b>Which models are safe to delete?</b> Ticked files are the evidence-backed tier.</p>
<fieldset>
<legend>Tier 1 — evidence says dead</legend>
<label><input type="checkbox" name="t1" value="mirai" checked> <code>qwen3.8-s/</code> 11.3 GiB</label>
<label><input type="checkbox" name="t1" value="lfm" checked> <code>LFM2.5-24B</code> 13.5 GiB</label>
<label><input type="checkbox" name="t1" value="bonsai"> <code>bonsai/</code> 39.0 GiB</label>
</fieldset>
<label>Notes <input type="text" name="notes" placeholder="Optional"></label>
<label>Count <input type="number" name="count" min="1" max="10" value="2"></label>
</form>"#;


/// The secret input the fake harness raises for `sudo` (title and message are its own).
pub fn secret_request() -> Request {
    Request {
        id: "sec1".into(),
        kind: RequestKind::Text { secret: true },
        title: "Sudo password".into(),
        detail: String::new(),
        subject: "The fake agent wants to run:\n\nsudo du -xh --max-depth=1 /".into(),
        waited: 3,
        expires_at: None,
        details: Vec::new(),
        prefill: String::new(),
        placeholder: String::new(),
    }
}

/// The form request `formquestion` raises; its HTML is loaded per request, live or fixture.
pub fn form_request() -> Request {
    Request {
        id: "fq1".into(),
        kind: RequestKind::Form,
        title: "Answer the form".into(),
        detail: String::new(),
        subject: String::new(),
        waited: 2,
        expires_at: None,
        details: Vec::new(),
        prefill: String::new(),
        placeholder: String::new(),
    }
}

/// The turns a named fixture shows (`--fixture <name>`).
pub fn named(name: &str) -> Option<(Vec<Turn>, Vec<Request>)> {
    match name {
        "showcase" => Some((vec![showcase()], vec![])),
        "ask" => Some((vec![plain(), running()], vec![approval()])),
        "quiz" => Some((vec![plain()], vec![question()])),
        "running" => Some((vec![plain(), running()], vec![])),
        "failed" => Some((vec![failed()], vec![])),
        "agents" => Some((vec![agents()], vec![])),
        "planned" => Some((vec![planned()], vec![])),
        "rich" => Some((vec![rich()], vec![])),
        "all" => Some((vec![plain(), showcase(), failed(), running()], vec![approval()])),
        _ => None,
    }
}

/// Settings → Computers without a server: this computer and three linked ones in the states the section draws (online
/// with agents running, offline a few hours, and one whose key changed). Times are relative to now, so a still reads the
/// same whenever it is taken.
pub(crate) fn computers() -> awui_client::ComputersResponse {
    let now_s = (crate::wall_ms() / 1000.0) as i64;
    serde_json::from_value(serde_json::json!({
        "self": { "name": "Desk", "enabled": true, "reachableOn": "tailscale", "port": 4790, "address": "100.64.0.7:4790",
                  "fingerprint": "3f9a0c1d2e4b5a6978c0d1e2f3a4b5c6d7e8f90112233445566778899aabbccd" },
        "computers": [
            { "id": "laptop01", "name": "Laptop", "nickname": null, "state": "online", "paused": false, "createdAt": now_s - 86_400, "lastSeen": now_s,
              "addresses": ["100.101.12.4:4790"], "runningTasks": 2, "fingerprint": "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f9", "protoVersion": 1,
              "grant": { "level": "run_agents", "folders": ["~/code", "~/src/awui"], "harnesses": [], "ceiling": null, "maxTasks": 4, "askFirst": false },
              "outboundOffer": "run_agents", "outboundLimit": null, "outboundGrant": { "level": "run_agents", "folders": ["~/code", "~/src/awui"], "harnesses": [], "ceiling": null, "maxTasks": 4, "askFirst": false } },
            { "id": "lab00002", "name": "Lab", "nickname": null, "state": "offline", "paused": false, "createdAt": now_s - 864_000, "lastSeen": now_s - 10_800,
              "addresses": ["192.168.1.40:4790"],
              "grant": { "level": "see_sessions", "folders": ["~/projects"], "harnesses": [], "ceiling": null, "maxTasks": null, "askFirst": false },
              "outboundOffer": "see_sessions", "outboundLimit": null, "outboundGrant": { "level": "see_sessions", "folders": ["~/projects"], "harnesses": [], "ceiling": null, "maxTasks": null, "askFirst": false } },
            { "id": "build003", "name": "Build box", "nickname": null, "state": "identity_changed", "paused": false, "createdAt": now_s - 2_592_000, "lastSeen": now_s - 600,
              "addresses": ["100.90.3.3:4790"],
              "grant": { "level": "full_control", "folders": ["~/ci"], "harnesses": [], "ceiling": null, "maxTasks": null, "askFirst": true },
              "outboundOffer": "full_control", "outboundLimit": null, "outboundGrant": { "level": "full_control", "folders": ["~/ci"], "harnesses": [], "ceiling": null, "maxTasks": null, "askFirst": true } }
        ],
        "pairing": null,
        "pending": [],
        "approvals": []
    }))
    .expect("a sample computers answer")
}

/// A code as `POST /api/computers/pairing` returns one, about ten minutes from `now_ms`.
pub(crate) fn pairing_code(now_ms: f64) -> awui_client::PairingResponse {
    awui_client::PairingResponse {
        code: "awui-link:1:Q2h4RGVzay4xMDAuNjQuMC43OjQ3OTAuM2Y5YTBjMWQyZTRiNWE2OTc4YzBkMWUyZjNhNGI1YzZkN2U4ZjkwMTEyMjMzNDQ1NTY2Nzc4ODk5YWFiYmNjZA.kP0".into(),
        expires_at: now_ms as i64 + 582_400,
        qr_png: None,
    }
}

/// The computer a redeemed sample code links: Desk, online, starting at See sessions as a joiner's grant does.
pub(crate) fn desk() -> awui_client::Computer {
    let now_s = (crate::wall_ms() / 1000.0) as i64;
    serde_json::from_value(serde_json::json!({
        "id": "desk0004", "name": "Desk", "nickname": null, "state": "online", "paused": false, "createdAt": now_s, "lastSeen": now_s,
        "addresses": ["100.64.0.7:4790"],
        "grant": { "level": "see_sessions", "folders": [], "harnesses": [], "ceiling": null, "maxTasks": null, "askFirst": false },
        "outboundOffer": "see_sessions", "outboundLimit": null, "outboundGrant": { "level": "see_sessions", "folders": [], "harnesses": [], "ceiling": null, "maxTasks": null, "askFirst": false }
    }))
    .expect("a sample computer")
}

/// A computer approved from an incoming request, as the server would answer it.
pub(crate) fn from_request(r: &awui_client::NearbyRequest) -> awui_client::Computer {
    let mut c = desk();
    c.id = r.fingerprint.chars().take(8).collect();
    c.name = r.name.clone();
    c
}
