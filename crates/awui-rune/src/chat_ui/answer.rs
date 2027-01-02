//! The answer's Markdown and actions, the plan card, and the edit summary with its file rows.

use rune::{El, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize};

use crate::model::{FileChange, Plan, Turn};
use crate::theme::{self, Theme};
use crate::ui::{icon, icons};
use crate::State;

use super::buttons::{Size, Tone, button_sized, sized_button_tx};
use super::prompt::{copy_icon, ghost_icon};

/// The answer's Markdown, then the row under it: copy, reply, the turn as Markdown, more, and when it was written. The
/// row comes with the pointer over the answer (or keyboard focus in it) and keeps its room, as the web's does.
pub(super) fn answer(s: &State, t: &Turn) -> El {
    let th = &s.theme;
    let find_key = format!("find-ans-{}", t.id);
    let marks = crate::find_ui::Marks { current: crate::find_ui::holds_answer(s, &t.id), spot: s.find.spot, key: &find_key };
    let body = crate::ui::markdown_part(s, 0, 0, t.answer.as_str(), t.running, Some(marks));
    let mut col_ = col().key(format!("ans-{}", t.id)).w_full().gap(8.0).hover_group().hover_motion(theme::HOVER, theme::HOVER).child(body);
    // How the answer ended, under its words: a user stop is a quiet pill, any other error word is
    // the danger line (`Conversation.tsx` Answer: `stopped-pill` / `answer-error`).
    if t.answer_error.as_deref() == Some("Stopped") {
        col_ = col_.child(
            row().key(format!("stopped-row-{}", t.id)).w_full().child(
                el().key(format!("stopped-{}", t.id)).role("text").label("Stopped").mt(4.0).px(7.0).h(18.0).radius(8.0).fill(th.hover()).center()
                    .child(text("Stopped").font(rune::TextStyle::new(11.0, 400.0).lh(18.0)).color(th.muted)),
            ),
        );
    } else if let Some(error) = &t.answer_error {
        col_ = col_.child(text(error.as_str()).key(format!("answer-error-{}", t.id)).mt(6.0).font(rune::TextStyle::new(13.0, 400.0).lh(18.0)).color(th.danger).wrap());
    }
    if !t.answer_streaming && !t.answer.trim().is_empty() {
        let web = s.source.iter().find(|web| web.id == t.id);
        let written = web.and_then(|web| web.answer.as_ref()).and_then(|answer| crate::timeline_ui::when(s, answer.ended_at.or(answer.at)));
        let facts: Vec<String> = written.into_iter().chain(web.and_then(crate::timeline_ui::turn_hover)).collect();
        // A reply being read aloud holds the row (its stop button is in it), and so does its open menu, which hangs from it.
        let held = s.voice.reading.as_ref().is_some_and(|active| active.turn == t.id) || s.turn_menu.as_ref().is_some_and(|(prompt, id)| !prompt && *id == t.id);
        col_ = col_.child(
            row()
                .key("answer-actions")
                // The marks stand in 32px targets: pulled back so the first one sits by the text's edge (the web's -6px).
                .ml(-6.0)
                .gap(2.0)
                .center_y()
                .group_opacity(if held { 1.0 } else { 0.0 }, 1.0)
                .child(copy_icon(s, format!("ac-{}", t.id), icons::COPY, "Copy reply", "Copied", t.answer.clone()))
                .child(ghost_icon(format!("ar-{}", t.id), icons::REPLY, "Reply", th).help("Reply: quote this in your message").on_press({
                    let quote = awui_view::prompt_parts::reply_quote(&t.answer);
                    move |s: &mut State| crate::prompt_ui::put_in_draft(s, &quote)
                }))
                .children(read_aloud_button(s, t))
                .children(s.copy_turn_markdown(&t.id).map(|markdown| copy_icon(s, format!("am-{}", t.id), icons::FILE, "Copy turn as Markdown", "Turn copied", markdown)))
                .child(ghost_icon(format!("ax-{}", t.id), icons::MORE, "More actions for this reply", th).on_press({ let id = t.id.clone(); move |s: &mut State| s.turn_menu = Some((false, id.clone())) }))
                .children((!facts.is_empty()).then(|| text(facts.join(" · ")).key("answer-time").ml(8.0).shrink().min_w(0.0).truncate().font(theme::label()).color(th.muted))),
        );
    }
    // The turn's second opinions, one card each under the answer (`SecondOpinionCard`): awui's
    // own records of what was asked of another harness, matched by the web turn's ordinal.
    if let Some(through) = s.source.iter().find(|web| web.id == t.id).map(|web| web.through as u64) {
        for opinion in s.opinions.iter().filter(|opinion| opinion.turn == through) {
            col_ = col_.child(opinion_card(s, opinion));
        }
    }
    if turn_end_retry(s, t) {
        let id = t.id.clone();
        col_ = col_.child(
            el().key(format!("turn-retry-{}", t.id)).role("button").label("Retry: continue after the error").focusable(true).mt(6.0).h(32.0).px(10.0).gap(6.0).radius(10.0).center_y().hover(th.hover())
                .on_press(rune::TxHandler::new(move |s: &mut State, _tx: &mut rune::Tx| {
                    s.turn_retry_sent = Some(id.clone());
                    s.continue_now();
                }))
                .child(icon("turn-retry-mark", icons::REFRESH, 13.0, th.text_2))
                .child(text("Retry").font(rune::TextStyle::new(13.0, 400.0).lh(18.0)).color(th.text_2)),
        );
    }
    col_
}

/// Read aloud beside Copy reply: shown only when the server can speak and the reply is finished.
/// A speaker mark while idle; Stop reading with the closed inset ring (web `.ghost-icon.is-on`)
/// while this reply plays.
fn read_aloud_button(s: &State, t: &Turn) -> Option<El> {
    if !s.voice.speak || t.running || t.answer_streaming || t.answer.trim().is_empty() {
        return None;
    }
    let th = &s.theme;
    let reading = s.voice.reading.as_ref().is_some_and(|active| active.turn == t.id);
    let label = if reading { "Stop reading" } else { "Read aloud" };
    let id = t.id.clone();
    let markdown = t.answer.clone();
    Some(el()
        .key(format!("speak-{}", t.id))
        .role("button")
        .label(label)
        .checked(reading)
        .focusable(true)
        .size(32.0, 32.0)
        .radius(8.0)
        .hover(th.hover())
        .center()
        .fill(if reading { th.header_tool_on() } else { rune::Color::TRANSPARENT })
        .border(if reading { 1.0 } else { 0.0 }, th.hairline_strong())
        .child(icon("glyph", if reading { icons::STOP } else { icons::SPEAKER }, 16.0, if reading { th.text } else { th.muted }))
        .on_press(move |s: &mut State| crate::voice_ui::toggle_reading(s, &id, &markdown)))
}

/// The one Retry at a turn's end (`Conversation.tsx` `retryTurn` + `TurnEndRetry`): the last turn,
/// idle and unasked, with a prompt, ending in an error the person can continue past — never a user
/// stop, and never where a usage-limit stop already offers its own continue card.
fn turn_end_retry(s: &State, t: &Turn) -> bool {
    s.session.is_some()
        && !s.working
        && s.requests.is_empty()
        && !t.prompt.is_empty()
        && s.turns.last().is_some_and(|last| last.id == t.id)
        && matches!(t.ending, Some(awui_view::turns::TurnEnding::Error { .. }))
        && s.turn_retry_sent.as_deref() != Some(t.id.as_str())
        && s.limit_stop().is_none()
}

/// One second opinion's record (`SecondOpinionCard.tsx`): a quiet card with a link rule on its
/// left, the from → to route, the question, and the reply's opening words — or the wait for them.
/// The whole reply lives in its own chat; Open chat goes there.
fn opinion_card(s: &State, opinion: &awui_api::SecondOpinion) -> El {
    let th = &s.theme;
    let chat_id = opinion.chat_id.clone();
    // min_w(0)+shrink: the column may take less than its head row's content width, so the
    // route truncates inside the card instead of pushing Open chat past the border at 390px.
    let mut inner = col().key(format!("second-opinion-body-{}", opinion.id)).grow(1.0).min_w(0.0).shrink().px(10.0).py(8.0).gap(6.0);
    inner = inner.child(
        row().key(format!("second-opinion-head-{}", opinion.id)).w_full().gap(6.0).center_y()
            .child(icon("second-opinion-mark", icons::SPARK, 13.0, th.link))
            // The title never shrinks (the web's head wraps the route under it instead): the route
            // gives way first, so "Second opinion" reads whole at 390 px while the route ellipsises.
            .child(text("Second opinion").font(rune::TextStyle::new(13.0, 600.0).lh(18.0)).color(th.text).truncate().min_w(0.0).shrink_by(0.0))
            // The route shrinks before Open chat loses its inset: a long harness pair ellipsizes
            // here rather than pushing the button onto the card's right border (390px).
            .child(text(format!("{} → {}", crate::second_opinion_ui::harness_name(s, &opinion.from), crate::second_opinion_ui::harness_name(s, &opinion.to))).font(theme::small()).color(th.muted).truncate().min_w(0.0).shrink())
            .child(el().grow(1.0))
            .child(
                el().key(format!("open-opinion-{}", opinion.id)).role("button").label("Open chat").focusable(true).h(24.0).px(8.0).radius(6.0).center().hover(th.hover())
                    .on_press(move |s: &mut State| s.open_work_chat(&chat_id))
                    .child(text("Open chat").font(theme::small()).color(th.link)),
            ),
    );
    if !opinion.ask.is_empty() {
        inner = inner.child(text(opinion.ask.as_str()).key(format!("second-opinion-ask-{}", opinion.id)).font(theme::small()).color(th.text).wrap());
    }
    match opinion.report.as_deref() {
        Some(report) if !report.is_empty() => {
            inner = inner.child(text(report).key(format!("second-opinion-report-{}", opinion.id)).font(theme::small()).color(th.text_2).wrap());
        }
        _ => {
            inner = inner.child(text("Waiting for its reply…").key(format!("second-opinion-waiting-{}", opinion.id)).font(theme::small()).color(th.muted));
        }
    }
    row().key(format!("second-opinion-{}", opinion.id)).w_full().radius(10.0).clip_rounded(10.0).fill(th.card()).border(1.0, th.hairline())
        .child(el().w(2.0).fill(th.link))
        .child(inner)
}

/// The plan the agent proposed (`PlanCard.tsx`): a labelled card whose body is
/// the plan's own Markdown, with the two answers a person can give (Revise,
/// Implement). The typed record carries that Markdown; a fixture turn without
/// one falls back to its title and steps as a numbered list.
pub(super) fn plan_card(s: &State, t: &Turn, p: &Plan) -> El {
    let th = &s.theme;
    let markdown = s.source.iter().find(|web| web.id == t.id).and_then(|web| web.plans.first()).map(|plan| plan.plan.clone()).unwrap_or_else(|| {
        let mut text = format!("# {}\n", p.title);
        for (i, item) in p.items.iter().enumerate() {
            text.push_str(&format!("{}. {}\n", i + 1, item));
        }
        text
    });
    let body = crate::ui::markdown_part(s, 0, 0, &markdown, false, None);
    col()
        .key(format!("plan-{}", t.id))
        .w_full()
        .radius(10.0)
        .clip_rounded(10.0)
        .fill(theme::srgb_mix(th.accent, th.card(), 0.95))
        .border(1.0, theme::srgb_mix(th.accent, th.hairline(), 0.7))
        .child(
            row()
                .key("plan-head")
                .w_full()
                .px(14.0)
                .pt(8.0)
                .gap(6.0)
                .center_y()
                .child(icon("plan", icons::PLAN, 14.0, th.accent))
                .child(text("PLAN").key("plan-head-text").font(rune::TextStyle::new(11.0, 600.0).lh(16.5).tracking(0.55)).color(th.accent)),
        )
        .child(col().key("plan-body").w_full().px(14.0).pt(2.0).pb(4.0).child(body))
        .children((!s.working && s.requests.is_empty() && s.transcript.busy.is_none() && s.turns.last().is_some_and(|last| last.id == t.id)).then(|| {
            row()
                .key("plan-foot")
                .w_full()
                .px(14.0)
                .pt(4.0)
                .pb(10.0)
                .gap(6.0)
                .justify_end()
                .child(button_sized(th, "revise", "Revise", Tone::Outline, Size::Small, |s: &mut State| s.add_to_draft("About the plan: ")))
                .child(sized_button_tx(th, "implement", "Implement", Tone::Contrast, Size::Small, |s: &mut State, tx: &mut rune::Tx| {
                    s.draft = rune::TextEdit::new(crate::prompt_actions::IMPLEMENT_TEXT);
                    s.draft.focused = true;
                    s.send_mode(crate::composer_send::SendMode::Normal, tx);
                }))
        }))
}

/// "Edited 2 files +7 −2" with a Review button and one row per file: the directory dim, the name firm.
pub(super) fn edit_summary(s: &State, t: &Turn) -> El {
    let workspace = s.workspace_path.as_str();
    let th = &s.theme;
    let added: u32 = t.files.iter().map(|f| f.added).sum();
    let removed: u32 = t.files.iter().map(|f| f.removed).sum();
    let head = row()
        .w_full()
        .h(38.0)
        .pl(10.0)
        .pr(8.0)
        .gap(8.0)
        .center_y()
        .child(icon("lead", icons::EDIT, 14.0, th.orange))
        .child(text(format!("Edited {} {}", t.files.len(), if t.files.len() == 1 { "file" } else { "files" })).font(theme::heading()).color(th.text))
        .child(counts(added, removed, th))
        .child(el().grow(1.0))
        .child(
            crate::ripple::on(
                Button::new("Review")
                    .on_press(|s: &mut State| s.open_review())
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Small)
                    .build(&s.kit)
                    .key(format!("review-{}", t.id)),
                &format!("review-{}", t.id),
                8.0,
                th.text,
                0.12,
            ),
        );
    let mut card = col()
        .key(format!("files-{}", t.id))
        .w_full()
        .radius(12.0)
        .clip_rounded(12.0)
        .fill(th.card())
        .border(1.0, th.hairline())
        .child(head);
    for (i, f) in t.files.iter().enumerate() {
        card = card.child(file_row(th, i, f, workspace));
    }
    card
}

fn counts(added: u32, removed: u32, t: &Theme) -> El {
    let mut r = row().gap(6.0).center_y();
    if added > 0 {
        r = r.child(text(format!("+{added}")).font(theme::mono_small_plain()).color(t.ok));
    }
    if removed > 0 {
        r = r.child(text(format!("−{removed}")).font(theme::mono_small_plain()).color(t.danger));
    }
    r
}

fn file_row(t: &Theme, i: usize, f: &FileChange, workspace: &str) -> El {
    let absolute = format!("{}{}", f.dir, f.name);
    let relative = awui_view::words::relative_path(&absolute, workspace);
    let (dir, name) = relative.rsplit_once('/').map_or(("", relative.as_ref()), |(dir, name)| (&relative[..dir.len() + 1], name));
    row()
        .key(format!("file-{i}"))
        .w_full()
        .h(33.0)
        .pl(10.0)
        .pr(12.0)
        .gap(10.0)
        .center_y()
        .hover(t.hover())
        .role("button")
        .label(format!("Review {}", f.name))
        .focusable(true)
        .on_press(|s: &mut State| s.open_review())
        .child(icon("lead", icons::FILE, 14.0, t.muted))
        // One path in two inks: the row's gap must not open between its folder and its name.
        .child(row().key("path").center_y().shrink().min_w(0.0)
            .child(text(dir).font(theme::mono_small_plain()).color(t.muted))
            .child(text(name).key("name").font(theme::mono_target()).color(t.text).truncate()))
        .child(el().grow(1.0))
        .child(counts(f.added, f.removed, t))
}
