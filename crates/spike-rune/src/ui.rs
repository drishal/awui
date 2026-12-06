//! The screen itself: the inbox, the streaming transcript, the glass composer, the right column
//! of motion demos, and the frame overlay.
//!
//! Everything here reads [`State`] and returns elements. The only state mutations are queued
//! handlers, so the view stays a plain function of the state, as Rune expects.

use std::sync::atomic::Ordering;

use rune::{Align, Color, Drag, El, GrowthSpec, LineCap, Path, Phase, ScrollSpec, Shape, Side, TextEdit, TextStyle, Transition, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Markdown, TextInput};

use crate::effort;
use crate::feed::{self, DiffKind, DiffLine, Message, Part, RowState};
use crate::theme::{self, Theme};
use crate::{Approval, EFFORT_LABELS, EFFORT_STOPS, Ripple, SCROLL_AT_MS, State, millis_now, pulse};

pub fn view(s: &State, cx: &mut rune::Cx<State>) -> El {
    let t = &s.theme;
    let mut layer = Vec::new();
    let body = row()
        .key("body")
        .w_full()
        .h_full()
        .fill(t.bg)
        .child(inbox(s))
        .child(centre(s, &mut layer))
        .child(right(s));
    let mut frame = el().key("root").w_full().h_full().fill(t.bg).child(body);
    if s.overlay {
        frame = frame.child(overlay(s, cx));
    }
    rune_kit::root(frame, layer)
}

fn hairline(t: &Theme) -> El {
    el().w_full().h(1.0).fill(t.hairline())
}

// ---------------------------------------------------------------- left column

fn inbox(s: &State) -> El {
    let t = &s.theme;
    let header = row()
        .key("inbox-header")
        .w_full()
        .px(14.0)
        .py(12.0)
        .justify_between()
        .center_y()
        .child(text("Inbox").font(theme::title()).color(t.text))
        .child(text("300 sessions").font(theme::label()).color(t.muted));
    let rows = col()
        .key("inbox-rows")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            300,
            54.0,
            |_: &State, i| format!("row-{i}").into(),
            |s: &State, i| inbox_row(s, i),
        );
    let list = col()
        .key("inbox-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(rows);
    col()
        .key("inbox")
        .w(300.0)
        .h_full()
        .fill(t.surface)
        .child(header)
        .child(hairline(t))
        .child(list)
}

fn inbox_row(s: &State, i: usize) -> El {
    let t = &s.theme;
    let Some(r) = s.rows.get(i) else {
        return el();
    };
    let (dot, status) = match r.state {
        RowState::Working => (t.accent, "working"),
        RowState::Asking => (t.warn, "needs you"),
        RowState::Done => (t.ok, "done"),
        RowState::Idle => (t.muted.alpha(0.55), "idle"),
    };
    let mut mark = el().size(8.0, 8.0).radius(4.0).fill(dot);
    if r.state == RowState::Working {
        mark = mark.looping(pulse());
    }
    row()
        .key(format!("row-{i}"))
        .w_full()
        .px(12.0)
        .py(7.0)
        .gap(9.0)
        .center_y()
        .hover(t.surface_2)
        .role("button")
        .label(format!("{} — {}, {}", r.title, r.subtitle, status))
        .focusable(true)
        .on_press(|_: &mut State| {})
        .child(mark)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text(r.title.as_str()).font(theme::body_medium()).color(t.text).truncate())
                .child(
                    text(format!("{} · {}", r.harness, r.subtitle))
                        .font(theme::label())
                        .color(t.muted)
                        .truncate(),
                ),
        )
        .child(text(r.time.as_str()).font(theme::label()).color(t.faint()))
}

// ------------------------------------------------------------- centre column

fn centre(s: &State, layer: &mut Vec<El>) -> El {
    let dock = composer(s, layer);
    el()
        .key("centre")
        .grow(1.0)
        .h_full()
        .min_w(0.0)
        .child(transcript(s))
        .child(dock)
}

fn transcript(s: &State) -> El {
    let mut rows = col().key("transcript-rows").w_full().gap(14.0).growth(GrowthSpec::default());
    for (i, m) in s.messages.iter().enumerate() {
        let streaming = s.player.target() == Some(m.id) && !m.user;
        rows = rows.child(message(s, i, m, streaming));
    }
    if s.flown {
        rows = rows.child(queued_bubble(s));
    }
    // A spacer, not viewport padding: `stick_bottom` lands the content's last child on the
    // viewport's bottom edge, so the dock's height has to be part of the content.
    rows = rows.child(el().key("transcript-tail").w_full().h(118.0));
    let scroll = col()
        .key("transcript")
        .w_full()
        .h_full()
        .min_h(0.0)
        .px(24.0)
        .pt(16.0)
        .scroll(ScrollSpec::stick_bottom())
        .on_scroll_offset(|_pos| {
            SCROLL_AT_MS.store(millis_now(), Ordering::Relaxed);
        })
        .child(rows);
    el().w_full().h_full().min_h(0.0).child(scroll)
}

fn message(s: &State, i: usize, m: &Message, streaming: bool) -> El {
    let t = &s.theme;
    let mut body = col().w_full().gap(10.0);
    for (j, part) in m.parts.iter().enumerate() {
        body = match part {
            Part::Markdown(src) => body.child(markdown_part(s, i, j, src, streaming && j + 1 == m.parts.len())),
            Part::Diff(lines) => body.child(diff_block(s, lines)),
        };
    }
    if m.user {
        row()
            .key(format!("msg-{i}"))
            .w_full()
            .justify_end()
            .child(
                // A column, so the text is stretched to the bubble's width and wraps inside it.
                col()
                    .w(520.0)
                    .px(13.0)
                    .py(9.0)
                    .radius(14.0)
                    .fill(t.surface_2)
                    .child(text(user_text(m).as_str()).font(theme::body()).color(t.text).wrap()),
            )
            .transition(Transition::offset(0.0, 6.0).combined(Transition::opacity()))
            .transition_motion(theme::ENTER, theme::LEAVE)
    } else {
        col()
            .key(format!("msg-{i}"))
            .w_full()
            .child(
                row()
                    .gap(6.0)
                    .center_y()
                    .child(text("awui").font(theme::label()).color(t.muted))
                    .child(text("· pi · opus-4.6").font(theme::label()).color(t.faint())),
            )
            .child(body)
            .streaming(streaming)
            .transition(Transition::offset(0.0, 6.0).combined(Transition::opacity()))
            .transition_motion(theme::ENTER, theme::LEAVE)
    }
}

/// A message's Markdown drawn block by block: prose through the kit's parser, a fence as a numbered
/// panel and a pipe table as a table. While the answer streams, the line still being typed is plain
/// text under the last complete block, so an unfinished block never redraws the ones above it.
fn markdown_part(s: &State, i: usize, j: usize, src: &str, streaming: bool) -> El {
    let t = &s.theme;
    let (blocks, tail) = feed::blocks(src, streaming);
    let mut body = col().w_full().gap(10.0);
    for (k, block) in blocks.iter().enumerate() {
        body = body.child(match block {
            feed::Block::Prose(source) => Markdown::new(source.as_str())
                .selectable(true)
                .reveal(if streaming { 0.18 } else { 0.0 })
                .build(&s.kit)
                .key(format!("md-{i}-{j}-{k}")),
            feed::Block::Code { lang, lines } => code_panel(s, format!("code-{i}-{j}-{k}"), lang, lines),
            feed::Block::Table { head, rows } => table_block(s, format!("table-{i}-{j}-{k}"), head, rows),
        });
    }
    if !tail.is_empty() {
        body = body.child(
            text(tail.as_str())
                .key(format!("tail-{i}-{j}"))
                .font(theme::body())
                .color(t.text)
                .wrap(),
        );
    }
    body
}

/// A fenced block as awui draws it: a rounded dark panel, the language in its header and a line
/// number beside every line.
fn code_panel(s: &State, key: String, lang: &str, lines: &[String]) -> El {
    let t = &s.theme;
    let label = if lang.is_empty() { "code".to_string() } else { lang.to_string() };
    let mut panel = col()
        .key(key)
        .w_full()
        .radius(10.0)
        .clip_rounded(10.0)
        .fill(t.code_bg())
        .border(1.0, t.hairline())
        .child(
            row()
                .key("code-head")
                .w_full()
                .h(30.0)
                .px(12.0)
                .center_y()
                .child(text(label).font(theme::mono_small()).color(t.muted))
                .child(el().grow(1.0))
                .child(text(format!("{} lines", lines.len())).font(theme::mono_small()).color(t.faint())),
        )
        .child(hairline(t));
    for (n, line) in lines.iter().enumerate() {
        panel = panel.child(
            row()
                .key(format!("code-line-{n}"))
                .w_full()
                .px(12.0)
                .gap(12.0)
                .child(el().w(18.0).child(text(format!("{}", n + 1)).font(theme::mono_small()).color(t.faint())))
                .child(text(line.as_str()).font(theme::mono()).color(t.text_2).truncate()),
        );
    }
    panel.child(el().w_full().h(8.0))
}

/// A pipe table: a tinted label band over its rules, then one row per record.
fn table_block(s: &State, key: String, head: &[String], rows: &[Vec<String>]) -> El {
    let t = &s.theme;
    let mut header = row().key("table-head").w_full().h(32.0).fill(t.code_bg());
    for cell in head {
        header = header.child(
            row()
                .grow(1.0)
                .px(10.0)
                .center_y()
                .child(text(cell.to_uppercase()).font(TextStyle::new(11.0, 700.0)).color(t.muted)),
        );
    }
    let mut table = col()
        .key(key)
        .w_full()
        .radius(10.0)
        .clip_rounded(10.0)
        .fill(t.card())
        .border(1.0, t.hairline())
        .child(header)
        .child(el().w_full().h(2.0).fill(t.hairline_strong()));
    for (n, cells) in rows.iter().enumerate() {
        let mut line = row().key(format!("table-row-{n}")).w_full().h(32.0);
        for cell in cells {
            line = line.child(
                row()
                    .grow(1.0)
                    .px(10.0)
                    .center_y()
                    .child(text(cell.as_str()).font(theme::small()).color(t.text_2).truncate()),
            );
        }
        table = table.child(line);
        if n + 1 < rows.len() {
            table = table.child(hairline(t));
        }
    }
    table
}

fn user_text(m: &Message) -> String {
    match m.parts.first() {
        Some(Part::Markdown(s)) => s.clone(),
        _ => String::new(),
    }
}

/// The transcript's small diff block: one mono line per row, tinted by kind.
fn diff_block(s: &State, lines: &[DiffLine]) -> El {
    let t = &s.theme;
    let mut block = col().key("diff").w_full().radius(10.0).clip_rounded(10.0).fill(t.surface).py(4.0);
    for (i, line) in lines.iter().enumerate() {
        let (bg, fg) = match line.kind {
            DiffKind::Add => (t.ok.alpha(0.12), t.ok),
            DiffKind::Remove => (t.danger.alpha(0.12), t.danger),
            DiffKind::Hunk => (Color::TRANSPARENT, t.info),
            DiffKind::Context => (Color::TRANSPARENT, t.text_2),
        };
        let gutter = match line.kind {
            DiffKind::Add => "+",
            DiffKind::Remove => "−",
            DiffKind::Context => " ",
            DiffKind::Hunk => "@",
        };
        block = block.child(
            row()
                .key(format!("diff-{i}"))
                .w_full()
                .px(10.0)
                .py(1.0)
                .gap(8.0)
                .fill(bg)
                .child(text(gutter).font(theme::mono_small()).color(fg))
                .child(text(line.text).font(theme::mono()).color(fg).truncate()),
        );
    }
    block
}

fn queued_bubble(s: &State) -> El {
    let t = &s.theme;
    row()
        .key("queue-strip")
        .w_full()
        .justify_end()
        .child(
            el()
                .key("queue-bubble")
                .matched("queue-pill")
                .matched_motion(theme::SPRING_ANIM)
                .px(13.0)
                .py(9.0)
                .radius(14.0)
                .fill(t.accent.alpha(0.18))
                .child(text("queued: the blur keeps flickering").font(theme::body()).color(t.accent)),
        )
}

// ------------------------------------------------------------------ composer

fn composer(s: &State, layer: &mut Vec<El>) -> El {
    let t = &s.theme;
    let sigma = s.blur_sigma();
    // The solid tier is opaque when there is no blur, so text never shows through it.
    let glass = if sigma > 0.0 { t.surface.alpha(0.55) } else { t.surface };
    let field = TextInput::new(&s.draft)
        .label("Message")
        .plain()
        .width(None)
        .placeholder("Message awui… (Enter sends, Shift+Enter adds a line)")
        .on_edit(|s: &mut State| &mut s.draft)
        .on_submit(|s: &mut State, tx: &mut rune::Tx| {
            send(s, tx);
        })
        .build(&s.kit)
        .key("composer-input");

    let send_btn = el()
        .key("composer-send")
        .role("button")
        .label("Send")
        .focusable(true)
        .size(30.0, 30.0)
        .radius(15.0)
        .fill(t.accent)
        .motion(theme::PRESS)
        .press_scale(0.94)
        .on_drag(|s: &mut State, d: &mut Drag, _: &mut rune::Tx| {
            if d.phase == Phase::Down {
                s.ripple = Some(Ripple { x: d.x, y: d.y, at: s.now });
            }
        })
        .on_press_tx(|s: &mut State, tx: &mut rune::Tx| send(s, tx))
        .center()
        .child(el().size(16.0, 16.0).child(el().shape(
            Shape::new().stroke_svg("M8 13V3M3.75 7.25L8 3l4.25 4.25", 1.5, LineCap::Round, t.accent_fg),
        )));

    let mut actions = row().gap(6.0).center_y().child(send_btn);
    if s.ripple.is_some() {
        actions = actions.child(ripple_dot(s));
    }

    // Only one side of a matched pair is mounted: the pill in the dock before it flies, the
    // bubble in the transcript after. Both carry the same matched id, so Rune morphs one into
    // the other instead of crossfading.
    let queued = if s.flown {
        row()
            .key("queue-ghost")
            .px(10.0)
            .py(4.0)
            .radius(9.0)
            .child(text("queued · in the transcript").font(theme::label()).color(t.muted))
    } else {
        el()
            .key("queue-pill")
            .matched("queue-pill")
            .matched_motion(theme::SPRING_ANIM)
            .role("button")
            .label("Queued prompt: the blur keeps flickering")
            .focusable(true)
            .px(10.0)
            .py(4.0)
            .radius(9.0)
            .fill(t.accent.alpha(0.14))
            .hover(t.accent.alpha(0.22))
            .on_press(|s: &mut State| s.flown = true)
            .child(text("queued · the blur keeps flickering").font(theme::label()).color(t.accent))
    };
    let queue = row()
        .key("queue-row")
        .w_full()
        .gap(8.0)
        .center_y()
        .justify_between()
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(queued)
                .child(
                    text(if sigma > 0.0 { "blur 12px" } else { "no blur · streaming" })
                        .font(theme::label())
                        .color(if sigma > 0.0 { t.muted } else { t.warn }),
                ),
        )
        .child(model_button(s, layer));

    col()
        .key("dock")
        .pin(Some(16.0), None, Some(16.0), Some(14.0))
        .gap(8.0)
        .padding(10.0)
        .radius(16.0)
        .fill(glass)
        .backdrop_blur(sigma)
        .border(1.0, t.hairline())
        .motion(theme::SPRING)
        .child(queue)
        // The field is a flex-grown wrapper: an input with `width: None` otherwise takes the
        // whole row and pushes the send button past the dock's edge.
        .child(row().w_full().gap(8.0).center_y().child(el().grow(1.0).min_w(0.0).child(field)).child(actions))
}

fn ripple_dot(s: &State) -> El {
    let t = &s.theme;
    let Some(r) = s.ripple else {
        return el();
    };
    let p = (((s.now - r.at) / 0.45) as f32).clamp(0.0, 1.0);
    let d = 12.0 + 46.0 * p;
    el()
        .key("ripple")
        .absolute(r.x - d / 2.0, r.y - d / 2.0)
        .size(d, d)
        .radius(d / 2.0)
        .fill(t.accent.alpha(0.28 * (1.0 - p)))
}

fn model_button(s: &State, layer: &mut Vec<El>) -> El {
    let t = &s.theme;
    let trigger = el()
        .key("model-button")
        .role("button")
        .label("Choose model")
        .focusable(true)
        .expanded(s.menu_open)
        .px(9.0)
        .py(4.0)
        .radius(9.0)
        .fill(if s.menu_open { t.surface_2 } else { Color::TRANSPARENT })
        .hover(t.surface_2)
        .on_press(|s: &mut State| s.menu_open = !s.menu_open)
        .child(text(format!("{} ▾", s.model)).font(theme::label()).color(t.text_2));
    if s.menu_open {
        let mut menu = col()
            .key("model-menu")
            .anchored("model-button", Side::Top, Align::End, 6.0)
            .w(190.0)
            .padding(6.0)
            .gap(2.0)
            .radius(12.0)
            .fill(t.surface_2)
            .border(1.0, t.hairline())
            .on_escape(|s: &mut State, _tx: &mut rune::Tx| s.menu_open = false)
            .transition(Transition::scale(0.96).combined(Transition::opacity()))
            .transition_motion(theme::SPRING_ANIM, theme::LEAVE);
        for (i, (id, note)) in [
            ("opus-4.6", "deep reasoning"),
            ("sonnet-4.6", "fast"),
            ("gpt-5.6", "balanced"),
            ("local-qwen", "on device"),
        ]
        .iter()
        .enumerate()
        {
            let current = *id == s.model;
            menu = menu.child(
                row()
                    .key(format!("model-{i}"))
                    .w_full()
                    .px(9.0)
                    .py(6.0)
                    .gap(8.0)
                    .radius(8.0)
                    .center_y()
                    .justify_between()
                    .fill(if current { t.accent.alpha(0.16) } else { Color::TRANSPARENT })
                    .hover(t.surface)
                    .role("menuitem")
                    .label(*id)
                    .focusable(true)
                    .on_press(move |s: &mut State| {
                        s.model = id;
                        s.menu_open = false;
                    })
                    .child(text(*id).font(theme::body_medium()).color(if current { t.accent } else { t.text }))
                    .child(text(*note).font(theme::label()).color(t.muted)),
            );
        }
        layer.push(menu);
    }
    trigger
}

fn send(s: &mut State, tx: &mut rune::Tx) {
    let draft = s.draft.text.trim().to_string();
    if draft.is_empty() {
        return;
    }
    feed::push_capped(&mut s.messages, Message::prompt(&draft));
    s.draft = TextEdit::new("");
    s.draft.focused = true;
    s.player.stream = None;
    s.player.next_turn_at = s.now + feed::TURN_GAP_SECONDS;
    tx.request_poll();
}

// --------------------------------------------------------------- right column

fn right(s: &State) -> El {
    let t = &s.theme;
    // One growth stack holds the cards, as the scroll viewport's only child: a card that grows
    // (a disclosure opening, an approval leaving) glides and carries the cards below it.
    let cards = col()
        .key("right-rows")
        .w_full()
        .gap(16.0)
        .growth(GrowthSpec::default())
        .child(tool_card(s))
        .child(liquid_card(s))
        .child(effort_card(s))
        .child(approvals_card(s))
        .child(morph_card(s));
    col()
        .key("right")
        .w(340.0)
        .h_full()
        .fill(t.bg)
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec { stick_bottom: false })
                .px(14.0)
                // The frame HUD floats over this column's top-right corner when it is on, so
                // the column keeps that strip clear instead of hiding the first card.
                .pt(if s.overlay { 104.0 } else { 14.0 })
                .pb(14.0)
                .child(cards),
        )
}

fn card_head(t: &Theme, title: &str, note: &str) -> El {
    row()
        .w_full()
        .justify_between()
        .center_y()
        .child(text(title).font(theme::heading()).color(t.text))
        .child(text(note).font(theme::label()).color(t.muted))
}

fn tool_card(s: &State) -> El {
    let t = &s.theme;
    // The chevron is a vector path, never a scaled glyph: a rotated shape stays sharp.
    let chevron = el()
        .key("card-chevron")
        .size(12.0, 12.0)
        .rotate(if s.card_open { 90f32.to_radians() } else { 0.0 })
        .motion(theme::SPRING)
        .child(el().shape(
            Shape::new()
                .stroke_path(&Path::from_svg("M4 2 L9 6 L4 10"), 1.6, LineCap::Round, t.text_2),
        ));
    let header = row()
        .key("card-header")
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(9.0)
        .center_y()
        .role("button")
        .label("Tool call: edit styles/composer.css")
        .expanded(s.card_open)
        .focusable(true)
        .on_press(|s: &mut State| s.card_open = !s.card_open)
        .child(chevron)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text("Edit styles/composer.css").font(theme::body_medium()).color(t.text).truncate())
                .child(text("edit · 2 files · 0.8 s").font(theme::label()).color(t.muted)),
        )
        .child(text("done").font(theme::label()).color(t.ok));

    let mut card = col()
        .key("card")
        .w_full()
        .radius(12.0)
        .clip_rounded(12.0)
        .fill(t.raised())
        .border(1.0, t.hairline())
        .child(header);
    if s.card_open {
        let body = col()
            .key("card-body")
            .w_full()
            .gap(10.0)
            .px(12.0)
            .pb(12.0)
            // The disclosure's measured-height unfurl: the card's row grows on the column's
            // growth spring, so a reversed click keeps its velocity mid-fold.
            .transition(Transition::opacity())
            .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
            .child(diff_block(s, &feed::demo_diff()))
            .child(
                text("The gate reads two booleans and a 600 ms timer. Blur under a moving transcript is the costliest thing on the page.")
                    .font(theme::body())
                    .color(t.text_2)
                    .wrap(),
            );
        card = card.child(body);
    }
    card
}

/// The liquid progress bar: a spring fill, a meniscus at its wet edge and a ring that swells.
fn liquid_card(s: &State) -> El {
    let t = &s.theme;
    let pct = (s.progress * 100.0).round();
    let track = el()
        .key("bar-track")
        .w_full()
        .h(12.0)
        .radius(6.0)
        .clip_rounded(6.0)
        .fill(t.surface_2)
        .child(
            el()
                .key("bar-fill")
                .h_full()
                .w_frac(s.progress.clamp(0.0, 1.0))
                .radius(6.0)
                .fill(t.accent)
                .motion(theme::SPRING)
                .width_leads()
                .child(
                    // The meniscus: a lighter cap on the wet edge, a little taller than the fill.
                    el()
                        .key("bar-meniscus")
                        .absolute(-0.0, -2.0)
                        .w(3.0)
                        .h(16.0)
                        .radius(2.0)
                        .fill(t.info.alpha(0.8)),
                ),
        );
    let ring = ring_view(s, 54.0, s.context);
    row()
        .key("liquid-card")
        .w_full()
        .radius(12.0)
        .padding(12.0)
        .gap(14.0)
        .fill(t.raised())
        .border(1.0, t.hairline())
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(10.0)
                .child(col().gap(4.0).child(text("Liquid progress").font(theme::heading()).color(t.text)).child(text(format!("{pct:.0}% · --filled spring, loop 2.4 s")).font(theme::label()).color(t.muted)))
                .child(track)
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .justify_between()
                        .child(text("context").font(theme::label()).color(t.muted))
                        .child(text(format!("{:.0}% of 200k", s.context * 100.0)).font(theme::label()).color(t.text_2)),
                ),
        )
        .child(ring)
}

/// A context ring: an arc drawn as one stroked path, the share in the middle.
fn ring_view(s: &State, size: f32, share: f32) -> El {
    let t = &s.theme;
    let r = size / 2.0 - 4.0;
    let c = size / 2.0;
    let a = share.clamp(0.0, 1.0) * std::f32::consts::TAU;
    let (sx, sy) = (c + r * a.cos(), c + r * a.sin());
    let large = if share > 0.5 { 1 } else { 0 };
    let track = Path::from_svg(&format!(
        "M{c} {}a{r} {r} 0 1 1 0 {}a{r} {r} 0 1 1 0 -{}Z",
        2.0 * r,
        2.0 * r,
        2.0 * r
    ));
    let arc = Path::from_svg(&format!("M{c} {}A{r} {r} 0 {large} 1 {sx:.2} {sy:.2}", c - r));
    el()
        .key("context-ring")
        .size(size, size)
        .child(el().shape(Shape::new().stroke_path(&track, 5.0, LineCap::Round, t.surface_2)))
        .child(el().shape(
            Shape::new().stroke_path(&arc, 5.0, LineCap::Round, t.info),
        ))
        .child(
            el()
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .center()
                .child(text(format!("{:.0}%", share * 100.0)).font(theme::body_medium()).color(t.text)),
        )
}

/// The effort slider: the ported liquid engine, five stops, drag or click to move.
const TRACK_W: f32 = 264.0;

fn effort_card(s: &State) -> El {
    let t = &s.theme;
    let width = TRACK_W;
    let cy = 15.0;
    let g = effort::geometry(&s.effort, &EFFORT_STOPS, width, cy);
    let label = EFFORT_LABELS[s.effort_last_stop.min(4)];

    let mut stops = row().key("effort-stops").w_full().h(30.0).items_center();
    for (i, stop) in EFFORT_STOPS.iter().enumerate() {
        let wet = g.wet.get(i).copied().unwrap_or(false);
        stops = stops.child(
            el()
                .absolute(stop - 3.0, cy - 3.0)
                .size(6.0, 6.0)
                .radius(3.0)
                .fill(if wet { t.accent } else { t.muted.alpha(0.5) }),
        );
    }

    let mut liquid = el()
        .key("effort-liquid")
        .w(width)
        .h(30.0)
        .clip_rounded(15.0)
        .child(el().absolute(0.0, cy - 3.0).w(width).h(6.0).radius(3.0).fill(t.surface_2))
        .child(stops);
    // The wash: the filled part up to the wet front, with its own meniscus.
    liquid = liquid.child(
        el()
            .key("effort-wash")
            .absolute(0.0, 0.0)
            .w(width)
            .h(30.0)
            .shape(
                Shape::new()
                    .fill_path(&Path::from_svg(&g.wash_body), t.accent.alpha(0.22))
                    .stroke_path(&Path::from_svg(&g.wash_rim), 1.5, LineCap::Round, t.accent),
            ),
    );
    if !g.neck.is_empty() {
        liquid = liquid.child(
            el()
                .key("effort-neck")
                .absolute(0.0, 0.0)
                .w(width)
                .h(30.0)
                .shape(Shape::new().fill_path(&Path::from_svg(&g.neck), t.accent)),
        );
    }
    // The bead: drawn last so it covers the neck's attachment.
    liquid = liquid.child(
        el()
            .key("effort-bead")
            .absolute(s.effort.thumb.x - 10.0 * g.sx, cy - 10.0 * g.sy)
            .size(20.0 * g.sx, 20.0 * g.sy)
            .radius(10.0)
            .fill(t.text)
            .shadow(8.0, 16.0, t.bg.alpha(0.55)),
    );

    let hit = el()
        .key("effort-hit")
        .w(width)
        .h(30.0)
        .role("slider")
        .label("Effort")
        .focusable(true)
        .range_value(s.effort_last_stop as f64, 0.0, 4.0)
        .range_step(1.0f64)
        .on_drag(|s: &mut State, d: &mut Drag, _: &mut rune::Tx| {
            let x = d.x.clamp(0.0, TRACK_W);
            let stop = nearest_stop(x);
            match d.phase {
                Phase::Down => {
                    s.effort_dragging = true;
                    s.effort.from = s.effort_last_stop;
                }
                Phase::Up => {
                    s.effort_dragging = false;
                    s.effort.from = s.effort_last_stop;
                    s.effort.target = EFFORT_STOPS[stop];
                    s.effort.armed = true;
                    s.effort_last_stop = stop;
                    return;
                }
                Phase::Move => {}
            }
            s.effort.target = x;
            // While the pointer holds the bead, the bead follows the pointer directly.
            s.effort.thumb.x = x;
            s.effort.thumb.v = 0.0;
            s.effort_last_stop = stop;
        })
        .on_key(|s: &mut State, key: &rune::KeyEvent, _: &mut rune::Tx| {
            let step = match key.key {
                rune::Key::Left => -1i32,
                rune::Key::Right => 1,
                _ => return false,
            };
            let next = (s.effort_last_stop as i32 + step).clamp(0, 4) as usize;
            if next != s.effort_last_stop {
                s.effort.from = s.effort_last_stop;
                s.effort_last_stop = next;
                s.effort.target = EFFORT_STOPS[next];
                s.effort.armed = true;
            }
            true
        })
        .child(liquid)
        .child(opacity_label(t, label, width));

    col()
        .key("effort-card")
        .w_full()
        .radius(12.0)
        .padding(12.0)
        .gap(10.0)
        .fill(t.raised())
        .border(1.0, t.hairline())
        .child(card_head(t, "Effort", label))
        .child(el().w_full().h(34.0).child(hit))
}

fn opacity_label(t: &Theme, label: &str, width: f32) -> El {
    row()
        .key("effort-labels")
        .absolute(0.0, 26.0)
        .w(width)
        .justify_between()
        .child(text("none").font(theme::label()).color(t.faint()))
        .child(text(label).font(theme::label()).color(t.accent))
        .child(text("max").font(theme::label()).color(t.faint()))
}

fn nearest_stop(x: f32) -> usize {
    let mut best = (f32::MAX, 0);
    for (i, stop) in EFFORT_STOPS.iter().enumerate() {
        let d = (x - stop).abs();
        if d < best.0 {
            best = (d, i);
        }
    }
    best.1
}

/// Three approval cards; Approve or Deny takes one out and the rest glide up.
fn approvals_card(s: &State) -> El {
    let t = &s.theme;
    let mut card = col()
        .key("approvals")
        .w_full()
        .radius(12.0)
        .padding(12.0)
        .gap(8.0)
        .fill(t.raised())
        .border(1.0, t.hairline())
        .child(card_head(t, "Needs you", &format!("{} left", s.approvals.len())));
    if s.approvals.is_empty() {
        card = card
            .child(text("All clear.").font(theme::body()).color(t.text_2).wrap())
            .child(
                Button::new("Reset the stack")
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Small)
                    .on_press(|s: &mut State| {
                        s.approvals = crate::demo_approvals();
                    })
                    .build(&s.kit),
            );
        return card;
    }
    for a in &s.approvals {
        card = card.child(approval_row(s, a));
    }
    card
}

fn approval_row(s: &State, a: &Approval) -> El {
    let t = &s.theme;
    let id = a.id;
    row()
        .key(format!("approval-{id}"))
        .w_full()
        .gap(8.0)
        .px(10.0)
        .py(8.0)
        .radius(9.0)
        .center_y()
        .fill(t.surface)
        .items_start()
        .transition(Transition::offset(0.0, -8.0).combined(Transition::opacity()))
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(text(a.title.as_str()).font(theme::body_medium()).color(t.text).truncate())
                .child(text(a.detail.as_str()).font(theme::label()).color(t.muted).truncate()),
        )
        .child(
            Button::new("Deny")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(move |s: &mut State| s.approvals.retain(|x| x.id != id))
                .build(&s.kit),
        )
        .child(
            Button::new("Approve")
                .variant(ButtonVariant::Contrast)
                .control_size(ControlSize::Small)
                .on_press(move |s: &mut State| s.approvals.retain(|x| x.id != id))
                .build(&s.kit),
        )
}

/// The morph demo: the queued pill in the composer has already flown to the transcript.
fn morph_card(s: &State) -> El {
    let t = &s.theme;
    col()
        .key("morph-card")
        .w_full()
        .radius(12.0)
        .padding(12.0)
        .gap(8.0)
        .fill(t.raised())
        .border(1.0, t.hairline())
        .child(card_head(t, "Shared element", if s.flown { "flew" } else { "in the composer" }))
        .child(
            text(if s.flown {
                "The queued pill is in the transcript. Press Reset to fly it back (matched geometry, no crossfade)."
            } else {
                "Press the queued pill in the composer: it flies into the transcript and resizes."
            })
            .font(theme::body())
            .color(t.text_2)
            .wrap()
            .max_lines(4),
        )
        .child(
            row().gap(8.0).child(
                Button::new(if s.flown { "Reset the flight" } else { "Fly it" })
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Small)
                    .on_press(|s: &mut State| s.flown = !s.flown)
                    .build(&s.kit),
            ),
        )
}

// ------------------------------------------------------------------- overlay

fn overlay(s: &State, cx: &mut rune::Cx<State>) -> El {
    let t = &s.theme;
    let (w, _) = cx.window_size();
    let scale = s.scale_hint;
    let stats = &s.stats;
    let refresh = stats.refresh_hz.map(|hz| format!("{hz:.0} Hz")).unwrap_or_else(|| "refresh ?".into());
    let physical = format!("{:.0}×{:.0} pt · {:.0}×{:.0} px", w, cx.window_size().1, w * scale, cx.window_size().1 * scale);
    let lines = [
        format!("{:.0} fps  ·  {}  ·  scale {scale:.2}", stats.avg_fps, refresh),
        format!("p50 {:.1}  p95 {:.1}  max {:.1} ms", stats.p50_ms, stats.p95_ms, stats.max_ms),
        format!("missed {}  ·  {}", stats.missed, physical),
        format!(
            "{}  ·  {}",
            if s.player.paused { "stream paused (F10)" } else { "streaming" },
            if s.reduced { "reduced motion (F11)" } else { "motion on (F11)" }
        ),
    ];
    let mut panel = col()
        .key("overlay")
        .absolute((w - 286.0).max(8.0), 10.0)
        .w(278.0)
        .padding(9.0)
        .gap(2.0)
        .radius(10.0)
        .fill(t.surface.alpha(0.86))
        .border(1.0, t.hairline());
    for (i, line) in lines.iter().enumerate() {
        panel = panel.child(
            text(line.as_str())
                .key(format!("overlay-line-{i}"))
                .font(if i == 0 { theme::mono() } else { theme::mono_small() })
                .color(if i == 0 { t.text } else { t.text_2 }),
        );
    }
    panel
}
