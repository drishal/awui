//! The request card above the composer: approvals, questions, forms, and its waiting/settled process rows.

use rune::{Color, El, Transition, col, el, row, text};

use crate::appearance_ui;
use crate::model::{Request, RequestKind};
use crate::theme::{self, Theme};
use crate::ui::{chat_col, icon, icons, narrow};
use crate::State;

/// Native's quiet word (about 105) plus the two decisions (about 166) and three 8 px gaps.
/// The row's own measured span follows the font, not the window's width, so it never invents a
/// breakpoint: 390 px fits all three on one row (matching the web's 344 px action row), while
/// narrower windows (<295 px) wrap the decisions below the reason word.
const DECISION_ROW_MIN: f32 = 295.0;

use super::buttons::{Size, Tone, button_sized, sized_button_tx};
use super::process::{fold_body, fold_chevron};

/// A request row's head and opened body (`Conversation.tsx` `RequestRow`, a `DisclosureRow`): the
/// kind word, the summary line, the chevron, and underneath the whole ask as the web's `<pre>`
/// draws it, capped and scrolling inside like a thought's body.
fn request_row(s: &State, id: &str, label: String, lead: El, title: String, ink: rune::Color, summary: El, detail: &str) -> El {
    let th = &s.theme;
    let key = format!("request-{id}");
    let open = s.is_open(&key);
    let toggle_key = key.clone();
    let mut head = row()
        .key(format!("{key}-head"))
        .w_full()
        .min_h(appearance_ui::tool_row_height(s))
        .pl(10.0)
        .pr(12.0)
        .py(5.0)
        .gap(10.0)
        .center_y()
        .role("button")
        .label(label)
        .expanded(open)
        .focusable(true)
        .hover(th.hover())
        .on_press(move |st: &mut State, tx: &mut rune::Tx| {
            // The web's `DisclosureRow` unfurls a request as it does a call: one driven fold, body and chevron on the same clock.
            st.toggle(&toggle_key);
            let opening = st.is_open(&toggle_key);
            crate::fold_give::start(st, &toggle_key, opening, tx);
        })
        .child(lead)
        .child(text(title).font(rune::TextStyle::new(13.0, 500.0).lh(19.5).mono()).color(ink));
    head = head.child(summary).child(fold_chevron(s, &key, open, true));
    let mut r = col().key(key.clone()).w_full().growth(crate::fold_give::growth(s)).child(head);
    r = r.fold_glide(crate::fold_give::spring(s, open));
    r = r.child(fold_body(s, &key, open, Some((34.0, 12.0, 10.0)), || {
        col()
            .key(format!("{key}-body-scroll"))
            .w_full()
            .pl(34.0)
            .pr(12.0)
            .pb(8.0)
            .max_h(360.0)
            .scroll(rune::ScrollSpec { stick_bottom: false })
            .child(text(detail).font(theme::mono()).color(th.text_2).wrap())
    }));
    r
}

pub(super) fn waiting_row(s: &State, id: &str, kind_word: &str, subject: &str, detail: &str) -> El {
    let th = &s.theme;
    // A still dot, not a pulse: the card above the composer is the state that moves; a spinner here
    // would say a run goes while the run waits on a person (`.request-wait-dot`).
    let lead = el().w(14.0).h(14.0).center().child(el().size(6.0, 6.0).radius(3.0).fill(th.warn));
    let mut summary = row().key(format!("request-subject-{id}")).grow(1.0).min_w(0.0).center_y();
    if !subject.is_empty() {
        summary = row().key(format!("request-subject-{id}")).grow(1.0).min_w(0.0).gap(10.0).center_y()
            .child(text("·").font(theme::small()).color(th.muted))
            .child(text(subject).font(theme::small()).color(th.text_2).truncate().min_w(0.0).grow(1.0));
    }
    request_row(s, id, format!("{kind_word} · {subject}"), lead, kind_word.to_string(), th.text_2, summary, detail)
}

pub(super) fn settled_row(s: &State, id: &str, kind_word: &str, title: &str, outcome: &str, detail: &str) -> El {
    let th = &s.theme;
    // A refusal or abandonment wears the warn tone over the whole head and an X; every other
    // outcome is a check in the head's ink (`RequestRow`'s tone rule).
    let warn = awui_view::turns::request_outcome_warn(outcome);
    let ink = if warn { th.warn } else { th.text_2 };
    let lead = el().w(14.0).h(14.0).child(icon("lead", if warn { icons::X } else { icons::CHECK }, 14.0, ink));
    let summary = row().key(format!("request-summary-{id}")).grow(1.0).min_w(0.0).gap(10.0).center_y()
        .child(text("·").font(theme::small()).color(if warn { ink } else { th.muted }))
        .child(text(title).font(theme::small()).color(ink).truncate().min_w(0.0).grow(1.0))
        .child(text(format!("→ {outcome}")).font(rune::TextStyle::new(13.0, 600.0).lh(19.5)).color(ink).truncate().min_w(0.0));
    request_row(s, id, format!("{kind_word} · {title} → {outcome}"), lead, kind_word.to_string(), ink, summary, detail)
}

/// The request card that stands above the composer: a still status line (the amber dot, "Waiting for
/// approval", the wait, Stop), the question in 16 px, what it is about in mono, and its answers. The
/// card carries one slow light round its edge, the only thing left moving while a person is the
/// bottleneck.
pub fn request_card(s: &State, r: &Request, pending: usize) -> El {
    let th = &s.theme;
    let id = r.id.clone();
    // A question's short title is a chip in the strip and its message becomes the headline (`ApprovalStack.tsx`);
    // a question's "(1/2)" step rides in the strip beside it.
    let (title_line, rest_lines) = r.title.split_once('\n').map_or((r.title.as_str(), ""), |(first, rest)| (first, rest.trim()));
    let question = matches!(r.kind, RequestKind::Question { .. });
    let approval = matches!(r.kind, RequestKind::Approval);
    let q_message = if !r.subject.is_empty() && r.subject != r.detail { r.subject.trim() } else { r.detail.trim() };
    let labelled = question && !q_message.is_empty() && rest_lines.is_empty() && title_line.len() <= 32;
    let split = match r.kind {
        RequestKind::Question { .. } | RequestKind::Text { .. } | RequestKind::Editor | RequestKind::Form => {
            awui_view::questions::split_step(if labelled { q_message } else { title_line })
        }
        RequestKind::Approval => awui_view::questions::SplitStep { text: r.title.clone(), step: None },
    };
    let q_detail = if labelled {
        String::new()
    } else {
        [rest_lines, q_message].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n\n")
    };
    let mut head = row()
        .key("req-strip")
        .w_full()
        .min_h(22.0)
        .gap(8.0)
        .center_y()
        .child(el().w(7.0).h(7.0).radius(3.5).fill(th.warn))
        .child(
            text(if approval { "Waiting for approval" } else { "Waiting for your answer" })
                .font(TextStyleHelper::strip())
                .color(th.warn)
                .truncate()
                .min_w(0.0)
                // An approval's status words never give way: at phone widths the queue count below
                // hides instead, so "Waiting for approval" reads whole rather than "Waiting for app…".
                // A question's longer status (with its step chip) still truncates gracefully.
                .shrink_by(if approval { 0.0 } else { 1.0 }),
        )
        .children(labelled.then(|| {
            row().key("req-label").px(7.0).py(1.0).radius(999.0).fill(th.hover())
                .child(text(title_line).font(rune::TextStyle::new(11.0, 600.0).lh(16.5)).color(th.text_2))
        }))
        .children(split.step.as_ref().map(|step| {
            // `.approval-chip`: a quiet pill on the hover wash.
            row().key("req-step").px(7.0).py(1.0).radius(999.0).fill(th.hover())
                .child(text(step.as_str()).font(rune::TextStyle::new(11.0, 600.0).lh(16.5)).color(th.text_2))
        }));
    head = head.child(el().grow(1.0));
    // Only a timed request shows a countdown (`.approval-countdown`), right-aligned before the queue count and Stop.
    let countdown = r.expires_at.map(|expires_at| {
        let remain = ((expires_at as f64 - s.wall_now()) / 1000.0).round().max(0.0) as u64;
        text(format!("{remain}s")).key("req-countdown").font(rune::TextStyle::new(12.0, 500.0).lh(16.0)).color(th.muted)
    });
    if let Some(cd) = countdown {
        head = head.child(cd);
    }
    // Below 330 px of strip the count cannot sit beside the status whole (the web overflows there);
    // Rune leaves it out rather than fragmenting it to "2…" — the sheets behind the card already
    // show the queue. The strip's own measured width (last frame) decides.
    let strip_w = rune::memo::layout_with("req-strip", |r| r[2]).unwrap_or(0.0);
    if let Some(more) = awui_view::approval::more_label(pending).filter(|_| strip_w == 0.0 || strip_w >= 330.0) {
        head = head.child(text(more).key("req-more").font(rune::TextStyle::new(12.0, 500.0).lh(16.0)).color(th.muted).truncate().min_w(0.0));
    }
    // Stop lives in the strip only for approvals and choice questions; input/editor/form cards draw it
    // once on the left of their own actions row (`ApprovalStack.tsx`).
    if approval || question {
        head = head.child(
            row()
                .key("req-stop")
                .role("button")
                .label("Stop the run instead of answering")
                .focusable(true)
                .h(32.0)
                .px(10.0)
                .gap(6.0)
                .radius(8.0)
                .center_y()
                .hover(th.danger.alpha(0.10))
                .motion(theme::PRESS)
                .on_press({ let id = r.id.clone(); move |s: &mut State| s.stop_request_run(&id) })
                .child(icon("stop", icons::STOP, 11.0, th.danger.alpha(0.8)))
                .child(text("Stop").font(rune::TextStyle::new(12.0, 500.0).lh(18.0)).color(th.danger.alpha(0.85))),
        );
    }

    let mut body = col()
        .w_full()
        .px(14.0)
        .pt(12.0)
        .pb(10.0)
        .gap(6.0)
        .child(head)
        .child(text(split.text.as_str()).font(theme::request_title()).color(th.text).wrap());
    // What approving does, in one plain sentence under the headline (`.approval-consequence`); absent when the title
    // does not name it, so a guess never stands in for the payload below.
    if let (RequestKind::Approval, Some(said)) = (&r.kind, awui_view::approval_consequence::approval_consequence(r.title.lines().next().unwrap_or(""))) {
        body = body.child(text(said).font(rune::TextStyle::new(12.5, 400.0).lh(18.0)).color(th.text_2).wrap());
    }
    if question {
        if !q_detail.is_empty() {
            body = body.child(text(q_detail).font(rune::TextStyle::new(13.5, 400.0).lh(20.25)).color(th.text_2).wrap());
        }
    } else {
        if !r.detail.is_empty() {
            body = body.child(text(r.detail.as_str()).font(theme::small()).color(th.muted).wrap());
        }
        if !r.subject.is_empty() {
            let mut detail_box = row()
                .w_full()
                .px(12.0)
                .py(9.0)
                .radius(10.0)
                .fill(th.code_bg());
            if r.subject.lines().count() > 10 || r.subject.len() > 500 {
                detail_box = detail_box.max_h(240.0).scroll(rune::ScrollSpec { stick_bottom: false });
            }
            body = body.child(detail_box.child(text(r.subject.as_str()).font(theme::mono()).color(th.text_2).wrap().grow(1.0).min_w(0.0)));
        }
    }
    let actions = match &r.kind {
        RequestKind::Approval => {
            let (a, d) = (id.clone(), id.clone());
            let reason_id = r.id.clone();
            let reason_visible = s.request_drafts.reason_open.contains(&r.id);
            let mut row_ = row()
                .key("approval-actions")
                .w_full()
                .gap(8.0)
                .pt(4.0)
                .center_y()
                .flex_wrap();
            // The note is a bordered quiet secondary word (32 high / r8, muted ink, hairline-strong edge).
            let reason_word = (!reason_visible).then(|| sized_button_tx(th, "reason", "Add reason…", Tone::QuietBordered, Size::Quiet, move |st: &mut State, tx: &mut rune::Tx| {
                st.request_drafts.reason_open.insert(reason_id.clone());
                st.request_drafts.reasons.entry(reason_id.clone()).or_default().focused = true;
                tx.focus_when_shown(format!("req-reason-input-{}", reason_id), true);
            }));
            let deny = button_sized(th, "deny", "Deny", Tone::Outline, Size::Decision, move |st: &mut State| {
                let note = st.request_drafts.reasons.get(&d).map(|e| e.text.clone());
                let answer = match note {
                    Some(note) if !note.trim().is_empty() => crate::session::Answer::DenyWithReason(note),
                    _ => crate::session::Answer::Deny,
                };
                st.fold_answer_with(&d, crate::session::Answer::Deny);
                st.answer_request(&d, answer);
            }).on_key(decision_key(0));
            // Approve takes the focus when the card arrives (the web's `autoFocus`, moved there by
            // `request_ui::focus_front`), so the first arrow press trades places with Deny.
            let approve = button_sized(th, "approve", "Approve", Tone::Primary, Size::Decision, move |st: &mut State| {
                st.fold_answer_with(&a, crate::session::Answer::Approve);
                st.answer_request(&a, crate::session::Answer::Approve);
            }).on_key(decision_key(1));
            // The narrow window takes the card's 16 px side margins away, so the action row's
            // available width drops below the two decisions plus their 8 px gap. CSS then wraps
            // the flex spacer first, moving the decisions below the reason word at 390 px.
            if let Some(ref word) = reason_word {
                row_ = row_.child(word.clone());
            }
            let wrap_decisions = rune::memo::layout_with("approval-actions", |r| r[2]).is_some_and(|width| width < DECISION_ROW_MIN);
            if wrap_decisions && reason_word.is_some() {
                row_ = row_.child(el().w_full()).child(el().grow(1.0));
            } else {
                row_ = row_.child(el().grow(1.0));
            }
            row_ = row_.child(deny).child(approve);
            if reason_visible {
                col().key("approval-answer").w_full().child(row_).child(crate::request_ui::reason_field(s, r))
            } else {
                row_
            }
        }
        RequestKind::Text { .. } | RequestKind::Editor => crate::request_ui::input_body(s, r),
        RequestKind::Form => crate::request_ui::form_body(s, r),
        RequestKind::Question { choices } => {
            let request = awui_view::turns::InteractionRequest {
                id: r.id.clone(),
                kind: "select".into(),
                title: r.title.clone(),
                options: Some(choices.clone()),
                extra: serde_json::Map::from_iter([("optionDetails".into(), serde_json::json!(r.details))]),
            };
            // 1-9 pick an option while the card holds focus (the web's card `onKeyDown`); typing elsewhere is untouched.
            let (key_id, options) = (id.clone(), choices.clone());
            let mut list = col().key("choice-list").w_full().gap(4.0).pt(4.0).on_key(move |st: &mut State, k: &rune::KeyEvent, _tx: &mut rune::Tx| {
                if k.mods.ctrl || k.mods.cmd || k.mods.alt { return false; }
                let rune::Key::Text(typed) = &k.key else { return false };
                let Some(option) = awui_view::questions::digit_choice(typed, options.len()).and_then(|n| options.get(n)) else { return false };
                st.fold_answer_with(&key_id, crate::session::Answer::Choice(option.clone()));
                st.answer_request(&key_id, crate::session::Answer::Choice(option.clone()));
                true
            });
            let all = awui_view::questions::choices_of(&request);
            let count = all.len();
            if count > 6 {
                list = list.max_h(368.0).scroll(rune::ScrollSpec { stick_bottom: false });
            }
            for (i, c) in all.into_iter().enumerate() {
                list = list.child(choice_row(th, &id, i, count, c));
            }
            // The card's foot: its key hints, then the way out of the question without an answer.
            col().w_full().child(list).child(crate::request_ui::question_foot(s, r))
        }
    };
    body = body.child(actions);

    // The light: a conic gradient on an outer box, the card's own face on an inner one inset by the
    // ring's 1 px, so only the edge shows it (`.approval-card::after` masked to its border).
    let ring = std::f32::consts::TAU * ((s.now / 12.0) as f32).fract();
    let stops = [
        (0.0, th.warn.alpha(0.0)),
        (0.06, th.warn.alpha(0.55)),
        (0.095, th.warn),
        (0.17, th.warn.alpha(0.0)),
        (1.0, th.warn.alpha(0.0)),
    ];
    let card = el()
        .key(format!("req-{}", r.id))
        .w_full()
        .max_w(if narrow() { f32::INFINITY } else { chat_col(s) })
        .radius(16.0)
        .padding(1.0)
        .fill(th.warn.alpha(0.40))
        .conic_gradient([0.5, 0.5], if s.reduced { 0.0 } else { ring }, stops)
        .shadow(12.0, 40.0, th.bg.alpha(0.55))
        .child(el().w_full().radius(15.0).clip_rounded(15.0).fill(th.dock()).child(body))
        // `.approval-card` has no motion of its own: it takes the composer's place and gives it back at once.
        .transition(Transition::none());
    // Queued requests stand behind the front card (`.approval-stack.behind-N::before/::after`): one sheet
    // lifted 7 px at 96% for a second request, a fainter second at 13 px and 92% for a third or more.
    // Only the front card is drawn; the sheets say how much waits behind it, and the strip counts it.
    match awui_view::approval::queue_depth(pending) {
        0 => card,
        depth => {
            let mut stack = col().key(format!("req-stack-{}", r.id)).w_full().max_w(if narrow() { f32::INFINITY } else { chat_col(s) });
            if depth > 1 {
                stack = stack.child(sheet(th, 0.92, -13.0).opacity(0.7).key(format!("req-sheet-2-{}", r.id)));
            }
            stack.child(sheet(th, 0.96, -7.0).key(format!("req-sheet-1-{}", r.id))).child(card)
        }
    }
}

/// One queued sheet behind the front card: the card's own face and radius, lifted and shrunk from its
/// top edge (`transform-origin: top center`), painted behind the card it stands for.
fn sheet(th: &Theme, scale: f32, lift: f32) -> El {
    el()
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .radius(16.0)
        .fill(th.card())
        .border(1.0, th.hairline())
        .shadow(12.0, 40.0, th.bg.alpha(0.55))
        .origin(0.5, 0.0)
        .scale(scale)
        .offset(0.0, lift)
}

/// An arrow on a decision button (`moveDecision`): any arrow hands the focus to the other decision.
/// The handler lives on the two buttons, so the denial note's field keeps its arrows while it is typed
/// in, and a modified arrow (⌃⌘⌥) never moves focus.
fn decision_key(at: usize) -> impl Fn(&mut State, &rune::KeyEvent, &mut rune::Tx) -> bool {
    move |_st: &mut State, k: &rune::KeyEvent, tx: &mut rune::Tx| {
        if k.mods.ctrl || k.mods.cmd || k.mods.alt { return false; }
        if !matches!(k.key, rune::Key::Up | rune::Key::Down | rune::Key::Left | rune::Key::Right) { return false; }
        let Some(next) = awui_view::approval::next_decision(Some(at), 2) else { return false; };
        tx.focus(if next == 0 { "btn-deny" } else { "btn-approve" }, true);
        true
    }
}

/// One option as the web's `.choice` draws it: a numbered key tile (1-9 pick it), the label in 14/600 with a
/// "Recommended" pill, and the option's description under it. The recommended row wears the accent's edge and wash
/// so the eye lands there first; "Other (type your own)" reads quieter, since it asks for more rather than answering.
fn choice_row(th: &Theme, request_id: &str, i: usize, count: usize, c: awui_view::questions::Choice) -> El {
    let ink = if c.recommended { th.accent } else { th.muted };
    let key = el()
        .size(20.0, 20.0)
        .mt(1.0)
        .radius(8.0)
        .center()
        .border(1.0, if c.recommended { th.accent } else { th.hairline_strong() })
        .child(text(if i < 9 { format!("{}", i + 1) } else { String::new() }).font(rune::TextStyle::new(11.0, 600.0).lh(14.0).mono()).color(ink));
    let mut label = row()
        .gap(8.0)
        .center_y()
        .flex_wrap()
        .child(text(c.label.as_str()).font(rune::TextStyle::new(14.0, 600.0).lh(20.0)).color(if c.other { th.text_2 } else { th.text }).wrap());
    if c.recommended {
        label = label.child(
            row().key("choice-tag").px(6.0).radius(999.0).fill(th.accent.alpha(0.16))
                .child(text("Recommended").font(rune::TextStyle::new(11.0, 600.0).lh(16.5).tracking(0.22)).color(th.accent)),
        );
    }
    let mut body = col().grow(1.0).gap(2.0).child(label);
    if let Some(detail) = &c.detail {
        body = body.child(text(detail.as_str()).font(rune::TextStyle::new(12.5, 400.0).lh(18.75)).color(th.muted).wrap());
    }
    let (id, value) = (request_id.to_string(), c.value.clone());
    row()
        .key(format!("choice-{i}"))
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(10.0)
        .items_start()
        .radius(10.0)
        .role("button")
        .label(if c.recommended { format!("{}, recommended", c.label) } else { c.label.clone() })
        .focusable(true)
        .border(1.0, if c.recommended { th.accent.alpha(0.40) } else { th.hairline() })
        .fill(if c.recommended { th.accent.alpha(0.07) } else { Color::TRANSPARENT })
        .hover(th.hover())
        .motion(theme::PRESS)
        .press_scale(0.99).press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
        // Picking a row folds the card first, as every other way of answering does; the fold's line
        // is the record of the pick while the card sinks away.
        .on_press({ let id = id.clone(); move |st: &mut State| {
            st.fold_answer_with(&id, crate::session::Answer::Choice(value.clone()));
            st.answer_request(&id, crate::session::Answer::Choice(value.clone()));
        }})
        // ↑↓ walk the rows with wrap (`ChoiceList`'s roving focus); the recommended row holds the
        // focus on arrival, moved there by `request_ui::focus_front`.
        .on_key(move |_st: &mut State, k: &rune::KeyEvent, tx: &mut rune::Tx| {
            if k.mods.ctrl || k.mods.cmd || k.mods.alt { return false; }
            let dir = match k.key { rune::Key::Down => 1, rune::Key::Up => -1, _ => return false };
            let Some(next) = awui_view::questions::choice_step(Some(i), dir, count) else { return false; };
            tx.focus(format!("choice-{next}"), true);
            true
        })
        .child(key)
        .child(body)
}

/// The status line's weight (12 / 600).
struct TextStyleHelper;

impl TextStyleHelper {
    fn strip() -> rune::TextStyle {
        rune::TextStyle::new(12.0, 600.0).lh(16.0)
    }
}
