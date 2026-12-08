//! The dock under the transcript: the status stack (queued prompts and the work recap), a waiting
//! request's card, and the composer, laid out the way `composer.css` and `status-stack.css` lay them out.
//!
//! The composer is one 24 px-radius glass card: the message field on top, and under it a single row of
//! controls: three ghost icons, the agent/model/effort group, the permission pill, then the context
//! figure and the send. While a run is going the send turns into Stop, with Steer and Follow-up beside
//! it, as the web's does. A queued prompt is a row of the status stack, not a chip inside the composer:
//! it can be edited, sent now or dropped, and when its turn starts its bubble flies from that row into
//! the transcript (matched geometry), so the person sees which prompt was taken.

use crate::icons::Glyph;
use rune::{Color, Drag, El, GrowthSpec, LineCap, Path, Phase, Shape, Transition, col, el, row, text};
use rune_kit::TextInput;

use crate::theme::{self, Theme};
use crate::ui::{self, CHAT_COL, icon, icons};
use crate::{Ripple, State};

/// The whole dock: stack, request cards, composer.
pub fn dock(s: &State, layer: &mut Vec<El>) -> El {
    let mut dock = col().key("dock").w_full().px(20.0).pb(14.0).pt(6.0).items_center();
    for r in &s.requests {
        dock = dock.child(crate::chat_ui::request_card(s, r)).child(el().h(8.0));
    }
    if s.turns.is_empty() && !s.approvals.is_empty() && !s.messages.is_empty() {
        dock = dock.child(ui::approvals_card(s));
    }
    if let Some(stack) = status_stack(s) {
        dock = dock.child(stack).child(el().h(6.0));
    }
    dock.child(composer(s, layer))
}

// ---------------------------------------------------------------- status stack

/// A face a stack card wears: the composer's own, a step quieter, with the hairline and the 12 px radius.
fn stack_card(t: &Theme, key: &str) -> El {
    col()
        .key(key.to_string())
        .w_full()
        .max_w(CHAT_COL)
        .radius(12.0)
        .clip_rounded(12.0)
        .fill(t.card())
        .border(1.0, t.hairline())
        .growth(GrowthSpec::default())
}

/// The cards above the prompt: queued prompts first (they are what happens next), then the recap.
fn status_stack(s: &State) -> Option<El> {
    let t = &s.theme;
    let recap = s.recap();
    if s.queued.is_empty() && recap.is_none() && s.todos.is_empty() {
        return None;
    }
    let mut stack = col().key("status-stack").w_full().max_w(CHAT_COL).gap(6.0).growth(GrowthSpec::default());
    if !s.queued.is_empty() {
        let mut card = stack_card(t, "queue-card");
        card = card.child(
            row()
                .w_full()
                .h(30.0)
                .px(12.0)
                .gap(8.0)
                .center_y()
                .child(text("Queued").font(theme::heading()).color(t.text))
                .child(text(format!("{}", s.queued.len())).font(theme::label()).color(t.muted))
                .child(el().grow(1.0))
                .child(text("Sent in order as each run settles").font(theme::label()).color(t.muted)),
        );
        for (i, q) in s.queued.iter().enumerate() {
            card = card.child(ui::hairline(t)).child(queue_row(s, i, &q.id, &q.text));
        }
        stack = stack.child(card);
    }
    if !s.todos.is_empty() {
        stack = stack.child(todos_card(s));
    }
    if let Some((label, count)) = recap {
        let open = s.is_open("recap");
        let head = row()
            .key("recap-head")
            .w_full()
            .h(32.0)
            .px(12.0)
            .gap(8.0)
            .center_y()
            .role("button")
            .label("Work recap")
            .expanded(open)
            .focusable(true)
            .hover(t.hover())
            .on_press(|st: &mut State| st.toggle("recap"))
            .child(el().size(14.0, 14.0).rotate(if open { std::f32::consts::FRAC_PI_2 } else { 0.0 }).motion(theme::SPRING).child(icon("g", icons::CHEVRON_RIGHT, 14.0, t.muted)))
            .child(text(label).font(theme::small()).color(t.text_2))
            .child(el().grow(1.0))
            .child(text(count).font(theme::label()).color(t.muted));
        let mut card = stack_card(t, "recap-card").child(head);
        if open {
            card = card.child(
                col()
                    .key("recap-body")
                    .w_full()
                    .px(12.0)
                    .pb(10.0)
                    .gap(4.0)
                    .transition(Transition::opacity())
                    .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
                    .child(text("Edited 2 files, ran 1 check. Nothing is waiting on you.").font(theme::small()).color(t.text_2).wrap()),
            );
        }
        stack = stack.child(card);
    }
    Some(stack)
}

/// The agent's checklist as one stack row ("Todos 1/3") that opens onto the items, done ones struck through.
fn todos_card(s: &State) -> El {
    let t = &s.theme;
    let open = s.is_open("todos");
    let done = s.todos.iter().filter(|x| x.done).count();
    let head = row()
        .key("todos-head")
        .w_full()
        .h(32.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .role("button")
        .label("Todos")
        .expanded(open)
        .focusable(true)
        .hover(t.hover())
        .on_press(|st: &mut State| st.toggle("todos"))
        .child(el().size(14.0, 14.0).rotate(if open { std::f32::consts::FRAC_PI_2 } else { 0.0 }).motion(theme::SPRING).child(icon("g", icons::CHEVRON_RIGHT, 14.0, t.muted)))
        .child(text("Todos").font(theme::small()).color(t.text_2))
        .child(el().grow(1.0))
        .child(text(format!("{done}/{}", s.todos.len())).font(theme::label()).color(t.muted));
    let mut card = stack_card(t, "todos-card").child(head);
    if open {
        let mut body = col()
            .key("todos-body")
            .w_full()
            .px(12.0)
            .pb(10.0)
            .gap(6.0)
            .transition(Transition::opacity())
            .transition_motion(theme::SPRING_ANIM, theme::LEAVE);
        for (i, todo) in s.todos.iter().enumerate() {
            body = body.child(
                row()
                    .key(format!("todo-{i}"))
                    .w_full()
                    .gap(9.0)
                    .center_y()
                    .child(icon("box", if todo.done { icons::CHECK } else { icons::CIRCLE }, 13.0, if todo.done { t.ok } else { t.muted }))
                    .child(text(todo.text.as_str()).font(theme::small()).color(if todo.done { t.muted } else { t.text }).truncate()),
            );
        }
        card = card.child(body);
    }
    card
}

/// One queued prompt: a clock mark, the text, and (on hover) send-now and remove. The matched key is the
/// one its bubble takes in the transcript, so the prompt that starts flies out of this row.
fn queue_row(s: &State, i: usize, id: &str, body: &str) -> El {
    let t = &s.theme;
    let (send_id, drop_id) = (id.to_string(), id.to_string());
    row()
        .key(format!("queued-{id}"))
        .matched(format!("prompt-{id}"))
        .matched_motion(theme::SPRING_ANIM)
        .w_full()
        .h(36.0)
        .px(12.0)
        .gap(10.0)
        .center_y()
        .hover(t.hover())
        .child(icon("lead", icons::CLOCK, 14.0, t.muted))
        .child(text(format!("{}", i + 1)).font(theme::label()).color(t.faint()))
        .child(text(body).font(theme::small()).color(t.text).truncate().grow(1.0))
        .child(small_icon(format!("send-{id}"), icons::ARROW_UP, "Send now", t, move |st: &mut State| st.promote_queued(&send_id)))
        .child(small_icon(format!("drop-{id}"), icons::X, "Remove from the queue", t, move |st: &mut State| st.drop_queued(&drop_id)))
}

fn small_icon(key: String, path: Glyph, label: &str, t: &Theme, on_press: impl Fn(&mut State) + 'static) -> El {
    el()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .size(26.0, 26.0)
        .radius(7.0)
        .hover(t.active())
        .center()
        .on_press(on_press)
        .child(icon("glyph", path, 14.0, t.muted))
}

// -------------------------------------------------------------------- composer

fn composer(s: &State, layer: &mut Vec<El>) -> El {
    let t = &s.theme;
    let sigma = s.blur_sigma();
    // The solid tier is opaque when there is no blur, so text never shows through it.
    let glass = if sigma > 0.0 { t.dock().alpha(0.92) } else { t.dock() };

    let field = TextInput::new(&s.draft)
        .label("Message")
        .plain()
        .width(None)
        .placeholder(if s.working { "Working · Steer the agent, or queue a follow-up…" } else { "Message the agent…" })
        .on_edit(|s: &mut State| &mut s.draft)
        .on_submit(|s: &mut State, tx: &mut rune::Tx| ui::send(s, tx))
        .build(&s.kit)
        .key("composer-input");

    let mut bar = row().key("composer-bar").w_full().h(40.0).gap(2.0).center_y();
    // Beside a work pane the chat can be a narrow column: the second attach buttons, the stash and the context
    // figure give way first (the web's container query does the same), the chips and Send never do.
    let compact = ui::chat_width() < 700.0;
    bar = bar.child(ui::icon_button("attach", icons::IMAGE, "Attach images", t.muted, t));
    if !compact {
        bar = bar
            .child(ui::icon_button("screen", icons::SCREEN, "Attach a screenshot", t.muted, t))
            .child(ui::icon_button("stash", icons::DOWNLOAD, "Stash this draft", t.muted, t));
    }
    bar = bar.child(el().w(8.0)).child(chip_group(s)).child(el().w(6.0)).child(permission_pill(s, compact)).child(el().grow(1.0));
    if !compact {
        bar = bar.child(context_figure(s));
    }
    if s.working {
        bar = bar
            .child(el().w(10.0))
            .child(segment(t, "steer", "Steer"))
            .child(segment(t, "followup", "Follow-up"))
            .child(el().w(8.0));
    } else {
        bar = bar.child(el().w(10.0));
    }
    bar = bar.child(send_button(s));

    let mut actions = row().key("composer-actions").gap(6.0).center_y();
    if s.ripple.is_some() {
        actions = actions.child(ui::ripple_dot(s));
    }
    layer.push(actions);
    let menu_anchor = crate::menus_ui::menus(s, layer);

    col()
        .key("composer-card")
        .w_full()
        .max_w(CHAT_COL)
        .gap(8.0)
        .px(16.0)
        .pt(14.0)
        .pb(10.0)
        .radius(24.0)
        .fill(glass)
        .backdrop_blur(sigma)
        .border(1.0, t.hairline())
        .shadow(10.0, 30.0, t.bg.alpha(0.5))
        .child(field)
        .child(bar)
        .child(menu_anchor)
}

/// The agent, model and effort as one group (`.chip-group`): a shared face, the model in the quiet ink
/// and the effort in the firm one, each with its own chevron.
fn chip_group(s: &State) -> El {
    let t = &s.theme;
    let seg = |key: &str, label: &str, value: &str, ink: Color, open: bool, lead: Option<Glyph>| {
        let mut r = row()
            .key(key.to_string())
            .role("button")
            .label(label.to_string())
            .focusable(true)
            .expanded(open)
            .h(36.0)
            .px(9.0)
            .gap(6.0)
            .center_y()
            .hover(t.active());
        if let Some(path) = lead {
            r = r.child(icon("lead", path, 14.0, t.accent));
        }
        r.child(text(value.to_string()).font(theme::body_medium_13()).color(ink))
            .child(icon("chev", icons::CHEVRON_DOWN, 12.0, t.muted))
    };
    row()
        .key("chip-group")
        .h(36.0)
        .radius(10.0)
        .clip_rounded(10.0)
        .fill(t.hover())
        .child(seg("agent-chip", "Agent for this chat", "awui", t.text, false, Some(icons::SPARK)).on_press(|_: &mut State| {}))
        .child(seg("model-chip", "Model", s.model.as_str(), t.muted, s.menu_open, None).on_press(|s: &mut State| s.pop(0)))
        .child(seg("effort-chip", "Effort", s.effort_label().as_str(), t.text, s.effort_open, None).on_press(|s: &mut State| s.pop(1)))
}

fn permission_pill(s: &State, compact: bool) -> El {
    let t = &s.theme;
    row()
        .key("permission-chip")
        .role("button")
        .label("Permission mode")
        .expanded(s.perm_open)
        .on_press(|s: &mut State| s.pop(2))
        .focusable(true)
        .h(36.0)
        .px(10.0)
        .gap(7.0)
        .radius(10.0)
        .center_y()
        .fill(t.hover())
        .hover(t.active())
        .child(icon("shield", icons::SHIELD, 14.0, t.ok))
        .child(if compact { el() } else { text(s.permission.clone()).font(theme::body_medium_13()).color(t.text) })
        .child(icon("chev", icons::CHEVRON_DOWN, 12.0, t.muted))
}

/// Steer / Follow-up: the two ways to speak while a run is going, outlined and joined.
fn segment(t: &Theme, key: &str, label: &str) -> El {
    row()
        .key(format!("seg-{key}"))
        .role("button")
        .label(label.to_string())
        .focusable(true)
        .h(32.0)
        .px(12.0)
        .radius(8.0)
        .center_y()
        .border(1.0, t.hairline_strong())
        .hover(t.hover())
        .child(text(label.to_string()).font(theme::label()).color(t.text_2))
}

/// The context figure: a small ring that fills, and its share beside it.
fn context_figure(s: &State) -> El {
    let t = &s.theme;
    let share = s.context.clamp(0.0, 1.0);
    let (c, r) = (9.0f32, 6.5f32);
    let a = share * std::f32::consts::TAU;
    let (sx, sy) = (c + r * (a - std::f32::consts::FRAC_PI_2).cos(), c + r * (a - std::f32::consts::FRAC_PI_2).sin());
    let large = if share > 0.5 { 1 } else { 0 };
    let track = Path::from_svg(&format!("M{c} {}a{r} {r} 0 1 1 0 {}a{r} {r} 0 1 1 0 -{}Z", c - r, 2.0 * r, 2.0 * r));
    let arc = Path::from_svg(&format!("M{c} {}A{r} {r} 0 {large} 1 {sx:.2} {sy:.2}", c - r));
    row()
        .key("context-figure")
        .gap(7.0)
        .center_y()
        .child(
            el()
                .size(18.0, 18.0)
                .child(el().shape(Shape::new().stroke_path(&track, 2.5, LineCap::Round, t.surface_2)))
                .child(el().shape(Shape::new().stroke_path(&arc, 2.5, LineCap::Round, t.info))),
        )
        .child(text(format!("{:.0}%", share * 100.0)).font(theme::label()).color(t.muted))
}

/// Send, or Stop while a run is going: a 40 px round button, the accent with an up arrow, or the danger
/// ring with a square. It springs on press and leaves an ink ripple from the press point.
fn send_button(s: &State) -> El {
    let t = &s.theme;
    let btn = el()
        .key("composer-send")
        .role("button")
        .label(if s.working { "Stop" } else { "Send" })
        .focusable(true)
        .size(40.0, 40.0)
        .radius(20.0)
        .motion(theme::PRESS)
        .press_scale(0.94)
        .on_drag(|s: &mut State, d: &mut Drag, _: &mut rune::Tx| {
            if d.phase == Phase::Down {
                s.ripple = Some(Ripple { x: d.x, y: d.y, at: s.now });
            }
        })
        .center();
    if s.working {
        btn.fill(t.danger.alpha(0.16))
            .border(1.0, t.danger.alpha(0.6))
            .on_press(|st: &mut State| st.stop_run())
            .child(icon("stop", icons::STOP, 16.0, t.danger))
    } else {
        btn.fill(t.accent)
            .on_press_tx(|s: &mut State, tx: &mut rune::Tx| ui::send(s, tx))
            .child(icon("send-arrow", icons::ARROW_UP, 16.0, t.accent_fg))
    }
}
