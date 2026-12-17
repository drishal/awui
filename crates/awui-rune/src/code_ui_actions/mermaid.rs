//! Safe native Mermaid diagrams for a chat answer.
//!
//! `rune_kit::mermaid` parses and lays out the supported diagram types (flowcharts, sequence,
//! state, class, pie and the rest) as Rune shapes and text. This panel keeps its bounded source
//! guard, Mermaid header, Source toggle, Copy action, the web's quiet settled failure note and
//! bounded zoom on wide diagrams. A bounded source the renderer rejects falls back to the plain
//! source. The renderer reads text only: labels stay literal, no markup executes, and no request
//! is made.

use rune::{Anim, Color, El, col, el, row, text};
use rune_kit::mermaid::{Drawing, MermaidError, try_drawing};

use crate::State;
use crate::theme::{self, Theme};

const MAX_BYTES: usize = 16 * 1024;
const MAX_LINES: usize = 200;
/// The native renderer's default item cap is 400; 80 keeps a runaway flow chart's layout bounded
/// like the old subset's 40 nodes and 80 edges.
const MAX_ITEMS: usize = 80;
const PAD_X: f32 = 14.0;
const PAD_Y: f32 = 12.0;
/// The furthest a diagram may grow beyond its fitted frame (`mermaid.ts`'s `MERMAID_MAX_ZOOM`).
const MAX_ZOOM: f32 = 4.0;
/// One zoom button click, matching the web's `1.5625` step.
const ZOOM_STEP: f32 = 1.5625;
/// The source error is one short sentence, as `mermaid.ts`'s `NOTE_LIMIT` is.
const NOTE_LIMIT: usize = 160;
/// A width far past any bounded diagram, so a second layout can measure its untouched width
/// without the narrow-column turn or shrink.
const NATURAL_WIDTH: f32 = 1_000_000.0;

/// A source toggle's state is kept in the chat's in-memory open set under this prefix.
pub(super) fn source_key(id: &str) -> String { format!("mermaid-source-{id}") }

enum DrawFailure {
    TooLarge,
    TooManyLines,
    Render(MermaidError),
}

impl DrawFailure {
    fn note(&self) -> String {
        let detail = match self {
            Self::TooLarge => "The diagram source is too large to draw.".to_string(),
            Self::TooManyLines => "The diagram source has too many lines to draw.".to_string(),
            Self::Render(error) => first_line(&error.to_string()),
        };
        format!("Couldn't draw this diagram as Mermaid. {detail}")
    }
}

/// The renderer's message as one short sentence, as `mermaid.ts`'s `firstLine` does.
fn first_line(message: &str) -> String {
    let first = message
        .split('\n')
        .map(str::trim)
        .find(|row| !row.is_empty())
        .map(|row| row.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|row| !row.is_empty())
        .unwrap_or_else(|| "The diagram could not be drawn.".to_string());
    let capped = if first.chars().count() > NOTE_LIMIT {
        let mut cut: String = first.chars().take(NOTE_LIMIT - 1).collect();
        cut.push('…');
        cut
    } else {
        first
    };
    if matches!(capped.chars().last(), Some('.' | '!' | '?')) { capped } else { format!("{capped}.") }
}

fn diagram_id(s: &State, scope: &str, key: &str) -> String {
    format!("{}:{scope}:{key}", s.transcript_scope())
}

fn zoom_prefix(id: &str) -> String { format!("mermaid-zoom-{id}#") }

fn zoom_factor(s: &State, id: &str) -> f32 {
    let prefix = zoom_prefix(id);
    s.open
        .iter()
        .find_map(|entry| entry.strip_prefix(&prefix).and_then(|value| value.parse::<u32>().ok()))
        .map_or(1.0, |basis_points| basis_points as f32 / 10_000.0)
        .clamp(1.0, MAX_ZOOM)
}

fn set_zoom(s: &mut State, id: &str, factor: f32) {
    let prefix = zoom_prefix(id);
    s.open.retain(|entry| !entry.starts_with(&prefix));
    let basis_points = (factor.clamp(1.0, MAX_ZOOM) * 10_000.0).round() as u32;
    if basis_points > 10_010 {
        s.open.insert(format!("{prefix}{basis_points}"));
    }
    // Transcript rows are memoized by the ledger; the zoom changes a row's view without changing
    // the record, so repaint it the way appearance changes do.
    s.ledger.invalidate();
}

pub(super) fn panel(s: &State, key: String, lines: &[String], scope: &str, streaming: bool) -> El {
    let th = &s.theme;
    let code = lines.join("\n");
    let width = panel_width(s);
    let style = crate::appearance_ui::markdown_style(s)
        .diagram_max_width(width)
        .diagram_max_items(MAX_ITEMS);
    let id = diagram_id(s, scope, &key);
    let (drawn, failure) = match bounded_failure(&code) {
        Some(cause) => (None, Some(cause)),
        None => match try_drawing(&code, &style, width) {
            Ok(drawing) => (Some(drawing), None),
            Err(error) => (None, Some(DrawFailure::Render(error))),
        },
    };
    let renderable = drawn.is_some();
    // A streamed answer is half-written most of the time; the source stays up without an error
    // until the answer settles, as the web's `mermaidNote` waits for `final`.
    let note = failure.as_ref().filter(|_| !streaming).map(DrawFailure::note);
    let body_width = (width - PAD_X * 2.0).max(1.0);
    let wide = drawn.as_ref().is_some_and(|drawing| {
        drawing.size[0] > body_width + 0.5
            || try_drawing(&code, &style, NATURAL_WIDTH).is_ok_and(|natural| natural.size[0] > body_width + 0.5)
    });
    let zoom = zoom_factor(s, &id);
    let zoomed = zoom > 1.001;
    let zoom_available = renderable && (wide || zoomed);
    let show_source = renderable && s.open.contains(&source_key(&id));
    let mut actions = row().gap(2.0).center_y().min_w(0.0).shrink().flex_wrap().justify_end();
    if renderable {
        let toggle = source_key(&id);
        let help = if show_source { "Show the diagram" } else { "Show the mermaid source" };
        actions = actions.child(
            row().key("mermaid-source-toggle").role("button").label("Source").focusable(true).checked(show_source).help(help)
                .h(24.0).px(6.0).radius(6.0).center_y().hover(th.hover()).press_scale(theme::PILL_PRESS).press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
                .on_press(move |s: &mut State| {
                    if !s.open.remove(&toggle) { s.open.insert(toggle.clone()); }
                    // Transcript rows are memoized by the ledger; the toggle changes a row's view
                    // without changing the record, so repaint it the way appearance changes do.
                    s.ledger.invalidate();
                })
                .child(text("Source").key("mermaid-source-label").font(theme::mono_small()).color(if show_source { th.text } else { th.muted })),
        );
        if zoom_available {
            let out_id = id.clone();
            actions = actions.child(zoom_action(th, format!("mermaid-zoom-out-{key}"), "Zoom diagram out", "Zoom out", zoomed, move |s: &mut State| {
                let current = zoom_factor(s, &out_id);
                set_zoom(s, &out_id, current / ZOOM_STEP);
            }));
            let in_id = id.clone();
            let at_max = zoom >= MAX_ZOOM * 0.999;
            actions = actions.child(zoom_action(th, format!("mermaid-zoom-in-{key}"), "Zoom diagram in", "Zoom in", !at_max, move |s: &mut State| {
                let current = zoom_factor(s, &in_id);
                if current < MAX_ZOOM * 0.999 {
                    set_zoom(s, &in_id, (current * ZOOM_STEP).min(MAX_ZOOM));
                }
            }));
            if zoomed {
                let reset_id = id.clone();
                actions = actions.child(zoom_action(th, format!("mermaid-zoom-reset-{key}"), "Reset diagram zoom", "Reset", true, move |s: &mut State| {
                    set_zoom(s, &reset_id, 1.0);
                }));
            }
        }
    }
    actions = actions.child(super::copy_named(s, format!("code-copy-{key}"), "Copy mermaid source", "Copied", &code));
    let head = row().key("code-head").w_full().min_h(30.0).py(1.0).pl(14.0).pr(12.0).gap(7.0).center_y()
        .child(text("Mermaid").font(theme::mono_small()).color(th.muted))
        .child(el().grow(1.0))
        .child(actions);
    let body = if let Some(drawing) = drawn.filter(|_| !show_source) {
        diagram_body(&key, drawing, zoom)
    } else {
        source_body(s, &key, lines, th)
    };
    let note_key = format!("mermaid-note-{key}");
    let mut card = col()
        .key(key)
        .w_full()
        .radius(10.0)
        .clip_rounded(10.0)
        .fill(th.code_bg())
        .border(1.0, th.hairline())
        .child(head)
        .child(crate::ui::hairline(th))
        .child(body);
    if let Some(note) = note {
        card = card.child(
            text(note.clone())
                .key(note_key)
                .role("status")
                .label(note)
                .font(theme::small())
                .color(th.muted)
                .wrap()
                .px(14.0)
                .pb(10.0),
        );
    }
    card
}

fn bounded_failure(code: &str) -> Option<DrawFailure> {
    if code.len() > MAX_BYTES {
        Some(DrawFailure::TooLarge)
    } else if code.lines().count() > MAX_LINES {
        Some(DrawFailure::TooManyLines)
    } else {
        None
    }
}

fn zoom_action(th: &Theme, key: String, label: &str, words: &str, enabled: bool, act: impl Fn(&mut State) + 'static) -> El {
    let button = row().key(key).role("button").label(label.to_string()).focusable(enabled).disabled(!enabled)
        .help(label.to_string()).h(24.0).px(6.0).radius(6.0).center_y()
        .hover(if enabled { th.hover() } else { Color::TRANSPARENT })
        .opacity(if enabled { 1.0 } else { 0.45 })
        .press_scale(if enabled { theme::PILL_PRESS } else { 1.0 })
        .press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
        .child(text(words.to_string()).font(theme::mono_small()).color(th.muted));
    if enabled { button.on_press(act) } else { button }
}

/// The panel's own width: the transcript column less the chat's side margins, the width the
/// native renderer fits its card into (its internal card padding leaves the drawing inside the
/// body's own padding).
fn panel_width(s: &State) -> f32 {
    let transcript = rune::memo::layout_with("transcript", |r| r[2])
        .filter(|w| w.is_finite() && *w > 0.0)
        .unwrap_or_else(|| {
            let win = crate::ui::window_width();
            let side = if crate::ui::sidebar_shown(s) { crate::ui::SIDEBAR_W } else { 0.0 };
            (win - side).max(120.0).min(crate::ui::chat_col(s))
        });
    (transcript - 40.0).max(120.0)
}

fn source_body(s: &State, key: &str, lines: &[String], th: &Theme) -> El {
    let font = crate::appearance_ui::scale_text(theme::mono(), s.appearance.text_scale);
    let line_h = font.line_height;
    let mut source = col().key(format!("mermaid-source-{key}")).px(14.0).py(12.0);
    for (n, line) in lines.iter().enumerate() {
        source = source.child(text(line.as_str()).key(format!("code-line-{n}")).font(font).color(th.text).nowrap().min_h(line_h));
    }
    el().key(format!("code-scroll-{key}")).w_full().min_w(0.0).scroll_x().child(source)
}

fn diagram_body(key: &str, drawing: Drawing, zoom: f32) -> El {
    let width = drawing.size[0] * zoom;
    let height = drawing.size[1] * zoom;
    let canvas = el().key(format!("mermaid-diagram-{key}")).w(width).h(height);
    let canvas = if zoom > 1.001 {
        canvas.child(
            el().w(drawing.size[0]).h(drawing.size[1]).origin(0.0, 0.0)
                .scale(zoom).scale_motion(Anim::INSTANT)
                .child(drawing.el),
        )
    } else {
        canvas.child(drawing.el)
    };
    el().key(format!("code-scroll-{key}")).w_full().min_w(0.0).scroll_x().child(
        row().key(format!("mermaid-body-{key}")).w_full().justify_center().px(PAD_X).py(PAD_Y).child(canvas),
    )
}
