//! The chat header's identity facts (`App.tsx`'s `.chat-sub`, `header.css`): the live status
//! word, the harness word, a bot thread's glyph and memory chip, a delegated child's lineage
//! chip, the agent's own status line, and the device count. The words and the give-way order are
//! `awui_view::header_identity`'s; this module only draws them at the header's scale (12 px
//! facts on the web's 20 px baseline row, beside Rune's 28 px controls).
//!
//! On a phone-width header (`header_identity::two_line_phone`) the header is two lines: the
//! title takes the first whole beside the tools, and the crumb and facts share the second — so
//! no word is cut to an ellipsis stub while the second line still has room, as the web's phone
//! header draws it.

use awui_view::header_identity::{Conn, HeaderStatus, Tone};
use rune::{El, SurfaceFit, TextStyle, el, row, text};

use crate::theme::{self, Theme};
use crate::ui::{icon, icons};
use crate::State;

/// The two-line phone header's height: 6 px pad, a 28 px title line, 2 px gap, a 20 px facts
/// line, 6 px pad (the web's two 20 px lines at its phone sizes, on Rune's control heights).
pub(crate) const TWO_LINE_H: f32 = 62.0;

/// The connection the header and the status bar read off the live session: "Connecting" until
/// the stream first connects, empty-note live while it holds, "reconnecting in Ns" while it
/// retries, an error string once it has given up.
pub(crate) fn conn_of(s: &State) -> Conn {
    let Some(session) = s.session.as_ref() else { return Conn::Connecting };
    if session.live {
        Conn::Connected
    } else if session.note.starts_with("reconnecting") {
        Conn::Reconnecting
    } else if session.note.is_empty() {
        Conn::Connecting
    } else {
        Conn::Disconnected
    }
}

/// The live status word for the chat on screen: the dropped stream first, then a waiting
/// request, then the snapshot's own state (starting/working/stopping/compacting/error/…).
pub(crate) fn status_for(s: &State) -> HeaderStatus {
    let raw = s.session.as_ref().and_then(|session| session.value.get("status")).and_then(serde_json::Value::as_str).unwrap_or("idle");
    awui_view::header_identity::status_word(raw, conn_of(s), s.requests.len())
}

/// The header's last measured width, when a frame has measured it (the first has none and draws
/// wide, as `header_narrow` does).
pub(crate) fn header_width() -> Option<f64> {
    rune::memo::layout_with("chat-header", |r| r[2]).map(f64::from)
}

/// The row of the session on screen, as the web finds it in the overview (by its native id, or
/// by the live chat it opened): its bot tag and agent status line ride on this row.
fn active_row(s: &State) -> Option<&crate::feed::Row> {
    let session = s.session.as_ref()?;
    let native = session.value.get("sessionId").and_then(serde_json::Value::as_str);
    s.rows.iter().find(|row| native == Some(row.id.as_str()) || row.live_chat.as_deref() == Some(session.chat_id.as_str()))
}

/// The bot profile this chat belongs to, when the session's row tags one and Team has loaded it.
fn header_bot(s: &State) -> Option<awui_view::session_groups::BotProfile> {
    let bot_id = active_row(s).and_then(|row| row.detail.as_ref()).and_then(|detail| detail.bot.as_deref())?;
    s.team.bots.as_ref()?.iter().find(|bot| bot.id == bot_id).cloned()
}

fn tone_color(t: &Theme, tone: Tone) -> rune::Color {
    match tone {
        Tone::Ok => t.ok,
        Tone::Accent => t.accent,
        Tone::Warn => t.warn,
        Tone::Danger => t.danger,
        Tone::Muted => t.muted,
    }
}

/// The state word and its dot (`header.css`'s `.chat-sub .status`): a run turns the rays, an
/// asking chat holds the amber dot still inside its one filled chip, a dropped stream's dot is
/// the header's one red mark.
pub(crate) fn status_row(s: &State, status: &HeaderStatus) -> El {
    let t = &s.theme;
    let dot = tone_color(t, status.tone);
    // Web `--dur-pulse`: one aligned dot echoes Working. It swells on the shared work clock,
    // never a rotating loader ray. Reduced motion still stops the loop.
    let mut mark = el().key("dot").size(6.0, 6.0).radius(3.0).fill(dot);
    if status.tone == Tone::Accent && !s.reduced { mark = mark.looping(crate::pulse()); }
    // The word holds whole (the web's sub row keeps its minimum content): the title yields
    // first as the header narrows, never the state word to a stub.
    let word = text(status.word.clone()).truncate().shrink_by(0.0);
    if status.asking_chip {
        // The compact status pill is 28 high with a 16px label. This leaves its 6px inner
        // vertical slack; ordinary header facts keep the web's separate 12/20 metrics.
        return row()
            .key("state")
            .h(28.0)
            .px(8.0)
            .gap(5.0)
            .center_y()
            .fill(t.warn.alpha(0.16))
            .radius(6.0)
            .child(mark)
            .child(word.font(theme::label()).color(t.text));
    }
    // The run words darken one step from the idle grey, as a dropped stream's does; the rest
    // stay in the sub row's quiet ink and let the dot carry the state.
    let ink = if status.tone == Tone::Accent || status.word == "Offline" || status.word == "Reconnecting" { t.text_2 } else { t.muted };
    row()
        .key("state")
        .gap(5.0)
        .center_y()
        .min_w(0.0)
        .child(mark)
        .child(word.font(theme::header_fact()).color(ink))
}

/// A bot thread's mark (`BotGlyph.tsx`): a small square in the bot's own accent, or its
/// harness's mark in the harness's hue when the profile states none; pressing it opens Team.
pub(crate) fn bot_glyph(s: &State) -> Option<El> {
    let bot = header_bot(s)?;
    let t = &s.theme;
    let harness_id = s.session.as_ref().and_then(|session| session.value.get("harnessId")).and_then(serde_json::Value::as_str).unwrap_or("");
    let square = |fill: rune::Color| el().key("bot-square").size(10.0, 10.0).radius(3.0).fill(fill);
    let glyph = match bot.accent.as_deref() {
        Some(token) => square(crate::harness_mark::accent(t, token)),
        None => {
            let hue = s
                .harnesses
                .iter()
                .find(|h| h.id == harness_id)
                .map_or(t.accent, |h| crate::harness_mark::accent(t, &h.accent));
            match crate::harness_mark::mark(harness_id) {
                Some(pixels) => el().key("bot-mark").size(11.0, 11.0).pixels_fit(&pixels, SurfaceFit::Fit).pixels_tint(hue),
                None => square(hue),
            }
        }
    };
    let name = bot.name.clone();
    Some(
        el()
            .key("bot-glyph")
            .role("button")
            .label(format!("Bot: {name}"))
            .focusable(true)
            .size(16.0, 16.0)
            .radius(4.0)
            .center()
            .hover(t.hover())
            .on_press(move |s: &mut State| crate::team_ui::open_sidebar(s))
            .child(glyph),
    )
}

/// What that bot's memory holds (`team.ts`'s `memoryChipWords`): a quiet chip, and no chip at
/// all while memory is off or empty.
pub(crate) fn memory_chip(s: &State) -> Option<El> {
    let bot = header_bot(s)?;
    let words = awui_view::header_identity::memory_chip_words(bot.memory_enabled, bot.memory_bytes)?;
    let t = &s.theme;
    Some(
        row()
            .key("badge-memory")
            .h(28.0)
            .px(7.0)
            .radius(6.0)
            .center_y()
            .fill(t.hover())
            .child(text(words).font(theme::subline()).color(t.muted).truncate().min_w(0.0).shrink()),
    )
}

/// A delegated child's provenance (`LineageChip.tsx`): the accent-tinted chip naming the chat
/// that delegated this one; pressing it opens that chat. Its width cap is the facts' ch step
/// (28 desktop, 20 under 1000px of header, 16 on the phone's second line).
pub(crate) fn lineage_chip(s: &State, max_ch: u32) -> Option<El> {
    let lineage: awui_view::session_groups::ChatLineage =
        serde_json::from_value(s.session.as_ref()?.value.get("lineage")?.clone()).ok()?;
    let t = &s.theme;
    let words = awui_view::header_identity::lineage_chip_words(lineage.parent_title.as_deref());
    let parent = lineage.parent_chat_id.clone();
    Some(
        row()
            .key("badge-lineage")
            .role("button")
            .label(format!("Open the chat that delegated this one"))
            .focusable(true)
            .h(20.0)
            .w(max_ch as f32 * 7.0)
            .px(7.0)
            .gap(5.0)
            .radius(6.0)
            .center_y()
            .min_w(0.0)
            .shrink()
            .fill(t.accent.alpha(0.12))
            .hover(t.accent.alpha(0.22))
            .on_press(move |s: &mut State| s.open_work_chat(&parent))
            .child(icon("lineage-glyph", icons::AGENTS, 11.0, t.accent))
            .child(text(words).font(theme::header_fact_medium()).color(t.text_2).truncate().min_w(0.0).shrink()),
    )
}

/// The line the agent set for its own work (`agentStatusText`): its word, and its sentence when
/// it wrote one. Blocked warns; review and done read ok.
pub(crate) fn agent_status(s: &State) -> Option<El> {
    let line = active_row(s).and_then(|row| row.detail.as_ref()).and_then(|detail| detail.agent_status.clone())?;
    let t = &s.theme;
    let ink = match awui_view::header_identity::agent_status_tone(line.state) {
        Tone::Warn => t.warn,
        Tone::Ok => t.ok,
        _ => t.muted,
    };
    Some(
        text(awui_view::header_identity::agent_status_text(line.state, &line.comment))
            .key("chat-agent-status")
            .font(theme::header_fact())
            .color(ink)
            .truncate()
            .min_w(0.0)
            .shrink()
            .w(252.0),
    )
}

/// How many streams have this chat open (`chat-viewers`): two overlapping dots, then the count.
/// The full sentence stays for assistive technology.
pub(crate) fn viewers_chip(s: &State) -> Option<El> {
    let viewers = s.session.as_ref()?.value.get("viewers").and_then(serde_json::Value::as_u64)?;
    if viewers < 2 {
        return None;
    }
    let t = &s.theme;
    let dots = el()
        .key("viewers-dots")
        .size(14.0, 8.0)
        .child(el().key("viewers-dot-a").absolute(0.0, 0.5).size(7.0, 7.0).radius(3.5).fill(t.accent))
        .child(el().key("viewers-dot-b").absolute(7.0, 0.5).size(7.0, 7.0).radius(3.5).fill(t.accent.alpha(0.55)));
    Some(
        row()
            .key("chat-viewers")
            .label(format!("{viewers} devices"))
            .gap(5.0)
            .center_y()
            .child(dots)
            .child(text(format!("{viewers}")).font(theme::header_fact()).color(t.text_2)),
    )
}
