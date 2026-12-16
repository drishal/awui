//! A delegation block inside a process card: one row per nested agent run, with its computer link.
//!
//! The typed record (`Subagents.tsx`'s `AgentsCard`) carries what the surfaced
//! model drops — status, model, activity, answer, error, transcript — so a row
//! opens onto its brief, what it is doing now, and its answer, and its
//! transcript opens in the sheet (`agent_transcript_ui`). The fold's runs still
//! supply the linked-computer chip and line, which the record does not state.

use rune::{El, GrowthSpec, col, el, row, text};

use crate::model::AgentRun;
use crate::theme;
use crate::ui::{hairline, icon, icons};
use crate::State;
use awui_view::computers::RunLink;
use awui_view::subagent_words::{RunStatus, RunView, RunsInfo, done_count, first_line, meta, mode_word, named_run, parse_runs};

use super::process::{fold_body, fold_chevron};

/// The typed runs for one delegation call, from the chat's own record.
fn typed_info(s: &State, id: &str) -> Option<RunsInfo> {
    s.source.iter().flat_map(|web| web.process.iter().chain(web.work_after.iter())).find_map(|item| match item {
        awui_view::turns::ChatItem::Tool(tool) if tool.id == id => tool.extra.get("subagents").and_then(parse_runs),
        _ => None,
    })
}

fn status_glyph(s: &State, run: &AgentRun, typed: Option<&RunView>) -> (crate::icons::Glyph, rune::Color) {
    let th = &s.theme;
    // A linked computer's state speaks first, as before: lost, waiting, live rays, done check.
    if let Some((_, link)) = &run.computer {
        return match link {
            RunLink::Lost => (icons::X, th.danger),
            RunLink::Waiting => (icons::RAYS, th.warn),
            RunLink::Live if run.done => (icons::CHECK, th.ok),
            RunLink::Live => (icons::RAYS, th.accent),
        };
    }
    match typed.map(|run| run.status) {
        Some(RunStatus::Running) => (icons::RAYS, th.accent),
        Some(RunStatus::Done) => (icons::CHECK, th.ok),
        Some(RunStatus::Pending) => (icons::CIRCLE, th.muted),
        Some(RunStatus::Failed) => (icons::X, th.danger),
        Some(RunStatus::Stopped) => (icons::X, th.warn),
        None if run.done => (icons::CHECK, th.ok),
        None => (icons::RAYS, th.accent),
    }
}

fn section_label(s: &State, key: &str, word: &str) -> El {
    // The web's h4 labels are uppercase by CSS (`subagents.css`): the words here are too.
    text(word.to_uppercase()).key(key).font(theme::label()).color(s.theme.muted)
}

fn brief_box(s: &State, key: &str, i: usize, part: usize, markdown: &str) -> El {
    let th = &s.theme;
    col().key(key).w_full().px(10.0).py(8.0).radius(8.0).fill(th.surface_2.alpha(0.45))
        .child(crate::ui::markdown_part(s, 900 + i, part, markdown, false, None))
}

/// One run's opened body (`RunRow`'s `run-body`): brief, current activity, error, answer, then
/// the model and the transcript action.
fn run_body(s: &State, tool_id: &str, i: usize, run: &RunView) -> El {
    let th = &s.theme;
    let mut body = col().key("run-body").w_full().gap(10.0);
    if !run.task.is_empty() {
        body = body.child(section_label(s, "run-brief-label", "Brief"))
            .child(brief_box(s, "run-brief", i, 0, &run.task));
    }
    if run.status == RunStatus::Running && !run.activity.is_empty() {
        let mut steps = col().key("run-steps").w_full().gap(2.0);
        for (j, activity) in run.activity.iter().enumerate() {
            steps = steps.child(text(activity.clone()).key(format!("run-step-{j}")).font(theme::mono_small_plain()).color(th.text_2).wrap());
        }
        body = body.child(section_label(s, "run-doing-label", "Doing now")).child(steps);
    }
    if let Some(error) = &run.error {
        body = body.child(text(error.clone()).key("run-error").font(theme::small()).color(th.danger).wrap());
    }
    if let Some(output) = &run.output {
        let trimmed = output.trim_start();
        let box_ = if trimmed.starts_with('[') || trimmed.starts_with('{') {
            col().key("run-output").w_full().px(15.0).py(15.0).radius(8.0).fill(th.surface_2.alpha(0.45))
                .child(text(output.clone()).key("run-output-text").font(theme::mono_small_plain()).color(th.text_2).wrap())
        } else {
            col().key("run-output").w_full().px(15.0).py(15.0).radius(8.0).fill(th.surface_2.alpha(0.45))
                .child(crate::ui::markdown_part(s, 900 + i, 1, output, false, None))
        };
        body = body.child(section_label(s, "run-answer-label", "Answer")).child(box_);
    }
    if run.model.is_some() || run.transcript {
        let mut actions = row().key("run-actions").w_full().gap(10.0).center_y();
        if let Some(model) = &run.model {
            actions = actions.child(text(model.clone()).key("run-model").font(theme::mono_small()).color(th.muted).truncate().grow(1.0).min_w(0.0));
        } else {
            actions = actions.child(el().grow(1.0));
        }
        if run.transcript {
            let tool_id = tool_id.to_string();
            let run = run.clone();
            actions = actions.child(crate::chat_ui::button(th, &format!("run-{i}-transcript"), "Open transcript", crate::chat_ui::Tone::Outline, move |st: &mut State| {
                crate::agent_transcript_ui::open(st, &tool_id, &run);
            }));
        }
        body = body.child(actions);
    }
    body
}

/// A delegation: one head ("Parallel · 2 agents", how many finished) that opens onto a nested
/// group, one pressable row per run. A running delegation starts open, as the web's does.
pub(super) fn agents_block(s: &State, id: &str, title: &str, runs: &[AgentRun]) -> El {
    let th = &s.theme;
    let typed = typed_info(s, id);
    let key = format!("agents-{id}");
    let any_running = typed.as_ref().is_some_and(|info| info.runs.iter().any(|run| run.status == RunStatus::Running)) || runs.iter().any(|run| !run.done);
    let auto_open = any_running && typed.is_some();
    let open = s.is_open(&key) || auto_open;
    let toggle_key = key.clone();
    let phone = rune::memo::layout_with("root", |r| r[2]).unwrap_or(1280.0) <= 640.0;
    // The head sentence is one truncating text (the web's tool-card prose); at a phone width the
    // done-count drops under it on its own 12 px inset, so the sentence keeps its first line.
    let (sentence, background, done, total) = match &typed {
        Some(info) => (format!("{} · {} agent{}", mode_word(info), info.runs.len(), if info.runs.len() == 1 { "" } else { "s" }), info.background, done_count(info), info.runs.len()),
        None => (title.to_string(), false, runs.iter().filter(|run| run.done).count(), runs.len()),
    };
    let mut line = row()
        .w_full()
        .min_h(33.0)
        .pl(10.0)
        .pr(12.0)
        .py(5.0)
        .gap(10.0)
        .center_y()
        .child(el().w(14.0).h(14.0).child(icon("lead", icons::AGENTS, 14.0, th.thinking)))
        .child(text(sentence.clone()).key("agents-title").font(theme::small()).color(th.text).truncate().grow(1.0).min_w(0.0));
    if background {
        line = line.child(
            el().key("agents-background").h(20.0).px(8.0).radius(10.0).center().border(1.0, th.hairline())
                .child(text("background").font(theme::label()).color(th.muted)),
        );
    }
    if !phone {
        line = line.child(text(format!("{done}/{total} done")).key("agents-done").font(theme::small()).color(th.muted));
    }
    line = line.child(fold_chevron(s, &key, open, true));
    let head = line
        .role("button")
        .label(sentence)
        .expanded(open)
        .focusable(true)
        .hover(th.hover())
        .on_press(move |st: &mut State, tx: &mut rune::Tx| {
            let was = st.is_open(&toggle_key) || auto_open;
            st.toggle(&toggle_key);
            // A group held open by its running agents does not move: only a press that moves it drives it.
            if (st.is_open(&toggle_key) || auto_open) != was {
                crate::fold_give::start(st, &toggle_key, !was, tx);
            }
        });
    let head = if phone {
        col().key(format!("{key}-head")).w_full().child(head)
            .child(row().key("agents-done-line").w_full().justify_end().pr(12.0).pb(5.0)
                .child(text(format!("{done}/{total} done")).key("agents-done").font(theme::small()).color(th.muted)))
    } else {
        head.key(format!("{key}-head"))
    };
    let mut r = col().key(key.clone()).w_full().growth(GrowthSpec::default()).child(head);
    r = r.fold_glide(crate::fold_give::spring(s, open));
    r = r.child(fold_body(s, &key, open, None, || {
        let mut group = col().key("group-content").w_full();
        for (i, run) in runs.iter().enumerate() {
            let view = typed.as_ref().and_then(|info| info.runs.get(i));
            // Keyed by position, like the fold version that hashes it (`transcript_rows.rs`):
            // the surfaced runs carry no id, and a call's run order does not change.
            let run_key = format!("run-{id}-{i}");
            let run_open = s.is_open(&run_key);
            let (glyph, ink) = status_glyph(s, run, view);
            // The row's one sentence: task first line, truncating as one text; the facts beside it
            // give way at a phone width (under the row, right-aligned on its 12 px inset).
            let task = view.map_or_else(|| run.task.clone(), |view| first_line(&view.task));
            let facts = view.map_or_else(|| run.meta.clone(), |view| meta(view).join(" · "));
            let agent = view.map_or_else(|| run.name.clone(), |view| view.agent.clone());
            let status_word = view.map_or_else(|| if run.done { "Done" } else { "Running" }, |view| view.status.label());
            let mut head = row()
                .key(format!("{run_key}-head"))
                .w_full()
                .min_h(33.0)
                .gap(8.0)
                .center_y()
                .child(el().key("run-status").size(16.0, 16.0).center().child(icon("run-glyph", glyph, 14.0, ink)));
            if view.is_some_and(|view| named_run(&view.id)) {
                head = head.child(text(view.unwrap().id.clone()).key("run-name").font(rune::TextStyle::new(13.0, 600.0).lh(18.0)).color(th.text).truncate());
            }
            head = head
                .child(
                    el().key("run-agent").h(20.0).px(7.0).radius(999.0).center().fill(th.thinking.alpha(0.14))
                        .child(text(agent.clone()).font(theme::label()).color(th.thinking)),
                )
                .children(run.computer.as_ref().map(|(name, link)| crate::remote_ui::chip(th, "run-computer", name, *link != RunLink::Lost, 20.0)))
                .child(text(task).key("run-task").font(theme::small()).color(th.muted).truncate().grow(1.0).min_w(0.0));
            if !phone && !facts.is_empty() {
                head = head.child(text(facts.clone()).key("run-meta").font(theme::mono_small()).color(th.muted));
            }
            head = head.child(fold_chevron(s, &run_key, run_open, true));
            let toggle = run_key.clone();
            let head = head
                .role("button")
                .label(format!("{agent}, {status_word}"))
                .expanded(run_open)
                .focusable(true)
                .hover(th.hover())
                .on_press(move |st: &mut State, tx: &mut rune::Tx| {
                    st.toggle(&toggle);
                    let opening = st.is_open(&toggle);
                    crate::fold_give::start(st, &toggle, opening, tx);
                });
            let mut run_row = col().key(format!("run-{i}")).w_full().pl(10.0).pr(12.0).hover(th.hover()).child(head);
            if phone && !facts.is_empty() {
                // Under the task, starting on the chip/brief column (the row's 24 px past its
                // own inset, where the opened body sits) and ellipsising inside the right inset.
                run_row = run_row.child(row().key("run-facts-line").w_full().pl(24.0).pb(5.0)
                    .child(text(facts).key("run-meta").font(theme::mono_small()).color(th.muted).truncate().grow(1.0).min_w(0.0)));
            }
            // The second line only when the link is not plain, under the name chip (past the glyph's 14 px and the 10 px gap).
            if let Some(line) = run.computer.as_ref().and_then(|(name, link)| awui_view::computers::run_line(name, *link)) {
                let link = run.computer.as_ref().map(|(_, link)| *link).unwrap_or_default();
                run_row = run_row.child(
                    text(line).key("run-link").font(theme::label()).color(if link == RunLink::Lost { th.danger } else { th.warn }).truncate().pl(24.0).pb(8.0).mt(-4.0),
                );
            }
            // While it runs: the latest activity under its row, on the task's own column.
            if let Some(view) = view {
                if view.status == RunStatus::Running {
                    if let Some(last) = view.activity.last() {
                        run_row = run_row.child(
                            row().key("run-activity").w_full().gap(8.0).center_y().pl(24.0).pb(7.0)
                                .child(el().key("run-activity-dot").size(6.0, 6.0).radius(3.0).fill(th.accent))
                                .child(text(last.clone()).key("run-activity-text").font(theme::mono_small_plain()).color(th.muted).truncate().grow(1.0).min_w(0.0)),
                        );
                    }
                }
            }
            if let Some(view) = view {
                let view = view.clone();
                let tool_id = id.to_string();
                run_row = run_row.child(fold_body(s, &run_key, run_open, Some((0.0, 0.0, 0.0)), || {
                    // The run body sits on the task's column: 24 px past the row's own 10 px inset,
                    // its right edge kept on the row's 12 px inset by the row's padding.
                    col().key("run-body-wrap").w_full().pl(24.0).pb(10.0)
                        .child(run_body(s, &tool_id, i, &view))
                }));
            }
            group = group.child(hairline(th)).child(run_row);
        }
        group
    }));
    r
}
