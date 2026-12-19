//! An edit call's diff body (`ToolBody.tsx`'s `DiffView`, `conversation.css`'s
//! `.diff`): tinted rows with a 3 px bar and one number gutter, the changed
//! words marked on the syntax colours, gap rows between hunks, a hunk row per
//! file, and the 400-line fold behind "Show all N lines". The marks, the fold
//! and the gutter width are `awui_view::diff_words`, shared with the web's
//! numbers; the typed line list comes off the call's own record
//! (`diff_lines_of`), because the folded model flattens gaps into hunks.
//!
//! A long line wraps inside its text cell, as the web's `pre-wrap` does, and
//! never truncates; the whole block scrolls vertically past 440 px, also as
//! the web's. Syntax colours stay off while the call streams: half a hunk
//! coloured read as a different file there, so they read here too.

use awui_view::diff_words;
use awui_view::highlight::{self, TokenKind};
use awui_view::turns::ToolItem;
use awui_view::unified_diff::{DiffKind, DiffLine};
use rune::{Color, El, ScrollSpec, Span, col, el, row, text};

use crate::theme::Theme;
use crate::State;

/// One sign per row kind, in words where a person needs them (`SIGN`).
const SIGN: &[(DiffKind, &str)] = &[(DiffKind::Add, "+"), (DiffKind::Del, "−"), (DiffKind::Ctx, " ")];

/// Web `.diff`: 12 px monospace on an 18 px line.
fn diff_mono() -> rune::TextStyle {
    rune::TextStyle::new(12.0, 400.0).lh(18.0).mono()
}

/// The diff's tints, keyed on the page being light (the web raises the row
/// tint from 8% to 11% there; the word marks keep their stronger 46%/42%).
fn light_page(t: &Theme) -> bool {
    // Theme colours are linear-light sRGB; a near-white background is a light page.
    t.bg.r * 0.2126 + t.bg.g * 0.7152 + t.bg.b * 0.0722 > 0.35
}

/// A typed edit call's diff: the block, and under it (when folded and long)
/// the "Show all" row that opens the rest.
pub fn tool_diff(s: &State, item: &ToolItem, lines: &[DiffLine]) -> El {
    let t = &s.theme;
    // The fold lives in the chat's folds set (`diff-<call id>`), so the row
    // memo version (`fold_version`) sees the toggle and rebuilds this row.
    let expanded = s.is_open(&format!("diff-{}", item.id));
    let shown = diff_words::shown_count(lines.len(), expanded);
    let marks = diff_words::word_marks(lines);
    let numbered = lines.iter().any(|line| line.line.is_some());
    let digits = diff_words::gutter_digits(lines) as f32;
    // The file names the tokenizer's language; a multi-file diff falls back on
    // its first hunk row, exactly as the web does.
    let file = (item.paths.len() == 1).then(|| awui_view::words::relative_path(&item.paths[0], &s.workspace_path).into_owned());
    let lang = (item.status != "running").then(|| {
        highlight::language_of(file.as_deref().unwrap_or_else(|| lines.iter().find(|line| line.kind == DiffKind::Hunk).map_or("", |line| line.text.as_str())))
    }).flatten();
    // One tokenising run over the whole diff, so a block comment or a
    // multi-line string carries from line to line; hunk and gap rows are
    // blank in the run, which keeps each line's index its own.
    let tokens = lang.map(|lang| {
        highlight::highlight_lines(
            &lines.iter().map(|line| if matches!(line.kind, DiffKind::Hunk | DiffKind::Gap) { "" } else { line.text.as_str() }).collect::<Vec<_>>().join("\n"),
            Some(lang),
        )
    });

    let light = light_page(t);
    let (add_tint, del_tint) = if light { (0.11, 0.11) } else { (0.08, 0.08) };
    let mut rows = col().key("diff-rows").w_full().pt(8.0).pb(4.0);
    for (i, line) in lines.iter().take(shown).enumerate() {
        rows = rows.child(match line.kind {
            DiffKind::Gap => gap_row(t, i, &line.text),
            DiffKind::Hunk => {
                let label = if s.workspace_path.is_empty() { line.text.clone() } else { awui_view::words::relative_path(&line.text, &s.workspace_path).into_owned() };
                row().key(format!("diff-hunk-{i}")).w_full().px(12.0).py(3.0).fill(t.accent.alpha(0.07))
                    .child(text(label).key("diff-hunk-text").font(diff_mono()).color(t.accent).wrap_anywhere().grow(1.0).min_w(0.0))
            }
            kind => code_row(t, i, kind, line, marks[i], tokens.as_deref().and_then(|run| run.get(i).map(Vec::as_slice)), numbered, digits, add_tint, del_tint),
        });
    }
    let block = col().key("diff").w_full()
        .role("table").label("Changes")
        .child(rows.max_h(440.0).scroll(ScrollSpec { stick_bottom: false }));
    if !expanded && lines.len() > diff_words::FOLDED_LINES {
        let id = format!("diff-{}", item.id);
        block
            .child(el().key("diff-more-rule").w_full().h(1.0).fill(t.hairline()))
            .child(
                row().key("diff-more").w_full().py(6.0).center().role("button").label(format!("Show all {} lines", lines.len())).focusable(true).hover(t.hover())
                    .on_press(move |st: &mut State| { st.toggle(&id); })
                    .child(text(format!("Show all {} lines", lines.len())).font(rune::TextStyle::new(12.0, 400.0).lh(18.0)).color(t.link)),
            )
    } else {
        block
    }
}

/// A skipped run between hunks: hairline, the words (or three midline dots), hairline
/// (`.diff-gap`, 12 px insets, muted sans at 11 px). Inter.ttf lacks U+22EF (`⋯`), so an
/// empty gap draws three 2 px circles labelled `⋯` rather than a missing-glyph box.
fn gap_row(t: &Theme, i: usize, words: &str) -> El {
    let mid = if words.is_empty() {
        row().key("gap-dots").gap(3.0).center_y().label("⋯")
            .child(el().size(2.0, 2.0).radius(1.0).fill(t.muted))
            .child(el().size(2.0, 2.0).radius(1.0).fill(t.muted))
            .child(el().size(2.0, 2.0).radius(1.0).fill(t.muted))
    } else {
        row().key("gap-text-wrap").center_y()
            .child(text(words).key("gap-text").font(rune::TextStyle::new(11.0, 400.0).lh(16.5)).color(t.muted))
    };
    row().key(format!("diff-gap-{i}")).w_full().min_h(24.5).px(12.0).py(4.0).gap(8.0).center_y()
        .child(el().key("gap-rule").grow(1.0).h(1.0).fill(t.hairline()))
        .child(mid)
        .child(el().key("gap-rule-2").grow(1.0).h(1.0).fill(t.hairline()))
}

/// One added, removed or context row: the 3 px bar in its own slot (so the
/// gutters line up on every row), the number column when the diff is
/// numbered, the muted sign, then the words.
#[allow(clippy::too_many_arguments)]
fn code_row(
    t: &Theme,
    i: usize,
    kind: DiffKind,
    line: &DiffLine,
    mark: Option<(usize, usize)>,
    tokens: Option<&[highlight::Token]>,
    numbered: bool,
    digits: f32,
    add_tint: f32,
    del_tint: f32,
) -> El {
    let (bg, bar, base_ink) = match kind {
        DiffKind::Add => (t.ok.alpha(add_tint), t.ok.alpha(0.7), t.text),
        DiffKind::Del => (t.danger.alpha(del_tint), t.danger.alpha(0.7), t.text),
        _ => (Color::TRANSPARENT, Color::TRANSPARENT, t.text_2),
    };
    let mut row_ = row().key(format!("diff-line-{i}")).w_full().fill(bg)
        .child(el().key(format!("diff-bar-{i}")).w(3.0).fill(bar));
    if numbered {
        // The widest number plus its 20 px of padding, one width on every
        // row, right-aligned at the muted measurement ink.
        let number = line.line.map_or_else(String::new, |n| n.to_string());
        row_ = row_.child(
            el().key(format!("diff-no-cell-{i}")).w(digits * 7.5 + 20.0)
                .child(row().w_full().pl(16.0).pr(4.0).justify_end()
                    .child(text(number).key(format!("diff-no-{i}")).font(diff_mono()).color(t.muted))),
        );
    }
    let sign = SIGN.iter().find(|(checked, _)| *checked == kind).map_or(" ", |(_, sign)| *sign);
    // The sign sits on the row's first line, never centred in a wrapped row.
    row_ = row_
        .child(row().key(format!("diff-sign-cell-{i}")).w(if numbered { 20.0 } else { 22.0 }).items_start()
            .child(text(sign.to_string()).key(format!("diff-sign-{i}")).font(diff_mono()).color(t.muted)))
        // The text itself grows and may break anywhere (`ui.rs`'s code panel):
        // a wrapper el would not pass the constraint down, and a long line
        // would run past the box instead of wrapping as the web's does.
        .child(code_text(t, i, kind, line, mark, tokens, base_ink).grow(1.0).min_w(0.0).pr(16.0));
    row_
}

/// A line's words with its syntax colours and its word mark: each token is
/// clipped to the mark that falls inside it, so a changed word keeps its
/// syntax colour on the mark's ground (`colouredLine`). An empty line is one
/// blank row, as the web draws it.
fn code_text(t: &Theme, i: usize, kind: DiffKind, line: &DiffLine, mark: Option<(usize, usize)>, tokens: Option<&[highlight::Token]>, base_ink: Color) -> El {
    let shown = if line.text.is_empty() { " " } else { line.text.as_str() };
    if line.text.is_empty() {
        return marked_plain(t, i, " ".to_string(), None, kind, base_ink);
    }
    let Some(tokens) = tokens.filter(|tokens| !tokens.is_empty()) else {
        return marked_plain(t, i, shown.to_string(), mark, kind, base_ink);
    };
    let mark_bg = match kind {
        DiffKind::Add => t.ok.alpha(0.46),
        DiffKind::Del => t.danger.alpha(0.42),
        _ => Color::TRANSPARENT,
    };
    let mut content = String::with_capacity(line.text.len());
    let mut spans: Vec<Span> = Vec::new();
    let mut char_at = 0usize;
    for token in tokens {
        let byte_start = content.len();
        content.push_str(&token.text);
        let byte_end = content.len();
        let char_start = char_at;
        char_at += token.text.chars().count();
        let char_end = char_at;
        let ink = (token.kind != TokenKind::Plain).then(|| crate::ui::syntax_ink(t, token.kind));
        let paint = |spans: &mut Vec<Span>, from: usize, to: usize, bg: bool| {
            if from >= to {
                return;
            }
            let mut span = Span::new(from, to);
            if let Some(ink) = ink {
                span = span.color(ink);
            }
            if token.kind == TokenKind::Comment {
                span = span.italic();
            }
            if bg && mark_bg.a > 0.0 {
                span = span.bg(mark_bg, 1.0);
            }
            spans.push(span);
        };
        match mark {
            Some((from, to)) if kind != DiffKind::Ctx && to > char_start && from < char_end => {
                // Byte offset of a char index inside this token's own text.
                let at = |char_index: usize| byte_start + token.text.char_indices().nth(char_index.saturating_sub(char_start)).map_or(token.text.len(), |(at, _)| at);
                paint(&mut spans, byte_start, at(from.max(char_start)), false);
                paint(&mut spans, at(from.max(char_start)), at(to.min(char_end)), true);
                paint(&mut spans, at(to.min(char_end)), byte_end, false);
            }
            _ => paint(&mut spans, byte_start, byte_end, false),
        }
    }
    if spans.is_empty() {
        return marked_plain(t, i, content, mark, kind, base_ink);
    }
    El::rich_shared(content, std::rc::Rc::from(spans)).key(format!("diff-text-{i}")).font(diff_mono()).color(base_ink).wrap_anywhere()
}

fn byte_of(text: &str, char_index: usize) -> usize {
    text.char_indices().nth(char_index).map_or(text.len(), |(at, _)| at)
}

/// The uncoloured line (no language, or still streaming): plain ink, with
/// the changed words still on the mark's ground.
fn marked_plain(t: &Theme, i: usize, content: String, mark: Option<(usize, usize)>, kind: DiffKind, ink: Color) -> El {
    let bg = match kind {
        DiffKind::Add => Some(t.ok.alpha(0.46)),
        DiffKind::Del => Some(t.danger.alpha(0.42)),
        _ => None,
    };
    match (mark, bg) {
        (Some((from, to)), Some(bg)) if to > from => {
            let spans = vec![Span::new(byte_of(&content, from), byte_of(&content, to)).bg(bg, 1.0)];
            El::rich_shared(content, std::rc::Rc::from(spans)).key(format!("diff-text-{i}")).font(diff_mono()).color(ink).wrap_anywhere()
        }
        _ => text(content).key(format!("diff-text-{i}")).font(diff_mono()).color(ink).wrap_anywhere(),
    }
}
