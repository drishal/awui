// spike-gpui: Phase 0 demo screen (GPUI + gpui-component via gpui-kit).
// Step 1: empty window. Later steps add layout, streaming, motion.

use gpui_kit::{
    AppContext, Bounds, Context, Render, Styled, Window, WindowBounds, WindowOptions, div, point,
    px, size,
};

struct Demo;

impl Render for Demo {
    fn render(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        div().size_full()
    }
}

fn main() {
    gpui_kit::application().run(|cx| {
        gpui_kit::init(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(0.), px(0.)),
                size(px(1280.), px(800.)),
            ))),
            titlebar: Some(gpui_kit::TitlebarOptions {
                title: Some("awui spike (gpui)".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| Demo))
            .expect("failed to open window");
    });
}
