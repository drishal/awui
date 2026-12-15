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

use super::process::{chevron, fold_body};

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
        .on_press(move |st: &mut State, _tx: &mut rune::Tx| { st.toggle(&toggle_key); })
        .child(el().w(14.0).h(14.0).child(icon("lead", icons::SPARK, 14.0, th.thinking)))
        // `.drow-title` under a thought row: the head's mono size, one weight firmer, in the body's ink.
        .child(text(title).font(rune::TextStyle::new(13.0, 500.0).lh(19.5).mono()).color(th.text_2));
    if !open {
        head = head.child(text("·").font(theme::small()).color(th.muted));
        head = head.child(summary(th, body));
    } else {
        head = head.child(el().grow(1.0));
    }
    head = head.child(chevron(format!("{key}-chev"), open, th, true));
    let mut r = col().key(key.clone()).w_full().growth(GrowthSpec::default()).child(head);
    r = r.fold_glide(if open { theme::SPRING } else { theme::FOLD_CLOSE });
    r = r.child(fold_body(s, &key, open, Some((34.0, 12.0, 10.0)), || {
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
fn summary(th: &theme::Theme, body: &str) -> El {
    let mut r = row().key("thought-summary").grow(1.0).min_w(0.0).gap(6.0).center_y();
    for part in awui_view::fold::thought_summary(body) {
        r = match part {
            awui_view::model::SummaryPart::Text(run) => r.child(text(run).font(theme::small()).color(th.text_2).truncate().min_w(0.0).grow(1.0)),
            awui_view::model::SummaryPart::Code(code) => r.child(
                el().key("thought-code").px(4.0).py(1.0).radius(4.0).fill(th.code_bg()).border(1.0, th.hairline()).center()
                    .child(text(code).font(theme::mono_small()).color(th.text).truncate().min_w(0.0)),
            ),
        };
    }
    r
}
