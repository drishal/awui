//! A thought step: a collapsed preview row that opens onto its Markdown body.
//!
//! The web's `ThoughtRow` (`Conversation.tsx`): the title reads "Thinking" while it streams and
//! "Thought · <took>" once settled past the duration floor, with no duration under it; the folded
//! summary is the body's first line with inline code kept as chips, and it hides while open, so the
//! body's first line takes its place at the same size and column. The body is the answer's Markdown
//! at thought size and ink (`.thought-body`), capped and scrolling inside, following the newest
//! words while it streams.

use rune::{El, col, el, row, text};

use crate::appearance_ui;
use crate::theme;
use crate::ui::{icon, icons};
use crate::State;

use super::process::{fold_body_filled, fold_chevron, turned};

pub(super) fn thought_row(s: &State, id: &str, body: &str, took: Option<&str>, streaming: bool, has_rail: bool) -> El {
    let th = &s.theme;
    let key = format!("thought-{id}");
    // A streaming thought reads itself out (the web's `autoOpen`), and a click takes over: the stored
    // choice flips against the streaming default, so closing it mid-stream stays closed while it runs.
    let open = s.is_open(&key) ^ streaming;
    let style = appearance_ui::tool_style(s);
    let zen = matches!(style, awui_client::ToolStyle::Zen);
    let line_skin = !matches!(style, awui_client::ToolStyle::Cards);
    let hovered = zen && s.is_open(&format!("zen-hover-thought-{id}"));
    let phone = rune::memo::layout_with("root", |r| r[2]).unwrap_or(1280.0) <= 640.0;
    let (pl, pr, py, gap, lead_box, glyph_size, body_col, min_h) = if zen {
        (6.0, 6.0, 0.0, 8.0, 16.0, 13.0, 24.0, if phone { 44.0 } else { 24.0 })
    } else if line_skin {
        let h = if phone { 44.0 } else if appearance_ui::compact(s) { 28.0 } else { 32.0 };
        (2.0, 2.0, 3.0, 10.0, 20.0, 14.0, 32.0, h)
    } else {
        (10.0, 12.0, 5.0, 10.0, 14.0, 14.0, BODY_COLUMN, appearance_ui::tool_row_height(s))
    };
    let toggle_key = key.clone();
    let title = if streaming {
        "Thinking".to_string()
    } else {
        took.map_or_else(|| "Thought".to_string(), |took| format!("Thought · {took}"))
    };
    let lead_ink = if zen && !hovered && !open { th.muted } else { th.thinking };
    let title_ink = if zen && !hovered && !open { th.muted } else { th.text_2 };
    let title_font = if zen {
        rune::TextStyle::new(13.0, 400.0).lh(19.5).mono()
    } else {
        rune::TextStyle::new(13.0, 500.0).lh(19.5).mono()
    };
    let mut head = row()
        .key(format!("{key}-head"))
        .w_full()
        .min_h(min_h)
        .pl(pl)
        .pr(pr)
        .py(py)
        .gap(gap)
        .center_y()
        .role("button")
        .label(title.clone())
        .expanded(open)
        .focusable(true)
        .hover(th.hover())
        .on_press(move |st: &mut State, tx: &mut rune::Tx| {
            let opening = !(st.is_open(&toggle_key) ^ streaming);
            st.toggle(&toggle_key);
            crate::fold_give::start(st, &toggle_key, opening, tx);
        })
        .child(el().w(lead_box).h(lead_box).center().child(icon("lead", icons::SPARK, glyph_size, lead_ink)))
        // `.drow-title` under a thought row: the head's mono size, one weight firmer, in the body's ink.
        .child(text(title).font(title_font).color(title_ink));
    if zen {
        head = head.ml(-6.0).mr(-6.0).radius(8.0);
        if has_rail {
            let (seg_fill, seg_opacity) = if hovered {
                (th.accent, 1.0)
            } else if open {
                (th.muted, 0.55)
            } else {
                (th.accent, 0.0)
            };
            head = head.child(el().key("zen-segment").absolute(-6.0, 5.0).w(3.0).h((min_h - 10.0).max(0.0)).radius(1.5).fill(seg_fill).opacity(seg_opacity).motion(theme::SPRING));
        }
        let hover_key = format!("zen-hover-thought-{id}");
        let hover_in = hover_key.clone();
        head = head
            .on_hover_change(move |st: &mut State, inside: bool, _tx: &mut rune::Tx| {
                if inside { st.open.insert(hover_in.clone()); } else { st.open.remove(&hover_in); }
            })
            .on_focus_change(move |st: &mut State, focused: bool, _tx: &mut rune::Tx| {
                if focused { st.open.insert(hover_key.clone()); } else { st.open.remove(&hover_key); }
            });
    }
    // The folded preview hides while open. A pressed fold keeps it laid out (unseen) while its first line glides
    // between it and the body, so the glide can read where its words are; it shows again as the shut body leaves
    // (motion.css hides it while the line furls back).
    let driving = crate::fold_give::driving(s, &key);
    let parts = awui_view::fold::thought_summary(body);
    let previewed = !parts.is_empty();
    if !open || (driving && previewed) {
        let hidden = open || crate::fold_give::shutting(s, &key);
        let mut dot = text("·").font(theme::small()).color(th.muted);
        let mut words = summary(th, &key, &parts, zen);
        // Hidden and shown in a frame, as motion.css's rule is (no transition): the line stands in its place meanwhile.
        dot = dot.opacity_motion(rune::Spring::NONE);
        words = words.opacity_motion(rune::Spring::NONE);
        if hidden {
            dot = dot.opacity(0.0).inert();
            words = words.opacity(0.0).inert();
        }
        head = head.child(dot).child(words);
    } else {
        head = head.child(el().grow(1.0));
    }
    head = if zen {
        let show = open || hovered || phone;
        let slide = if show || s.reduced { 0.0 } else { -4.0 };
        let chev = el().key(format!("{key}-chev"))
            .size(14.0, 14.0)
            .rotate(if open { 0.0 } else { -std::f32::consts::FRAC_PI_2 })
            .offset(slide, 0.0)
            .opacity(if show { 0.7 } else { 0.0 })
            .rotate_motion(theme::FOLD_TURN)
            .offset_motion(theme::FOLD_TURN)
            .opacity_motion(rune::Curve::tween(0.12, theme::EASE_OUT))
            .child(icon("g", icons::CHEVRON_DOWN, 14.0, th.muted));
        head.child(turned(s, &key, chev, -std::f32::consts::FRAC_PI_2, 0.0))
    } else {
        head.child(fold_chevron(s, &key, open, true))
    };
    let line = (driving && previewed).then(|| line(s, &key, &parts, body_col)).flatten();
    let mut r = col().key(key.clone()).w_full().growth(crate::fold_give::growth(s)).child(head);
    r = r.fold_glide(crate::fold_give::spring(s, open));
    r = r.child(fold_body_filled(s, &key, open, Some((body_col, 12.0, 10.0)), line, || {
        // The body's words start under the summary's column (`.drow-body`'s 30px from the row's edge,
        // here past the head's gutter, lead and gap), so opening reads as the first
        // line unfurling rather than a jump. Capped like the web (360px, scrolling inside): fold
        // travel stays short however long the thought runs, and a streaming thought follows its
        // newest words at the bottom (the web's follow rule).
        let style = appearance_ui::markdown_style(s)
            .text(th.text_2)
            .body_font(appearance_ui::scale_text(rune::TextStyle::new(13.0, 400.0).lh(21.06), s.appearance.text_scale))
            .code_block_font(appearance_ui::scale_text(theme::mono(), s.appearance.text_scale))
            .code_block_text(th.text_2)
            .plain_code_text(th.text_2);
        let md_index = id.bytes().fold(0usize, |acc, b| acc.wrapping_mul(31).wrapping_add(b as usize)) % 4096;
        col()
            .key(format!("{key}-body-scroll"))
            .w_full()
            .pl(body_col)
            .pr(pr)
            .pb(8.0)
            .max_h(360.0)
            .scroll(rune::ScrollSpec { stick_bottom: streaming })
            .child(crate::ui::markdown_part_styled(
                s,
                md_index,
                0,
                body,
                streaming,
                None,
                &style,
                appearance_ui::scale_text(rune::TextStyle::new(13.0, 400.0).lh(21.06), s.appearance.text_scale),
                th.text_2,
            ))
    }));
    r
}

/// The folded preview: the first line as plain runs and inline-code chips (`.drow-prose code`),
/// shrinking as one line, so a phone width ellipsises it whole rather than pushing the chevron out.
fn summary(th: &theme::Theme, key: &str, parts: &[awui_view::model::SummaryPart], zen: bool) -> El {
    let mut r = row().key(format!("{key}-summary")).grow(1.0).min_w(0.0).gap(6.0).center_y();
    let text_ink = if zen { th.muted } else { th.text_2 };
    for part in parts {
        r = match part {
            awui_view::model::SummaryPart::Text(run) => r.child(text(run.clone()).font(theme::small()).color(text_ink).truncate().min_w(0.0).shrink()),
            awui_view::model::SummaryPart::Code(code) => r.child(
                el().key("thought-code").px(CHIP_INSET - 1.0).py(1.0).radius(4.0).fill(th.code_bg()).border(1.0, th.hairline()).center()
                    .child(text(code.clone()).font(theme::mono_small()).color(th.text).truncate().min_w(0.0)),
            ),
        };
    }
    r
}

/// How far a code chip's words sit inside it: its padding and its hairline.
const CHIP_INSET: f32 = 5.0;
/// The body's column inside its box (the scroll's `pl`), and a line's ink box at 13px (`Range.getBoundingClientRect`'s
/// height for the UI face: its ascent and descent).
const BODY_COLUMN: f32 = 34.0;
const GLYPH: f32 = 13.0 * 1.21;

/// Where the preview's first glyph sits against the body's first (`[dx, dy, glyph height]`, preview less body), read from
/// this frame's layout: the line the fold glides (`Collapse.tsx`'s `firstGlyph` on each end). Both are 13px text centred on
/// their lines, so their glyph tops differ as their line centres do.
fn line(s: &State, key: &str, parts: &[awui_view::model::SummaryPart], body_col: f32) -> Option<[f32; 3]> {
    let preview = rune::memo::layout(&format!("{key}-summary"))?;
    let column = rune::memo::layout(&format!("{key}-body-scroll"))?;
    let chip = matches!(parts.first(), Some(awui_view::model::SummaryPart::Code(_)));
    let lh = appearance_ui::scale_text(rune::TextStyle::new(13.0, 400.0).lh(21.06), s.appearance.text_scale).line_height;
    let from = [preview[0] + if chip { CHIP_INSET } else { 0.0 }, preview[1] + preview[3] / 2.0];
    let to = [column[0] + body_col, column[1] + lh / 2.0];
    Some([from[0] - to[0], from[1] - to[1], GLYPH])
}
