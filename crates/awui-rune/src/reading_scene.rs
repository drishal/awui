//! Stills for the reading tools: find in chat's marks, the tick rail's current and live states, the chapters card's
//! marks, and the sticky prompt reading a turn whose answer is still on screen. Each builder seeds its own record,
//! folds it the way the client folds a real snapshot (so the turns, the source and the rungs are the ones a live chat
//! would draw), and names exactly the state the picture claims.

use rune::TextEdit;
use serde_json::{Value, json};

use crate::{find_ui, session, State};

/// A prompt and its reply, as the session record carries them.
fn exchange(prompt: &str, answer: &str) -> Vec<Value> {
    // A record's ids are its identity: two chapters of the same length would fold into one turn.
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    vec![
        json!({"kind": "user", "id": format!("u{id}"), "text": prompt}),
        json!({"kind": "assistant", "id": format!("a{id}"), "text": answer, "thinking": "", "streaming": false}),
    ]
}

/// Fold a seeded record into the client, exactly as a live snapshot arrives: turns, the source the reading tools
/// read, the requests and the status all come from the same fold.
fn seed(s: &mut State, chat: &str, status: &str, items: Vec<Value>) {
    s.player.no_stream = true;
    s.session = Some(session::Session::recorded("http://127.0.0.1:9", chat, json!({
        "sessionId": format!("fake:{chat}"), "chatId": chat, "harnessId": "fake", "status": status,
        "title": "Reading tools", "items": items, "pending": [], "capabilities": { "supportsFork": true },
        "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
    })));
    s.apply_session();
}

/// Pin the still's scheme, as the Appearance scenes do: resolved from an explicit choice, never from this machine's
/// saved preference (a still must not rewrite the person's settings, and both schemes must be renderable here).
pub fn scheme(s: &mut State, light: bool) {
    s.appearance.theme = Some(if light { awui_client::ThemeChoice::Light } else { awui_client::ThemeChoice::Dark });
    s.theme = crate::appearance_ui::resolve_theme(s.appearance.theme.as_ref(), Some(&s.appearance.server_theme), light);
    s.kit = crate::kit_for(&s.theme);
    s.chat_kit = s.kit.with_text_scale(s.appearance.text_scale);
}

/// Scroll the transcript to `offset` on its next poll, as a restored tab or a scene still does.
fn scroll_to(s: &mut State, offset: f64) {
    if let Some(native) = s.session.as_ref().map(crate::tab_state::canonical) {
        s.pending_scroll = Some((native, Some(offset)));
        s.scrolled_up = offset > 160.0;
    }
}

/// Find in chat over a short chat whose asks and answers both mention the word: the prompt's own words take the mark,
/// and the row holding the current occurrence is written in the lead ink.
pub fn find_glyphs(s: &mut State) {
    scheme(s, false);
    seed(s, "find-glyphs", "idle", [
        exchange("Find where the session list is rebuilt", "The session list rebuilds from the server's own ordering."),
        exchange("And the tab strip?", "The tab strip keeps its own session order per browser."),
        exchange("Anything else?", "No other surface reads a session list."),
    ].concat());
    find_ui::open(s);
    s.find.text = TextEdit::new("session");
    s.find.text.focused = false;
    find_ui::step(s, 1, &mut rune::Tx::default());
    // The first occurrence sits in the opening prompt: read the chat from its start, as the still claims.
    scroll_to(s, 0.0);
}

/// A Base16 library scheme over the same find still: the marks come from the scheme's `warn`, never a literal.
pub fn find_glyphs_base16(s: &mut State) {
    find_glyphs(s);
    s.theme = crate::theme::Theme::dark().with_server(&awui_client::ServerTheme {
        source: "library".into(),
        name: Some("Base16 Ocean".into()),
        polarity: Some("dark".into()),
        vars: [("bg", "#2b303b"), ("surface", "#343d46"), ("surface-2", "#4f5b66"), ("text", "#eff1f5"), ("text-2", "#c0c5ce"), ("muted-text", "#a7adba"), ("accent", "#8fa1b3"), ("accent-fg", "#0f1115"), ("warn", "#ebcb8b"), ("danger", "#bf616a"), ("ok", "#a3be8c"), ("info", "#96b5b4"), ("thinking", "#b48ead"), ("orange", "#d08770")].into_iter().map(|(key, value)| (format!("--{key}"), value.into())).collect(),
    });
    s.kit = crate::kit_for(&s.theme);
}

/// The same query on an answer: the occurrence being stepped is in the reply, so that body is the one marked strongly.
pub fn find_answer(s: &mut State) {
    scheme(s, false);
    seed(s, "find-answer", "idle", [
        exchange("How are rows ordered?", "The rows keep the server's own ordering, and a session's first run decides its place."),
        exchange("And after a rename?", "Ordering never depends on the title."),
        exchange("Good", "Right."),
    ].concat());
    find_ui::open(s);
    s.find.text = TextEdit::new("ordering");
    s.find.text.focused = false;
    find_ui::step(s, 1, &mut rune::Tx::default());
    scroll_to(s, 0.0);
}

/// Four chapters read from the top while the newest run is still going: the first tick is current (long, page ink) and
/// the live one wears the accent, and the chapters card names the same chapter the rail does.
pub fn chapters(s: &mut State) {
    scheme(s, false);
    let body = "A row's height is measured from what it draws, never estimated from its model. ";
    let items: Vec<Value> = (1..=4).flat_map(|i| exchange(&format!("Chapter {i}: rebuild the reader"), &body.repeat(18))).collect();
    seed(s, "chapters", "running", items);
    s.ctx_open = true;
    scroll_to(s, 0.0);
}

/// The chapters card's marks: a turn held by a question, an ordinary one, and a last turn whose stream failed.
pub fn chapter_marks(s: &mut State) {
    scheme(s, false);
    seed(s, "chapter-marks", "idle", vec![
        json!({"kind": "user", "id": "u1", "text": "Rewrite the reader"}),
        json!({"kind": "request", "id": "r1", "request": {"id": "perm-1", "kind": "confirm", "title": "Allow the edit?", "createdAt": 1}}),
        json!({"kind": "user", "id": "u2", "text": "Then the rail"}),
        json!({"kind": "assistant", "id": "a2", "text": "Done.", "thinking": "", "streaming": false}),
        json!({"kind": "user", "id": "u3", "text": "Then the outline"}),
        json!({"kind": "notice", "id": "n3", "level": "error", "text": "stream dropped"}),
    ]);
    s.ctx_open = true;
}

/// The sticky prompt reading a turn whose ask has scrolled out while its answer is still on screen: the bar names that
/// ask, not the newest one, and clicking it lands the turn at the reading edge.
pub fn sticky_answer(s: &mut State) {
    scheme(s, false);
    let body = "The bar reads the whole turn: its prompt bubble, then its run, answer and changed files. ";
    let items: Vec<Value> = (1..=8).flat_map(|i| exchange(&format!("Turn {i}: what does the bar measure?"), &body.repeat(6))).collect();
    seed(s, "sticky-answer", "idle", items);
    // A turn's ask just above the reading edge with its answer still below it: the one state the bar exists for.
    scroll_to(s, 1_140.0);
}
