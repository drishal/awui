//! Compile and offscreen-render opencode-rune's code and diff viewers without changing awui-rune.
use opencode_code_view::{CodeDocState, CodeViewer, DiffDocState, DiffViewer};
use opencode_ui::palette::pal;
use rune::{App, AppSpec, Cx, col, el, row, text};
use rune_kit::diff::{DiffMode, FileDiff};

const OLD: &str = r#"import { createServer } from "node:http";

const port = 3000;
server.listen(port);

export {};
"#;

const NEW: &str = r#"import { createServer } from "node:http";

const port = Number(process.env.PORT ?? 3000);
const host = process.env.HOST ?? "127.0.0.1";
server.listen(port, host);

export {};
"#;

const HIGHLIGHTED: &str = r#"import { createServer } from "node:http";

const port = Number(process.env.PORT ?? 3000);
const host = process.env.HOST ?? "127.0.0.1";
server.listen(port, host);

export function health() {
  return { ok: true };
}
"#;

struct State {
    diff: DiffDocState,
    code: CodeDocState,
}

impl State {
    fn new() -> Self {
        // awui-rune/src/fixture.rs's server_diff(), reconstructed as old and new text.
        // rune-kit's existing converter keeps word-level changes and expansion context.
        let mut diff = DiffDocState::new(vec![FileDiff::from_texts_with_context("src/server.ts", OLD, NEW, 1)]);
        diff.set_mode(DiffMode::Split);
        diff.set_wrap(false);
        Self { diff, code: CodeDocState::new("src/server.ts", HIGHLIGHTED) }
    }
}

fn view(s: &State, _cx: &mut Cx<State>) -> rune::El {
    let p = pal(true);
    col()
        .fill(p.bg_base)
        .child(text("opencode-code-view · awui showcase edit").color(p.text).px(12.0).py(12.0))
        .child(
            row()
                .grow(1.0)
                .min_h(0.0)
                .child(el().grow(1.0).min_w(0.0).child(DiffViewer::new("showcase-diff", |s: &State| &s.diff, |s: &mut State| &mut s.diff).build(s, p)))
                .child(el().w(1.0).fill(p.border_muted))
                .child(el().grow(1.0).min_w(0.0).child(CodeViewer::new("highlighted-file", |s: &State| &s.code, |s: &mut State| &mut s.code).build(s, p))),
        )
}

fn main() {
    App::new(AppSpec::new("OpenCode code-view reuse spike", (1280.0, 600.0), State::new, view)).run();
}
