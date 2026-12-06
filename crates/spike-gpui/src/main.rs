// spike-gpui: Phase 0 demo screen (GPUI + gpui-component via gpui-kit).
mod app;
mod cards;
mod effort;
mod feed;
mod flags;
mod md;
mod fx;
mod motion;
mod shot;
mod stats;
mod theme;

use gpui_kit::{
    AppContext, Bounds, SharedString, WindowBounds, WindowOptions, component::Theme,
    component::ThemeMode, point, px, size,
};

use app::{ClosePopup, Demo, ToggleOverlay, ToggleReducedMotion, ToggleStream, bind_keys};
use flags::Flags;

// Same files both spikes bundle (OFL: Inter by Rasmus Andersson,
// JetBrains Mono by JetBrains). Path is relative to this file.
const FONT_SANS: &[u8] = include_bytes!(
    "../../../../../plans/rust-port/spikes/fonts/Inter-VariableFont_opsz,wght.ttf"
);
const FONT_SANS_ITALIC: &[u8] = include_bytes!(
    "../../../../../plans/rust-port/spikes/fonts/Inter-Italic-VariableFont_opsz,wght.ttf"
);
const FONT_MONO: &[u8] = include_bytes!(
    "../../../../../plans/rust-port/spikes/fonts/JetBrainsMono-VariableFont_wght.ttf"
);
const FONT_MONO_ITALIC: &[u8] =
    include_bytes!("../../../../../plans/rust-port/spikes/fonts/JetBrainsMono-Italic-VariableFont_wght.ttf");

fn main() {
    let flags = match Flags::parse(std::env::args()) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("{e}");
            eprintln!("usage: spike-gpui [--bench <s>] [--shot <file> [--shot-after <ms>]] [--reduced-motion] [--no-stream]");
            std::process::exit(2);
        }
    };
    if flags.bench.is_some() && flags.shot.is_some() {
        eprintln!("use --bench or --shot, not both");
        std::process::exit(2);
    }

    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        // Bundle the demo fonts so text compares only renderers, not font files.
        cx.text_system()
            .add_fonts(vec![
                FONT_SANS.to_vec().into(),
                FONT_SANS_ITALIC.to_vec().into(),
                FONT_MONO.to_vec().into(),
                FONT_MONO_ITALIC.to_vec().into(),
            ])
            .expect("bundle demo fonts");
        bind_keys(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(0.), px(0.)),
                size(px(1280.), px(800.)),
            ))),
            titlebar: Some(gpui_kit::TitlebarOptions {
                title: Some(SharedString::from("awui spike (gpui)")),
                ..Default::default()
            }),
            ..Default::default()
        };
        let flags_for_view = flags.clone();
        let (_, view) = gpui_kit::open_window(options, cx, |window, cx| {
            let input = cx.new(|cx| {
                gpui_kit::component::input::InputState::new(window, cx)
                    .placeholder("Message the agent…")
            });
            cx.new(|cx| Demo::new(flags_for_view, input, cx))
        })
        .expect("failed to open window");
        let overlay = view.clone();
        cx.on_action(move |_: &ToggleOverlay, cx| {
            overlay.update(cx, |v, cx| v.toggle_overlay(cx));
        });
        let reduced = view.clone();
        cx.on_action(move |_: &ToggleReducedMotion, cx| {
            reduced.update(cx, |v, cx| v.toggle_reduced(cx));
        });
        let stream = view.clone();
        cx.on_action(move |_: &ToggleStream, cx| {
            stream.update(cx, |v, cx| v.toggle_stream(cx));
        });
        let popup = view.clone();
        cx.on_action(move |_: &ClosePopup, cx| {
            popup.update(cx, |v, cx| v.close_popup(cx));
        });
    });
}
