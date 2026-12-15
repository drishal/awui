//! A thought step: a collapsed preview row that opens onto its scrollable body.

use rune::{El, GrowthSpec, col, el, row, text};

use crate::appearance_ui;
use crate::theme;
use crate::ui::{icon, icons};
use crate::State;

use super::process::{chevron, fold_body};

pub(super) fn thought_row(s: &State, id: &str, body: &str, secs: f32, streaming: bool) -> El {
    let th = &s.theme;
    let key = format!("thought-{id}");
    let open = s.is_open(&key);
    let toggle_key = key.clone();
    let preview = body.lines().next().unwrap_or("");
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
        .label("Thought")
        .expanded(open)
        .focusable(true)
        .hover(th.hover())
        .on_press(move |st: &mut State, _tx: &mut rune::Tx| { st.toggle(&toggle_key); })
        .child(el().w(14.0).h(14.0).child(icon("lead", icons::SPARK, 14.0, th.thinking)))
        .child(text("Thought").font(theme::small()).color(th.text))
        .child(text("·").font(theme::small()).color(th.muted));
    if !open {
        head = head.child(text(preview).font(theme::small()).color(th.muted).truncate().grow(1.0));
    } else {
        head = head.child(el().grow(1.0));
    }
    head = head
        .child(text(format!("{secs:.1}s")).font(theme::small()).color(th.muted))
        .child(chevron(format!("{key}-chev"), open, th, true));
    let mut r = col().key(key.clone()).w_full().growth(GrowthSpec::default()).child(head);
    r = r.fold_glide(if open { theme::SPRING } else { theme::FOLD_CLOSE });
    r = r.child(fold_body(s, &key, open, Some((34.0, 12.0, 10.0)), || {
        // Capped like the web's .thought-body (360px, scrolling inside): fold travel stays
        // short in both directions however long the thought runs, and a streaming thought
        // follows its newest words at the bottom (the web's follow rule).
        col()
            .key(format!("{key}-body-scroll"))
            .w_full()
            .max_h(360.0)
            .scroll(rune::ScrollSpec { stick_bottom: streaming })
            .child(text(body).font(theme::small()).color(th.text_2).wrap())
    }));
    r
}
