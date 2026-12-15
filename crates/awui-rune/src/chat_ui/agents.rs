//! A delegation block inside a process card: one row per nested agent run, with its computer link.

use rune::{El, GrowthSpec, col, el, row, text};

use crate::model::AgentRun;
use crate::theme;
use crate::ui::{hairline, icon, icons};
use crate::State;
use awui_view::computers::RunLink;

use super::process::{chevron, fold_body};

/// A delegation: one head ("Ran 2 agents: scout, worker", how many finished) that opens onto a nested
/// group, one row per run with its name as a chip, its task, and what it cost.
pub(super) fn agents_block(s: &State, id: &str, title: &str, runs: &[AgentRun]) -> El {
    let th = &s.theme;
    let key = format!("agents-{id}");
    let open = s.is_open(&key);
    let toggle_key = key.clone();
    let done = runs.iter().filter(|r| r.done).count();
    let head = row()
        .key(format!("{key}-head"))
        .w_full()
        .min_h(33.0)
        .pl(10.0)
        .pr(12.0)
        .py(5.0)
        .gap(10.0)
        .center_y()
        .role("button")
        .label(title.to_string())
        .expanded(open)
        .focusable(true)
        .hover(th.hover())
        .on_press(move |st: &mut State, _tx: &mut rune::Tx| { st.toggle(&toggle_key); })
        .child(el().w(14.0).h(14.0).child(icon("lead", icons::AGENTS, 14.0, th.thinking)))
        .child(text(title).font(theme::small()).color(th.text).truncate())
        .child(el().grow(1.0))
        .child(text(format!("{done} done")).font(theme::small()).color(th.muted))
        .child(chevron(format!("{key}-chev"), open, th, true));
    let mut r = col().key(key.clone()).w_full().growth(GrowthSpec::default()).child(head);
    r = r.fold_glide(if open { theme::SPRING } else { theme::FOLD_CLOSE });
    r = r.child(fold_body(s, &key, open, None, || {
        let mut group = col()
            .key("group-content")
            .w_full()
            .child(
                row()
                    .w_full()
                    .h(30.0)
                    .pl(10.0)
                    .pr(12.0)
                    .gap(8.0)
                    .center_y()
                    .child(icon("g", icons::AGENTS, 13.0, th.muted))
                    .child(text("Parallel").font(theme::small()).color(th.text_2))
                    .child(text(format!("·  {} agents", runs.len())).font(theme::small()).color(th.muted))
                    .child(el().grow(1.0))
                    .child(text(format!("{done}/{} done", runs.len())).font(theme::label()).color(th.muted)),
            );
        for (i, run) in runs.iter().enumerate() {
            // A run on a linked computer carries that computer's chip after its name chip, and its glyph says how the link
            // stands: the accent rays while it runs, amber while it waits for the computer, red once the computer is gone.
            let link = run.computer.as_ref().map(|(_, link)| *link).unwrap_or_default();
            let (glyph, ink) = match link {
                RunLink::Lost => (icons::X, th.danger),
                RunLink::Waiting => (icons::RAYS, th.warn),
                RunLink::Live if run.done => (icons::CHECK, th.ok),
                RunLink::Live => (icons::RAYS, th.accent),
            };
            let head = row()
                .w_full()
                .min_h(33.0)
                .gap(10.0)
                .center_y()
                .child(icon("ok", glyph, 14.0, ink))
                .child(
                    row()
                        .h(20.0)
                        .px(8.0)
                        .radius(10.0)
                        .center_y()
                        .fill(th.thinking.alpha(0.20))
                        .child(text(run.name.as_str()).font(theme::label()).color(th.thinking)),
                )
                .children(run.computer.as_ref().map(|(name, link)| crate::remote_ui::chip(th, "run-computer", name, *link != RunLink::Lost, 20.0)))
                .child(text(run.task.as_str()).font(theme::small()).color(th.text_2).truncate().grow(1.0).min_w(0.0))
                .child(text(run.meta.as_str()).font(theme::mono_small()).color(th.muted))
                .child(icon("chev", icons::CHEVRON_DOWN, 14.0, th.muted.alpha(0.7)));
            let mut run_row = col().key(format!("run-{i}")).w_full().pl(10.0).pr(12.0).hover(th.hover()).child(head);
            // The second line only when the link is not plain, under the name chip (past the glyph's 14 px and the 10 px gap).
            if let Some(line) = run.computer.as_ref().and_then(|(name, link)| awui_view::computers::run_line(name, *link)) {
                run_row = run_row.child(
                    text(line).key("run-link").font(theme::label()).color(if link == RunLink::Lost { th.danger } else { th.warn }).truncate().pl(24.0).pb(8.0).mt(-4.0),
                );
            }
            group = group.child(hairline(th)).child(run_row);
        }
        group
    }));
    r
}
