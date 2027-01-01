//! The Phase 0 demo screen for the Rune kit: a left inbox, a streaming chat, and a right column
//! of motion demos. See README.md for the inventory and the measured verdicts.

#![forbid(unsafe_code)]
// The app has no console of its own; run from a terminal with arguments it still answers there (`native::prepare`).
#![cfg_attr(windows, windows_subsystem = "windows")]

pub use awui_view::{fold, model, session};
use awui_view::context_panel;
mod chat_page;
mod chat_ui;
mod harness_mark;
mod appearance_ui;
pub(crate) mod appearance_state;
mod request_ui;
mod fallback_ui;
#[cfg(test)]
mod idle_tests;
#[cfg(test)]
mod fallback_tests;
mod composer_images;
mod composer_keys;
mod composer_send;
mod voice_capture;
mod voice_playback;
mod voice_ui;
mod watched;
mod running_send_menu;
mod composer_pulse;
mod sliding_indicator;
mod composer_ui;
mod rotation_ui;
mod picker_pour;
mod frontier_ui;
mod picker_ui;
mod start_extras_ui;
mod queue_ui;
mod mention_ui;
mod prompt_ui;
mod guest_ui;
mod bot_memory_ui;
mod starter_team_ui;
mod attachment_drafts;
mod stash_ui;
mod chain_ui;
mod context_ui;
mod agent_transcript_ui;
mod job_ui;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod perf_bench_tests;
#[cfg(test)]
mod composer_prompts_tests;
#[cfg(test)]
mod open_chats_tests;
#[cfg(test)]
mod composer_keys_tests;
#[cfg(test)]
mod keys_tests;
#[cfg(test)]
mod dialogs_a_tests;
#[cfg(test)]
mod guest_share_tests;
#[cfg(test)]
mod pinned_page_tests;
#[cfg(test)]
mod motion_fold_tests;
#[cfg(test)]
mod motion_arrival_tests;
#[cfg(test)]
mod motion_loop_tests;
#[cfg(test)]
mod effort_slider_tests;
#[cfg(test)]
mod bot_team_tests;
#[cfg(test)]
mod room_members_tests;
#[cfg(test)]
mod routines_more_tests;
#[cfg(test)]
mod memory_tests;
#[cfg(test)]
mod overflow_geometry_tests;
mod text_overflow;
#[cfg(test)]
mod polish_icons_tests;
#[cfg(test)]
mod polish_settings_tests;
#[cfg(test)]
mod polish_sidebar_tests;
#[cfg(test)]
mod polish_start_tests;
#[cfg(test)]
mod setup_ui_tests;
#[cfg(test)]
mod start_extras_tests;
#[cfg(test)]
mod agents_runtime_tests;
#[cfg(test)]
mod reading_tools_tests;
#[cfg(test)]
mod long_answer_tests;
#[cfg(test)]
mod long_run_tests;
#[cfg(test)]
mod lanes_tests;
#[cfg(test)]
mod chat_actions_tests;
#[cfg(test)]
mod read_aloud_tests;
#[cfg(test)]
mod chat_thought_tests;
#[cfg(test)]
mod chat_interim_tests;
#[cfg(test)]
mod chat_request_tests;
#[cfg(test)]
mod chat_notice_tests;
#[cfg(test)]
mod chat_process_tests;
#[cfg(test)]
mod settings_rest_tests;
#[cfg(test)]
mod appearance_tests;
mod appearance_scene;
#[cfg(test)]
#[path = "unified_sidebar_tests.rs"]
mod unified_sidebar_tests;
mod context_details;
mod effort;
mod classic_sidebar;
#[cfg(test)]
mod classic_sidebar_tests;
#[cfg(test)]
mod classic_identity_proof;
#[cfg(test)]
mod header_tools_tests;
#[cfg(test)]
mod header_identity_tests;
#[cfg(test)]
mod toasts_tests;
#[cfg(test)]
mod prompt_bubble_parity_tests;
#[cfg(test)]
mod usage_notify_tests;
#[cfg(test)]
mod palette_tests;
#[cfg(test)]
mod request_keys_tests;
#[cfg(test)]
mod file_viewer_tests;
#[cfg(test)]
mod file_preview_tests;
#[cfg(test)]
mod document_tests;
#[cfg(test)]
mod added_lines_tests;
#[cfg(test)]
mod project_search_tests;
#[cfg(test)]
mod line_mark_tests;
#[cfg(test)]
mod code_actions_tests;
#[cfg(test)]
mod markdown_tests;
#[cfg(test)]
mod stream_fade_tests;
#[cfg(test)]
mod tool_body_tests;
#[cfg(test)]
mod diff_tests;
#[cfg(test)]
mod script_tests;
#[cfg(test)]
mod skin_tests;
#[cfg(test)]
mod todo_plan_tests;
#[cfg(test)]
mod agents_tests;
#[cfg(test)]
mod job_tests;
#[cfg(test)]
mod git_ui_tests;
#[cfg(test)]
mod pane_fixes_tests;
#[cfg(test)]
mod status_stack_tests;
#[cfg(test)]
mod island_tests;
#[cfg(test)]
mod v13_stream_tests;
#[cfg(test)]
mod v13_review_git_tests;
#[cfg(test)]
mod v20_settings_tests;
#[cfg(test)]
mod v14_github_tests;
#[cfg(test)]
mod v12_worker_plan_tests;
#[cfg(test)]
mod timing_tests;
#[cfg(test)]
mod context_panel_tests;

mod fixture;
mod diff_ui;
mod header_tools;
mod header_ui;
#[cfg(test)]
mod layout_rail_tests;
#[cfg(test)]
mod chips_fit_tests;
#[cfg(test)]
mod polish2_tests;
mod menus_ui;
mod palette_ui;
mod browse_ui;
mod project_search_ui;
mod session_nav;
mod tab_state;
mod controls;
mod find_ui;
mod team_ui;
mod room_ui;
#[cfg(test)]
mod room_request_tests;
#[cfg(test)]
mod terminal_regression_tests;
#[cfg(test)]
mod v05_followup_tests;
mod room_request_ui;
mod room_actions_ui;
mod room_members_ui;
mod routines_ui;
mod memory_ui;
mod rename_ui;
mod compare_ui;
mod race_ui;
mod desktop;
mod ripple;
mod instances_ui;
mod launch_ui;
mod lanes;
mod agents_list_ui;
mod agent_shelf_ui;
mod computers_ui;
mod remote_ui;
mod pairing_ui;
mod pair_phone_ui;
mod snooze_ui;
mod settings_ui;
mod fallback_settings_ui;
mod tool_cards_ui;
#[cfg(test)]
mod fallback_settings_tests;
mod agents_ui;
mod acp_ui;
mod awui_harness_ui;
mod settings_search;
mod invitations_ui;
mod connectors_ui;
mod shortcuts_ui;
mod limits_ui;
mod usage_ui;
#[cfg(test)]
mod usage_parity_tests;
mod dashboard_ui;
#[cfg(test)]
mod dashboard_tests;
mod git_panel_ui;
mod github_ui;
mod review_threads_ui;
mod worker_plan_ui;
mod render_ui;
mod pinned_page_ui;
mod clocks;
mod completion;
mod gesture_motion;
mod indicator;
mod island_ui;
mod sheet_pour;
mod image_store;
#[cfg(test)]
mod image_tests;
mod term_paint;
mod terminal_ui;
mod sidebar_ui;
#[path = "sidebar_unified.rs"]
mod unified_sidebar;
mod code_picture;
mod code_ui;
mod file_preview_ui;
mod document_ui;
mod inbox;
mod popout;
mod prefs;
mod feed;
mod frames;
mod performance;
mod icons;
mod theme;
mod theme_menu;
#[cfg(test)]
mod theme_menu_tests;
mod theme_editor;
#[cfg(test)]
mod theme_editor_tests;
mod toasts;
mod ui;
mod term;
mod start_ui;
mod splash_ui;
mod setup_ui;
#[cfg(test)]
mod splash_tests;
mod workspace_ui;
mod worktree_ui;
mod project_icon_ui;

mod side_ui;
mod side_tabs_ui;
mod dialog;
mod handoff_ui;
mod r2;
mod model_catalogue;
mod timeline_ui;
mod turn_actions;
mod second_opinion_ui;
mod prompt_actions;
mod tool_body;
mod script_ui;
mod output_ui;
#[cfg(test)]
mod output_ui_tests;
#[cfg(test)]
mod radius_parity_tests;
#[cfg(test)]
mod backdrop_parity_tests;
#[cfg(test)]
mod small_action_tests;
#[cfg(test)]
mod composer_parity_tests;
#[cfg(test)]
mod composer_rotation_tests;
#[cfg(test)]
mod composer_orbit_tests;
#[cfg(test)]
mod composer_pulse_tests;
mod code_ui_actions;
mod markdown_ui;
mod transcript_nav;
mod find_exact;
mod find_earlier;
mod reading_scene;
mod restore_notice;
mod transcript_rows;
mod arrivals;
mod fold_give;
mod context_sweep;
mod scroll_memory;
mod zoom;
#[cfg(test)]
mod zoom_tests;
mod open_chats_ui;
mod tab_browser;
#[cfg(test)]
mod tab_drag_tests;
#[cfg(test)]
mod tab_marks_tests;
#[cfg(test)]
mod tab_keys_tests;
#[cfg(test)]
mod tab_restore_tests;
#[cfg(test)]
mod poll_wake_tests;
#[cfg(test)]
mod motion_flight_tests;
#[cfg(test)]
mod motion_pane_tests;
#[cfg(test)]
mod motion_presence_tests;
#[cfg(test)]
mod press_feedback_tests;

use awui_client::ApiError;
use awui_view::settings::SettingsDraft;
use std::sync::atomic::Ordering;
use std::sync::OnceLock;
use std::time::Duration;

use rune::{AppSpec, Cx, El, Key, KeyEvent, LoopSpec, TextEdit, Tx, Waker};
use rune_kit::{Kit, PaletteSeed};

use crate::feed::{Message, Row};
use crate::model::{Request, Todo, Turn};
use crate::theme::Theme;

thread_local! {
    /// Where the transcript last scrolled: a wall-clock instant, since `El::on_scroll_offset`
    /// hands out no app state. The blur gate needs it to drop the blur while a scroll settles.
    /// Per-thread like `ui::NARROW`: each runtime builds and polls on its own thread, so a
    /// process-wide cell let parallel runtimes (the test suite) overwrite each other's viewport.
    static SCROLL_AT_MS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// How far the transcript is from its end, in points: the scroll handler has no state, so it leaves this for the tick.
    static FROM_END: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
    /// The transcript's current vertical scroll offset in points, separate from the distance to its tail: the tab restore
    /// reads it, while the reading tools take their geometry from `memo::window_layout*` (points after the scroll) and
    /// subtract nothing.
    pub(crate) static TRANSCRIPT_OFFSET_Y: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
    /// Which native transcript last reported a viewport position, not which tab is currently selected.
    static VIEWPORT_NATIVE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

fn note_viewport_native(native: Option<&str>) {
    VIEWPORT_NATIVE.with(|current| {
        let mut current = current.borrow_mut();
        if current.as_deref() != native { *current = native.map(ToOwned::to_owned); }
    });
}

fn viewport_belongs_to(native: &str) -> bool {
    VIEWPORT_NATIVE.with(|current| current.borrow().as_deref() == Some(native))
}

/// The wall clock in epoch ms: the inbox's ages and snoozes are read against it.
/// The chat facts the cold-resume hint weighs: when it last did anything, its cache usage, the context its next prompt
/// carries, and whether its harness can compact. The device's "Don't ask again" is read when the hint is drawn.
fn cold_input(value: &serde_json::Value, items: &[awui_view::turns::ChatItem]) -> awui_view::cold_resume::ColdResumeInput {
    awui_view::cold_resume::ColdResumeInput {
        last_activity_at: awui_view::cold_resume::last_activity(items),
        usage: value.get("usage").cloned().and_then(|usage| serde_json::from_value(usage).ok()),
        context_tokens: value.get("context").and_then(|context| context.get("tokens")).and_then(serde_json::Value::as_f64),
        supports_compact: value.get("capabilities").and_then(|caps| caps.get("supportsCompact")).and_then(serde_json::Value::as_bool).unwrap_or(false),
        off: false,
        now: None,
    }
}

fn wall_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_millis() as f64)
}

/// This machine's offset from UTC in milliseconds, read once (a "resets 5pm" is the person's own 5pm).
/// A daylight-saving change while the window is open is not followed; the card's time is a courtesy, the server's is exact.
fn local_offset_ms() -> f64 {
    static OFFSET: OnceLock<f64> = OnceLock::new();
    *OFFSET.get_or_init(|| awui_desktop::native::utc_offset_secs() as f64 * 1000.0)
}

/// A recorded chat whose last reply is a usage-limit error naming its reset, for the recovery card's stills.
fn limit_record() -> String {
    serde_json::json!({
        "status": "idle",
        "title": "Refactor the session list",
        "items": [
            {"at": 1796703001696u64, "id": "u1", "kind": "user", "text": "Split the sidebar's session list into its own module."},
            {"at": 1796703001713u64, "endedAt": 1796703001954u64, "id": "a1", "kind": "assistant", "model": "claude-sonnet-5-5", "streaming": false, "text": "", "thinking": "", "error": "You've hit your limit · resets 11pm"}
        ],
        "pending": []
    })
    .to_string()
}

fn millis_now() -> u64 {
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

/// The same monotonic clock the player and synthetic frame use, in seconds.
pub(crate) fn millis_now_seconds() -> f64 { millis_now() as f64 / 1000.0 }

/// Keep held unified rows stable while a pointer or keyboard action is still in progress.


/// How far in the first and last stops sit: the 30 px track's half height (`.effort-track`'s `--inset`), so the
/// bead at either end stays inside the pill.
const EFFORT_INSET: f32 = 15.0;

/// The slider's stop centres on a track `width` wide, one per level weakest first, spread evenly between the
/// insets as the web's `stopX` spreads them. A list of one still draws two ends.
fn effort_stops(count: usize, width: f32) -> Vec<f32> {
    (0..count.max(2)).map(|i| effort_stop_x(count, width, i)).collect()
}

/// One stop's centre, the last one for an index past the end.
fn effort_stop_x(count: usize, width: f32, stop: usize) -> f32 {
    let last = count.max(2) - 1;
    EFFORT_INSET + (width - EFFORT_INSET * 2.0) * stop.min(last) as f32 / last as f32
}
const EFFORT_LABELS: [&str; 5] = ["none", "low", "medium", "high", "max"];

/// One approval card in the stack.
#[derive(Clone, Debug)]
struct Approval {
    id: u32,
    title: String,
    detail: String,
}

/// A prompt in the queue.
#[derive(Clone, Debug)]
struct Queued {
    id: String,
    text: String,
    /// Steering reaches the running harness first; follow-ups wait their turn after it.
    steering: bool,
}

/// A source read finishes on its worker and keeps its request identity, so rapid file switches
/// cannot replace a newer pane with a late answer. The server owns the path and byte bound.
struct FileRead {
    chat: Option<String>,
    seq: u64,
    result: Result<awui_client::FileView, String>,
}

/// One file or review pane at a time ensures every opener has a close and never overlaps the rail.
enum FileOpen {
    File(code_ui::FilePane),
    Document(document_ui::DocumentState),
    Review,
    Github,
    Terminal,
}

/// A code fence's command result. Only the server supplies exit state and command output.
#[derive(Debug, Default)]
struct CodeRun {
    command: String,
    running: bool,
    result: Option<serde_json::Value>,
    error: Option<String>,
    rx: Option<std::sync::mpsc::Receiver<(String, Result<serde_json::Value, String>)>>,
}

/// The newest turn's work recap as last made, and what it was made from (`State::recap`).
#[derive(Default)]
struct RecapRead {
    revision: Option<u64>,
    workspace: String,
    memory: awui_view::work_recap::FactsMemory,
    recap: Option<std::rc::Rc<awui_view::work_recap::ComposeRecap>>,
}

struct State {
    theme: Theme,
    kit: Kit,
    /// Accepted server appearance settings and the conversation-only text kit.
    pub(crate) appearance: appearance_state::Appearance,
    pub(crate) chat_kit: Kit,
    pub(crate) theme_rx: Option<(u64, std::sync::mpsc::Receiver<Result<awui_client::ServerTheme, String>>)>,
    pub(crate) theme_seq: u64,
    rows: Vec<Row>,
    messages: Vec<Message>,
    /// The chat as the real transcript draws it (`chat_ui`): turns, and what waits on a person.
    turns: Vec<Turn>,
    /// The turns currently drawn, kept for the ledger's content compare (an append bumps one
    /// turn's revision; a replaced or reordered record re-keys every row).
    turns_drawn: Vec<Turn>,
    /// Whose page those are, and the pages of the other open tabs (`chat_page`).
    page_chat: Option<String>,
    pages: Vec<chat_page::ChatPage>,
    /// While a chat opens: the tab shown before it, and whether its own came back from history. A failed open undoes both.
    open_from: Option<(Option<String>, bool)>,
    /// Pure row bookkeeping for the virtual transcript: per-turn start indices and content
    /// revisions (`scroll_memory::TurnLedger`), never a second transcript.
    ledger: scroll_memory::TurnLedger,
    /// Bumped when a non-server fixture is replaced, so even same-turn ids are separate scopes.
    /// The same record grouped by the web's turn rules (`fold::Folded::source`), for the ported readers: find in chat and
    /// the chapters. Empty for a demo scene, whose drawn turns have no record behind them. Watched: the work recap is
    /// read again only when the turns changed.
    source: watched::Watched<Vec<awui_view::turns::Turn>>,
    recap_read: std::cell::RefCell<RecapRead>,
    /// Delegated runs the chat drives right now (`job-progress.ts`), for the status stack's job row.
    jobs: Option<awui_view::job_progress::JobProgress>,
    /// Background task rows come from the record directly, before presentation drops plans.
    background_jobs: Vec<awui_view::model::BackgroundJob>,
    /// The record's items as the typed protocol reads them (`fold::Folded::items`), for the ported selectors.
    chat_items: Vec<awui_view::turns::ChatItem>,
    /// What the last fold kept for a streamed tail item (`fold::FoldCache`).
    fold_cache: fold::FoldCache,
    /// The open chat's project folder, so recap paths read relative to it as the web's do.
    workspace_path: String,
    /// What the cold-resume hint reads from the open chat (`cold-resume.ts`); the clock is applied when it is drawn.
    cold: Option<awui_view::cold_resume::ColdResumeInput>,
    /// The server's appointment to send "continue" for this chat (`continueAt`, epoch ms), if one is set.
    continue_at: Option<f64>,
    /// This device's own choices ("Don't ask again"), kept beside the client rather than in the server's config.
    prefs: prefs::Prefs,
    requests: Vec<Request>,
    /// Typed answers, denial notes and form controls, scoped per request id (`request_ui`): a different
    /// request never inherits another's text, and a secret never leaves the in-memory field.
    request_drafts: request_ui::Drafts,
    /// Usage-limit offers: a chat and its in-flight answer, cleared on a chat switch.
    fallback: fallback_ui::FallbackState,
    /// Form fetches in flight, keyed by request id; one thread each, the reply folded in `poll`.
    form_rx: std::collections::HashMap<String, std::sync::mpsc::Receiver<request_ui::FormSource>>,
    /// Which folds are open, by key: a process card, a call, a thought.
    open: std::collections::HashSet<String>,
    /// The folds a press is bouncing open or shut (`fold_give`), and each open body's last height.
    gives: fold_give::Gives,
    /// Prompts waiting for the run to settle, in the order they will be sent.
    queued: Vec<Queued>,
    queue_arrivals: std::collections::HashMap<String, String>,
    /// The live queue's two fields, for exact index operations and reversals back to the same server state.
    queue: awui_api::QueueState,
    /// The one queue edit being made; all other queued controls stay read-only until the server confirms it.
    queue_busy: bool,
    queue_hover: Option<usize>,
    queue_focus: Option<usize>,
    /// The single queue request in flight; another press never races its whole-list replace.
    queue_rx: Option<std::sync::mpsc::Receiver<(u64, Result<awui_api::QueueState, String>)>>,
    /// Each chat's commands on their way to its server, in order (`lanes.rs`).
    lanes: lanes::Lanes,
    /// The code block a picture is being taken of.
    code_picture: Option<code_picture::Shot>,
    queue_serial: u64,
    /// `StatusStack`'s recoverable lost edit notice. It stays until dismissed, unlike a transient toast.
    lost_queue_notice: bool,
    /// The chat that owns `lost_queue_notice`, as the web's `Composer key={chatId}` owns its lost state.
    lost_queue_chat: Option<String>,
    /// A not-yet-run message's draft and kind. It is never a transcript turn.
    queue_edit: Option<queue_ui::QueueEdit>,
    /// The agent's checklist, drawn as the stack's Todos row.
    todos: Vec<Todo>,
    /// A run is going: the composer offers Steer, Follow-up and Stop.
    working: bool,
    /// The chat is compacting its context: the thread's end wears the live line until the
    /// divider item lands (`Conversation.tsx` `CompactionLive`).
    compacting: bool,
    /// Background notices, newest in front.
    toasts: toasts::Stack,
    /// The open chats the tab strip names: the server's sessions when live, the demo's own
    /// three otherwise.
    tabs: Vec<String>,
    /// Under `--live`, the sidebar row each tab shows (parallel to `tabs`).
    tab_rows: Vec<usize>,
    /// The canonical session id behind each tab, so a new live chat id cannot detach it.
    tab_ids: Vec<String>,
    tab_lifecycle: tab_state::TabLifecycle,
    tab_controls: tab_browser::Controls,
    /// The sidebar's refresh: a thread reads the listing every few seconds and sends it here.
    rows_rx: Option<std::sync::mpsc::Receiver<awui_view::session_groups::SessionsOverview>>,
    /// Second launches of the desktop app (`desktop.rs`), and whether the window is in front (notifications wait for it not to be).
    popouts: popout::Popouts,
    activations: Option<std::sync::mpsc::Receiver<awui_desktop::single_instance::Activation>>,
    /// The tray's menu picks (`desktop::TRAY_ACTS`), taken on the first poll: the tray starts after the state.
    tray_acts: Option<std::sync::mpsc::Receiver<desktop::TrayAct>>,
    pub window_focused: bool,
    /// config.yml's `sidebar_layout: inbox`: one sidebar for every agent, until this device's own switch is touched.
    pub inbox_by_default: bool,
    /// The first run's questions over the whole window (setup_ui.rs).
    pub setup: setup_ui::Setup,
    /// config.yml's `status_place` (the bootstrap's `ui.statusPlace`, then whatever Settings saves): where the status stack sits.
    pub status_place: awui_api::StatusPlace,
    /// What Enter and the running send do while the agent works (else Steer).
    pub followup_mode: Option<awui_api::FollowupMode>,
    /// config.yml's `breakdown:` globs (the bootstrap's `breakdown`), for the race card's pile chip; `None` until read uses awui-view's defaults.
    pub breakdown_rules: Option<awui_view::breakdown::BreakdownRules>,
    /// The open chat on a real server: its record, its stream and its sends (`--live`).
    session: Option<session::Session>,
    /// One explicit context-rotation request, with enough source identity to discard a late reply.
    rotation: Option<rotation_ui::Rotation>,
    rotation_serial: u64,
    /// The server's address under `--live`, and the sidebar row whose chat is open.
    base: Option<String>,
    open_row: Option<usize>,
    draft: TextEdit,
    /// Keyboard focus sits anywhere inside the composer card (the web's `:focus-within`), for its focus ring.
    composer_focus: bool,
    /// The composer's staged attachments, send mode helpers, and last-attempt bookkeeping (`composer_send.rs`).
    composer: composer_send::ComposerSend,
    /// Voice dictation: the composer mic button, recording strip, upload and Settings → Voice rows (`voice_ui.rs`).
    voice: voice_ui::VoiceState,
    /// ↑/↓ prompt-recall state (`awui-view::prompt_history`), and whether the composer is open for list continuation.
    recall: Option<awui_view::prompt_history::Recall>,
    /// The `@`/`#`/`/`/`$` menu state for the composer (mention_ui.rs).
    mention: mention_ui::MentionState,
    /// The suggested prompts put away with Escape, by chat.
    declined_suggestions: awui_view::suggestion::Declined,
    /// Last draft whose leading token decided the menu kind: on a change the dismissal resets.
    mention_seed: String,
    /// A fixture-only hint that the in-flight run can be steered/followed-up (a real session answers from its record).
    fixture_steer: bool,
    /// A scene's one-shot scroll into view (a row below the Settings fold brought into its still), drained by poll.
    scene_scroll: Option<String>,
    /// A scene's one-shot scroll into view in another container (the transcript's picture row, for a
    /// still that must show what the composer's stick-to-end would otherwise leave above the fold).
    scene_into: Option<(String, String)>,
    scene_config: Option<fn(&mut State, serde_json::Value)>,
    scene_delivery: Option<f64>,
    /// The synthetic stream's clock: which answer is filling, and when the next turn may start.
    player: feed::Player,
    /// The tool card's body is open.
    card_open: bool,
    /// The chat's tool row is open (the transcript's own spring disclosure).
    tool_open: bool,
    /// The spike panel on the right (F9): every spike-only demo lives there, closed by default.
    spike_open: bool,
    /// The Active work card, opened only explicitly (`context_ui`).
    ctx_motion: gesture_motion::Motion,
    ctx_open: bool,
    /// Whether Context, rather than a mounted work pane, transiently owns the desktop right slot.
    ctx_selected: bool,
    /// An explicit small-screen modal, separate from the saved desktop request.
    ctx_sheet: bool,
    /// The actual stack height measured independently of its clipped scroller, including its 12px insets.
    ctx_content_h: f32,
    /// The command palette (Ctrl+K): its search, the chosen row, and whether it is up.
    palette_open: bool,
    shortcuts_open: bool,
    /// The shortcut sheet's filter box (`ShortcutSheet.tsx`'s query): narrows the table by label or key.
    shortcuts_query: TextEdit,
    /// The status island above the composer: open or shut, and what it is telling just now.
    island: island_ui::IslandUi,
    /// Which of the dock's rows beside the composer card it last laid out (`composer_ui::dock_rows`, hashed): a row
    /// coming or going is no resize of the card's, so the dock lands at once instead of gliding.
    dock_rows_seen: u64,
    /// Last laid-out dock height and whether the next height target leaves fast (no spring).
    dock_height_seen: f32,
    /// Draft length from the last view: text getting shorter selects the quick height exit on the next change.
    draft_text_seen: usize,
    dock_shrink_seen: bool,
    /// The pointer is over the transcript's stage: the jump button waits out of sight on a desk until then.
    stage_hover: bool,
    /// The server-backed Active work sections (tasks, side chats, comparisons, opinions, review comments) for the open chat,
    /// the chat they were read for, when, and the worker reading them now.
    work: awui_view::work::WorkView,
    work_chat: Option<String>,
    work_at: u64,
    work_rx: Option<std::sync::mpsc::Receiver<(String, awui_view::work::WorkView)>>,
    /// Where an Active-work row that is not a plain chat goes: a side chat's live chat, read with the cards.
    pub worker_plan: worker_plan_ui::PlanEditor,
    worker_plan_menu: Option<String>,
    /// The review comments view or the existing file-diff view; exactly one owns the slot.
    view_comments: bool,
    /// A scripted scene's visual override; ordinary layout decisions use the web's saved/manual state below.
    sidebar_pref: Option<bool>,
    /// Web `sidebarCollapsed`: a manual hide stays across widths and process restarts.
    sidebar_collapsed: bool,
    /// A deliberate narrow reopen lasts only until the next window-media transition.
    opened_while_narrow: bool,
    /// The phone drawer (`drawerOpen` in App.tsx): never persisted, closed by default.
    drawer_open: bool,
    /// The last window-media auto-fold state, to reset `opened_while_narrow` on a breakpoint crossing.
    sidebar_auto_range: Option<bool>,
    /// Expanded sidebar width, saved per browser after an intentional resize (`None` uses the 292 px default).
    /// Done-page size in the unified inbox, starting with the web's first twelve completed sessions.
    pub done_limit: usize,
    pub sidebar_width: Option<f32>,
    /// The server settings this window has applied from its draft (loaded at boot and on save):
    /// the font choice it last handed the text system, the chat column's width, and whether the
    /// sidebar folds itself away in narrow windows. Defaults match a fresh server.
    font_system: bool,
    chat_width_px: f32,
    autocollapse: bool,
    /// The boot settings read has been kicked off (it lands through the same reply as the dialog's).
    settings_kicked: bool,
    /// A sidebar open/close tween in flight: the view keeps the full sidebar mounted inside
    /// Rune's layout-animated frame until the frame reports that animation settled.
    sidebar_animating: bool,
    find: find_ui::FindState,
    /// The query's exact tool hit, separate from the turn list the count shows.
    find_hit: Option<find_exact::Target>,
    /// The transcript is scrolled away from its end: the "Scroll to end" pill shows.
    scrolled_up: bool,
    /// The reader has left the transcript's very end: the prompt bar shows only then (`transcript_nav::sticky`).
    off_tail: bool,
    rename: rename_ui::RenameState,
    rename_rx: Option<std::sync::mpsc::Receiver<rename_ui::Reply>>,
    compare: compare_ui::CompareState,
    compare_rx: Option<std::sync::mpsc::Receiver<compare_ui::Reply>>,
    side: side_ui::SideState,
    /// Watched: the unified sidebar places its rows again only when the listing changed (`sidebar_unified::signatures`).
    sessions: watched::Watched<awui_view::session_groups::SessionsOverview>,
    side_question: side_ui::Question,
    /// Retry/edit/copy state for the transcript's own prompt and answer actions.
    transcript: prompt_actions::TranscriptActions,
    /// JSON tree fold paths, namespaced per tool call so equal property names do not share state.
    json_toggled: std::collections::HashSet<String>,
    json_whole: std::collections::HashSet<String>,
    /// A shell fence's pending run reply, keyed by its code panel.
    code_runs: std::collections::HashMap<String, CodeRun>,
    /// Which tool call's complete retained output the full-output sheet names.
    output_full: Option<String>,
    turn_menu: Option<(bool, String)>,
    /// The turn whose end-Retry was already pressed, until its ending settles (the web disables it then).
    turn_retry_sent: Option<String>,
    /// This chat's second opinions (awui's own records), loaded for the chat that owns them.
    opinions: Vec<awui_api::SecondOpinion>,
    opinions_chat: Option<String>,
    /// Bumps whenever `opinions` changes, so answer rows re-memo with their cards.
    opinions_version: u64,
    /// When the current chat was first applied; its opinions load once the chat has settled.
    opinions_seen_at: f64,
    opinions_fetching: bool,
    /// The second-opinion ask sheet, collecting harness + question (web: `SecondOpinionDialog`).
    opinion_ask: Option<crate::second_opinion_ui::OpinionAsk>,
    pending_open_url: Option<String>,
    /// Review reads are per chat and edit set: another chat never inherits their threads.
    review_chat: Option<String>,
    review_signature: String,
    review_marks: awui_view::review::OriginMarks,
    review_refresh_rx: Option<std::sync::mpsc::Receiver<(String, Result<(Vec<awui_api::ReviewThread>, awui_view::review::OriginMarks), String>)>>,
    pub(crate) timeline: timeline_ui::Timeline,
    handoff: handoff_ui::Handoff,
    /// The computer whose continue-on catalogue is already read (one read per computer), and
    /// whether a bring-back is in flight.
    pub(crate) handoff_catalog_read_for: Option<String>,
    pub(crate) bring_back_busy: bool,
    handover: handoff_ui::Handover,
    ops: r2::Operations,
    harnesses: Vec<awui_api::HarnessStatus>,
    /// The Races room (`race_ui`) and its one request in flight.
    races: race_ui::RaceState,
    race_rx: Option<std::sync::mpsc::Receiver<race_ui::Reply>>,
    palette: TextEdit,
    palette_sel: usize,
    nav: session_nav::SessionNav,
    nav_reply: Option<std::sync::mpsc::Receiver<session_nav::Reply>>,
    nav_reply_tx: std::sync::mpsc::Sender<session_nav::Reply>,
    pending_copy: Option<String>,
    /// What the pending copy reports when it lands ("Copied chat link" vs the resume command's).
    copy_label: Option<String>,
    /// Distinguishes one fixture from the next when row ids repeat during a scene replace.
    fixture_serial: u64,
    /// Per-native-session scroll restoration applies once after the new layout mounts.
    pending_scroll: Option<(String, Option<f64>)>,
    memento_session: Option<String>,
    /// The Settings dialog: whether it is up, the section shown, and the switches it keeps for this window.
    settings: settings_ui::SettingsState,
    /// Settings → Computers: the linked computers, their editors and the pairing sheet (`computers_ui`, `pairing_ui`).
    computers: computers_ui::ComputersState,
    /// The Pair-a-phone dialog (`pair_phone_ui`): bootstrap sign-in URLs, refreshed on open.
    pair_phone: pair_phone_ui::PairPhone,
    /// Settings → Invitations: limited sign-in links and the one the last create showed once (`invitations_ui`).
    invitations: invitations_ui::InvitationsState,
    /// The open chat's link to the computer it lives on, and the start screen's target (`remote_ui`).
    remote: remote_ui::RemoteLink,
    remote_rx: Option<std::sync::mpsc::Receiver<remote_ui::RemoteReply>>,
    usage: usage_ui::UsageState,
    /// The agent dashboard (`dashboard_ui.rs`): the All work board over the same overview.
    dashboard: dashboard_ui::DashboardState,
    github: github_ui::GithubState,
    review_ui: review_threads_ui::ReviewState,
    review_rx: Option<std::sync::mpsc::Receiver<review_threads_ui::ReviewReply>>,
    render_ui: render_ui::RenderState,
    /// The open pinned Team page's dialog (`pinned_page_ui.rs`).
    pinned_page: pinned_page_ui::PinnedPageState,
    git_ui: git_panel_ui::GitUi,
    render_rx: Option<std::sync::mpsc::Receiver<render_ui::PinReply>>,
    /// The transcripts' and composer's pictures: one bounded decode worker and cache keyed by the
    /// server's image id (`image_store.rs`), and the full-size viewer it opens.
    images: image_store::Store,
    image_viewer: Option<image_store::Viewer>,
    /// A delegated run's transcript sheet (`agent_transcript_ui.rs`): the open run and its read.
    agent_panel: Option<agent_transcript_ui::Panel>,
    agent_panel_rx: Option<agent_transcript_ui::Rx>,
    /// The chat whose pictures the store holds: a different chat clears it, as a new mount would.
    images_chat: Option<String>,
    /// When the transcript's pictures were last asked for (the walk is not per frame).
    images_sync_at: f64,
    term: terminal_ui::TermState,
    term_rx: Option<std::sync::mpsc::Receiver<Result<term::transport::TermHandle, String>>>,
    /// The linked computers a terminal may open on, read when the pane opens (`GET /api/computers`).
    term_targets_rx: Option<std::sync::mpsc::Receiver<Vec<terminal_ui::ComputerTarget>>>,
    github_rx: Option<std::sync::mpsc::Receiver<(&'static str, github_ui::Read)>>,
    github_pr_rx: Option<std::sync::mpsc::Receiver<github_ui::PrReply>>,
    github_tour_rx: Option<std::sync::mpsc::Receiver<github_ui::PrReply>>,
    settings_rx: Option<std::sync::mpsc::Receiver<settings_ui::SettingsMsg>>,
    /// Connector reads may finish after Settings Save; they own no editable settings state.
    mcp_rx: Option<std::sync::mpsc::Receiver<settings_ui::McpRead>>,
    /// Settings → Agents' Check again: the harness asked, and its fresh row or why the ask failed.
    check_rx: Option<std::sync::mpsc::Receiver<(String, Result<awui_client::HarnessStatus, String>)>>,
    /// Settings → Awui harness: the provider read or save (only one at a time).
    awui_rx: Option<std::sync::mpsc::Receiver<awui_harness_ui::Reply>>,
    /// Settings → ACP agents: the Add form's registry read, and each saved agent's Test.
    acp_rx: Option<std::sync::mpsc::Receiver<acp_ui::Reply>>,
    role_models_rx: Option<std::sync::mpsc::Receiver<(String, Result<awui_api::ModelCatalog, String>)>>,
    /// Compare's chart: the catalogue's scores (frontier_ui.rs).
    scores: frontier_ui::Scores,
    /// The tool-card Test's answer, while one is out.
    probe_rx: Option<std::sync::mpsc::Receiver<Result<awui_api::NormalizerProbe, String>>>,
    usage_rx: Option<std::sync::mpsc::Receiver<(u32, Result<serde_json::Value, String>, Result<serde_json::Value, String>)>>,
    /// The wall second the running calls' stopwatches were last drawn at.
    stopwatch_second: u64,
    /// One file or review pane owns the Active work panel's slot, never both at once.
    file_open: Option<FileOpen>,
    /// Measured main chat width and per-pane slot widths from the last layout, for handler bounds.
    main_width_for_panes: f32,
    pane_drawn: [f32; 5],
    review_pane: code_ui::ReviewPane,
    file_rx: Option<std::sync::mpsc::Receiver<FileRead>>,
    file_request: u64,
    file_truncated: bool,
    /// The chat owning an outstanding file read; it gates both stale answers and refresh fetches.
    file_request_chat: Option<String>,
    /// The viewer's Go to file search, Code/Preview toggle and image fetch.
    file_viewer: code_ui::ViewerState,
    file_preview: file_preview_ui::FilePreviewState,
    project_files: Option<Vec<String>>,
    files_rx: Option<std::sync::mpsc::Receiver<(u64, Option<Vec<String>>)>>,
    files_request: u64,
    /// The sidebar's inbox (`inbox.rs`): its sections, each folded by its own head, and the list they make.
    inbox: inbox::Inbox,
    folded: [bool; 6],
    items: Vec<inbox::SidebarItem>,
    /// Why this window could not reach a server, when it could not: the view then shows only
    /// the startup error (the demo is an explicit `--demo`, never a silent fallback).
    startup_error: Option<String>,
    /// Which of the demo's open tabs is shown.
    active_tab: usize,
    /// The liquid bar's fill target (springs to it), and when it steps.
    progress: f32,
    progress_up: bool,
    progress_at: f64,
    /// The context ring's share, retargeted every couple of seconds.
    context: f32,
    context_at: f64,
    /// The chat's own context record; None on an ordinary demo, not a replacement report.
    context_data: Option<context_details::ContextData>,
    /// The composer ring's share as it sweeps to the context figure (`context_sweep`).
    context_sweep: context_sweep::Sweep,
    /// The OS preference shared with the read-only view; F11 remains the app's local `reduced` flag.
    effective_reduced: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Whether the OS is dark, as the read-only view last saw it.
    device_dark: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Whether "System" is the OS's own light or dark here. A scene, `--light` and the palette's switch each say otherwise.
    follows_device: bool,
    /// Whether the context/usage/timing modal is open.
    context_details_open: bool,
    /// On close prefer the ring that invoked the dialog, unless its owner left the layout.
    context_details_header: bool,
    /// The close callback asks the next frame for this target because the shell accepts only state callbacks.
    context_details_close_focus: bool,
    /// The Active work cards' open state for this window (`context-panel.ts`): the web's
    /// defaults laid over the saved `context.folds`, mutated by a person's toggles and by the
    /// one-time attention auto-open. `ctx_seen` is which cards have existed while this window
    /// lived; `ctx_saved0` is the fold map as loaded, whose explicit `false` blocks that
    /// auto-open for good, exactly as the web's load-time snapshot does.
    ctx_cards: std::collections::BTreeMap<String, bool>,
    ctx_seen: std::collections::BTreeMap<String, bool>,
    ctx_saved0: std::collections::BTreeMap<String, bool>,
    ctx_init: bool,
    /// The effort slider's liquid engine.
    effort: effort::LiquidState,
    effort_dragging: bool,
    effort_last_stop: usize,
    /// Remaining approval cards, newest last.
    approvals: Vec<Approval>,
    /// The queued prompt has flown to the transcript.
    flown: bool,
    /// The model menu is open.
    menu_open: bool,
    /// The header's "More" menu: the tools the toolbar folds into it when the chat column is narrow, and the app's own.
    more_open: bool,
    /// A held pointer gesture on the header icon row; only its release commits `headerOrder`.
    header_drag: Option<header_tools::HeaderDrag>,
    /// A held Agents-row grip; its release applies the draft's new order, its Escape cancels.
    agent_drag: Option<agents_ui::HarnessDrag>,
    /// The folded sidebar rail's list of the sessions behind one of its counts (needs you, or working), while it is open.
    rail_peek: Option<feed::RowState>,
    /// The effort and permission popovers, each anchored to its chip (one open at a time).
    effort_open: bool,
    effort_origin: Option<String>,
    perm_open: bool,
    permission: String,
    model: String,
    /// What the chat's harness offers, read from its config: (id, label, note) for models and modes, and the
    /// thinking levels in order. Empty on a fixture, where the menus show a few stand-ins.
    model_options: Vec<(String, String, String)>,
    /// The chat's `config.models` parsed once per JSON value (`model_catalogue.rs`), shared by
    /// `read_config`, `chat_source` and `file_only`.
    catalogue: model_catalogue::ModelCatalogue,
    perm_options: Vec<(String, String, String)>,
    levels: Vec<String>,
    /// The frame overlay is visible.
    overlay: bool,
    /// Reduced motion, toggled with F11 (the system setting is ORed in).
    reduced: bool,
    performance: performance::Snapshot,
    performance_fixture: bool,
    now: f64,
    /// The device scale the window reports, copied from `Tx::scale` in `poll`.
    scale_hint: f32,
    /// Team sidebar data and its single background refresh.
    team: team_ui::TeamState,
    team_rx: Option<std::sync::mpsc::Receiver<Result<team_ui::TeamRead, String>>>,
    room_ui: team_ui::RoomUiState,
    room_rx: Option<std::sync::mpsc::Receiver<team_ui::RoomReply>>,
    room_stream: Option<team_ui::RoomStream>,
    room_seq: u64,
    bot_rx: Option<std::sync::mpsc::Receiver<team_ui::BotReply>>,
    routines: routines_ui::RoutinesState,
    routine_rx: Option<std::sync::mpsc::Receiver<routines_ui::Reply>>,
    /// The shared memory book's dialog (`memory_ui.rs`): its one worker channel and serials.
    memory: memory_ui::MemoryState,
    /// `/api/memory/status` said the book is on; the palette hides Memory until then.
    memory_enabled: bool,
    start: start_ui::StartState,
    opening: Option<start_ui::Opening>,
    /// The loading screen over a chat that is still being opened.
    splash: Option<splash_ui::Splash>,
    start_rx: Option<std::sync::mpsc::Receiver<start_ui::StartReply>>,
    folders: workspace_ui::FolderState,
    folder_rx: Option<std::sync::mpsc::Receiver<workspace_ui::FolderReply>>,
    /// The worktree picker over the chosen project, and its one worker channel.
    worktree: worktree_ui::WorktreeState,
    /// The saved prompts' manager (`prompt_ui.rs`), over the composer's `#` menu.
    prompts: prompt_ui::PromptState,
    /// The "Share as guest link" dialog (`guest_ui.rs`), from the header More menu.
    guest_share: guest_ui::GuestShare,
    /// The open bot editor's Memory tab (`bot_memory_ui.rs`).
    bot_memory: bot_memory_ui::BotMemoryState,
    /// The "Set up a starter team" dialog (`starter_team_ui.rs`).
    starter: starter_team_ui::StarterTeamState,
    /// Per-chat staged attachments remembered across tab switches (`attachment_drafts.rs`).
    attachment_drafts: attachment_drafts::AttachmentDrafts,
    worktree_rx: Option<std::sync::mpsc::Receiver<worktree_ui::Reply>>,
    /// The project icon picker (`project_icon_ui.rs`), over the start folder or a sidebar project.
    project_icon: project_icon_ui::ProjectIconState,
    project_icon_rx: Option<std::sync::mpsc::Receiver<project_icon_ui::Reply>>,
    /// The open model/agent picker (composer or start screen), and its background answers.
    picker: Option<picker_ui::PickerState>,
    /// The server-side model prefs (config.yml `models:`), by harness id, saved through the picker.
    model_prefs: std::collections::BTreeMap<String, awui_view::model_prefs::ModelPrefs>,
    prefs_rx: Option<std::sync::mpsc::Receiver<Result<std::collections::BTreeMap<String, awui_view::model_prefs::ModelPrefs>, String>>>,
    refresh_rx: Option<std::sync::mpsc::Receiver<picker_ui::RefreshReply>>,
    /// The context report's own refresh, while its answer is awaited.
    context_refresh: Option<std::sync::mpsc::Receiver<context_details::RefreshReply>>,
}

/// The kit for a scheme: the palette from its three seeds, and awui's type ramp over the kit's own
/// (awui's chat is 14.5 on a 1.62 line, its code 12.5).
fn kit_for(theme: &Theme) -> Kit {
    let mut kit = Kit::from_palette(PaletteSeed { bg: theme.bg, fg: theme.text, accent: theme.accent });
    kit.ty.body = theme::body();
    kit.ty.body_medium = theme::body_medium();
    kit.ty.ui = theme::small();
    kit.ty.ui_medium = theme::small();
    kit.ty.mono = theme::mono();
    kit.ty.small = theme::label();
    // The web's press and hover on every kit control: `--pill-press` given over `--spring-press` and back on `--spring`,
    // and a hover wash over `--dur-hover` on `ease` both ways.
    kit.motion.press = Some((theme::PRESS_DOWN.into(), theme::PRESS_UP.into()));
    kit.motion.hover = Some((theme::HOVER.into(), theme::HOVER.into()));
    kit
}

impl State {
    /// A device light/dark choice stays local to this window. The server Theme selector owns scheme state.
    fn set_scheme(&mut self, light: bool) {
        self.follows_device = false;
        self.prefs.set_flag("lightTheme", light);
        self.paint_scheme(light);
    }

    /// The palette's switch. Back at what the OS has, this window follows it again, so a switch there and back leaves no trace.
    fn switch_scheme(&mut self) {
        let light = !self.settings.light;
        if light == self.device_dark.load(Ordering::Relaxed) { self.set_scheme(light); } else { self.follow_device(); }
    }

    /// Let "System" be the OS's light or dark again, now and as it changes.
    fn follow_device(&mut self) {
        self.follows_device = true;
        self.prefs.forget("lightTheme");
        self.paint_scheme(!self.device_dark.load(Ordering::Relaxed));
    }

    fn paint_scheme(&mut self, light: bool) {
        self.settings.light = light;
        self.theme = appearance_ui::resolve_theme(self.appearance.theme.as_ref(), Some(&self.appearance.server_theme), light);
        self.kit = kit_for(&self.theme);
        self.chat_kit = self.kit.with_text_scale(self.appearance.text_scale);
        self.refresh_transcript_memo();
    }

    /// Appearance changes invalidate memoized transcript rows without changing the chat record.
    fn refresh_transcript_memo(&mut self) {
        self.ledger.invalidate();
        self.pages.clear();
    }

    fn new() -> State {
        #[cfg(test)]
        bundled_test_fonts();
        let prefs = prefs::Prefs::load();
        let context_open = prefs.flag("context.open");
        let overlay = prefs.flag(performance::PREF);
        let device_light = std::env::args().any(|a| a == "--light") || prefs.flag("lightTheme");
        let follows_device = !device_light && !prefs.has("lightTheme") && LIVE.get().is_some_and(Option::is_some);
        let mut appearance = appearance_state::Appearance { text_scale: 1.0, ..Default::default() };
        let server_theme = LIVE.get().and_then(|base| base.as_ref()).and_then(|base| match awui_client::Client::new(base.as_str()).and_then(|client| client.theme()) {
            Ok(server) => Some(server),
            Err(error) => { eprintln!("awui: no theme from {base}: {error}"); None }
        }).unwrap_or_default();
        appearance.server_theme = server_theme.clone();
        let theme = appearance_ui::resolve_theme(None, Some(&server_theme), device_light);
        let kit = kit_for(&theme);
        let (nav_reply_tx, nav_reply) = std::sync::mpsc::channel();
        let mut draft = TextEdit::new("");
        draft.focused = true;
        let effort = effort::initial_state(effort_stop_x(EFFORT_LABELS.len(), crate::ui::TRACK_W, 2), &effort_stops(EFFORT_LABELS.len(), crate::ui::TRACK_W));
        // The demo's invented inbox goes through the same overview path a server's listing does.
        let demo = inbox::inbox(&inbox::demo_overview(&feed::inbox(300), wall_ms()), wall_ms());
        let rows = demo.rows.clone();
        let folded = inbox::initial_folds();
        State {
            theme,
            kit: kit.clone(),
            chat_kit: kit,
            appearance,
            theme_rx: None,
            theme_seq: 0,
            items: inbox::items(&demo, &folded),
            inbox: demo,
            rows,
            tabs: vec![
                "Rewrite the sidebar filters".to_string(),
                "Gate the composer blur".to_string(),
                "Session search".to_string(),
            ],
            messages: feed::seed_transcript(),
            turns: Vec::new(),
            turns_drawn: Vec::new(),
            page_chat: None,
            pages: Vec::new(),
            open_from: None,
            ledger: scroll_memory::TurnLedger::default(),
            source: Default::default(),
            recap_read: Default::default(),
            jobs: None,
            background_jobs: Vec::new(),
            chat_items: Vec::new(),
            fold_cache: Default::default(),
            workspace_path: String::new(),
            cold: None,
            continue_at: None,
            prefs: prefs,
            requests: Vec::new(),
            request_drafts: request_ui::Drafts::default(),
            fallback: fallback_ui::FallbackState::default(),
            form_rx: std::collections::HashMap::new(),
            open: std::collections::HashSet::new(),
            gives: Default::default(),
            queued: Vec::new(),
            queue_arrivals: Default::default(),
            queue: Default::default(),
            queue_busy: false,
            queue_hover: None,
            queue_focus: None,
            queue_rx: None,
            lanes: Default::default(),
            code_picture: None,
            queue_serial: 0,
            lost_queue_notice: false,
            lost_queue_chat: None,
            queue_edit: None,
            todos: Vec::new(),
            working: false,
            compacting: false,
            toasts: toasts::Stack::default(),
            session: None,
            rotation: None,
            rotation_serial: 0,
            base: None,
            open_row: None,
            draft,
            composer_focus: false,
            composer: Default::default(),
            voice: Default::default(),
            recall: None,
            fixture_steer: false,
            fixture_serial: 0,
            scene_scroll: None,
            scene_into: None,
            scene_config: None,
            scene_delivery: None,
            mention: Default::default(),
            declined_suggestions: Default::default(),
            mention_seed: String::new(),
            player: feed::Player::new(),
            card_open: false,
            tool_open: false,
            spike_open: SPIKE_OPEN.load(Ordering::Relaxed),
            ctx_motion: Default::default(),
            ctx_open: context_open,
            ctx_selected: true,
            ctx_sheet: false,
            ctx_content_h: 320.0,
            palette_open: false,
            shortcuts_open: false,
            shortcuts_query: TextEdit::new(""),
            island: Default::default(),
            dock_rows_seen: 0,
            dock_height_seen: 0.0,
            draft_text_seen: 0,
            dock_shrink_seen: false,
            stage_hover: false,
            work: awui_view::work::WorkView::default(),
            work_chat: None,
            work_at: 0,
            work_rx: None,
            worker_plan: Default::default(),
            worker_plan_menu: None,
            view_comments: true,
            sidebar_pref: None,
            sidebar_collapsed: false,
            opened_while_narrow: false,
            drawer_open: false,
            sidebar_auto_range: None,
            sidebar_width: None,
            done_limit: unified_sidebar::DONE_PAGE,
            sidebar_animating: false,
            startup_error: None,
            font_system: false,
            chat_width_px: ui::CHAT_COL,
            autocollapse: true,
            settings_kicked: false,
            find: find_ui::FindState::default(),
            find_hit: None,
            scrolled_up: false,
            off_tail: false,
            pending_scroll: None,
            memento_session: None,
            rename: rename_ui::RenameState::default(),
            rename_rx: None,
            compare: compare_ui::CompareState::default(),
            compare_rx: None,
            races: race_ui::RaceState::default(),
            race_rx: None,
            palette: TextEdit::new(""),
            palette_sel: 0,
            nav: session_nav::SessionNav::default(),
            nav_reply: Some(nav_reply),
            nav_reply_tx,
                    pending_copy: None,
            copy_label: None,
            settings: settings_ui::SettingsState { light: device_light, ..Default::default() },
            computers: computers_ui::ComputersState::default(),
            pair_phone: pair_phone_ui::PairPhone::default(),
            invitations: invitations_ui::InvitationsState::default(),
            remote: remote_ui::RemoteLink::default(),
            remote_rx: None,
            usage: usage_ui::UsageState { range: 1, ..Default::default() },
            dashboard: dashboard_ui::DashboardState::default(),
            settings_rx: None,
            mcp_rx: None,
            check_rx: None,
            awui_rx: None,
            acp_rx: None,
            role_models_rx: None,
            scores: Default::default(),
            probe_rx: None,
            github: github_ui::GithubState::default(),
            github_rx: None,
            github_pr_rx: None,
            github_tour_rx: None,
            review_ui: review_threads_ui::ReviewState::default(),
            review_rx: None,
            render_ui: render_ui::RenderState::default(),
            git_ui: git_panel_ui::GitUi::default(),
            render_rx: None,
            images: image_store::Store::default(),
            image_viewer: None,
            agent_panel: None,
            agent_panel_rx: None,
            images_chat: None,
            images_sync_at: 0.0,
            term: terminal_ui::TermState::default(),
            term_rx: None,
            term_targets_rx: None,
            usage_rx: None,
            stopwatch_second: 0,
            side: Default::default(), sessions: Default::default(), timeline: Default::default(), handoff: Default::default(), handoff_catalog_read_for: None, bring_back_busy: false, handover: Default::default(), ops: Default::default(), harnesses: Vec::new(),
            side_question: Default::default(), transcript: Default::default(), json_toggled: Default::default(), json_whole: Default::default(), code_runs: Default::default(), output_full: None, turn_menu: None, turn_retry_sent: None, opinions: Vec::new(), opinions_chat: None, opinions_version: 0, opinions_seen_at: 0.0, opinions_fetching: false, opinion_ask: None, pending_open_url: None, review_chat: None, review_signature: String::new(), review_marks: Default::default(), review_refresh_rx: None,
            file_open: None,
            main_width_for_panes: 0.0,
            pane_drawn: [0.0; 5],
            review_pane: code_ui::ReviewPane::default(),
            file_rx: None,
            file_request_chat: None,
            file_viewer: code_ui::ViewerState::default(),
            file_preview: file_preview_ui::FilePreviewState::default(),
            project_files: None,
            files_rx: None,
            files_request: 0,
            file_request: 0,
            file_truncated: false,
            folded,
            active_tab: 0,
            tab_lifecycle: tab_state::TabLifecycle::default(),
            tab_controls: tab_browser::Controls::default(),
            tab_rows: Vec::new(),
            tab_ids: Vec::new(),
            rows_rx: None,
            popouts: popout::Popouts::default(),
            activations: desktop::ACTIVATIONS.lock().ok().and_then(|mut slot| slot.take()),
            tray_acts: None,
            window_focused: true,
            inbox_by_default: false,
            setup: Default::default(),
            status_place: awui_api::StatusPlace::Auto,
            followup_mode: None,
            breakdown_rules: None,
            progress: 0.12,
            progress_up: true,
            progress_at: 0.0,
            context: 0.0,
            context_at: 0.0,
            context_data: None,
            context_sweep: context_sweep::Sweep::default(),
            effective_reduced: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            device_dark: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(!device_light)),
            follows_device,
            context_details_open: false,
            context_details_header: false,
            context_details_close_focus: false,
            ctx_cards: std::collections::BTreeMap::new(),
            ctx_seen: std::collections::BTreeMap::new(),
            ctx_saved0: std::collections::BTreeMap::new(),
            ctx_init: false,
            effort,
            effort_dragging: false,
            effort_last_stop: 2,
            approvals: demo_approvals(),
            flown: false,
            menu_open: false,
            more_open: false,
            header_drag: None,
            agent_drag: None,
            rail_peek: None,
            effort_open: false,
            effort_origin: None,
            perm_open: false,
            permission: "Ask first".to_string(),
            model: "deepseek-v4.1-flash".to_string(),
            model_options: Vec::new(),
            catalogue: model_catalogue::ModelCatalogue::default(),
            perm_options: Vec::new(),
            levels: Vec::new(),
            overlay,
            reduced: false,
            performance: performance::Snapshot::default(),
            performance_fixture: false,
            now: 0.0,
            scale_hint: 1.0,
            team: team_ui::TeamState::default(),
            team_rx: None,
            room_ui: team_ui::RoomUiState::default(),
            room_rx: None,
            room_stream: None,
            room_seq: 0,
            bot_rx: None,
            routines: routines_ui::RoutinesState::default(),
            routine_rx: None,
            memory: memory_ui::MemoryState::default(),
            memory_enabled: false,
            start: start_ui::StartState::default(),
            opening: None,
            splash: None,
            start_rx: None,

            folders: workspace_ui::FolderState::default(),
            folder_rx: None,
            worktree: worktree_ui::WorktreeState::default(),
            prompts: prompt_ui::PromptState::default(),
            guest_share: guest_ui::GuestShare::default(),
            pinned_page: pinned_page_ui::PinnedPageState::default(),
            bot_memory: bot_memory_ui::BotMemoryState::default(),
            starter: starter_team_ui::StarterTeamState::default(),
            attachment_drafts: attachment_drafts::AttachmentDrafts::default(),
            worktree_rx: None,
            project_icon: project_icon_ui::ProjectIconState::default(),
            project_icon_rx: None,
            picker: None,
            model_prefs: Default::default(),
            prefs_rx: None,
            refresh_rx: None,
            context_refresh: None,
        }
    }
}

/// Files and the review occupy the context panel's slot; opening one never leaves two owners.
impl State {
    pub(crate) fn review_scene(&mut self) {
        self.turns = vec![fixture::review_turn()];
    }

    fn open_file(&mut self, path: &str, source: &str) {
        self.ctx_selected = false;
        self.ctx_sheet = false;
        code_ui::reset_for_file(self);
        self.file_open = Some(FileOpen::File(code_ui::FilePane::new(path, source)));
        code_ui::apply_wrap_pref(self);
        self.file_truncated = false;
    }

    fn open_review(&mut self) {
        self.view_comments = true;
        review_threads_ui::refresh_present(self);
        let files = code_ui::review_files(&self.turns);
                self.ctx_selected = false;
                self.ctx_sheet = false;
        self.review_pane.replace(&files);
        self.file_open = Some(FileOpen::Review);
        self.file_rx = None;
        self.file_request_chat = None;
    }

    fn set_review_mode(&mut self, mode: &str) {
        if matches!(self.file_open, Some(FileOpen::Review)) {
            self.view_comments = mode == "comments";
            if mode != "comments" { self.review_pane.set_split(mode == "split"); }
        }
    }

    fn close_file(&mut self) {
        self.ctx_sheet = false;
        self.term.reset();
        self.term_rx = None;
        self.term_targets_rx = None;
        self.file_open = None;
        self.file_rx = None;
        self.file_request_chat = None;
        self.files_rx = None;
        self.project_files = None;
        code_ui::reset_for_file(self);
        if self.ctx_open { self.ctx_selected = true; }
        // The chat beside that waited behind the file comes back before the context panel does.
        if self.side.open && !side_ui::on_screen(self) { self.ctx_selected = false; }
    }

    fn read_file(&mut self, path: &str) {
        self.ctx_selected = false;
        self.ctx_sheet = false;
        self.file_request = self.file_request.wrapping_add(1);
        let seq = self.file_request;
        self.file_request_chat = self.session.as_ref().map(|session| session.chat_id.clone());
        self.file_rx = None;
        self.project_files = None;
        self.files_rx = None;
        self.file_truncated = false;
        code_ui::reset_for_file(self);
        let path_owned = path.to_owned();
        self.file_open = Some(FileOpen::File(code_ui::FilePane::pending(&path_owned)));
        let Some(session) = self.session.as_ref() else {
            // A fixture is text-only project input; no displayed path becomes a local read.
            let source = fixture::source(&path_owned).unwrap_or("");
            self.file_open = Some(FileOpen::File(code_ui::FilePane::new(&path_owned, source)));
            return;
        };
        let Some((client, workspace)) = session.file_client() else {
            let Some(FileOpen::File(file)) = &mut self.file_open else { return };
            file.fail("this chat has no project".to_string());
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        self.file_rx = Some(rx);
        let chat = self.session.as_ref().map(|session| session.chat_id.clone());
        // Only the authenticated handle crosses the worker. Blocking HTTP never stalls drawing.
        std::thread::spawn(move || {
            let result = client.project_file_view(&workspace, &path_owned).map_err(|error| error.to_string());
            let _ = tx.send(FileRead { chat, seq, result });
        });
    }
    /// Open `path` and, once its read lands, reveal and mark `line` (the web's `openFile({path, line})`).
    pub(crate) fn read_file_at(&mut self, path: &str, line: u32) {
        self.read_file(path);
        self.file_viewer.pending_line = Some(line);
        self.file_viewer.pending_row_line = Some((path.to_string(), line));
    }

    fn reopen_file(&mut self) {
        let path = match self.file_open.as_ref() {
            Some(FileOpen::File(f)) => f.path().to_owned(),
            _ => return,
        };
        self.read_file(&path);
    }

    /// Open the GitHub pane in the work slot and read the project's status; a window with no server draws the sample.
    fn open_github(&mut self) {
        self.ctx_selected = false;
        self.ctx_sheet = false;
        self.file_rx = None;
        self.file_open = Some(FileOpen::Github);
        self.github_refresh();
    }

    /// This machine's tab word: the workspace's name, else its folder's last name, else plain "Terminal".
    fn term_local_label(&self, workspace_id: &str) -> String {
        if let Some(name) = self.session.as_ref().and_then(|s| s.value.get("workspace")).and_then(|w| w.get("name")).and_then(serde_json::Value::as_str).filter(|n| !n.is_empty()) {
            return name.to_string();
        }
        match workspace_id.rsplit('/').next() {
            Some(tail) if !tail.is_empty() => tail.to_string(),
            _ => "Terminal".to_string(),
        }
    }

    /// Open a shell in the work slot, on the tab on screen. Switching tabs and Retry land here too: the
    /// previous handle drops (its PTY is deleted), then the tab's terminal is created on a worker — this
    /// machine's through the plain create, a linked computer's through the same route with its target,
    /// under the tab's stable open id so a retry reuses that shell. A window with no server draws the sample.
    fn term_open_active(&mut self) {
        let Some(tab) = self.term.active_tab().cloned() else { return };
        self.term.handle = None;
        self.term.screen = None;
        self.term.grid = None;
        self.term.exited = None;
        self.term.error = None;
        self.term.selection = None;
        self.term.scrolled_back = false;
        self.term.pty_pending = None;
        let (cols, rows) = self.term.size;
        self.term.pty_sent = (cols, rows);
        let Some((client, workspace)) = self.session.as_ref().and_then(|session| session.file_client()) else {
            let (screen, grid) = terminal_ui::sample(cols, rows);
            self.term.screen = Some(screen);
            self.term.grid = Some(grid);
            self.term.opening = false;
            return;
        };
        self.term.opening = true;
        let (tx, rx) = std::sync::mpsc::channel();
        self.term_rx = Some(rx);
        let wake = self.popouts.waker.clone();
        std::thread::spawn(move || {
            let opened = match &tab.remote {
                Some(remote) => term::transport::TermHandle::open_remote(client, workspace, &awui_api::RemoteTerminalTarget { computer: remote.computer.clone(), cwd: remote.cwd.clone(), client_request_id: Some(remote.client_request_id.clone()) }, cols, rows, wake),
                None => term::transport::TermHandle::open(client, workspace, cols, rows, wake),
            };
            let _ = tx.send(opened);
        });
    }

    /// Open a shell in the work slot. The PTY is created on a worker (a blocking POST), and handed back through `term_rx`.
    /// The tab strip starts with this machine's terminal; the computers a linked terminal may open on are read beside it.
    fn open_terminal(&mut self) {
        self.ctx_selected = false;
        self.ctx_sheet = false;
        self.file_rx = None;
        self.term.reset();
        self.file_open = Some(FileOpen::Terminal);
        let (cols, rows) = terminal_ui::cells_for_at(code_ui::terminal_fit_width(self), ui::window_height(), self.scale_hint);
        self.term.wanted_pitch = terminal_ui::Pitch::at(self.scale_hint);
        self.term.pitch = self.term.wanted_pitch;
        self.term.size = (cols, rows);
        let workspace_id = self.session.as_ref().and_then(|session| session.file_client()).map(|(_, workspace)| workspace).unwrap_or_default();
        // A server without linked computers answers no usable rows and the menu stays hidden, as the web's does.
        match self.session.as_ref().and_then(|session| session.file_client()) {
            Some((client, _)) => {
                let (tx, rx) = std::sync::mpsc::channel();
                self.term_targets_rx = Some(rx);
                std::thread::spawn(move || {
                    let _ = tx.send(client.computers().map(|read| terminal_ui::computer_terminals(&read.computers)).unwrap_or_default());
                });
            }
            None => self.term.targets = terminal_ui::computer_terminals(&crate::fixture::computers().computers),
        }
        self.term.tabs = vec![terminal_ui::TermTab::local(self.term_local_label(&workspace_id))];
        self.term.active_key = "local".to_string();
        self.term_open_active();
    }

    /// Re-point the pane at another open terminal (the web's `show`): its shell opens, the last one's closes.
    fn term_show_tab(&mut self, key: String) {
        if key == self.term.active_key || !self.term.tabs.iter().any(|tab| tab.key == key) {
            return;
        }
        self.term.active_key = key;
        self.term.menu_open = false;
        self.term.folder_for = None;
        self.term_open_active();
    }

    /// Open the picked computer's terminal at the folder named, adding its tab unless that computer and
    /// folder are already open (then the existing tab simply comes forward, as the web's does).
    fn term_open_computer(&mut self) {
        let Some(id) = self.term.folder_for.clone() else { return };
        let cwd = self.term.folder.text.trim().to_string();
        if cwd.is_empty() {
            return;
        }
        let Some(target) = self.term.targets.iter().find(|target| target.id == id).cloned() else { return };
        let tab = terminal_ui::TermTab::computer(&target, &cwd);
        if !self.term.tabs.iter().any(|open| open.key == tab.key) {
            self.term.tabs.push(tab.clone());
        }
        self.term.menu_open = false;
        self.term.folder_for = None;
        self.term.active_key = tab.key;
        self.term_open_active();
    }

    /// Try the terminal on screen again: the same tab reopens, so a linked one reuses its stable open id
    /// and lands on the same shell instead of starting another.
    fn term_retry(&mut self) {
        self.term_open_active();
    }

    fn toggle_terminal(&mut self) {
        if matches!(self.file_open, Some(FileOpen::Terminal)) && !self.ctx_selected {
            self.close_file();
            self.ctx_selected = true;
        } else {
            self.ctx_selected = false;
            self.ctx_sheet = false;
            if !matches!(self.file_open, Some(FileOpen::Terminal)) { self.open_terminal(); }
        }
    }

    fn toggle_github(&mut self) {
        if matches!(self.file_open, Some(FileOpen::Github)) && !self.ctx_selected {
            self.close_file();
            self.ctx_selected = true;
        } else {
            self.ctx_selected = false;
            self.ctx_sheet = false;
            if !matches!(self.file_open, Some(FileOpen::Github)) { self.open_github(); }
        }
    }

    fn github_refresh(&mut self) {
        self.github.error = None;
        let Some((client, workspace)) = self.session.as_ref().and_then(|session| session.file_client()) else {
            let (status, view) = github_ui::sample();
            self.github.status = Some(status);
            self.github.view = Some(view);
            self.github.stack = github_ui::sample_stack();
            return;
        };
        let chat = self.session.as_ref().map(|session| session.chat_id.clone());
        self.github_call("read", move || github_ui::read(&client, &workspace, chat.as_deref()));
    }

    /// One worker per call; the reply is matched by its kind, so a stale read never overwrites a push's answer.
    fn github_call(&mut self, kind: &'static str, work: impl FnOnce() -> github_ui::Read + Send + 'static) {
        self.github.busy = Some(kind);
        let (tx, rx) = std::sync::mpsc::channel();
        self.github_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send((kind, work()));
        });
    }

    fn github_push(&mut self) {
        let Some((client, workspace)) = self.session.as_ref().and_then(|session| session.file_client()) else { return };
        if self.github.busy.is_some() {
            return;
        }
        let chat = self.session.as_ref().map(|session| session.chat_id.clone());
        self.github_call("push", move || {
            client.github_push(&workspace).map_err(|e| e.to_string())?;
            github_ui::read(&client, &workspace, chat.as_deref())
        });
    }

    fn github_create(&mut self) {
        let Some((client, workspace)) = self.session.as_ref().and_then(|session| session.file_client()) else { return };
        let (title, base, body) = (self.github.title.text.trim().to_string(), self.github.base.text.trim().to_string(), self.github.body.text.clone());
        if self.github.busy.is_some() || title.is_empty() || base.is_empty() {
            return;
        }
        let chat = self.session.as_ref().map(|session| session.chat_id.clone());
        self.github_call("create", move || {
            client.github_create_pr(&workspace, &title, &base, &body).map_err(|e| e.to_string())?;
            github_ui::read(&client, &workspace, chat.as_deref())
        });
    }

    /// Create the PR as a stack layer: above #N when one is named, else a new stack on the target branch. Pushes only when
    /// the person ticked the push switch; never merges.
    fn github_stack_up(&mut self) {
        let Some((client, workspace)) = self.session.as_ref().and_then(|session| session.file_client()) else { return };
        let g = &self.github;
        let (title, base, body) = (g.title.text.trim().to_string(), g.base.text.trim().to_string(), g.body.text.clone());
        let above = g.above.text.trim().parse::<u32>().ok();
        if g.busy.is_some() || title.is_empty() || (above.is_none() && base.is_empty()) {
            return;
        }
        let request = awui_client::PrStackCreateRequest { above, base: above.is_none().then_some(base), title, body, push: g.stack_push };
        let chat = self.session.as_ref().map(|session| session.chat_id.clone());
        self.github_call("stack", move || {
            client.pr_stack_create(&workspace, &request).map_err(|e| e.to_string())?;
            github_ui::read(&client, &workspace, chat.as_deref())
        });
    }

    /// Merge the stack bottom-up through the server's `gh pr merge --merge`; a layer that refuses, or a checkout that cannot be
    /// archived, is said beside the fresh read rather than failing it.
    fn github_stack_merge(&mut self) {
        let Some((client, workspace)) = self.session.as_ref().and_then(|session| session.file_client()) else { return };
        let Some(stack) = self.github.stack.as_ref().map(|stack| stack.id.clone()) else { return };
        if self.github.busy.is_some() {
            return;
        }
        let archive = self.github.merge_archive;
        let chat = self.session.as_ref().map(|session| session.chat_id.clone());
        self.github_call("merge", move || {
            let merged = client.pr_stack_merge(&workspace, &stack, archive).map_err(|e| e.to_string())?;
            let mut notes: Vec<String> = Vec::new();
            if let Some(refusal) = &merged.refusal {
                notes.push(format!("#{} could not be merged: {}", refusal.pr, refusal.message));
            }
            for refusal in &merged.archive_refusals {
                notes.push(format!("#{}'s checkout could not be archived: {}", refusal.pr, refusal.message));
            }
            let mut read = github_ui::read(&client, &workspace, chat.as_deref())?;
            read.note = (!notes.is_empty()).then(|| notes.join(" · "));
            Ok(read)
        });
    }

    /// One PR call on a worker; its reply lands through `github_pr_rx`. A window with no server answers from the sample.
    fn github_pr_call(&mut self, kind: &'static str, work: impl FnOnce() -> github_ui::PrReply + Send + 'static) {
        self.github.pr_busy = Some(kind);
        let (tx, rx) = std::sync::mpsc::channel();
        self.github_pr_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(work());
        });
    }

    /// The branch's PR URL as the last read found it.
    fn github_pr_url(&self) -> Option<String> {
        self.github.view.as_ref().and_then(|v| v.pr.as_ref()).map(|pr| pr.url.clone()).filter(|url| !url.is_empty())
    }

    /// Watch (or stop watching) the branch's PR from this chat. Only the chat's own native session can own a watch.
    fn github_watch(&mut self, on: bool) {
        let Some(url) = self.github_pr_url() else { return };
        if self.github.pr_busy.is_some() {
            return;
        }
        let Some(session) = self.session.as_ref() else { return };
        if !github_ui::ChatFacts::of(&session.value).has_session {
            return;
        }
        let (Some((client, _)), chat) = (session.file_client(), session.chat_id.clone()) else { return };
        self.github_pr_call(if on { "watch" } else { "unwatch" }, move || {
            let result = if on { client.pr_watch(&chat, &url).map(Some) } else { client.pr_unwatch(&chat, &url).map(|_| None) };
            github_ui::PrReply::Watch(result.map_err(|e| e.to_string()))
        });
    }

    /// Ask the chat's own harness, opened read-only and hidden, to write the PR's title and description. The writer may take
    /// up to two minutes on the server, so this call gets a client of its own with a budget past that.
    fn github_draft(&mut self) {
        if self.github.pr_busy.is_some() || self.github.busy.is_some() {
            return;
        }
        let base = self.github.base.text.trim().to_string();
        let Some(session) = self.session.as_ref() else {
            self.github.title = TextEdit::new("Port the Rune GitHub pane");
            self.github.body = TextEdit::new("Draws the PR watch, CI repair and Write with on the Rust server's routes.");
            self.github.written = Some("Written by Pi · sample. Read it before you create the pull request.".into());
            return;
        };
        if !github_ui::ChatFacts::of(&session.value).can_write {
            return;
        }
        let (server, chat) = (session.base.clone(), session.chat_id.clone());
        // A client of its own, so stopping this call never touches the pane's other requests.
        let client = match awui_client::Client::builder(server).with_timeout(Duration::from_secs(150)).build() {
            Ok(client) => client,
            Err(error) => {
                self.github.error = Some(error.to_string());
                return;
            }
        };
        self.github.draft_stop = Some(client.interrupter());
        self.github_pr_call("draft", move || {
            let response = client.pr_draft(&chat, &base);
            github_ui::PrReply::Draft(awui_view::pr::PrDraftResult::from_response(&response))
        });
    }

    /// Stop "Write with": the call's connection closes (the server stops its hidden writer), the form is free at once,
    /// and the answer that never comes is not waited for. What was typed in the title and description stays.
    fn github_draft_stop(&mut self) {
        if self.github.pr_busy != Some("draft") {
            return;
        }
        if let Some(stop) = self.github.draft_stop.take() {
            stop.interrupt();
        }
        self.github_pr_rx = None;
        self.github.pr_busy = None;
    }

    /// Open (or rebuild) the reading guide for PR `pr`. Only a rebuild replaces the server's recorded diff; a window with no
    /// server reads the recorded fixture.
    fn github_tour(&mut self, pr: u32, regenerate: bool) {
        let tour = self.github.tour.get_or_insert(github_ui::Tour { pr, view: None, position: 0, loading: None, error: None });
        if tour.loading.is_some() {
            return;
        }
        tour.pr = pr;
        tour.error = None;
        let Some((client, workspace)) = self.session.as_ref().and_then(|session| session.file_client()) else {
            tour.view = Some(awui_view::pr::PrTourView::from_guide(&github_ui::sample_tour()));
            return;
        };
        tour.loading = Some(if regenerate { "rebuild" } else { "read" });
        let (tx, rx) = std::sync::mpsc::channel();
        self.github_tour_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(github_ui::PrReply::Tour(pr, regenerate, client.pr_tour(&workspace, pr, regenerate).map_err(|e| e.to_string())));
        });
    }

    /// Step the tour one file back or on, within the guide.
    fn tour_step(&mut self, by: isize) {
        let Some(tour) = self.github.tour.as_mut() else { return };
        let count = tour.view.as_ref().map_or(0, |v| v.files.len());
        if tour.loading.is_some() || count == 0 {
            return;
        }
        tour.position = tour.position.saturating_add_signed(by).min(count - 1);
    }

    /// Start a separate repair chat with the failing checks, then open it. The owning chat is not written to.
    fn github_repair(&mut self) {
        let Some(url) = self.github_pr_url() else { return };
        if self.github.pr_busy.is_some() {
            return;
        }
        let Some(session) = self.session.as_ref() else { return };
        let facts = github_ui::ChatFacts::of(&session.value);
        if facts.read_only {
            return;
        }
        let Some((client, workspace)) = session.file_client() else { return };
        self.github_pr_call("repair", move || github_ui::PrReply::Repair(client.pr_repair(&workspace, &url, &facts.harness_id).map_err(|e| e.to_string())));
    }

    /// Open Settings and read the server's settings with the harnesses it found; a window with no server draws the sample.
    fn open_settings(&mut self) {
        self.settings.open = true;
        settings_ui::restore_section(self);
        // A phone opens on the list of sections (the web's initial `detail: false`); a desktop
        // always shows the open section beside the rail.
        self.settings.detail = false;
        settings_ui::section_opened(self);
        // Reopening replaces only this read's connector result; the unrelated settings draft stays visible.
        self.settings.mcp = None;
        self.settings.mcp_error = None;
        let Some(client) = metadata_client(self) else {
            self.settings_rx = None;
            self.mcp_rx = None;
            connectors_ui::offline_sample(self);
            if self.settings.draft.is_none() {
                self.settings.draft = Some(settings_ui::sample_draft());
                self.settings.reseed();
            }
            return;
        };
        if self.settings.draft.is_some() {
            let (mcp_tx, mcp_rx) = std::sync::mpsc::channel();
            self.mcp_rx = Some(mcp_rx);
            std::thread::spawn(move || { let _ = mcp_tx.send(Self::mcp_result(&client)); });
            appearance_ui::ensure_library(self);
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let (mcp_tx, mcp_rx) = std::sync::mpsc::channel();
        let (theme_tx, theme_rx) = std::sync::mpsc::channel();
        let theme_client = client.clone();
        std::thread::spawn(move || {
            let list = theme_client.themes().map_err(|error| error.to_string());
            let _ = theme_tx.send(list);
        });
        self.appearance.library_rx = Some(theme_rx);
        // The boot read already owns this channel. Do not replace it with a duplicate read.
        if self.settings_rx.is_some() { return; }
        self.settings_rx = Some(rx);
        self.mcp_rx = Some(mcp_rx);
        std::thread::spawn(move || {
            let draft = client
                .bootstrap()
                .and_then(|b| client.settings().map(|server| SettingsDraft::from_responses(server, &b.harnesses)))
                .map_err(|e| e.to_string());
            let _ = tx.send(settings_ui::SettingsMsg::Loaded(draft));
            let _ = mcp_tx.send(Self::mcp_result(&client));
        });
    }

    /// Read the server-filtered connector inventory once for this Settings opening. No local
    /// MCP configuration is read, and an older supported server has an explicit offline sample.
    #[cfg(test)]
    fn start_mcp_read(&mut self, client: awui_client::Client) {
        let (tx, rx) = std::sync::mpsc::channel();
        self.mcp_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(Self::mcp_result(&client));
        });
    }

    fn mcp_result(client: &awui_client::Client) -> settings_ui::McpRead {
        match client.mcp_inventory() {
            Ok(inventory) => settings_ui::McpRead::Live(inventory),
            Err(ApiError::Http { status: 404, .. }) => settings_ui::McpRead::Unsupported,
            Err(error) => settings_ui::McpRead::Failed(error.to_string()),
        }
    }

    /// Run the saved tool-card backend once (Settings → Tool cards → Test). It reads what config.yml holds now.
    fn test_normalizer(&mut self) {
        if self.settings.probing {
            return;
        }
        let Some((client, _)) = self.session.as_ref().and_then(|session| session.file_client()) else {
            self.settings.probe = Some(Err("This window has no server to test.".into()));
            return;
        };
        self.settings.probing = true;
        self.settings.probe = None;
        let (tx, rx) = std::sync::mpsc::channel();
        self.probe_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(client.normalizer_test().map_err(|e| e.to_string()));
        });
    }

    /// Ask one harness again (Settings → Agents' Check again). The server's own probe answers; the row
    /// takes its fresh status, and a failure stays under that row. A window with no server cannot ask.
    fn check_harness(&mut self, id: &str) {
        if self.settings.checking.is_some() {
            return;
        }
        let Some((client, _)) = self.session.as_ref().and_then(|session| session.file_client()) else {
            self.settings.check_error = Some((id.to_string(), "This window has no server to ask.".into()));
            return;
        };
        self.settings.checking = Some(id.to_string());
        self.settings.check_error = None;
        let asked = id.to_string();
        let (tx, rx) = std::sync::mpsc::channel();
        self.check_rx = Some(rx);
        std::thread::spawn(move || {
            let answer = client.harness_check(&asked).map_err(|e| e.to_string());
            let _ = tx.send((asked, answer));
        });
    }

    /// Read the Awui harness's own provider settings (Settings → Awui harness). Keys never come back;
    /// the server answers only whether each provider has one.
    fn load_awui_settings(&mut self) {
        if self.awui_rx.is_some() {
            return;
        }
        let Some((client, _)) = self.session.as_ref().and_then(|session| session.file_client()) else {
            self.settings.awui.error = Some("This window has no server to read the Awui harness's providers from.".into());
            return;
        };
        self.settings.awui.busy = true;
        self.settings.awui.error = None;
        self.settings.awui.saved = false;
        let (tx, rx) = std::sync::mpsc::channel();
        self.awui_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(awui_harness_ui::Reply::Loaded(client.awui_settings().map_err(|e| e.to_string())));
        });
    }

    /// Save the Awui providers and, when the toggle changed, the Pi-login share. The server answers the
    /// new snapshot; a blank key it kept stays blank here and still says it is set.
    fn save_awui_settings(&mut self) {
        if self.settings.awui.busy || self.settings.awui.snapshot.is_none() {
            return;
        }
        let Some((client, _)) = self.session.as_ref().and_then(|session| session.file_client()) else {
            self.settings.awui.error = Some("This window has no server to save the Awui providers to.".into());
            return;
        };
        let body = self.settings.awui.request_body();
        self.settings.awui.busy = true;
        self.settings.awui.error = None;
        self.settings.awui.saved = false;
        let (tx, rx) = std::sync::mpsc::channel();
        self.awui_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(awui_harness_ui::Reply::Saved(client.save_awui_settings(&body).map_err(|e| e.to_string())));
        });
    }

    /// Read the ACP Registry once for the Add form. The server owns the fetch, its cache and its bounds.
    fn load_acp_registry(&mut self) {
        if self.settings.acp.loading {
            return;
        }
        let Some((client, _)) = self.session.as_ref().and_then(|session| session.file_client()) else {
            self.settings.acp.registry_error = Some("This window has no server to read the ACP Registry from.".into());
            return;
        };
        self.settings.acp.loading = true;
        self.settings.acp.registry_error = None;
        let (tx, rx) = std::sync::mpsc::channel();
        self.acp_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(acp_ui::Reply::Registry(client.acp_registry().map_err(|e| e.to_string())));
        });
    }

    /// One saved ACP agent's handshake probe. The answer carries no path, token or stderr.
    pub(crate) fn detect_acp_commands(&mut self, commands: Vec<String>) {
        let Some((client, _)) = self.session.as_ref().and_then(|session| session.file_client()) else { return };
        if self.settings.acp.detect_loading { return; }
        self.settings.acp.detect_asked = commands.to_vec();
        for command in &commands { self.settings.acp.found.remove(command); }
        self.settings.acp.detect_loading = true;
        let (tx, rx) = std::sync::mpsc::channel();
        self.acp_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(acp_ui::Reply::Detected(client.acp_detect(&commands).map(|answer| answer.found).map_err(|e| e.to_string())));
        });
    }

    pub(crate) fn ask_role_models(&mut self, harness: String) {
        if harness.is_empty() || self.settings.role_models.contains_key(&harness) { return; }
        let Some(client) = self.session.as_ref().and_then(|session| session.file_client()).map(|(client, _)| client) else { return };
        let Some(workspace) = self.start.workspace.as_ref().map(|workspace| workspace.id.clone()) else { return; };
        if self.role_models_rx.is_some() { return; }
        self.settings.role_models_loading = true;
        let (tx, rx) = std::sync::mpsc::channel();
        self.role_models_rx = Some(rx);
        let asked = harness.clone();
        std::thread::spawn(move || {
            let _ = tx.send((asked.clone(), client.harness_models(&asked, &workspace, true).map_err(|e| e.to_string())));
        });
    }

    fn test_acp_agent(&mut self, id: &str) {
        if self.settings.acp.testing.is_some() {
            return;
        }
        let Some((client, _)) = self.session.as_ref().and_then(|session| session.file_client()) else {
            self.settings.acp.tests.insert(id.to_string(), Err("This window has no server to test with.".into()));
            return;
        };
        let asked = id.to_string();
        self.settings.acp.testing = Some(asked.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        self.acp_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(acp_ui::Reply::Tested(asked.clone(), client.acp_test(&asked).map_err(|e| e.to_string())));
        });
    }

    /// Send only what the draft changed. The server's answer is the new baseline, or its refusal stays beside Save.
    fn save_settings(&mut self) {
        let client = metadata_client(self);
        let st = &mut self.settings;
        let Some(draft) = st.draft.as_ref() else { return };
        if st.saving || !st.dirty() || st.issue().is_some() {
            return;
        }
        let Some(client) = client else {
            st.refusal = Some("This window has no server, so there is nothing to save to.".into());
            return;
        };
        let mut patch = draft.patch();
        // Instances before launches, as the web sends them: the server applies them first, so a new one's folder lands in its own entry.
        if let Some(acp) = acp_ui::patch(&st.acp) {
            patch["acpAgents"] = acp;
        }
        if let Some(instances) = st.instances_patch() {
            patch["harnessInstances"] = instances;
        }
        let launches = launch_ui::patches(&st.launches);
        if !launches.is_empty() {
            patch["harnessLaunch"] = serde_json::Value::Array(launches);
        }
        for (key, value) in st.secrets() {
            patch[key] = serde_json::Value::String(value);
        }
        st.saving = true;
        st.refusal = None;
        let (tx, rx) = std::sync::mpsc::channel();
        self.settings_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(settings_ui::SettingsMsg::Saved(client.save_settings(&patch)));
        });
    }

    /// Open the Usage dialog and read the report for its range; a window with no server draws the sample.
    fn open_usage(&mut self) {
        self.usage.open = true;
        self.fetch_usage();
    }

    fn set_usage_range(&mut self, range: usize) {
        self.usage.range = range.min(2);
        self.fetch_usage();
    }

    fn fetch_usage(&mut self) {
        self.fetch_usage_refreshed(false);
    }

    /// Refresh: the report is re-read (`refresh=1`) and the plan limits are read again beside it.
    fn refresh_usage(&mut self) {
        self.fetch_usage_refreshed(true);
    }

    fn fetch_usage_refreshed(&mut self, refresh: bool) {
        let days = usage_ui::RANGES[self.usage.range.min(2)];
        self.usage.error = None;
        let Some((client, _)) = self.session.as_ref().and_then(|session| session.file_client()) else {
            self.usage.report = Some(usage_ui::sample());
            self.usage.limits = Some(limits_ui::sample());
            if self.harnesses.is_empty() {
                // Demo reports retain each harness's own accent, as a server would provide.
                self.harnesses = crate::dashboard_ui::sample_harnesses();
            }
            self.usage_rx = None;
            return;
        };
        self.usage.loading = true;
        let (tx, rx) = std::sync::mpsc::channel();
        self.usage_rx = Some(rx);
        std::thread::spawn(move || {
            let report = client.usage_report_refreshed(days, refresh).map_err(|error| error.to_string());
            let limits = client.limits().map_err(|error| error.to_string());
            let _ = tx.send((days, report, limits));
        });
    }

    /// Where the status sits. Live Island takes in the Active work panel, which then has no pane; the saved wish for one is
    /// left alone, so the panel is back as it was with another place.
    fn place_status(&mut self, place: awui_api::StatusPlace) {
        if self.status_place == place { return; }
        self.status_place = place;
        let island = context_ui::in_island(self);
        self.ctx_open = !island && self.prefs.flag("context.open");
        self.ctx_selected = !island && self.file_open.is_none();
        if self.side.open && !side_ui::on_screen(self) { self.ctx_selected = false; }
        self.ctx_sheet = false;
        self.island.dirty = true;
    }

    fn open_context(&mut self) {
        if context_ui::in_island(self) {
            if self.island.open { self.island.close(); } else { self.island.open_at(awui_view::island::Section::Context); }
            return;
        }
        if crate::ui::window_width() < 820.0 {
            self.ctx_sheet = true;
            return;
        }
        let next = !(self.ctx_open && self.ctx_selected);

        self.ctx_open = next;
        self.prefs.set_flag("context.open", next);
        self.ctx_selected = next;
        self.ctx_sheet = false;
    }

    fn open_file_list(&mut self) {
        self.ctx_selected = false;
        self.ctx_sheet = false;
        self.file_rx = None;
        self.file_request_chat = None;
        self.file_request = self.file_request.wrapping_add(1);
        code_ui::reset_for_file(self);
        self.file_open = Some(FileOpen::File(code_ui::FilePane::pending("Open a file")));
        // The Files browser lands in Go to file, as the web's viewer with no file does.
        code_ui::show_search_field(self);
        self.files_request = self.files_request.wrapping_add(1);
        let seq = self.files_request;
        let Some(session) = self.session.as_ref() else {
            self.project_files = Some(vec!["src/theme.rs".to_string(), "src/appearance.rs".to_string()]);
            return;
        };
        let Some((client, workspace)) = session.file_client() else {
            self.project_files = Some(Vec::new());
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        self.files_rx = Some(rx);
        std::thread::spawn(move || {
            let files = client.project_file_list(&workspace, "").ok().map(|list| list.files.into_iter().take(500).collect());
            let _ = tx.send((seq, files));
        });
    }

    /// Open the document reader beside the chat (`document-bus.ts`): a picker, or the named document.
    fn open_document(&mut self, path: Option<&str>) {
        self.ctx_selected = false;
        self.ctx_sheet = false;
        self.file_rx = None;
        self.file_request_chat = None;
        code_ui::reset_for_file(self);
        let workspace = self.session.as_ref().and_then(|session| session.file_client()).map(|(_, ws)| ws).unwrap_or_default();
        self.file_open = Some(FileOpen::Document(document_ui::DocumentState::new(path.map(str::to_string), workspace)));
        if path.is_some() {
            document_ui::fetch_file(self);
        }
    }

    fn toggle_document(&mut self) {
        if matches!(self.file_open, Some(FileOpen::Document(_))) && !self.ctx_selected {
            self.close_file();
            self.ctx_selected = true;
        } else {
            self.ctx_selected = false;
            self.ctx_sheet = false;
            if !matches!(self.file_open, Some(FileOpen::Document(_))) { self.open_document(None); }
        }
    }
    /// The newest turn's evidence (`work-recap.ts`'s `buildComposerRecap` over the web's turns): its changed files, its
    /// checks, its issues and what waits on the person. A demo scene has no record, so its drawn turn's files and test calls
    /// stand in.
    ///
    /// Several parts of one view ask for it, and a key typed draws a whole view, so it is made once per change of the turns.
    fn recap(&self) -> Option<std::rc::Rc<awui_view::work_recap::ComposeRecap>> {
        use awui_view::work_recap::{ComposeRecap, EvidenceKind, WorkEvidence, WorkRecap};
        if !self.source.is_empty() {
            let mut read = self.recap_read.borrow_mut();
            if read.revision != Some(self.source.revision()) || read.workspace != self.workspace_path {
                let recap = awui_view::work_recap::build_composer_recap(&self.source, &self.workspace_path, &mut read.memory);
                read.recap = recap.map(std::rc::Rc::new);
                read.revision = Some(self.source.revision());
                read.workspace = self.workspace_path.clone();
            }
            return read.recap.clone();
        }
        let turn = self.turns.last()?;
        let evidence = |id: String, kind: EvidenceKind, label: String| WorkEvidence { id, kind, label, item_id: None, path: None, added: None, removed: None, failed: None };
        let files: Vec<WorkEvidence> = turn.files.iter().map(|f| {
            let path = format!("{}{}", f.dir, f.name);
            WorkEvidence { path: Some(path.clone()), added: Some(f.added.into()), removed: Some(f.removed.into()), ..evidence(format!("file:{path}"), EvidenceKind::Edit, path) }
        }).collect();
        let tests: Vec<WorkEvidence> = turn.process.iter().flat_map(|p| p.tools()).filter(|c| c.kind == model::Kind::Test).map(|c| {
            WorkEvidence { item_id: Some(c.id.clone()), failed: Some(c.status == model::Status::Failed), ..evidence(format!("facts:{}", c.id), EvidenceKind::Test, if c.fact.is_empty() { c.target.clone() } else { c.fact.clone() }) }
        }).collect();
        (!files.is_empty() || !tests.is_empty()).then(|| ComposeRecap { turn_id: turn.id.clone(), recap: WorkRecap { files, tests, issues: Vec::new(), pending: Vec::new() } }.into())
    }

    /// The server owns the queue. A refusal preserves both the old rows and the edit's draft for a retry.
    fn change_queue(&mut self, next: awui_api::QueueState) {
        if self.queue_busy { return; }
        let Some(session) = &self.session else {
            self.queue = next;
            self.queued = queue_ui::rows(&self.queue);
            self.queue_edit.take();
            return;
        };
        if !session.supports_queue_edit() {
            self.toasts.push("queue-failed", "Could not change the queue: This harness cannot change its queue", toasts::Kind::Danger, self.now);
            return;
        }
        self.queue_serial = self.queue_serial.checked_add(1).unwrap_or(1);
        let serial = self.queue_serial;
        let (tx, rx) = std::sync::mpsc::channel();
        self.queue_rx = Some(rx);
        self.queue_busy = true;
        let sent = next.clone();
        self.command(lanes::Effect::None, move |client, chat| client.replace_queue(chat, &sent).map(|()| serde_json::Value::Null),
            move |_, reply| { let _ = tx.send((serial, reply.map(|_| next).map_err(|error| error.to_string()))); });
    }

    fn receive_queue(&mut self) -> bool {
        let Some(rx) = &self.queue_rx else { return false };
        match rx.try_recv() {
            Ok((serial, result)) if serial == self.queue_serial => {
                self.queue_rx = None;
                self.queue_busy = false;
                match result {
                    Ok(queue) if self.queue.ids.is_empty() => {
                        if let Some(session) = &mut self.session { session.value["queue"] = serde_json::to_value(&queue).unwrap_or_default(); }
                        self.queue = queue;
                        self.queued = queue_ui::rows(&self.queue);
                        self.queue_edit.take();
                    }
                    Ok(_) => { self.queue_edit.take(); } // SSE owns the confirmed occurrence IDs.
                    Err(error) => self.toasts.push("queue-failed", &format!("Could not change the queue: {error}"), toasts::Kind::Danger, self.now),
                }
                true
            }
            Ok(_) => { self.queue_rx = None; false }
            Err(std::sync::mpsc::TryRecvError::Empty) => false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => { self.queue_rx = None; self.queue_busy = false; false }
        }
    }

    fn message_waits_for_edit(&self, edit: &queue_ui::QueueEdit) -> bool {
        (if edit.steering { &self.queue.steering } else { &self.queue.follow_up }).iter().any(|text| text == &edit.original)
    }

    fn index_for_edit(&self, edit: &queue_ui::QueueEdit) -> Option<usize> {
        (if edit.steering { self.queue.steering.len() } else { self.queue.follow_up.len() }).checked_sub(1).and_then(|last| (if edit.steering { &self.queue.steering } else { &self.queue.follow_up }).iter().position(|text| text == &edit.original).or(Some(edit.index.min(last)))).map(|at| at + if edit.steering { 0 } else { self.queue.steering.len() })
    }

    fn edit_queued(&mut self, text: &str, steering: bool) {
        let at = (if steering { &self.queue.steering } else { &self.queue.follow_up }).iter().position(|queued| queued == text).unwrap_or(0);
        let index = at + if steering { 0 } else { self.queue.steering.len() };
        if !self.queue_busy { self.queue_edit = queue_ui::edit(index, &self.queue); }
    }

    /// The web returns an edited message that ran elsewhere to the composer instead of silently losing it.
    fn move_lost_queue_draft_to_composer(&mut self) {
        let Some(edit) = self.queue_edit.take() else { return };
        if edit.draft.text.trim().is_empty() || edit.draft.text == edit.original { return; }
        let join = if self.draft.text.trim().is_empty() { "" } else { "\n\n" };
        let draft = format!("{}{join}{}", self.draft.text.trim_end(), edit.draft.text.trim());
        self.draft = rune::TextEdit::new(&draft);
        // The notice is part of the same stack as the queue, counted until its Dismiss control runs.
        self.lost_queue_notice = true;
        self.lost_queue_chat = self.session.as_ref().map(|session| session.chat_id.clone()).or_else(|| Some(format!("fixture:{}", self.fixture_serial)));
    }

    /// Preserve the outgoing tab's stream before changing the foreground view.
    /// The live chat id, or the active fixture's own replacement scope.
    fn transcript_scope(&self) -> String {
        match self.session.as_ref().map(|session| session.chat_id.clone()) {
            Some(chat) => format!("chat:{chat}"),
            None => format!("fixture:{}:{}", self.fixture_serial, self.tabs.first().map(String::as_str).unwrap_or("")),
        }
    }

    fn capture_tab_session(&mut self) {
        self.rotation = None;
        if self.session.is_none() && self.tab_lifecycle.tab_is_draft(self.active_tab) {
            if let Some(tab) = self.tab_lifecycle.state.tabs.get(self.active_tab).cloned() {
                self.tab_lifecycle.stash_draft(&tab.key, &self.draft.text, &mut self.prefs);
                self.attachment_drafts.capture(&tab.key, &self.composer.images, &self.composer.refs, &self.composer.pastes);
                self.tab_lifecycle.name_draft(&tab.key, &self.draft.text, !self.composer.images.is_empty() || !self.composer.pastes.is_empty());
            }
        }
        let Some(session) = self.session.take() else { return };
        let native = tab_state::canonical(&session);
        if self.tab_lifecycle.state.tabs.is_empty() {
            // Migrate the old projection before inserting: an empty initial projection must not
            // look like an already selected tab that receives an insertion after itself.
            self.tab_lifecycle.state = awui_view::tabs::TabState::default();
            self.sync_tab_projection();
        }
        let folds: Vec<String> = self.open.iter().cloned().collect();
        self.prefs.set_tab_folds(&native, &folds);
        let offset = match self.pending_scroll.as_ref().filter(|(target, _)| target == &native) {
            Some((_, offset)) => *offset,
            None if viewport_belongs_to(&native) => self.scrolled_up.then_some(crate::TRANSCRIPT_OFFSET_Y.with(|offset| offset.get()) as f64),
            None => self.prefs.tab_scroll(&native),
        };
        self.memento_session = Some(native.clone());
        self.prefs.set_tab_scroll(&native, offset);
        // Shared capture selects the incoming chat for direct owner use. Only this view's chosen
        // start tab keeps its surface when a chat running behind it is being parked.
        let draft_key = self.tab_lifecycle.state.tabs.get(self.tab_lifecycle.active_index())
            .filter(|tab| tab.session_id.is_none() && tab.chat_id.is_none() && tab.room_id.is_none())
            .map(|tab| tab.key.clone());
        // The outgoing chat's staged attachments stay with it (in memory only, as the web's
        // draft images and pastes do); capture before the session changes hands.
        self.attachment_drafts.capture(&native, &self.composer.images, &self.composer.refs, &self.composer.pastes);
        self.tab_lifecycle.capture(session, &self.draft.text);
        if let Some(draft_key) = draft_key {
            if let Some(index) = self.tab_lifecycle.state.tabs.iter().position(|tab| tab.key == draft_key) {
                self.tab_lifecycle.select_index(index);
            }
        }
        self.tab_lifecycle.save(&mut self.prefs);
    }

    /// Restore the same native tab's draft and disclosed folds; scroll applies once after layout.
    fn restore_tab_mementos(&mut self, native: &str) {
        if native.is_empty() || self.memento_session.as_deref() == Some(native) { return; }
        self.open = self.prefs.tab_folds(native).into_iter().collect();
        // A whole new edit, so the caret stands after the words that came back.
        let focused = self.draft.focused;
        // A chat whose tab was closed left its words in the prefs, for whenever it is opened again.
        self.draft = TextEdit::new(&self.tab_lifecycle.take_draft(native).or_else(|| self.prefs.tab_draft(native)).unwrap_or_default());
        self.draft.focused = focused;
        let (images, refs, pastes) = self.attachment_drafts.restore(native);
        self.composer.images = images;
        self.composer.refs = refs;
        self.composer.pastes = pastes;
        // Every chat is drawn in the one scroller: a chat that followed its end must ask for it, or it opens where the last one stood.
        let offset = self.prefs.tab_scroll(native);
        self.scrolled_up = offset.is_some();
        self.pending_scroll = Some((native.to_string(), offset));
        self.memento_session = Some(native.to_string());
    }

    /// Keep the legacy tab projection derived from retained native identities.
    fn sync_tab_projection(&mut self) {
        self.active_tab = self.tab_lifecycle.active_index();
        self.tabs = self.tab_lifecycle.state.tabs.iter().map(|tab| tab.title.clone()).collect();
        self.tab_ids = self.tab_lifecycle.state.tabs.iter().map(|tab| tab.session_id.clone().or_else(|| tab.chat_id.clone()).unwrap_or_else(|| tab.key.clone())).collect();
        self.tab_rows = self.tab_ids.iter().map(|id| self.rows.iter().position(|row| &row.id == id).unwrap_or(usize::MAX)).collect();
        // The sidebar marks the shown tab's own row, on the same frame.
        if let Some(row) = self.tab_rows.get(self.active_tab).copied().filter(|row| *row < self.rows.len()) { self.open_row = Some(row); }
    }

    /// Foreground the retained reader for the selected native tab, without another harness resume.
    fn foreground_current_tab(&mut self) -> bool {
        let Some(session) = self.tab_lifecycle.take_current() else { return false };
        self.active_tab = self.tab_lifecycle.active_index();
        let native = tab_state::canonical(&session);
        self.session = Some(session);
        self.restore_tab_mementos(&native);
        self.apply_session();
        self.reopen_file();
        self.sync_tab_projection();
        true
    }

    /// Opening a chat moves the channel that owns its reader into this tab; no reopen replaces it.
    fn adopt_native_session(&mut self, opened: session::Session) {
        self.rotation = None;
        self.room_stream = None;
        self.room_ui.view = false;
        // Adopting the same foreground chat transfers its reader to the owner first; another
        // chat's adoption must not leave the reader currently on screen outside that owner.
        self.capture_tab_session();
        self.session = Some(self.tab_lifecycle.adopt(opened));
        self.sync_tab_projection();
        let native = self.session.as_ref().map(tab_state::canonical).unwrap_or_default();
        self.restore_tab_mementos(&native);
        self.tab_lifecycle.save(&mut self.prefs);
        self.apply_session();
        self.reopen_file();
    }

    /// The inbox row whose chat is on screen: the first live row, or the demo's own first.
    fn active_tab_row(&self) -> usize {
        self.open_row.unwrap_or_else(|| self.rows.iter().position(|r| r.state == feed::RowState::Working).unwrap_or(0))
    }

    /// What the header says: a waiting request first, then a run that is going, else idle.
    /// The web's full snapshot status, then any pending request, then a dropped connection.
    #[cfg(test)]
    fn snapshot_status(&self) -> &'static str {
        let raw = self.session.as_ref().and_then(|session| session.value.get("status")).and_then(serde_json::Value::as_str).unwrap_or("idle");
        match raw { "starting" => "Starting", "running" => "Working", "stopping" => "Stopping", "compacting" => "Compacting", "error" => "Error", "disposed" => "Closed", _ => "Idle" }
    }

    /// Open one popover and close the others; opening the open one closes it.
    fn pop(&mut self, which: u8) {
        let was = [self.menu_open, self.effort_open, self.perm_open, self.more_open, self.composer.send_menu];
        self.menu_open = which == 0 && !was[0];
        self.effort_open = which == 1 && !was[1];
        if self.effort_open { self.effort_origin = Some(self.effort_label()); }
        self.perm_open = which == 2 && !was[2];
        self.more_open = which == 3 && !was[3];
        self.composer.send_menu = which == 4 && !was[4];
        self.composer.then_menu = false;
        // The popover opens with its bead at rest on the chat's own stop, as the web's slider mounts on its value:
        // the start picker's footer may have left it on another track's width and stop count.
        if self.effort_open {
            let (count, width) = (crate::ui::level_count(&self.levels), crate::ui::TRACK_W);
            self.effort_last_stop = self.effort_last_stop.min(count - 1);
            self.effort = effort::initial_state(effort_stop_x(count, width, self.effort_last_stop), &effort_stops(count, width));
            self.effort.from = self.effort_last_stop;
        }
        // Another chip's popover replaces an open picker; the draft takes typing back.
        if self.picker.is_some() { self.draft.focused = true; }
        self.picker = None;
    }

    fn close_pops(&mut self) {
        crate::theme_menu::close_menu(self);
        self.nav.harness_menu = false;
        self.nav.view_menu = false;
        self.nav.unified_options = false;
        self.nav.row_menu = None;
        self.menu_open = false;
        self.effort_open = false;
        self.perm_open = false;
        self.tab_controls.action = None;
        self.tab_controls.overflow = false;
        self.side.menu = None;
        self.more_open = false;
        self.composer.send_menu = false;
        self.composer.then_menu = false;
        self.rail_peek = None;
        self.remote.target_menu = false;
        self.dashboard.filter_menu = None;
        self.remote.presence = None;
        // An open picker owns its own close (Escape returns focus to the composer); it is not a pop.
        if self.side_question.open { self.side_question.text.focused = true; } else if self.picker.as_ref().is_some_and(|p| p.host == picker_ui::PickerHost::Beside) { self.side.draft.focused = true; } else if self.picker.is_some() { self.draft.focused = true; }
        self.picker = None;
        self.side_question.menu = None;
        if self.worker_plan_menu.is_some() { self.worker_plan_menu = None; }
    }

    /// Whether any popover is open, so a press outside it can close it (the web's menus close on an outside press).
    fn any_pop(&self) -> bool {
        self.menu_open || self.effort_open || self.perm_open || self.more_open || self.composer.send_menu || self.rail_peek.is_some() || self.picker.is_some() || self.appearance.theme_menu || self.dashboard.filter_menu.is_some()
            || self.nav.harness_menu
            || self.nav.view_menu
            || self.nav.unified_options
            || self.nav.row_menu.is_some()
            || self.tab_controls.action.is_some() || self.tab_controls.overflow || self.side.menu.is_some()
    }

    /// Whether the fold with this key is open.
    fn is_open(&self, key: &str) -> bool {
        self.open.contains(key)
    }

    /// Open or fold one card, call or thought.
    fn toggle(&mut self, key: &str) {
        if !self.open.remove(key) {
            self.open.insert(key.to_string());
        }
    }

    /// Whether this fold's body is still mounted while its row glides shut (the web's Collapse:
    /// the content stays until the body has shrunk, so closing moves as opening does).
    /// Open or fold one disclosure: a fold that shuts keeps its body mounted until its growth
    /// settles (`on_growth_settled` clears the key), so the content is clipped by the moving edge.
    /// Settle a request: the card leaves on its exit curve. A request from a server is answered there
    /// first (`awui-client`), and the stream's next snapshot is what removes it for good.
    /// Answer a request: the card leaves as it is answered, and comes back with a notice if the server refuses.
    fn answer_request(&mut self, id: &str, answer: session::Answer) {
        match &self.session {
            Some(session) => {
                let ((answer, note), id) = (session.answer_wire(id, answer), id.to_string());
                self.tell(lanes::Effect::Answered(id.clone()), "answer-failed", "answer", move |client, chat| {
                    client.answer_request_with(chat, &id, &answer, note.as_deref()).map(|()| serde_json::Value::Null)
                });
            }
            None => self.requests.retain(|r| r.id != id),
        }
    }

    /// The card's folded last moment, worded exactly as the web's `foldRequest`: Denied/Dismissed/Submitted/Chose.
    /// Only generic outcome words survive; an answer's text, and a secret's value above all, never enters it.
    fn fold_answer(&mut self, request: &model::Request, answer: session::Answer) {
        let kind = match &request.kind {
            model::RequestKind::Approval => "confirm",
            model::RequestKind::Question { .. } => "select",
            model::RequestKind::Text { .. } => "input",
            model::RequestKind::Editor => "editor",
            model::RequestKind::Form => "form",
        };
        let request = awui_view::turns::InteractionRequest { id: request.id.clone(), kind: kind.into(), title: request.title.clone(), options: None, extra: Default::default() };
        let wire = match answer {
            session::Answer::Approve => awui_view::approval_fold::InteractionAnswer::Confirm { confirmed: true },
            session::Answer::Deny => awui_view::approval_fold::InteractionAnswer::Confirm { confirmed: false },
            session::Answer::DenyWithReason(_) => awui_view::approval_fold::InteractionAnswer::Confirm { confirmed: false },
            session::Answer::Choice(value) => awui_view::approval_fold::InteractionAnswer::Select { value },
            session::Answer::Input(value) => awui_view::approval_fold::InteractionAnswer::Input { value },
            session::Answer::Editor(value) => awui_view::approval_fold::InteractionAnswer::Editor { value },
            session::Answer::Form(data) => awui_view::approval_fold::InteractionAnswer::Form { data },
            session::Answer::Cancel => awui_view::approval_fold::InteractionAnswer::Cancel,
        };
        let folded = awui_view::approval_fold::fold_request(&request, &wire);
        self.request_drafts.folded = Some((folded, self.now));
    }

    /// Fold by the pending request's id without borrowing it while mutably answering.
    fn fold_answer_with(&mut self, id: &str, answer: session::Answer) {
        if let Some(request) = self.requests.iter().find(|r| r.id == id).cloned() {
            self.fold_answer(&request, answer);
        }
    }

    /// Stop the run a waiting request is part of (`ApprovalStack`'s third choice). Only the server settles it:
    /// the request card leaves when the stream says so, never because a button was pressed.
    fn stop_request_run(&mut self, _id: &str) {
        self.stop_run();
    }

    /// A form request's document is fetched once per id, on a worker thread; the reply parsed by the
    /// shared `interaction_form` reader. Fixture menus use the fake harness's own form HTML so scenes
    /// draw the identical controls a live `formquestion` raises.
    fn load_form(&mut self, id: &str) {
        if self.request_drafts.form_source.contains_key(id) || self.form_rx.contains_key(id) {
            return;
        }
        let live = self.session.as_ref().map(|session| (session.base.clone(), session.chat_id.clone()));
        let (tx, rx) = std::sync::mpsc::channel::<request_ui::FormSource>();
        self.form_rx.insert(id.to_string(), rx);
        self.request_drafts.form_source.insert(id.to_string(), request_ui::FormSource::Loading);
        let id = id.to_string();
        std::thread::spawn(move || {
            let source = match live {
                Some((base, chat_id)) => match awui_client::Client::new(base.as_str()) {
                    Ok(client) => match client.form_document(&chat_id, &id) {
                        Ok(html) => request_ui::FormSource::Ready(awui_view::interaction_form::parse_native_form(&html)),
                        Err(error) => request_ui::FormSource::Unavailable(error.to_string()),
                    },
                    Err(error) => request_ui::FormSource::Unavailable(error.to_string()),
                },
                None => request_ui::FormSource::Ready(awui_view::interaction_form::parse_native_form(crate::fixture::FAKE_FORM_HTML)),
            };
            let _ = tx.send(source);
        });
    }

    /// Seed answer fields for the current pending list, and fetch any form the card needs, once each.
    fn request_data(&mut self, now: f64) -> bool {
        let pending = self.requests.clone();
        let expired = self.request_drafts.retain(&pending, now);
        for r in &pending {
            if matches!(r.kind, model::RequestKind::Form) {
                self.load_form(&r.id);
                continue;
            }
            if matches!(r.kind, model::RequestKind::Text { .. } | model::RequestKind::Editor) {
                let secret = matches!(r.kind, model::RequestKind::Text { secret: true });
                self.request_drafts.answers.entry(r.id.clone()).or_insert_with(|| {
                    let mut edit = rune::TextEdit::new(r.prefill.as_str());
                    if secret { edit = edit.secure(); }
                    edit.focused = true;
                    edit
                });
            }
        }
        // The form answer arrives from its own channel; a stale id is dropped with its request.
        let ready: Vec<(String, request_ui::FormSource)> = self.form_rx.iter_mut().filter_map(|(id, rx)| rx.try_recv().ok().map(|reply| (id.clone(), reply))).collect();
        let arrived = !ready.is_empty();
        for (id, source) in ready {
            self.form_rx.remove(&id);
            self.request_drafts.form_source.insert(id, source);
        }
        expired || arrived
    }

    /// Send the new title. A live chat asks the server and shows the title it kept; a demo window renames its tab.
    /// One Races request on a worker; its answer lands in the pump. A window with no server has nothing to ask.
    fn race_call(&mut self, work: impl FnOnce(awui_client::Client) -> race_ui::Reply + Send + 'static) -> bool {
        let Some(base) = self.base.clone() else { return false };
        let Ok(client) = awui_client::Client::new(base.as_str()) else { return false };
        self.races.busy = true;
        self.races.error = None;
        self.races.waiting = self.races.race.as_ref().map(|race| race.id.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        self.race_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(work(client));
        });
        true
    }

    /// Open the Races room on one comparison, or on the list. A window with no server shows the sample.
    fn open_race(&mut self, id: Option<String>) {
        let r = &mut self.races;
        r.open = true;
        r.notice = None;
        r.cleaned = None;
        r.diff = None;
        r.discard.clear();
        if self.base.is_none() {
            let sample = race_ui::sample();
            match id {
                Some(_) => self.races.race = Some(sample),
                None => {
                    self.races.race = None;
                    self.races.list = Some(vec![sample]);
                }
            }
            return;
        }
        match id {
            Some(id) => {
                self.races.waiting = Some(id.clone());
                self.race_call(move |c| race_ui::Reply::Race(id.clone(), c.race(&id).map_err(|e| e.to_string())));
            }
            None => {
                self.races.race = None;
                self.race_call(|c| race_ui::Reply::List(c.races().map_err(|e| e.to_string())));
            }
        }
    }

    /// Read what is on screen again: the race, or the list.
    fn race_refresh(&mut self) {
        if self.races.busy {
            return;
        }
        match self.races.race.as_ref().map(|r| r.id.clone()) {
            Some(id) => {
                self.races.waiting = Some(id.clone());
                self.race_call(move |c| race_ui::Reply::Race(id.clone(), c.race(&id).map_err(|e| e.to_string())));
            }
            None => {
                self.race_call(|c| race_ui::Reply::List(c.races().map_err(|e| e.to_string())));
            }
        }
    }

    /// Pick a winner: kept in its worktree, or its changes applied to the project (the room's choice).
    fn race_pick(&mut self, chat: &str) {
        let Some(id) = self.races.race.as_ref().map(|r| r.id.clone()) else { return };
        if self.races.busy {
            return;
        }
        let request = awui_api::RaceWinnerRequest { chat_id: chat.to_string(), mode: Some(if self.races.apply { "apply" } else { "keep" }.into()), extra: Default::default() };
        let asked = self.race_call(move |c| race_ui::Reply::Picked(c.race_winner(&id, &request).map(|done| (done.race, done.instructions)).map_err(|e| e.to_string())));
        if !asked {
            // The sample: mark the pick so the cleanup can be seen.
            if let Some(race) = self.races.race.as_mut() {
                race.winner_chat_id = Some(chat.to_string());
                for m in &mut race.members {
                    m.winner = m.chat_id == chat;
                }
                self.races.notice = Some("Its branch is kept. Merge it when you are ready.".into());
            }
        }
    }

    /// Clean up the losers, with the branches the person agreed to discard.
    fn race_cleanup(&mut self) {
        let Some(id) = self.races.race.as_ref().map(|r| r.id.clone()) else { return };
        if self.races.busy {
            return;
        }
        let request = awui_api::RaceCleanupRequest { discard: self.races.discard.clone(), extra: Default::default() };
        self.race_call(move |c| race_ui::Reply::Cleaned(c.race_cleanup(&id, &request).map(|done| (done.race, done.results)).map_err(|e| e.to_string())));
    }

    /// Show one member's file diff under its card, or fold it when it is the one open.
    fn race_diff(&mut self, chat: &str, path: &str) {
        if self.races.diff.as_ref().is_some_and(|(c, p, _)| c == chat && p == path) {
            self.races.diff = None;
            return;
        }
        let Some(id) = self.races.race.as_ref().map(|r| r.id.clone()) else { return };
        let (chat, path) = (chat.to_string(), path.to_string());
        let key = chat.clone();
        let asked = {
            let (chat, path) = (chat.clone(), path.clone());
            self.race_call(move |c| race_ui::Reply::Diff(key, c.race_member_diff(&id, &chat, &path).map(|d| (d.path, d.diff)).map_err(|e| e.to_string())))
        };
        if !asked {
            self.races.diff = Some((chat, path, None));
        }
    }

    /// Open Compare agents: the chat's own harness and the other available ones are offered, read from the server's
    /// bootstrap on a worker (a window with no server offers the sample's).
    fn open_compare(&mut self) {
        let own = self.session.as_ref().and_then(|x| x.value.get("harnessId")).and_then(serde_json::Value::as_str).map(str::to_string)
            .or_else(|| (!self.start.harness.is_empty()).then(|| self.start.harness.clone()));
        self.compare = compare_ui::CompareState { open: true, ..Default::default() };
        self.compare.prompt.focused = true;
        let Some(client) = self.session.as_ref().and_then(|x| x.file_client()).map(|(c, _)| c).or_else(|| self.start_client()) else {
            self.compare.agents = compare_ui::sample_agents();
            self.compare.chosen = compare_ui::first_choices(&self.compare.agents, own.as_deref().or(Some("pi")));
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        self.compare_rx = Some(rx);
        std::thread::spawn(move || {
            let agents = client.bootstrap().map(|b| b.harnesses.into_iter().filter(|h| h.available).map(|h| compare_ui::Agent { id: h.id, name: h.display_name }).collect()).unwrap_or_default();
            let _ = tx.send(compare_ui::Reply::Agents(agents));
        });
    }

    /// Start the comparison: one request for every chosen agent. The started chats open (the first in view), and the
    /// dialog closes unless an agent failed to start, when it stays to say which and why.
    fn start_compare(&mut self) {
        if !compare_ui::ready(&self.compare) {
            return;
        }
        let target = self.session.as_ref().and_then(|x| x.file_client())
            .or_else(|| self.start_client().zip(self.start.workspace.as_ref().map(|w| w.id.clone())));
        let Some((client, workspace)) = target else { return };
        let own = self.session.as_ref().and_then(|x| x.value.get("harnessId")).and_then(serde_json::Value::as_str).map(str::to_string)
            .or_else(|| (!self.start.harness.is_empty()).then(|| self.start.harness.clone()));
        let own_model = if self.session.is_some() { self.model.clone() } else { self.start.model.clone().unwrap_or_default() };
        let request = compare_ui::request(&self.compare, &workspace, own.as_deref(), &own_model);
        self.compare.busy = true;
        self.compare.error = None;
        self.compare.failures.clear();
        let names: std::collections::HashMap<String, String> = self.compare.agents.iter().map(|a| (a.id.clone(), a.name.clone())).collect();
        let (tx, rx) = std::sync::mpsc::channel();
        self.compare_rx = Some(rx);
        std::thread::spawn(move || {
            let reply = client.compare(&request).map_err(|e| e.to_string()).and_then(|response| {
                if response.results.is_empty() {
                    return Err("No worktrees were created".to_string());
                }
                let started = response.results.iter().filter_map(|r| r.snapshot.as_ref().map(|chat| chat.chat_id.clone())).collect();
                let failed = response
                    .results
                    .iter()
                    .filter_map(|r| r.error.as_ref().map(|why| format!("{}: {why}", r.tree.as_ref().map(|t| t.path.clone()).unwrap_or_else(|| names.get(&r.harness_id).cloned().unwrap_or_else(|| r.harness_id.clone())))))
                    .collect();
                Ok((started, failed))
            });
            let _ = tx.send(compare_ui::Reply::Started(reply));
        });
    }

    fn rename_chat(&mut self) {
        let title = self.rename.text.text.trim().to_string();
        if title.is_empty() || self.rename.busy {
            return;
        }
        let Some(session) = self.session.as_ref() else {
            self.apply_title(&title);
            rename_ui::close(self);
            return;
        };
        let (client, chat_id) = (session.file_client().map(|(c, _)| c), session.chat_id.clone());
        let Some(client) = client else { return };
        self.rename.busy = true;
        self.rename.error = None;
        let (tx, rx) = std::sync::mpsc::channel();
        self.rename_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(client.rename(&chat_id, &title).map_err(|e| e.to_string()));
        });
    }

    /// The title the tab strip, the header and the sidebar row all show.
    fn apply_title(&mut self, title: &str) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            *tab = title.to_string();
        }
        if let Some(row) = self.tab_rows.get(self.active_tab).and_then(|r| self.rows.get_mut(*r)) {
            let row_id = row.id.clone();
            row.title = title.to_string();
            if let Some(session) = self.sessions.sessions.iter_mut().find(|session| session.id == row_id) {
                session.title = title.to_string();
            }
        }
    }

    /// Compact the chat's context. Only while idle; a refusal is a notice in the server's words.
    /// The wall clock in milliseconds, for hints that compare against the server's own timestamps.
    fn wall_now(&self) -> f64 {
        wall_ms()
    }

    /// The last run's usage-limit stop, if it ended on one and nothing runs now (`limitStop`); the chat's own
    /// error or notice names the limit, and a "resets 5pm" in it is read in this machine's clock.
    fn limit_stop(&self) -> Option<awui_view::limit_stop::LimitStop> {
        let status = if self.working { awui_view::turns::ChatStatus::Running } else { awui_view::turns::ChatStatus::Idle };
        let offset = local_offset_ms();
        awui_view::limit_stop::limit_stop(&self.chat_items, status, None, "", self.wall_now(), offset, offset).filter(|stop| !stop.handled_in(&self.chat_items))
    }

    /// Where a dismissal of the recovery card is remembered: one flag per chat and per stop, so a later limit asks again.
    fn limit_dismiss_key(&self, stop_id: &str) -> String {
        format!("recover.{}.{stop_id}.dismissed", self.session.as_ref().map_or("", |s| s.chat_id.as_str()))
    }

    /// Appoint the server's own "continue" (or cancel it); the server keeps it with every window closed.
    fn schedule_continue(&mut self, at: Option<f64>) {
        let Some(session) = &self.session else {
            self.continue_at = at;
            return;
        };
        let (chat, before) = (session.chat_id.clone(), std::mem::replace(&mut self.continue_at, at));
        self.command(lanes::Effect::None, move |client, chat| client.continue_at(chat, at.map(|at| at as i64)).map(|at| at.into()), move |s, reply| {
            let here = s.session.as_ref().is_some_and(|session| session.chat_id == chat);
            let set = match reply {
                Ok(set) => set.as_f64(),
                Err(error) => {
                    s.toasts.push("continue-failed", &format!("Could not schedule that: {error}"), toasts::Kind::Danger, s.now);
                    before
                }
            };
            if here { s.continue_at = set; }
        });
    }

    /// Forget a pressed end-Retry once its turn no longer ends in error (it ran, or settled).
    fn clear_turn_retry_if_settled(&mut self) {
        if self.turn_retry_sent.as_deref().is_some_and(|id| !self.turns.iter().any(|t| t.id == id && matches!(t.ending, Some(awui_view::turns::TurnEnding::Error { .. })))) {
            self.turn_retry_sent = None;
        }
    }

    /// Send the continue prompt now (`CONTINUE_TEXT`), which also clears an appointment the server held.
    fn continue_now(&mut self) {
        self.tell(lanes::Effect::None, "continue-failed", "continue", |client, chat| {
            client.send_message(chat, awui_view::limit_stop::CONTINUE_TEXT).map(|()| serde_json::Value::Null)
        });
    }

    /// Hide the card for this stop; a scheduled continue is cancelled with it, as the web does.
    fn dismiss_limit(&mut self, stop_id: &str) {
        if self.continue_at.is_some() {
            self.schedule_continue(None);
        }
        let key = self.limit_dismiss_key(stop_id);
        self.prefs.set_flag(&key, true);
    }

    fn compact_chat(&mut self) {
        self.compact_with(String::new());
    }

    /// Compact, with the words `/compact` was given if it had any.
    fn compact_with(&mut self, focus: String) {
        if self.session.is_none() {
            self.toasts.push("compact", "Compacting this chat…", toasts::Kind::Plain, self.now);
            return;
        }
        self.command(lanes::Effect::None,
            move |client, chat| client.compact(chat, Some(focus.as_str()).filter(|focus| !focus.is_empty())).map(|()| serde_json::Value::Null),
            |s, reply| match reply {
                Ok(_) => s.toasts.push("compact", "Compacting this chat…", toasts::Kind::Plain, s.now),
                Err(error) => s.toasts.push("compact-failed", &format!("Could not compact: {error}"), toasts::Kind::Danger, s.now),
            });
    }

    /// Give the open chat a command (`lanes.rs`): it leaves after the ones before it, off this thread.
    fn command(&mut self, effect: lanes::Effect, run: impl FnMut(&awui_client::Client, &str) -> lanes::Reply + Send + 'static, done: impl FnOnce(&mut State, lanes::Reply) + 'static) {
        lanes::give(self, lanes::Command { key: composer_send::new_key(), effect, sent: None, run: Box::new(run), done: Box::new(done) });
    }

    /// The same where only a refusal has anything to say: "Could not {what}: …".
    fn tell(&mut self, effect: lanes::Effect, notice: &'static str, what: &'static str, run: impl FnMut(&awui_client::Client, &str) -> lanes::Reply + Send + 'static) {
        self.command(effect, run, move |s, reply| if let Err(error) = reply {
            s.toasts.push(notice, &format!("Could not {what}: {error}"), toasts::Kind::Danger, s.now);
        });
    }

    /// Stop the run: the button says so at once, the server settles it, and the status event turns it back into Send.
    fn stop_run(&mut self) {
        if self.session.is_none() { self.working = false; }
        self.tell(lanes::Effect::Stopping, "stop-failed", "stop", |client, chat| client.stop(chat).map(|()| serde_json::Value::Null));
    }

    /// Whether the harness can take a steer / follow-up mid-run (its declared capabilities).
    /// A fixture without a live session can declare its own for the composer-modes still.
    pub(crate) fn supports_steer(&self) -> bool {
        match self.session.as_ref() {
            Some(s) => s.capability("supportsSteer"),
            None => self.fixture_steer,
        }
    }

    pub(crate) fn supports_follow_up(&self) -> bool {
        match self.session.as_ref() {
            Some(s) => s.capability("supportsFollowUp"),
            None => self.fixture_steer,
        }
    }

    /// The setting narrowed by the harness's declared capabilities (shared/followup-mode.ts).
    pub(crate) fn effective_followup(&self) -> composer_send::SendMode {
        composer_send::effective_followup(self.followup_mode.as_ref(), self.supports_steer(), self.supports_follow_up())
    }

    /// Whether the open chat's last prompt is still on its way.
    pub(crate) fn sending(&self) -> bool { self.session.as_ref().is_some_and(|session| self.lanes.sending(&session.chat_id)) }

    /// Send through the primary action, a caret override or Enter, which resolves Steer/Queue while
    /// the harness is settling. The shared wire send preserves attachments and idempotent retries.
    pub(crate) fn send_mode(&mut self, mode: crate::composer_send::SendMode, tx: &mut rune::Tx) {
        if self.sending() { return; }
        if remote_ui::open_remote(self).is_some_and(|remote| remote.read_only) {
            self.toasts.push("remote-read-only", "The linked chat is read only", toasts::Kind::Warn, self.now);
            return;
        }
        // A side question never lands in this chat, so a run in progress and what its harness can take do not matter.
        let mode = if awui_view::chat_actions::side_command(&self.draft.text).is_some() { crate::composer_send::SendMode::Normal } else { mode };
        let (steer, follow_up) = (self.supports_steer(), self.supports_follow_up());
        // Refuse the modes the harness cannot take before any HTTP call, with the server's wording.
        if matches!(mode, crate::composer_send::SendMode::Steer) && !steer {
            let now = self.now;
            self.toasts.push("send-unsupported", "This harness cannot steer", toasts::Kind::Danger, now);
            return;
        }
        if matches!(mode, crate::composer_send::SendMode::FollowUp) && !follow_up {
            let now = self.now;
            self.toasts.push("send-unsupported", "This harness has no follow-up queue", toasts::Kind::Danger, now);
            return;
        }
        self.send_wire_mode(mode.as_str(), tx);
    }

    /// This one menu action goes through the same send body as the other modes. Stopping and the
    /// next prompt are the server's one transition; calling Session::stop here would lose a race.
    pub(crate) fn send_stop_and_send(&mut self, tx: &mut rune::Tx) {
        self.send_wire_mode("stopAndSend", tx);
    }

    fn send_wire_mode(&mut self, mode: &'static str, tx: &mut rune::Tx) {
        if self.sending() { return; }
        if remote_ui::open_remote(self).is_some_and(|remote| remote.read_only) {
            self.toasts.push("remote-read-only", "The linked chat is read only", toasts::Kind::Warn, self.now);
            return;
        }
        // The web's submit: only the visible prose decides the prompt; image tokens aren't content.
        let value = crate::composer_send::image_only_text(&self.draft.text, &self.composer.refs);
        // But the text the server receives is the draft verbatim (with its `[Image #N]` placeholders).
        let raw = self.draft.text.trim().to_string();
        if value.is_empty() || self.draft.text.len() > crate::composer_send::MAX_MESSAGE_CHARS {
            return;
        }
        // Sending a prompt stops any reply still being read aloud (web App.tsx send).
        crate::voice_ui::stop_reading(self);
        // A side question comes before the mode: typed while this chat runs, it must not land in the run.
        if awui_view::chat_actions::side_command(&raw).is_some() {
            crate::ui::send(self, tx);
            return;
        }
        // Only a normal Enter interprets the other slash commands. A steer, queued follow-up or stop-and-send
        // carries its text through the mode chosen for the active run, never as a command.
        if mode == "normal" {
            if let Some(cmd) = awui_view::commands::app_command(&raw) {
                // /compact and /rename are server-driven, /new opens the start screen; others aren't
                // in the catalogue, so fall through as a plain-prompt send (web: chat-actions.ts).
                match cmd.name.as_str() {
                    "compact" => {
                        self.draft = TextEdit::new("");
                        self.draft.focused = true;
                        self.compact_with(cmd.arg);
                        return;
                    }
                    "rename" if !cmd.arg.is_empty() => {
                        self.draft = TextEdit::new("");
                        self.draft.focused = true;
                        self.tell(lanes::Effect::None, "rename-failed", "rename", move |client, chat| client.rename(chat, &cmd.arg).map(Into::into));
                        return;
                    }
                    "new" => {
                        self.draft = TextEdit::new("");
                        self.draft.focused = true;
                        self.show_start();
                        return;
                    }
                    _ => {
                        // Not in the app catalogue: leave the slash command as plain message text.
                    }
                }
            }
        }
        let (images, attachments, compact_first) = (
            crate::composer_send::outgoing(&self.composer.images),
            crate::composer_send::attachments_of(&self.composer.pastes),
            false,
        );
        let key = crate::composer_send::attempt_key(self.composer.attempt.as_ref(), &raw, mode, &self.composer.images, &attachments, compact_first, &crate::composer_send::new_key());
        let attempt = crate::composer_send::Attempt { key: key.clone(), text: raw.clone(), mode, image_ids: self.composer.images.iter().map(|p| p.id).collect(), attachments: attachments.clone(), compact_first };
        self.recall = None;
        self.draft = TextEdit::new("");
        self.draft.focused = true;
        let (staged_images, refs, pastes) = (std::mem::take(&mut self.composer.images), std::mem::take(&mut self.composer.refs), std::mem::take(&mut self.composer.pastes));
        crate::composer_send::clear_after_send(&mut self.composer);
        if self.session.is_none() {
            // The demo transcript just appends the prompt; the fake player answers it.
            crate::feed::push_capped(&mut self.messages, crate::feed::Message::prompt(&raw));
            self.player.stream = None;
            self.player.next_turn_at = self.now + crate::feed::TURN_GAP_SECONDS;
            tx.request_poll();
            return;
        }
        let draft_key = composer_ui::draft_key(self).unwrap_or_default();
        lanes::give(self, lanes::Command {
            key,
            effect: lanes::Effect::None,
            sent: Some(lanes::Sent { draft_key, text: raw.clone(), images: staged_images, refs, pastes, attempt }),
            run: Box::new(move |client, chat| {
                let body = crate::composer_send::body_for(&raw, mode, &images, &attachments, compact_first);
                client.send_message_body(chat, &body, None).map(|()| serde_json::Value::Null)
            }),
            done: Box::new(|_, _| {}),
        });
    }

    /// Background stream commits normally snap. Opt into motion only when
    /// the very row leaving this frame has a confirmed prompt in the next.
    fn apply_stream(&mut self, tx: &mut Tx) {
        let before = std::mem::take(&mut self.queued);
        self.apply_session();
        if (0..before.len()).any(|i| {
            let source = queue_ui::motion_key(&before, i);
            self.queue_arrivals.values().any(|key| key == &source)
        }) {
            tx.animated();
        }
    }

    /// Draw the open chat from its record: the turns, what waits on the person, the checklist, whether it runs.
    fn apply_session(&mut self) {
        crate::voice_ui::stop_reading_for_chat(self);
        self.island.dirty = true;
        lanes::overlay(self);
        let Some(session) = &self.session else { return };
        if self.fallback.chat_id.as_deref() != Some(session.chat_id.as_str()) { self.fallback = fallback_ui::FallbackState::default(); }
        if let Some(pending) = self.rotation.as_ref()
            && (pending.chat_id != session.chat_id || session.busy()) {
            self.rotation = None;
        }
        // Another chat remounts `StatusStack`, so its recoverable lost notice stays behind (web `key={chatId}`).
        if Some(session.chat_id.clone()) != self.lost_queue_chat {
            self.lost_queue_notice = false;
            self.lost_queue_chat = None;
        }
        // Another chat's pictures are a new mount: the store forgets them, and the viewer closes.
        let same_chat = self.images_chat.as_deref() == Some(session.chat_id.as_str());
        if !same_chat {
            // Drop the outgoing editor and any pending queue reply with its chat.
            self.queue_edit = None;
            self.effort_origin = None;
            self.queue_rx = None;
            self.queue_busy = false;
            self.images.clear();
            self.image_viewer = None;
            self.images_chat = Some(session.chat_id.clone());
            self.images_sync_at = 0.0;
        }
        let chat_id = session.chat_id.clone();
        self.turn_page(&chat_id);
        let from = self.session.as_mut().map_or(0, session::Session::take_changed);
        let Some(session) = &self.session else { return };
        let kept = fold::Kept { turns: std::mem::take(&mut self.turns), source: std::mem::take(&mut *self.source), items: std::mem::take(&mut self.chat_items), cache: std::mem::take(&mut self.fold_cache) };
        let folded = performance::fold(self.overlay, || fold::refold(kept, &session.value, from));
        let queued = queue_ui::rows(&folded.queue);
        self.queue_arrivals = if same_chat {
            queue_ui::arrivals(&session.value, &queued)
        } else {
            Default::default()
        };
        // The ledger compares the snapshot over the turns currently drawn: an appended turn
        // only gets new keys, a changed turn bumps its own revision, and a replaced or
        // reordered record re-keys every row (a jump target from the old list is forgotten).
        let ledger = &mut self.ledger;
        let turns_drawn = &mut self.turns_drawn;
        ledger.merge_from(turns_drawn, &folded.turns, folded.fresh_from);
        self.turns = folded.turns;
        *self.source = folded.source;
        self.jobs = awui_view::job_progress::job_progress(&folded.items, folded.working);
        self.background_jobs = folded.jobs.clone();
        self.cold = Some(cold_input(&session.value, &folded.items));
        self.continue_at = session.value.get("continueAt").and_then(serde_json::Value::as_f64);
        self.chat_items = folded.items;
        self.fold_cache = folded.cache;
        self.workspace_path = session.value.get("workspace").and_then(|w| w.get("path")).and_then(serde_json::Value::as_str).unwrap_or("").to_string();
        self.requests = folded.requests;
        self.todos = folded.todos;
        self.working = folded.working;
        self.compacting = folded.compacting;
        // The queue changes on its own event too, so the redraw must not wait for a snapshot.
        self.queue = folded.queue;
        self.queued = queued;
        // A chat switch is a new composer mount: its own share lands, the prior chat never sweeps into it.
        context_sweep::reset(self, Some(context_details::ContextData::from_value(&session.value, &self.draft.text, self.wall_now())));
        if self.queue_edit.as_ref().is_some_and(|edit| !self.message_waits_for_edit(edit)) {
            self.move_lost_queue_draft_to_composer();
        }
        self.clear_turn_retry_if_settled();
        self.load_opinions_if_new_chat();
        self.read_config();
    }

    /// The chip labels and menu lists from the chat's own config: the model's name, the mode's label, the levels.
    fn read_config(&mut self) {
        let Some(session) = &self.session else { return };
        let Some(config) = session.value.get("config") else { return };
        let text = |v: &serde_json::Value, k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
        // One parsed catalogue per config value (`model_catalogue.rs`): every stream chunk
        // reaches here, so re-parsing the JSON each time cost the chat's whole model list.
        let catalog = self.catalogue.chat(self);
        self.model_options = catalog.iter().take(200).map(|m| (m.key.clone(), m.name.clone(), m.provider_name.clone().unwrap_or_default())).collect();
        // The chat's model chip names the model alone; its level has the separate thinking row (the web's
        // ModelPicker gets no thinking props in chat, while the start screen joins them in its one model chip).
        let current = config.get("model").and_then(|m| m.as_str());
        let picked: Vec<awui_client::ModelInfo> = catalog.iter().filter(|m| current.is_some_and(|key| m.key == key || m.id == key)).cloned().collect();
        let words = awui_view::model_label::chip_words(&awui_view::model_label::ChipInput { models: picked, model: current.map(str::to_string), fallback: Some("No model".into()), ..Default::default() });
        self.model = picker_ui::chip_label(&words, false);
        self.perm_options = config
            .get("permissionModes")
            .and_then(|m| m.as_array())
            .map(|list| list.iter().take(16).map(|m| (text(m, "id"), text(m, "label"), text(m, "description"))).collect())
            .unwrap_or_default();
        let mode = config.get("permissionMode").and_then(|m| m.as_str()).unwrap_or("");
        if let Some((_, label, _)) = self.perm_options.iter().find(|(id, ..)| id == mode) {
            self.permission = label.clone();
        }
        self.levels = config.get("thinkingLevels").and_then(|l| l.as_array()).map(|l| l.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
        if let Some(level) = config.get("thinkingLevel").and_then(|l| l.as_str()) {
            // One stop per level, so the level's own place is its stop.
            if let Some(stop) = self.levels.iter().position(|l| l == level) {
                if !self.effort_dragging && stop != self.effort_last_stop {
                    self.effort_last_stop = stop;
                    self.effort.target = effort_stop_x(self.levels.len(), crate::ui::TRACK_W, stop);
                    self.effort.armed = true;
                }
            }
        }
    }

    /// The level the effort slider's stop names: one of the harness's own levels.
    fn effort_label(&self) -> String { crate::ui::level_at(self.effort_last_stop, &self.levels) }

    /// Only a new level confirmed by this chat can land on dismissal.
    fn effort_motion(&self, label: El) -> El {
        let level = self.effort_label();
        if self.effort_origin.as_ref().is_some_and(|old| old != &level)
            && let Some(session) = &self.session
            && session.value["config"]["thinkingLevel"] == level
        {
            return label.key(format!("effort-label-{}-{level}", self.effort_open)).matched(format!("effort-{}-{level}", session.chat_id)).matched_motion(theme::SPRING_ANIM);
        }
        label
    }

    /// How many stops the shared slider draws now: the start screen's own while its effort menu is open, else one per
    /// level of this chat (the five stand-in words when the harness lists none).
    fn effort_count(&self) -> usize {
        if self.start.menu.as_deref() == Some("effort") {
            return crate::picker_ui::start_stops(self).len();
        }
        if self.side_question.menu == Some("effort") { return side_ui::stops(self).len(); }
        if self.side.menu == Some(side_tabs_ui::Menu::Effort) { return side_ui::levels(self).len(); }
        crate::ui::level_count(&self.levels)
    }

    /// The shared slider settled on a chat stop: remember it and tell the harness.
    fn set_effort_stop(&mut self, stop: usize) {
        self.effort_last_stop = stop.min(crate::ui::level_count(&self.levels) - 1);
        self.send_effort();
    }

    /// The slider settled on a stop: tell the harness the level it names (only a chat that has levels).
    fn send_effort(&mut self) {
        if !self.levels.is_empty() {
            let level = self.effort_label();
            self.patch_config(serde_json::json!({ "thinkingLevel": level }));
        }
    }

    /// Send a config change for this chat; it is drawn at once, and a refusal is a notice and the old value back.
    fn patch_config(&mut self, patch: serde_json::Value) {
        if let Some(confirm) = self.scene_config { return confirm(self, patch); }
        self.tell(lanes::Effect::Config(patch.clone()), "config-failed", "change that", move |client, chat| client.patch_config(chat, &patch).map(|_| serde_json::Value::Null));
    }

    /// What a fresh listing may say away from the window, from this device's own flags (the web's `notify`
    /// and `chime` storage keys): the OS note and the chime, each gated on its own switch.
    pub(crate) fn notify_decisions(&self) -> (bool, bool) {
        (self.prefs.flag("notify"), self.prefs.flag("chime"))
    }

    /// Take a fresh listing: rows and groups are redrawn, and the open chat, the tabs and the highlighted row are found
    /// again by id, so a list that reorders under the pointer never moves what is open.
    fn apply_listing(&mut self, overview: &awui_view::session_groups::SessionsOverview) {
        *self.sessions = overview.clone();
        let shown = if unified_sidebar::enabled(self) { overview.clone() } else { session_nav::filtered(self) };
        let listed = inbox::inbox(&shown, wall_ms());
        let mut rows = listed.rows.clone();
        if !unified_sidebar::enabled(self) {
            // Recent renders sessions the selected harness/filter omits from its listing, so the
            // authoritative overview's complete subline fills those rows' description too.
            let full = inbox::inbox(&self.sessions, wall_ms());
            let labels: std::collections::HashMap<&str,&str> = full.rows.iter().map(|row| (row.id.as_str(),row.subtitle.as_str())).collect();
            for row in &mut rows {
                if let Some(subtitle) = labels.get(row.id.as_str()) {
                    row.subtitle = (*subtitle).to_owned();
                }
            }
        }
        let open_chat = self.session.as_ref().map(|s| s.chat_id.clone());
        if DESKTOP.load(Ordering::Relaxed) && !self.window_focused {
            let (notify_on, chime_on) = self.notify_decisions();
            let alerts = desktop::alerts(&self.rows, &rows);
            if notify_on {
                desktop::notify(alerts.clone());
            }
            if chime_on && !alerts.is_empty() {
                desktop::chime();
            }
        }
        // The dock is where a notice lives, not only the OS: a chat that started asking or finished working
        // arrives as a toast with its session id, so pressing it opens that chat. The currently open chat
        // is already on screen and a first listing establishes a baseline rather than a burst of arrivals.
        let open_chat_id = self.session.as_ref().map(|s| s.chat_id.clone());
        // A background tab whose run just finished takes its unread dot (the web's markUnread),
        // on the same Working-to-settled transition the dock's arrival card reads.
        let previous_states: std::collections::HashMap<&str, crate::feed::RowState> = self.rows.iter().map(|row| (row.id.as_str(), row.state)).collect();
        let finished = rows.iter().filter_map(|row| {
            let prev = previous_states.get(row.id.as_str()).copied();
            toasts::row_arrival(prev, row.state).filter(|a| *a == toasts::Arrival::Finished).map(|_| row.id.clone())
        }).collect::<Vec<_>>();
        if !finished.is_empty() { self.tab_lifecycle.mark_finished(&finished); }
        // The main window already says so.
        if !popout::is_child() { toasts::apply_arrivals(&mut self.toasts, &self.rows, &rows, open_chat_id.as_deref(), self.now, Some(overview)); }
        if DESKTOP.load(Ordering::Relaxed) {
            let ids = |keep: &dyn Fn(&awui_view::session_groups::ProjectSession) -> bool| overview.sessions.iter().filter(|s| keep(s)).map(|s| s.id.clone()).collect::<Vec<_>>();
            desktop::set_attention(&ids(&|s| s.asking == Some(true)), &ids(&|s| s.unread == Some(true)));
        }
        self.rows = rows;
        self.items = inbox::items(&listed, &self.folded);
        self.inbox = listed;
        self.open_row = open_chat
            .as_deref()
            .and_then(|chat| self.rows.iter().position(|r| r.live_chat.as_deref() == Some(chat)))
            .or_else(|| self.tab_lifecycle.current_id().and_then(|id| self.rows.iter().position(|r| r.id == id)));
        self.sync_tab_projection();
    }

    /// Close a tab: the neighbour on its left takes the screen (or the right one at the edge); the last tab leaves
    /// the start screen's empty chat. It only puts the tab away: a run goes on, and unsent words are kept.
    pub(crate) fn close_tab(&mut self, i: usize) {
        let Some(tab) = self.tab_lifecycle.state.tabs.get(i).filter(|tab| tab.pinned != Some(true)).cloned() else { return };
        let mark = tab_browser::live_mark(self, i, &tab);
        self.put_tab_away(i);
        let title = tab_browser::display_title(&tab);
        let said = match mark {
            tab_browser::LiveMark::Asking => format!("“{title}” is still waiting for your answer."),
            tab_browser::LiveMark::Working => format!("“{title}” keeps running."),
            tab_browser::LiveMark::Idle => return,
        };
        if !self.tab_lifecycle.is_closed(&tab.key) { return; }
        let (key, now) = (tab.key, self.now);
        self.toasts.push_with_action(&format!("put-away:{key}"), &said, "Reopen", now, move |s| s.reopen_tab(Some(&key)));
    }

    /// `close_tab` without its notice (a pop-out takes the chat over).
    pub(crate) fn put_tab_away(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        if self.tab_lifecycle.state.tabs.get(i).is_some_and(|tab| tab.pinned == Some(true)) { return; }
        let was_active = self.active_tab == i;
        if was_active { self.capture_tab_session(); }
        let Some(tab) = self.tab_lifecycle.close(i) else { return };
        if awui_view::open_chats::is_draft(&tab) { self.put_draft_away(tab.clone()); }
        let closing_room = was_active && tab.room_id.is_some();
        if closing_room {
            self.room_ui.view = false;
            self.room_stream = None;
            self.team.active_room = None;
        }
        self.pages.retain(|page| !page.is_of(tab.chat_id.as_deref()));
        if let Some(native) = tab.session_id {
            self.prefs.set_tab_scroll(&native, None);
            self.prefs.set_tab_folds(&native, &[]);
            if self.memento_session.as_deref() == Some(native.as_str()) { self.memento_session = None; }
        }
        self.sync_tab_projection();
        self.tab_lifecycle.save(&mut self.prefs);
        if self.tabs.is_empty() {
            // A window opened for one chat has nothing left to show.
            if popout::is_child() { self.popouts.quit = true; }
            // The last tab leaves a start screen rather than touching other harnesses, and an empty one.
            self.load_draft_tab();
            self.show_start();
            return;
        }
        if was_active {
            if closing_room {
                let next = self.active_tab;
                self.activate_tab(next);
            } else if self.is_draft_tab(self.active_tab) {
                self.session = None;
                self.load_draft_tab();
                self.show_start_surface();
            } else if let Some(room) = self.tab_lifecycle.state.tabs.get(self.active_tab).and_then(|tab| tab.room_id.clone()) {
                crate::room_ui::open(self, &room);
            } else if !self.foreground_current_tab() {
                if let Some(row) = self.tab_rows.get(self.active_tab).copied().filter(|row| *row < self.rows.len()) {
                    self.open_row(row);
                }
            }
        } else if self.session.is_none() && !self.tab_lifecycle.tab_is_draft(self.active_tab) {
            self.foreground_current_tab();
        }
    }

    /// Put the shown draft tab's own words and attachments in the composer (nothing, when no draft is shown), before its
    /// start screen saves what the composer holds under its key.
    pub(crate) fn load_draft_tab(&mut self) {
        let key = self.tab_lifecycle.state.tabs.get(self.tab_lifecycle.active_index()).filter(|tab| awui_view::open_chats::is_draft(tab)).map(|tab| tab.key.clone()).unwrap_or_default();
        self.draft = TextEdit::new(&self.prefs.tab_draft(&key).unwrap_or_default());
        (self.composer.images, self.composer.refs, self.composer.pastes) = self.attachment_drafts.restore(&key);
    }

    /// A closed draft exists nowhere else: its words leave the prefs and wait with its tab, and a notice offers it back.
    fn put_draft_away(&mut self, tab: awui_view::tabs::Tab) {
        let words = self.prefs.tab_draft(&tab.key).unwrap_or_default();
        self.prefs.set_tab_draft(&tab.key, None);
        let (images, _, pastes) = self.attachment_drafts.restore(&tab.key);
        if words.is_empty() && images.is_empty() && pastes.is_empty() { return; }
        let title = awui_view::open_chats::draft_title(&words);
        let said = if words.is_empty() { "Unsent chat closed.".to_string() } else { format!("Unsent chat “{title}” closed.") };
        let (key, now) = (tab.key.clone(), self.now);
        self.tab_lifecycle.keep_closed(awui_view::tabs::Tab { title, ..tab }, words);
        self.toasts.push_with_action(&format!("closed-draft:{key}"), &said, "Undo", now, move |s| s.reopen_tab(Some(&key)));
    }

    /// Whether a tab is the start screen waiting for its first prompt.
    fn is_draft_tab(&self, i: usize) -> bool {
        self.tab_lifecycle.tab_is_draft(i)
    }


    /// Open the chat behind a sidebar row, when the server has one live for it.
    fn open_row(&mut self, index: usize) {
        let Some(row) = self.rows.get(index) else { return };
        if self.base.is_some() && !row.handover && row.computer.is_none() {
            if let Some(index) = self.tab_lifecycle.index_of(&row.id) {
                self.activate_tab(index);
                return;
            }
        }
        self.open_row_direct(index);
    }

    /// `open_row` without its "already a tab" redirect, for `activate_tab` itself. A tab restored at
    /// startup holds no reader until it is opened, so `activate_tab` falls back to its row: calling
    /// `open_row` there would redirect straight back to `activate_tab` and recurse until the stack overflows.
    pub(crate) fn open_row_direct(&mut self, index: usize) {
        let (Some(base), Some(row)) = (self.base.clone(), self.rows.get(index).cloned()) else { return };
        if row.handover { self.room_stream = None; self.room_ui.view = false; self.open_handover(&row.id.clone()); return; }
        self.cancel_splash();
        self.room_stream = None;
        self.room_ui.view = false;
        self.picker = None;
        self.timeline.open = false;
        self.remote = crate::remote_ui::RemoteLink { chat: self.session.as_ref().map(|s| s.chat_id.clone()), ..Default::default() };
        let from = self.shown_tab();
        self.capture_tab_session();
        if let Some(session) = self.tab_lifecycle.select(&row.id) {
            self.active_tab = self.tab_lifecycle.active_index();
            let native = tab_state::canonical(&session);
            self.session = Some(session);
            self.restore_tab_mementos(&native);
            self.apply_session();
            self.reopen_file();
            self.tab_lifecycle.save(&mut self.prefs);
            return;
        }
        // A resume POST starts a harness and can take seconds. The worker does that wait, so the
        // UI thread keeps drawing and answering Wayland while the reply is pending.
        if row.computer.is_none() && row.live_chat.is_none() && row.id.is_empty() { return; }
        self.open_from = Some((from, false));
        // The strip and the sidebar follow the press now, not the answer.
        self.sync_tab_projection();
        self.open_row = Some(index);
        eprintln!("awui: opening {} ({})", row.title, if row.live_chat.is_some() { "live" } else { "resume" });
        self.open_off_thread(&row.title.clone(), &row.harness_id.clone(), &row.workspace.clone(), row.id.clone(), move || {
            if let Some(computer) = &row.computer {
                let remote_id = row.id.strip_prefix('@').map(str::to_string).unwrap_or_else(|| row.id.clone());
                awui_client::Client::new(&base).map_err(|error| error.to_string())
                    .and_then(|client| client.open_remote_session(&computer.id, &remote_id).map_err(|error| error.to_string()))
                    .and_then(|opened| {
                        let chat = opened.get("chatId").and_then(serde_json::Value::as_str).ok_or_else(|| "The computer did not name its chat".to_string())?.to_string();
                        let snapshot = opened.get("snapshot").cloned().unwrap_or(opened);
                        session::Session::from_remote(&base, &chat, snapshot)
                    })
            } else { match &row.live_chat {
                Some(chat) => session::Session::open(&base, chat),
                None => session::Session::resume(&base, &row.harness_id, &row.workspace, &row.id),
            } }
        });
    }

    /// Open a chat into the main pane without holding the window: a worker waits for the harness and folds the record,
    /// and the loading screen covers a wait long enough to notice. A later choice makes the answer stale.
    pub(crate) fn open_off_thread(&mut self, title: &str, harness_id: &str, workspace: &str, row_id: String, open: impl FnOnce() -> Result<session::Session, String> + Send + 'static) {
        self.ops.bump(crate::r2::Destination::Main);
        let serial = self.ops.expected[crate::r2::Destination::Main as usize];
        self.begin_splash(title, harness_id, workspace, serial);
        self.ops.spawn(move |out| {
            let _ = out.send(crate::r2::Reply::RowOpen { serial, row_id, opened: chat_page::opened(open()) });
        });
    }

    /// A row's open landed: adopt its reader, keep its tab mementos and apply the record. An error
    /// says so in a toast, leaving the screen's chat where it was.
    pub(crate) fn finish_row_open(&mut self, row_id: &str, opened: Result<chat_page::Opened, String>) {
        let from = self.open_from.take();
        let index = self.rows.iter().position(|row| row.id == row_id);
        let covered = splash_ui::covers(self);
        self.land_splash();
        match opened {
            Ok((opened, page)) => {
                self.keep_page(page);
                self.adopt_native_session(opened);
                self.open_row = index.or(self.open_row);
            }
            Err(error) => {
                let now = self.now;
                let title = index.and_then(|index| self.rows.get(index)).map(|row| row.title.clone()).unwrap_or_default();
                eprintln!("awui: open {title}: {error}");
                self.toasts.push("open-failed", &format!("Could not open the chat: {error}"), toasts::Kind::Danger, now);
                // The splash had taken the old chat's page down, so its place and folds are put back like a tab's.
                if covered { self.memento_session = None; }
                if self.session.is_none() {
                    if let Some((shown, reopened)) = from { self.tab_lifecycle.abandon(shown.as_deref(), reopened); }
                    self.sync_tab_projection();
                    if self.is_draft_tab(self.active_tab) { self.show_start_surface(); } else { self.foreground_current_tab(); }
                }
            }
        }
    }

    /// A toast's chat: the row it names, opened the way the sidebar opens it (live chat as-is, else one
    /// explicit resume). A toast whose chat is already open only brings it forward — never a second writer.
    fn open_session_row(&mut self, session_id: &str) {
        if self.session.as_ref().is_some_and(|s| s.chat_id == session_id) {
            return;
        }
        // Prefer the row's own live chat id; a session that is not live resumes in its harness on open.
        if let Some(at) = self.rows.iter().position(|r| r.id == session_id || r.live_chat.as_deref() == Some(session_id)) {
            self.open_row(at);
        }
    }

    /// Force the next authoritative server snapshot after a confirmed session write.
    pub(crate) fn refresh_listing(&mut self) {
        let Some(base) = self.base.clone() else { return };
        self.ops.spawn(move |out| if let Ok(overview) = inbox::fetch(&base) { let _ = out.send(crate::r2::Reply::Listing(overview)); });
    }

    /// Open a chat the Active work panel names (a delegated child, a second opinion's chat): its sidebar row when there is one,
    /// else the live chat on its own, with no tab of its own.
    /// Follow an Active-work row: a chat opens; a side chat opens beside this one; a review comment opens the Review pane. A race has no Rune detail view yet.
    fn open_work_target(&mut self, target: &awui_view::work::WorkTarget) {
        use awui_view::work::WorkTarget;
        match target {
            WorkTarget::Chat(chat) => self.open_work_chat(&chat.clone()),
            WorkTarget::SideChat(side) => self.open_side_tab(side),
            WorkTarget::Review(_) => self.open_review(),
            WorkTarget::Race(race) => self.open_race(Some(race.clone())),
            WorkTarget::Task(_) => {}
        }
    }

    fn open_work_chat(&mut self, chat_id: &str) {
        self.remote = crate::remote_ui::RemoteLink::default();
        if let Some(index) = self.rows.iter().position(|r| r.live_chat.as_deref() == Some(chat_id)) {
            self.open_row(index);
            return;
        }
        let Some(base) = self.base.clone() else { return };
        self.picker = None;
        self.cancel_splash();
        let (title, harness_id, workspace) = self.sessions.sessions.iter().find(|session| session.live_chat_id.as_deref() == Some(chat_id))
            .map(|session| (session.title.clone(), session.harness_id.clone(), session.workspace_id.clone())).unwrap_or_default();
        let chat = chat_id.to_string();
        self.open_off_thread(&title, &harness_id, &workspace, String::new(), move || session::Session::open(&base, &chat));
    }

    /// Seed the chat from a named fixture (`--fixture showcase`).
    fn load_fixture(&mut self, name: &str) -> bool {
        self.fixture_serial = self.fixture_serial.wrapping_add(1);
        self.remote = crate::remote_ui::RemoteLink::default();
        match fixture::named(name) {
            Some((turns, requests)) => {
                self.turns = turns;
                self.requests = requests;
                self.player.no_stream = true;
                true
            }
            None => false,
        }
    }

    /// Show a chat the server recorded: the snapshot folded into turns, requests and the checklist, exactly the
    /// path a live chat takes. Stills use this to check the fold against the web's own screen of the same chat.
    fn load_record(&mut self, json: &str) {
        self.fixture_serial = self.fixture_serial.wrapping_add(1);
        self.remote = crate::remote_ui::RemoteLink::default();
        let folded = fold::fold(&serde_json::from_str(json).expect("a recorded chat is JSON"));
        self.ledger.merge(&mut self.turns_drawn, &folded.turns);
        self.turns = folded.turns;
        self.clear_turn_retry_if_settled();
        *self.source = folded.source;
        self.jobs = awui_view::job_progress::job_progress(&folded.items, folded.working);
        self.background_jobs = folded.jobs.clone();
        self.chat_items = folded.items;
        self.fold_cache = folded.cache;
        self.requests = folded.requests;
        self.todos = folded.todos;
        self.working = folded.working;
        self.compacting = folded.compacting;
        self.player.no_stream = true;
    }

    /// The offer reads the pure shared model with stored context fill and activity, not a
    /// serialized copy of the transcript on every draw. Compact/idle status still blocks it.
    pub(crate) fn rotation_hint(&self) -> Option<awui_view::rotation::RotationHint> {
        if self.prefs.flag(awui_view::rotation::ROTATION_OFF_KEY) { return None; }
        awui_view::rotation::rotation_hint(&awui_view::rotation::RotationInput {
            percent: self.session.as_ref().and_then(|session| session.value.get("context")?.get("percent")?.as_f64()),
            supported: self.session.as_ref().is_some_and(|session| session.capability("supportsHandoff") && session.value.get("sessionId").and_then(serde_json::Value::as_str).is_some()),
            busy: self.working || self.compacting,
            since: awui_view::rotation::last_activity(&self.chat_items),
            now: Some(self.wall_now()),
            ..Default::default()
        })
    }

    fn streaming(&self) -> bool {
        // A paused run draws nothing new, so it does not hold the blur off.
        self.player.typing()
    }

    /// Where the transcript's rows are, for a caller that needs no row's version.
    fn row_index(&self) -> transcript_rows::RowIndex<'_> {
        transcript_rows::RowIndex { turns: &self.turns, starts: &self.ledger.starts }
    }

    /// The lazy virtual-row source the transcript draws from: the real turns, the ledger's
    /// per-turn content revisions and start indices, and the chat's open folds. The closures
    /// Rune hands state to read this instead of looping over turns.
    fn transcript_rows(&self) -> transcript_rows::TranscriptRows<'_> {
        // The code actions' epoch: a row memoizes on its turn's revision, so the device wrap choice
        // and the last copy's feedback (its key and stamp) hash in as their own word, or a row would
        // keep yesterday's Wrap name and Copy glyph until its turn next changes.
        let code_actions = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            self.prefs.flag("codeWrap").hash(&mut hasher);
            self.transcript.copied.as_ref().map(|(key, at)| (key.clone(), at.to_bits())).hash(&mut hasher);
            self.transcript.copy_failed.as_ref().map(|(key, at)| (key.clone(), at.to_bits())).hash(&mut hasher);
            // A run's output card (and its removal) is drawn from `code_runs`, not from the turn.
            let mut runs: Vec<_> = self.code_runs.iter().collect();
            runs.sort_by(|a, b| a.0.cmp(b.0));
            for (key, run) in runs {
                let exit = run.result.as_ref().and_then(|r| r.get("exitCode").and_then(|e| e.as_i64()));
                let timed_out = run.result.as_ref().and_then(|r| r.get("timedOut").and_then(|t| t.as_bool())).unwrap_or(false);
                (key.as_str(), run.running, run.result.is_some(), exit, timed_out, run.error.is_some()).hash(&mut hasher);
            }
            hasher.finish()
        };
        let fallback_version = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            self.fallback.chat_id.hash(&mut hasher);
            self.fallback.busy.hash(&mut hasher);
            self.fallback.error.hash(&mut hasher);
            hasher.finish()
        };
        transcript_rows::TranscriptRows {
            index: self.row_index(),
            source: &self.source,
            revisions: self.ledger.as_slice(),
            folds: &self.open,
            gives: &self.gives,
            keys_version: self.ledger.keys_version(),
            find: find_ui::version(self),
            fallback_version,
            now: self.wall_now(),
            images_version: self.images.version(),
            code_actions,
            pages_version: render_ui::version(self),
            retry_sent: self.turn_retry_sent.as_deref(),
            opinions_version: self.opinions_version,
            read_aloud_version: self.voice.read_version(),
        }
    }

    /// Seconds since the transcript last scrolled (wall clock: the scroll handler has no state).
    fn since_scroll(&self) -> f64 {
        let at = SCROLL_AT_MS.with(|at| at.get());
        if at == 0 {
            return f64::INFINITY;
        }
        (millis_now() as f64 - at as f64) / 1000.0
    }

    /// Show or hide the sidebar with web `collapseSidebar` semantics (manual choice, narrow reopen, focus).
    fn toggle_sidebar(&mut self, tx: &mut Tx) {
        let window_w = ui::window_width();
        let shown = ui::sidebar_shown_at(self, window_w);
        let (narrow, _) = awui_view::sidebar_layout::responsive_sidebar_widths(window_w as f64);
        ui::choose_sidebar(self, shown, !shown && narrow, tx);
    }

    /// Set the sidebar's shown width. A deliberate width change persists when a drag or keyboard action
    /// settles; the default 292 px is stored as unset, as the web's `commitSidebarWidth` does.
    fn set_sidebar_width(&mut self, width: Option<f32>, settle: bool) {
        let stored = width.and_then(|width| awui_view::sidebar_layout::stored_sidebar_width(width as f64)).map(|width| width as f32);
        self.sidebar_width = if settle { stored } else { width };
        self.sidebar_animating = false;
        if settle { self.prefs.set_number("sidebarWidth", stored.map(f64::from)); }
    }

    /// Restore this device's saved sidebar/pane state from the prefs file (open at start).
    fn restore_device_prefs(&mut self) {
        code_ui::restore_pane_width(&self.prefs);
        if self.file_open.is_some() { self.ctx_selected = false; }
        self.sidebar_width = self.prefs.number("sidebarWidth").map(|width| width as f32);
        self.sidebar_collapsed = self.prefs.flag("sidebarCollapsed");
    }

    /// Fold or unfold one of the sidebar's groups.
    fn toggle_fold(&mut self, group: usize) {
        if let Some(folded) = self.folded.get_mut(group) {
            *folded = !*folded;
        }
        self.items = inbox::items(&self.inbox, &self.folded);
        if group == 2 && !self.prefs.flag("unifiedSessions") { self.prefs.set_flag("workingOpen", !self.folded[group]); }
    }

    /// The glass gate: no blur while a run streams or a scroll is settling (600 ms), as
    /// `backdrop-live.ts` does.
    pub(crate) fn blur_sigma(&self) -> f32 {
        // A still page (`--no-stream`, or a paused run) never needs the gate: nothing moves.
        let moving = self.streaming() || (!self.player.no_stream && !self.player.paused && self.since_scroll() < 0.6);
        if moving { 0.0 } else { 6.0 }
    }
}

impl State {
    fn reduced_motion(&self) -> bool {
        self.reduced || self.effective_reduced.load(Ordering::Relaxed)
    }

    fn room_id(&self) -> String { self.room_ui.state.as_ref().map(|room| room.room_id.clone()).or_else(|| self.team.active_room.clone()).unwrap_or_default() }
    fn open_bot_thread(&mut self, id: &str) {
        self.room_ui.view = false;
        self.room_stream = None;
        if let Some(thread) = self.team.model().bots.into_iter().flat_map(|bot| bot.threads).find(|thread| thread.session.id == id) {
            self.team.sidebar = false;
            let session = thread.session;
            let row = self.rows.iter().position(|row| row.id == session.id);
            match row {
                Some(row) => self.open_row(row),
                None => if let Some(base) = self.base.clone() {
                    self.cancel_splash();
                    self.open_off_thread(&session.title.clone(), &session.harness_id.clone(), &session.workspace_id.clone(), String::new(),
                        move || crate::session::Session::resume(&base, &session.harness_id, &session.workspace_id, &session.id));
                },
            }
        }
    }

    fn room_send(&mut self) {
        if self.room_ui.busy.is_some() { return; }
        let text = self.room_ui.draft.text.trim().to_string();
        if text.is_empty() { return; }
        let members = self.room_ui.state.as_ref().map(|room| room.room["members"].as_array().into_iter().flatten().filter_map(|m| serde_json::from_value(m.clone()).ok()).collect::<Vec<awui_view::room_mentions::RoomMember>>()).unwrap_or_default();
        let resolved = awui_view::room_mentions::resolve_mentions(&text, &members);
        if !resolved.unknown.is_empty() { self.room_ui.error = Some(format!("No member named @{}; that word will not address anyone.", resolved.unknown[0])); return; }
        if self.room_ui.state.as_ref().is_some_and(|room| room.room["archived"].as_bool() == Some(true)) { self.room_ui.error = Some("This room is archived. Unarchive it to send messages.".into()); return; }
        if resolved.ids.is_empty() && self.room_ui.state.as_ref().is_some_and(|room| room.room["leadMemberId"].is_null()) { self.room_ui.error = Some("This room has no lead. Pick one in Members before sending.".into()); return; }
        if self.room_ui.state.as_ref().is_some_and(|room| room.room["budgets"]["maxDirectResponders"].as_u64().is_some_and(|limit| resolved.ids.len() as u64 > limit)) { self.room_ui.error = Some("Address fewer bots in one message.".into()); return; }
        if self.base.is_none() { self.room_ui.error = Some("This fixture is a read-only preview. Open it on your live server to send.".into()); return; }
        let id = self.room_id();
        let Some(base) = self.base.clone() else { return };
        self.room_ui.busy = Some("send");
        let seq = self.room_seq;
        let (tx, rx) = std::sync::mpsc::channel();
        self.room_rx = Some(rx);
        std::thread::spawn(move || {
            let value = awui_client::Client::new(&base).and_then(|client| client.room_message(&id, &text, &resolved.ids)).map_err(|e| e.to_string());
            let accepted = value.is_ok();
            if accepted { let _ = tx.send(team_ui::RoomReply::Snapshot { seq, value: awui_client::Client::new(&base).and_then(|client| client.room(&id)).map_err(|e| e.to_string()) }); }
            let _ = tx.send(team_ui::RoomReply::Sent { seq, value });
            if accepted { let _ = tx.send(team_ui::RoomReply::SentText { seq }); }
        });
    }

    fn room_mention(&mut self, handle: &str) {
        let caret = crate::room_ui::caret_from_bytes_for(self);
        let Some(range) = awui_view::room_mentions::mention_range(&self.room_ui.draft.text, caret) else { return };
        let next = awui_view::room_mentions::insert_mention(&self.room_ui.draft.text, &range, handle);
        // TextEdit's caret is a byte index; a UTF-16 caret would land mid-codepoint in non-ASCII drafts.
        self.room_ui.draft.replace_text(next.text);
    }

    fn room_answer(&mut self, request: String, answer: serde_json::Value) {
        let Some(base) = self.base.clone() else { return };
        let id = self.room_id();
        self.room_ui.busy = Some("answer");
        let seq = self.room_seq;
        let (tx, rx) = std::sync::mpsc::channel();
        self.room_rx = Some(rx);
        std::thread::spawn(move || {
            let result = awui_client::Client::new(&base).and_then(|client| client.room_answer(&id, &request, answer)).map_err(|e| e.to_string());
            if result.is_ok() {
                let value = awui_client::Client::new(&base).and_then(|client| client.room(&id)).map_err(|e| e.to_string());
                let _ = tx.send(team_ui::RoomReply::Snapshot { seq, value });
            }
            let _ = tx.send(team_ui::RoomReply::Sent { seq, value: result });
        });
    }

    fn room_stop(&mut self, _queue: Option<String>) {
        let (Some(base), Some(_)) = (self.base.clone(), self.room_ui.state.clone()) else { return };
        let id = self.room_id();
        self.room_ui.busy = Some("stop");
        let seq = self.room_seq;
        let (tx, rx) = std::sync::mpsc::channel();
        self.room_rx = Some(rx);
        std::thread::spawn(move || {
            let result = if let Some(turn) = _queue { awui_client::Client::new(&base).and_then(|client| client.room_cancel_queued(&id, &turn)).map_err(|e| e.to_string()) } else { awui_client::Client::new(&base).and_then(|client| client.room_stop(&id)).map_err(|e| e.to_string()) };
            if result.is_ok() {
                let value = awui_client::Client::new(&base).and_then(|client| client.room(&id)).map_err(|e| e.to_string());
                let _ = tx.send(team_ui::RoomReply::Snapshot { seq, value });
            }
            let _ = tx.send(team_ui::RoomReply::Sent { seq, value: result });
        });
    }
}
/// The saved voice fields after a Settings save, read before the draft is reseeded.
fn draft_values(s: &State) -> awui_api::SettingsValues {
    s.settings.draft.as_ref().map(|draft| draft.values.clone()).unwrap_or_else(|| serde_json::from_value(serde_json::json!({})).unwrap_or_else(|_| unreachable!()))
}

/// Settings metadata needs no live chat or workspace. Falling back to the named server also
/// lets the start screen restore the same Appearance values as an existing conversation.
pub(crate) fn metadata_client(s: &State) -> Option<awui_client::Client> {
    s.session.as_ref().and_then(|session| session.file_client()).map(|(client, _)| client)
        .or_else(|| s.base.clone().or_else(live_base).and_then(|base| awui_client::Client::new(base).ok()))
}

/// Read the active scheme only after a Settings read or accepted save. The sequence prevents
/// a late older answer from replacing a more recent selection.
pub(crate) fn read_current_theme(s: &mut State) {
    let Some(client) = metadata_client(s) else { return };
    s.theme_seq = s.theme_seq.wrapping_add(1);
    let seq = s.theme_seq;
    let (reply, rx) = std::sync::mpsc::channel();
    s.theme_rx = Some((seq, rx));
    std::thread::spawn(move || { let _ = reply.send(client.theme().map_err(|error| error.to_string())); });
}


fn poll(s: &mut State, t: f64, tx: &mut Tx) -> bool {
    performance::begin(s);
    let changed = poll_app(s, t, tx);
    performance::poll(s, tx, changed)
}

/// What a worker has answered so far, asking for another look while it may still answer. The receiver goes when the
/// worker has ended: kept, it would wake the window sixty times a second for as long as it is open.
fn answers<T>(slot: &mut Option<std::sync::mpsc::Receiver<T>>, tx: &mut Tx) -> Vec<T> {
    use std::sync::mpsc::TryRecvError;
    let mut out = Vec::new();
    while let Some(rx) = slot {
        match rx.try_recv() {
            Ok(answer) => out.push(answer),
            Err(TryRecvError::Empty) => { tx.wake_after(Duration::from_millis(16)); break; }
            Err(TryRecvError::Disconnected) => *slot = None,
        }
    }
    out
}

fn poll_app(s: &mut State, t: f64, tx: &mut Tx) -> bool {
    // The web compares draft text identity rather than observing its own height animation: when text gets shorter,
    // the next measured dock/card change takes the quick exit, not an arrival spring.
    if s.draft.text.len() < s.draft_text_seen { s.dock_shrink_seen = true; }
    else if s.draft.text.len() > s.draft_text_seen { s.dock_shrink_seen = false; }
    s.draft_text_seen = s.draft.text.len();
    let light = !s.device_dark.load(Ordering::Relaxed);
    let switched = s.follows_device && s.settings.light != light;
    if switched { s.paint_scheme(light); }
    // Kept on every change, as the web does; the disk gets it within half a second, or as the window goes (`on_quit`).
    crate::composer_ui::save_draft_now(s);
    if let Some(left) = s.prefs.settle() { wake_again(tx, left); }
    crate::context_ui::sync_autopen(s);
    let popped = popout::poll(s, tx) | switched;
    side_ui::follow_main(s);
    s.take_operations(tx);
    if let Some(rx) = &s.worker_plan.models_rx {
        match rx.try_recv() {
            Ok((chat, harness, result)) => {
                s.worker_plan.models_rx = None;
                crate::worker_plan_ui::models_landed(s, chat, harness, result);
            },
            Err(std::sync::mpsc::TryRecvError::Empty) => { tx.wake_after(std::time::Duration::from_millis(30)); },
            Err(std::sync::mpsc::TryRecvError::Disconnected) => { s.worker_plan.models_rx = None; },
        }
    }
    s.maybe_load_opinions();
    if s.scene_delivery.is_some_and(|at| t >= at) {
        s.scene_delivery = None;
        if let Some(session) = &mut s.session {
            session.value["status"] = serde_json::json!("idle");
            session.value["queue"] = serde_json::json!({"steering":[],"followUp":[]});
            session.value["items"].as_array_mut().unwrap().push(serde_json::json!({"kind":"user","id":"sent","text":"Verify the queue handoff","queueId":"q1"}));
            s.apply_stream(tx);
            return true;
        }
    }
    // A scene may name one control below the fold to bring into view for its still.
    if let Some(key) = s.scene_scroll.take() {
        tx.scroll_into_view_in("settings-pane", key);
    }
    if let Some((container, key)) = s.scene_into.take() {
        tx.scroll_into_view_in(container, key);
    }
    rotation_ui::poll(s, tx);
    // The server's look settings apply to this window from its draft, loaded once at boot (the
    // dialog's own read reuses the same reply): the font families switch on the text system, the
    // chat column takes its width, and narrow windows fold the sidebar away per the setting.
    if !s.settings_kicked {
        if let Some(client) = metadata_client(s) {
            s.settings_kicked = true;
            let (tx2, rx) = std::sync::mpsc::channel();
            s.settings_rx = Some(rx);
            std::thread::spawn(move || {
                let draft = client.bootstrap().and_then(|b| client.settings().map(|server| SettingsDraft::from_responses(server, &b.harnesses))).map_err(|e| e.to_string());
                let _ = tx2.send(settings_ui::SettingsMsg::Loaded(draft));
            });
            memory_ui::read_status(s);
        }
    }
    if let Some(url) = s.pending_open_url.take() {
        if let Err(error) = tx.open_url(&url) { s.render_ui.error = Some(format!("Could not open the captured page: {error}")); }
    }
    if let Some(rx) = &s.review_refresh_rx {
        match rx.try_recv() {
            Ok((chat, result)) if s.review_chat.as_deref() == Some(chat.as_str()) => {
                s.review_refresh_rx = None;
                match result {
                    Ok((threads, marks)) => { s.review_ui.replace(threads); s.review_marks = marks; },
                    Err(error) => { s.review_marks = Default::default(); s.review_ui.error = Some(error); },
                }
                return true;
            },
            // A reply for a chat left since: its worker is done, so the slot is free (kept, it read Disconnected every frame).
            Ok(_) => { s.review_refresh_rx = None; return true },
            Err(std::sync::mpsc::TryRecvError::Empty) => tx.wake_after(std::time::Duration::from_millis(16)),
            // The worker ended without answering (it panicked): stop waiting, or this re-arms every frame for good.
            Err(std::sync::mpsc::TryRecvError::Disconnected) => { s.review_refresh_rx = None; }
        }
    }
    if matches!(s.file_open, Some(FileOpen::Review)) { review_threads_ui::refresh_present(s); }
    // The composer menu's one-shot dismissal resets when the leading token changed, and any data
    // source it needs for its listing is fetched the first frame it opens.
    let seed: String = s.draft.text.split(char::is_whitespace).next().unwrap_or("").chars().take(64).collect();
    if seed != s.mention_seed {
        s.mention_seed = seed;
        mention_ui::on_query_change(s);
    }
    // The room composer's own menu resets its one-shot dismissal with the room's leading
    // token, never the chat's seed: one state per open room (room_ui::room_mention_seed).
    if s.room_ui.view { crate::room_ui::room_mention_seed(s); }
    pair_phone_ui::poll(s);
    let mut changed = splash_ui::poll(s, t, tx);
    changed |= setup_ui::poll(s, t, tx);
    changed |= fallback_ui::poll(s, tx);
    if s.turns.iter().flat_map(|turn| turn.after.iter().chain(&turn.errors)).any(|notice| notice.fallback.as_ref().and_then(|offer| offer.resets_at).is_some_and(|reset| reset as f64 > s.wall_now())) {
        wake_again(tx, Duration::from_secs(1));
    }
    // On fixtures with no server this is a no-op; on live sessions it hits the cache or reads once, off this thread.
    changed |= mention_ui::poll(s, tx);
    if s.opening.is_some() && start_ui::opening_finished(s, t) {
        s.opening = None;
        changed = true;
    } else if s.opening.is_some() { wake_again(tx, Duration::from_millis(50)); }
    let had_opening = s.opening.is_some();
    let starts: Vec<start_ui::StartReply> = s.start_rx.as_ref().map(|rx| rx.try_iter().collect()).unwrap_or_default();
    if !starts.is_empty() {
        s.start_rx = None;
        for reply in starts { changed |= s.receive_start(reply); }
        // The reply that opens the first chat also mounts its bubble: launch the sent words
        // from the start card they left in this same commit (the offline send launches in its handler).
        if !had_opening && s.opening.is_some() { start_ui::launch_first_prompt(s, tx); }
    } else if s.start_rx.is_some() { tx.wake_after(Duration::from_millis(16)); }
    let folders: Vec<workspace_ui::FolderReply> = s.folder_rx.as_ref().map(|rx| rx.try_iter().collect()).unwrap_or_default();
    if !folders.is_empty() {
        s.folder_rx = None;
        for reply in folders { changed |= workspace_ui::receive(s, reply); }
    } else if s.folder_rx.is_some() { tx.wake_after(Duration::from_millis(16)); }
    let trees: Vec<worktree_ui::Reply> = s.worktree_rx.as_ref().map(|rx| rx.try_iter().collect()).unwrap_or_default();
    if !trees.is_empty() {
        s.worktree_rx = None;
        for reply in trees { changed |= worktree_ui::receive(s, reply); }
    } else if s.worktree_rx.is_some() { tx.wake_after(Duration::from_millis(16)); }
    let icons: Vec<project_icon_ui::Reply> = s.project_icon_rx.as_ref().map(|rx| rx.try_iter().collect()).unwrap_or_default();
    if !icons.is_empty() {
        s.project_icon_rx = None;
        for reply in icons { changed |= project_icon_ui::receive(s, reply); }
    } else if s.project_icon_rx.is_some() { tx.wake_after(Duration::from_millis(16)); }
    project_icon_ui::request_logos(s);
    // The saved prompts' list read and save/delete answers land here (prompt_ui.rs).
    changed |= prompt_ui::poll(s, tx);
    // The guest link dialog's reads and releases land here (guest_ui.rs).
    changed |= guest_ui::poll(s, tx);
    // The pinned page dialog's share, revoke and unpin land here (pinned_page_ui.rs).
    changed |= pinned_page_ui::poll(s, tx);
    // The bot editor Memory tab's reads and row operations land here (bot_memory_ui.rs).
    changed |= bot_memory_ui::poll(s, tx);
    // The starter team's model reads and creation land here (starter_team_ui.rs).
    changed |= starter_team_ui::poll(s, tx);
    // The dashboard's per-project pull-request reads land here (dashboard_ui.rs).
    changed |= dashboard_ui::poll(s, tx);
    changed |= agent_transcript_ui::poll(s, tx);
    changed |= find_earlier::poll(s, tx);
    // Request cards own typed state: forms arrive from their worker, a folded answer sinks on its timer.
    changed |= s.request_data(t);
    request_ui::focus_front(s, tx);
    if !s.form_rx.is_empty() { wake_again(tx, Duration::from_millis(50)); }
    if let Some((_, at)) = &s.request_drafts.folded {
        let age = t - at;
        if s.reduced_motion() || age < 2.3 {
            let next = if s.reduced_motion() { 2.6 } else { 2.3 };
            wake_again(tx, Duration::from_secs_f64(next - age));
        } else {
            tx.wake_after(Duration::from_millis(16));
            changed = true;
        }
    }
    // The picker's two background answers: a saved model-prefs map replaces the local one, and only
    // the newest refresh seq may settle its spinner (a late reply after a newer click is dropped).
    if let Some(rx) = &s.prefs_rx {
        let replies: Vec<_> = rx.try_iter().collect();
        if !replies.is_empty() {
            s.prefs_rx = None;
            for reply in replies {
                match reply {
                    Ok(prefs) => {
                        s.model_prefs = prefs.clone();
                        s.start.model_prefs = prefs;
                        changed = true;
                    }
                    Err(error) => {
                        if let Some(picker) = &mut s.picker { picker.prefs_error = Some(error); }
                        changed = true;
                    }
                }
            }
        } else { tx.wake_after(Duration::from_millis(16)); }
    }
    if let Some(rx) = &s.refresh_rx {
        let replies: Vec<_> = rx.try_iter().collect();
        for reply in replies { changed |= picker_ui::receive_refresh(s, reply); }
        if s.picker.as_ref().is_some_and(|p| p.refreshing) { tx.wake_after(Duration::from_millis(16)); } else { s.refresh_rx = None; }
    }
    changed |= context_details::receive_refresh(s);
    if s.context_refresh.is_some() { tx.wake_after(Duration::from_millis(16)); }
    changed |= session_nav::poll(s, t, tx);
    let dt = (t - s.now).max(0.0).min(0.25);
    s.now = t;
    changed |= s.tick_transcript_actions();
    changed |= s.receive_rerun();
    changed |= s.receive_code_runs();
    if s.code_runs.values().any(|run| run.running) { tx.wake_after(Duration::from_millis(16)); }
    if s.transcript.prompt_rx.is_some() { tx.wake_after(Duration::from_millis(16)); }
    if s.transcript.copied.is_some() || s.transcript.copy_failed.is_some() {
        tx.wake_after(Duration::from_millis(25));
    }
    s.scale_hint = tx.scale();
    // A pressed fold's bounce moves on to its next phase (`fold_give`).
    changed |= fold_give::tick(s, t, tx);
    for reply in answers(&mut s.team.shelf.rx, tx) { agent_shelf_ui::apply_reply(s, reply); changed = true; }
    for reply in answers(&mut s.bot_rx, tx) { team_ui::apply_bot_reply(s, reply); changed = true; }
    for reply in answers(&mut s.routine_rx, tx) { routines_ui::apply(s, reply); changed = true; }
    for reply in answers(&mut s.room_rx, tx) { changed |= crate::room_ui::apply(s, reply); }
    changed |= memory_ui::poll(s, t, tx);
    if s.tray_acts.is_none() && DESKTOP.load(Ordering::Relaxed) {
        s.tray_acts = desktop::TRAY_ACTS.lock().ok().and_then(|mut slot| slot.take());
    }

    // Stream: one frame of the demo clock. It lands this frame's tokens in the answer's own
    // message, and the next turn starts only after that answer settled plus the pause.
    if !s.player.no_stream && !s.player.paused {
        changed |= s.player.tick(&mut s.messages, t, dt as f32);
        if s.player.typing() {
            tx.wake_after(Duration::from_millis(16));
        } else {
            let left = (s.player.next_turn_at - t).max(0.016);
            wake_again(tx, Duration::from_secs_f64(left));
        }
    }

    // The sidebar's refresh: only the newest listing matters.
    if let Some(rx) = &s.rows_rx {
        let mut latest = None;
        while let Ok(list) = rx.try_recv() {
            latest = Some(list);
        }
        if let Some(overview) = latest {
            s.apply_listing(&overview);
            changed = true;
        }
    }

    if s.rows_rx.is_some() {
        wake_again(tx, Duration::from_millis(500));
    }
    if let Some(rx) = &s.team_rx {
        match rx.try_recv() {
            Ok(Ok(read)) => { s.team.apply_read(read); s.team_rx = None; changed = true; }
            Ok(Err(error)) => { s.team.loading = false; s.team.error = Some(error); s.team_rx = None; changed = true; }
            Err(std::sync::mpsc::TryRecvError::Empty) => tx.wake_after(Duration::from_millis(16)),
            // The worker ended without answering (it panicked): stop waiting, or this re-arms every frame for good.
            Err(std::sync::mpsc::TryRecvError::Disconnected) => { s.team_rx = None; s.team.loading = false; changed = true; }
        }
    }
    // A second launch asked this window to come forward.
    if let Some(rx) = &s.activations {
        if rx.try_recv().is_ok() {
            while rx.try_recv().is_ok() {}
            desktop::bring_forward();
            tx.focus_window("main");
        }
        wake_again(tx, Duration::from_millis(500));
    }

    // The tray asked for a new chat (it has already brought the window back).
    if let Some(rx) = &s.tray_acts {
        let mut new_chat = false;
        while let Ok(act) = rx.try_recv() {
            match act {
                desktop::TrayAct::NewChat => new_chat = true,
                desktop::TrayAct::OpenWeb => {
                    if let Some(Err(error)) = live_base().map(|base| tx.open_url(&base)) { eprintln!("awui: could not open the browser: {error}"); }
                }
            }
        }
        if new_chat {
            s.show_start();
            changed = true;
        }
    }

    // The second Session folds from its own server snapshot and arrives in its own work-pane fold.
    if s.side.session.as_mut().is_some_and(performance::drain) {
        performance::fold(s.overlay, || s.side.fold());
        s.keep_beside();
        changed = true;
    }
    let mut applied_native_offset = false;
    if let Some((target, offset)) = s.pending_scroll.take() {
        if s.session.as_ref().map(tab_state::canonical).as_deref() == Some(target.as_str()) {
            s.scrolled_up = offset.is_some_and(|y| y > 160.0);
            applied_native_offset = true;
            match offset {
                Some(y) => tx.scroll_to_y("transcript", y as f32),
                None => tx.scroll_to_bottom_instant("transcript"),
            }
            changed = true;
        }
    }
    changed |= s.tab_lifecycle.drain(s.session.as_ref().map(|session| tab_state::canonical(session)).as_deref());
    let mut session_changed = false;
    if let Some(session) = &mut s.session {
        if performance::drain(session) {
            changed = true;
            session_changed = true;
            s.tab_lifecycle.sync_current(session);
            s.sync_tab_projection();
        }
    }
    let streaming = s.session.as_ref().is_some_and(|session| session.busy());
    if remote_ui::receive(s).is_some() {
        s.remote.loading = false;
        changed = true;
    }
    if s.remote.loading { tx.wake_after(Duration::from_millis(30)); }
    changed |= remote_ui::observe(s, wall_ms());
    changed |= lanes::poll(s, tx);
    if s.receive_queue() { changed = true; session_changed = true; }
    if s.queue_rx.is_some() { tx.wake_after(Duration::from_millis(16)); }
    // Refold only when the record changed or a pending rotation's validity depends on the fold.
    let rotation_busy = s.rotation.as_ref().is_some_and(|pending| s.session.as_ref().is_none_or(|session| pending.chat_id != session.chat_id || session.busy()));
    let fold_stale = s.rotation.is_some() || s.session.as_ref().is_some_and(|session| session.busy() != s.working);
    if changed && s.session.is_some() && (session_changed || rotation_busy || fold_stale) {
        s.apply_stream(tx);
        // Refresh a source once per live-chat content revision, not on every token delta.
        let chat_id = s.session.as_ref().map(|session| session.chat_id.clone());
        if matches!(s.file_open, Some(FileOpen::File(_))) {
            if s.file_rx.is_none() && s.file_request_chat != chat_id {
                s.reopen_file();
            }
        } else if matches!(s.file_open, Some(FileOpen::Review)) {
            let files = code_ui::review_files(&s.turns);
            s.review_pane.replace(&files);
        }
    }


    // A live run may append another diff while Review is open. Rebuild only on a folded change.
    if changed && matches!(s.file_open, Some(FileOpen::Review)) {
        let files = code_ui::review_files(&s.turns);
        s.review_pane.replace(&files);
    }
    if let Some(rx) = &s.file_rx {
        if let Ok(read) = rx.try_recv() {
            if read.seq == s.file_request && read.chat == s.file_request_chat {
                match read.result {
                    Ok(view) => {
                        s.file_truncated = view.truncated;
                        let path = view.path.clone();
                        s.file_open = Some(FileOpen::File(code_ui::FilePane::from_view(view)));
                        code_ui::file_loaded(s, &path);
                    }
                    Err(error) => {
                        if let Some(FileOpen::File(file)) = s.file_open.as_mut() {
                            file.fail(error);
                        }
                    }
                }
            }
            s.file_rx = None;
            changed = true;
        } else {
            // A worker cannot hold this runtime's waker; wake until this one bounded read returns.
            tx.wake_after(Duration::from_millis(16));
        }
    }
    changed |= code_ui::poll_viewer(s, tx);
    changed |= file_preview_ui::poll(s, tx);
    changed |= document_ui::poll(s, tx);

    if let Some(rx) = &s.term_rx {
        match rx.try_recv() {
            Ok(result) => {
                s.term_rx = None;
                s.term.opening = false;
                match result {
                    Ok(handle) => {
                        let (cols, rows) = s.term.size;
                        match term::screen::Screen::new(cols, rows) {
                            Ok(screen) => {
                                s.term.screen = Some(screen);
                                s.term.handle = Some(handle);
                            }
                            Err(error) => s.term.error = Some(error),
                        }
                    }
                    Err(error) => s.term.error = Some(error),
                }
                changed = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => tx.wake_after(Duration::from_millis(16)),
            // The worker ended without answering (it panicked): stop waiting, or this re-arms every frame for good.
            Err(std::sync::mpsc::TryRecvError::Disconnected) => { s.term_rx = None; s.term.opening = false; changed = true; }
        }
    }
    // The computers a linked terminal may open on, read when the pane opened; a pane closed since drops it.
    if let Some(rx) = &s.term_targets_rx {
        match rx.try_recv() {
            Ok(targets) => {
                s.term_targets_rx = None;
                s.term.targets = targets;
                changed = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => tx.wake_after(Duration::from_millis(30)),
            Err(_) => s.term_targets_rx = None,
        }
    }
    if matches!(s.file_open, Some(FileOpen::Terminal)) {
        // The pane follows the window: a resize re-fits the shell, then output is drawn as it arrives.
        // The tab strip sits over the screen, so the fit leaves its height room.
        // The height is the last view's: a layout read answers only while a view is being built, never here.
        let (cols, rows) = terminal_ui::cells_for_at(code_ui::terminal_fit_width(s), (ui::window_height() - s.term.chrome_h).max(120.0), s.scale_hint);
        s.term.wanted_pitch = terminal_ui::Pitch::at(s.scale_hint);
        if s.term.fit(cols, rows) || s.term.apply_due_pty_resize() {
            changed = true;
        }
        if s.term.pitch_moved && s.term.handle.is_some() {
            s.term.pitch_moved = false;
            s.term.pty_sent = (0, 0);
            changed |= s.term.apply_due_pty_resize();
        }
        let pumped = s.term.pump();
        changed |= pumped;
        if s.term.exited.is_some() {
            // A natural shell exit (`exit`, Ctrl+D) closes the pane, as on the web. Pump has
            // already detached the handle, so no DELETE goes to a shell that ended itself.
            s.close_file();
            changed = true;
        }
        // The transport wakes the window when output lands, so a quiet terminal costs nothing. What is left to look
        // for: a resize waiting out its pause, output one poll could not finish, and a runtime with no waker (a test).
        if s.term.pty_pending.is_some() || (s.term.handle.is_some() && (pumped || s.popouts.waker.is_none())) {
            tx.wake_after(Duration::from_millis(16));
        }
    }
    // The review-comments pane's one worker: a fresh read of the chat's threads, or a write's
    // confirmation. A pane that was closed since is dropped with its receiver.
    if let Some(rx) = &s.review_rx {
        match rx.try_recv() {
            Ok(reply) => {
                s.review_rx = None;
                s.review_ui.apply(reply);
                changed = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => tx.wake_after(Duration::from_millis(16)),
            // The worker ended without answering (it panicked): stop waiting, or this re-arms every frame for good.
            Err(std::sync::mpsc::TryRecvError::Disconnected) => { s.review_rx = None; changed = true; }
        }
    }
    // The pictures the transcript and the composer name: the workers' answers land here, and the
    // store asks for what the open chat lists (at most four walks a second, plus right after a chat).
    if image_store::tick(s) { changed = true; }
    if s.images.any_loading() { tx.wake_after(Duration::from_millis(16)); }
    if code_picture::poll(s, tx) { changed = true; }
    // Agent pages: a landed picture or pin, and the next page in view that still needs its picture.
    if render_ui::tick(s) { changed = true; }
    if git_panel_ui::poll(s, tx) { changed = true; s.island.dirty = true; }
    if island_ui::poll(s, t, tx) { changed = true; }
    if git_panel_ui::pour(s, t, tx) { changed = true; }
    if s.render_ui.waiting() || s.render_rx.is_some() { tx.wake_after(Duration::from_millis(16)); }
    if let Some(rx) = &s.github_rx {
        match rx.try_recv() {
            Ok((kind, result)) => {
                s.github_rx = None;
                s.github.busy = None;
                match result {
                    Ok(read) => {
                        s.github.status = Some(read.status);
                        s.github.set_view(read.view);
                        s.github.watch = read.watch;
                        s.github.stack = read.stack;
                        s.github.error = read.note;
                        s.github.foreign_remote = read.foreign_remote;
                        s.github.read_error = read.read_error;
                        if kind == "create" || kind == "stack" {
                            s.github.title = TextEdit::new("");
                            s.github.body = TextEdit::new("");
                            s.github.above = TextEdit::new("");
                            s.github.written = None;
                        }
                    }
                    Err(error) => s.github.error = Some(error),
                }
                changed = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => tx.wake_after(Duration::from_millis(16)),
            // The worker ended without answering (it panicked): stop waiting, or this re-arms every frame for good.
            Err(std::sync::mpsc::TryRecvError::Disconnected) => { s.github_rx = None; s.github.busy = None; changed = true; }
        }
    }
    if let Some(rx) = &s.github_tour_rx {
        match rx.try_recv() {
            Ok(github_ui::PrReply::Tour(pr, regenerate, result)) => {
                s.github_tour_rx = None;
                // A reply for a tour that was closed, or opened on another PR since, is dropped.
                if let Some(tour) = s.github.tour.as_mut().filter(|tour| tour.pr == pr) {
                    tour.loading = None;
                    match result {
                        Ok(guide) => {
                            tour.view = Some(awui_view::pr::PrTourView::from_guide(&guide));
                            if regenerate {
                                tour.position = 0;
                            }
                        }
                        Err(error) => tour.error = Some(error),
                    }
                }
                changed = true;
            }
            Ok(_) => s.github_tour_rx = None,
            Err(std::sync::mpsc::TryRecvError::Empty) => tx.wake_after(Duration::from_millis(16)),
            // The worker ended without answering (it panicked): stop waiting, or this re-arms every frame for good.
            Err(std::sync::mpsc::TryRecvError::Disconnected) => { s.github_tour_rx = None; if let Some(tour) = s.github.tour.as_mut() { tour.loading = None; } changed = true; }
        }
    }
    if let Some(rx) = &s.github_pr_rx {
        match rx.try_recv() {
            Ok(reply) => {
                s.github_pr_rx = None;
                s.github.pr_busy = None;
                s.github.draft_stop = None;
                match reply {
                    github_ui::PrReply::Watch(Ok(watch)) => s.github.watch = watch,
                    github_ui::PrReply::Draft(awui_view::pr::PrDraftResult::Draft(draft)) => {
                        s.github.title = TextEdit::new(&draft.title);
                        s.github.body = TextEdit::new(&draft.body);
                        s.github.written = Some(draft.note);
                    }
                    github_ui::PrReply::Draft(awui_view::pr::PrDraftResult::Refusal(refusal)) => s.github.error = Some(refusal.message),
                    github_ui::PrReply::Repair(Ok(chat)) => {
                        s.github.repair_open = false;
                        s.open_work_chat(&chat.chat_id);
                    }
                    github_ui::PrReply::Watch(Err(error)) | github_ui::PrReply::Repair(Err(error)) => s.github.error = Some(error),
                    github_ui::PrReply::Tour(..) => {}
                }
                changed = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => tx.wake_after(Duration::from_millis(16)),
            // The worker ended without answering (it panicked): stop waiting, or this re-arms every frame for good.
            Err(std::sync::mpsc::TryRecvError::Disconnected) => { s.github_pr_rx = None; s.github.pr_busy = None; s.github.draft_stop = None; changed = true; }
        }
    }
    if let Some(rx) = &s.race_rx {
        match rx.try_recv() {
            Ok(reply) => {
                let owns = s.races.waiting.clone();
                // A rejected answer belongs to the older comparison: it stops that wait but cannot
                // overwrite a newer view (a read arriving after an open replaces its own receiver).
                let accepted = match &reply {
                    race_ui::Reply::Race(id, Ok(race)) => s.races.accepts(id, race),
                    race_ui::Reply::Race(id, Err(_)) => owns.as_deref() == Some(id.as_str()),
                    race_ui::Reply::Picked(Ok((race, _))) | race_ui::Reply::Cleaned(Ok((race, _))) => s.races.accepts(owns.as_deref().unwrap_or(""), race),
                    _ => true,
                };
                // Even an obsolete reply closes its own receiver/wait. It never replaces the
                // selected comparison, and a newer pending comparison still owns its wait.
                s.race_rx = None;
                s.races.waiting = None;
                s.races.busy = false;
                if accepted { s.races.read_at = t; }
                if !accepted { changed = true; }
                if accepted {
                    match reply {
                        race_ui::Reply::List(Ok(list)) => s.races.list = Some(list),
                        race_ui::Reply::Race(_, Ok(race)) => s.races.race = Some(race),
                        race_ui::Reply::Picked(Ok((race, words))) => {
                            s.races.race = Some(race);
                            s.races.notice = Some(words).filter(|w| !w.is_empty());
                            s.races.cleaned = None;
                        }
                        race_ui::Reply::Cleaned(Ok((race, results))) => {
                            s.races.race = Some(race);
                            s.races.cleaned = Some(results);
                            s.races.discard.clear();
                            s.races.diff = None;
                        }
                        race_ui::Reply::Diff(chat, Ok((path, diff))) => s.races.diff = Some((chat, path, diff)),
                        race_ui::Reply::List(Err(e)) | race_ui::Reply::Race(_, Err(e)) | race_ui::Reply::Picked(Err(e)) | race_ui::Reply::Cleaned(Err(e)) | race_ui::Reply::Diff(_, Err(e)) => s.races.error = Some(e),
                    }
                    changed = true;
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => tx.wake_after(Duration::from_millis(30)),
            Err(_) => {
                s.race_rx = None;
                s.races.busy = false;
            }
        }
    }
    // Members finish while the room is open: read the race again every few seconds until none runs, never over a press in flight.
    if s.races.open && s.base.is_some() && race_ui::any_running(&s.races) && !s.races.busy {
        if t - s.races.read_at > 3.0 {
            s.race_refresh();
        } else {
            wake_again(tx, Duration::from_millis(500));
        }
    }
    if let Some(rx) = &s.compare_rx {
        match rx.try_recv() {
            Ok(reply) => {
                s.compare_rx = None;
                match reply {
                    compare_ui::Reply::Agents(agents) => {
                        let own = s.session.as_ref().and_then(|x| x.value.get("harnessId")).and_then(serde_json::Value::as_str).map(str::to_string);
                        s.compare.chosen = compare_ui::first_choices(&agents, own.as_deref());
                        s.compare.agents = agents;
                    }
                    compare_ui::Reply::Started(Ok((started, failed))) => {
                        s.compare.busy = false;
                        if let Some(first) = started.first().cloned() {
                            s.open_work_chat(&first);
                        }
                        if failed.is_empty() {
                            s.compare.open = false;
                        } else {
                            s.compare.failures = failed;
                        }
                    }
                    compare_ui::Reply::Started(Err(error)) => {
                        s.compare.busy = false;
                        s.compare.error = Some(error);
                    }
                }
                changed = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => tx.wake_after(Duration::from_millis(30)),
            Err(_) => s.compare_rx = None,
        }
    }
    if let Some(rx) = &s.rename_rx {
        match rx.try_recv() {
            Ok(result) => {
                s.rename_rx = None;
                s.rename.busy = false;
                match result {
                    Ok(title) => {
                        s.apply_title(&title);
                        rename_ui::close(s);
                    }
                    Err(error) => s.rename.error = Some(error),
                }
                changed = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => tx.wake_after(Duration::from_millis(16)),
            // The worker ended without answering (it panicked): stop waiting, or this re-arms every frame for good.
            Err(std::sync::mpsc::TryRecvError::Disconnected) => { s.rename_rx = None; s.rename.busy = false; changed = true; }
        }
    }
    if computers_ui::poll(s, tx) {
        changed = true;
    }
    if invitations_ui::poll(s, tx) {
        changed = true;
    }
    if let Some(rx) = &s.settings_rx {
        match rx.try_recv() {
            Ok(message) => {
                match message {
                    settings_ui::SettingsMsg::Loaded(Ok(draft)) => {
                        let values = draft.values.clone();
                        s.settings.draft = Some(draft);
                        s.settings.reseed();
                        if s.settings.open { settings_ui::section_opened(s); }
                        crate::voice_ui::apply_values(s, &values, None);
                        s.settings.load_error = None;
                        appearance_ui::apply(s, tx);
                        if settings_ui::on_awui_section(s) && s.settings.awui.snapshot.is_none() && !s.settings.awui.busy {
                            s.load_awui_settings();
                        }
                    }
                    settings_ui::SettingsMsg::Loaded(Err(error)) => s.settings.load_error = Some(error),
                    settings_ui::SettingsMsg::Saved(result) => {
                        s.settings.saving = false;
                        match result {
                            Ok(server) => {
                                if let Some(draft) = s.settings.draft.as_mut() {
                                    draft.saved(server, None);
                                    s.followup_mode = draft.values.followup_mode.clone();
                                    s.settings.restart_note = draft.view().restart_message();
                                    if DESKTOP.load(Ordering::Relaxed) {
                                        desktop::KEEP_RUNNING.store(draft.values.desktop_background, Ordering::Relaxed);
                                    }
                                }
                                let values = draft_values(s);
                                s.settings.reseed();
                                crate::voice_ui::apply_values(s, &values, None);
                                s.settings.saved = true;
                                memory_ui::read_status(s);
                                appearance_ui::apply(s, tx);
                            }
                            Err(error) => s.settings.refusal = s.settings.draft.as_ref().map(|d| d.refusal(&error).message).or_else(|| Some(error.to_string())),
                        }
                    }
                }
                changed = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => tx.wake_after(Duration::from_millis(16)),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => s.settings_rx = None,
        }
    }
    if let Some(rx) = &s.theme_rx {
        match rx.1.try_recv() {
            Ok(result) => {
                changed |= appearance_ui::receive_theme(s, result, rx.0);
                s.theme_rx = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => tx.wake_after(Duration::from_millis(16)),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => s.theme_rx = None,
        }
    }
    if let Some(rx) = &s.appearance.library_rx {
        match rx.try_recv() {
            Ok(result) => {
                match result {
                    Ok(list) => { s.appearance.library = Some(list); s.appearance.library_error = None; }
                    Err(error) => s.appearance.library_error = Some(format!("Could not read the server's theme library: {error}")),
                }
                s.appearance.library_rx = None;
                changed = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => tx.wake_after(Duration::from_millis(16)),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => s.appearance.library_rx = None,
        }
    }
    if crate::theme_menu::poll(s, tx) {
        changed = true;
    }
    if crate::room_actions_ui::poll(s, tx) {
        changed = true;
    }
    if let Some(rx) = &s.mcp_rx {
        match rx.try_recv() {
            Ok(result) => {
                s.settings.mcp_error = None;
                match result {
                    settings_ui::McpRead::Live(inventory) => s.settings.mcp = Some(inventory),
                    settings_ui::McpRead::Unsupported => {
                        s.settings.mcp = None;
                        connectors_ui::offline_sample(s);
                    }
                    settings_ui::McpRead::Failed(error) => {
                        s.settings.mcp = None;
                        let bounded = error.chars().take(512).collect::<String>();
                        s.settings.mcp_error = Some(format!("Could not read the server's connector inventory: {bounded}"));
                    }
                }
                s.mcp_rx = None;
                changed = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => tx.wake_after(Duration::from_millis(16)),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => s.mcp_rx = None,
        }
    }
    if let Some(rx) = &s.awui_rx {
        match rx.try_recv() {
            Ok(reply) => {
                s.awui_rx = None;
                s.settings.awui.busy = false;
                let saved = matches!(reply, awui_harness_ui::Reply::Saved(_));
                let result = match reply {
                    awui_harness_ui::Reply::Loaded(result) | awui_harness_ui::Reply::Saved(result) => result,
                };

                match result {
                    Ok(snapshot) => {
                        s.settings.awui.adopt(snapshot);
                        if saved {
                            s.settings.awui.saved = true;
                        }
                    }
                    Err(error) => s.settings.awui.error = Some(error.chars().take(512).collect::<String>()),
                }
                changed = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => tx.wake_after(Duration::from_millis(16)),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                s.awui_rx = None;
                s.settings.awui.busy = false;
            }
        }
    }
    if let Some(rx) = &s.acp_rx {
        match rx.try_recv() {
            Ok(reply) => {
                s.acp_rx = None;
                match reply {
                    acp_ui::Reply::Registry(result) => {
                        s.settings.acp.loading = false;
                        match result {
                            Ok(registry) => s.settings.acp.registry = Some(registry),
                            Err(error) => s.settings.acp.registry_error = Some(error.chars().take(512).collect::<String>()),
                        }
                    }
                    acp_ui::Reply::Detected(result) => {
                        s.settings.acp.detect_loading = false;
                        if let Ok(found) = result { s.settings.acp.found = found; }
                    }
                    acp_ui::Reply::Tested(id, result) => {
                        s.settings.acp.testing = None;
                        s.settings.acp.tests.insert(id, result.map_err(|error| error.chars().take(512).collect::<String>()));
                    }
                }
                changed = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => tx.wake_after(Duration::from_millis(16)),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                s.acp_rx = None;
                s.settings.acp.loading = false;
            }
        }
    }
    if let Some(rx) = &s.role_models_rx {
        match rx.try_recv() {
            Ok((harness, read)) => {
                s.role_models_rx = None;
                s.settings.role_models_loading = false;
                s.settings.role_models.insert(harness, read.map(|catalog| catalog.models.into_iter().map(|model| model.key).collect()));
                changed = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => tx.wake_after(Duration::from_millis(16)),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                s.role_models_rx = None;
                s.settings.role_models_loading = false;
                changed = true;
            }
        }
    }
    settings_ui::read_pending_models(s);
    if let Some(rx) = &s.check_rx {
        match rx.try_recv() {
            Ok((id, answer)) => {
                s.check_rx = None;
                s.settings.checking = None;
                match answer {
                    Ok(status) => {
                        s.settings.check_error = None;
                        agents_ui::apply_status(s, status);
                    }
                    Err(error) => s.settings.check_error = Some((id, format!("Couldn't check it: {}", error.chars().take(512).collect::<String>()))),
                }
                changed = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => tx.wake_after(Duration::from_millis(16)),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                s.check_rx = None;
                s.settings.checking = None;
            }
        }
    }
    if let Some(rx) = &s.probe_rx {
        match rx.try_recv() {
            Ok(answer) => {
                s.probe_rx = None;
                s.settings.probing = false;
                s.settings.probe = Some(answer);
                changed = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => tx.wake_after(Duration::from_millis(16)),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                s.probe_rx = None;
                s.settings.probing = false;
            }
        }
    }
    if let Some(rx) = &s.usage_rx {
        match rx.try_recv() {
            Ok((days, result, limits)) => {
                s.usage_rx = None;
                s.usage.loading = false;
                if days == usage_ui::RANGES[s.usage.range.min(2)] {
                    match result {
                        Ok(report) => s.usage.report = Some(report),
                        Err(error) => s.usage.error = Some(error),
                    }
                    if let Ok(limits) = limits {
                        s.usage.limits = Some(limits);
                    }
                }
                changed = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => tx.wake_after(Duration::from_millis(16)),
            // The worker ended without answering (it panicked): stop waiting, or this re-arms every frame for good.
            Err(std::sync::mpsc::TryRecvError::Disconnected) => { s.usage_rx = None; s.usage.loading = false; changed = true; }
        }
    }
    if let Some(rx) = &s.files_rx {
        match rx.try_recv() {
            Ok((seq, files)) if seq == s.files_request => {
                s.project_files = Some(files.unwrap_or_default());
                s.files_rx = None;
                changed = true;
            }
            Ok(_) => s.files_rx = None,
            Err(std::sync::mpsc::TryRecvError::Empty) => tx.wake_after(Duration::from_millis(16)),
            // The worker ended without answering (it panicked): stop waiting, or this re-arms every frame for good.
            Err(std::sync::mpsc::TryRecvError::Disconnected) => { s.files_rx = None; changed = true; }
        }
    }
    // The spike panel’s demo bar steps every 2.4 s while the panel is visible.
    if s.spike_open && t - s.progress_at > 2.4 {
        s.progress_at = t;
        s.progress = if s.progress_up { 1.0 } else { 0.0 };
        s.progress_up = !s.progress_up;
        changed = true;
        if s.player.no_stream {
            tx.wake_after(Duration::from_secs_f64(2.4));
        }
    }
    // A watcher this process cannot wake: poll instead, one frame at a time, so an answer
    // arrives as it streams rather than at the bar's next step.
    if streaming {
        tx.wake_after(Duration::from_millis(16));
    } else if s.session.is_some() {
        // The SSE reader has no cross-thread waker: an idle chat polls slowly for remote changes.
        wake_again(tx, Duration::from_millis(500));
    }
    // Foreground live labels tick on the second; the reader's wake while hidden is not a redraw request.
    if s.window_focused && s.session.is_some() {
        wake_again(tx, clocks::next_second_after(wall_ms()));
    }
    // An opened running call's stopwatch: a wake alone draws nothing, and a quiet command changes nothing else, so the second is the
    // change. Focus does not matter here: a build is often watched from another window.
    if s.working && s.turns.last().is_some_and(|turn| crate::transcript_rows::has_ticking_call(&s.open, turn)) {
        let second = (wall_ms() / 1000.0) as u64;
        if s.stopwatch_second != second { s.stopwatch_second = second; changed = true; }
        wake_again(tx, clocks::next_second_after(wall_ms()));
    }
    // The ring is measured state, never a clock-driven approximation. Context events update it through the fold.
    if let Some(context) = crate::context_details::data(s) {
        let share = context.share().unwrap_or(0.0);
        if share != s.context { s.context = share; changed = true; }
        s.context_at = t;
    }

    // Notices: a card whose time is up leaves; the loop wakes at the next deadline.
    // Remote banners: timed arrival/exit asks for the next frame; link changes must redraw in this pass.
    if s.remote.chat.is_some() { wake_again(tx, Duration::from_millis(250)); }
    let reduced = s.reduced_motion();
    if s.ctx_motion.tick(dt, reduced) | s.toasts.motion.tick(dt, reduced) {
        changed = true;
        tx.animated();
    }
    changed |= popped | s.toasts.sweep(t);
    if let Some(d) = s.toasts.next_deadline() {
        wake_again(tx, Duration::from_secs_f64((d - t).max(0.016)));
    }

    // The effort sim: fixed 1/120 s steps while the bead is moving.
    let steps = ((dt / f64::from(effort::STEP)).round() as usize).clamp(1, 8);
    if !effort::rested(&s.effort) {
        let xs = effort_stops(s.effort_count(), crate::ui::TRACK_W);
        for _ in 0..steps {
            effort::simulate(&mut s.effort, &xs, effort::STEP);
        }
        changed = true;
        tx.wake_after(Duration::from_millis(8));
    }

    // A live chat's branch for the composer's chip: read the GitHub status once, quietly, without opening the pane.
    if s.session.is_some() && s.github.status.is_none() && s.github.busy.is_none() && s.github.error.is_none() {
        s.github_refresh();
        changed = true;
    }
    // Active work's server-backed cards: read when a chat opens, and again every few seconds while the panel is up.
    if let Some(rx) = &s.work_rx {
        match rx.try_recv() {
            Ok((chat, view)) => {
                s.work_rx = None;
                if s.session.as_ref().is_some_and(|x| x.chat_id == chat) {
                    s.work = view;
                    s.island.dirty = true;
                    changed = true;
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => wake_again(tx, Duration::from_millis(50)),
            Err(_) => s.work_rx = None,
        }
    }
    if s.work_rx.is_none() {
        if let Some((client, workspace)) = s.session.as_ref().and_then(|x| x.file_client()) {
            let chat = s.session.as_ref().map(|x| x.chat_id.clone()).unwrap_or_default();
            let fresh = s.work_chat.as_deref() == Some(chat.as_str());
            if !fresh || ((s.ctx_open || (s.island.open && context_ui::in_island(s))) && millis_now().saturating_sub(s.work_at) > 6000) {
                if !fresh {
                    s.work = awui_view::work::WorkView::default();
                }
                s.work_chat = Some(chat.clone());
                s.work_at = millis_now();
                let (wtx, rx) = std::sync::mpsc::channel();
                s.work_rx = Some(rx);
                std::thread::spawn(move || {
                    let tasks = client.chat_tasks(&chat).unwrap_or_default();
                    let sides = client.side_chats(&chat).unwrap_or_default();
                    let races = client.races().unwrap_or_default();
                    let opinions = client.second_opinions(&chat).unwrap_or_default();
                    let threads = client.review_threads(&chat).unwrap_or_default();
                    let _ = wtx.send((chat, awui_view::work::WorkView::from_responses(&tasks, &sides, &races, &workspace, &opinions, &threads)));
                });
                tx.wake_after(Duration::from_millis(50));
            }
        }
    }
    // The transcript's distance from its end, read once a frame from what the scroll handler left.
    // Read the offset on the same tick: a static mid-scroll scene can then settle with its prompt stuck.
    let up = FROM_END.with(|end| end.get()) > 160.0;
    let restoring_native_offset = s.pending_scroll.as_ref().is_some_and(|(target, _)| s.session.as_ref().map(tab_state::canonical).as_deref() == Some(target.as_str()));
    if !applied_native_offset && !restoring_native_offset && up != s.scrolled_up {
        s.scrolled_up = up;
        changed = true;
    }
    // Press ripples: the frame clock they read, and a frame every 16 ms while one is spreading.
    ripple::set_now(t);
    if ripple::tick(t) {
        changed = true;
        tx.wake_after(Duration::from_millis(16));
    }
    if unified_sidebar::enabled(s) { unified_sidebar::refresh_places(s, t); }

    // Last, once the frame's data has landed: what a run brought while the chat is on screen slides in (`arrivals`).
    // The completion paint owns a short bounded clock; history and settled rows request nothing.
    completion::tick(t, tx);
    changed |= arrivals::tick(s, t, tx);
    // The focus pulse's bounded clock (composer_pulse.rs): the ring settles, then no frame is asked for.
    composer_pulse::tick(t, tx);
    changed |= composer_pulse::active();
    changed |= crate::voice_ui::poll(s, tx);
    changed |= sliding_indicator::tick(tx);
    changed |= picker_ui::tick(s, t, tx);
    changed |= frontier_ui::receive(s, tx);
    // The composer's context ring sweeps to the figure this frame brought.
    // The shell releases its modal first. The end-of-poll ask then targets the ring that owns the current composer.
    if s.context_details_close_focus && !s.context_details_open {
        s.context_details_close_focus = false;
        s.context_details_header = header_usage_visible(s);
        tx.focus_when_shown(if s.context_details_header { "head-context-usage" } else { "context-figure" }, true);
        changed = true;
    }
    changed |= context_sweep::tick(s, t, tx);
    if changed { dashboard_ui::eager_previews(s); }
    changed
}

fn on_key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    // Before every other owner of the keyboard: a window too small to read is zoomed with a dialog up too.
    if zoom::key(s, key, tx) { return true; }
    // A running recording or upload owns Escape (the web's capture listener cancels it first).
    if key.key == Key::Escape && crate::voice_ui::escape(s) { return true; }
    // The picture viewer owns Escape and the arrows while it is up (the web's lightbox keydown).
    if key.key == Key::Escape && s.worker_plan_menu.is_some() { s.worker_plan_menu = None; return true; }
    // A menu over the side chat form closes before the form does.
    if key.key == Key::Escape && s.side_question.open && (s.side_question.menu.is_some() || s.picker.is_some()) { s.close_pops(); return true; }
    if image_store::viewer_key(s, &key.key) { return true; }
    if agent_transcript_ui::key(s, &key.key) { return true; }
    if key.key == Key::Escape && s.file_viewer.search_open {
        code_ui::close_search(s);
        return true;
    }
    match key.key {
        Key::Function(9) => {
            s.spike_open = !s.spike_open;
            true
        }
        Key::Function(12) => {
            performance::toggle(s);
            true
        }
        Key::Function(11) => {
            s.reduced = !s.reduced;
            true
        }
        Key::Function(10) => {
            s.player.paused = !s.player.paused;
            tx.request_poll();
            true
        }
        _ => {
            if crate::voice_ui::key_down(s, key) {
                return true;
            }
            if key.is_command('p') {
                code_ui::open_search(s);
                return true;
            }
            if key.is_command('k') {
                if s.palette_open { palette_ui::close(s) } else { palette_ui::open(s) }
                return true;
            }
            if s.palette_open && palette_ui::key(s, &key.key) {
                return true;
            }
            // Mod+Z runs the standing Undo toast while its card shows (the web's undo-mark);
            // with none standing, the key falls through to the editor's own text undo.
            if key.is_command('z') && crate::toasts::run_front_undo(s) {
                return true;
            }
            if key.is_command('f') && !key.mods.shift {
                find_ui::open(s);
                return true;
            }
            if key.is_command('h') && key.mods.shift {
                crate::browse_ui::open(s);
                return true;
            }
            if key.is_command('f') && key.mods.shift {
                crate::project_search_ui::open(s);
                return true;
            }
            if key.mods.shift && key.key == Key::Function(10) {
                if let Some(row) = s.open_row { s.nav.row_menu = Some(row); }
                return true;
            }
            s.nav.row_menu = None;
            if key.is_command('n') {
                s.show_start();
                return true;
            }
            if key.is_command('b') {
                s.toggle_sidebar(tx);
                return true;
            }
            if key.is_command(',') {
                s.open_settings();
                return true;
            }
            // `?` outside a text box opens the sheet (the web's isShortcutsKey): a focused editor consumes the
            // character itself before this handler runs, and a standing dialog (the palette, Settings) keeps it out.
            if matches!(&key.key, Key::Text(t) if t == "?") && !key.mods.ctrl && !key.mods.cmd && !key.mods.alt && !s.palette_open && !s.settings.open {
                if s.shortcuts_open { crate::shortcuts_ui::close(s) } else { crate::shortcuts_ui::open(s) }
                return true;
            }
            if key.is_command('/') {
                if s.shortcuts_open { crate::shortcuts_ui::close(s) } else { crate::shortcuts_ui::open(s) }
                return true;
            }
            if crate::tab_browser::global_tab_chord(s, key) {
                return true;
            }
            false
        }
    }
}

fn sample_files() -> serde_json::Value {
    serde_json::json!({"files":[
        {"path":"src/theme.rs","change":"restore","file":{"diff":{"added":2,"removed":1}}},
        {"path":"crates/awui-rune/src/side_ui.rs","change":"delete","file":{"diff":{}}}
    ]})
}
fn harness_fixture(available: bool, id: &str, name: &str) -> awui_api::HarnessStatus {
    serde_json::from_value(serde_json::json!({"id":id,"displayName":name,"available":available,"accent":"blue","reason":if available { None::<String> } else { Some("Not connected in the recorded fixture".into()) },"capabilities":{"supportsHandoff":true,"supportsReadOnlyOpen":true,"supportsModelSelection":true,"supportsFork":true,"webOnly":id == "awui"}})).expect("known harness fixture")
}

/// Two saved ACP agents for the Settings still: the same shape `GET /api/settings` carries (names only).
fn settings_acp_agents() -> Vec<awui_client::AcpAgentSettings> {
    serde_json::from_value(serde_json::json!([
        {"id":"gemini","name":"Gemini CLI","command":"gemini","args":["--acp"],"envNames":["GEMINI_API_KEY"],"authMethod":null},
        {"id":"amp-acp","name":"Amp","command":"amp-acp","args":["--acp"],"envNames":[],"authMethod":null}
    ]))
    .expect("known ACP agent stills")
}

/// The Add form's registry still: entries with a launch here, and one the server would not offer.
fn settings_acp_registry() -> awui_client::AcpRegistryResponse {
    serde_json::from_value(serde_json::json!({
        "source": "live",
        "fetchedAt": "2026-12-14T09:00:00.000Z",
        "agents": [
            {"id":"fast-agent","name":"fast-agent","description":"A small coding agent over uvx","version":"0.10.66","license":"MIT","launch":{"kind":"uvx","command":"uvx","args":["fast-agent-acp==0.10.66"],"env":{"FAST_AGENT_MODEL":"codexplan"}}},
            {"id":"gemini","name":"Gemini CLI","description":"Google's terminal agent, over the registry's npx entry","version":"0.20.1","launch":{"kind":"npx","command":"npx","args":["-y","@google/gemini-cli","--acp"],"env":{}}},
            {"id":"amp","name":"Amp","description":"No launch for this platform","version":"1.2.3"}
        ]
    }))
    .expect("known ACP registry still")
}
fn json_side(s: &mut State, _title: &str, json: &str) {
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/plain.json")));
    s.side.record(&serde_json::from_str(json).expect("recorded side fixture"));
    s.side.open = true;
    s.player.no_stream = true;
}
fn scene_side(s: &mut State) {
    json_side(s, "recorded side chat", include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
    if let Some(id) = s.side.source.first().and_then(|turn| turn.process.iter().filter_map(|item| if let awui_view::turns::ChatItem::Tool(call) = item { Some(call.id.clone()) } else { None }).next()) {
        s.side.tool_open.insert(id);
    }
}
fn scene_timing(s: &mut State) {
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
    s.timeline.open = true;
    if let Some(index) = s.source.iter().position(|turn| !turn.process.is_empty()) { s.timeline.turn = Some(index); }
    s.theme = theme::Theme::dark();
    s.kit = kit_for(&s.theme);
    rune::scene_hover("timing-0");
}

/// The timing dialog in the light scheme (the `timing-light` still; the phone stills reuse it narrow).
fn scene_timing_light(s: &mut State) {
    scene_timing(s);
    s.theme = theme::Theme::light();
    s.kit = kit_for(&s.theme);
}

/// The Active work panel with everything on it: a delegated child's lineage over its agent runs,
/// a waiting question, and a context report whose child sessions carry usage. The rail variant
/// folds the panel so the foot pie shows.
/// The toast-undo still: an undo card in front of a pinned-open overflow, the fan and the "+N" pinned.
fn scene_toast_undo(s: &mut State) {
    s.load_fixture("showcase");
    for i in 0..4 {
        s.toasts.push(&format!("bg-{i}"), "Background chat finished", toasts::Kind::Ok, 0.0);
    }
    s.toasts.push_with_action("undo", "Pinned “Fix the queue”", "Undo", 0.0, |_s| {});
    s.toasts.set_pinned(true, 0.0);
}

/// The one browser-and-native evidence scene. The snapshot is what the fake harness actually
/// returned to the web page; its replay comes from the PTY attached below the floating card.
/// No alternate token counts or second synthetic agent list stand in for the real fake response.
fn scene_evidence_context(s: &mut State) {
    s.settings_kicked = true;
    let Some(dir) = std::env::var_os("AWUI_EVIDENCE_DIR").map(std::path::PathBuf::from) else {
        // Generic scene enumeration and the alignment checker do not provide evidence files.
        // Show the already-recorded ordinary float instead of refusing a proof run.
        scene_context_panel(s, false);
        s.ctx_selected = false;
        s.open_terminal();
        s.ctx_open = true;
        return;
    };
    const STATUS: &str = "status-fixture.json";
    let status_mode = std::env::var_os("AWUI_EVIDENCE_STATUS").is_some();
    let mut github = if let Ok(source) = std::fs::read_to_string(dir.join("github-fixture.json")) {
        let data: serde_json::Value = serde_json::from_str(&source).expect("the fake gh fixture");
        let status: awui_api::GithubStatus = serde_json::from_value(serde_json::json!({"available":true,"branch":"main","upstream":null,"remoteUrl":"https://github.com/awui/parity-fixture"})).expect("the workspace's real branch facts");
        let mut pr: awui_api::PullRequestRef = serde_json::from_value(data["current"].clone()).expect("the fake current PR");
        pr.number = Some(42);
        let checks: Vec<awui_api::GithubCheck> = serde_json::from_value(data["checks"].clone()).expect("the recorded PR checks");
        let view = awui_view::github::GithubView::from_responses(&status, Some(&pr), &checks, true);
        Some((status, view))
    } else { None };
    let record = std::fs::read_to_string(dir.join(if status_mode { STATUS } else { "fixture.json" })).expect("the web's recorded snapshot");
    let value: serde_json::Value = serde_json::from_str(&record).expect("a real fake-harness chat");
    // A recorded peek keeps the web's global status placement on ordinary scenes.
    let workspace_id = value["workspace"]["id"].as_str().unwrap_or("alpha").to_string();
    let chat_id = value["chatId"].as_str().expect("the recorded chat id").to_owned();
    let mut session = session::Session::recorded("http://127.0.0.1:1", &chat_id, value);
    session.live = true;
    let native = tab_state::canonical(&session);
    if status_mode && s.prefs.tab_scroll(&native).is_none() { s.prefs.set_tab_scroll(&native, Some(240.0)); }
    // Open the recorded tab normally. Parking its reader clears the header and workspace actions.
    s.adopt_native_session(session);
    if let Ok(record) = std::fs::read_to_string(dir.join("git-fixture.json")) {
        // The Git row comes from the evidence fixture's actual server read, not from a
        // second fake GitHub panel fixture or a suppressed recorded-chat poll.
        s.git_ui.reading = Some(crate::git_panel_ui::recorded_reading(&serde_json::from_str(&record).expect("the saved git response")));
        s.git_ui.chat_id = s.session.as_ref().map(|session| session.chat_id.clone()).unwrap_or_default();
    }
    s.ctx_open = true;
    s.ctx_selected = true;
    if std::env::var_os("AWUI_EVIDENCE_STATUS").is_some() { s.status_place = if std::env::var_os("AWUI_EVIDENCE_COMPOSER").is_some() { awui_api::StatusPlace::Composer } else { awui_api::StatusPlace::Panel }; }
    if std::env::args().any(|a| a == "--base16") {
        let raw = std::fs::read_to_string(dir.join("base16-theme.json")).expect("the server's actual Base16 tokens");
        let scheme: awui_client::ServerTheme = serde_json::from_str(&raw).expect("the shared computed theme payload");
        // A Base16 stack may also specify a light polarity; do not overwrite that with --light.
        if scheme.polarity.as_deref() != Some("light") { s.appearance.theme = Some(awui_client::ThemeChoice::Base16); }
        s.theme = s.theme.clone().with_server(&scheme);
        s.appearance.server_theme = scheme;
        s.settings.light = false;
    }
    if std::env::args().any(|a| a == "--light") { s.set_scheme(true); }
    if !std::env::args().any(|a| a == "--light" || a == "--base16") { s.set_scheme(false); }
    s.kit = kit_for(&s.theme);
    s.prefs.set_value("context.folds", serde_json::json!({"agents": false}));
    // This is an explicitly recorded PTY replay: the ordinary offline screen path paints the
    // captured bytes, without a fabricated live socket or its error banner.
    s.term.tabs = vec![terminal_ui::TermTab::local("alpha")];
    if let Ok(input) = std::fs::read_to_string(dir.join("terminal-input.txt")) {
        let mut screen = crate::term::screen::Screen::new(57, 45).expect("the captured terminal grid");
        let _ = screen.feed_live(&input);
        s.term.grid = Some(screen.snapshot());
        s.term.screen = Some(screen);
    }
    s.term.error = None;
    s.term.opening = false;
    let phase = std::env::var_os("AWUI_EVIDENCE_PHASE").map_or_else(String::new, |phase| phase.to_string_lossy().into_owned());
    if phase == "github" {
        let (status, view) = github.take().expect("the recorded fake-gh view");
        s.github.status = Some(status);
        s.github.set_view(view);
        s.file_open = Some(FileOpen::Github);
        s.ctx_open = false;
    } else if phase == "terminal" {
        s.file_open = Some(FileOpen::Terminal);
    } else {
        s.file_open = None;
    }
    // Work and Context share the same right slot in the evidence replay.
    if std::env::var_os("AWUI_EVIDENCE_FLOAT_HOST").is_some() { s.ctx_open = false; }
    s.ctx_open = s.ctx_open && phase != "github" && !std::env::var_os("AWUI_EVIDENCE_COMPOSER").is_some();
    s.ctx_selected = phase != "terminal";
    if phase == "pinned" {
        s.file_open = None;
        s.ctx_selected = true;
    }
    // The phone is a dedicated native sheet proof; work stays a different mode, not underneath.
    if phase == "phone" { s.file_open = None; }
    if phase == "document" {
        let text = std::fs::read_to_string(dir.join("document.md")).expect("the record's real Markdown document");
        let mut doc = document_ui::DocumentState::new(Some("README.md".into()), workspace_id);
        doc.view = Some(awui_api::FileView { path: "README.md".into(), size: text.len() as u64, lines: text.lines().count() as u64, text: Some(text), binary: false, truncated: false });
        s.file_open = Some(FileOpen::Document(doc));
        s.ctx_open = false;
    }
}

/// The current snapshot's summary. Task identity is no longer the shortcut rail's row count.
pub(crate) fn context_summary(s: &State) -> context_panel::ContextSummary {
    let hidden = crate::composer_ui::hidden_status_news(s);
    let Some(record) = s.session.as_ref().map(|session| &session.value) else { return context_panel::summary_of(&[], 0, &[], &[], hidden) };
    let pending = record["pending"].as_array().map_or(0, Vec::len);
    let delegated: Vec<context_panel::DelegatedTaskView> = serde_json::from_value(record["delegated"].clone()).unwrap_or_default();
    let side_chats: Vec<context_panel::SideChatSummary> = serde_json::from_value(record["sideChats"].clone()).unwrap_or_default();
    context_panel::summary_of(&s.chat_items, pending, &delegated, &side_chats, hidden)
}

/// A null-percent report gets a quiet report ring, not a fabricated zero-percent progress value.
pub(crate) fn usage_label(s: &State) -> Option<String> {
    crate::context_details::fallback_label(s)
}

/// Work replaces the composer; a request replaces its card; a narrow bar drops its usage figure.
/// Context's own open state and a side chat's composer never affect this main-chat rule.
pub(crate) fn header_usage_visible(s: &State) -> bool {
    (s.file_open.is_some() || !s.requests.is_empty() || crate::composer_ui::tier_for(crate::ui::chat_width()) >= 2)
        && crate::usage_label(s).is_some()
}

/// The header opens the full usage dialog directly.
fn open_context_details_from_header(s: &mut State) {
    s.context_details_header = true;
    s.context_details_open = true;
}

/// The panel opens the same dialog through the mounted composer or header owner.
fn open_context_details(s: &mut State) {
    s.context_details_header = header_usage_visible(s);
    s.context_details_open = true;
}

fn open_context_details_from_composer(s: &mut State) {
    s.context_details_header = false;
    s.context_details_open = true;
}

/// Keep the current usage owner across Escape, Close, and outside dismissal before returning focus.
fn close_context_details(s: &mut State) {
    s.context_details_open = false;
    s.context_details_close_focus = true;
}

/// The stills and the browser's parity proof fold this exact fake-harness snapshot. The scene
/// adds only presentation state; it never invents lineage, work or usage absent from the server.
fn scene_context_panel(s: &mut State, light: bool) {
    let state = std::env::args().find_map(|arg| arg.strip_prefix("--context-state=").map(str::to_string)).unwrap_or_else(|| "short".into());
    let window = std::env::args().find_map(|arg| arg.strip_prefix("--size=").and_then(|size| size.split_once('x')).and_then(|(w, _)| w.parse::<f32>().ok()));
    s.prefs = prefs::Prefs::memory();
    let folds: std::collections::BTreeMap<String, bool> = std::collections::BTreeMap::from([
        ("chapters".into(), true),
        ("agents".into(), state != "short"),
        ("jobs".into(), state != "short"),
        ("questions".into(), state != "short"),
        ("memory".into(), state != "short"),
    ]);
    s.prefs.set_value("context.folds", serde_json::to_value(&folds).unwrap());
    s.session = Some(session::Session::recorded("http://127.0.0.1:1", "context-column", serde_json::from_str(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/context-column.json"))).unwrap()));
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/context-column.json")));
    s.ctx_cards = folds;
    s.ctx_init = true;
    s.ctx_open = state != "closed";
    s.ctx_sheet = state == "phone" || (state == "short" && window.is_some_and(|width| width < 820.0));
    if state == "resized" { s.prefs.set_value("paneWidths", serde_json::json!({"context": 272})); code_ui::restore_pane_width(&s.prefs); }
    s.settings.light = light;
    s.theme = if light { theme::Theme::light() } else { theme::Theme::dark() };
    s.kit = kit_for(&s.theme);
}

/// The recorded chat the picture scenes draw: a prompt naming three server-held pictures (and a
/// fourth the server keeps out of the list), a call whose result carried two, and the answer.
const SCENE_IMAGE_CHAT: &str = r#"{
  "chatId": "chat-images", "harnessId": "fake", "status": "idle", "title": "Pictures",
  "items": [
    {"kind":"user","id":"u1","text":"look at these screenshots","at":1766000000000.0,
     "images":[{"id":"pic-a","mimeType":"image/png"},{"id":"pic-b","mimeType":"image/png"},{"id":"pic-c","mimeType":"image/png"}],
     "imageCount":4.0},
    {"kind":"tool","id":"t1","name":"read","args":"{\"path\":\"shot.png\"}","status":"done","output":"Read image file shot.png","truncated":false,"category":"read","summary":"","paths":[],"at":1766000001000.0,
     "images":[{"id":"pic-b","mimeType":"image/png"},{"id":"gone","mimeType":"image/png"}]},
    {"kind":"assistant","id":"a1","text":"The first picture is the settings panel and the second is the session list.","thinking":"","streaming":false,"at":1766000002000.0,"endedAt":1766000003000.0}
  ],
  "pending": [], "config": {}, "capabilities": {}, "workspace": {"id":"ws","path":"/home/drishal/awui","name":"awui"}
}"#;

/// One generated raster for a scene: a flat panel with a header band, four text lines and an
/// accent column. The pixels are drawn here, not fetched: a still has no server, and the picture
/// store's real decode and draw paths are what the scene shows.
fn scene_picture(width: u32, height: u32, seed: u32) -> image_store::Picture {
    let accents: [[u8; 3]; 3] = [[74, 144, 226], [232, 144, 72], [96, 186, 128]];
    let accent = accents[seed as usize % accents.len()];
    let (bg, panel, line) = ([236, 239, 244], [250, 251, 253], [176, 186, 202]);
    let (w, h) = (width as f32, height as f32);
    let mut rgba = vec![0_u8; (width as usize) * (height as usize) * 4];
    for y in 0..height {
        for x in 0..width {
            let (fx, fy) = (x as f32, y as f32);
            let mut color = bg;
            if fx > w * 0.05 && fx < w * 0.95 && fy > h * 0.08 && fy < h * 0.92 { color = panel; }
            if fy > h * 0.08 && fy < h * 0.22 && fx > w * 0.05 && fx < w * 0.95 { color = accent; }
            let row = (fy - h * 0.30) / (h * 0.13);
            if row >= 0.0 && row < 4.0 && row.fract() < 0.42 && fx > w * 0.11 && fx < w * (0.52 + 0.09 * (seed % 3) as f32) { color = line; }
            if fx > w * 0.72 && fx < w * 0.89 && fy > h * 0.30 && fy < h * 0.84 { color = accent; }
            let at = ((y as usize) * (width as usize) + (x as usize)) * 4;
            rgba[at] = color[0];
            rgba[at + 1] = color[1];
            rgba[at + 2] = color[2];
            rgba[at + 3] = 255;
        }
    }
    image_store::Picture::rgba(width, height, rgba)
}

/// The transcript with pictures: the prompt's numbered thumbnails, the opened call's own result
/// pictures, and the count line. `missing` leaves one prompt picture out, which is what the web
/// draws after a 404: no broken tile, and "+1 more" for what the server no longer lists. `viewer`
/// opens the full-size lightbox over the pictures that remain.
fn scene_images(s: &mut State, missing: bool, viewer: bool) {
    // The still names its scheme: `--light` for the light proof, dark otherwise, never the machine's own pref.
    let light = std::env::args().any(|arg| arg == "--light");
    s.set_scheme(light);
    s.load_record(SCENE_IMAGE_CHAT);
    s.messages.clear();
    s.player.no_stream = true;
    s.scene_into = Some(("transcript".into(), "turn-u1".into()));
    s.images.admit(&image_store::key("pic-a"), scene_picture(640, 400, 0));
    s.images.admit(&image_store::key("pic-b"), scene_picture(320, 320, 1));
    if !missing { s.images.admit(&image_store::key("pic-c"), scene_picture(480, 300, 2)); }
    s.open.insert("proc-process-u1-0".into());
    s.open.insert("call-t1".into());
    if viewer {
        s.image_viewer = Some(image_store::Viewer { keys: vec![image_store::key("pic-a"), image_store::key("pic-b")], index: 0, refocus: false });
    }
}

fn scene_stop_orbit(s: &mut State) {
    s.prefs = prefs::Prefs::memory();
    s.set_scheme(std::env::args().any(|arg| arg == "--light"));
    s.load_fixture("running");
    s.working = true;
    s.draft.focused = false;
}

/// The Base16 Ocean scheme the `*-base16` scenes draw with (the same vars `sidebar-unified-base16`).
fn scene_base16_theme(s: &mut State) {
    s.theme = theme::Theme::dark().with_server(&awui_client::ServerTheme {
        source: "library".into(), name: Some("Base16 Ocean".into()), polarity: Some("dark".into()),
        vars: [("bg", "#2b303b"), ("surface", "#343d46"), ("surface-2", "#4f5b66"), ("text", "#eff1f5"), ("text-2", "#c0c5ce"), ("muted-text", "#a7adba"), ("accent", "#8fa1b3"), ("accent-fg", "#0f1115"), ("warn", "#ebcb8b"), ("danger", "#bf616a"), ("ok", "#a3be8c"), ("info", "#96b5b4"), ("thinking", "#b48ead"), ("orange", "#d08770")].into_iter().map(|(k, v)| (format!("--{k}"), v.into())).collect(),
    });
    s.kit = kit_for(&s.theme);
    s.chat_kit = s.kit.clone();
}
/// A chat that lives on Laptop, open beside a sidebar whose rows name their computers (the sample's Laptop online, Lab
/// offline, the rest here on Desk): what the `remote-*` scenes start from. `online`, `reconnecting` and `read_only` set
/// the link the banner reads.
fn scene_remote(s: &mut State, online: bool, reconnecting: bool, read_only: bool) {
    s.load_fixture("showcase");
    *s.sessions = inbox::demo_overview(&crate::feed::inbox(30), wall_ms());
    s.inbox = inbox::inbox(&s.sessions, wall_ms());
    s.rows = s.inbox.rows.clone();
    s.sidebar_pref = Some(true);
    computers_ui::set_data(s, fixture::computers());
    let info = |id: &str, name: &str, state| awui_client::ComputerInfo { id: id.into(), name: name.into(), state };
    for (i, row) in s.rows.iter_mut().enumerate() {
        row.computer = match i % 4 {
            1 => Some(info("laptop01", "Laptop", if online { awui_client::ComputerState::Online } else { awui_client::ComputerState::Offline })),
            3 => Some(info("lab00002", "Lab", awui_client::ComputerState::Offline)),
            _ => None,
        };
    }
    s.open_row = Some(1);
    s.tabs = vec!["Fix an empty state".into()];
    s.remote.scene = Some(awui_view::computers::RemoteChat {
        id: "laptop01".into(),
        name: "Laptop".into(),
        online,
        reconnecting,
        read_only: read_only || !online,
        // 14:02 today, whatever the day: the still reads the same each time it is taken.
        last_update_ms: Some((wall_ms() / 86_400_000.0).floor() * 86_400_000.0 + 14.0 * 3_600_000.0 + 2.0 * 60_000.0 - local_offset_ms()),
    });
}

/// A delegation with one run here, one on Laptop waiting for its link, and one that Lab took down with it.
fn scene_remote_delegate(s: &mut State) {
    s.load_fixture("agents");
    computers_ui::set_data(s, fixture::computers());
    s.open.insert("proc-p1".to_string());
    s.open.insert("agents-a1".to_string());
    for turn in &mut s.turns {
        let Some(process) = turn.process.as_mut() else { continue };
        for step in &mut process.steps {
            if let model::Step::Agents { title, runs, .. } = step {
                *title = "Running 3 agents: scout, fixer, builder".into();
                runs.truncate(1);
                runs.push(model::AgentRun { name: "fixer".into(), task: "Fix the failing parser test".into(), meta: "2m 10s".into(), done: false, computer: Some(("Laptop".into(), awui_view::computers::RunLink::Live)) });
                runs.push(model::AgentRun { name: "tester".into(), task: "Run the suite on the big box".into(), meta: "48s".into(), done: false, computer: Some(("Laptop".into(), awui_view::computers::RunLink::Waiting)) });
                runs.push(model::AgentRun { name: "builder".into(), task: "Build the release binary".into(), meta: "1m 02s".into(), done: true, computer: Some(("Lab".into(), awui_view::computers::RunLink::Lost)) });
            }
        }
    }
}

/// The grant vocabulary the Invitations scenes show (the server's fixed list, in its order).
fn inv_grants() -> Vec<String> {
    crate::invitations_ui::GRANT_LABEL.iter().map(|(id, _)| (*id).to_string()).collect()
}

/// Settings open on Computers with the sample list: what the `settings-computers` and `pairing-*` scenes start from.
fn scene_computers(s: &mut State) {
    s.load_fixture("showcase");
    s.settings.open = true;
    s.settings.section = crate::settings_ui::section_at("computers");
    s.settings.draft = Some(settings_ui::sample_draft());
    s.settings.reseed();
    computers_ui::set_data(s, fixture::computers());
}

/// A deliberately synthetic live-server-shaped connector document, separate from the explicit offline sample.
/// Rendering a fixture is not evidence of an HTTP read; the native behavior tests own that separate loopback proof.
fn scene_connectors(s: &mut State) {
    s.load_fixture("showcase");
    s.settings.open = true;
    s.settings.section = crate::settings_ui::section_at("connectors");
    s.settings.draft = Some(settings_ui::sample_draft());
    s.settings.reseed();
    s.settings.mcp = serde_json::from_value(serde_json::json!({
        "scope": "Fixture of a server-filtered read. Only names, transports, and bounded targets reach the native client.",
        "awui": {"harnessId":"awui", "displayName":"Awui harness", "installed":true, "source":"Awui agent folder", "note":null,
            "servers":[{"name":"delegation", "transport":"stdio", "target":"awui orchestrator", "disabled":false, "awuiOwn":true}]},
        "groups":[{"harnessId":"pi", "displayName":"Pi", "installed":true, "source":"account agent settings", "note":null,
            "servers":[{"name":"review-tools", "transport":"http", "target":"localhost:4783", "disabled":false, "awuiOwn":false}]},
            {"harnessId":"codex", "displayName":"Codex", "installed":false, "source":"account coding agent settings", "note":"Not installed on this server.", "servers":[]}]
    })).ok();
}

fn scene_handoff(s: &mut State) {
    json_side(s, "Handoff recorded", include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/plain.json")));
    let target = harness_fixture(false, "fake-b", "Fake B");
    s.harnesses = vec![harness_fixture(true, "fake", "Fake"), target.clone(), harness_fixture(false, "pi", "Pi")];
    s.handoff.open = true;
    s.handoff.target = Some(target);
    s.handoff.how = "summary".into();
    let record = serde_json::from_str(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/plain.json"))).expect("recorded handoff source");
    s.handoff.source = awui_view::handoff::handoff_source(&record, &[]);
    s.handoff.source.has_session = true;
    s.handoff.source.harness_id = "fake".into();
    s.handoff.models = vec![serde_json::from_value(serde_json::json!({"key":"fake/cheap","provider":"fake","id":"cheap","name":"Fake cheap"})).expect("named model")];
}

/// The handoff dialog's continue-on reveal: a linked computer chosen, its repository named.
/// CHAT-continue's still: the destination choice with one computer's card shown and the submit
/// reading "Continue on…", so the dialog's two surfaces (local handoff, remote transfer) share one look.
fn scene_handoff_continue(s: &mut State) {
    scene_handoff(s);
    let mut computers = fixture::computers();
    // The still's transfer needs one computer whose grant to this one allows it: the online Laptop.
    if let Some(first) = computers.computers.first_mut() { first.outbound_grant.level = awui_api::ComputerLevel::FullControl; }
    s.handoff.computers = computers.computers;
    s.handoff.computers_read = true;
    // One first allowed computer (the online one whose outbound grant allows the transfer).
    s.handoff.computer = awui_view::handoff::continue_destinations(&s.handoff.computers).into_iter().find(|choice| choice.blocked.is_none()).map(|choice| choice.id);
    s.handoff.linked = true;
    s.handoff.remote_harnesses = s.handoff.target.as_ref().map(|target| vec![target.id.clone()]);
    s.handoff.remote_folders = vec![awui_api::RemoteProject { id: "w1".into(), name: "demo".into(), path: "/home/desk/demo".into() }];
    s.handoff.target_repo = TextEdit::new("/home/desk/demo");
    s.handoff_catalog_read_for = s.handoff.computer.clone();
    s.handoff.how = "copy".into();
}
/// The source chat after a continue-on: its server notice names the linked computer and the worktree
/// and offers "Bring back" and "Open" on the same row, below the settled turn.
fn scene_continued_source(s: &mut State, light: bool) {
    s.player.no_stream = true;
    let snapshot = serde_json::json!({
        "chatId": "chat-source", "sessionId": "fake:chat-source", "harnessId": "fake", "status": "idle",
        "title": "Continue this on the laptop", "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"},
        "capabilities": {}, "items": [
            {"kind": "user", "id": "u1", "text": "first tool question", "at": 1000},
            {"kind": "assistant", "id": "a1", "text": "Echo: first tool question", "thinking": "", "streaming": false, "at": 1200, "endedAt": 1400},
            {"kind": "notice", "id": "n-continue", "level": "info", "text": "Continued on Laptop · work in /home/desk/demo/.awui/worktrees/continue-abc", "chatId": "r-desk1234-remote", "action": {"kind": "bring-back"}, "ambient": true, "at": 2000}
        ], "pending": []});
    s.load_record(&snapshot.to_string());
    s.session = Some(session::Session::recorded("http://127.0.0.1:9", "chat-source", snapshot));
    s.set_scheme(light);
}

/// `answer-reading`: a finished reply with its action row, the speaker button in its pressed look
/// (Stop reading) while this reply is being read aloud. The sibling row's controls set the sizes.
fn scene_answer_reading(s: &mut State, light: bool) {
    scene_chat_actions(s, light);
    s.voice.speak = true;
    // The last finished reply ("a4") is the one in view at the bottom of the transcript.
    let (reading, pieces) = crate::voice_ui::Reading::staged("u4", s.session.as_ref().map(|session| session.chat_id.clone()));
    // No piece ever comes, so the picture keeps reading.
    std::mem::forget(pieces);
    s.voice.reading = Some(reading);
}

/// Classic harness marker plus the native inline filter, server-fed Fake B identity.
/// CHAT-03's still: one chat holding every message-action form at once — a quoted prompt with a
/// link and the agent source badge, an emoji reaction, a stopped answer, and a final errored
/// turn with its error line, its Retry, and a second-opinion card under its answer.
fn scene_chat_actions(s: &mut State, light: bool) {
    s.player.no_stream = true;
    let snapshot = r#"{
        "chatId":"chat-actions","sessionId":"fake:chat-actions","harnessId":"fake","status":"idle","title":"Message actions",
        "workspace":{"id":"ws","path":"/workspace/demo","name":"demo"},"capabilities":{"supportsFork":true,"supportsHandoff":true},
        "items":[
            {"kind":"user","id":"u1","text":"> The plan looks fine, but check the cache.\n> Say why it expired.\nSee https://example.com/cache-a(b). Then fix it.","source":"agent","at":1765000000000},
            {"kind":"assistant","id":"a1","text":"Checked: the cache key missed on deploy.","thinking":"","streaming":false},
            {"kind":"user","id":"u2","text":"👍","at":1765000060000},
            {"kind":"assistant","id":"a2","text":"Noted.","thinking":"","streaming":false},
            {"kind":"user","id":"u3","text":"stop that","at":1765000120000},
            {"kind":"assistant","id":"a3","text":"Partial work before the stop.","thinking":"","streaming":false,"error":"Stopped"},
            {"kind":"user","id":"u4","text":"risky change","at":1765000180000},
            {"kind":"assistant","id":"a4","text":"I started the migration.","thinking":"","streaming":false,"error":"provider exploded"}
        ],"pending":[]}"#;
    s.load_record(snapshot);
    s.session = Some(session::Session::recorded("http://127.0.0.1:9", "chat-actions", serde_json::from_str(snapshot).unwrap_or_else(|_| serde_json::json!({}))));
    s.harnesses = vec![harness_fixture(true, "fake", "Fake"), harness_fixture(true, "claude", "Claude")];
    s.opinions = vec![awui_api::SecondOpinion { id: "op1".into(), turn: 4, from: "fake".into(), to: "claude".into(), chat_id: "op-chat".into(), ask: "Was that migration safe?".into(), report: Some("Not without a backup first.".into()), ..Default::default() }];
    s.opinions_chat = Some("chat-actions".into());
    s.opinions_version = 1;
    if light {
        s.theme = theme::Theme::light();
    } else {
        s.theme = theme::Theme::dark();
    }
    s.kit = kit_for(&s.theme);
}

/// CHAT-01a's still: one chat holding the transcript rows this lane ports — a thought with code in
/// its preview, an interim reply between its work stretches, work after the answer, a model-switch
/// separator over the next prompt, and settled/waiting request rows (the denied one opened).
/// The demo transcript mid-answer with the stream live: `--at 1.2` catches the newest words
/// mid-reveal (per-word fade), the proof the early spike's motion is back.
fn scene_stream_fade(s: &mut State, light: bool) {
    s.theme = if light { theme::Theme::light() } else { theme::Theme::dark() };
    s.kit = kit_for(&s.theme);
    s.player.no_stream = false;
    s.player.stream = Some(feed::start_turn(&mut s.messages, 0));
}

fn scene_chat_items(s: &mut State, light: bool) {
    s.player.no_stream = true;
    let snapshot = r#"{
        "chatId":"chat-items","sessionId":"fake:chat-items","harnessId":"fake","status":"idle","title":"Transcript rows",
        "workspace":{"id":"ws","path":"/workspace/demo","name":"demo"},"capabilities":{},
        "items":[
            {"kind":"user","id":"u1","text":"Fix the cache and prove it","at":1000},
            {"kind":"tool","id":"t1","name":"read","category":"read","status":"done","args":"{}","paths":["src/cache.ts"],"output":"export const key = 42;","at":1200,"endedAt":1800},
            {"kind":"assistant","id":"a1","text":"First part done — the key missed on deploy.\n\nNow fixing and testing.","thinking":"Checking the cache key in `src/cache.ts` first.\nSecond thought line with more detail.","streaming":false,"at":1800,"endedAt":3200},
            {"kind":"tool","id":"t2","name":"bash","category":"command","status":"done","args":"{}","summary":"npm test","output":"5 passed","at":3300,"endedAt":4000},
            {"kind":"assistant","id":"a2","text":"All fixed.\n\nThe key now includes the deploy id.","thinking":"","streaming":false,"model":"sonnet-5","at":4000,"endedAt":4600},
            {"kind":"tool","id":"t3","name":"read","category":"read","status":"done","args":"{}","paths":["src/net.ts"],"output":"export function bind() {}","at":4700,"endedAt":5200},
            {"kind":"user","id":"u2","text":"And the docs?","at":10000},
            {"kind":"tool","id":"t4","name":"read","category":"read","status":"done","args":"{}","paths":["README.md"],"output":"awui readme","at":10200,"endedAt":10600},
            {"kind":"request","id":"rq2","at":10700,"outcome":"Denied","denialReason":"too broad — docs later","request":{"id":"rq2","kind":"confirm","title":"Allow tool: write docs/guide.md","message":"The agent wants to write the guide."}},
            {"kind":"request","id":"rq1","at":10800,"request":{"id":"rq1","kind":"confirm","title":"Allow tool: run the formatter","message":"The agent wants to format the tree."}},
            {"kind":"assistant","id":"a3","text":"Docs noted.\n\nI will write them next, after the formatter question.","thinking":"","streaming":false,"model":"opus-5","at":11200,"endedAt":12000}
        ],"pending":[]}"#;
    s.load_record(snapshot);
    s.session = Some(session::Session::recorded("http://127.0.0.1:9", "chat-items", serde_json::from_str(snapshot).unwrap_or_else(|_| serde_json::json!({}))));
    s.harnesses = vec![harness_fixture(true, "fake", "Fake")];
    s.model_options = vec![("sonnet-5".into(), "Sonnet 5".into(), String::new()), ("opus-5".into(), "Opus 5.5".into(), String::new())];
    // The stretches, the thought and the denied request stand open, as a reader left them.
    for key in ["proc-process-u1-0-seg0", "proc-process-u1-0-seg1", "thought-a1-thought", "proc-process-u2-1", "request-rq2"] {
        s.open.insert(key.to_string());
    }
    if light {
        s.theme = theme::Theme::light();
    } else {
        s.theme = theme::Theme::dark();
    }
    s.kit = kit_for(&s.theme);
}

/// The assistant Markdown still: raw HTML as text, a lone tilde that does not strike, safe and
/// unsafe links, a GFM table, a numbered TypeScript fence with a long line, a shell fence, and a
/// Mermaid fence drawn as its source.
const SCENE_MARKDOWN_ANSWER: &str = "\
## Markdown edge cases

Prose shows a lone tilde as written: growth of ~5% to ~10%, while ~~this part is gone~~ strikes. Raw HTML reads as its text: <script>alert(1)</script> and <the thought>.

A [safe link](https://example.com/docs) opens; [unsafe](javascript:alert(1)) stays plain; [mail](mailto:help@example.com) opens the mail app.

| Step | Cost | Where |
| --- | --- | --- |
| read the two booleans | 0.02 ms | every frame |
| arm the settle timer | 600 ms | after a scroll |

```typescript
const v1 = 1;
const v2 = 2;
const v3 = 3;
const v4 = 4;
const v5 = 5;
const v6 = 6;
const longLine = \"this line is deliberately long so the code block scrolls sideways instead of truncating its text\";
const v8 = 8;
```

```bash
npm test
```

```mermaid
flowchart LR
  A[Prompt] --> B{Needs you?}
  B -->|yes| C[Approve]
  B -->|no| D[Continue]
```";

/// A chat reopened after a compaction in the middle of a turn: the divider, the calls it kept folded, then the reply.
fn scene_chat_compacted(s: &mut State, light: bool) {
    scene_chat_notices(s, light, false);
    let snapshot = r#"{
        "chatId":"chat-notices","sessionId":"fake:chat-notices","harnessId":"fake","status":"idle","title":"Transcript rows",
        "workspace":{"id":"ws","path":"/workspace/demo","name":"demo"},"capabilities":{},
        "items":[
            {"kind":"notice","id":"n-pre","level":"info","text":"Earlier conversation was compacted","at":100,"earlier":true},
            {"kind":"tool","id":"t1","name":"read","category":"read","status":"done","args":"{}","paths":["src/cache.ts"],"output":"export const key = 42;","at":1000,"endedAt":1800},
            {"kind":"tool","id":"t2","name":"bash","category":"command","status":"done","args":"{\"command\":\"npm test\"}","paths":[],"summary":"npm test","output":"ok","at":1800,"endedAt":4000},
            {"kind":"assistant","id":"a1","text":"The cache key is fixed and the tests pass.","thinking":"","streaming":false,"at":4000,"endedAt":5000},
            {"kind":"user","id":"u1","text":"Now write the note","at":6000},
            {"kind":"assistant","id":"a2","text":"Done.","thinking":"","streaming":false,"at":6100,"endedAt":7000},
            {"kind":"notice","id":"n-post","level":"info","text":"Compacted conversation","ambient":true,"at":9000}
        ],"pending":[]}"#;
    s.load_record(snapshot);
    s.session = Some(session::Session::recorded("http://127.0.0.1:9", "chat-notices", serde_json::from_str(snapshot).expect("the scene's chat is JSON")));
}

/// Calls the model is still writing: one with only its name yet, one whose path has come and whose text has not.
fn scene_chat_writing(s: &mut State, light: bool) {
    scene_chat_notices(s, light, false);
    let snapshot = r#"{
        "chatId":"chat-notices","sessionId":"fake:chat-notices","harnessId":"fake","status":"running","title":"Transcript rows",
        "workspace":{"id":"ws","path":"/workspace/demo","name":"demo"},"capabilities":{},
        "items":[
            {"kind":"user","id":"u1","text":"Fix the key and run the tests","at":1000},
            {"kind":"tool","id":"t1","name":"Read","category":"read","status":"done","args":"{\"file_path\":\"src/cache.ts\"}","paths":["src/cache.ts"],"summary":"src/cache.ts","output":"export const key = 42;","at":1100,"endedAt":1800},
            {"kind":"tool","id":"t2","name":"Write","category":"write","status":"running","args":"{\"file_path\":\"src/cache.ts\"}","paths":["src/cache.ts"],"summary":"src/cache.ts","at":1900},
            {"kind":"tool","id":"t3","name":"Bash","category":"command","status":"running","args":"","paths":[],"summary":"","at":2000}
        ],"pending":[]}"#;
    s.load_record(snapshot);
    s.session = Some(session::Session::recorded("http://127.0.0.1:9", "chat-notices", serde_json::from_str(snapshot).expect("the scene's chat is JSON")));
}

/// That chat with find open on a word its earlier conversation holds, and with the sheet open on it.
fn scene_find_earlier(s: &mut State, light: bool, open: bool) {
    scene_chat_earlier(s, light);
    let turns = s.agent_panel.take().map(|panel| panel.turns).unwrap_or_default();
    find_earlier::scene(s, turns, "cache", open);
}

/// That chat with the sheet its divider opens: the conversation from before the compaction.
fn scene_chat_earlier(s: &mut State, light: bool) {
    scene_chat_compacted(s, light);
    let items = serde_json::json!({"items":[
        {"kind":"user","id":"hu0","text":"Why does a restart replay stale cache entries?"},
        {"kind":"tool","id":"t:e1","name":"read","category":"read","status":"done","args":"{}","paths":["src/cache.ts"],"output":"export const key = 41;"},
        {"kind":"assistant","id":"ha1","text":"The cache key leaves out the deploy id, so `src/cache.ts:12` finds the old entries after a restart."},
        {"kind":"user","id":"hu2","text":"Fix it and run the tests"},
        {"kind":"assistant","id":"ha3","text":"I will put the deploy id into the key first."},
    ]});
    let mut panel = agent_transcript_ui::earlier_panel("chat-notices", 0.0);
    panel.loading = false;
    panel.turns = agent_transcript_ui::turns_of(&items, false, true);
    s.agent_panel = Some(panel);
}

/// The notices still (CHAT-01b): a preamble compaction divider, an extension's opened detail
/// beside its call, an error under the answer, an ambient notice after the turn; with `live`,
/// a chat compacting now, its live line at the thread's end.
fn scene_chat_notices(s: &mut State, light: bool, live: bool) {
    s.player.no_stream = true;
    let snapshot = if live {
        r#"{
        "chatId":"chat-compacting","sessionId":"fake:chat-compacting","harnessId":"fake","status":"compacting","title":"Transcript rows",
        "workspace":{"id":"ws","path":"/workspace/demo","name":"demo"},"capabilities":{},
        "items":[
            {"kind":"user","id":"u1","text":"Summarise the long thread","at":1000},
            {"kind":"tool","id":"t1","name":"read","category":"read","status":"done","args":"{}","paths":["src/cache.ts"],"output":"export const key = 42;","at":1200,"endedAt":1800},
            {"kind":"assistant","id":"a1","text":"The thread is long; compacting it now before I continue.","thinking":"","streaming":false,"at":1800,"endedAt":2400}
        ],"pending":[]}"#
    } else {
        r#"{
        "chatId":"chat-notices","sessionId":"fake:chat-notices","harnessId":"fake","status":"idle","title":"Transcript rows",
        "workspace":{"id":"ws","path":"/workspace/demo","name":"demo"},"capabilities":{},"modelOptions":[{"key":"sonnet-5","id":"sonnet-5","name":"Sonnet 5"}],
        "items":[
            {"kind":"notice","id":"n-pre","level":"info","text":"Earlier conversation was compacted","at":100},
            {"kind":"user","id":"u1","text":"Read the cache and recall what changed","at":1000},
            {"kind":"notice","id":"n-mem","level":"info","text":"Memory recalled","title":"Memory","detail":"The cache key changed in deploy-42: it now includes the deploy id, so a restart no longer replays stale entries.","at":1100},
            {"kind":"tool","id":"t1","name":"read","category":"read","status":"done","args":"{}","paths":["src/cache.ts"],"output":"export const key = 42;","at":1200,"endedAt":1800},
            {"kind":"notice","id":"n-auto","level":"info","text":"Compacted conversation automatically","at":1900},
            {"kind":"notice","id":"n-cap","level":"warning","text":"the context was capped at 200k tokens","at":1950},
            {"kind":"tool","id":"t2","name":"bash","category":"command","status":"done","args":"{\"command\":\"tail build.log\"}","paths":[],"summary":"tail build.log","output":"one\ntwo","at":1955,"endedAt":1960},
            {"kind":"notice","id":"n-job","level":"info","title":"Background task","text":"Background command \"Nix build of 30 chained test steps\" completed (exit code 0)","at":1965},
            {"kind":"notice","id":"n-job2","level":"info","title":"Background task","text":"Background command \"Lint\" failed with exit code 2","at":1966},
            {"kind":"notice","id":"n-err","level":"error","text":"the stream dropped once and reconnected","at":2000},
            {"kind":"assistant","id":"a1","text":"Read it.\n\nThe key now includes the deploy id.","thinking":"","streaming":false,"model":"sonnet-5","at":2100,"endedAt":2600},
            {"kind":"notice","id":"n-amb","level":"warning","text":"trust check skipped for this folder","ambient":true,"at":4000}
        ],"pending":[]}"#
    };
    s.load_record(snapshot);
    s.session = Some(session::Session::recorded("http://127.0.0.1:9", "chat-notices", serde_json::from_str(snapshot).unwrap_or_else(|_| serde_json::json!({}))));
    s.harnesses = vec![harness_fixture(true, "fake", "Fake")];
    for key in ["proc-process-u1-1", "notice-n-mem"] {
        s.open.insert(key.to_string());
    }
    if light {
        s.theme = theme::Theme::light();
    } else {
        s.theme = theme::Theme::dark();
    }
    s.kit = kit_for(&s.theme);
}

/// The process-fold still (CHAT-01b): one call as its own card beside a two-call fold's head,
/// a live fold wording its phase with its stack kept; then the waiting head, and a live fold
/// shut by hand onto its thought pill.
fn scene_chat_process(s: &mut State, light: bool, variant: u8) {
    s.player.no_stream = true;
    let tool = |id: &str, name: &str, category: &str, status: &str, at: u64, ended: Option<u64>, path: &str, output: &str| -> String {
        let ended = ended.map_or_else(String::new, |e| format!(",\"endedAt\":{e}"));
        format!(r#"{{"kind":"tool","id":"{id}","name":"{name}","category":"{category}","status":"{status}","args":"{{}}","paths":["{path}"],"summary":"{path}","toolKind":"{category}","truncated":false,"output":"{output}","at":{at}{ended}}}"#)
    };
    let items = match variant {
        1 => format!("{},{},{},{}",
            r#"{"kind":"user","id":"u1","text":"Read both files","at":1000}"#,
            tool("t1", "read", "read", "done", 1100, Some(1400), "a.ts", "alpha"),
            tool("t2", "read", "read", "done", 1500, Some(1800), "b.ts", "beta"),
            r#"{"kind":"request","id":"r1","at":1900,"request":{"id":"r1","kind":"confirm","title":"Allow reading the cache","message":"The agent wants to read src/cache.ts."}}"#),
        2 => format!("{},{},{},{}",
            r#"{"kind":"user","id":"u1","text":"Read both files","at":1000}"#,
            tool("t1", "read", "read", "done", 1100, Some(1400), "a.ts", "alpha"),
            tool("t2", "read", "read", "done", 1500, Some(1800), "b.ts", "beta"),
            r#"{"kind":"assistant","id":"a1","text":"","thinking":"Considering the cache key. It changed in deploy-42, so a restart must not replay stale entries.","streaming":true,"at":1900}"#),
        _ => format!("{},{},{},{},{},{},{},{},{}",
            r#"{"kind":"user","id":"u1","text":"Read the cache","at":1000}"#,
            tool("t1", "read", "read", "done", 1100, Some(1400), "src/cache.ts", "export const key = 42;"),
            r#"{"kind":"assistant","id":"a1","text":"One file read.","thinking":"","streaming":false,"at":1500,"endedAt":1800}"#,
            r#"{"kind":"user","id":"u2","text":"And the other two?","at":10000}"#,
            tool("t2", "read", "read", "done", 10100, Some(10400), "src/net.ts", "export function bind() {}"),
            tool("t3", "bash", "command", "done", 10500, Some(10900), "", "ok"),
            r#"{"kind":"assistant","id":"a2","text":"Both read.","thinking":"","streaming":false,"at":11000,"endedAt":11400}"#,
            r#"{"kind":"user","id":"u3","text":"Now the network file","at":20000}"#,
            tool("t4", "read", "read", "running", 20100, None, "src/net.ts", ""),),
    };
    let snapshot = format!(r#"{{
        "chatId":"chat-process","sessionId":"fake:chat-process","harnessId":"fake","status":"running","title":"Transcript rows",
        "workspace":{{"id":"ws","path":"/workspace/demo","name":"demo"}},"capabilities":{{}},
        "items":[{items}],"pending":[]}}"#);
    s.load_record(&snapshot);
    s.session = Some(session::Session::recorded("http://127.0.0.1:9", "chat-process", serde_json::from_str(&snapshot).unwrap_or_else(|_| serde_json::json!({}))));
    s.harnesses = vec![harness_fixture(true, "fake", "Fake")];
    if variant == 2 {
        // The reader shut the live fold: its `-shut` marker stands in for that click.
        s.open.insert("proc-process-u1-0-shut".to_string());
    }
    if light {
        s.theme = theme::Theme::light();
    } else {
        s.theme = theme::Theme::dark();
    }
    s.kit = kit_for(&s.theme);
}

fn scene_markdown_answer(s: &mut State, light: bool, answer: &str) {
    s.player.no_stream = true;
    s.prefs = prefs::Prefs::memory();
    let snapshot = serde_json::json!({
        "chatId": "markdown-fixture", "harnessId": "fake", "status": "idle", "title": "Markdown edge cases",
        "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"},
        "items": [
            {"kind": "user", "id": "u1", "text": "Render these Markdown edge cases", "at": 1765000000000_i64},
            {"kind": "assistant", "id": "a1", "text": answer, "streaming": false}
        ],
        "pending": [], "capabilities": {}
    });
    s.load_record(&snapshot.to_string());
    s.session = Some(session::Session::recorded("http://127.0.0.1:9", "markdown-fixture", snapshot));
    s.set_scheme(light);
}

fn scene_markdown(s: &mut State, light: bool) {
    scene_markdown_answer(s, light, SCENE_MARKDOWN_ANSWER);
    s.scene_into = Some(("transcript".into(), "ans-u1".into()));
}

const SCENE_MARKDOWN_HEADINGS: &str = "\
# Heading One

## Markdown edge cases

### Heading Three

#### Heading Four

Prose shows a lone tilde as written: growth of ~5% to ~10%, while ~~this part is gone~~ strikes. Raw HTML reads as its text: <script>alert(1)</script> and <the thought>. Inline `code span` sits in prose.

A [safe link](https://example.com/docs) opens; [blocked](javascript:alert(1)) stays plain; [mail](mailto:help@example.com) opens the mail app.

> A blockquote with **bold** and `inline code` inside it.

---

- Bullet item one
- Bullet item two with nested child
  - Nested bullet item";

const SCENE_MARKDOWN_RICH_TOP: &str = "\
# Heading One

## Markdown edge cases

### Heading Three

#### Heading Four

Prose shows a lone tilde as written: growth of ~5% to ~10%, while ~~this part is gone~~ strikes. Raw HTML reads as its text: <script>alert(1)</script> and <the thought>. Inline `code span` sits in prose.

A [safe link](https://example.com/docs) opens; [blocked](javascript:alert(1)) stays plain; [mail](mailto:help@example.com) opens the mail app.

> A blockquote with **bold** and `inline code` inside it.

---

- Bullet item one
- Bullet item two with longer text to check wrapping and line height
  - Nested bullet item

1. First ordered item
2. Second ordered item

- [x] Done task
- [ ] Open task

Remote image placeholder: ![architecture diagram](https://example.com/arch.png)";

const SCENE_MARKDOWN_RICH_BOTTOM: &str = "\
| Step | Cost | Where | Note |
| --- | --- | --- | --- |
| read the **two** booleans | `0.02 ms` | every frame | fast path |
| arm the settle timer | 600 ms | after a scroll | debounced |
| restore the blur layer | 1 frame | no spring | [docs](https://example.com) |
| wide cell verification row | 1234 ms | inside overflow container | check horizontal scrolling behaviour |

```typescript
const v1 = 1;
const v2 = 2;
const v3 = 3;
const v4 = 4;
const v5 = 5;
const v6 = 6;
const longLine = \"this line is deliberately long so the code block scrolls sideways instead of truncating its text\";
const v8 = 8;
```

```
plain one without a language header
plain two
```

```bash
printf 'code block proof'
```";

const SCENE_MARKDOWN_TABLE: &str = "\
| Step | Cost | Where | Note |
| --- | --- | --- | --- |
| read the **two** booleans | `0.02 ms` | every frame | fast path |
| arm the settle timer | 600 ms | after a scroll | debounced |
| restore the blur layer | 1 frame | no spring | [docs](https://example.com) |
| wide cell verification row | 1234 ms | inside overflow container | check horizontal scrolling behaviour |";

const SCENE_IMAGE_SINGLE: &str = r#"{
  "chatId": "chat-image-single", "harnessId": "fake", "status": "idle", "title": "Single picture",
  "items": [
    {"kind":"user","id":"u1","text":"single screenshot","at":1766000000000.0,
     "images":[{"id":"pic-a","mimeType":"image/png"}]},
    {"kind":"assistant","id":"a1","text":"Looks clean.","thinking":"","streaming":false,"at":1766000002000.0,"endedAt":1766000003000.0}
  ],
  "pending": [], "config": {}, "capabilities": {}, "workspace": {"id":"ws","path":"/home/drishal/awui","name":"awui"}
}"#;

fn scene_image_single(s: &mut State, light: bool) {
    s.set_scheme(light);
    s.load_record(SCENE_IMAGE_SINGLE);
    s.messages.clear();
    s.player.no_stream = true;
    s.images.admit(&image_store::key("pic-a"), scene_picture(640, 400, 0));
}

const SCENE_MARKDOWN_CODE: &str = "\
```typescript
const v1 = 1;
const v2 = 2;
const v3 = 3;
const v4 = 4;
const v5 = 5;
const v6 = 6;
const longLine = \"this line is deliberately long so the code block scrolls sideways instead of truncating its text\";
const v8 = 8;
```";

const SCENE_MARKDOWN_MERMAID: &str = "\
```mermaid
flowchart LR
  A[Prompt] --> B{Needs you?}
  B -->|yes| C[Approve]
  B -->|no| D[Continue]
```";

fn scene_markdown_code(s: &mut State, light: bool, wrapped: bool) {
    scene_markdown_answer(s, light, SCENE_MARKDOWN_CODE);
    if wrapped { s.prefs.set_flag("codeWrap", true); }
}

fn scene_markdown_mermaid(s: &mut State, light: bool) {
    scene_markdown_answer(s, light, SCENE_MARKDOWN_MERMAID);
}

/// CHAT-06a stills: a running test command (meter, cursor) and a failed run (FAIL/× ink), each in both themes.
fn scene_command(s: &mut State, running: bool, light: bool) {
    s.theme = if light { theme::Theme::light() } else { theme::Theme::dark() };
    s.kit = kit_for(&s.theme);
    s.open.insert("proc-p1".to_string());
    let set_output = |turns: &mut Vec<crate::model::Turn>, call_id: &str, output: &str| {
        for turn in turns {
            if let Some(process) = &mut turn.process {
                for step in &mut process.steps {
                    if let crate::model::Step::Tool(call) = step {
                        if call.id == call_id {
                            call.output = output.to_string();
                        }
                    }
                }
            }
        }
    };
    if running {
        s.load_fixture("running");
        s.turns.retain(|turn| turn.id == "turn-running");
        s.open.insert("call-t3".to_string());
        s.scene_into = Some(("transcript".into(), "test-meter-now".into()));
        set_output(&mut s.turns, "t3", "Running 12 tests using 2 workers\n[3/12] [p] › a.spec.ts › pays (1.2s)\n × 4 [p] › a.spec.ts › breaks\n");
    } else {
        s.load_fixture("failed");
        s.open.insert("call-t2".to_string());
        s.scene_into = Some(("transcript".into(), "call-t2".into()));
        set_output(&mut s.turns, "t2", " FAIL tests/tool-diff.test.ts > adds numbers\n × flaky thing\n      Tests  2 failed | 3 passed (5)\n");
    }
    s.ledger.merge(&mut s.turns_drawn, &s.turns.clone());
}

/// CHAT-06a stills from the recorded showcase chat: its command with the timeout chip
/// (`command-record`), or its read and web fetch with their heads (`tools-record`).
fn scene_record_tools(s: &mut State, light: bool, command: bool) {
    scene_record_tools_want(s, light, command, false)
}

fn scene_record_tools_want(s: &mut State, light: bool, command: bool, web_only: bool) {
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
    s.theme = if light { theme::Theme::light() } else { theme::Theme::dark() };
    s.kit = kit_for(&s.theme);
    let mut into = None;
    for turn in &s.turns {
        if let Some(process) = &turn.process {
            for step in &process.steps {
                if let crate::model::Step::Tool(call) = step {
                    let want = if command { call.id == "show-3" } else if web_only { call.id == "show-6" } else { matches!(call.id.as_str(), "show-5" | "show-6") };
                    if want {
                        s.open.insert(format!("proc-{}", process.id));
                        s.open.insert(format!("call-{}", call.id));
                        into = Some(format!("call-{}", call.id));
                    }
                }
            }
        }
    }
    if let Some(key) = into {
        s.scene_into = Some(("transcript".into(), key));
    }
}

/// CHAT-06b stills: the recorded showcase edit (`show-1`: syntax colours, word
/// marks, a gap row, numbered gutters) opened on its own call.
fn scene_record_edit(s: &mut State, light: bool) {
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
    s.theme = if light { theme::Theme::light() } else { theme::Theme::dark() };
    s.kit = kit_for(&s.theme);
    for turn in &s.turns {
        if let Some(process) = &turn.process {
            if process.steps.iter().any(|step| matches!(step, crate::model::Step::Tool(call) if call.id == "show-1")) {
                s.open.insert(format!("proc-{}", process.id));
                s.open.insert("call-show-1".to_string());
                s.scene_into = Some(("transcript".into(), "call-show-1".into()));
            }
        }
    }
}

/// CHAT-06c stills: the recorded codemode script (`fake-codemode-1`: four inner
/// calls, a 13-line source behind its fold, console and two returned values).
fn scene_script_record(s: &mut State, light: bool) {
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/codemode.json")));
    s.theme = if light { theme::Theme::light() } else { theme::Theme::dark() };
    s.kit = kit_for(&s.theme);
    for turn in &s.turns {
        if let Some(process) = &turn.process {
            if process.steps.iter().any(|step| matches!(step, crate::model::Step::Tool(call) if call.id == "fake-codemode-1")) {
                s.open.insert(format!("proc-{}", process.id));
                s.open.insert("call-fake-codemode-1".to_string());
                s.scene_into = Some(("transcript".into(), "call-fake-codemode-1".into()));
            }
        }
    }
}

/// omp's three recorded eval cells: a titled commit draft with a shown value, `commit.show()`'s hunks, and a failed
/// Python cell. `call` is the one the picture is of.
fn scene_eval_cells(s: &mut State, light: bool, call: &str) {
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/evalcells.json")));
    s.theme = if light { theme::Theme::light() } else { theme::Theme::dark() };
    s.kit = kit_for(&s.theme);
    let ids: Vec<String> = s.turns.iter().filter_map(|turn| turn.process.as_ref()).map(|process| format!("proc-{}", process.id)).collect();
    s.open.extend(ids);
    s.open.insert(format!("call-{call}"));
    s.scene_into = Some(("transcript".into(), format!("call-{call}")));
}

/// Two commands running at once beside one that has settled: the stopwatch by the timeout in an opened body, and no time on the
/// row of a shut one.
fn scene_stopwatch(s: &mut State, light: bool) {
    let now = wall_ms();
    let call = |id: &str, args: serde_json::Value, status: &str, began: f64, took: Option<f64>, output: &str| {
        let mut item = serde_json::json!({"id":id,"kind":"tool","name":"Bash","category":"command","toolKind":"command","status":status,
            "args":args.to_string(),"paths":[],"output":output,"summary":args["command"],"truncated":false,"at":now - began});
        if let Some(took) = took { item["endedAt"] = serde_json::json!(now - began + took); }
        item
    };
    let record = serde_json::json!({
        "items": [
            {"id":"u-watch","kind":"user","text":"run every suite","at":now - 90_000.0},
            call("watch-1", serde_json::json!({"command":"npm run typecheck","timeout":120000}), "done", 88_000.0, Some(4_200.0), "clean\n"),
            call("watch-2", serde_json::json!({"command":"npm run test:e2e:fast","description":"Run the browser suite","timeout":560000}), "running", 72_000.0, None, ""),
            call("watch-3", serde_json::json!({"command":"cargo test -p awui-view"}), "running", 9_000.0, None, "")
        ], "title":"stopwatch","status":"running","pending":[]
    }).to_string();
    s.load_record(&record);
    s.theme = if light { theme::Theme::light() } else { theme::Theme::dark() };
    s.kit = kit_for(&s.theme);
    let ids: Vec<String> = s.turns.iter().filter_map(|turn| turn.process.as_ref()).map(|process| format!("proc-{}", process.id)).collect();
    s.open.extend(ids);
    s.open.extend(["call-watch-1".to_string(), "call-watch-2".to_string()]);
}

/// Codex 0.178's code mode feeds the same normalized script card, with its own text only.
fn scene_codex_exec(s: &mut State, light: bool) {
    let record = serde_json::json!({
        "items": [
            {"id":"u-exec","kind":"user","text":"check the branch"},
            {"id":"exec-1","kind":"tool","name":"exec","category":"command","toolKind":"script","status":"done","exitCode":0,
             "args":"text(await tools.exec_command({cmd:`git status -sb`}))\n","paths":[],"output":"* rust...origin/rust\n","summary":"git status -sb","truncated":false,
             "script":{"calls":[{"id":"exec:1","name":"exec_command","category":"command","args":"{\"cmd\":\"git status -sb\"}","summary":"git status -sb","paths":[],"status":"done","durationMs":5700}]}},
            {"id":"a-exec","kind":"assistant","text":"Checked."}
        ], "title":"codex script","status":"idle","pending":[]
    }).to_string();
    s.load_record(&record);
    s.theme = if light { theme::Theme::light() } else { theme::Theme::dark() };
    s.kit = kit_for(&s.theme);
    for turn in &s.turns {
        if let Some(process) = &turn.process {
            s.open.insert(format!("proc-{}", process.id));
            s.open.insert("call-exec-1".into());
            s.scene_into = Some(("transcript".into(), "call-exec-1".into()));
        }
    }
}

/// CHAT-06c stills: a generated script past every fold — twelve inner calls
/// (eight shown), five dropped, an incomplete record, and the diff its edits
/// made on the shared renderer.
fn scene_script_many(s: &mut State, light: bool) {
    use serde_json::json;
    let calls: Vec<_> = (1..=12).map(|n| json!({
        "id": format!("script-1/{n}"), "name": "read", "category": "read",
        "args": format!("{{\"path\":\"src/file{n}.ts\"}}"), "summary": format!("src/file{n}.ts"),
        "paths": [format!("src/file{n}.ts")], "status": "done", "durationMs": 4,
    })).collect();
    let record = json!({
        "items": [
            {"id": "u-script", "kind": "user", "text": "run a script"},
            {"id": "script-1", "kind": "tool", "name": "codemode", "category": "other", "toolKind": "script", "status": "done",
             "args": "{\"code\":\"const a = await tools.read({ path: \\\"src/a.ts\\\" });\\nreturn a;\"}", "paths": [], "output": "<console_output>\nhello from the script\n</console_output>\ndone", "summary": "", "truncated": false,
             "script": {"calls": calls, "dropped": 5, "incomplete": true},
             "diff": {"added": 1, "removed": 1, "lines": [
                 {"kind": "hunk", "text": "src/a.ts"},
                 {"kind": "del", "line": 3, "text": "const mode = \"old\";"},
                 {"kind": "add", "line": 3, "text": "const mode = \"new\";"},
             ]}},
            {"id": "a-script", "kind": "assistant", "text": "Done."}
        ],
        "title": "script many", "status": "idle", "pending": []
    });
    s.load_record(&record.to_string());
    s.theme = if light { theme::Theme::light() } else { theme::Theme::dark() };
    s.kit = kit_for(&s.theme);
    for turn in &s.turns {
        if let Some(process) = &turn.process {
            if process.steps.iter().any(|step| matches!(step, crate::model::Step::Tool(call) if call.id == "script-1")) {
                s.open.insert(format!("proc-{}", process.id));
                s.open.insert("call-script-1".to_string());
                s.scene_into = Some(("transcript".into(), "call-script-1".into()));
            }
        }
    }
}

/// CHAT-06c stills: the recorded showcase turn in one tool skin, its fold open
/// on the edit call — the same state in Cards, Lines and Zen for comparison.
fn scene_skin_showcase(s: &mut State, light: bool, style: awui_client::ToolStyle) {
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
    s.theme = if light { theme::Theme::light() } else { theme::Theme::dark() };
    s.kit = kit_for(&s.theme);
    s.appearance.tool_style = Some(style);
    for turn in &s.turns {
        if let Some(process) = &turn.process {
            if process.steps.iter().any(|step| matches!(step, crate::model::Step::Tool(call) if call.id == "show-1")) {
                s.open.insert(format!("proc-{}", process.id));
                s.open.insert("call-show-1".to_string());
                s.scene_into = Some(("transcript".into(), "call-show-1".into()));
            }
        }
    }
}

/// CHAT-06c stills: a live run in the zen skin — the running call's rail
/// segment lit beside its row, the head's clock still breathing.
fn scene_skin_zen_running(s: &mut State, light: bool) {
    s.turns = vec![crate::fixture::running()];
    s.ledger.merge(&mut s.turns_drawn, &s.turns.clone());
    s.theme = if light { theme::Theme::light() } else { theme::Theme::dark() };
    s.kit = kit_for(&s.theme);
    s.appearance.tool_style = Some(awui_client::ToolStyle::Zen);
    s.open.insert("proc-p1".to_string());
    s.scene_into = Some(("transcript".into(), "call-t3".into()));
}

/// CHAT-06b stills: a generated multi-file edit past the 400-line fold — an
/// absolute hunk path under the workspace, word-marked pairs, syntax colours,
/// one very long unbroken line, then a second file after a gap row.
fn scene_edit_large(s: &mut State, light: bool, expanded: bool) {
    use serde_json::json;
    let mut lines = vec![
        json!({"kind": "hunk", "text": "/home/example/project/src/big.ts"}),
        json!({"kind": "ctx", "line": 98, "text": "import { listen } from \"./net\";"}),
        json!({"kind": "del", "line": 99, "text": "const label = buildLabel(user, options);"}),
        json!({"kind": "add", "line": 99, "text": "const label = buildLabel(user, options, locale);"}),
        json!({"kind": "add", "line": 100, "text": format!("const digest = \"{}\";", "x".repeat(140))}),
    ];
    for n in 0..430u32 {
        lines.push(json!({"kind": "ctx", "line": 101 + n, "text": format!("export const value{n} = {n};") }));
    }
    lines.push(json!({"kind": "gap", "text": ""}));
    lines.push(json!({"kind": "hunk", "text": "crates/awui-rune/src/theme.rs"}));
    lines.push(json!({"kind": "del", "line": 7, "text": "pub fn code_bg(theme: Theme) -> Color {"}));
    lines.push(json!({"kind": "add", "line": 7, "text": "pub fn code_bg(theme: &Theme) -> Color {"}));
    let record = json!({
        "items": [
            {"id": "u-big", "kind": "user", "text": "big edit"},
            {"id": "big-1", "kind": "tool", "name": "edit", "category": "edit", "status": "done", "args": "{}", "paths": ["/home/example/project/src/big.ts"], "output": "Edited src/big.ts", "summary": "", "truncated": false, "diff": {"added": 433, "removed": 2, "lines": lines}},
            {"id": "a-big", "kind": "assistant", "text": "Done."}
        ],
        "title": "big edit", "status": "idle", "pending": []
    });
    s.load_record(&record.to_string());
    s.workspace_path = "/home/example/project".to_string();
    s.theme = if light { theme::Theme::light() } else { theme::Theme::dark() };
    s.kit = kit_for(&s.theme);
    if expanded {
        s.open.insert("diff-big-1".to_string());
    }
    for turn in &s.turns {
        if let Some(process) = &turn.process {
            if process.steps.iter().any(|step| matches!(step, crate::model::Step::Tool(call) if call.id == "big-1")) {
                s.open.insert(format!("proc-{}", process.id));
                s.open.insert("call-big-1".to_string());
                s.scene_into = Some(("transcript".into(), "call-big-1".into()));
            }
        }
    }
}

/// CHAT-06b stills: the recorded showcase todo call (`show-7`, two done ops) opened on its own.
fn scene_record_todo(s: &mut State, light: bool) {
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
    s.theme = if light { theme::Theme::light() } else { theme::Theme::dark() };
    s.kit = kit_for(&s.theme);
    for turn in &s.turns {
        if let Some(process) = &turn.process {
            if process.steps.iter().any(|step| matches!(step, crate::model::Step::Tool(call) if call.id == "show-7")) {
                s.open.insert(format!("proc-{}", process.id));
                s.open.insert("call-show-7".to_string());
                s.scene_into = Some(("transcript".into(), "call-show-7".into()));
            }
        }
    }
}

/// CHAT-06b stills: a generated todo call with phases and every status — pending
/// work under two phase headers, then done, active and cancelled operations.
fn scene_todo_phases(s: &mut State, light: bool) {
    use serde_json::json;
    let args = json!({"ops": [
        {"op": "list", "list": [{"phase": "Design", "items": ["Sketch the diff layout", "Pick the gutter width"]}, {"phase": "Build", "items": ["Draw the rows", "Wire the fold"]}]},
        {"op": "done", "task": "Ship the diff view"},
        {"op": "start", "task": "Polish the spacing"},
        {"op": "drop", "task": "The old idea"}
    ]}).to_string();
    let record = json!({
        "items": [
            {"id": "u-todo", "kind": "user", "text": "plan the work"},
            {"id": "todo-1", "kind": "tool", "name": "todo_write", "category": "other", "toolKind": "todo", "status": "done", "args": args, "output": "Updated", "summary": "", "truncated": false, "paths": []},
            {"id": "a-todo", "kind": "assistant", "text": "Planned."}
        ],
        "title": "todo phases", "status": "idle", "pending": []
    });
    s.load_record(&record.to_string());
    s.theme = if light { theme::Theme::light() } else { theme::Theme::dark() };
    s.kit = kit_for(&s.theme);
    for turn in &s.turns {
        if let Some(process) = &turn.process {
            if process.steps.iter().any(|step| matches!(step, crate::model::Step::Tool(call) if call.id == "todo-1")) {
                s.open.insert(format!("proc-{}", process.id));
                s.open.insert("call-todo-1".to_string());
                s.scene_into = Some(("transcript".into(), "call-todo-1".into()));
            }
        }
    }
}

/// CHAT-06b stills: a generated proposed plan whose Markdown keeps its heading,
/// prose with bold and code, nested list items, a fenced block and a link.
fn scene_plan_record(s: &mut State, light: bool) {
    use serde_json::json;
    let plan = "## Ship the diff\n\nSplit `diff_ui.rs` into **small pieces** first, then wire the fold.\n\n- read the web numbers\n- draw the rows\n  - tint every row\n  - mark the changed words\n\n```ts\nconst folded = lines.length > 400;\n```\n\nSee [the docs](https://example.com/docs) last.";
    let record = json!({
        "items": [
            {"id": "u-plan", "kind": "user", "text": "plan the diff"},
            {"id": "plan-1", "kind": "tool", "name": "ExitPlanMode", "category": "other", "toolKind": "plan", "status": "done", "args": "{}", "output": "", "summary": "", "truncated": false, "paths": [], "plan": plan},
            {"id": "a-plan", "kind": "assistant", "text": "Here is the plan."}
        ],
        "title": "plan markdown", "status": "idle", "pending": []
    });
    s.load_record(&record.to_string());
    s.theme = if light { theme::Theme::light() } else { theme::Theme::dark() };
    s.kit = kit_for(&s.theme);
}

fn scene_classic_harness(s: &mut State) {
    s.sidebar_pref = Some(true);
    s.player.no_stream = true;
    s.harnesses = vec![harness_fixture(true, "fake", "Fake"), harness_fixture(true, "fake-b", "Fake B")];
    s.nav.harness = "fake-b".into();
    // New chats start with the selected agent: the start surface follows the same choice the menu made.
    s.start.harness = "fake-b".into();
    s.start.harnesses = s.harnesses.clone();
    s.nav.quick = Some(awui_view::sidebar_filter::QuickFilter::Needs);
    s.nav.harness_menu = true;
    *s.sessions = inbox::demo_overview(&crate::feed::inbox(8), wall_ms());
    for session in &mut s.sessions.sessions { session.harness_id = "fake-b".into(); session.inbox = Some(true); }
    s.apply_listing(&s.sessions.clone());
}
fn scene_restore(s: &mut State) {
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
    s.timeline.restore.turn = Some(2);
    s.timeline.restore.preview = Some(sample_files());
}
/// A recorded chat with a workspace, so the header draws its default icon row beside the web's.
fn scene_header_order(s: &mut State) {
    s.prefs = prefs::Prefs::memory();
    let showcase = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json"));
    s.load_record(showcase);
    let mut record: serde_json::Value = serde_json::from_str(showcase).expect("recorded header scene");
    record["workspace"] = serde_json::json!({"id": "ws", "name": "awui", "path": "/home/drishal/awui"});
    s.session = Some(session::Session::recorded("http://127.0.0.1:9", "header-order", record));
    s.tabs = vec!["Review the header tools".into()];
    s.active_tab = 0;
    s.sidebar_pref = Some(true);
    s.player.no_stream = true;
}
/// The same chat with terminal moved before document in the stored order.
fn scene_header_order_stored(s: &mut State) {
    scene_header_order(s);
    s.prefs.set_value("headerOrder", serde_json::json!(["terminal", "document", "github", "context", "split", "commands", "menu"]));
}
/// The same chat in a phone-width window with the drawer closed, so the narrow header is the subject.
fn scene_header_order_phone(s: &mut State) {
    scene_header_order(s);
    s.tabs = vec!["Tabs".into()];
    s.sidebar_pref = Some(false);
}
/// A chat whose header carries every identity fact (`header_ui`): a bot thread with memory, a
/// delegating parent, the agent's own blocked line, three devices, and a compaction in flight.
fn scene_header_identity(s: &mut State) {
    scene_header_order(s);
    if let Some(session) = s.session.as_mut() {
        session.value["status"] = serde_json::json!("compacting");
        session.value["viewers"] = serde_json::json!(3);
        session.value["lineage"] = serde_json::json!({"kind": "delegate", "taskId": "t1", "parentChatId": "parent-1", "parentTitle": "Fix the queue", "depth": 1});
    }
    s.tabs = vec!["Header identity, compaction in flight".into()];
    // Closed, so the same scene at a phone width draws the chat (and its second header line),
    // not the drawer over it.
    s.sidebar_pref = Some(false);
    s.appearance.show_status_bar = true;
    s.appearance.server_version = "0.0.3".into();
    let mut detail = awui_view::session_groups::ProjectSession::default();
    detail.bot = Some("atlas".into());
    detail.agent_status = Some(awui_view::session_groups::AgentStatusLine { state: awui_view::session_groups::AgentStatusState::Blocked, comment: "waiting on CI".into(), at: 1 });
    s.rows = vec![crate::feed::Row {
        title: "Header identity".into(),
        subtitle: String::new(),
        time: String::new(),
        state: crate::feed::RowState::Idle,
        harness: "fake".into(),
        id: "fake:header-id".into(),
        live_chat: Some("header-order".into()),
        workspace: "ws".into(),
        harness_id: "fake".into(),
        handover: false,
        computer: None,
        detail: Some(detail),
    }];
    s.team.bots = Some(vec![awui_view::session_groups::BotProfile {
        id: "atlas".into(),
        name: "Atlas".into(),
        accent: Some("ok".into()),
        memory_enabled: Some(true),
        memory_bytes: Some(2048),
        ..Default::default()
    }]);
}
fn scene_handover(s: &mut State) {
    s.handover.pick = Some(awui_view::session_groups::ProjectSession { title: "Recorded terminal handover".into(), id: "fake/session".into(), ..Default::default() });
    s.handover.command = Some("pi --session '/workspace/project/session.jsonl'".into());
    s.handover.held = true;
}
/// The stills' base16 scheme (Base16 Ocean), the same palette the other base16 scenes use.
fn base16_ocean(s: &mut State) {
    s.theme = theme::Theme::dark().with_server(&awui_client::ServerTheme {
        source:"library".into(), name:Some("Base16 Ocean".into()), polarity:Some("dark".into()),
        vars:[("bg","#2b303b"),("surface","#343d46"),("surface-2","#4f5b66"),("text","#eff1f5"),("text-2","#c0c5ce"),("muted-text","#a7adba"),("accent","#8fa1b3"),("accent-fg","#0f1115"),("warn","#ebcb8b"),("danger","#bf616a"),("ok","#a3be8c"),("info","#96b5b4"),("thinking","#b48ead"),("orange","#d08770")].into_iter().map(|(k,v)|(format!("--{k}"),v.into())).collect(),
    });
    s.kit = kit_for(&s.theme);
}

/// One session in each unified category, for stills with every fold and base16 scheme.
fn scene_unified(s: &mut State, _which: &str, done_open: bool, snoozed_open: bool) {
    // A named still never inherits or saves this device's real sidebar state.
    s.prefs = prefs::Prefs::memory();
        s.sessions.sessions = (0..6).map(|i| awui_view::session_groups::ProjectSession {
            id: format!("visual-{i}"), harness_id: "fake".into(), workspace_id: if i % 2 == 0 { "alpha".into() } else { "beta".into() },
            title: ["Review the sidebar", "Approve the parser fix", "Run the sidebar tests", "Document the release", "Read the notes", "Snooze the follow-up"][i].into(),
            inbox: Some(true), snoozed_until: (i == 5).then(|| (crate::wall_ms() + 86_400_000.0) as i64), settled: matches!(i, 3).then_some(true),
            asking: matches!(i, 1).then_some(true), status: matches!(i, 2).then_some(awui_client::ChatStatus::Running),
            updated_at: Some("2026-12-13T12:00:00Z".into()), ..Default::default()
        }).collect();
        s.harnesses = vec![harness_fixture(true, "fake", "Fake"), harness_fixture(true, "awui", "Awui")];
        s.tab_lifecycle = Default::default();
        s.tab_rows.clear();
        s.apply_listing(&s.sessions.clone());
        s.prefs.set_flag("unifiedNavigation", true);
        s.sidebar_pref = Some(true);
        s.session = None;
        s.opening = None;
        unified_sidebar::refresh_places(s, 0.0);
        s.prefs.set_flag("inboxDoneOpen", done_open);
        s.prefs.set_flag("inboxSnoozedOpen", snoozed_open);
}
/// The first row the sidebar actually draws: the row menu anchors to its drawn ⋯ button, so a scene
/// that names an undrawn row (off the Recent page) captures no menu at all.
fn first_drawn_row(s: &State) -> usize {
    session_nav::items(s).iter().find_map(|item| match item { session_nav::ListItem::Session(index) => Some(*index), _ => None }).unwrap_or(0)
}

/// Three projects in the bot editor's "Offered in", the first ticked and one of the agent's ids for a project no longer open.
fn scene_agent_projects(s: &mut State) {
    let ws = |id: &str, name: &str| awui_client::Workspace { id: id.into(), path: format!("/home/u/{name}"), name: name.into(), direnv: None };
    s.sessions.workspaces = vec![ws("w-awui", "awui"), ws("w-notes", "notes"), ws("w-site", "site")];
    s.team.editor.projects = vec!["w-awui".into(), "w-gone".into()];
}

fn scene_session_nav(s: &mut State, scene: &str) {
    s.load_fixture("showcase");
    *s.sessions = inbox::demo_overview(&crate::feed::inbox(300), wall_ms());
    s.apply_listing(&s.sessions.clone());
    s.sidebar_pref = Some(true);
    s.player.no_stream = true;
    let first = s.rows.first().cloned().map(|row| row.id).unwrap_or_else(|| "demo-0".into());
    let last = s.sessions.sessions.get(1).map(|session| session.id.clone()).unwrap_or_else(|| "demo-1".into());
    match scene {
        "browse" => {
            browse_ui::open(s);
            s.nav.text = TextEdit::new("sidebar");
            s.nav.mode = session_nav::SearchMode::Messages;
            session_nav::edit(s);
            s.nav.sent_seq = s.nav.seq;
            s.nav.results = s.sessions.sessions.iter().take(3).cloned().collect();
            s.nav.hits = s.nav.results.iter().enumerate().map(|(index, session)| awui_api::ChatSearchResult { session: serde_json::to_value(session).unwrap_or(serde_json::Value::Null), hits: if index == 0 { vec![awui_api::ChatSearchHit { kind: "answer".into(), turn: Some(1), snippet: "The stale result was rejected and this answer opened the right session.".into(), ranges: vec![] }] } else { vec![] }, more: 0, content_available: None }).collect();
            s.nav.answered_seq = s.nav.seq;
            s.nav.busy = false;
        }
        "browse-search" | "project-focus" | "filter-focus" => {
            s.nav.view = awui_view::sidebar_view::SidebarView::Projects;
            s.nav.project_focus = s.sessions.workspaces.first().map(|workspace| workspace.id.clone());
            if scene == "project-focus" { project_search_ui::open(s); s.nav.text = TextEdit::new("session_nav"); s.nav.matches = vec![awui_api::ProjectSearchMatch { path: "crates/awui-rune/src/sidebar_ui.rs".into(), line: 38, text: "Let the current project keep its focus".into() }]; }
            if scene == "filter-focus" { s.nav.filters_open = true; }
        }
        "sidebar-filters" => { s.nav.filters_open = true; s.nav.quick = Some(awui_view::sidebar_filter::QuickFilter::Running); session_nav::rebuild(s); }
        "sidebar-projects" => s.nav.view = awui_view::sidebar_view::SidebarView::Projects,
        "sidebar-compact" | "sidebar-compact-folded" => {
            s.appearance.sidebar_style = Some(awui_client::SidebarStyle::Compact);
            if scene == "sidebar-compact-folded" {
                let day = session_nav::items(s).into_iter().find_map(|item| match item { session_nav::ListItem::RecentDivider { key, .. } => Some(key), _ => None });
                if let Some(key) = day { session_nav::toggle_day(s, &key); }
            }
        }
        "row-actions" => s.nav.row_menu = Some(first_drawn_row(s)),
        "row-actions-bottom" => {
            let drawn = session_nav::items(s).iter().filter_map(|item| match item { session_nav::ListItem::Session(index) => Some(*index), _ => None }).nth(7).unwrap_or_else(|| first_drawn_row(s));
            s.nav.row_menu = Some(drawn);
        }
        "row-actions-snooze" => { let drawn = first_drawn_row(s); s.nav.row_menu = Some(drawn); s.nav.snooze_open_for = s.rows.get(drawn).map(|row| row.id.clone()); s.nav.snooze_reset = Some((wall_ms() + 7_200_000.0) as i64); },
        "snooze-until" => { s.nav.row_menu = Some(first_drawn_row(s)); session_nav::open_snooze_until(s, &first); },
        "row-snoozed" => { s.nav.view = awui_view::sidebar_view::SidebarView::Recent; s.nav.quick = Some(awui_view::sidebar_filter::QuickFilter::Today); if let Some(session) = s.sessions.sessions.iter_mut().find(|session| session.id == last) { session.snoozed_until = Some((wall_ms() + 86_400_000.0) as i64); } s.folded[5] = false; session_nav::rebuild(s); },
        "row-selection" => { s.nav.selecting = true; s.nav.selection.insert(first); s.nav.selection.insert(last); },
        "row-hover" => {
            s.nav.hover = Some(0);
            let key = awui_view::session_preview::preview_key(&s.sessions.sessions.first().map(|session| session.id.clone()).unwrap_or(first), s.sessions.sessions.first().and_then(|session| session.updated_at.as_deref()));
            s.nav.previews.push((key, Some(awui_view::session_preview::SessionPreview { prompt: Some("Inspect the native sidebar's focus rules".into()), answer: Some("The row now opens its menu and keeps the current project selected.".into()), turns: 6.0, model: Some("fake/cheap".into()), files: vec!["crates/awui-rune/src/sidebar_view_ui.rs".into()] })));
        }
        _ => {}
    }
}

fn scene_question(s: &mut State) {
    s.side_question.open = true;
    s.side_question.turn = Some(1);
}
fn scene_question_pick(s: &mut State) {
    s.side_question.open = true;
    s.harnesses = vec![harness_fixture(true, "fake", "Fake"), harness_fixture(true, "fake-b", "Fake B"), harness_fixture(false, "pi", "Pi")];
    for harness in &mut s.harnesses { harness.capabilities.supports_project_folders = true; harness.capabilities.supports_thinking_level = true; }
    side_ui::scene_pick(s);
}
fn scene_question_agents(s: &mut State) {
    scene_question_pick(s);
    s.side_question.menu = Some("agent");
}
fn scene_target(s: &mut State) {
    s.handoff.choosing_target = true;
    s.harnesses = vec![harness_fixture(false, "fake-b", "Fake B"), harness_fixture(false, "pi", "Pi"), harness_fixture(true, "awui", "Awui")];
}

fn setup(s: &mut State, waker: Waker) { s.popouts.waker = Some(waker); }

/// A tiny PNG the demo scenes use for composer image chips: the bytes don't need to decode for the
/// chips to render, only to satisfy the protocol's sniff on a live send (an 8×8 red PNG here).
fn make_demo_image(id: f64) -> awui_view::images::PendingImage {
    const RED_PNG_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAYAAADED76LAAAAFElEQVR4nGP8z8DwnwEKmBgYGJ4BACTUA/9rVnpxAAAAAElFTkSuQmCC";
    awui_view::images::PendingImage { id, mime_type: awui_view::images::ImageMimeType::Png, data: RED_PNG_B64.to_string(), width: Some(8.0), height: Some(8.0) }
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    // `AWUI_SPIKE_DEBUG=1` prints what the view was handed, once: the only way to tell a
    // live row from a seeded one in a headless tree, and how the `--live` transcript was
    // shown to render what the server sent rather than the demo's own seed.
    if std::env::var("AWUI_SPIKE_DEBUG").is_ok() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            eprintln!(
                "spike: rows={} messages={} first={:?}",
                s.rows.len(),
                s.messages.len(),
                s.messages.first().map(|m| m.parts.len())
            );
        });
    }
    // The system preference and F11 both turn motion off; hand-driven effects use the same published flag.
    let reduced = s.reduced || cx.system_reduced_motion();
    s.effective_reduced.store(cx.system_reduced_motion(), Ordering::Relaxed);
    // The OS switched between light and dark: the next poll repaints, since a view changes nothing itself.
    s.device_dark.store(cx.system_dark(), Ordering::Relaxed);
    if s.follows_device && s.settings.light == cx.system_dark() { cx.wake_at_unix(wall_ms() as i64 + 1); }
    cx.reduced_motion(reduced);
    cx.zoom(zoom::factor(s) as f32);
    ripple::begin_frame(reduced);
    ui::view(s, cx)
}

/// CHAT-07a stills: the recorded delegation (`subagents`), its first run opened
/// (`subagents-open`), or that run's transcript sheet (`subagents-panel`).
fn scene_subagents(s: &mut State, light: bool, panel: bool) {
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/subagents.json")));
    s.theme = if light { theme::Theme::light() } else { theme::Theme::dark() };
    s.kit = kit_for(&s.theme);
    for turn in &s.turns {
        if let Some(process) = &turn.process {
            s.open.insert(format!("proc-{}", process.id));
        }
    }
    s.open.insert("agents-fake-subagents".to_string());
    s.open.insert("run-fake-subagents-0".to_string());
    s.scene_into = Some(("transcript".into(), "agents-fake-subagents".into()));
    if panel {
        let items = serde_json::json!({"items":[
            {"kind":"user","id":"u1","text":"Find where the server starts listening.\n\nReport the file and line."},
            {"kind":"tool","id":"t1","name":"read","category":"read","args":"{\"path\":\"src/server.ts\"}","status":"done","output":"export function listen(port: number) {}","paths":["src/server.ts"]},
            {"kind":"assistant","id":"a1","text":"`src/server.ts:13` calls `listen(port, host)`."},
        ]});
        s.agent_panel = Some(agent_transcript_ui::Panel {
            chat_id: "scene-chat".into(), tool_id: "fake-subagents".into(), run_id: "0".into(),
            title: "scout".into(), agent: "scout".into(), model: Some("fake/echo".into()),
            status: awui_view::subagent_words::RunStatus::Done, facts: vec!["1 tool".into(), "2.3k tok".into()],
            turns: awui_view::fold::fold(&items).turns, error: None, loading: false, fetched_at: 0.0, earlier: false, truncated: false, at: None, spot: None,
        });
    }
}

/// CHAT-07a stills: the fake harness's bgjob chat (11 passed, 1 failed) — the wait's flat
/// job line in the thread (`jobs-flat`), or its full card opened in the context panel
/// (`jobs-full`).
fn scene_jobs(s: &mut State, light: bool, full: bool) {
    let cells: Vec<serde_json::Value> = (0..12).map(|i| if i == 2 { serde_json::json!({"label":"3","text":"✘","tone":"error"}) } else { serde_json::json!({"label":(i + 1).to_string(),"text":"✓","tone":"success"}) }).collect();
    let job = |status: &str, passed: u32, failed: u32, duration: Option<u32>| serde_json::json!({
        "id": "bg_1", "kind": "shell", "status": status, "label": "npm run test:e2e:fast", "title": "Running the e2e suite",
        "startedAt": 1796703001000_u64, "durationMs": duration,
        "widget": {"title": "e2e fast · 12 tests", "stage": format!("{passed} passed, {failed} failed"), "headline": {"text": passed.to_string(), "label": "passed"}, "blocks": [
            {"kind":"meter","label":"tests done","value":(passed + failed) as f64 / 12.0,"text":format!("{}/12", passed + failed),"tone": if failed > 0 { "warning" } else { "success" }},
            {"kind":"stat","items":[{"label":"passed","text":passed.to_string(),"tone":"success"},{"label":"failed","text":failed.to_string(),"tone": if failed > 0 { "error" } else { "muted" }}]},
            {"kind":"bars","label":"shards","items":[{"label":"unit","value":3,"text":"3"},{"label":"e2e","value":passed + failed,"text":(passed + failed).to_string()}]},
            {"kind":"spark","label":"per min","values":[2,5,9,12],"last":"12"},
            {"kind":"grid","label":"tests","items":cells},
        ]},
    });
    let record = serde_json::json!({"items": [
        {"kind":"user","id":"u1","text":"bgjob","at":1796703001000_u64},
        {"kind":"tool","id":"call-bash","name":"bash","category":"command","args":"{\"command\":\"npm run test:e2e:fast\"}","status":"done","output":"Backgrounded as job bg_1.","truncated":false,"summary":"","paths":[],"at":1796703001100_u64,"endedAt":1796703001200_u64,"jobs":[job("running", 3, 1, None)]},
        {"kind":"tool","id":"call-wait","name":"wait","category":"command","args":"{\"i\":\"Waiting for the suite\"}","status":"done","output":"Job bg_1 completed","truncated":false,"summary":"","paths":[],"at":1796703001300_u64,"endedAt":1796703005200_u64,"jobs":[job("done", 11, 1, Some(4200))]},
        {"kind":"assistant","id":"a1","text":"Echo: bgjob","streaming":false,"at":1796703005300_u64},
    ], "pending": [], "status": "idle", "title": "bgjob"}).to_string();
    s.load_record(&record);
    s.theme = if light { theme::Theme::light() } else { theme::Theme::dark() };
    s.kit = kit_for(&s.theme);
    for turn in &s.turns {
        if let Some(process) = &turn.process {
            s.open.insert(format!("proc-{}", process.id));
        }
    }
    s.open.insert("call-call-wait".to_string());
    s.scene_into = Some(("transcript".into(), "call-call-wait".into()));
    if full {
        s.ctx_open = true;
        s.open.insert("ctx-job-bg_1".to_string());
    }
}

fn scene_tabs(s: &mut State, overflow: bool) {
    let titles = ["Restore native tabs", "Keep the draft local", "Close just one viewer", "Compare the surfaces", "Verify both themes", "Inspect overflow"];
    for (index, title) in titles.into_iter().enumerate() {
        let native = format!("fake:tab-{index}");
        s.adopt_native_session(session::Session::recorded("http://127.0.0.1:9", &format!("scene-chat-{index}"), serde_json::json!({
            "chatId":format!("scene-chat-{index}"), "sessionId":native, "harnessId":"fake", "title":title, "status":"running",
            "workspace":{"id":"ws", "name":"awui", "path":"/home/drishal/awui"}, "config":{}, "capabilities":{}, "items":[], "pending":[]
        })));
    }
    s.activate_tab(0);
    s.tab_controls.overflow = overflow;
    s.player.no_stream = true;
}

/// The tab strip's live marks in one row (CHAT-10b): a shown running tab, a background run, an
/// asking tab with a Markdown-named title, a finished-while-away tab, a long idle title that must
/// ellipsise inside its tab, and a pinned tab at the left. Harness hues come from the server's
/// accent tokens, as the real panes carry them.
fn scene_tabs_live(s: &mut State) {
    let harness = |id: &str, name: &str, accent: &str| serde_json::from_value(serde_json::json!({"id": id, "displayName": name, "available": true, "accent": accent, "reason": None::<String>, "capabilities": {}})).expect("known harness fixture");
    s.harnesses = vec![harness("fake", "Fake", "link"), harness("claude", "Claude", "thinking"), harness("pi", "Pi", "orange")];
    let mut mk = |index: usize, harness: &str, title: &str, status: &str, pending: serde_json::Value| {
        let native = format!("{harness}:tab-{index}");
        s.adopt_native_session(session::Session::recorded("http://127.0.0.1:9", &format!("scene-live-{index}"), serde_json::json!({
            "chatId": format!("scene-live-{index}"), "sessionId": native, "harnessId": harness, "title": title, "status": status,
            "workspace": {"id": "ws", "name": "awui", "path": "/home/drishal/awui"}, "config": {}, "capabilities": {}, "items": [], "pending": pending
        })));
    };
    mk(0, "fake", "Restore native tabs", "running", serde_json::json!([]));
    mk(1, "claude", "Fix the cache key", "running", serde_json::json!([]));
    mk(2, "pi", "**Bold** fix the `loop` bug", "running", serde_json::json!([{"id": "r1", "kind": "confirm"}]));
    mk(3, "fake", "Close just one viewer", "idle", serde_json::json!([]));
    mk(4, "pi", "A very long session title that must ellipsise inside the tab", "idle", serde_json::json!([]));
    mk(5, "fake", "Pinned notes", "idle", serde_json::json!([]));
    s.tab_lifecycle.pin(5);
    s.sync_tab_projection();
    let finished = s.tab_lifecycle.index_of("fake:tab-3").expect("the finished tab");
    s.tab_lifecycle.state.tabs[finished].unread = Some(true);
    let shown = s.tab_lifecycle.index_of("fake:tab-0").expect("the shown tab");
    s.activate_tab(shown);
    s.player.no_stream = true;
}

/// The open chats as the sidebar's section (`open-chats`), or as the header button's menu with the sidebar folded:
/// `scene_tabs_live`'s marks beside an unsent chat.
fn scene_open_chats(s: &mut State, folded: bool) {
    scene_session_nav(s, "recent");
    scene_tabs_live(s);
    s.tab_lifecycle.new_draft("claude", "/home/drishal/awui");
    for harness in &mut s.harnesses { harness.capabilities.supports_project_folders = true; }
    let draft = s.tab_lifecycle.state.tabs.iter().find(|tab| awui_view::open_chats::is_draft(tab)).map(|tab| tab.key.clone()).unwrap_or_default();
    s.tab_lifecycle.name_draft(&draft, "Ask why the cache misses on a cold start", false);
    s.sync_tab_projection();
    let shown = s.tab_lifecycle.index_of("fake:tab-0").expect("the shown tab");
    s.activate_tab(shown);
    open_chats_ui::choose(s, awui_view::open_chats::OpenChatsPlace::Sidebar);
    if folded {
        s.sidebar_pref = Some(false);
        s.tab_controls.overflow = true;
    }
}

fn scene_tabs_overflow_many(s: &mut State) {
    for index in 0..12 {
        let native = format!("fake:tab-{index}");
        let title = [
            "Restore native tabs", "Keep the draft local", "Close just one viewer", "Compare the surfaces",
            "Verify both themes", "Inspect overflow", "A very long session title that must ellipsise inside the tab",
            "Review another native session", "Scroll the active tab into view", "Keep long labels readable",
            "Preserve all twelve tabs", "Select the selected row again",
        ][index];
        s.adopt_native_session(session::Session::recorded("http://127.0.0.1:9", &format!("many-tab-{index}"), serde_json::json!({
            "chatId": format!("many-tab-{index}"), "sessionId": native, "harnessId": "fake", "title": title,
            "status": "idle", "workspace": {"id": "ws", "name": "awui", "path": "/home/drishal/awui"},
            "config": {}, "capabilities": {}, "items": [], "pending": []
        })));
    }
    s.activate_tab(0);
    s.player.no_stream = true;
}

/// The strip mid-drag (CHAT-10b): the second tab lifted 250 px toward the third, which steps aside.
fn scene_tabs_drag(s: &mut State) {
    scene_tabs(s, false);
    let rects: Vec<awui_view::tab_order::TabRect> = (0..6).map(|i| awui_view::tab_order::TabRect { left: i as f64 * 221.0, width: 220.0 }).collect();
    let mut drag = awui_view::tab_order::TabDrag::begin(&rects, s.tab_lifecycle.state.tabs.len(), 1).expect("the second tab lifts");
    drag.move_to(&s.tab_lifecycle.state.tabs, 250.0);
    s.tab_controls.drag_keys = s.tab_lifecycle.state.tabs.iter().map(|tab| tab.key.clone()).collect();
    s.tab_controls.drag = Some(drag);
}

fn main() {
    awui_desktop::native::prepare();
    let args: Vec<String> = std::env::args().skip(1).collect();
    // `awui install desktop` asks this of a fresh download: an answer means every library it links is here.
    if args.first().is_some_and(|arg| arg == "--version") {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let no_stream = args.iter().any(|a| a == "--no-stream");
    // `--live <url>` reads the sidebar from a running server instead of the invented inbox.
    let live_base = args
        .iter()
        .position(|a| a == "--live")
        .and_then(|at| args.get(at + 1).cloned());
    // An ordinary launch is the desktop app: one window per state folder, on the server already running or one of its own.
    let mut shell = None;
    let live_base = if live_base.is_none() && desktop::wanted(&args) {
        match desktop::start() {
            Ok(None) => {
                eprintln!("awui: the open window was asked to come forward");
                return;
            }
            Ok(Some(started)) => {
                let base = started.server.base_url().to_string();
                DESKTOP.store(true, Ordering::Relaxed);
                shell = Some(started);
                Some(base)
            }
            Err(error) => {
                eprintln!("awui: desktop: {error}");
                let _ = STARTUP_REASON.set(error);
                None
            }
        }
    } else {
        live_base
    };
    let _ = LIVE.set(live_base);
    DEMO.store(args.iter().any(|a| a == "--demo") || std::env::var_os("AWUI_RUNE_DEMO").is_some_and(|v| !v.is_empty() && v != "0"), Ordering::Relaxed);
    popout::CHILD.store(args.iter().any(|a| a == "--popout"), Ordering::Relaxed);
    let reduced = args.iter().any(|a| a == "--reduced-motion");
    SPIKE_OPEN.store(args.iter().any(|a| a == "--spike-panel"), Ordering::Relaxed);
    NO_STREAM.store(no_stream, Ordering::Relaxed);
    REDUCED.store(reduced, Ordering::Relaxed);
    if let Some(secs) = bench_request(&args) {
        bench(secs, reduced);
        return;
    }
    // Rune's own `--snap`/`--tree`/`--script` machinery is the headless path; `--shot` is our
    // alias for `--snap` plus `--shot-after`, translated before Rune sees the arguments.
    let mut rune_args = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--shot" => {
                if let Some(path) = it.next() {
                    rune_args.push("--snap".to_string());
                    rune_args.push(path.clone());
                }
            }
            "--shot-after" => {
                if let Some(ms) = it.next() {
                    let secs = ms.parse::<f64>().unwrap_or(800.0) / 1000.0;
                    rune_args.push("--at".to_string());
                    rune_args.push(format!("{secs:.3}"));
                }
            }
            "--no-stream" | "--reduced-motion" | "--spike-panel" | "--light" | "--demo" | "--popout" => {}
            _ => rune_args.push(a.clone()),
        }
    }
    // The web's font setup (`styles/tokens.css`): Inter and JetBrains Mono bundled, with the
    // Symbols Nerd Font last in every stack so private-use glyphs (a shell listing's icons,
    // session-title marks) render instead of tofu. `include_bytes!` keeps it self-contained.
    let mut app = rune::App::new(AppSpec::<State> {
        fonts: FONTS,
        families: ui::FONT_STACKS_BUNDLED,
        scenes: &[
            ("browse", |s| scene_session_nav(s, "browse")),
            ("stream-fade", |s| scene_stream_fade(s, false)),
            ("stream-fade-light", |s| scene_stream_fade(s, true)),
            ("classic-harness", scene_classic_harness),
            ("chat-items", |s| scene_chat_items(s, false)),
            ("chat-items-light", |s| scene_chat_items(s, true)),
            ("chat-items-top", |s| { scene_chat_items(s, false); s.scene_into = Some(("transcript".into(), "turn-u1".into())); }),
            ("chat-items-top-light", |s| { scene_chat_items(s, true); s.scene_into = Some(("transcript".into(), "turn-u1".into())); }),
            ("chat-notices", |s| scene_chat_notices(s, false, false)),
            ("chat-compacted", |s| scene_chat_compacted(s, false)),
            ("chat-compacted-light", |s| scene_chat_compacted(s, true)),
            ("chat-writing", |s| scene_chat_writing(s, false)),
            ("chat-writing-light", |s| scene_chat_writing(s, true)),
            ("chat-earlier", |s| scene_chat_earlier(s, false)),
            ("chat-earlier-light", |s| scene_chat_earlier(s, true)),
            ("find-earlier", |s| scene_find_earlier(s, false, false)),
            ("find-earlier-light", |s| scene_find_earlier(s, true, false)),
            ("find-earlier-open", |s| scene_find_earlier(s, false, true)),
            ("find-earlier-open-light", |s| scene_find_earlier(s, true, true)),
            ("chat-notices-light", |s| scene_chat_notices(s, true, false)),
            ("chat-notices-top", |s| { scene_chat_notices(s, false, false); s.scene_into = Some(("transcript".into(), "turn-u1".into())); }),
            ("chat-compacting", |s| scene_chat_notices(s, false, true)),
            ("chat-compacting-light", |s| scene_chat_notices(s, true, true)),
            ("chat-process", |s| scene_chat_process(s, false, 0)),
            ("chat-process-top", |s| { scene_chat_process(s, false, 0); s.scene_into = Some(("transcript".into(), "turn-u1".into())); }),
            ("chat-process-light", |s| scene_chat_process(s, true, 0)),
            ("chat-process-waiting", |s| scene_chat_process(s, false, 1)),
            ("chat-process-pill", |s| scene_chat_process(s, false, 2)),
            ("chat-actions", |s| scene_chat_actions(s, false)),
            ("chat-actions-top", |s| { scene_chat_actions(s, false); s.scene_into = Some(("transcript".into(), "turn-u1".into())); }),
            ("chat-actions-top-light", |s| { scene_chat_actions(s, true); s.scene_into = Some(("transcript".into(), "turn-u1".into())); }),
            ("chat-actions-light", |s| scene_chat_actions(s, true)),
            ("answer-reading", |s| scene_answer_reading(s, false)),
            ("answer-reading-light", |s| scene_answer_reading(s, true)),
            ("sidebar-recent", |s| scene_session_nav(s, "recent")),
            ("sidebar-compact", |s| scene_session_nav(s, "sidebar-compact")),
            ("sidebar-compact-folded", |s| scene_session_nav(s, "sidebar-compact-folded")),
            ("sidebar-compact-hover", |s| { scene_session_nav(s, "sidebar-compact"); s.nav.hover = Some(first_drawn_row(s)); }),
            ("appearance-dark", |s| appearance_scene::scene(s, false, false)),
            ("appearance-lower-dark", |s| { appearance_scene::scene(s, false, false); s.scene_scroll = Some("status-1".into()); }),
            // The Motion and Font rows, for the P17 progress-style and font-name captures.
            ("appearance-font", |s| { appearance_scene::scene(s, false, false); s.scene_scroll = Some("font-1".into()); }),
            ("appearance-lower-light", |s| { appearance_scene::scene(s, true, false); s.scene_scroll = Some("status-1".into()); }),
            ("appearance-lower-phone", |s| { appearance_scene::scene(s, false, false); s.scene_scroll = Some("status-1".into()); }),
            ("appearance-light", |s| appearance_scene::scene(s, true, false)),
            ("performance-hud", |s| performance::scene(s, false)),
            ("performance-hud-light", |s| performance::scene(s, true)),
            ("performance-settings", |s| performance::settings_scene(s, false)),
            ("performance-settings-light", |s| performance::settings_scene(s, true)),
            ("theme-menu", |s| theme_menu::scene_menu(s, false, false)),
            ("theme-menu-light", |s| theme_menu::scene_menu(s, true, false)),
            ("theme-menu-base16", |s| theme_menu::scene_menu(s, false, true)),
            ("theme-library-actions", |s| theme_menu::scene_library(s, false)),
            ("theme-library-actions-light", |s| theme_menu::scene_library(s, true)),
            ("theme-editor", |s| theme_editor::scene_editor(s, false)),
            ("theme-editor-light", |s| theme_editor::scene_editor(s, true)),
            ("appearance-phone", |s| { appearance_scene::scene(s, false, false); s.scene_scroll = Some("density-1".into()); }),
            ("appearance-base16", |s| appearance_scene::scene(s, false, true)),
            ("appearance-zen", |s| {
                appearance_scene::scene(s, false, true);
                s.settings.open = false;
                s.appearance.tool_style = Some(awui_client::ToolStyle::Zen);
            }),
            ("appearance-small", |s| {
                appearance_scene::scene(s, false, true);
                s.settings.open = false;
                s.appearance.text_scale = 0.92;
                s.chat_kit = s.kit.with_text_scale(0.92);
            }),
            ("appearance-large", |s| {
                appearance_scene::scene(s, false, true);
                s.settings.open = false;
                s.appearance.text_scale = 1.22;
                s.chat_kit = s.kit.with_text_scale(1.22);
            }),
            ("sidebar-unified", |s| scene_unified(s, "", false, false)),
            ("sidebar-unified-done", |s| scene_unified(s, "done", true, false)),
            ("sidebar-unified-snoozed", |s| scene_unified(s, "snoozed", false, true)),
            ("sidebar-unified-snoozed", |s| scene_unified(s, "snoozed", false, true)),
            ("sidebar-unified-base16", |s| {
                scene_unified(s, "base16", true, false);
                s.theme = theme::Theme::dark().with_server(&awui_client::ServerTheme {
                    source:"library".into(), name:Some("Base16 Ocean".into()), polarity:Some("dark".into()),
                    vars:[("bg","#2b303b"),("surface","#343d46"),("surface-2","#4f5b66"),("text","#eff1f5"),("text-2","#c0c5ce"),("muted-text","#a7adba"),("accent","#8fa1b3"),("accent-fg","#0f1115"),("warn","#ebcb8b"),("danger","#bf616a"),("ok","#a3be8c"),("info","#96b5b4"),("thinking","#b48ead"),("orange","#d08770")].into_iter().map(|(k,v)|(format!("--{k}"),v.into())).collect(),
                });
                s.kit = kit_for(&s.theme);
            }),
        ("sidebar-unified-light", |s| {
            scene_unified(s, "light", false, false);
            s.set_scheme(true);
        }),
            ("sidebar-unified-grouped", |s| {
                scene_unified(s, "", false, false);
                s.prefs.set_flag("inboxGrouped", true);
            }),
            ("sidebar-unified-options", |s| {
                scene_session_nav(s, "sidebar-filters");
                s.nav.filters_open = false;
                s.prefs.set_flag("unifiedNavigation", true);
                s.nav.unified_options = true;
                s.prefs.set_value("inboxGrouped", serde_json::Value::Bool(true));
            }),
            ("sidebar-unified-empty", |s| {
                scene_session_nav(s, "sidebar-filters");
                s.prefs.set_flag("unifiedNavigation", true);
                s.rows.clear();
                s.sessions.sessions.clear();
            }),
            ("browse-search", |s| scene_session_nav(s, "browse-search")),
            ("project-focus", |s| scene_session_nav(s, "project-focus")),
            ("filter-focus", |s| scene_session_nav(s, "filter-focus")),
            ("sidebar-filters", |s| scene_session_nav(s, "sidebar-filters")),
            ("sidebar-recent-tail", |s| {
                scene_session_nav(s, "sidebar-filters");
                s.nav.filters_open = false;
                s.prefs.set_flag("unifiedNavigation", false);
                s.nav.quick = None;
                s.prefs.set_value("sidebarHide", serde_json::json!([]));
                s.nav.hide.clear();
                for (index, session) in s.sessions.sessions.iter_mut().skip(3).take(3).enumerate() {
                    match index {
                        0 => session.snoozed_until = Some((wall_ms() + 86_400_000.0) as i64),
                        1 => session.settled = Some(true),
                        _ => session.archived = Some(true),
                    }
                }
                let listed = inbox::inbox(&s.sessions, wall_ms());
                s.rows = listed.rows.clone();
                s.inbox = listed;
            }),
            ("sidebar-harness", |s| {
                scene_session_nav(s, "sidebar-filters");
                s.nav.filters_open = false;
                s.nav.quick = None;
                s.nav.harness_menu = true;
                s.harnesses = vec![
                    harness_fixture(true, "fake", "Fake"),
                    harness_fixture(true, "fake-b", "Fake B"),
                ];
                s.nav.harness = "fake-b".into();
                for (i, session) in s.sessions.sessions.iter_mut().take(2).enumerate() { session.harness_id = if i == 0 { "fake".into() } else { "fake-b".into() }; }
                s.sessions.sessions.reverse();
                let listed = inbox::inbox(&s.sessions, wall_ms());
                s.rows = listed.rows.clone();
                s.inbox = listed;
            }),
            ("sidebar-projects", |s| scene_session_nav(s, "sidebar-projects")),
            ("row-actions", |s| scene_session_nav(s, "row-actions")),
            ("row-actions-dark", |s| { s.theme = theme::Theme::dark(); s.kit = kit_for(&s.theme); scene_session_nav(s, "row-actions"); }),
            ("row-actions-light", |s| { s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); scene_session_nav(s, "row-actions"); }),
            ("row-actions-bottom-dark", |s| { s.theme = theme::Theme::dark(); s.kit = kit_for(&s.theme); scene_session_nav(s, "row-actions-bottom"); }),
            ("row-actions-bottom-light", |s| { s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); scene_session_nav(s, "row-actions-bottom"); }),
            ("row-actions-snooze", |s| scene_session_nav(s, "row-actions-snooze")),
            ("row-actions-snooze-dark", |s| { s.theme = theme::Theme::dark(); s.kit = kit_for(&s.theme); scene_session_nav(s, "row-actions-snooze"); }),
            ("row-actions-snooze-light", |s| { s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); scene_session_nav(s, "row-actions-snooze"); }),
            ("snooze-until", |s| scene_session_nav(s, "snooze-until")),
            ("snooze-until-dark", |s| { s.theme = theme::Theme::dark(); s.kit = kit_for(&s.theme); scene_session_nav(s, "snooze-until"); }),
            ("snooze-until-light", |s| { s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); scene_session_nav(s, "snooze-until"); }),
            ("row-snoozed", |s| scene_session_nav(s, "row-snoozed")),
            ("row-selection", |s| scene_session_nav(s, "row-selection")),
            ("row-hover", |s| scene_session_nav(s, "row-hover")),
            ("settings-connectors", scene_connectors),
            ("settings-connectors-base16", |s| {
                scene_connectors(s);
                s.theme = theme::Theme::dark().with_server(&awui_client::ServerTheme {
                    source:"library".into(), name:Some("Base16 Ocean".into()), polarity:Some("dark".into()),
                    vars:[("bg","#2b303b"),("surface","#343d46"),("surface-2","#4f5b66"),("text","#eff1f5"),("text-2","#c0c5ce"),("muted-text","#a7adba"),("accent","#8fa1b3"),("accent-fg","#0f1115"),("warn","#ebcb8b"),("danger","#bf616a"),("ok","#a3be8c"),("info","#96b5b4"),("thinking","#b48ead"),("orange","#d08770")].into_iter().map(|(k,v)|(format!("--{k}"),v.into())).collect(),
                });
                s.kit = kit_for(&s.theme);
            }),
            ("r1-start", start_ui::scene),
            ("r1-start-light", |s| { start_ui::scene(s); s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); }),
            ("r1-start-dark", |s| { start_ui::scene(s); s.theme = theme::Theme::dark(); s.kit = kit_for(&s.theme); }),
            ("r1-start-folderless", start_ui::folderless),
            ("r1-start-picker", |s| { start_ui::scene(s); workspace_ui::open(s); }),
            ("r1-start-picker-hidden", |s| { start_ui::scene(s); workspace_ui::open(s); s.folders.show_hidden = true; }),
            ("r1-start-menu", |s| { start_ui::scene(s); s.open_model_picker(""); }),
            ("r1-start-harness-menu", |s| { start_ui::scene(s); s.start.menu = Some("agent".into()); }),
            ("start-extras-menu", start_extras_ui::scene_harness_menu),
            ("start-extras-menu-light", |s| { start_extras_ui::scene_harness_menu(s); s.appearance.theme = Some(awui_client::ThemeChoice::Light); s.settings.light = true; s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); }),
            ("start-extras-favourites", start_extras_ui::scene_favourites),
            ("start-extras-favourites-light", |s| { start_extras_ui::scene_favourites(s); s.appearance.theme = Some(awui_client::ThemeChoice::Light); s.settings.light = true; s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); }),
            ("start-extras-images-light", |s| { start_ui::scene_images(s); s.appearance.theme = Some(awui_client::ThemeChoice::Light); s.settings.light = true; s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); }),
            ("r1-start-harness-menu-base16", |s| { start_ui::scene(s); base16_ocean(s); s.start.menu = Some("agent".into()); }),
            ("r1-start-base16", |s| { start_ui::scene(s); base16_ocean(s); }),
            ("r1-start-menu-base16", |s| { start_ui::scene(s); s.open_model_picker(""); base16_ocean(s); }),
            ("r1-start-images", |s| { start_ui::scene(s); start_ui::scene_images(s); }),
            ("r1-start-images-base16", |s| { start_ui::scene(s); start_ui::scene_images(s); base16_ocean(s); }),
            ("r1-worktrees", |s| { start_ui::scene(s); workspace_ui::open(s); worktree_ui::open(s); s.folders.open = false; }),
            ("r1-worktrees-dark", |s| { start_ui::scene(s); s.theme = theme::Theme::dark(); s.kit = kit_for(&s.theme); workspace_ui::open(s); worktree_ui::open(s); s.folders.open = false; }),
            ("r1-worktrees-base16", |s| { start_ui::scene(s); workspace_ui::open(s); worktree_ui::open(s); s.folders.open = false; base16_ocean(s); }),
            ("r1-worktrees-trusted", |s| { start_ui::scene(s); workspace_ui::open(s); worktree_ui::open(s); s.folders.open = false; if let Some(config) = &mut s.worktree.config { config.trusted = true; } s.worktree.run_setup = true; s.worktree.setup_result = Some(awui_api::worktree::RunResult { exit_code: Some(0), output: "added 120 packages in 4s".into(), truncated: false, timed_out: false, duration_ms: 4200.0 }); }),
            ("r1-worktrees-light", |s| { start_ui::scene(s); s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); workspace_ui::open(s); worktree_ui::open(s); s.folders.open = false; }),
            ("r1-start-picker-dark", |s| { start_ui::scene(s); s.theme = theme::Theme::dark(); s.kit = kit_for(&s.theme); workspace_ui::open(s); }),
            ("r1-start-harness-menu-dark", |s| { start_ui::scene(s); s.theme = theme::Theme::dark(); s.kit = kit_for(&s.theme); s.start.menu = Some("agent".into()); }),
            ("r1-start-folder-menu", |s| { start_ui::scene(s); s.theme = theme::Theme::dark(); s.kit = kit_for(&s.theme); s.start.menu = Some("folder".into()); }),
            ("r1-start-folder-menu-light", |s| { start_ui::scene(s); s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); s.start.menu = Some("folder".into()); }),
            ("r1-start-permission-menu", |s| {
                start_ui::scene(s);
                s.theme = theme::Theme::dark();
                s.kit = kit_for(&s.theme);
                s.start.catalog.permission_modes = vec![
                    awui_client::PermissionMode { id: "default".into(), label: "Ask first".into(), description: "Asks before edits and commands".into(), caution: None, is_default: Some(true) },
                    awui_client::PermissionMode { id: "acceptEdits".into(), label: "Accept edits".into(), description: "Edits files without asking; asks before commands".into(), caution: None, is_default: None },
                    awui_client::PermissionMode { id: "bypass".into(), label: "Bypass".into(), description: "Runs everything without asking".into(), caution: Some(true), is_default: None },
                ];
                s.start.permission = Some("default".into());
                s.start.menu = Some("permission".into());
            }),
            ("r1-start-permission-menu-light", |s| {
                start_ui::scene(s);
                s.theme = theme::Theme::light();
                s.kit = kit_for(&s.theme);
                s.start.catalog.permission_modes = vec![
                    awui_client::PermissionMode { id: "default".into(), label: "Ask first".into(), description: "Asks before edits and commands".into(), caution: None, is_default: Some(true) },
                    awui_client::PermissionMode { id: "acceptEdits".into(), label: "Accept edits".into(), description: "Edits files without asking; asks before commands".into(), caution: None, is_default: None },
                    awui_client::PermissionMode { id: "bypass".into(), label: "Bypass".into(), description: "Runs everything without asking".into(), caution: Some(true), is_default: None },
                ];
                s.start.permission = Some("default".into());
                s.start.menu = Some("permission".into());
            }),
            ("r1-start-image-blind", |s| {
                start_ui::scene(s);
                s.theme = theme::Theme::dark();
                s.kit = kit_for(&s.theme);
                s.start.catalog.models[0].vision = Some(false);
                composer_images::add_image_from_bytes(s, "image/png", b"png-bytes", Some(4.0), Some(2.0));
            }),
            ("r1-start-image-blind-light", |s| {
                start_ui::scene(s);
                s.theme = theme::Theme::light();
                s.kit = kit_for(&s.theme);
                s.start.catalog.models[0].vision = Some(false);
                composer_images::add_image_from_bytes(s, "image/png", b"png-bytes", Some(4.0), Some(2.0));
            }),
            ("r1-start-error", |s| {
                start_ui::scene(s);
                s.theme = theme::Theme::dark();
                s.kit = kit_for(&s.theme);
                s.start.error = Some("Could not start Pi: harness exited before answering.".into());
            }),
            ("r1-compare", |s| { start_ui::scene(s); s.theme = theme::Theme::dark(); s.kit = kit_for(&s.theme); s.open_compare(); }),
            ("r1-compare-light", |s| { start_ui::scene(s); s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); s.open_compare(); }),
            ("model-picker-dark", |s| { picker_ui::scene_model_picker(s); s.set_scheme(false); }),
            ("model-picker-compare", |s| { picker_ui::scene_model_picker(s); s.set_scheme(false); if let Some(p) = &mut s.picker { p.comparing = true; } }),
            ("model-picker-compare-light", |s| { picker_ui::scene_model_picker(s); s.set_scheme(true); if let Some(p) = &mut s.picker { p.comparing = true; } }),
            ("model-picker-chart", |s| { picker_ui::scene_model_chart(s); s.set_scheme(false); }),
            ("model-picker-chart-light", |s| { picker_ui::scene_model_chart(s); s.set_scheme(true); }),
            ("model-picker-hidden", |s| { picker_ui::scene_model_picker(s); s.set_scheme(false); if let Some(p) = s.start.model_prefs.get_mut("pi") { p.hidden = vec!["opencode-go/glm-5.3-flash".into()]; } if let Some(p) = &mut s.picker { p.show_hidden = true; } }),
            ("agent-picker-dark", |s| { picker_ui::scene_agent_picker(s); s.set_scheme(false); }),
            ("project-icon-picker", |s| { start_ui::scene(s); s.theme = theme::Theme::dark(); s.kit = kit_for(&s.theme); if let Some(workspace) = s.start.workspace.clone() { s.sessions.workspaces = vec![workspace.clone()]; s.sessions.icons.insert(workspace.id.clone(), serde_json::json!({ "kind": "nix", "pick": { "glyph": "flask", "hue": 3 } })); project_icon_ui::open_for(s, workspace); } }),
            ("project-icon-picker-light", |s| { start_ui::scene(s); s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); if let Some(workspace) = s.start.workspace.clone() { s.sessions.workspaces = vec![workspace.clone()]; s.sessions.icons.insert(workspace.id.clone(), serde_json::json!({ "kind": "nix", "pick": { "glyph": "flask", "hue": 3 } })); project_icon_ui::open_for(s, workspace); } }),
            ("project-icon-picker-text", |s| { start_ui::scene(s); s.theme = theme::Theme::dark(); s.kit = kit_for(&s.theme); if let Some(workspace) = s.start.workspace.clone() { s.sessions.workspaces = vec![workspace.clone()]; s.sessions.icons.insert(workspace.id.clone(), serde_json::json!({ "kind": "braces", "logo": true })); project_icon_ui::open_for(s, workspace); s.project_icon.text = rune::TextEdit::new("Aa"); s.project_icon.hue = Some(5); } }),
            ("project-icon-picker-text-light", |s| { start_ui::scene(s); s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); if let Some(workspace) = s.start.workspace.clone() { s.sessions.workspaces = vec![workspace.clone()]; s.sessions.icons.insert(workspace.id.clone(), serde_json::json!({ "kind": "braces", "logo": true })); project_icon_ui::open_for(s, workspace); s.project_icon.text = rune::TextEdit::new("Aa"); s.project_icon.hue = Some(5); } }),
            ("model-picker", picker_ui::scene_model_picker),
            ("model-picker-many", |s| { picker_ui::scene_model_many(s); s.set_scheme(false); }),
            ("model-picker-many-light", |s| { picker_ui::scene_model_many(s); s.set_scheme(true); }),
            ("model-picker-many-base16", |s| { picker_ui::scene_model_many(s); base16_ocean(s); }),
            ("model-picker-search", picker_ui::scene_model_search),
            ("agent-picker", picker_ui::scene_agent_picker),
            ("model-picker-empty", picker_ui::scene_model_empty),
            ("model-picker-chat", picker_ui::scene_model_chat),
            ("model-picker-chat-light", |s| { picker_ui::scene_model_chat(s); s.set_scheme(true); }),
            ("sending", |s| lanes::scene(s, false)),
            ("sending-light", |s| lanes::scene(s, true)),
            ("queue-delivery", |s| queue_ui::scene_delivery(s, false)),
            ("queue-delivery-light", |s| queue_ui::scene_delivery(s, true)),
            ("r1-start-opening", |s| { start_ui::scene(s); start_ui::opening(s, "Find where the native start screen is drawn"); }),
            ("splash", splash_ui::scene),
            ("setup", |s| setup_ui::scene(s, false, false)),
            ("setup-light", |s| { s.set_scheme(true); setup_ui::scene(s, false, false); }),
            ("setup-base16", |s| { base16_ocean(s); setup_ui::scene(s, false, false); }),
            ("setup-none", |s| setup_ui::scene(s, false, true)),
            ("setup-look", |s| setup_ui::scene(s, true, false)),
            ("setup-look-light", |s| { s.set_scheme(true); setup_ui::scene(s, true, false); }),
            ("setup-look-base16", |s| { base16_ocean(s); setup_ui::scene(s, true, false); }),
            ("splash-light", |s| { splash_ui::scene(s); s.set_scheme(true); }),
            ("splash-base16", |s| { splash_ui::scene(s); base16_ocean(s); }),
            ("splash-starting", splash_ui::scene_starting),
            ("splash-starting-light", |s| { splash_ui::scene_starting(s); s.set_scheme(true); }),
            ("splash-starting-base16", |s| { splash_ui::scene_starting(s); base16_ocean(s); }),
            ("rec-showcase", |s| s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")))),
            ("worker-plan", |s| {
                s.player.no_stream = true;
                s.session = Some(session::Session::recorded("http://127.0.0.1:9", "v12", serde_json::json!({
                    "chatId":"v12","sessionId":"fake:v12","harnessId":"fake","title":"Worker proposal","status":"idle","items":[],"pending":[],"capabilities":{},
                    "workspace":{"id":"ws","name":"demo","path":"/tmp/demo"},
                    "plan":{"id":"abc12345","title":"Review the work","status":"draft","maxParallel":2,"createdAt":1,"updatedAt":1,
                        "tasks":[{"id":"inspect","title":"Inspect","prompt":"Read the code, then report.","dependsOn":[],"writeScope":["src/**"],"isolation":"worktree"},{"id":"tests","title":"Tests","prompt":"Run the focused native tests.","dependsOn":["inspect"],"writeScope":["tests/**"],"isolation":"worktree"}]}
                })));
                s.apply_session();
                crate::worker_plan_ui::open(s);
            }),
            ("tabs", |st| scene_tabs(st, false)),
            ("tabs-many", |st| scene_tabs_overflow_many(st)),
            ("tabs-overflow", |st| scene_tabs(st, true)),
            ("tabs-live", scene_tabs_live),
            ("open-chats", |s| scene_open_chats(s, false)),
            ("open-chats-light", |s| { scene_open_chats(s, false); s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); }),
            ("open-chats-compact", |s| { scene_open_chats(s, false); s.appearance.sidebar_style = Some(awui_client::SidebarStyle::Compact); }),
            ("open-chats-unified", |s| { scene_open_chats(s, false); s.prefs.set_flag("unifiedNavigation", true); }),
            ("open-chats-menu", |s| scene_open_chats(s, true)),
            ("open-chats-menu-light", |s| { scene_open_chats(s, true); s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); }),
            ("tabs-first", |s| {
                s.show_start();
            }),
            ("tabs-hover", |s| {
                crate::scene_tabs(s, false);
                s.tab_controls.hover_tab = Some(0);
                s.tab_controls.action = Some(s.tab_lifecycle.state.tabs[0].key.clone());
            }),
            ("tabs-drag", scene_tabs_drag),
            ("tabs-base16", |s| {
                scene_tabs(s, false);
                s.theme = theme::Theme::dark().with_server(&awui_client::ServerTheme {
                    source:"library".into(), name:Some("Base16 Ocean".into()), polarity:Some("dark".into()),
                    vars:[("bg","#2b303b"),("surface","#343d46"),("surface-2","#4f5b66"),("text","#eff1f5"),("text-2","#c0c5ce"),("muted-text","#a7adba"),("accent","#8fa1b3"),("accent-fg","#0f1115"),("warn","#ebcb8b"),("danger","#bf616a"),("ok","#a3be8c"),("info","#96b5b4"),("thinking","#b48ead"),("orange","#d08770")].into_iter().map(|(k,v)|(format!("--{k}"),v.into())).collect(),
                });
                s.kit = kit_for(&s.theme);
            }),
            ("team", |s| { crate::team_ui::open_sidebar(s); }),
            ("rooms", |s| { crate::team_ui::open_sidebar(s); s.team.rooms_open = true; }),
            ("bot-editor", |s| { crate::team_ui::open_bot_editor(s,Some("atlas")); s.team.editor.instructions.text = "Lead with the evidence. Keep the change small and report what you verified.".into(); }),
            ("bot-editor-projects", |s| { crate::team_ui::open_bot_editor(s,Some("atlas")); scene_agent_projects(s); s.scene_into = Some(("bot-editor-scroll".into(), "bot-projects".into())); }),
            ("bot-editor-projects-light", |s| { crate::team_ui::open_bot_editor(s,Some("atlas")); s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); scene_agent_projects(s); s.scene_into = Some(("bot-editor-scroll".into(), "bot-projects".into())); }),
            ("bot-editor-versions", |s| { crate::team_ui::open_bot_editor(s,Some("atlas")); let at = |hours: f64| wall_ms() - hours * 3_600_000.0; s.team.editor.revisions = vec![awui_view::session_groups::BotRevision { revision: 3, updated_at: at(2.0), changed: vec!["instructions".into(), "route".into()] }, awui_view::session_groups::BotRevision { revision: 2, updated_at: at(30.0), changed: vec!["model".into()] }]; s.scene_into = Some(("bot-editor-scroll".into(), "bot-actions".into())); }),
            ("bot-memory", |s| { crate::team_ui::open_bot_editor(s,Some("atlas")); s.team.editor.tab_memory = true; s.bot_memory.memory = Some(crate::bot_memory_ui::BotMemory { rules: vec!["Be brief with the user".into(), "Never paste credentials into a reply".into()], preferences: vec!["Warm tone, one clear question when it is ambiguous".into()], worklog: vec!["2026-12-02: decided X because Y".into()] }); s.bot_memory.changes = vec![crate::bot_memory_ui::MemoryChange { id: "c2".into(), kind: "add".into(), row_kind: "rule".into(), text: "Never paste credentials into a reply".into(), prev_text: None, undone: false }, crate::bot_memory_ui::MemoryChange { id: "c1".into(), kind: "pin".into(), row_kind: "preference".into(), text: "Warm tone, one clear question when it is ambiguous".into(), prev_text: Some("Warm tone, one clear question when it is ambiguous".into()), undone: true }]; s.bot_memory.about = Some(crate::bot_memory_ui::AboutYou { name: "Drishal".into(), timezone: "Europe/Berlin".into(), languages: "en, de".into() }); s.bot_memory.about_name = rune::TextEdit::new("Drishal"); s.bot_memory.about_timezone = rune::TextEdit::new("Europe/Berlin"); s.bot_memory.about_languages = rune::TextEdit::new("en, de"); s.bot_memory.busy = false; s.bot_memory.error = None; }),
            ("bot-memory-light", |s| { crate::team_ui::open_bot_editor(s,Some("atlas")); s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); s.team.editor.tab_memory = true; s.bot_memory.memory = Some(crate::bot_memory_ui::BotMemory { rules: vec!["Be brief with the user".into(), "Never paste credentials into a reply".into()], preferences: vec!["Warm tone, one clear question when it is ambiguous".into()], worklog: vec!["2026-12-02: decided X because Y".into()] }); s.bot_memory.changes = vec![crate::bot_memory_ui::MemoryChange { id: "c2".into(), kind: "add".into(), row_kind: "rule".into(), text: "Never paste credentials into a reply".into(), prev_text: None, undone: false }, crate::bot_memory_ui::MemoryChange { id: "c1".into(), kind: "pin".into(), row_kind: "preference".into(), text: "Warm tone, one clear question when it is ambiguous".into(), prev_text: Some("Warm tone, one clear question when it is ambiguous".into()), undone: true }]; s.bot_memory.about = Some(crate::bot_memory_ui::AboutYou { name: "Drishal".into(), timezone: "Europe/Berlin".into(), languages: "en, de".into() }); s.bot_memory.about_name = rune::TextEdit::new("Drishal"); s.bot_memory.about_timezone = rune::TextEdit::new("Europe/Berlin"); s.bot_memory.about_languages = rune::TextEdit::new("en, de"); s.bot_memory.busy = false; s.bot_memory.error = None; }),
            ("starter-team", |s| { crate::team_ui::open_sidebar(s); s.team.harnesses.push(awui_client::HarnessStatus { id: "awui".into(), display_name: "Awui".into(), available: true, capabilities: awui_client::HarnessCapabilities { read_only_harness: true, ..Default::default() }, accent: "accent".into(), base_id: None, version: None, version_detail: None, reason: None, warnings: vec![], overrides: Default::default(), enabled: None, setup_command: None, icon: None }); if s.sessions.workspaces.is_empty() { s.sessions.workspaces = vec![awui_client::Workspace { id: "ws1".into(), path: "/workspace/demo".into(), name: "demo".into(), direnv: None }]; } crate::starter_team_ui::open(s); }),
            ("starter-team-light", |s| { crate::team_ui::open_sidebar(s); s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); s.team.harnesses.push(awui_client::HarnessStatus { id: "awui".into(), display_name: "Awui".into(), available: true, capabilities: awui_client::HarnessCapabilities { read_only_harness: true, ..Default::default() }, accent: "accent".into(), base_id: None, version: None, version_detail: None, reason: None, warnings: vec![], overrides: Default::default(), enabled: None, setup_command: None, icon: None }); if s.sessions.workspaces.is_empty() { s.sessions.workspaces = vec![awui_client::Workspace { id: "ws1".into(), path: "/workspace/demo".into(), name: "demo".into(), direnv: None }]; } crate::starter_team_ui::open(s); }),
            ("team-empty", |s| { crate::team_ui::open_sidebar(s); s.team.bots = Some(Vec::new()); }),
            ("team-empty-light", |s| { crate::team_ui::open_sidebar(s); s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); s.team.bots = Some(Vec::new()); }),
            ("routines", |s| { crate::routines_ui::open(s); }),
            ("memory", |s| crate::memory_ui::scene(s, false, "memory")),
            ("memory-light", |s| crate::memory_ui::scene(s, true, "memory")),
            ("memory-search", |s| crate::memory_ui::scene(s, false, "memory-search")),
            ("memory-edit", |s| crate::memory_ui::scene(s, false, "memory-edit")),
            ("memory-add", |s| crate::memory_ui::scene(s, false, "memory-add")),
            ("memory-empty", |s| crate::memory_ui::scene(s, false, "memory-empty")),
            ("memory-narrow", |s| crate::memory_ui::scene(s, false, "memory-narrow")),
            ("memory-settings", |s| crate::memory_ui::scene_settings(s, false)),
            ("memory-settings-light", |s| crate::memory_ui::scene_settings(s, true)),
            ("routines-motion", |s| crate::team_ui::open_sidebar(s)),
            ("routines-create", |s| { crate::team_ui::open_sidebar(s); crate::routines_ui::open(s); s.routines.creating = true; }),
            ("room", |s| { crate::room_ui::open(s, "release"); s.appearance.show_status_bar = true; s.appearance.server_version = "0.0.3".into(); }),
            ("room-mentions", |s| { crate::room_ui::open(s, "release"); s.room_ui.draft = rune::TextEdit::new("Ask @sc"); s.room_ui.draft.focused = true; }),
            ("room-editor", |s| { crate::room_ui::open(s,"release"); crate::room_ui::edit_room(s); }),
            ("room-members", |s| { crate::room_ui::open(s,"release"); s.room_ui.members_open=true; }),
            ("room-members-light", |s| { crate::room_ui::open(s,"release"); s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); s.room_ui.members_open=true; s.room_ui.members.handles.get_mut("scout").map(|edit| edit.text = "scout2".into()); }),
            ("room-new", |s| { crate::room_ui::open(s,"release"); crate::room_ui::new_room(s); s.room_ui.editor.name = rune::TextEdit::new("Design review"); s.room_ui.editor.drafts = vec![crate::team_ui::RoomDraftMember { bot_id: "atlas".into(), handle: rune::TextEdit::new("atlas"), can_lead: true }, crate::team_ui::RoomDraftMember { bot_id: "scout".into(), handle: rune::TextEdit::new("scout2"), can_lead: true }]; s.room_ui.editor.lead = "scout".into(); }),
            ("room-new-light", |s| { crate::room_ui::open(s,"release"); s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); crate::room_ui::new_room(s); s.room_ui.editor.name = rune::TextEdit::new("Design review"); s.room_ui.editor.drafts = vec![crate::team_ui::RoomDraftMember { bot_id: "atlas".into(), handle: rune::TextEdit::new("atlas"), can_lead: true }, crate::team_ui::RoomDraftMember { bot_id: "scout".into(), handle: rune::TextEdit::new("scout2"), can_lead: true }]; s.room_ui.editor.lead = "scout".into(); }),
            ("routines-light", |s| { crate::routines_ui::open(s); s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); }),
            ("routines-create-light", |s| { crate::team_ui::open_sidebar(s); crate::routines_ui::open(s); s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); s.routines.creating = true; }),
            ("room-light", |s| { crate::room_ui::open(s, "release"); s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); s.appearance.show_status_bar = true; s.appearance.server_version = "0.0.3".into(); }),
            ("r2-side", scene_side),
            ("side-tabs", side_tabs_ui::scene),
            ("side-tabs-menu", |s| { side_tabs_ui::scene(s); s.side.menu = Some(side_tabs_ui::Menu::All); }),
            ("side-tabs-add", |s| { side_tabs_ui::scene(s); s.side.menu = Some(side_tabs_ui::Menu::Add); }),
            ("side-split", side_ui::scene_split),
            ("side-split-light", |s| { side_ui::scene_split(s); s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); }),
            ("side-split-base16", |s| { side_ui::scene_split(s); scene_base16_theme(s); }),
            ("side-split-context", |s| { side_ui::scene_split(s); s.ctx_open = true; s.ctx_selected = true; }),
            ("side-split-effort", side_ui::scene_effort),
            ("side-split-picker", side_ui::scene_picker),
            ("side-tabs-discard", |s| { side_tabs_ui::scene(s); s.side.discard = side_tabs_ui::Discard::Asked; }),
            ("r2-timing", scene_timing),
            ("timing-0", scene_timing),
            ("timing-light", scene_timing_light),
            ("image-transcript", |s| scene_images(s, false, false)),
            ("image-missing", |s| scene_images(s, true, false)),
            ("image-missing-base16", |s| { scene_images(s, true, false); scene_base16_theme(s); }),
            ("image-viewer", |s| scene_images(s, true, true)),
            ("image-transcript-base16", |s| { scene_images(s, false, false); scene_base16_theme(s); }),
            ("image-viewer-base16", |s| { scene_images(s, true, true); scene_base16_theme(s); }),
            ("answer-hover", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
                rune::scene_hover("answer-actions");
            }),
            ("r2-handoff", scene_handoff),
            ("r2-handoff-continue", scene_handoff_continue),
            ("r2-handoff-continue-light", |s| { scene_handoff_continue(s); s.set_scheme(true); }),
            ("r2-handoff-continue-own", |s| { scene_handoff_continue(s); s.handoff.target = s.harnesses.first().cloned(); s.handoff.remote_harnesses = Some(vec!["fake".into()]); }),
            ("r2-continued-source", |s| scene_continued_source(s, false)),
            ("r2-continued-source-light", |s| scene_continued_source(s, true)),
            ("r2-restore", scene_restore),
            ("r2-handover", scene_handover),
            ("r2-question", scene_question),
            ("side-pick", scene_question_pick),
            ("side-pick-agents", scene_question_agents),
            ("r2-target", scene_target),
            ("rec-toolfail", |s| s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/toolfail.json")))),
            ("rec-subagents", |s| s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/subagents.json")))),
            ("subagents", |s| scene_subagents(s, false, false)),
            ("subagents-light", |s| scene_subagents(s, true, false)),
            ("subagents-panel", |s| scene_subagents(s, false, true)),
            ("subagents-panel-light", |s| scene_subagents(s, true, true)),
            ("jobs-flat", |s| scene_jobs(s, false, false)),
            ("jobs-flat-light", |s| scene_jobs(s, true, false)),
            ("jobs-full", |s| scene_jobs(s, false, true)),
            ("jobs-full-light", |s| scene_jobs(s, true, true)),
            ("rec-planned", |s| s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/planned.json")))),
            ("prompt-actions", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/planned.json")));
                // The copied state is explicit fixture input: the headless clipboard need not own an OS selection.
                s.acknowledge_copy(format!("copy-{}", s.turns[0].id), true);
            }),
            ("output-head-tail", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/scenes/output-head-tail.json")));
                if let Some(process) = &s.turns[0].process { let process = process.id.clone(); s.open.insert(format!("proc-{process}")); }
                s.open.insert("call-fake-long-1".into());
            }),
            ("sticky-prompt", |s| {
                let rich = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/plain.json"));
                s.load_record(rich);
                // A long ordinary record: the earlier asks have left the frame's top in the still below.
                for i in 0..8 {
                    if let Some(turn) = s.turns.first().cloned() {
                        let mut turn = turn;
                        turn.id = format!("extra-{i}");
                        turn.prompt = format!("Inspect the transcript's working surface, part {}", i + 1);
                        turn.time = "9:40 am".into();
                        s.turns.splice(0..0, [turn]);
                    }
                }
                s.source.clear();
                s.chat_items.clear();
                s.messages.clear();
                s.session = Some(session::Session::recorded("http://127.0.0.1:9", "sticky-fixture", serde_json::json!({"chatId":"sticky-fixture","harnessId":"fake","status":"idle","workspace":{"id":"ws","path":"/workspace/demo","name":"demo"},"items":[],"pending":[],"capabilities":{"supportsFork":true}})));
                crate::TRANSCRIPT_OFFSET_Y.with(|offset| offset.set(400.0));
                s.scrolled_up = true;
            }),
            ("sticky-prompt-scrolled", |s| {
                let rich = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/plain.json"));
                s.load_record(rich);
                for i in 0..8 {
                    if let Some(turn) = s.turns.first().cloned() {
                        let mut turn = turn;
                        turn.id = format!("extra-{i}");
                        turn.prompt = format!("Inspect the transcript's working surface, part {}", i + 1);
                        turn.time = "9:40 am".into();
                        s.turns.splice(0..0, [turn]);
                    }
                }
                s.source.clear();
                s.chat_items.clear();
                s.messages.clear();
                s.session = Some(session::Session::recorded("http://127.0.0.1:9", "sticky-fixture", serde_json::json!({"chatId":"sticky-fixture","harnessId":"fake","status":"idle","workspace":{"id":"ws","path":"/workspace/demo","name":"demo"},"items":[],"pending":[],"capabilities":{"supportsFork":true}})));
            }),
            ("prompt-actions-base16", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/planned.json")));
                s.acknowledge_copy(format!("copy-{}", s.turns[0].id), true);
                s.theme = theme::Theme::dark().with_server(&awui_client::ServerTheme { source:"library".into(),name:Some("Base16 Ocean".into()),polarity:Some("dark".into()),vars:[("bg","#2b303b"),("surface","#343d46"),("surface-2","#4f5b66"),("text","#eff1f5"),("text-2","#c0c5ce"),("muted-text","#a7adba"),("accent","#8fa1b3"),("accent-fg","#0f1115"),("warn","#ebcb8b"),("danger","#bf616a"),("ok","#a3be8c"),("info","#96b5b4"),("thinking","#b48ead"),("orange","#d08770")].into_iter().map(|(k,v)|(format!("--{k}"),v.into())).collect() });
                s.kit = kit_for(&s.theme);
            }),
            ("tool-codemode", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/codemode.json")));
                if let Some(process) = &s.turns[0].process { let process = process.id.clone(); s.open.insert(format!("proc-{process}")); }
                s.open.insert("call-fake-codemode-1".into());
            }),
            ("output-full", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/longlog.json")));
                if let Some(process) = &s.turns[0].process { let process = process.id.clone(); s.open.insert(format!("proc-{process}")); }
                s.open.insert("call-fake-long-1".into());
                s.output_full = Some("fake-long-1".into());
            }),
            ("tool-command", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
                if let Some(process) = &s.turns[0].process { let process = process.id.clone(); s.open.insert(format!("proc-{process}")); }
                for id in ["show-3", "show-7", "show-8"] { s.open.insert(format!("call-{id}")); }
            }),
            ("tool-command-light", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
                if let Some(process) = &s.turns[0].process { let process = process.id.clone(); s.open.insert(format!("proc-{process}")); }
                for id in ["show-3", "show-7", "show-8"] { s.open.insert(format!("call-{id}")); }
            }),
            ("code-block-run", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/planned.json")));
                s.turns[0].prompt = "Try this command".into();
                s.turns[0].answer = "```bash\nprintf 'code block proof'\n```\n".into();
                s.turns[0].plan = None;
                s.turns[0].process = None;
                s.turns[0].running = false;
                s.turns[0].answer_streaming = false;
                s.turns[0].files.clear();
                s.ledger.merge(&mut s.turns_drawn, &s.turns.clone());
                s.prefs.set_flag("codeWrap", true);
                s.code_runs.insert("code-0-0-0".into(), CodeRun { command: "printf 'code block proof'".into(), result: Some(serde_json::json!({"exitCode":0,"output":"code block proof\n","timedOut":false,"truncated":false,"durationMs":4})), ..Default::default() });
                s.scene_into = Some(("transcript".into(), format!("ans-{}", s.turns[0].id)));
                s.set_scheme(false);
            }),
            ("code-block-run-light", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/planned.json")));
                s.turns[0].prompt = "Try this command".into();
                s.turns[0].answer = "```bash\nprintf 'code block proof'\n```\n".into();
                s.turns[0].plan = None;
                s.turns[0].process = None;
                s.turns[0].running = false;
                s.turns[0].answer_streaming = false;
                s.turns[0].files.clear();
                s.ledger.merge(&mut s.turns_drawn, &s.turns.clone());
                s.prefs.set_flag("codeWrap", true);
                s.code_runs.insert("code-0-0-0".into(), CodeRun { command: "printf 'code block proof'".into(), result: Some(serde_json::json!({"exitCode":0,"output":"code block proof\n","timedOut":false,"truncated":false,"durationMs":4})), ..Default::default() });
                s.scene_into = Some(("transcript".into(), format!("ans-{}", s.turns[0].id)));
                s.set_scheme(true);
            }),
            ("code-block-run-fail", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/planned.json")));
                s.turns[0].prompt = "Exit check".into();
                s.turns[0].answer = "```bash\nexit 1\n```\n".into();
                s.turns[0].plan = None;
                s.turns[0].process = None;
                s.turns[0].running = false;
                s.turns[0].answer_streaming = false;
                s.turns[0].files.clear();
                s.ledger.merge(&mut s.turns_drawn, &s.turns.clone());
                s.code_runs.insert("code-0-0-0".into(), CodeRun { command: "exit 1".into(), result: Some(serde_json::json!({"exitCode":1,"output":"","timedOut":false,"truncated":false,"durationMs":2})), ..Default::default() });
                s.scene_into = Some(("transcript".into(), format!("ans-{}", s.turns[0].id)));
                s.set_scheme(false);
            }),
            ("code-block-run-fail-light", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/planned.json")));
                s.turns[0].prompt = "Exit check".into();
                s.turns[0].answer = "```bash\nexit 1\n```\n".into();
                s.turns[0].plan = None;
                s.turns[0].process = None;
                s.turns[0].running = false;
                s.turns[0].answer_streaming = false;
                s.turns[0].files.clear();
                s.ledger.merge(&mut s.turns_drawn, &s.turns.clone());
                s.code_runs.insert("code-0-0-0".into(), CodeRun { command: "exit 1".into(), result: Some(serde_json::json!({"exitCode":1,"output":"","timedOut":false,"truncated":false,"durationMs":2})), ..Default::default() });
                s.scene_into = Some(("transcript".into(), format!("ans-{}", s.turns[0].id)));
                s.set_scheme(true);
            }),
            ("markdown", |s| scene_markdown(s, false)),
            ("markdown-light", |s| scene_markdown(s, true)),
            ("markdown-headings", |s| scene_markdown_answer(s, false, SCENE_MARKDOWN_HEADINGS)),
            ("markdown-headings-light", |s| scene_markdown_answer(s, true, SCENE_MARKDOWN_HEADINGS)),
            ("markdown-rich-top", |s| scene_markdown_answer(s, false, SCENE_MARKDOWN_RICH_TOP)),
            ("markdown-rich-top-light", |s| scene_markdown_answer(s, true, SCENE_MARKDOWN_RICH_TOP)),
            ("markdown-rich-bottom", |s| scene_markdown_answer(s, false, SCENE_MARKDOWN_RICH_BOTTOM)),
            ("markdown-rich-bottom-light", |s| scene_markdown_answer(s, true, SCENE_MARKDOWN_RICH_BOTTOM)),
            ("markdown-table", |s| scene_markdown_answer(s, false, SCENE_MARKDOWN_TABLE)),
            ("markdown-table-light", |s| scene_markdown_answer(s, true, SCENE_MARKDOWN_TABLE)),
            ("image-single", |s| scene_image_single(s, false)),
            ("image-single-light", |s| scene_image_single(s, true)),
            ("markdown-wrapped", |s| { scene_markdown(s, false); s.prefs.set_flag("codeWrap", true); }),
            ("markdown-wrapped-light", |s| { scene_markdown(s, true); s.prefs.set_flag("codeWrap", true); }),
            ("markdown-code", |s| scene_markdown_code(s, false, false)),
            ("markdown-code-light", |s| scene_markdown_code(s, true, false)),
            ("markdown-code-wrapped", |s| scene_markdown_code(s, false, true)),
            ("markdown-code-wrapped-light", |s| scene_markdown_code(s, true, true)),
            ("markdown-mermaid", |s| scene_markdown_mermaid(s, false)),
            ("markdown-mermaid-light", |s| scene_markdown_mermaid(s, true)),
            ("plan-implement", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/planned.json")));
                s.prefs = prefs::Prefs::memory();
                s.session = Some(session::Session::recorded("http://127.0.0.1:9", "plan-fixture", serde_json::json!({
                    "chatId":"plan-fixture","harnessId":"fake","status":"idle","workspace":{"id":"ws","path":"/workspace/demo","name":"demo"},
                    "items":[],"pending":[],"capabilities":{"supportsRewind":true,"supportsFork":true}
                })));
                s.turns[0].id = s.source[0].id.clone();
                s.acknowledge_copy(format!("am-{}", s.turns[0].id), true);
            }),
            ("rotation", |s| rotation_ui::scene(s, false)),
            ("rotation-light", |s| rotation_ui::scene(s, true)),
            ("jobs", |s| {
                // Two delegated agents still running and one done, as the status stack's job row draws them.
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/subagents.json")));
                s.jobs = Some(awui_view::job_progress::JobProgress { total: 3, running: 2, queued: 0, done: 1, failed: 0, stopped: 0, active: 2, mode: "inline".into(), shell_jobs: false });
            }),
            ("cold", |s| {
                // A 260k-token chat idle for an hour and a half past its cache: the dock offers to compact first.
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/plain.json")));
                s.prefs = prefs::Prefs::memory();
                s.cold = Some(awui_view::cold_resume::ColdResumeInput {
                    last_activity_at: Some(wall_ms() - 100.0 * 60_000.0),
                    context_tokens: Some(260_000.0),
                    supports_compact: true,
                    ..Default::default()
                });
            }),
            ("limit", |s| {
                // The run stopped on a usage limit that resets in the evening: the dock offers to continue then, or now.
                s.load_record(&limit_record());
                s.prefs = prefs::Prefs::memory();
            }),
            ("limit-set", |s| {
                s.load_record(&limit_record());
                s.prefs = prefs::Prefs::memory();
                s.continue_at = Some(wall_ms() + 3.0 * 3_600_000.0);
            }),
            ("recap", |s| {
                // The showcase record with its Work recap opened: files with their counts and the check it ran.
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
                s.open.insert("recap".into());
            }),
            ("long-history", |s| {
                // A 2 000-turn demo transcript: the drawn turns are the fixture (labels, not
                // harness facts), so the virtual transcript's windowing shows in a still with no
                // server behind it. The ledger seeds the rows exactly as a snapshot merge would.
                // No synthetic Session: its first remote-link observation counts as a record
                // change, and `poll` would re-fold the empty recorded chat over these turns.
                let turns = crate::transcript_rows::long_history();
                s.ledger.merge(&mut s.turns_drawn, &turns);
                s.turns = turns;
                s.player.no_stream = true;
            }),
            ("rec-quiz", |s| s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/quiz.json")))),
            ("rec-ask", |s| s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/ask.json")))),
            ("rec-testrun", |s| s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/testrun.json")))),
            ("rec-todo", |s| s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/todo.json")))),
            ("composer-modes", |s| {
                // A live-looking chat mid-run with two staged images: Steer and Follow-up appear
                // enabled when the harness declares them, as the web's segments are.
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
                s.working = true;
                s.fixture_steer = true;
                s.composer.images.push(make_demo_image(1.0));
                s.composer.images.push(make_demo_image(2.0));
                s.draft = rune::TextEdit::new("one more commit and we are done [Image #1] and [Image #2]");
                s.draft.focused = true;
                s.composer.refs = vec![awui_view::draft_chips::ImageRefRange { id: 1, start: 38, length: 10 }, awui_view::draft_chips::ImageRefRange { id: 2, start: 53, length: 10 }];
            }),
            ("composer-send-queue", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
                s.working = true;
                s.fixture_steer = true;
                s.followup_mode = Some(awui_api::FollowupMode::Queue);
                s.draft = rune::TextEdit::new("queue this work, then stop only when it is the right move");
                s.draft.focused = true;
            }),
            ("composer-send-menu", |s| {
                s.set_scheme(false);
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
                s.working = true;
                s.fixture_steer = true;
                s.composer.send_menu = true;
                s.draft = rune::TextEdit::new("still want this done after the run");
                s.draft.focused = true;
            }),
            ("composer-handoff-menu", |s| {
                s.set_scheme(false);
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
                s.working = true;
                s.fixture_steer = true;
                s.composer.send_menu = true;
                s.composer.then_menu = true;
                s.harnesses = vec![serde_json::from_value(serde_json::json!({"id":"fake-b","displayName":"Fake B","available":true,"capabilities":{},"accent":"#d97757"})).expect("the harness choice")];
                s.draft = rune::TextEdit::new("still want this done after the run");
                s.draft.focused = true;
            }),
            ("composer-send-queue-light", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
                s.working = true;
                s.fixture_steer = true;
                s.followup_mode = Some(awui_api::FollowupMode::Queue);
                s.set_scheme(true);
                s.draft = rune::TextEdit::new("queue this work, then stop only when it is the right move");
                s.draft.focused = true;
            }),
            ("composer-send-menu-base16", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
                s.working = true;
                s.fixture_steer = true;
                s.composer.send_menu = true;
                base16_ocean(s);
                s.draft = rune::TextEdit::new("still want this done after the run");
                s.draft.focused = true;
            }),
            ("composer-images", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
                s.composer.images.push(make_demo_image(1.0));
                s.composer.images.push(make_demo_image(2.0));
                s.composer.images.push(make_demo_image(3.0));
                s.draft = rune::TextEdit::new("compare [Image #1] with [Image #2] then [Image #3]");
                s.draft.focused = true;
                s.composer.refs = vec![awui_view::draft_chips::ImageRefRange { id: 1, start: 8, length: 10 }, awui_view::draft_chips::ImageRefRange { id: 2, start: 24, length: 10 }, awui_view::draft_chips::ImageRefRange { id: 3, start: 41, length: 10 }];
            }),
            ("composer-images-file-only", |s| {
                s.session = Some(session::Session::recorded("http://127.0.0.1:1", "file-only", serde_json::json!({
                    "chatId":"file-only", "harnessId":"fake", "status":"idle", "title":"Read the attached file", "items": [], "pending": [],
                    "workspace":{"id":"ws","path":"/workspace/demo","name":"demo"},
                    "config":{"model":"zeta/text","thinkingLevel":null,"thinkingLevels":[],"models":[{"key":"zeta/text","provider":"zeta","id":"text","name":"Text only","vision":false}]}
                })));
                s.composer.images.push(make_demo_image(1.0));
                s.images.admit(&image_store::pending_key(1.0), scene_picture(480, 300, 2));
                s.draft = rune::TextEdit::new("inspect [Image #1]");
                s.draft.focused = true;
                s.composer.refs = vec![awui_view::draft_chips::ImageRefRange { id: 1, start: 8, length: 10 }];
                s.set_scheme(std::env::args().any(|arg| arg == "--light"));
            }),
            ("composer-paste", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
                let blob = (1..=42).map(|i| format!("row {i}: some server log line mentioning port 4783 and a stack frame\n")).collect::<String>();
                s.composer.pending_paste = Some(blob);
                s.composer.pastes.push(crate::composer_send::ParkedPaste { id: "paste_prev".into(), path: "/tmp/paste-prev.txt".into(), bytes: 812, lines: 18 });
                s.draft = rune::TextEdit::new("here is the log tail");
                s.draft.focused = true;
            }),
            ("composer-focus", |s| {
                // The focus pulse's still: the settled focused card (its 2px ring, the boot pulse
                // landed), as the web's autofocus composer shows it.
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
                s.draft = rune::TextEdit::new("Say what to build next");
                s.draft.set_caret(s.draft.text.len());
                s.draft.focused = true;
                s.set_scheme(false);
            }),
            ("composer-focus-light", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
                s.draft = rune::TextEdit::new("Say what to build next");
                s.draft.set_caret(s.draft.text.len());
                s.draft.focused = true;
                s.set_scheme(true);
            }),
            ("composer-focus-base16", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
                s.draft = rune::TextEdit::new("Say what to build next");
                s.draft.set_caret(s.draft.text.len());
                s.draft.focused = true;
                s.set_scheme(false);
                base16_ocean(s);
            }),
            ("composer-focus-phone", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
                s.draft = rune::TextEdit::new("Say what to build next");
                s.draft.set_caret(s.draft.text.len());
                s.draft.focused = true;
                s.set_scheme(false);
            }),
            ("composer-mentions", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
                s.draft = rune::TextEdit::new("#re");
                s.draft.focused = true;
                s.mention.prompts = Some(vec![
                    awui_view::prompt_blanks::SavedPrompt { id: "review".into(), name: "review".into(), text: "Review {{file}} and list its risks\nwith one-line fixes".into(), updated_at: 0.0 },
                    awui_view::prompt_blanks::SavedPrompt { id: "release".into(), name: "release-notes".into(), text: "Write release notes for {{version}}".into(), updated_at: 0.0 },
                    awui_view::prompt_blanks::SavedPrompt { id: "tidy".into(), name: "tidy".into(), text: "Tidy the imports".into(), updated_at: 0.0 },
                ]);
                s.mention.commands = Some(awui_view::commands::app_command_catalogue());
                s.mention.files = Some(vec!["src/main.rs".into(), "src/web/Composer.tsx".into(), "crates/awui-rune/src/main.rs".into()]);
            }),
            ("composer-mentions-base16", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
                s.draft = rune::TextEdit::new("#re");
                s.draft.focused = true;
                s.mention.prompts = Some(vec![
                    awui_view::prompt_blanks::SavedPrompt { id: "review".into(), name: "review".into(), text: "Review {{file}} and list its risks\nwith one-line fixes".into(), updated_at: 0.0 },
                    awui_view::prompt_blanks::SavedPrompt { id: "release".into(), name: "release-notes".into(), text: "Write release notes for {{version}}".into(), updated_at: 0.0 },
                    awui_view::prompt_blanks::SavedPrompt { id: "tidy".into(), name: "tidy".into(), text: "Tidy the imports".into(), updated_at: 0.0 },
                ]);
                base16_ocean(s);
            }),
            ("saved-prompts", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
                s.prompts.list = Some(vec![
                    awui_view::prompt_blanks::SavedPrompt { id: "review".into(), name: "review".into(), text: "Review {{file}} and list its risks for {{what}}".into(), updated_at: 0.0 },
                    awui_view::prompt_blanks::SavedPrompt { id: "release".into(), name: "release-notes".into(), text: "Write release notes for {{version}}".into(), updated_at: 0.0 },
                    awui_view::prompt_blanks::SavedPrompt { id: "tidy".into(), name: "tidy".into(), text: "Tidy the imports".into(), updated_at: 0.0 },
                ]);
                s.prompts.open = true;
                s.prompts.selected = Some("review".into());
                s.prompts.name = rune::TextEdit::new("review");
                s.prompts.editor = rune::TextEdit::new("Review {{file}} and list its risks for {{what}}");
            }),
            ("saved-prompts-base16", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
                s.prompts.list = Some(vec![
                    awui_view::prompt_blanks::SavedPrompt { id: "review".into(), name: "review".into(), text: "Review {{file}} and list its risks for {{what}}".into(), updated_at: 0.0 },
                    awui_view::prompt_blanks::SavedPrompt { id: "release".into(), name: "release-notes".into(), text: "Write release notes for {{version}}".into(), updated_at: 0.0 },
                    awui_view::prompt_blanks::SavedPrompt { id: "tidy".into(), name: "tidy".into(), text: "Tidy the imports".into(), updated_at: 0.0 },
                ]);
                s.prompts.open = true;
                s.prompts.selected = Some("review".into());
                s.prompts.name = rune::TextEdit::new("review");
                s.prompts.editor = rune::TextEdit::new("Review {{file}} and list its risks for {{what}}");
                base16_ocean(s);
            }),
            ("guest-link", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
                s.guest_share.open = true;
                s.guest_share.created_url = Some("http://127.0.0.1:4783/guest/tok.en-1_x".into());
                s.guest_share.links = Some(vec![
                    crate::guest_ui::GuestLink { id: "g1".into(), expires_at: crate::wall_ms() + 82_800_000.0, claimed: true, pending: vec![crate::guest_ui::GuestMessage { id: "m1".into(), text: "Could you check whether the queue drains after a restart, and say what you find?".into() }] },
                    crate::guest_ui::GuestLink { id: "g2".into(), expires_at: crate::wall_ms() + 43_200_000.0, claimed: false, pending: vec![] },
                ]);
            }),
            ("guest-link-light", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
                s.guest_share.open = true;
                s.guest_share.created_url = Some("http://127.0.0.1:4783/guest/tok.en-1_x".into());
                s.guest_share.links = Some(vec![
                    crate::guest_ui::GuestLink { id: "g1".into(), expires_at: crate::wall_ms() + 82_800_000.0, claimed: true, pending: vec![crate::guest_ui::GuestMessage { id: "m1".into(), text: "Could you check whether the queue drains after a restart, and say what you find?".into() }] },
                ]);
                s.set_scheme(true);
            }),
            ("guest-link-base16", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
                s.guest_share.open = true;
                s.guest_share.links = Some(vec![
                    crate::guest_ui::GuestLink { id: "g1".into(), expires_at: crate::wall_ms() + 82_800_000.0, claimed: true, pending: vec![crate::guest_ui::GuestMessage { id: "m1".into(), text: "Could you check whether the queue drains after a restart, and say what you find?".into() }] },
                ]);
                base16_ocean(s);
            }),
            ("status-git", |s| crate::git_panel_ui::scene(s, false)),
            ("status-git-panel", |s| crate::git_panel_ui::scene(s, true)),
            ("status-git-light", |s| { crate::git_panel_ui::scene(s, true); s.set_scheme(true); }),
            ("status-git-base16", |s| { crate::git_panel_ui::scene(s, true); base16_ocean(s); }),
            ("suggestion", |s| composer_ui::suggestion_scene(s, "Run the tests and commit it")),
            ("suggestion-light", |s| { composer_ui::suggestion_scene(s, "Run the tests and commit it"); s.set_scheme(true); }),
            ("suggestion-base16", |s| { composer_ui::suggestion_scene(s, "Run the tests and commit it"); base16_ocean(s); }),
            ("suggestion-long", |s| composer_ui::suggestion_scene(s, "Check every caller of the parser for the old argument order, then run the whole suite again and commit the fix with a note on why the order changed")),
            ("island", |s| island_ui::scene(s, None)),
            ("island-plan", |s| island_ui::scene(s, Some(awui_view::island::Section::Plan))),
            ("island-activity", |s| island_ui::scene(s, Some(awui_view::island::Section::Activity))),
            ("island-queue", |s| island_ui::scene(s, Some(awui_view::island::Section::Queue))),
            ("island-git", |s| island_ui::scene(s, Some(awui_view::island::Section::Git))),
            ("island-work", |s| island_ui::scene_panel(s, awui_view::island::Section::Activity)),
            ("island-context", |s| island_ui::scene_panel(s, awui_view::island::Section::Context)),
            ("island-context-open", |s| { island_ui::scene_panel(s, awui_view::island::Section::Context); s.island.report = true; }),
            ("island-context-light", |s| { island_ui::scene_panel(s, awui_view::island::Section::Context); s.island.report = true; s.set_scheme(true); }),
            ("island-context-base16", |s| { island_ui::scene_panel(s, awui_view::island::Section::Context); s.island.report = true; base16_ocean(s); }),
            ("island-work-light", |s| { island_ui::scene_panel(s, awui_view::island::Section::Activity); s.set_scheme(true); }),
            ("island-clean", |s| island_ui::scene_clean(s, false)),
            ("island-clean-git", |s| island_ui::scene_clean(s, true)),
            ("island-light", |s| { island_ui::scene(s, None); s.set_scheme(true); }),
            ("island-git-light", |s| { island_ui::scene(s, Some(awui_view::island::Section::Git)); s.set_scheme(true); }),
            ("island-git-base16", |s| { island_ui::scene(s, Some(awui_view::island::Section::Git)); base16_ocean(s); }),
            ("island-plan-light", |s| { island_ui::scene(s, Some(awui_view::island::Section::Plan)); s.set_scheme(true); }),
            ("island-plan-base16", |s| { island_ui::scene(s, Some(awui_view::island::Section::Plan)); base16_ocean(s); }),
            ("status-todos", |s| crate::composer_ui::scene_todos(s, true)),
            ("status-todos-phone", |s| { crate::composer_ui::scene_todos(s, true); s.status_place = awui_api::StatusPlace::Composer; s.open.insert("background".to_string()); s.open.insert("todos".to_string()); }),
            ("status-todos-idle", |s| crate::composer_ui::scene_todos(s, false)),
            ("status-todos-light", |s| { crate::composer_ui::scene_todos(s, true); s.set_scheme(true); }),
            ("status-todos-base16", |s| { crate::composer_ui::scene_todos(s, true); base16_ocean(s); }),
            ("rendered-page", |s| crate::render_ui::scene(s, crate::render_ui::Still::Loading)),
            ("rendered-page-shot", |s| crate::render_ui::scene(s, crate::render_ui::Still::Drawn)),
            ("rendered-page-failed", |s| crate::render_ui::scene(s, crate::render_ui::Still::Failed)),
            ("rendered-page-light", |s| { crate::render_ui::scene(s, crate::render_ui::Still::Drawn); s.set_scheme(true); }),
            ("rendered-page-base16", |s| { crate::render_ui::scene(s, crate::render_ui::Still::Drawn); base16_ocean(s); }),
            ("pinned-page", |s| crate::pinned_page_ui::scene(s)),
            ("pinned-page-light", |s| { crate::pinned_page_ui::scene(s); s.set_scheme(true); }),
            ("composer-voice-recording", |s| crate::voice_ui::scene_recording(s)),
            ("composer-voice-toggle", |s| crate::voice_ui::scene_toggle(s, false)),
            ("composer-voice-toggle-light", |s| crate::voice_ui::scene_toggle(s, true)),
            ("start-voice", |s| { crate::start_ui::scene(s); crate::voice_ui::scene_start(s); }),
            ("composer-voice-transcribing", |s| crate::voice_ui::scene_transcribing(s, false)),
            ("composer-voice-transcribing-light", |s| crate::voice_ui::scene_transcribing(s, true)),
            ("settings-voice", |s| crate::voice_ui::scene_settings(s, false)),
            ("settings-voice-light", |s| crate::voice_ui::scene_settings(s, true)),
            ("fallback-card", |s| fallback_ui::scene(s, false)),
            ("fallback-card-light", |s| fallback_ui::scene(s, true)),
            ("fallback-settings", |s| fallback_settings_ui::scene(s, false)),
            ("fallback-settings-light", |s| fallback_settings_ui::scene(s, true)),
            ("composer-stash", |s| crate::stash_ui::scene(s)),
            ("composer-stash-base16", |s| { crate::stash_ui::scene(s); base16_ocean(s); }),
            ("composer-stash-note", |s| crate::stash_ui::scene_note(s)),
            ("composer-chain", |s| crate::chain_ui::scene(s)),
            ("composer-chain-phone", |s| { crate::chain_ui::scene(s); s.status_place = awui_api::StatusPlace::Composer; }),
            ("composer-chain-base16", |s| { crate::chain_ui::scene(s); base16_ocean(s); }),
            ("composer-slash", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
                s.draft = rune::TextEdit::new("/");
                s.draft.focused = true;
                s.mention.commands = Some(awui_view::commands::app_command_catalogue());
            }),
            ("composer-history", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
                // Recall prior prompts on this chat: the field shows the newest one back from ↑,
                // with the caret at the end and Steer/Follow-up hidden because nothing is running.
                let user_prompts: Vec<String> = s.chat_items.iter().filter_map(|item| match item {
                    awui_view::turns::ChatItem::User(u) => Some(u.text.trim().to_string()),
                    _ => None,
                }).filter(|t| !t.is_empty()).collect();
                if let Some(text) = user_prompts.last() {
                    s.draft = rune::TextEdit::new(text);
                    s.draft.focused = true;
                    s.recall = Some(awui_view::prompt_history::Recall { index: 0, text: text.clone() });
                }
            }),
            ("header-order", scene_header_order),
            ("header-order-stored", scene_header_order_stored),
            ("header-order-phone", scene_header_order_phone),
            ("header-identity", scene_header_identity),
            ("more", |s| s.more_open = true),
            ("more-narrow", |s| {
                s.load_fixture("showcase");
                s.open_file("src/theme.rs", include_str!("theme.rs"));
                s.more_open = true;
            }),
            ("file", |s| {
                s.load_fixture("showcase");
                s.open_file("src/theme.rs", include_str!("theme.rs"));
            }),
            ("file-light", |s| {
                s.load_fixture("showcase");
                s.open_file("src/theme.rs", include_str!("theme.rs"));
                s.set_scheme(true);
            }),
            ("file-goto", code_ui::scene_goto),
            ("file-goto-base16", |s| { code_ui::scene_goto(s); base16_ocean(s); }),
            ("file-long-path", code_ui::scene_long_path),
            ("file-unknown", code_ui::scene_unknown),
            ("file-preview", code_ui::scene_preview),
            ("file-image", code_ui::scene_image),
            ("file-marked", code_ui::scene_marked),
            ("file-marked-dark", |s| { code_ui::scene_marked(s); s.theme = theme::Theme::dark(); s.kit = kit_for(&s.theme); }),
            ("file-marked-light", |s| { code_ui::scene_marked(s); s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); }),
            ("file-hover", file_preview_ui::scene),
            ("file-hover-dark", |s| { file_preview_ui::scene(s); s.theme = theme::Theme::dark(); s.kit = kit_for(&s.theme); }),
            ("file-hover-light", |s| { file_preview_ui::scene(s); s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); }),
            ("document", document_ui::scene),
            ("document-dark", |s| { document_ui::scene(s); s.theme = theme::Theme::dark(); s.kit = kit_for(&s.theme); }),
            ("document-light", |s| { document_ui::scene(s); s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); }),
            ("document-picker", document_ui::scene_picker),
            ("document-picker-dark", |s| { document_ui::scene_picker(s); s.theme = theme::Theme::dark(); s.kit = kit_for(&s.theme); }),
            ("document-picker-light", |s| { document_ui::scene_picker(s); s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); }),
            ("file-changed", code_ui::scene_changed),
            ("file-changed-dark", |s| { code_ui::scene_changed(s); s.theme = theme::Theme::dark(); s.kit = kit_for(&s.theme); }),
            ("file-changed-light", |s| { code_ui::scene_changed(s); s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); }),
            ("file-goto-dark2", |s| { code_ui::scene_goto(s); s.theme = theme::Theme::dark(); s.kit = kit_for(&s.theme); }),
            ("file-goto-light2", |s| { code_ui::scene_goto(s); s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); }),
            ("project-search-dark", |s| { crate::project_search_ui::scene(s); s.theme = theme::Theme::dark(); s.kit = kit_for(&s.theme); }),
            ("project-search-light", |s| { crate::project_search_ui::scene(s); s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); }),
            ("file-binary", code_ui::scene_binary),
            ("project-search", crate::project_search_ui::scene),
            ("review", |s| {
                s.session=Some(session::Session::recorded("http://127.0.0.1:1","review-demo",serde_json::json!({
                    "chatId":"review-demo", "sessionId":"fake:review-demo", "harnessId":"fake", "title":"Review comments",
                    "status":"idle", "workspace":{"id":"src", "path":"/tmp/project", "name":"src"},
                    "config":{},"capabilities":{},"pending":[],
                    "items":[
                        {"kind":"user","id":"u1","text":"Make the quantity name clearer"},
                        {"kind":"tool","id":"t1","name":"edit","category":"edit","status":"done","args":"{}","output":"","truncated":false,"summary":"/tmp/project/src/main.rs","paths":["/tmp/project/src/main.rs"],"diff":{"added":1,"removed":1,"lines":[
                            {"kind":"del","line":1,"text":"let total = qty;"},
                            {"kind":"add","line":1,"text":"let total = quantity;"},
                            {"kind":"gap","line":null,"text":"2 unchanged lines"}
                        ]}}
                    ]
                })));
                s.apply_session();
                s.review_ui.replace(vec![serde_json::from_value(serde_json::json!({
                    "id":"th1","chatId":"review-demo","anchor":{"path":"src/main.rs","side":"add","line":1,"hash":"c367fa25","text":"let total = quantity;"},
                    "notes":[{"id":"n1","text":"Make the quantity name clearer","at":1}],"status":"open","createdAt":1
                })).unwrap()]);
                // This scene already owns a complete recorded read, not an outstanding live-server poll.
                s.review_chat = Some("review-demo".into());
                s.review_signature = review_threads_ui::signature(&review_threads_ui::current_files(s));
                s.open_review();
            }),
            ("showcase", |s| {
                s.load_fixture("showcase");
            }),
            ("showcase-open", |s| {
                s.load_fixture("showcase");
                s.open.insert("proc-p1".to_string());
            }),
            ("rich", |s| {
                s.load_fixture("rich");
            }),
            ("agents", |s| {
                s.load_fixture("agents");
                s.open.insert("proc-p1".to_string());
                s.open.insert("agents-a1".to_string());
            }),
            ("planned", |s| {
                s.load_fixture("planned");
                s.todos = fixture::todos();
            }),
            ("todos-open", |s| {
                s.load_fixture("planned");
                s.todos = fixture::todos();
                s.open.insert("todos".to_string());
            }),
            ("tools-open", |s| {
                s.load_fixture("showcase");
                s.open.insert("proc-p1".to_string());
                s.open.insert("call-t1".to_string());
                s.open.insert("call-t3".to_string());
            }),
            // CHAT-06a: a running test command — its meter under the row and the terminal cursor; a failed run under it.
            ("command-running", |s| scene_command(s, true, false)),
            ("command-running-light", |s| scene_command(s, true, true)),
            ("command-failed", |s| scene_command(s, false, false)),
            ("command-failed-light", |s| scene_command(s, false, true)),
            // CHAT-06a: the recorded showcase's command (chip, $ prompt) and its read + web fetch heads.
            ("command-record", |s| scene_record_tools(s, false, true)),
            ("command-record-light", |s| scene_record_tools(s, true, true)),
            ("tools-record", |s| scene_record_tools(s, false, false)),
            ("tools-record-light", |s| scene_record_tools(s, true, false)),
            ("web-record", |s| scene_record_tools_want(s, false, false, true)),
            ("web-record-light", |s| scene_record_tools_want(s, true, false, true)),
            // CHAT-06b: the recorded edit diff and a generated diff past the 400-line fold.
            ("edit-record", |s| scene_record_edit(s, false)),
            ("edit-record-light", |s| scene_record_edit(s, true)),
            ("edit-large", |s| scene_edit_large(s, false, false)),
            ("edit-large-light", |s| scene_edit_large(s, true, false)),
            ("edit-large-open", |s| scene_edit_large(s, false, true)),
            // CHAT-06b: a todo call's checklist (recorded ops, and phases with every status).
            ("todo-record", |s| scene_record_todo(s, false)),
            ("todo-record-light", |s| scene_record_todo(s, true)),
            ("todo-phases", |s| scene_todo_phases(s, false)),
            ("todo-phases-light", |s| scene_todo_phases(s, true)),
            // CHAT-06b: a proposed plan as full Markdown (headings, prose, lists, a fence, a link).
            ("plan-record", |s| scene_plan_record(s, false)),
            ("plan-record-light", |s| scene_plan_record(s, true)),
            // CHAT-06c: a codemode script's calls, folded source, diff and output.
            ("script-record", |s| scene_script_record(s, false)),
            ("script-record-light", |s| scene_script_record(s, true)),
            ("stopwatch", |s| scene_stopwatch(s, false)),
            ("stopwatch-light", |s| scene_stopwatch(s, true)),
            ("eval-cells", |s| scene_eval_cells(s, false, "fake-eval-1")),
            ("eval-cells-light", |s| scene_eval_cells(s, true, "fake-eval-1")),
            ("eval-diff", |s| scene_eval_cells(s, false, "fake-eval-2")),
            ("eval-diff-light", |s| scene_eval_cells(s, true, "fake-eval-2")),
            ("eval-failed", |s| scene_eval_cells(s, false, "fake-eval-3")),
            ("codex-exec", |s| scene_codex_exec(s, false)),
            ("codex-exec-light", |s| scene_codex_exec(s, true)),
            ("script-many", |s| scene_script_many(s, false)),
            ("script-many-light", |s| scene_script_many(s, true)),
            // CHAT-06c: the same recorded showcase turn in each tool skin.
            ("skin-cards", |s| scene_skin_showcase(s, false, awui_client::ToolStyle::Cards)),
            ("skin-cards-light", |s| scene_skin_showcase(s, true, awui_client::ToolStyle::Cards)),
            ("skin-lines", |s| scene_skin_showcase(s, false, awui_client::ToolStyle::Lines)),
            ("skin-lines-light", |s| scene_skin_showcase(s, true, awui_client::ToolStyle::Lines)),
            ("skin-zen", |s| scene_skin_showcase(s, false, awui_client::ToolStyle::Zen)),
            ("skin-zen-light", |s| scene_skin_showcase(s, true, awui_client::ToolStyle::Zen)),
            ("skin-zen-running", |s| scene_skin_zen_running(s, false)),
            ("skin-zen-running-light", |s| scene_skin_zen_running(s, true)),
            ("ask", |s| {
                s.load_fixture("ask");
            }),
            // Two and three approvals waiting: the front card alone, its sheets behind it, the count in its strip.
            ("approval-queued-1", |s| {
                s.load_fixture("ask");
                let mut second = fixture::approval();
                second.id = "q2".into();
                second.title = "Allow tool: write".into();
                s.requests.push(second);
            }),
            ("approval-queued", |s| {
                s.load_fixture("ask");
                for (id, title) in [("q2", "Allow tool: write"), ("q3", "Allow tool: bash")] {
                    let mut next = fixture::approval();
                    next.id = id.into();
                    next.title = title.into();
                    s.requests.push(next);
                }
            }),
            // Every human answer: the masked secret, the optional denial note, the native form,
            // an answered card's folded line, and Stop wired to the run. The theatre piece is the
            // state each scene leaves behind, not a screenshot-only arrangement.
            ("secret-question", |s| {
                s.load_fixture("ask");
                let secret = fixture::secret_request();
                s.request_drafts.answers.insert(secret.id.clone(), rune::TextEdit::new("hunter2-not-real").secure());
                s.requests = vec![secret];
                s.request_data(s.now);
            }),
            ("denial-reason", |s| {
                s.load_fixture("ask");
                let first = s.requests[0].id.clone();
                s.request_drafts.reason_open.insert(first.clone());
                s.request_drafts.reasons.insert(first, rune::TextEdit::new("The project rule is to read files through the file viewer."));
            }),
            ("form-question", |s| {
                s.load_fixture("quiz");
                s.requests = vec![fixture::form_request()];
                s.request_data(s.now);
            }),
            ("request-folded", |s| {
                s.load_fixture("ask");
                let request = s.requests[0].clone();
                s.fold_answer(&request, session::Answer::Deny);
                s.requests.clear();
            }),
            ("request-stop", |s| {
                s.load_fixture("ask");
                s.working = true;
            }),
            ("quiz", |s| {
                s.load_fixture("quiz");
            }),
            ("quiz-described", |s| {
                s.load_fixture("quiz");
                s.requests = vec![fixture::question_described()];
            }),
            ("running", |s| {
                s.load_fixture("running");
            }),
            // A frozen live run for the Stop button's ring (polish item 1). Its arc samples come from
            // the real frame clock, not a second server or a different composer fixture.
            ("stop-orbit", scene_stop_orbit),
            ("stop-orbit-simple", |s| {
                scene_stop_orbit(s);
                s.prefs.set_flag("liquidEffects", false);
            }),
            ("stop-orbit-base16", |s| {
                scene_stop_orbit(s);
                scene_base16_theme(s);
            }),
            ("failed", |s| {
                s.load_fixture("failed");
                s.open.insert("proc-p1".to_string());
                s.open.insert("call-t2".to_string());
            }),
            ("all", |s| {
                s.load_fixture("all");
            }),
            ("queue", |s| {
                s.load_fixture("running");
                s.working = true;
                s.queued = vec![
                    Queued { id: "u2".into(), text: "then update the docs too".into(), steering: false },
                    Queued { id: "u3".into(), text: "and run the full test suite afterwards".into(), steering: false },
                ];
            }),
            ("composer-queue", |s| {
                s.load_fixture("running");
                s.working = true;
                s.queue = awui_api::QueueState { ids: vec![], steering: vec!["Correct the event order first".into()], follow_up: vec!["Then verify the live queue against the server".into(),"Run the focused queue tests after that".into()] };
                s.queued = queue_ui::rows(&s.queue);
                s.queue_edit = queue_ui::edit(1, &s.queue);
            }),
            ("context-empty", |s| context_details::scene(s, None, false, false, true)),
            ("context-live", |s| context_details::scene(s, Some(42.0), false, false, false)),
            ("context-full", |s| context_details::scene(s, Some(93.0), false, false, true)),
            ("context-full-dark", |s| { context_details::scene(s, Some(93.0), false, false, true); s.theme = theme::Theme::dark(); s.kit = kit_for(&s.theme); }),
            ("context-draft", |s| context_details::scene(s, Some(89.5), true, false, true)),
            ("context-compacting", |s| context_details::scene(s, Some(76.0), false, true, true)),
            ("context-base16", |s| {
                context_details::scene(s, Some(76.0), true, false, true);
                s.theme = theme::Theme::dark().with_server(&awui_client::ServerTheme {
                    source:"library".into(),name:Some("Base16 Ocean".into()),polarity:Some("dark".into()),
                    vars:[("bg","#2b303b"),("surface","#343d46"),("surface-2","#4f5b66"),("text","#eff1f5"),("text-2","#c0c5ce"),("muted-text","#a7adba"),("accent","#8fa1b3"),("accent-fg","#0f1115"),("warn","#ebcb8b"),("danger","#bf616a"),("ok","#a3be8c"),("info","#96b5b4"),("thinking","#b48ead"),("orange","#d08770")].into_iter().map(|(k,v)|(format!("--{k}"),v.into())).collect(),
                });
                s.kit = kit_for(&s.theme);
            }),
            ("composer-queue-base16", |s| {
                s.load_fixture("running"); s.working = true;
                s.queue = awui_api::QueueState { ids: vec![], steering: vec!["Correct the event order first".into()], follow_up: vec!["Then verify the live queue against the server".into()] };
                s.queued = queue_ui::rows(&s.queue);
                s.queue_edit = queue_ui::edit(1, &s.queue);
                s.theme = theme::Theme::dark().with_server(&awui_client::ServerTheme { source:"library".into(),name:Some("Base16 Ocean".into()),polarity:Some("dark".into()),vars:[("bg","#2b303b"),("text","#eff1f5"),("accent","#8fa1b3"),("muted-text","#a7adba")].into_iter().map(|(k,v)|(format!("--{k}"),v.into())).collect() });
                s.kit = kit_for(&s.theme);
            }),
            ("races", |s| {
                s.load_fixture("showcase");
                s.open_race(None);
            }),
            ("race", |s| {
                s.load_fixture("showcase");
                s.open_race(Some("sample".into()));
                s.races.diff = Some(("77777777-7777-4777-8777-777777777777".into(), "src/greeting.ts".into(), serde_json::from_value(serde_json::json!({"added": 2, "removed": 1, "lines": [
                    {"kind": "hunk", "text": "@@ -1,3 +1,4 @@", "oldStart": 1, "newStart": 1},
                    {"kind": "ctx", "text": "export function greet(name: string) {"},
                    {"kind": "del", "text": "  return 'hi ' + name;"},
                    {"kind": "add", "text": "  return `Hello, ${name}!`;"},
                    {"kind": "add", "text": "}"}
                ]})).ok()));
            }),
            ("race-picked", |s| {
                s.load_fixture("showcase");
                s.open_race(Some("sample".into()));
                s.race_pick("77777777-7777-4777-8777-777777777777");
                s.races.discard.push("88888888-8888-4888-8888-888888888888".into());
            }),
            ("status-panel", |s| {
                s.load_fixture("running");
                s.working = true;
                s.todos = fixture::todos();
                s.queued = vec![Queued { id: "u2".into(), text: "then update the docs too".into(), steering: false }];
                s.status_place = awui_api::StatusPlace::Panel;
                s.ctx_open = true;
            }),
            ("status-panel-shut", |s| {
                s.load_fixture("running");
                s.working = true;
                s.todos = fixture::todos();
                s.queued = vec![Queued { id: "u2".into(), text: "then update the docs too".into(), steering: false }];
                s.status_place = awui_api::StatusPlace::Panel;
            }),
            ("toasts", |s| {
                s.load_fixture("showcase");
                s.toasts.push("c1", "Restyle an empty state finished", toasts::Kind::Ok, 0.0);
                s.toasts.push("c2", "Fix the approval card needs you", toasts::Kind::Warn, 0.0);
                s.toasts.push("c3", "Session search failed to start", toasts::Kind::Danger, 0.0);
            }),
            // Gap 9: arrivals carry their chat into the dock. The same merge key means a second ask on
            // one session bumps the count rather than stacking duplicates, and the open chat stays silent.
            ("toast-arrival", |s| {
                s.load_fixture("showcase");
                s.toasts.push_session("session-run-42", "Port the request cards finished", toasts::Kind::Ok, 0.0);
                s.toasts.push_session("session-run-43", "Pick a markdown renderer needs you", toasts::Kind::Warn, 0.0);
            }),
            ("toast-open", |s| {
                s.load_fixture("showcase");
                s.toasts.push_session("session-run-42", "Port the request cards finished", toasts::Kind::Ok, 0.0);
            }),
            ("toast-background", |s| {
                s.load_fixture("showcase");
                s.toasts.push_session("session-run-42", "Port the request cards finished", toasts::Kind::Ok, 0.0);
                s.toasts.push_session("session-run-42", "Port the request cards finished", toasts::Kind::Ok, 0.0);
                s.toasts.push_session("session-run-43", "Pick a markdown renderer needs you", toasts::Kind::Warn, 0.0);
            }),
            ("toast-focused", |s| {
                s.load_fixture("ask");
            }),
            // An undo card in front of a pinned-open overflow: the fan, the count button, and
            // the "+N" that pins it are the picture.
            ("toast-undo", scene_toast_undo),
            ("toast-undo-dark", |s| {
                scene_toast_undo(s);
                s.theme = theme::Theme::dark();
                s.kit = kit_for(&s.theme);
            }),
            ("notice-approval", |s| {
                s.load_fixture("ask");
                s.toasts.push_session("session-run-43", "Run the migrations needs you", toasts::Kind::Warn, 0.0);
            }),
            ("context", |s| {
                s.load_fixture("showcase");
                s.ctx_open = true;
            }),
            // The panel with something to say: agents, a request, and enough prompts for the chapters card.
            ("floating-evidence", |s| scene_evidence_context(s)),
            ("context-panel", |s| scene_context_panel(s, false)),
            ("approval-summary-pill", |s| { s.load_fixture("ask"); s.ctx_open = true; s.ctx_cards.insert("questions".into(), false); }),
            ("approval-summary-details", |s| { s.load_fixture("ask"); s.ctx_open = true; s.ctx_cards.insert("questions".into(), true); }),
            ("context-panel-light", |s| scene_context_panel(s, true)),
            ("context-sheet", |s| { scene_context_panel(s, false); s.ctx_open = true; }),
            ("context-sheet-light", |s| { scene_context_panel(s, true); s.ctx_open = true; }),
            ("context-header-light", |s| { scene_context_panel(s, true); s.ctx_open = false; }),
            ("context-header", |s| { scene_context_panel(s, false); s.ctx_open = false; }),
            ("context-rail", |s| { scene_context_panel(s, false); s.ctx_open = false; }),
            ("context-float-work", |s| { scene_context_panel(s, false); s.open_terminal(); s.ctx_selected = false; }),
            ("context-pinned", |s| { scene_context_panel(s, false); s.ctx_open = true; s.ctx_selected = true; }),
            ("context-float-base16", |s| { scene_context_panel(s, false); s.ctx_open = true; base16_ocean(s); }),
            ("context-float-base16-light", |s| { scene_context_panel(s, false); s.ctx_open = true; base16_ocean(s); s.theme = theme::Theme::light(); }),
            ("context-pi-codemode", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/pi-native-codemode.json")));
                s.ctx_open = true;
            }),
            ("context-busy", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/subagents.json")));
                let mut turns = s.turns.clone();
                for (i, prompt) in ["Check the stream replays a gap as a snapshot", "Rewrite the sidebar filters as a pure model", "Find where the server starts"].iter().enumerate() {
                    if let Some(t) = turns.first().cloned() {
                        let mut t = t;
                        t.id = format!("extra-{i}");
                        t.prompt = prompt.to_string();
                        t.process = None;
                        turns.insert(0, t);
                    }
                }
                for step in turns.iter_mut().filter_map(|t| t.process.as_mut()).flat_map(|p| p.steps.iter_mut()) {
                    if let model::Step::Agents { jobs, .. } = step {
                        *jobs = fixture::jobs();
                    }
                }
                s.turns = turns;
                // The extra prompts exist only in the drawn turns, so the scene is a demo: no record stands behind it.
                s.source.clear();
                s.chat_items.clear();
                s.requests.push(Request {
                    id: "r1".into(),
                    kind: model::RequestKind::Approval,
                    title: "Allow tool: read".into(),
                    detail: String::new(),
                    subject: "The fake agent wants to read README.md".into(),
                    waited: 2,
                    expires_at: None,
                    details: Vec::new(),
                    prefill: String::new(),
                    placeholder: String::new(),
                });
                s.ctx_open = true;
            }),
            ("palette", |s| {
                s.load_fixture("showcase");
                palette_ui::open(s);
            }),
            ("settings", |s| {
                s.load_fixture("showcase");
                s.settings.open = true;
                s.appearance.server_version = "0.0.3".into();
                s.settings.draft = Some(settings_ui::sample_draft());
                s.settings.reseed();
                s.settings.section = settings_ui::section_at("look");
                s.scene_scroll = Some("followup-1".into());
            }),
            ("usage", |s| s.open_usage()),
            ("dashboard", |s| { s.theme = theme::Theme::dark(); s.kit = kit_for(&s.theme); crate::dashboard_ui::sample(s); crate::dashboard_ui::open(s); crate::dashboard_ui::sample(s); s.dashboard.open = true; }),
            ("dashboard-light", |s| { s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); crate::dashboard_ui::sample(s); crate::dashboard_ui::open(s); crate::dashboard_ui::sample(s); s.dashboard.open = true; }),
            ("dashboard-empty", |s| { crate::dashboard_ui::open(s); }),
            ("dashboard-filter", |s| { s.theme = theme::Theme::dark(); s.kit = kit_for(&s.theme); crate::dashboard_ui::sample(s); crate::dashboard_ui::open(s); crate::dashboard_ui::sample(s); s.dashboard.open = true; s.dashboard.filter_menu = Some(crate::dashboard_ui::FilterKind::Project); }),
            ("usage-dark", |s| {
                s.theme = theme::Theme::dark();
                s.kit = kit_for(&s.theme);
                s.open_usage();
            }),
            ("ripple", |s| {
                s.load_fixture("showcase");
                s.settings.open = true;
                s.settings.section = crate::settings_ui::section_at("agents");
                s.settings.draft = Some(settings_ui::sample_draft());
                s.settings.reseed();
                if let Some(d) = s.settings.draft.as_mut() {
                    d.set_harness_enabled("grok", false);
                }
                // Three ripples frozen mid-spread: the Save button, an off switch, and an on switch.
                ripple::start_at("save-button", 28.0, 18.0, 64.0, 36.0, -0.22);
                ripple::start_at("switch-Grok Build", 24.0, 10.0, 34.0, 20.0, -0.15);
                ripple::start_at("switch-Pi", 8.0, 10.0, 34.0, 20.0, -0.30);
            }),
            ("ripple-row", |s| {
                scene_session_nav(s, "row-hover");
                let index = first_drawn_row(s);
                let key = s.rows.get(index).map(|row| format!("session-{}", row.id)).expect("a hovered session row");
                ripple::start_at(&key, 84.0, 16.0, 258.0, 44.0, -0.20);
            }),
            ("ripple-tab-menu", |s| {
                scene_tabs(s, false);
                s.tab_controls.action = Some(s.tab_lifecycle.state.tabs[0].key.clone());
                ripple::start_at("tab-1", 84.0, 18.0, 220.0, 36.0, -0.20);
                ripple::start_at("tab-close-action", 42.0, 18.0, 196.0, 38.0, -0.15);
            }),
            // CHAT-04 reading tools: find's exact marks, the rail's current and live states, the chapters card's marks,
            // and the sticky prompt reading a turn whose answer is still on screen.
            ("find-glyphs", reading_scene::find_glyphs),
            ("find-glyphs-base16", reading_scene::find_glyphs_base16),
            ("find-answer", reading_scene::find_answer),
            ("chapters", reading_scene::chapters),
            ("chapter-marks", reading_scene::chapter_marks),
            ("sticky-answer", reading_scene::sticky_answer),
            ("find-glyphs-light", |s| { reading_scene::find_glyphs(s); reading_scene::scheme(s, true); }),
            ("find-answer-light", |s| { reading_scene::find_answer(s); reading_scene::scheme(s, true); }),
            ("chapters-light", |s| { reading_scene::chapters(s); reading_scene::scheme(s, true); }),
            ("chapter-marks-light", |s| { reading_scene::chapter_marks(s); reading_scene::scheme(s, true); }),
            ("sticky-answer-light", |s| { reading_scene::sticky_answer(s); reading_scene::scheme(s, true); }),
            ("find-exact", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
                find_ui::open(s);
            }),
            ("find", |s| {
                s.load_fixture("rich");
                find_ui::open(s);
                s.find.text = rune::TextEdit::new("session");
                s.find.text.focused = false;
            }),
            ("stack", |s| {
                s.load_fixture("showcase");
                FROM_END.with(|end| end.set(400.0));
                s.scrolled_up = true;
                s.stage_hover = true;
            }),
            ("island-open", |s| {
                s.load_fixture("showcase");
                FROM_END.with(|end| end.set(400.0));
                s.scrolled_up = true;
                s.island.open = true;
                s.stage_hover = true;
            }),
            ("end-pill", |s| {
                s.load_fixture("rich");
                FROM_END.with(|end| end.set(400.0));
                s.scrolled_up = true;
                s.stage_hover = true;
            }),
            ("work", |s| {
                s.load_fixture("rich");
                s.ctx_open = true;
                s.work = context_ui::sample_work();
            }),
            ("rail-peek", |s| {
                s.load_fixture("rich");
                s.sidebar_pref = Some(false);
                s.rail_peek = Some(feed::RowState::Working);
            }),
            ("rail", |s| {
                s.load_fixture("rich");
                s.sidebar_pref = Some(false);
            }),
            ("layout-rail", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
                s.prefs = prefs::Prefs::memory();
                *s.sessions = inbox::demo_overview(&crate::feed::inbox(12), wall_ms());
                s.inbox = inbox::inbox(&s.sessions, wall_ms());
                s.rows = s.inbox.rows.clone();
                s.sidebar_pref = None;
                s.sidebar_collapsed = false;
                s.sidebar_width = None;
                s.opened_while_narrow = false;
                s.sidebar_animating = false;
                s.autocollapse = true;
            }),
            ("layout-work", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
                s.prefs = prefs::Prefs::memory();
                *s.sessions = inbox::demo_overview(&crate::feed::inbox(12), wall_ms());
                s.inbox = inbox::inbox(&s.sessions, wall_ms());
                s.rows = s.inbox.rows.clone();
                s.sidebar_pref = Some(true);
                s.ctx_open = true;
                s.work = context_ui::sample_work();
            }),
            ("layout-terminal", |s| {
                s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
                s.prefs = prefs::Prefs::memory();
                *s.sessions = inbox::demo_overview(&crate::feed::inbox(12), wall_ms());
                s.inbox = inbox::inbox(&s.sessions, wall_ms());
                s.rows = s.inbox.rows.clone();
                s.sidebar_pref = Some(true);
                s.open_terminal();
            }),
            ("sheet", |s| {
                s.load_fixture("rich");
                s.sidebar_pref = Some(true);
            }),
            ("compare", |s| s.open_compare()),
            ("rename", |s| {
                s.load_fixture("showcase");
                rename_ui::open(s);
            }),
            ("rename-dark", |s| {
                s.load_fixture("showcase");
                s.theme = theme::Theme::dark();
                s.kit = kit_for(&s.theme);
                rename_ui::open(s);
            }),
            ("rename-light", |s| {
                s.load_fixture("showcase");
                s.theme = theme::Theme::light();
                s.kit = kit_for(&s.theme);
                rename_ui::open(s);
            }),
            ("shortcuts", |s| {
                s.load_fixture("showcase");
                s.shortcuts_open = true;
                s.theme = theme::Theme::dark();
                s.kit = kit_for(&s.theme);
            }),
            ("shortcuts-filtered", |s| {
                s.load_fixture("showcase");
                crate::shortcuts_ui::open(s);
                s.shortcuts_query = TextEdit::new("tab");
                s.shortcuts_query.focused = true;
                s.theme = theme::Theme::dark();
                s.kit = kit_for(&s.theme);
            }),
            ("shortcuts-light", |s| {
                s.load_fixture("showcase");
                s.shortcuts_open = true;
                s.theme = theme::Theme::light();
                s.kit = kit_for(&s.theme);
            }),
            ("shortcuts-filtered-light", |s| {
                s.load_fixture("showcase");
                crate::shortcuts_ui::open(s);
                s.shortcuts_query = TextEdit::new("tab");
                s.shortcuts_query.focused = true;
                s.theme = theme::Theme::light();
                s.kit = kit_for(&s.theme);
            }),
            ("github", |s| s.open_github()),
            ("github-foreign", |s| {
                s.open_github();
                s.github.foreign_remote=true;
                s.github.read_error=false;
                let status:awui_api::GithubStatus=serde_json::from_value(serde_json::json!({
                    "available":true,"branch":"rust","upstream":"origin/rust","ahead":2,"remoteBehind":0,"remoteUrl":"git@gitlab.com:example/repo.git"
                })).unwrap();
                s.github.view=Some(awui_view::github::GithubView::from_responses(&status,None,&[],false));
                s.github.status=Some(status);
                s.github.stack=None;
                s.github.watch=None;
            }),
            ("github-tour", |s| {
                s.open_github();
                s.github_tour(412, false);
                s.tour_step(1);
            }),
            ("github-stack", |s| {
                s.open_github();
                if let Some(view) = s.github.view.as_mut() {
                    view.can_create_pr = true;
                }
                s.github.stack_open = true;
                s.github.above = TextEdit::new("105");
            }),
            ("github-repair", |s| {
                s.open_github();
                s.github.repair_open = true;
            }),
            ("github-write", |s| {
                s.open_github();
                if let Some(view) = s.github.view.as_mut() {
                    view.pr = None;
                    view.checks.clear();
                    view.can_create_pr = true;
                }
                s.github_draft();
            }),
            ("github-writing", |s| {
                s.open_github();
                if let Some(view) = s.github.view.as_mut() {
                    view.pr = None;
                    view.checks.clear();
                    view.can_create_pr = true;
                }
                s.github.pr_busy = Some("draft");
            }),
            ("terminal", |s| s.open_terminal()),
            ("terminal-strip", |s| { scene_tabs(s, false); s.open_terminal(); }),
            ("terminal-strip-light", |s| { scene_tabs(s, false); s.open_terminal(); s.theme = theme::Theme::light(); s.kit = kit_for(&s.theme); }),
            ("terminal-select", |s| {
                s.open_terminal();
                s.term.selection = Some(((1, 10), (3, 30)));
            }),
            ("terminal-styles", |s| {
                s.open_terminal();
                s.term.show_styles();
            }),
            ("terminal-styles-light", |s| {
                s.set_scheme(true);
                s.open_terminal();
                s.term.show_styles();
            }),
            ("terminal-styles-base16", |s| {
                base16_ocean(s);
                s.open_terminal();
                s.term.show_styles();
            }),
            ("terminal-tabs", |s| {
                s.open_terminal();
                if let Some(local) = s.term.tabs.first_mut() { local.label = "awui".to_string(); }
                s.term.targets = vec![terminal_ui::ComputerTarget { id: "lab00002".to_string(), name: "Lab".to_string() }];
                let tab = terminal_ui::TermTab::computer(&s.term.targets[0].clone(), "/home/lab/awui");
                s.term.tabs.push(tab.clone());
                s.term.active_key = tab.key.clone();
                s.term_open_active();
            }),
            ("terminal-new", |s| {
                s.open_terminal();
                if let Some(local) = s.term.tabs.first_mut() { local.label = "awui".to_string(); }
                s.term.targets = vec![terminal_ui::ComputerTarget { id: "lab00002".to_string(), name: "Lab".to_string() }];
                s.term.menu_open = true;
                s.term.folder_for = Some("lab00002".to_string());
                s.term.folder = TextEdit::new("/home/lab/awui");
            }),
            ("settings-agents", |s| {
                s.load_fixture("showcase");
                s.settings.open = true;
                s.settings.section = crate::settings_ui::section_at("agents");
                s.settings.draft = Some(settings_ui::sample_draft());
                if let Some(d) = s.settings.draft.as_mut() {
                    d.set_harness_enabled("grok", false);
                    d.move_harness(2, 1);
                    d.harness_check_minutes = "15".into();
                }
                s.settings.reseed();
            }),
            ("settings-agents-lower", |s| {
                s.load_fixture("showcase");
                s.settings.open = true;
                s.settings.section = crate::settings_ui::section_at("agents");
                s.settings.draft = Some(settings_ui::sample_draft());
                if let Some(d) = s.settings.draft.as_mut() {
                    d.set_harness_enabled("grok", false);
                    d.move_harness(2, 1);
                    d.harness_check_minutes = "15".into();
                }
                s.settings.reseed();
                s.scene_scroll = Some("agent-check-every".into());
            }),
            ("settings-agents-shelf", |s| {
                s.load_fixture("showcase");
                s.team = crate::team_ui::TeamState::sample();
                s.team.sidebar = false;
                s.team.shelf = agent_shelf_ui::sample();
                s.settings.open = true;
                s.settings.section = crate::settings_ui::section_at("agents");
                s.settings.draft = Some(settings_ui::sample_draft());
                s.settings.reseed();
                s.scene_scroll = Some("recipe-trace-and-fix".into());
            }),
            ("settings-acp", |s| {
                s.load_fixture("showcase");
                s.settings.open = true;
                s.settings.section = crate::settings_ui::section_at("acp");
                s.settings.draft = Some(settings_ui::sample_draft());
                if let Some(d) = s.settings.draft.as_mut() {
                    d.values.acp_agents = settings_acp_agents();
                }
                s.settings.reseed();
            }),
            ("settings-acp-add", |s| {
                s.load_fixture("showcase");
                s.settings.open = true;
                s.settings.section = crate::settings_ui::section_at("acp");
                s.settings.draft = Some(settings_ui::sample_draft());
                s.settings.reseed();
                s.settings.acp.add_open = true;
                s.settings.acp.registry = Some(settings_acp_registry());
                s.settings.acp.add.name = rune::TextEdit::new("Antigravity");
                s.settings.acp.add.line = rune::TextEdit::new("agy acp");
            }),
            ("settings-awui", |s| {
                s.load_fixture("showcase");
                s.settings.open = true;
                s.settings.section = crate::settings_ui::section_at("awui");
                s.settings.draft = Some(settings_ui::sample_draft());
                s.settings.reseed();
                s.settings.awui = awui_harness_ui::AwuiState::sample();
            }),
            ("settings-launch", |s| {
                s.load_fixture("showcase");
                s.settings.open = true;
                s.settings.section = crate::settings_ui::section_at("agents");
                s.settings.draft = Some(settings_ui::sample_draft());
                s.settings.reseed();
                s.settings.launch_open = Some("claude".into());
                if let Some(l) = s.settings.launches.iter_mut().find(|l| l.saved.id == "claude") {
                    l.env.push(launch_ui::EnvEdit { name: rune::TextEdit::new("ANTHROPIC_BASE_URL"), value: rune::TextEdit::new("http://127.0.0.1:8080"), stored: false, fixed: false });
                }
            }),
            // Settings → Agents: Team's bots as the one list of agents, each saying how it is delegated.
            ("settings-agent-list", |s| {
                s.load_fixture("showcase");
                s.settings.open = true;
                s.settings.section = crate::settings_ui::section_at("agents");
                s.settings.draft = Some(settings_ui::sample_draft());
                s.settings.reseed();
                s.team = crate::team_ui::TeamState::sample();
                if let Some(bots) = s.team.bots.as_mut() {
                    bots[1].extra.insert("route".into(), serde_json::json!("A diff needs a hostile second look before it merges."));
                    bots[1].extra.insert("isolation".into(), serde_json::json!("worktree"));
                    bots.push(awui_view::session_groups::BotProfile { id: "fixer".into(), name: "Fixer".into(), harness_id: Some("pi".into()), extra: [("route".to_string(), serde_json::json!("A bounded change with clear acceptance criteria is ready to implement.")), ("access".to_string(), serde_json::json!("write")), ("isolation".to_string(), serde_json::json!("worktree")), ("followCaller".to_string(), serde_json::json!(true))].into_iter().collect(), ..Default::default() });
                }
                s.scene_scroll = Some("team-agent-starters".into());
            }),
            // The bot editor opened from Settings → Agents, scrolled to its Delegation section.
            ("settings-agent-editor", |s| {
                s.load_fixture("showcase");
                s.settings.open = true;
                s.settings.section = crate::settings_ui::section_at("agents");
                s.settings.draft = Some(settings_ui::sample_draft());
                s.settings.reseed();
                s.team = crate::team_ui::TeamState::sample();
                crate::team_ui::open_editor(s, Some("scout"));
                s.team.editor.route.text = "A diff needs a hostile second look before it merges.".into();
                s.team.editor.worktree = true;
                s.scene_into = Some(("bot-editor-scroll".into(), "bot-delegation".into()));
            }),
            ("remote-online", |s| scene_remote(s, true, false, false)),
            ("remote-reconnecting", |s| scene_remote(s, false, true, true)),
            ("remote-offline", |s| { scene_remote(s, false, false, true); s.sidebar_pref = Some(false); }),
            ("remote-read-only", |s| scene_remote(s, true, false, true)),
            ("remote-delegate", |s| scene_remote_delegate(s)),
            ("start-target", |s| { start_ui::scene(s); computers_ui::set_data(s, fixture::computers()); }),
            ("start-target-menu", |s| { start_ui::scene(s); computers_ui::set_data(s, fixture::computers()); s.remote.target_menu = true; }),
            ("settings-computers", |s| scene_computers(s)),
            ("settings-computers-open", |s| {
                scene_computers(s);
                s.computers.open = Some("laptop01".into());
            }),
            ("settings-computers-full", |s| {
                scene_computers(s);
                if let Some(c) = s.computers.data.as_mut().and_then(|d| d.computers.first_mut()) {
                    c.grant.level = awui_api::ComputerLevel::FullControl;
                    c.grant.ask_first = true;
                }
                s.computers.open = Some("laptop01".into());
                s.computers.advanced.insert("laptop01".into());
                s.computers.folder = Some(("laptop01".into(), rune::TextEdit::new("~/code/scratch")));
            }),
            ("settings-computers-base16", |s| {
                scene_computers(s);
                s.computers.open = Some("laptop01".into());
                s.theme = theme::Theme::dark().with_server(&awui_client::ServerTheme { source:"library".into(),name:Some("Base16 Ocean".into()),polarity:Some("dark".into()),vars:[("bg","#2b303b"),("surface","#343d46"),("surface-2","#4f5b66"),("text","#eff1f5"),("text-2","#c0c5ce"),("muted-text","#a7adba"),("accent","#8fa1b3"),("accent-fg","#0f1115"),("warn","#ebcb8b"),("danger","#bf616a"),("ok","#a3be8c"),("info","#96b5b4"),("thinking","#b48ead"),("orange","#d08770")].into_iter().map(|(k,v)|(format!("--{k}"),v.into())).collect() });
                s.kit = kit_for(&s.theme);
            }),
            ("settings-computers-menu", |s| {
                scene_computers(s);
                s.computers.menu = Some(("laptop01".into(), computers_ui::Menu::Level));
            }),
            ("settings-computers-empty", |s| {
                scene_computers(s);
                if let Some(d) = s.computers.data.as_mut() {
                    d.computers.clear();
                }
            }),
            ("settings-computers-unlink", |s| {
                scene_computers(s);
                s.computers.unlink = Some("build003".into());
            }),
            ("pairing-show", |s| {
                scene_computers(s);
                pairing_ui::open(s);
            }),
            ("pairing-enter", |s| {
                scene_computers(s);
                pairing_ui::open(s);
                s.computers.pairing.tab = 1;
                s.computers.pairing.entered = rune::TextEdit::new("awui-link:1:Q2h4RGVzay4xMDAuNjQuMC43OjQ3OTAuexpired");
                s.computers.pairing.link_error = Some(awui_view::computers::link_error("code_expired", "", Some("Desk")));
            }),
            ("pairing-nearby", |s| {
                scene_computers(s);
                pairing_ui::open(s);
                s.computers.pairing.tab = 2;
                s.computers.pairing.nearby = vec![
                    ("Studio".into(), "5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b".into()),
                    ("Travel laptop".into(), "0718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f6".into()),
                ];
                s.computers.pairing.asked = Some(0);
            }),
            ("pairing-incoming", |s| {
                scene_computers(s);
                if let Some(d) = s.computers.data.as_mut() {
                    d.pending.push(awui_api::NearbyRequest { id: 7, name: "Studio".into(), fingerprint: "5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b".into(), expires_at: 0, words: Some(["orchard", "meadow", "copper", "harbor"].map(str::to_string)) });
                }
                pairing_ui::open(s);
                s.computers.pairing.tab = 2;
            }),
            ("pair-phone", |s| {
                s.theme = theme::Theme::dark();
                s.kit = kit_for(&s.theme);
                s.pair_phone.open = true;
                s.pair_phone.username = Some("drishal".into());
                s.pair_phone.urls = vec!["http://192.168.1.20:4783".into(), "https://desk.tailnet.ts.net".into()];
            }),
            ("pair-phone-light", |s| {
                s.theme = theme::Theme::light();
                s.kit = kit_for(&s.theme);
                s.pair_phone.open = true;
                s.pair_phone.username = Some("drishal".into());
                s.pair_phone.urls = vec!["http://192.168.1.20:4783".into(), "https://desk.tailnet.ts.net".into()];
            }),
            ("pair-phone-off", |s| {
                s.pair_phone.open = true;
            }),
            ("pairing-linked", |s| {
                scene_computers(s);
                pairing_ui::open(s);
                s.computers.pairing.linked = Some(fixture::desk());
            }),
            ("settings-invites", |s| {
                s.load_fixture("showcase");
                s.settings.open = true;
                s.settings.section = settings_ui::section_at("invites");
                s.settings.draft = Some(settings_ui::sample_draft());
                s.settings.reseed();
                s.invitations.loaded = true;
                s.invitations.name = rune::TextEdit::new("Studio phone");
                s.invitations.list = Some(awui_api::invite::InvitesReply {
                    invites: vec![
                        awui_api::invite::Invite { id: "inv-b".into(), name: "Phone (read-only)".into(), grants: vec!["chat.read".into()], created_at: 2 },
                        awui_api::invite::Invite { id: "inv-a".into(), name: "Laptop".into(), grants: vec!["chat.read".into(), "chat.write".into()], created_at: 1 },
                    ],
                    all: inv_grants(),
                });
                s.invitations.issued = Some("http://127.0.0.1:4783/login?invite=inv-b&key=shown-once".into());
            }),
            ("settings-device", |s| {
                s.load_fixture("showcase");
                s.settings.open = true;
                s.settings.section = settings_ui::section_at("device");
                s.settings.draft = Some(settings_ui::sample_draft());
                s.settings.reseed();
            }),
            ("settings-desktop", |s| {
                s.load_fixture("showcase");
                s.settings.open = true;
                s.settings.section = settings_ui::section_at("desktop");
                s.settings.draft = Some(settings_ui::sample_draft());
                s.settings.reseed();
            }),
            ("settings-profiles", |s| {
                s.load_fixture("showcase");
                s.settings.open = true;
                s.settings.section = settings_ui::section_at("agents");
                s.settings.draft = Some(settings_ui::sample_draft_with(0));
                if let Some(d) = s.settings.draft.as_mut() {
                    d.values.orchestration_roles.clear();
                    d.values.harness_instances.clear();
                    d.values.agent_profiles = vec![
                        serde_json::json!({ "name": "reviewer", "harness": "omp", "model": "acme/mini", "thinking": "high", "permissionMode": "plan", "note": "Read only; cite file:line." }),
                        serde_json::json!({ "name": "implementer", "harness": "claude", "permissionMode": "acceptEdits" }),
                    ];
                    // The scene stands for what the server holds: the shown draft is the saved baseline, so no
                    // unsaved bar appears in the still.
                    let server = d.view().server;
                    d.saved(server, None);
                }
                s.settings.reseed();
                s.scene_scroll = Some("profile-add".into());
            }),
            ("settings-computers-approvals", |s| {
                scene_computers(s);
                if let Some(d) = s.computers.data.as_mut() {
                    d.approvals = vec![
                        awui_api::PendingApproval { id: "ask-1".into(), computer: Some("Laptop".into()), summary: Some("run `npm test` in /workspace/demo".into()), expires_at: Some((crate::wall_ms() / 1000.0).floor() as i64 * 1000 + 12 * 60_000), ..Default::default() },
                        awui_api::PendingApproval { id: "ask-2".into(), computer: Some("Lab".into()), capability: Some("terminal".into()), expires_at: Some((crate::wall_ms() / 1000.0).floor() as i64 * 1000 + 45_000), ..Default::default() },
                    ];
                }
            }),
            ("settings-layout", |s| {
                s.load_fixture("showcase");
                s.settings.open = true;
                s.settings.section = settings_ui::section_at("layout");
                s.settings.draft = Some(settings_ui::sample_draft());
                s.settings.reseed();
            }),
            // The phone's list of sections before any of them is opened (the web's non-detail state).
            ("settings-phone-list", |s| {
                s.load_fixture("showcase");
                s.settings.open = true;
                s.settings.detail = false;
                s.appearance.server_version = "0.0.3".into();
                s.settings.draft = Some(settings_ui::sample_draft());
                s.settings.reseed();
            }),
            ("settings-search", |s| {
                s.load_fixture("showcase");
                s.settings.open = true;
                s.settings.draft = Some(settings_ui::sample_draft());
                s.settings.reseed();
                s.settings.search = rune::TextEdit::new("port");
                settings_ui::search_changed(s);
            }),
            ("settings-instances", |s| {
                s.load_fixture("showcase");
                s.settings.open = true;
                s.settings.section = crate::settings_ui::section_at("agents");
                s.settings.draft = Some(settings_ui::sample_draft());
                s.settings.reseed();
                s.settings.add.base = Some("codex".into());
                s.settings.add.name = rune::TextEdit::new("Codex (home)");
                s.settings.add.folder = rune::TextEdit::new("~/.codex-home");
            }),
            ("settings-instances-lower", |s| {
                s.load_fixture("showcase");
                s.settings.open = true;
                s.settings.section = crate::settings_ui::section_at("agents");
                s.settings.draft = Some(settings_ui::sample_draft());
                s.settings.instances = crate::instances_ui::seed(&[awui_client::HarnessInstanceSettings { id: "claude-work".into(), of: "claude".into(), name: "Claude (work)".into(), ..Default::default() }]);
                s.settings.reseed();
                s.settings.add.base = Some("codex".into());
                s.scene_scroll = Some("instance-add".into());
            }),
            ("settings-network", |s| {
                s.load_fixture("showcase");
                s.settings.open = true;
                s.settings.section = crate::settings_ui::section_at("network");
                s.settings.draft = Some(settings_ui::sample_draft());
                s.settings.reseed();
            }),
            ("settings-access", |s| {
                s.load_fixture("showcase");
                s.settings.open = true;
                s.settings.section = crate::settings_ui::section_at("access");
                s.settings.draft = Some(settings_ui::sample_draft());
                if let Some(d) = s.settings.draft.as_mut() {
                    d.values.workspace_roots = vec!["~/projects".into(), "~/work/clients".into()];
                }
                s.settings.reseed();
            }),
            ("settings-tools", |s| {
                s.load_fixture("showcase");
                s.settings.open = true;
                s.settings.section = settings_ui::section_at("tools");
                s.settings.draft = Some(settings_ui::sample_draft());
                s.settings.reseed();
            }),
            ("settings-probe", |s| {
                s.load_fixture("showcase");
                s.settings.open = true;
                s.settings.section = settings_ui::section_at("tools");
                s.settings.draft = Some(settings_ui::sample_draft());
                s.settings.reseed();
                s.settings.probe = Some(Ok(awui_api::NormalizerProbe {
                    ok: true,
                    backend: "local-clef-flash".into(),
                    model: "clef-flash-0.3".into(),
                    latency_ms: 212,
                    input_tokens: 278,
                    answers_seen: vec!["pass".into(), "fail".into()],
                    error: None,
                    status: Some(awui_api::NormalizerStatus { backend: "local-clef-flash".into(), last_error: None, cache_hits: 4, cache_misses: 9, decisions: 7, spent_input_tokens: 2502 }),
                }));
            }),
            ("settings-tools-agent", |s| {
                s.load_fixture("showcase");
                s.settings.open = true;
                s.settings.section = settings_ui::section_at("tools");
                s.settings.draft = Some(settings_ui::sample_draft());
                if let Some(d) = s.settings.draft.as_mut() {
                    d.values.normalizer_backend = awui_api::NormalizerBackend::Agent;
                    d.values.normalizer_agent_harness = "claude".into();
                    d.values.normalizer_enabled = true;
                }
                s.settings.reseed();
            }),
            ("settings-tools-api", |s| {
                s.load_fixture("showcase");
                s.settings.open = true;
                s.settings.section = settings_ui::section_at("tools");
                s.settings.draft = Some(settings_ui::sample_draft());
                if let Some(d) = s.settings.draft.as_mut() {
                    d.values.normalizer_backend = awui_api::NormalizerBackend::OpenaiApi;
                    d.values.normalizer_api_base_url = "http://127.0.0.1:11434/v1".into();
                    d.values.normalizer_api_model = "minicpm".into();
                    d.values.normalizer_enabled = true;
                }
                s.settings.reseed();
            }),
            ("settings-tools-jev", |s| {
                s.load_fixture("showcase");
                s.settings.open = true;
                s.settings.section = settings_ui::section_at("tools");
                s.settings.draft = Some(settings_ui::sample_draft());
                if let Some(d) = s.settings.draft.as_mut() {
                    d.values.normalizer_backend = awui_api::NormalizerBackend::CommandCodeJev;
                    d.values.normalizer_enabled = true;
                }
                s.settings.reseed();
            }),
            ("card", |s| s.card_open = true),
            ("menu", |s| s.menu_open = true),
            ("effort-menu", |s| {
                // The still names its scheme (`--light`, else dark), never the machine's own pref.
                s.set_scheme(std::env::args().any(|arg| arg == "--light"));
                s.load_fixture("showcase");
                s.effort_open = true;
            }),
            ("perm-menu", |s| {
                s.load_fixture("showcase");
                s.perm_open = true;
            }),
            ("long-permission", |s| text_overflow::long_text_scene(s, "perm-menu", false)),
            ("long-permission-light", |s| text_overflow::long_text_scene(s, "perm-menu", true)),
            ("long-model", |s| text_overflow::long_text_scene(s, "model", false)),
            ("long-model-light", |s| text_overflow::long_text_scene(s, "model", true)),
            ("long-folder", |s| text_overflow::long_text_scene(s, "folder", false)),
            ("long-folder-light", |s| text_overflow::long_text_scene(s, "folder", true)),
            ("long-sessions", |s| text_overflow::long_text_scene(s, "sessions", false)),
            ("long-sessions-light", |s| text_overflow::long_text_scene(s, "sessions", true)),
            ("long-job", |s| text_overflow::long_text_scene(s, "job", false)),
            ("long-job-light", |s| text_overflow::long_text_scene(s, "job", true)),
            ("long-race", |s| text_overflow::long_text_scene(s, "race", false)),
            ("long-race-light", |s| text_overflow::long_text_scene(s, "race", true)),
            ("reduced", |s| {
                s.reduced = true;
                s.card_open = true;
            }),
            ("empty", |s| start_ui::scene(s)),
            ("spike", |s| {
                s.spike_open = true;
                s.card_open = true;
            }),
            // A short turn with the tool row open, so the spring disclosure is in the still's view.
            ("tool", |s| {
                s.tool_open = true;
                s.player.no_stream = true;
                s.messages = vec![
                    Message::prompt("Gate the composer blur the way backdrop-live does?"),
                    Message::assistant("The gate is a live read of two booleans plus a 600 ms settle timer, so a scroll never re-renders the draft."),
                ];
            }),
        ],
        poll: Some(poll),
        on_key: Some(on_key),
        setup: Some(setup),
        ..AppSpec::new("awui", awui_desktop::native::window_size(if popout::is_child() { (960.0, 760.0) } else { (1280.0, 800.0) }), start_state, view)
    })
    .args(rune_args)
    .on_key_up_capture(crate::voice_ui::key_up)
    .wheel_curve(theme::WHEEL_CURVE)
    // Seen but not in use (beside an editor, say): keep it live without drawing at the display's full rate.
    .unfocused_fps(60.0)
    .on_quit(|s: &mut State, _tx: &mut Tx| { lanes::finish(s); composer_ui::save_draft_now(s); popout::finish(s); s.prefs.flush(); })
    .on_frame_observation_when(performance::FRAME_GATE.clone(), performance::frame_observation);
    // A desktop launch lives in the tray: the close button hides the window (or quits, with desktop_background off).
    if shell.is_some() {
        app = app.keep_running().on_close_request(desktop::close_request);
        desktop::tray(app.handle());
    }
    if popout::is_child() { popout::follow(app.handle()); }
    awui_desktop::native::settle_window();
    app.run();
    desktop::drop_tray();
    // The window is gone: an owned server stops and the instance socket is removed (an adopted server keeps running).
    drop(shell);
}

/// The bundled faces (`assets/fonts`; see the licence files beside them): the web's Inter and
/// JetBrains Mono, plus Symbols Nerd Font Mono for private-use glyphs.
static FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/Inter.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono.ttf"),
    include_bytes!("../assets/fonts/SymbolsNerdFontMono.ttf"),
];

/// A test measures text in the faces the app ships, as `AppSpec` sets them up, never in whatever fonts the machine has.
/// The families belong to a thread, so each test thread chooses them once, before its first runtime.
#[cfg(test)]
fn bundled_test_fonts() {
    thread_local!(static CHOSEN: () = {
        let mut rt = rune::Runtime::new((), |_: &(), _: &mut Cx<()>| rune::el(), (1.0, 1.0), rune::Env::new(true, 1.0));
        for face in FONTS { rt.add_static_font(face); }
        rt.set_font_families(ui::FONT_STACKS_BUNDLED.0, ui::FONT_STACKS_BUNDLED.1);
    });
    CHOSEN.with(|_| ());
}

/// Flags `main` parsed, since `AppSpec::init` takes a plain fn and cannot capture them.
static NO_STREAM: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static REDUCED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static SPIKE_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether this window is the desktop app (`desktop.rs`): it notifies while in the background and answers second launches.
static DESKTOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The server a `--live <url>` run reads, if one was named.
static LIVE: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
/// Whether the invented demo inbox may stand in: only an explicit `--demo` (or AWUI_RUNE_DEMO), so an
/// ordinary launch that cannot reach its server says so instead of silently opening someone else's fake chats.
static DEMO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Why the desktop launch could not find or start its server, for the startup error dialog.
static STARTUP_REASON: std::sync::OnceLock<String> = std::sync::OnceLock::new();
/// The explicit server URL, never a harness's guessed address.
pub(crate) fn live_base() -> Option<String> { LIVE.get().cloned().flatten() }

fn start_state() -> State {
    fold::UTC_OFFSET_SECS.store(awui_desktop::native::utc_offset_secs(), Ordering::Relaxed);
    let mut s = State::new();
    s.nav.quick = awui_view::sidebar_filter::as_quick_filter(s.prefs.value(session_nav::FILTER_KEY));
    s.nav.hide = awui_view::sidebar_filter::as_hide_groups(s.prefs.value(session_nav::HIDE_KEY));
    s.folded[2] = !s.prefs.value("workingOpen").as_bool().unwrap_or(true);
    s.nav.view = awui_view::sidebar_view::read_sidebar_view(s.prefs.value(session_nav::VIEW_KEY).as_str().or_else(|| s.prefs.value("sidebarScope").as_str()));
    s.nav.project_focus = session_nav::saved_project(&s.prefs);
    unified_sidebar::projects_from_prefs(&mut s);
    unified_sidebar::refresh_places(&mut s, 0.0);
    s.nav.search_at = f64::INFINITY;
    s.restore_device_prefs();
    s.player.no_stream = NO_STREAM.load(Ordering::Relaxed);
    s.reduced = REDUCED.load(Ordering::Relaxed);
    // The first view backed by a real server: the sidebar's rows come from `--live`, and a
    // failure leaves the invented inbox in place with the reason on stderr, never a blank list.
    if let Some(Some(base)) = LIVE.get() {
        match inbox::fetch(base) {
            Ok(overview) => {
                eprintln!("awui: --live {base}: {} sessions", overview.sessions.len());
                s.tabs = Vec::new();
                // The demo's: a real chat with no messages yet would show them as its own.
                s.messages.clear();
                s.approvals.clear();
                s.base = Some(base.clone());
                let boot = awui_client::Client::new(base.as_str()).and_then(|client| client.bootstrap()).ok();
                if let Some(boot) = boot.as_ref() {
                    s.appearance.server_version = boot.version.clone();
                    s.harnesses = boot.harnesses.clone();
                    // The web gates the mic on `chat.write` and shows it only when the server resolved a provider.
                    s.voice.can_write = boot.grants.as_ref().is_none_or(|grants| grants.iter().any(|grant| grant == "chat.write"));
                    s.voice.mode = if s.voice.can_write { boot.voice_mode } else { None };
                    s.voice.speak = s.voice.can_write && boot.voice_speak == Some(true);
                    let place = boot.extra.get("ui").and_then(|ui| ui.get("statusPlace")).cloned().and_then(|v| serde_json::from_value::<Option<awui_api::StatusPlace>>(v).ok()).flatten().unwrap_or(s.status_place.clone());
                    s.place_status(place);
                    s.inbox_by_default = boot.extra.get("ui").and_then(|ui| ui.get("sidebarLayout")).and_then(serde_json::Value::as_str) == Some("inbox");
                    s.followup_mode = boot.extra.get("ui").and_then(|ui| ui.get("followupMode")).cloned().and_then(|v| serde_json::from_value::<Option<awui_api::FollowupMode>>(v).ok()).flatten().or(s.followup_mode.take());
                    if let Some(rules) = boot.extra.get("breakdown").and_then(|v| serde_json::from_value(v.clone()).ok()) { s.breakdown_rules = Some(rules); }
                    let saved = s.prefs.value(session_nav::HARNESS_KEY).as_str().or_else(|| boot.start_harness.as_deref()).unwrap_or("");
                    if let Some(harness) = boot.harnesses.iter().find(|h| h.id == saved && h.enabled != Some(false)).or_else(|| boot.harnesses.first()) { s.nav.harness = harness.id.clone(); }
                }
                if let Some(boot) = boot.as_ref().filter(|boot| setup_ui::wanted(boot) && !popout::is_child()) { setup_ui::open(&mut s, boot.harnesses.clone(), false); }
                memory_ui::read_status(&mut s);
                s.apply_listing(&overview);
                let (tx, rx) = std::sync::mpsc::channel();
                let url = base.clone();
                std::thread::spawn(move || {
                    loop {
                        std::thread::sleep(std::time::Duration::from_secs(4));
                        if let Ok(overview) = inbox::fetch(&url) {
                            if tx.send(overview).is_err() {
                                break;
                            }
                        }
                    }
                });
                popout::adopt(&mut s.prefs);
                s.tab_lifecycle.restore(awui_view::tabs::load_tabs(&s.prefs.value("tabs")), &s.sessions.sessions, base.as_str(), &s.prefs);
                s.rows_rx = Some(rx);
                // Existing sessions remain in their rows until a person chooses one. The empty
                // start screen configures a new chat instead of opening an unrelated live stream.
                s.player.no_stream = true;
            }
            Err(error) => {
                eprintln!("awui: --live {base}: {error}");
                if !DEMO.load(Ordering::Relaxed) {
                    s.startup_error = Some(format!("Couldn't reach the awui server at {base}.\n\n{error}\n\nStart awui (awui) and reopen this window, or launch with --demo for the offline demo."));
                }
            }
        }
        // A new real chat begins with its own start configuration; it does not auto-open the newest session.
        if s.tab_lifecycle.has_sessions() && !s.tab_lifecycle.tab_is_draft(s.tab_lifecycle.active_index()) {
            s.session = s.tab_lifecycle.take_current();
            s.active_tab = s.tab_lifecycle.active_index();
            let native = s.session.as_ref().map(tab_state::canonical).unwrap_or_default();
            s.restore_tab_mementos(&native);
            s.apply_session();
            s.sync_tab_projection();
        } else if popout::is_child() && !s.tab_lifecycle.state.tabs.is_empty() {
            // The one chat this window is for, resumed when it was not running.
            s.sync_tab_projection();
            s.activate_tab(0);
        } else {
            // The draft that was on screen is shown again, not left behind for a new one.
            if !s.tab_lifecycle.state.tabs.is_empty() { s.sync_tab_projection(); }
            s.show_start();
        }
        s.boot_start();
    } else if DEMO.load(Ordering::Relaxed) || std::env::args().any(|a| matches!(a.as_str(), "--scene" | "--snap" | "--shot" | "--tree" | "--script" | "--bench")) {
        // Headless runs (--scene and friends) seed the demo like any `--demo` launch: they
        // never attach to a server, and a snapshot must not open on the startup error.
        start_ui::scene(&mut s);
    } else {
        let reason = STARTUP_REASON.get().map(|r| format!("\n\n{r}")).unwrap_or_default();
        s.startup_error = Some(format!("No awui server found.{reason}\n\nStart awui (awui) and reopen this window, or launch with --demo for the offline demo."));
    }
    s
}

/// `--bench <seconds>`: run the demo headless on a fixed 60 Hz virtual clock, then print JSON.
///
/// This measures the app's own build/layout/paint-instance work on the CPU with the same runtime
/// the window uses. It excludes GPU upload and presentation, which a headless run cannot show.
fn bench(secs: f64, reduced: bool) {
    use std::fmt::Write as _;
    let mut state = State::new();
    state.reduced = reduced;
    state.overlay = false;
    let mut rt = rune::Runtime::new(state, view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.poll = Some(poll);
    let dt = 1.0 / 60.0;
    rt.frame(0.0);
    let budget_ms = 1000.0 / 60.0;
    let mut times: Vec<f64> = Vec::with_capacity((secs * 60.0) as usize);
    let mut missed = 0u64;
    let frames = (secs * 60.0).round() as usize;
    for _ in 0..frames {
        // `Runtime::frame` takes the delta since the last frame; the runtime keeps the clock
        // that `poll` receives.
        let start = std::time::Instant::now();
        rt.frame(dt);
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        if ms > budget_ms {
            missed += 1;
        }
        times.push(ms);
    }
    if times.is_empty() {
        println!("{}", feed::bench_line(0.0, 0.0, 0.0, 0.0, 0, 0.0));
        return;
    }
    let mut sorted = times.clone();
    sorted.sort_by(f64::total_cmp);
    let pick = |q: f64| sorted[(((sorted.len() - 1) as f64) * q).round() as usize];
    let sum: f64 = sorted.iter().sum();
    let mut out = String::new();
    let _ = write!(
        out,
        "{{\"profile\":\"headless runtime, fixed 60 Hz virtual clock, software rendering\",\"seconds\":{secs:.1},\"frames\":{},\"frame_ms\":{{\"p50\":{:.3},\"p95\":{:.3},\"p99\":{:.3},\"max\":{:.3}}},\"missed_frames\":{missed},\"avg_fps\":{:.2}}}",
        sorted.len(),
        pick(0.50),
        pick(0.95),
        pick(0.99),
        sorted[sorted.len() - 1],
        1000.0 * sorted.len() as f64 / sum,
    );
    println!("{out}");
}

/// `--bench <seconds>` is consumed here; everything else goes to Rune.
fn bench_request(args: &[String]) -> Option<f64> {
    let i = args.iter().position(|a| a == "--bench")?;
    let secs = args.get(i + 1).and_then(|v| v.parse::<f64>().ok()).unwrap_or(10.0);
    Some(secs.clamp(1.0, 600.0))
}


/// The approval stack's three cards, used at start and by the reset button.
fn demo_approvals() -> Vec<Approval> {
    vec![
        Approval { id: 1, title: "Run the test suite".into(), detail: "npm test · 1 212 tests, 4 workers".into() },
        Approval { id: 2, title: "Write thread.ts".into(), detail: "outside the project root: /tmp/scratch".into() },
        Approval { id: 3, title: "Push the branch".into(), detail: "git push origin rust-spike-rune".into() },
    ]
}


/// A poll's own timer: the same line asking again moves its wake instead of adding one. `Tx::wake_after` adds one each time,
/// and a poll that repeats a request on every run then keeps a chain going per run, so an idle window ends up waking every frame.
#[track_caller]
pub(crate) fn wake_again(tx: &mut Tx, after: Duration) {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut key = DefaultHasher::new();
    std::panic::Location::caller().hash(&mut key);
    tx.wake_after_key(rune::WakeKey::new(key.finish()), after);
}

/// awui's working pulse on a status dot (`--dur-pulse` 2.6 s, opacity 1 -> 0.55 -> 1).
pub(crate) fn pulse() -> LoopSpec {
    LoopSpec::opacity(theme::PULSE_SECONDS, 0.0, 0.55, 1.0).fps(theme::INDICATOR_FPS)
}
