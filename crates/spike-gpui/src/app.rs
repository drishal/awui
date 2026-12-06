// Root view: inbox, streaming transcript, composer; FPS overlay, keys, bench/shot.
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::{
    App, AppContext, Context, Div, Entity, FocusHandle, InteractiveElement, IntoElement,
    KeyBinding, ParentElement, Render, Stateful, StatefulInteractiveElement, Styled, WeakEntity,
    Window, div, hsla, px, uniform_list,
};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::message_scroller::{MessageScroller, MessageScrollerState};

use crate::cards::Cards;
use crate::feed::{self, MAX_MESSAGES, RowState, Step, TICK};
use crate::flags::Flags;
use crate::fx::Fx;
use crate::md;
use crate::shot;
use crate::stats::{FrameStats, FrameSummary};
use crate::theme;

gpui_kit::actions!(spike, [ToggleOverlay, ToggleReducedMotion, ToggleStream, ClosePopup]);

pub struct ChatMsg {
    pub source: String,
}

pub struct Demo {
    flags: Flags,
    overlay: bool,
    pub reduced_motion: bool,
    stream_paused: bool,
    stats: FrameStats,
    start: Instant,
    shot_done: bool,
    bench_done: bool,
    inbox: Rc<Vec<feed::InboxRow>>,
    inbox_state: Entity<MessageScrollerState>,
    messages: Vec<ChatMsg>,
    /// The streaming clock: which script, and how far into it.
    feed: feed::Feed,
    /// True while a frame would differ from the last one; frames are only requested then.
    animating: bool,
    /// `--no-stream`: no synthetic stream and no periodic loops, so an idle measurement is idle.
    idle: bool,
    scroller: Entity<MessageScrollerState>,
    input: Entity<InputState>,
    focus_inbox: FocusHandle,
    focus_side: FocusHandle,
    pub cards: Cards,
    pub fx: Fx,
    script_fired: bool,
    last_tick: Instant,
}

impl Demo {
    pub fn new(
        flags: Flags,
        input: Entity<InputState>,
        cx: &mut Context<Self>,
    ) -> Self {
        let scroller = cx.new(|cx| MessageScrollerState::new(1, cx));
        let inbox_state = cx.new(|cx| MessageScrollerState::new(300, cx));
        inbox_state.update(cx, |s, cx| {
            s.scroll_to_item(0, cx);
        });
        cx.set_reduce_motion(flags.reduced_motion);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if this.update(cx, |v, cx| v.tick(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        Demo {
            reduced_motion: flags.reduced_motion,
            stream_paused: flags.no_stream,
            overlay: true,
            stats: FrameStats::new(),
            start: Instant::now(),
            shot_done: false,
            bench_done: false,
            inbox: Rc::new(feed::inbox_rows()),
            inbox_state,
            messages: vec![ChatMsg {
                source: String::new(),
            }],
            feed: feed::Feed::new(),
            animating: true,
            idle: flags.no_stream,
            scroller,
            input,
            focus_inbox: cx.focus_handle(),
            focus_side: cx.focus_handle(),
            cards: Cards::new(cx),
            fx: Fx::new(cx),
            script_fired: false,
            last_tick: Instant::now(),
            flags,
        }
    }

    /// One synthetic tick: append characters, roll messages, cap the list.
    fn tick(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f32().clamp(0.0, 0.1);
        self.last_tick = now;
        let mut changed = self.cards.tick(dt, self.reduced_motion, self.idle);
        changed |= self.fx.tick(dt, self.reduced_motion);
        if !self.script_fired {
            if let Some(script) = self.flags.script.clone() {
                if now.duration_since(self.start).as_secs_f32() >= 1.0 {
                    self.script_fired = true;
                    match script.as_str() {
                        "flight" => self.fx.start_flight(self.reduced_motion),
                        "collapse" => self.cards.card_open = false,
                        "drag" => {
                            self.cards.effort_drag = true;
                            let from = Some(self.cards.effort_level);
                            self.cards
                                .effort_target(4, from, self.reduced_motion);
                        }
                        _ => {}
                    }
                }
            }
        }
        if self.fx.take_flight_done() {
            changed = true;
            self.messages.push(ChatMsg {
                source: "The **queued prompt** landed as a message.".to_string(),
            });
            let overflow = self.messages.len().saturating_sub(MAX_MESSAGES);
            if overflow > 0 {
                self.messages.drain(..overflow);
            }
            let n = self.messages.len();
            self.scroller.update(cx, |s, cx| {
                s.reset(n, cx);
            });
        }
        if !self.stream_paused {
            match self.feed.step() {
                Step::Append(chunk) => {
                    if let Some(last) = self.messages.last_mut() {
                        last.source.push_str(&chunk);
                    }
                    changed = true;
                }
                // The script ended: its last characters land, then a NEW empty message is opened, so
                // two turns can never be written into one message's text.
                Step::Done(chunk) => {
                    if let Some(last) = self.messages.last_mut() {
                        last.source.push_str(&chunk);
                    }
                    self.messages.push(ChatMsg {
                        source: String::new(),
                    });
                    let overflow = self.messages.len().saturating_sub(MAX_MESSAGES);
                    if overflow > 0 {
                        self.messages.drain(..overflow);
                    }
                    let n = self.messages.len();
                    self.scroller.update(cx, |s, cx| {
                        s.reset(n, cx);
                    });
                    changed = true;
                }
            }
        }
        // A frame is asked for only while this is true: an idle demo draws no frames at all.
        self.animating = changed || !self.stream_paused || !self.idle;
        if changed {
            cx.notify();
        }
    }

    fn send_composer(&mut self, window: &mut Window, cx: &mut App) {
        let text = self
            .input
            .read_with(cx, |s, _| s.value().to_string());
        if text.is_empty() {
            return;
        }
        self.input.update(cx, |s, cx| {
            s.set_value("", window, cx);
        });
        self.messages.push(ChatMsg {
            source: format!("**You**\n\n{text}"),
        });
        let overflow = self.messages.len().saturating_sub(MAX_MESSAGES);
        if overflow > 0 {
            self.messages.drain(..overflow);
        }
        let n = self.messages.len();
        self.scroller.update(cx, |s, cx| {
            s.reset(n, cx);
        });
        cx.notify(self.scroller.entity_id());
    }

    fn frame_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        let refresh = window.refresh_interval(cx);
        self.stats.push(now, refresh);
        // A still screen asks for no frame, so the app idles at 0 fps instead of repainting at the
        // refresh rate. `--bench` and a pending `--shot` keep asking, since both measure frames.
        let wants_frames = self.animating || self.flags.bench.is_some() || (self.flags.shot.is_some() && !self.shot_done);
        if let Some(bench_s) = self.flags.bench {
            window.request_animation_frame();
            if !self.bench_done && self.stats.elapsed_s() >= bench_s {
                self.bench_done = true;
                print_bench(&self.stats.summary(), refresh);
                cx.quit();
            }
            return;
        }
        // The stream, the pulse, the cards and the overlay get fresh frames only while something moves.
        if wants_frames {
            window.request_animation_frame();
        }
        if let Some(path) = self.flags.shot.clone() {
            let after = Duration::from_millis(self.flags.shot_after_ms);
            if !self.shot_done && now.duration_since(self.start) >= after {
                self.shot_done = true;
                match shot::capture_window_png("awui spike (gpui)", &path) {
                    Ok((w, h)) => println!("shot: {path} {w}x{h}"),
                    Err(e) => {
                        eprintln!("shot failed: {e}");
                        std::process::exit(2);
                    }
                }
                cx.quit();
            }
        }
    }

    fn overlay_box(&mut self, window: &mut Window, cx: &mut App) -> Div {
        let s = self.stats.summary();
        let hz = window
            .refresh_interval(cx)
            .map(|d| 1.0 / d.as_secs_f64())
            .unwrap_or(0.0);
        let scale = window.scale_factor();
        let vp = window.viewport_size();
        let phys_w = (vp.width * scale).as_f32().round() as u32;
        let phys_h = (vp.height * scale).as_f32().round() as u32;
        let line = |t: &str| {
            div()
                .font_family("JetBrains Mono")
                .text_size(px(11.))
                .text_color(theme::TEXT_2)
                .child(t.to_string())
        };
        div()
            .absolute()
            .top(px(10.))
            .right(px(10.))
            .p(px(8.))
            .rounded(px(6.))
            .bg(hsla(0.0, 0.0, 0.0, 0.78))
            .border_1()
            .border_color(theme::BORDER)
            .font_family("JetBrains Mono")
            .text_size(px(11.))
            .child(line(&format!("fps {:>5.1}", s.fps)))
            .child(line(&format!(
                "frame p50 {:>5.2}ms p95 {:>5.2} max {:>5.2}",
                s.win_p50_ms, s.win_p95_ms, s.win_max_ms
            )))
            .child(line(&format!(
                "missed {}  refresh {:>5.1}Hz  scale {:.2}",
                s.missed, hz, scale
            )))
            .child(line(&format!(
                "win {:.0}x{:.0} phys {phys_w}x{phys_h}",
                vp.width.as_f32(),
                vp.height.as_f32()
            )))
            .child(line(&format!(
                "motion {}  stream {}",
                if self.reduced_motion { "off" } else { "on" },
                if self.stream_paused { "paused" } else { "live" },
            )))
    }


    fn inbox_panel(&self, now: Instant) -> Stateful<Div> {
        let inbox = self.inbox.clone();
        // 2.6 s shared working clock, awui's --dur-pulse.
        let phase = now.duration_since(self.start).as_secs_f32() % 2.6 / 2.6;
        let pulse = 1.0 - 0.45 * (std::f32::consts::PI * phase).sin().powi(2);
        let rows = inbox
            .iter()
            .map(|row| inbox_row(row, pulse))
            .collect::<Vec<_>>();
        let list = div().flex().flex_col().children(rows);
        div()
            .id("inbox")
            .track_focus(&self.focus_inbox)
            .tab_index(0)
            .w(px(300.))
            .h_full()
            .bg(theme::SURFACE)
            .border_r_1()
            .border_color(theme::BORDER)
            .focus(|s| s.border_color(theme::ACCENT))
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(10.))
                    .py(px(8.))
                    .font_family("Inter")
                    .text_size(px(11.))
                    .text_color(theme::MUTED)
                    .child(format!("Sessions · {}", self.inbox.len())),
            )
            .child(
                div()
                    .id("inbox-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .child(list),
            )
    }

    fn transcript(&self, weak: WeakEntity<Demo>) -> MessageScroller {
        MessageScroller::new("transcript", self.scroller.clone(), move |ix, window, cx| {
            let source = weak
                .update(cx, |v, _| v.messages.get(ix).map(|m| m.source.clone()))
                .ok()
                .flatten()
                .unwrap_or_default();
            div()
                .w_full()
                .px(px(10.))
                .py(px(6.))
                .child(md::render_message(&source, window, cx))
        })
    }

    fn composer(&self, submit: WeakEntity<Demo>) -> Stateful<Div> {
        // Solid glass fallback: the kit has no backdrop blur (step 4 tags it).
        // Enter propagates out of the single-line input, so the dock handles
        // submit here, where a window is available to clear the field.
        let submit_key = submit.clone();
        div()
            .id("composer")
            .on_key_down(move |event, window, cx| {
                if event.keystroke.key == "enter" {
                    submit_key
                        .update(cx, |v, cx| v.send_composer(window, cx))
                        .ok();
                }
            })
            .m(px(8.))
            .rounded(px(8.))
            .bg(theme::SURFACE_2)
            .border_1()
            .border_color(theme::BORDER)
            .p(px(8.))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().child(Input::new(&self.input)))
                    .child(self.fx.queue_pill(submit.clone()))
                    .child(
                        div()
                            .font_family("JetBrains Mono")
                            .text_size(px(10.))
                            .text_color(theme::MUTED)
                            .border_1()
                            .border_color(theme::BORDER)
                            .rounded(px(4.))
                            .px(px(6.))
                            .py(px(2.))
                            .child("no blur".to_string()),
                    ),
            )
    }

    fn side_panel(&self, weak: WeakEntity<Demo>) -> Stateful<gpui_kit::Div> {
        // The overlay floats over the right column; hold its strip clear
        // while it is visible so the tool card header stays readable.
        let mut panel = div()
            .id("side")
            .flex()
            .flex_col()
            .w(px(340.))
            .h_full()
            .overflow_y_scroll();
        if self.overlay {
            panel = panel.pt(px(112.));
        }
        panel
            .child(self.cards.render(weak.clone()))
            .child(self.fx.render_stack(weak.clone()))
            .child(
                div()
                    .p(px(8.))
                    .child(self.fx.popup_btn(weak)),
            )
    }

    pub fn toggle_overlay(&mut self, cx: &mut Context<Self>) {
        self.overlay = !self.overlay;
        cx.notify();
    }

    pub fn toggle_reduced(&mut self, cx: &mut Context<Self>) {
        self.reduced_motion = !self.reduced_motion;
        cx.set_reduce_motion(self.reduced_motion);
        cx.notify();
    }

    pub fn toggle_stream(&mut self, cx: &mut Context<Self>) {
        self.stream_paused = !self.stream_paused;
        cx.notify();
    }

    pub fn close_popup(&mut self, cx: &mut Context<Self>) {
        if self.fx.popup_open {
            self.fx.close_popup();
            cx.notify();
        }
    }
}

fn inbox_row(row: &feed::InboxRow, pulse: f32) -> Div {
    let dot = match row.state {
        RowState::Working => div()
            .w(px(8.))
            .h(px(8.))
            .rounded_full()
            .bg(theme::ACCENT)
            .opacity(pulse),
        RowState::Asking => div()
            .w(px(8.))
            .h(px(8.))
            .rounded_full()
            .bg(theme::WARN),
        RowState::Done => div()
            .w(px(8.))
            .h(px(8.))
            .rounded_full()
            .bg(theme::OK),
        RowState::Idle => div()
            .w(px(8.))
            .h(px(8.))
            .rounded_full()
            .bg(theme::BORDER),
    };
    div()
        .h(px(38.))
        .w_full()
        .px(px(8.))
        .py(px(3.))
        .flex()
        .flex_row()
        .gap(px(8.))
        .child(div().mt(px(4.)).child(dot))
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .overflow_hidden()
                .child(
                    div()
                        .font_family("Inter")
                        .text_size(px(12.))
                        .text_color(theme::TEXT)
                        .child(row.title.clone()),
                )
                .child(
                    div()
                        .font_family("Inter")
                        .text_size(px(10.))
                        .text_color(theme::MUTED)
                        .child(row.subtitle.clone()),
                ),
        )
        .child(
            div()
                .w(px(64.))
                .flex_shrink_0()
                .font_family("JetBrains Mono")
                .text_size(px(11.))
                .text_color(theme::MUTED)
                .text_right()
                .child(row.time.clone()),
        )
}

impl Render for Demo {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.frame_tick(window, cx);
        let now = Instant::now();
        let weak = cx.weak_entity();
        let mut root = div().size_full().bg(theme::BG).flex().flex_row();
        root = root.child(self.inbox_panel(now));
        let center = div()
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .child(Fx::anchor(self.fx.msg_bounds.clone()))
                    .child(div().flex_1().child(self.transcript(weak.clone()))),
            )
            .child(self.composer(weak.clone()));
        root = root.child(center);
        root = root.child(self.side_panel(weak.clone()));
        if self.overlay {
            root = root.child(self.overlay_box(window, cx));
        }
        root = root.child(self.fx.render_overlays(weak));
        root
    }
}

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("f12", ToggleOverlay, None),
        KeyBinding::new("ctrl-shift-f", ToggleOverlay, None),
        KeyBinding::new("f11", ToggleReducedMotion, None),
        KeyBinding::new("f10", ToggleStream, None),
        KeyBinding::new("escape", ClosePopup, None),
    ]);
}

fn print_bench(s: &FrameSummary, refresh: Option<Duration>) {
    let hz = refresh.map(|d| 1.0 / d.as_secs_f64()).unwrap_or(0.0);
    println!(
        "{{\"fps_avg\":{:.1},\"frame_p50_ms\":{:.3},\"frame_p95_ms\":{:.3},\"frame_p99_ms\":{:.3},\"frame_max_ms\":{:.3},\"missed\":{},\"frames\":{},\"refresh_hz\":{:.1},\"note\":\"software rendering on headless box; not representative of a real GPU\"}}",
        s.fps, s.p50_ms, s.p95_ms, s.p99_ms, s.max_ms, s.missed, s.frames, hz
    );
}
