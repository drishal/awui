//! A harness notice row (`Conversation.tsx` `NoticeRow`): a plain line with its icon, links and
//! dismiss, an extension's disclosure onto its full text, and the compaction divider and live line.
//! Sizes are the web's (`conversation.css`): 13 px small text, a 7 px gap, 3 px block padding, the
//! archive marker's 8 px bound and hairlines, at the chat column's own inset.

use rune::{El, col, el, row, text};

use crate::appearance_ui;
use crate::model::{Notice, Turn};
use crate::theme::{self, Theme};
use crate::ui::{icon, icons};
use crate::State;

use super::process::{fold_body_filled, fold_chevron, spinner};

/// The notice's ink by level (`.notice-error` / `.notice-warning` / the row's muted rest).
fn level_ink(th: &Theme, notice: &Notice) -> rune::Color {
    match notice.level.as_str() {
        "error" => th.danger,
        "warning" => th.warn,
        _ => th.muted,
    }
}

fn level_icon(notice: &Notice) -> crate::icons::Glyph {
    match notice.level.as_str() {
        "error" | "warning" => icons::WARNING,
        _ => icons::INFO,
    }
}

/// A settled compaction: the lasting boundary with its archive mark, title and quiet detail
/// (`.compaction-marker`), drawn where the notice stands — in the fold's body, or plain in a
/// preamble. Never dismissible: it is history, not a notice. In a card (`in_card`) it takes the rows' 10/12
/// gutter and leaves the rules to the card, which already draws one between rows.
pub(super) fn compaction_divider(s: &State, notice: &Notice, in_card: bool) -> El {
    let th = &s.theme;
    let small = appearance_ui::scale_text(theme::small(), s.appearance.text_scale);
    let title = text(awui_view::fold::compaction_title(notice)).key("title").font(appearance_ui::scale_text(rune::TextStyle::new(13.0, 600.0).lh(19.5), s.appearance.text_scale)).color(th.text_2);
    let detail = text(awui_view::fold::COMPACTION_DETAIL).key("detail").font(small).color(th.muted);
    let mark = el().key("icon").size(14.0, 14.0).child(icon("glyph", icons::ARCHIVE, 14.0, th.text_2));
    // What the session still holds from before it, read apart: the web's `.compaction-earlier` link.
    let show_earlier = notice.earlier.then(|| {
        col().key("compaction-earlier")
            .child(text("Show earlier conversation").key("words").font(small).color(th.muted))
            .child(el().key("rule").w_full().h(1.0).fill(th.muted))
            .role("button").label("Show earlier conversation").focusable(true)
            .on_press(|s: &mut State| crate::agent_transcript_ui::open_earlier(s))
    });
    // The web wraps the detail under the title on a phone (`.compaction-marker` wraps); at a
    // desktop width both stand on one line, 8 px apart.
    let marker = if crate::ui::window_width() < 560.0 {
        col()
            .key("marker")
            .w_full()
            .py(8.0)
            .gap(2.0)
            .child(row().key("marker-line").gap(8.0).center_y().child(mark).child(title))
            .child(detail.pl(22.0))
            .children(show_earlier.map(|button| row().pl(22.0).child(button)))
    } else {
        row()
            .key("marker")
            .w_full()
            .py(8.0)
            .gap(if in_card { 10.0 } else { 8.0 }) // in a card the words stand in the rows' column
            .center_y()
            .child(mark)
            .child(title)
            .child(detail.wrap().min_w(0.0).grow(1.0))
            .children(show_earlier)
    };
    let divider = col().key(format!("compaction-{}", notice.id)).w_full().role("separator").label(awui_view::fold::compaction_title(notice));
    if in_card {
        return divider.child(marker.pl(10.0).pr(12.0));
    }
    divider
        .child(el().key("rule-top").w_full().h(1.0).fill(th.hairline_strong()))
        .child(marker)
        .child(el().key("rule-bottom").w_full().h(1.0).fill(th.hairline()))
}

/// The live line at the thread's end while the harness compacts (`CompactionLive`): the working
/// rays in the accent, `Compacting context…`, 32 px tall. No settled item says this yet.
pub(crate) fn compaction_live(s: &State) -> El {
    let th = &s.theme;
    row()
        .key("compaction-live")
        .w_full()
        .min_h(32.0)
        // The web's 5 px over its turn gap; the tail row's own 26 px part gap is already spent
        // reaching this row, so the rest comes back here.
        .mt(-16.0)
        .gap(8.0)
        .center_y()
        .role("status")
        .label("Compacting context…")
        .child(spinner(s, "spinner", 13.0, th.accent))
        .child(text("Compacting context…").font(appearance_ui::scale_text(theme::small(), s.appearance.text_scale)).color(th.accent))
}

/// The head's `Compacted` chip beside the counts (`.process-compacted`): the accent in its own
/// 8 %-tinted, 32 %-bordered 8 px pill, so a shut fold still says a boundary stands inside it.
pub(super) fn compaction_chip(s: &State) -> El {
    let th = &s.theme;
    row()
        .key("compact-chip")
        .px(6.0)
        .py(2.0)
        .gap(4.0)
        .center_y()
        .radius(8.0)
        .fill(th.accent.alpha(0.08))
        .border(1.0, th.accent.alpha(0.32))
        .child(icon("glyph", icons::ARCHIVE, 12.0, th.accent))
        .child(text("Compacted").font(rune::TextStyle::new(11.0, 400.0).lh(15.0)).color(th.accent))
}

/// Whether this notice was dismissed in this view (`.dismiss` is the web's local state; never
/// persisted, and the harness transcript is never mutated).
fn dismissed(s: &State, notice: &Notice) -> bool {
    s.is_open(&format!("notice-off-{}", notice.id))
}

/// A quiet underlined word that acts (`Open`, `Raise budget`, `.notice-open`): the link colour,
/// no pill, its accessible name the web's own.
fn link_word(s: &State, key: &str, word: &str, label: &str, on_press: impl Fn(&mut State, &mut rune::Tx) + 'static) -> El {
    let th = &s.theme;
    let shown = appearance_ui::scale_text(theme::small(), s.appearance.text_scale);
    let span = rune::Span::new(0, word.len()).color(th.link).underline(th.link);
    row()
        .key(key.to_string())
        .px(2.0)
        .min_h(28.0)
        .center()
        .role("button")
        .label(label)
        .focusable(true)
        .hover(th.hover())
        .on_press(move |st: &mut State, tx: &mut rune::Tx| on_press(st, tx))
        .child(rune::rich(word, vec![span]).font(shown).color(th.link))
}

/// One notice, wherever the turn puts it: a compaction divider, an extension's disclosure when a
/// `detail` stands behind its title, or the plain line with its links and dismiss. `in_fold`
/// gives the process body's row gutter (10/12, as every step row there); at the turn's foot the
/// row runs the chat column's width like the web's.
pub(super) fn notice_row(s: &State, notice: &Notice, in_fold: bool) -> El {
    if notice.fallback.is_some() {
        return crate::fallback_ui::card(s, notice);
    }
    if awui_view::fold::is_compaction_notice(notice) {
        return compaction_divider(s, notice, in_fold);
    }
    if dismissed(s, notice) {
        return el().key(format!("notice-off-{}", notice.id)).w_full().h(0.0);
    }
    match &notice.detail {
        Some(detail) => detail_row(s, notice, detail, in_fold),
        // A background task's end reads as the call that started it did.
        None => match awui_view::tool_row::job_end(&notice.text).filter(|_| in_fold) {
            Some((sentence, agent)) => super::tool::job_end_row(s, &notice.id, &notice.text, &sentence, agent),
            None => plain_row(s, notice, in_fold),
        },
    }
}

/// The plain line (`.notice-row`): icon, wrapping text, the chat and budget links the notice
/// carries, and its dismiss at the right with a full 28 px hit area inside the row's inset. Between calls (`in_fold`)
/// it is a row of the work: the calls' height, lead slot and word column, and no dismiss.
fn plain_row(s: &State, notice: &Notice, in_fold: bool) -> El {
    let th = &s.theme;
    let ink = level_ink(th, notice);
    let small = appearance_ui::scale_text(theme::small(), s.appearance.text_scale);
    let key = format!("notice-{}", notice.id);
    let framed = if in_fold {
        super::tool::told_row(s, key, |size| icon("glyph", level_icon(notice), size, ink))
    } else {
        row().key(key).w_full().py(3.0).gap(7.0).items_start().child(el().key("icon").size(14.0, 14.0).mt(2.0).child(icon("glyph", level_icon(notice), 14.0, ink)))
    };
    let mut r = framed
        .label(notice.text.clone())
        .child(text(notice.text.as_str()).key("text").font(small).color(ink).wrap().grow(1.0).min_w(0.0));
    if notice.level == "error" {
        // The web's alert role is the error's alone (`NoticeRow`).
        r = r.role("alert");
    }
    if let Some(chat_id) = &notice.chat_id {
        let chat_id = chat_id.clone();
        r = r.child(link_word(s, "notice-open-chat", "Open", "Open the chat this one continued in", move |st: &mut State, _tx: &mut rune::Tx| {
            st.open_work_chat(&chat_id);
        }));
    }
    if notice.bring_back && notice.chat_id.is_some() {
        // A continued-on chat's source line offers "Bring back" (the web's NoticeRow, `action.kind == "bring-back"`).
        let remote = notice.chat_id.clone().unwrap_or_default();
        r = r.child(link_word(s, "notice-bring-back", awui_view::handoff::BRING_BACK, "Bring back the work this chat did there as a ref", move |st: &mut State, _tx: &mut rune::Tx| {
            st.bring_back_chat(remote.clone());
        }));
    }
    if notice.budget_bot.is_some() || notice.budget_room.is_some() {
        let bot = notice.budget_bot.clone();
        r = r.child(link_word(s, "notice-raise-budget", "Raise budget", "Raise budget: open the editor at its spend caps", move |st: &mut State, _tx: &mut rune::Tx| {
            if let Some(bot) = &bot {
                crate::team_ui::open_bot_editor(st, Some(bot));
            }
        }));
    }
    if in_fold {
        return r;
    }
    let off_key = format!("notice-off-{}", notice.id);
    r = r.child(
        el()
            .key("notice-dismiss")
            .size(28.0, 28.0)
            .mt(-4.0)
            .center()
            .radius(8.0)
            .role("button")
            .label("Dismiss notice")
            .focusable(true)
            .hover(th.hover())
            .motion(theme::PRESS)
            .on_press(move |st: &mut State, _tx: &mut rune::Tx| { st.open.insert(off_key.clone()); })
            .child(icon("x", icons::X, 12.0, ink.alpha(0.8))),
    );
    r
}

/// An extension's message (`.notice-detail`): just its label on a disclosure row, opening onto
/// the full text — Markdown at thought size when the harness marked it so, verbatim mono else.
fn detail_row(s: &State, notice: &Notice, detail: &str, in_fold: bool) -> El {
    let th = &s.theme;
    let key = format!("notice-{}", notice.id);
    let open = s.is_open(&key);
    let toggle_key = key.clone();
    let title = notice.title.clone().unwrap_or_else(|| "Extension".into());
    let (pl, pr) = if in_fold { (10.0, 12.0) } else { (0.0, 12.0) };
    let lead_ink = th.text_2;
    let mut head = row()
        .key(format!("{key}-head"))
        .w_full()
        .min_h(appearance_ui::tool_row_height(s))
        .pl(pl)
        .pr(pr)
        .py(5.0)
        .gap(10.0)
        .center_y()
        .role("button")
        .label(title.clone())
        .expanded(open)
        .focusable(true)
        .hover(th.hover())
        .on_press(move |st: &mut State, tx: &mut rune::Tx| {
            st.toggle(&toggle_key);
            let opening = st.is_open(&toggle_key);
            crate::fold_give::start(st, &toggle_key, opening, tx);
        })
        .child(el().w(14.0).h(14.0).child(icon("lead", level_icon(notice), 14.0, lead_ink)))
        .child(text(title).font(rune::TextStyle::new(13.0, 500.0).lh(19.5).mono()).color(th.text_2).truncate().min_w(0.0).grow(1.0));
    head = head.child(fold_chevron(s, &key, open, true));
    let mut r = col().key(key.clone()).w_full().growth(crate::fold_give::growth(s)).child(head);
    r = r.fold_glide(crate::fold_give::spring(s, open));
    let markdown = notice.detail_markdown;
    let detail = detail.to_string();
    let id = notice.id.clone();
    let body_key = key.clone();
    r = r.child(fold_body_filled(s, &body_key, open, Some((34.0, 12.0, 10.0)), None, move || {
        // `.drow-body`'s 8px under the words: an open detail never sits on the rule below it.
        let mut body = col()
            .key(format!("{key}-body-scroll"))
            .w_full()
            .pl(34.0)
            .pr(12.0)
            .pb(8.0)
            .max_h(360.0)
            .scroll(rune::ScrollSpec { stick_bottom: false });
        if markdown {
            let style = appearance_ui::markdown_style(s)
                .text(th.text_2)
                .body_font(appearance_ui::scale_text(rune::TextStyle::new(13.0, 400.0).lh(20.8), s.appearance.text_scale))
                .code_block_font(appearance_ui::scale_text(theme::mono(), s.appearance.text_scale))
                .code_block_text(th.text_2)
                .plain_code_text(th.text_2);
            let md_index = id.bytes().fold(0usize, |acc, b| acc.wrapping_mul(31).wrapping_add(b as usize)) % 4096;
            body = body.child(crate::ui::markdown_part_styled(
                s,
                md_index,
                252,
                &detail,
                false,
                None,
                &style,
                appearance_ui::scale_text(rune::TextStyle::new(13.0, 400.0).lh(20.8), s.appearance.text_scale),
                th.text_2,
            ));
        } else {
            body = body.child(text(detail.as_str()).font(theme::mono()).color(th.text_2).wrap());
        }
        body
    }));
    r
}

/// A turn's error notices under its answer (`.turn`'s `errors`): plain rows at the chat column,
/// a turn gap tighter than a part's, as the web stacks them straight under the reply.
pub(super) fn error_rows(s: &State, t: &Turn) -> El {
    // The part gap (26 px, the transcript's one rhythm between parts) is the space over these
    // rows; a margin on a virtual row's root does not survive the row wrapper, so none is faked.
    let mut r = col().key(format!("errors-{}", t.id)).w_full();
    for notice in &t.errors {
        r = r.child(notice_row(s, notice, false));
    }
    r
}

/// A turn's ambient notices after its changed files (`.turn-after`): the dashed rule's stand-in
/// is the hairline, 14 px over the files and 8 px under the rule, then the rows. A compaction
/// first among them brings its own rule, so it gets no second one standing 8 px above it.
pub(super) fn after_rows(s: &State, t: &Turn) -> El {
    let th = &s.theme;
    let divides = |notice: &Notice| awui_view::fold::is_compaction_notice(notice);
    let mut r = col().key(format!("after-{}", t.id)).w_full();
    let own_rule = t.after.first().is_some_and(divides);
    if !own_rule {
        r = r.child(el().key("rule").w_full().h(1.0).fill(th.hairline()));
    }
    let mut rows = col().key("rows").w_full().pt(if own_rule { 0.0 } else { 8.0 });
    for (at, notice) in t.after.iter().enumerate() {
        // One boundary under another keeps the web's 10 px, or its top rule doubles the last one's bottom.
        rows = rows.child(notice_row(s, notice, false).mt(if at > 0 && divides(notice) { 10.0 } else { 0.0 }));
    }
    r.child(rows)
}
