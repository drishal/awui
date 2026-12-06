// Minimal markdown-ish renderer for the synthetic transcript.
// Covers exactly what the feed emits: headings, bullets, bold/italic/inline
// code, fenced rust blocks with keyword colours, diff +/- lines. Total on
// strange input: unknown lines render as plain text, byte ranges stay valid.
use std::ops::Range;

use gpui_kit::{
    AnyElement, App, FontStyle, FontWeight, HighlightStyle, Hsla, IntoElement, ParentElement,
    Styled, StyledText, TextStyle, Window, div, hsla, px,
};

use crate::theme;

fn hl(
    color: Option<Hsla>,
    weight: Option<FontWeight>,
    style: Option<FontStyle>,
    bg: Option<Hsla>,
) -> HighlightStyle {
    HighlightStyle {
        color,
        font_weight: weight,
        font_style: style,
        background_color: bg,
        underline: None,
        strikethrough: None,
        fade_out: None,
        ..Default::default()
    }
}


/// Split one prose line into (byte range, highlight, is_mono) triples.
fn inline_spans(line: &str) -> (String, Vec<(Range<usize>, HighlightStyle, bool)>) {
    let mut out = String::with_capacity(line.len());
    let mut spans: Vec<(Range<usize>, HighlightStyle, bool)> = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    macro_rules! flush {
        ($start:expr, $end:expr, $h:expr, $mono:expr) => {
            if $start < $end {
                let s = out.len();
                out.push_str(&line[$start..$end]);
                spans.push((s..out.len(), $h, $mono));
            }
        };
    }
    let mut plain_start = 0;
    let plain = || hl(None, None, None, None);
    while i < bytes.len() {
        let rest = &line[i..];
        if rest.starts_with("**") {
            if let Some(end) = rest[2..].find("**") {
                flush!(plain_start, i, plain(), false);
                let s = out.len();
                out.push_str(&rest[2..2 + end]);
                spans.push((s..out.len(), hl(None, Some(FontWeight::BOLD), None, None), false));
                i += 2 + end + 2;
                plain_start = i;
                continue;
            }
        } else if rest.starts_with('`') {
            if let Some(end) = rest[1..].find('`') {
                flush!(plain_start, i, plain(), false);
                let s = out.len();
                out.push_str(&rest[1..1 + end]);
                spans.push((
                    s..out.len(),
                    hl(None, None, None, Some(hsla(1.0, 1.0, 1.0, 0.08))),
                    true,
                ));
                i += 1 + end + 1;
                plain_start = i;
                continue;
            }
        } else if rest.starts_with('*') {
            if let Some(end) = rest[1..].find('*') {
                let body = &rest[1..1 + end];
                if !body.contains('*') && !body.is_empty() {
                    flush!(plain_start, i, plain(), false);
                    let s = out.len();
                    out.push_str(body);
                    spans.push((s..out.len(), hl(None, None, Some(FontStyle::Italic), None), false));
                    i += 1 + end + 1;
                    plain_start = i;
                    continue;
                }
            }
        }
        i += 1;
    }
    flush!(plain_start, line.len(), plain(), false);
    (out, spans)
}

const KEYWORDS: &[&str] = &[
    "fn", "let", "mut", "pub", "struct", "impl", "use", "return", "if", "else", "for", "in",
    "while", "match", "const", "self", "Self", "move", "ref", "where", "loop", "break", "true",
    "false",
];

/// Colour one Rust line: keywords, strings, line comments.
fn emit_word(spans: &mut Vec<(Range<usize>, HighlightStyle, bool)>, word: &str, at: usize) {
    if word.is_empty() {
        return;
    }
    let style = if KEYWORDS.contains(&word) {
        hl(
            Some(theme::ACCENT.into()),
            Some(FontWeight::BOLD),
            None,
            None,
        )
    } else {
        hl(None, None, None, None)
    };
    spans.push((at..at + word.len(), style, true));
}

fn rust_spans(line: &str) -> (String, Vec<(Range<usize>, HighlightStyle, bool)>) {
    let mut spans: Vec<(Range<usize>, HighlightStyle, bool)> = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut word = String::new();
    let mut word_start = 0;
    while i < bytes.len() {
        let rest = &line[i..];
        if rest.starts_with("//") {
            if !word.is_empty() {
                emit_word(&mut spans, &word, word_start);
                word.clear();
            }
            spans.push((
                i..line.len(),
                hl(Some(theme::MUTED.into()), None, Some(FontStyle::Italic), None),
                true,
            ));
            break;
        } else if rest.starts_with('"') {
            if !word.is_empty() {
                emit_word(&mut spans, &word, word_start);
                word.clear();
            }
            let mut end = 1;
            while end < rest.len() {
                if rest.as_bytes()[end] == b'"' && rest.as_bytes()[end - 1] != b'\\' {
                    end += 1;
                    break;
                }
                end += 1;
            }
            spans.push((
                i..i + end,
                hl(Some(theme::OK.into()), None, None, None),
                true,
            ));
            i += end;
            word_start = i;
        } else {
            let c = rest.chars().next().unwrap();
            if c.is_alphanumeric() || c == '_' {
                if word.is_empty() {
                    word_start = i;
                }
                word.push(c);
            } else if !word.is_empty() {
                emit_word(&mut spans, &word, word_start);
                word.clear();
                spans.push((i..i + c.len_utf8(), hl(None, None, None, None), true));
            } else {
                spans.push((i..i + c.len_utf8(), hl(None, None, None, None), true));
            }
            i += c.len_utf8();
        }
    }
    if !word.is_empty() {
        emit_word(&mut spans, &word, word_start);
    }
    (line.to_string(), spans)
}

fn styled_line(
    text: String,
    spans: Vec<(Range<usize>, HighlightStyle, bool)>,
    mut base: TextStyle,
    size_px: f32,
) -> StyledText {
    base.font_size = px(size_px).into();
    let style = base;
    let ranges: Vec<(Range<usize>, HighlightStyle)> = spans
        .iter()
        .map(|(r, h, _)| (r.clone(), *h))
        .collect();
    let mono: Vec<(Range<usize>, gpui_kit::SharedString)> = spans
        .iter()
        .filter(|(_, _, m)| *m)
        .map(|(r, _, _)| (r.clone(), "JetBrains Mono".into()))
        .collect();
    StyledText::new(text)
        .with_default_highlights(&style, ranges)
        .with_font_family_overrides(mono)
}

fn prose(text: &str, window: &mut Window, size_px: f32) -> StyledText {
    let (plain, spans) = inline_spans(text);
    styled_line(plain, spans, window.text_style(), size_px)
}

fn code_line(text: &str, window: &mut Window) -> StyledText {
    let (plain, spans) = rust_spans(text);
    styled_line(plain, spans, window.text_style(), 12.5)
}

fn block_bg(line: &str) -> Option<Hsla> {
    let t = line.trim_start();
    if let Some(first) = t.chars().next() {
        if first == '+' && !t.starts_with("+++") {
            return Some(hsla(0.33, 0.6, 0.45, 0.14));
        }
        if first == '-' && !t.starts_with("---") {
            return Some(hsla(0.0, 0.7, 0.55, 0.14));
        }
    }
    None
}

/// Render one full message source into a vertical stack of lines.
pub fn render_message(source: &str, window: &mut Window, _cx: &mut App) -> AnyElement {
    let mut col = div().flex().flex_col().w_full();
    let mut fence: Option<&str> = None;
    for raw in source.split('\n') {
        if raw.starts_with("```") {
            fence = if fence.is_none() {
                Some(raw.trim_start_matches('`'))
            } else {
                None
            };
            continue;
        }
        if let Some(lang) = fence {
            if lang == "diff" {
                let bg = block_bg(raw);
                let mut row = div()
                    .font_family("JetBrains Mono")
                    .text_size(px(12.5))
                    .px(px(6.))
                    .rounded(px(3.));
                if let Some(b) = bg {
                    row = row.bg(b);
                }
                let color = if raw.trim_start().starts_with('+') {
                    theme::OK
                } else if raw.trim_start().starts_with('-') {
                    theme::DANGER
                } else {
                    theme::TEXT_2
                };
                row = row.text_color(color).child(raw.to_string());
                col = col.child(row);
            } else {
                col = col
                    .child(div().px(px(6.)).child(code_line(raw, window)));
            }
            continue;
        }
        if let Some(h) = raw.strip_prefix("## ") {
            col = col.child(
                div()
                    .mt(px(6.))
                    .font_family("Inter")
                    .child(prose(h, window, 15.0)),
            );
        } else if let Some(h) = raw.strip_prefix("# ") {
            col = col.child(
                div()
                    .mt(px(6.))
                    .font_family("Inter")
                    .child(prose(h, window, 18.0)),
            );
        } else if let Some(b) = raw.strip_prefix("- ") {
            col = col.child(
                div()
                    .flex()
                    .flex_row()
                    .font_family("Inter")
                    .child(div().mr(px(6.)).text_color(theme::MUTED).child("•".to_string()))
                    .child(prose(b, window, 13.0)),
            );
        } else if raw.trim().is_empty() {
            col = col.child(div().h(px(6.)));
        } else {
            col = col.child(div().font_family("Inter").child(prose(raw, window, 13.0)));
        }
    }
    col.into_any_element()
}
