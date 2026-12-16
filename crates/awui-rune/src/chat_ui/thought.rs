//! A thought step: a collapsed preview row that opens onto its Markdown body.
//!
//! The web's `ThoughtRow` (`Conversation.tsx`): the title reads "Thinking" while it streams and
//! "Thought · <took>" once settled past the duration floor, with no duration under it; the folded
//! summary is the body's first line with inline code kept as chips, and it hides while open, so the
//! body's first line takes its place at the same size and column. The body is the answer's Markdown
//! at thought size and ink (`.thought-body`), capped and scrolling inside, following the newest
//! words while it streams.

use rune::{El, GrowthSpec, col, el, row, text};

use crate::appearance_ui;
use crate::theme;
use crate::ui::{icon, icons};
use crate::State;

use super::process::{fold_body_filled, fold_chevron};

pub(super) fn thought_row(s: &State, id: &str, body: &str, took: Option<&str>, streaming: bool) -> El {
    let th = &s.theme;
    let key = format!("thought-{id}");
    // A streaming thought reads itself out (the web's `autoOpen`), and a click takes over: the stored
    // choice flips against the streaming default, so closing it mid-stream stays closed while it runs.
    let open = s.is_open(&key) ^ streaming;
    let toggle_key = key.clone();
    let title = if streaming {
        "Thinking".to_string()
    } else {
        took.map_or_else(|| "Thought".to_string(), |took| format!("Thought · {took}"))
    };
    let mut head = row()
        .key(format!("{key}-head"))
        .w_full()
        .min_h(appearance_ui::tool_row_height(s))
        .pl(10.0)
        .pr(12.0)
        .py(5.0)
        .gap(10.0)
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
        .child(el().w(14.0).h(14.0).child(icon("lead", icons::SPARK, 14.0, th.thinking)))
        // `.drow-title` under a thought row: the head's mono size, one weight firmer, in the body's ink.
        .child(text(title).font(rune::TextStyle::new(13.0, 500.0).lh(19.5).mono()).color(th.text_2));
    // The folded preview hides while open. A pressed fold keeps it laid out (unseen) while its first line glides
    // between it and the body, so the glide can read where its words are; it shows again as the shut body leaves
    // (motion.css hides it while the line furls back).
    let driving = crate::fold_give::driving(s, &key);
    let parts = awui_view::fold::thought_summary(body);
    let previewed = !parts.is_empty();
    if !open || (driving && previewed) {
        let hidden = open || crate::fold_give::shutting(s, &key);
        let mut dot = text("·").font(theme::small()).color(th.muted);
        let mut words = summary(th, &key, &parts);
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
    head = head.child(fold_chevron(s, &key, open, true));
    let line = (driving && previewed).then(|| line(s, &key, &parts)).flatten();
    let mut r = col().key(key.clone()).w_full().growth(GrowthSpec::default()).child(head);
    r = r.fold_glide(crate::fold_give::spring(s, open));
    r = r.child(fold_body_filled(s, &key, open, Some((34.0, 12.0, 10.0)), line, || {
        // The body's words start under the summary's column (`.drow-body`'s 30px from the row's edge,
        // here past the head's 10px gutter, 14px lead and 10px gap), so opening reads as the first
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
            .pl(34.0)
            .pr(12.0)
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
fn summary(th: &theme::Theme, key: &str, parts: &[awui_view::model::SummaryPart]) -> El {
    let mut r = row().key(format!("{key}-summary")).grow(1.0).min_w(0.0).gap(6.0).center_y();
    for part in parts {
        r = match part {
            awui_view::model::SummaryPart::Text(run) => r.child(text(run.clone()).font(theme::small()).color(th.text_2).truncate().min_w(0.0).grow(1.0)),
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
fn line(s: &State, key: &str, parts: &[awui_view::model::SummaryPart]) -> Option<[f32; 3]> {
    let preview = rune::memo::layout(&format!("{key}-summary"))?;
    let column = rune::memo::layout(&format!("{key}-body-scroll"))?;
    let chip = matches!(parts.first(), Some(awui_view::model::SummaryPart::Code(_)));
    let lh = appearance_ui::scale_text(rune::TextStyle::new(13.0, 400.0).lh(21.06), s.appearance.text_scale).line_height;
    let from = [preview[0] + if chip { CHIP_INSET } else { 0.0 }, preview[1] + preview[3] / 2.0];
    let to = [column[0] + BODY_COLUMN, column[1] + lh / 2.0];
    Some([from[0] - to[0], from[1] - to[1], GLYPH])
}
