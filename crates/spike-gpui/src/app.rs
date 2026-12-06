// Root view: three-column skeleton, FPS overlay, key handling, bench/shot exits.
use std::time::{Duration, Instant};

use gpui_kit::{
    App, Context, Div, FocusHandle, InteractiveElement, IntoElement, KeyBinding, ParentElement,
    Render, Stateful, Styled, Window, div, hsla, px,
};

use crate::flags::Flags;
use crate::shot;
use crate::stats::{FrameStats, FrameSummary};
use crate::theme;

gpui_kit::actions!(spike, [ToggleOverlay, ToggleReducedMotion, ToggleStream]);

pub struct Demo {
    flags: Flags,
    overlay: bool,
    reduced_motion: bool,
    stream_paused: bool,
    stats: FrameStats,
    start: Instant,
    shot_done: bool,
    bench_done: bool,
    focus_a: FocusHandle,
    focus_b: FocusHandle,
    focus_c: FocusHandle,
    focus_d: FocusHandle,
}

impl Demo {
    pub fn new(flags: Flags, cx: &mut Context<Self>) -> Self {
        Demo {
            reduced_motion: flags.reduced_motion,
            overlay: true,
            stream_paused: flags.no_stream,
            stats: FrameStats::new(),
            start: Instant::now(),
            shot_done: false,
            bench_done: false,
            focus_a: cx.focus_handle(),
            focus_b: cx.focus_handle(),
            focus_c: cx.focus_handle(),
            focus_d: cx.focus_handle(),
            flags,
        }
    }

    fn frame_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        let refresh = window.refresh_interval(cx);
        self.stats.push(now, refresh);
        if let Some(bench_s) = self.flags.bench {
            window.request_animation_frame();
            if !self.bench_done && self.stats.elapsed_s() >= bench_s {
                self.bench_done = true;
                print_bench(&self.stats.summary(), refresh);
                cx.quit();
            }
            return;
        }
        if self.overlay {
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

    fn overlay_box(&self, window: &mut Window, cx: &mut App) -> Div {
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

    fn pane(&self, id: &'static str, handle: &FocusHandle, label: &str, w: f32) -> Stateful<Div> {
        div()
            .id(id)
            .track_focus(handle)
            .tab_index(0)
            .w(px(w))
            .h_full()
            .p(px(8.))
            .bg(theme::SURFACE)
            .border_1()
            .border_color(theme::BORDER)
            .focus(|s| s.border_color(theme::ACCENT))
            .font_family("Inter")
            .text_size(px(12.))
            .text_color(theme::TEXT_2)
            .child(label.to_string())
    }

    pub fn toggle_overlay(&mut self, cx: &mut Context<Self>) {
        self.overlay = !self.overlay;
        cx.notify();
    }

    pub fn toggle_reduced(&mut self, cx: &mut Context<Self>) {
        self.reduced_motion = !self.reduced_motion;
        cx.notify();
    }

    pub fn toggle_stream(&mut self, cx: &mut Context<Self>) {
        self.stream_paused = !self.stream_paused;
        cx.notify();
    }
}

impl Render for Demo {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.frame_tick(window, cx);
        self.frame_tick(window, cx);
        let mut root = div()
            .size_full()
            .bg(theme::BG)
            .text_color(theme::TEXT)
            .font_family("Inter")
            .flex()
            .flex_row();
        root = root.child(self.pane("inbox", &self.focus_a, "inbox · 300 rows (step 3)", 300.));
        let center = div()
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("transcript")
                    .track_focus(&self.focus_b)
                    .tab_index(0)
                    .flex_1()
                    .p(px(8.))
                    .bg(theme::BG)
                    .focus(|s| s.border_color(theme::ACCENT))
                    .border_1()
                    .border_color(theme::BG)
                    .font_family("Inter")
                    .text_size(px(13.))
                    .text_color(theme::TEXT_2)
                    .child("transcript (step 3)".to_string()),
            )
            .child(
                div()
                    .id("composer")
                    .track_focus(&self.focus_c)
                    .tab_index(0)
                    .h(px(64.))
                    .m(px(8.))
                    .p(px(8.))
                    .rounded(px(8.))
                    .bg(theme::SURFACE_2)
                    .border_1()
                    .border_color(theme::BORDER)
                    .focus(|s| s.border_color(theme::ACCENT))
                    .font_family("Inter")
                    .text_size(px(13.))
                    .text_color(theme::MUTED)
                    .child("composer (step 3)".to_string()),
            );
        root = root.child(center);
        root = root.child(self.pane("side", &self.focus_d, "cards (step 4)", 340.));
        if self.overlay {
            root = root.child(self.overlay_box(window, cx));
        }
        root
    }
}

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("f12", ToggleOverlay, None),
        KeyBinding::new("ctrl-shift-f", ToggleOverlay, None),
        KeyBinding::new("f11", ToggleReducedMotion, None),
        KeyBinding::new("f10", ToggleStream, None),
    ]);
}

fn print_bench(s: &FrameSummary, refresh: Option<Duration>) {
    let hz = refresh.map(|d| 1.0 / d.as_secs_f64()).unwrap_or(0.0);
    println!(
        "{{\"fps_avg\":{:.1},\"frame_p50_ms\":{:.3},\"frame_p95_ms\":{:.3},\"frame_p99_ms\":{:.3},\"frame_max_ms\":{:.3},\"missed\":{},\"frames\":{},\"refresh_hz\":{:.1},\"note\":\"software rendering on headless box; not representative of a real GPU\"}}",
        s.fps, s.p50_ms, s.p95_ms, s.p99_ms, s.max_ms, s.missed, s.frames, hz
    );
}
