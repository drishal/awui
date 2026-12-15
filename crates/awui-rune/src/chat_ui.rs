//! The chat's turns drawn the way the web UI draws them (`conversation.css`, `tool-card.css`,
//! `approvals.css`): a prompt bubble with its meta row, the run's process card, the answer, the edit
//! summary, and the request card that waits above the composer.
//!
//! Every size, radius and weight is read off the web UI's own measured table (`scripts/ui-shot.mjs`),
//! not copied from the earlier spike: the card is `--r-lg` 12 with a 40 px head, a row is 33 px with
//! a 14 px lead, a number on the right and a 14 px chevron, and a running row wears a 2 px harness rule
//! and a 6 % tint. Motion is awui's: a body unfurls on the spring and its chevron turns with it, what
//! arrives fades up 6 px, a running call's glyph turns, and a waiting request carries one slow light
//! round its edge.

use crate::icons::Glyph;
use rune::{Color, El, GrowthSpec, LoopSpec, Transition, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize};

use crate::model::{AgentRun, DiffKind, DiffRow, FileChange, Kind, Plan, Process, Request, RequestKind, Status, Step, ToolCall, Turn};
use crate::theme::{self, Theme};
use crate::ui::{hairline, icon, icons};
use crate::appearance_ui;
use crate::State;
use crate::transcript_rows;
use crate::ui::chat_col;
use awui_view::computers::RunLink;

/// The glyph and the hue a kind's row wears (`tool-card.css`, "Tool rows by category").
fn kind_mark(kind: Kind, t: &Theme) -> (Glyph, Color) {
    match kind {
        Kind::Read => (icons::FILE, t.info),
        Kind::Search => (icons::SEARCH, t.info),
        Kind::Web => (icons::GLOBE, t.link),
        Kind::Edit => (icons::EDIT, t.orange),
        Kind::Write => (icons::FILE_PLUS, t.orange),
        Kind::Command => (icons::TERMINAL, t.muted),
        Kind::Test => (icons::FLASK, t.muted),
        Kind::Agent => (icons::AGENTS, t.thinking),
        Kind::Plan => (icons::PLAN, t.accent),
        Kind::Script => (icons::BRACES, t.muted),
        Kind::Mcp => (icons::TOOL, t.accent),
        Kind::Other => (icons::TOOL, t.accent),
    }
}

/// What a call only looked at takes the quieter ink; what changed or ran the project keeps the full one.
fn looks_only(kind: Kind) -> bool {
    matches!(kind, Kind::Read | Kind::Search | Kind::Web)
}

fn arrive() -> Transition {
    Transition::offset(0.0, 6.0).combined(Transition::opacity())
}

/// All the turns, one column, each arriving on its own. The live chat's list takes
/// [`transcript_rows::element`] instead (Rune's index-built lazy rows); this eager column
/// remains the demo transcript's own (`ui.rs::transcript`), whose turns have no record.
pub fn turns(s: &State) -> El {
    let mut col_ = col().key("turns").w_full().max_w(chat_col(s)).gap(appearance_ui::turn_gap(s)).growth(GrowthSpec::default());
    for turn_ in &s.turns {
        col_ = col_.child(turn(s, turn_));
    }
    col_.child(el().key("transcript-tail").w_full().h(8.0))
}

/// One whole part of a turn, drawn exactly as the eager column draws it. The virtual row's
/// builder calls this; the cards are never summarised by an approximate height.
pub(crate) fn part(s: &State, t: &Turn, which: transcript_rows::Part) -> El {
    let key = which.inner_key(t);
    let row = match which {
        transcript_rows::Part::Prompt => prompt(s, t),
        transcript_rows::Part::Process => t.process.as_ref().map_or_else(el, |p| process_card(s, t, p)),
        transcript_rows::Part::Plan => t.plan.as_ref().map_or_else(el, |plan| plan_card(s, t, plan)),
        transcript_rows::Part::Answer => answer(s, t),
        transcript_rows::Part::Files => edit_summary(s, t),
        transcript_rows::Part::Tail => el().key("transcript-tail").w_full().h(8.0),
    };
    // Find in chat paints this row's own words, inside the memo that builds them: `highlight_texts` never reaches a
    // cached subtree from outside, so the mark has to be part of the row the builder hands back.
    crate::find_ui::mark(s, row, &key)
}

fn turn(s: &State, t: &Turn) -> El {
    let mut body = col()
        .key(format!("turn-{}", t.id))
        .w_full()
        .gap(appearance_ui::process_gap(s))
        .growth(GrowthSpec::default())
        .child(prompt(s, t));
    if let Some(p) = &t.process {
        body = body.child(process_card(s, t, p));
    }
    if let Some(plan) = &t.plan {
        body = body.child(plan_card(s, t, plan));
    }
    if !t.answer.is_empty() {
        body = body.child(answer(s, t));
    }
    if !t.files.is_empty() && !t.running {
        body = body.child(edit_summary(s, t));
    }
    // Find in chat: the turn that holds a match is ringed a little outside its box, the current one brightly and the others faintly.
    body = match crate::find_ui::wash(s, &t.id) {
        2 => body.radius(12.0).outline(2.0, 8.0, s.theme.accent),
        1 => body.radius(12.0).outline(1.0, 8.0, s.theme.accent.alpha(0.35)),
        _ => body,
    };
    // The demo column builds one tree per turn, so one mark over it paints every part's words at once.
    let key = format!("turn-{}", t.id);
    crate::find_ui::mark(s, body, &key).transition(arrive()).transition_motion(theme::ENTER, theme::LEAVE)
}

// --------------------------------------------------------------------- prompt

/// The prompt's bubble, right-aligned, and under it the meta row: when it was sent and what you can
/// do with it (retry, edit, copy, link). The actions sit on the quiet ink and brighten on hover.
fn prompt(s: &State, t: &Turn) -> El {
    let th = &s.theme;
    let branch = s.can_branch(t);
    let can_edit = branch && s.transcript.editing.is_none();
    let bubble = row().key(format!("prompt-bubble-row-{}", t.id)).w_full().justify_end().child(
        col()
            .key(format!("bubble-{}", t.id))
            .max_w(640.0)
            .px(16.0)
            .py(10.0)
            .radius(14.0)
            .fill(th.bubble())
            .border(1.0, th.hairline_strong())
            .child(text(t.prompt.as_str()).font(appearance_ui::scale_text(theme::body(), s.appearance.text_scale)).color(th.text).wrap()),
    );
    let meta = row()
        .key(format!("meta-{}", t.id))
        .w_full()
        .justify_end()
        .center_y()
        .gap(2.0)
        .child(text(t.time.as_str()).font(theme::label()).color(th.muted))
        .child(el().w(8.0))
        .children(branch.then(|| ghost_icon(format!("retry-{}", t.id), icons::UNDO, "Retry", th)
            .key(format!("retry-{}-handle-{}", t.id, s.retry_count(&t.id)))
            .rotate(if s.retry_count(&t.id) > 0 { -std::f32::consts::PI } else { 0.0 })
            .motion(theme::PRESS)
            .on_press({ let id = t.id.clone(); move |s: &mut State| s.retry_prompt(&id) })))
        .children(can_edit.then(|| ghost_icon(format!("edit-{}", t.id), icons::EDIT, "Edit", th).on_press({ let t = t.clone(); move |s: &mut State| s.start_prompt_edit(&t) })))
        .child(copy_icon(s, format!("copy-{}", t.id), icons::COPY, "Copy message", "Copied", t.prompt.clone()))
        .child(copy_icon(s, format!("link-{}", t.id), icons::LINK, "Copy prompt link", "Link copied", s.copy_prompt_link(t)));
    // The prompt's own pictures, numbered, above the bubble they came with; the count line says
    // how many the server no longer lists, exactly as the web's `bubble-images` does.
    let (images, image_count) = crate::image_store::prompt_images(s, &t.id);
    let mut stack = col().w_full().gap(4.0);
    if let Some(thumbs) = crate::image_store::thumbs(s, &t.id, &images, chat_col(s), crate::image_store::Place::Prompt) { stack = stack.child(thumbs); }
    if let Some(edit) = s.transcript.editing.as_ref().filter(|edit| edit.id == t.id) {
        stack = stack.child(bubble).child(prompt_editor(s, edit));
        if let Some(count) = crate::image_store::count_line(s, &t.id, &images, image_count) { stack = stack.child(row().w_full().justify_end().child(count)); }
        return stack;
    }
    stack = stack.child(bubble);
    if let Some(count) = crate::image_store::count_line(s, &t.id, &images, image_count) { stack = stack.child(row().w_full().justify_end().child(count)); }
    stack.child(meta)
}

/// A 32 px ghost button with a 16 px mark (`.ghost-icon`: 8 px radius, a hover wash).
fn ghost_icon(key: String, path: Glyph, label: &str, t: &Theme) -> El {
    el()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .size(32.0, 32.0)
        .radius(8.0)
        .hover(t.hover())
        .center()
        .child(icon("glyph", path, 16.0, t.muted))
}

/// A CopyButton's native equivalent: the clipboard's acceptance swaps the glyph and accessible name
/// for 1.5 s, then it returns. Another copy supersedes the last one; the OS failure is not called Copied.
pub(crate) fn copy_icon(s: &State, key: String, path: Glyph, label: &str, done: &str, content: String) -> El {
    let t = &s.theme;
    let feedback = s.copy_state(&key);
    let name = s.copy_button_label(&key, label, done);
    let control = ghost_icon(key.clone(), if feedback == Some(false) { icons::X } else if feedback == Some(true) { icons::CHECK } else { path }, &name, t)
        .on_press(move |_s: &mut State, tx: &mut rune::Tx| {
            let key = key.clone();
            tx.copy_then(content.clone(), move |s: &mut State, result, _tx| s.copy_feedback(key, result.is_ok()));
        });
    match feedback {
        // The icon checks in with the same entrance spring; reduced motion leaves a plain semantic swap.
        Some(_) => control.transition(Transition::scale(0.85).combined(Transition::opacity())).transition_motion(theme::ENTER, theme::LEAVE),
        None => control,
    }
}

/// The prompt editor replaces only the bubble's actions, not its already-recorded message.
fn prompt_editor(s: &State, edit: &crate::prompt_actions::PromptEdit) -> El {
    let th = &s.theme;
    let editing = edit.id.clone();
    let field = rune_kit::TextInput::new(&edit.draft)
        .label("Edit message")
        .on_edit(|s: &mut State| {
            let Some(edit) = s.transcript.editing.as_mut() else { return &mut s.draft };
            &mut edit.draft
        })
        .on_submit(|s: &mut State, _tx: &mut rune::Tx| {
            s.submit_prompt_edit();
        })
        .build(&s.kit)
        .key(format!("prompt-editor-{editing}"))
        .on_escape(|s: &mut State, _tx: &mut rune::Tx| s.cancel_prompt_edit());
    let mut foot = row().w_full().gap(8.0).center_y();
    if s.session.is_some() {
        foot = foot.child(crate::controls::switch(s, format!("undo-files-{editing}"), edit.undo_files, "Undo file changes from here too", |s: &mut State| {
            if let Some(edit) = s.transcript.editing.as_mut() { edit.undo_files = !edit.undo_files; }
        })).child(text("Undo file changes from here too").font(theme::label()).color(th.muted));
    }
    let note = if s.session.as_ref().is_some_and(|session| session.capability("supportsRewind")) {
        "Replaces this message and everything after it"
    } else {
        "Sends as a new branch; this chat stays as it is"
    };
    col().key(format!("prompt-edit-wrap-{editing}")).w_full().px(12.0).py(10.0).radius(14.0).fill(th.card()).border(1.0, th.hairline_strong()).gap(8.0)
        .child(field)
        .child(foot.child(el().grow(1.0))
            .children(s.session.is_none().then(|| text(note).font(theme::label()).color(th.muted)))
            .child(button(th, "cancel-edit", "Cancel", Tone::Quiet, |s: &mut State| s.cancel_prompt_edit()))
            .child(button(th, "send-edit", if edit.busy { "Sending…" } else { "Send" }, Tone::Primary, |s: &mut State| s.submit_prompt_edit())))
}

// --------------------------------------------------------------------- process

/// The run's card: one head ("Worked for 1s · Used 8 tools"), a chevron that turns with the body's
/// spring, and when open one row per call, edge to edge, divided by hairlines.
fn process_card(s: &State, t: &Turn, p: &Process) -> El {
    let th = &s.theme;
    let key = format!("proc-{}", p.id);
    let open = s.is_open(&key) || p.live;

    let mut head = row()
        .key(format!("{key}-head"))
        .w_full()
        .h((40.0 * s.appearance.text_scale).round())
        .pl(10.0)
        .pr(12.0)
        .gap(10.0)
        .center_y()
        .role("button")
        .label(format!("{}, used {} tools", p.label, p.tool_count()))
        .expanded(open)
        .focusable(true)
        .hover(th.hover());
    if !p.live {
        let toggle_key = key.clone();
        head = head.on_press(move |st: &mut State, _tx: &mut rune::Tx| { st.toggle(&toggle_key); });
    }
    if !open {
        head = head.child(kind_stack(s, t, p));
    }
    head = head.child(text(p.label.as_str()).key("label").font(theme::heading()).color(th.text));
    if p.tool_count() > 0 {
        head = head.child(text(format!("·  Used {} {}", p.tool_count(), if p.tool_count() == 1 { "tool" } else { "tools" })).key("count").font(theme::small()).color(th.muted));
    }
    head = head.child(el().key("spacer").grow(1.0));
    if p.live {
        // The run's one sign of life sits at the head's end, beside the chevron (the rows carry their own).
        head = head.child(working_rays(th, true));
    }
    head = head.child(chevron(format!("{key}-chev"), open, th, true));

    let style = crate::appearance_ui::tool_style(s);
    let line_skin = !matches!(style, awui_client::ToolStyle::Cards);
    let mut card = col()
        .key(key.clone())
        .w_full()
        .growth(GrowthSpec::default())
        .child(head);
    if !line_skin {
        card = card.radius(12.0).clip_rounded(12.0).fill(th.card()).border(1.0, th.hairline());
    }
    if matches!(style, awui_client::ToolStyle::Zen) {
        card = card.pl(13.0).child(el().absolute(2.0, 0.0).w(1.0).h_full().fill(th.hairline()));
    }
    card = card.child(fold_body(s, &key, open, None, || {
        // A run can hold hundreds of calls; mount its tail until the person asks for all of
        // them, so one open card never lays out a whole run on every frame.
        let total = p.steps.len();
        let all_key = format!("{key}-all");
        let all = s.is_open(&all_key);
        let start = if total > VISIBLE_STEPS && !all { total - VISIBLE_STEPS } else { 0 };
        let mut body = col().key(format!("{key}-steps")).w_full().growth(GrowthSpec::default());
        if start > 0 {
            let toggle = all_key.clone();
            let label = format!("Show {start} earlier {}", if start == 1 { "call" } else { "calls" });
            body = body.child(hairline(th)).child(
                row().key(format!("{key}-more")).w_full().h(36.0).px(12.0).gap(8.0).center_y().role("button").label(label.clone()).focusable(true).hover(th.hover())
                    .on_press(move |st: &mut State| st.toggle(&toggle))
                    .child(icon("more", icons::CHEVRON_DOWN, 13.0, th.muted))
                    .child(text(label).font(theme::label()).color(th.muted)),
            );
        }
        for (i, step) in p.steps.iter().enumerate().skip(start) {
            if !line_skin { body = body.child(hairline(th)); }
            body = body.child(step_row(s, t, p, i, step));
        }
        if all && total > VISIBLE_STEPS {
            let toggle = all_key.clone();
            body = body.child(hairline(th)).child(
                row().key(format!("{key}-fewer")).w_full().h(36.0).px(12.0).gap(8.0).center_y().role("button").label("Show fewer calls").focusable(true).hover(th.hover())
                    .on_press(move |st: &mut State| st.toggle(&toggle))
                    .child(icon("fewer", icons::CHEVRON_DOWN, 13.0, th.muted))
                    .child(text("Show fewer calls").font(theme::label()).color(th.muted)),
            );
        }
        body
    }));
    card
}

/// An open run mounts at most this many step rows until asked for the rest.
const VISIBLE_STEPS: usize = 40;

/// A chevron that turns on the quick fold spring (`fold-chevron`): a vector path rotated, never a scaled glyph.
/// `down_when_closed` is the card's own (down closed, up open); a row's chevron is the same turn.
fn chevron(key: String, open: bool, t: &Theme, quiet: bool) -> El {
    let ink = if quiet { t.muted.alpha(0.7) } else { t.text_2 };
    el()
        .key(key)
        .size(14.0, 14.0)
        .rotate(if open { std::f32::consts::PI } else { 0.0 })
        .motion(if open { theme::SPRING } else { theme::FOLD_CLOSE })
        .child(icon("g", icons::CHEVRON_DOWN, 14.0, ink))
}

/// A fold's body: the wrapper stays mounted while shut at zero height, so opening glides up
/// from it and closing glides back down on its own spring, even inside a virtual row (whose
/// measured height then follows the glide instead of snapping). The contents mount only while
/// open and enter on the web's unfurl (a 10 px rise on `--spring`, a fade on the quick enter
/// clock); closing unmounts them on the shut curve while the wrapper glides back. The parent
/// must clip. The wrapper always glides: inside a step row the row carries its own fold glide
/// too (both on the same spring, in parallel), or the row's stack would pace this wrapper —
/// a plain child of the row — at its streaming velocity cap and tall folds would crawl.
fn fold_body(s: &State, key: &str, open: bool, inset: Option<(f32, f32, f32)>, contents: impl FnOnce() -> El) -> El {
    let t = &s.theme;
    let mut body = col()
        .key(format!("{key}-body"))
        .w_full()
        .clip_rounded(12.0)
        .h(if open { f32::NAN } else { 0.0 })
        .fold_glide(if open { theme::SPRING } else { theme::FOLD_CLOSE });
    if open {
        let mut inner = col().w_full().gap(5.0).transition(Transition::offset(0.0, -10.0).combined(Transition::opacity())).transition_motion(theme::SPRING_ANIM, theme::LEAVE).transition_opacity_motion(theme::ENTER, theme::LEAVE);
        if inset.is_none() {
            inner = inner.padding(10.0).pb(12.0);
        }
        body = body.child(inner.child(contents()));
    } else if let Some((x, y, w)) = inset {
        body = body.child(el().w(w).h(y).pl(x));
    }
    body
}

/// The head's icon stack (`tool-kinds.ts`'s `iconStack` over the turn's own items): one bare glyph per kind the run used,
/// first use first, in the quiet `--cat-run` ink so the stack reads as a summary rather than a second row of leads; an MCP
/// server is a tinted monogram square, since its hue is what tells two servers apart; "+N" counts the rest. A demo scene
/// has no record behind its turns, so its drawn calls stand in.
fn kind_stack(s: &State, t: &Turn, p: &Process) -> El {
    use awui_view::tool_kinds::{icon_stack, monogram, server_hue, tool_kinds, ToolKindChip};
    let th = &s.theme;
    let chips = match s.source.iter().find(|web| web.id == t.id) {
        Some(web) => tool_kinds(&[web.process.as_slice(), web.work_after.as_slice()].concat()),
        None => p.kinds().into_iter().map(|kind| {
            let category = match kind {
                Kind::Read => "read", Kind::Search => "search", Kind::Web => "web", Kind::Edit => "edit", Kind::Write => "write",
                Kind::Command | Kind::Test => "command", Kind::Agent => "agent", Kind::Plan | Kind::Script | Kind::Mcp | Kind::Other => "other",
            };
            ToolKindChip { key: format!("{kind:?}"), category: category.into(), server: None, test: (kind == Kind::Test).then_some(true), plan: (kind == Kind::Plan).then_some(true), script: (kind == Kind::Script).then_some(true) }
        }).collect(),
    };
    let stack = icon_stack(&chips, 3);
    // It arrives by fading in: the label beside it glides to its new place at the same time, and a stack that
    // popped in at full strength showed through the label for the first frames of every fold.
    let mut out = row().key("kinds").gap(1.0).center_y().transition(Transition::opacity()).transition_motion(theme::ENTER, theme::LEAVE);
    for (i, chip) in stack.shown.iter().enumerate() {
        out = out.child(match &chip.server {
            Some(server) => {
                let hue = match server_hue(server) { 0 => th.accent, 1 => th.ok, 2 => th.warn, _ => th.thinking };
                el().key(format!("k{i}")).size(18.0, 18.0).radius(4.0).center().fill(hue.alpha(0.25))
                    .child(text(monogram(server)).font(rune::TextStyle::new(10.0, 600.0).lh(12.0)).color(th.text))
            }
            None => el().key(format!("k{i}")).size(18.0, 20.0).center().child(icon("g", chip_glyph(chip), 14.0, th.muted)),
        });
    }
    if stack.more > 0 {
        out = out.child(text(format!("+{}", stack.more)).key("more").font(rune::TextStyle::new(11.0, 500.0).lh(14.0)).color(th.muted).pl(3.0));
    }
    out
}

/// A chip's glyph, by the same rule as a row's lead: the flags first (a test run, a plan, a script), then the category.
fn chip_glyph(chip: &awui_view::tool_kinds::ToolKindChip) -> Glyph {
    if chip.test == Some(true) { return icons::FLASK; }
    if chip.plan == Some(true) { return icons::PLAN; }
    if chip.script == Some(true) { return icons::BRACES; }
    match chip.category.as_str() {
        "read" => icons::FILE,
        "search" => icons::SEARCH,
        "fetch" | "web" => icons::GLOBE,
        "edit" => icons::EDIT,
        "write" => icons::FILE_PLUS,
        "command" => icons::TERMINAL,
        "agent" => icons::AGENTS,
        _ => icons::TOOL,
    }
}

/// The run's sign of life: eight rays that turn slowly (`rays`), still when motion is reduced.
fn working_rays(t: &Theme, spinning: bool) -> El {
    let mark = crate::ui::icon("rays", icons::RAYS, 16.0, t.accent);
    if spinning { mark.looping(LoopSpec::rotation(2.6)) } else { mark }
}

fn step_row(s: &State, t: &Turn, p: &Process, i: usize, step: &Step) -> El {
    match step {
        Step::Tool(call) => tool_row(s, t, p, call),
        Step::Thought { id, text: body, secs } => thought_row(s, id, body, *secs, p.live && i + 1 == p.steps.len()),
        Step::Agents { id, title, runs, .. } => agents_block(s, id, title, runs),
        Step::Waiting { id, text: body } => waiting_row(s, id, body),
        Step::Settled { id, text: body, approved } => settled_row(s, id, body, *approved, i),
    }
}

/// One call: lead glyph | verb + target | fact | chevron. A running row wears the rule and the tint;
/// a failed one a danger glyph and, opened, its reason.
fn tool_row(s: &State, t: &Turn, _p: &Process, c: &ToolCall) -> El {
    let th = &s.theme;
    let key = format!("call-{}", c.id);
    let open = s.is_open(&key);
    let (path, ink) = kind_mark(c.kind, th);
    // The lead is always the kind's own mark; liveness and failure are the row's end, never its lead.
    let lead = match c.monogram {
        Some(m) => monogram(m, th),
        None => icon("lead", path, if matches!(crate::appearance_ui::tool_style(s), awui_client::ToolStyle::Zen) { 13.0 } else { 14.0 }, ink),
    };
    let quiet = looks_only(c.kind);
    let matching = s.find_hit.as_ref().is_some_and(|hit| matches!(hit, crate::find_exact::Target::Call { call_id, .. } if call_id == &c.id));
    let mut sentence = row().key("sentence").grow(1.0).min_w(0.0).gap(5.0).center_y().child(
        text(c.verb.as_str())
            .font(theme::small())
            .color(if quiet { th.text_2 } else { th.text })
            .truncate(),
    );
    if !c.target.is_empty() {
        sentence = sentence.child(
            text(c.target.as_str())
                .font(if quiet { theme::mono_small_plain() } else { theme::mono_target() })
                .color(if quiet { th.text_2 } else { th.text })
                .truncate(),
        );
    }
    if !c.tail.is_empty() {
        sentence = sentence.child(text(c.tail.as_str()).font(theme::small()).color(th.muted).truncate());
    }
    if c.status == Status::Failed && !c.error.is_empty() {
        // The reason shares the sentence's line, in the row's one muted ink.
        sentence = sentence.child(text(c.error.lines().next().unwrap_or("")).font(theme::small()).color(th.muted).truncate());
    }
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
        .label(format!("{} {}", c.verb, c.target))
        .expanded(open)
        .focusable(c.has_body() || true)
        .hover(th.hover())
        .child(el().w(14.0).h(14.0).child(lead))
        .child(sentence);
    if !c.fact.is_empty() {
        head = head.child(fact_text(c, th));
    }
    // The status column: a turning mark while it runs, one small muted mark once it failed, nothing when done.
    // A fixed 14 px slot, so every row's chevron keeps one column whatever its status is.
    if !matches!(crate::appearance_ui::tool_style(s), awui_client::ToolStyle::Zen) {
        head = head.child(el().key("status").size(14.0, 14.0).center().child(match c.status {
            Status::Running => working_rays(th, true),
            Status::Failed => icon("failed", icons::ALERT_CIRCLE, 12.0, th.muted),
            Status::Done => el(),
        }));
    }
    // Every row opens, as the web's do: a call with no output yet shows its own sentence in full.
    let toggle_key = key.clone();
    head = head
        .on_press(move |st: &mut State, _tx: &mut rune::Tx| { st.toggle(&toggle_key); })
        .child(chevron(format!("{key}-chev"), open, th, true));

    let mut r = col().key(key.clone()).w_full().growth(GrowthSpec::default());
    if matching {
        // Exact find paints the matching row itself rather than merely washing its whole turn.
        r = r.radius(4.0).outline(1.0, 2.0, th.accent.alpha(0.55));
    }
    if !matches!(crate::appearance_ui::tool_style(s), awui_client::ToolStyle::Zen) && c.status == Status::Running {
        r = r.fill(th.accent.alpha(0.06));
    }
    r = r.child(head);
    if c.status == Status::Running {
        // The harness rule: 2 px down the row's left edge, the one place a live call is marked twice.
        r = r.child(el().key("rule").absolute(0.0, 0.0).w(2.0).h(appearance_ui::tool_row_height(s)).fill(th.accent));
    }
    r = r.fold_glide(if open { theme::SPRING } else { theme::FOLD_CLOSE });
    r = r.child(fold_body(s, &key, open, None, || crate::tool_body::body(s, t, c)));
    r
}

/// A row's number on the right. A diff's "+3 −2" is two colours; every other fact is one quiet string.
fn fact_text(c: &ToolCall, t: &Theme) -> El {
    if c.fact.starts_with('+') || c.fact.starts_with('−') {
        let mut r = row().key("fact").gap(6.0).center_y();
        for part in c.fact.split(' ') {
            let ink = if part.starts_with('+') { t.ok } else { t.danger };
            r = r.child(text(part).font(theme::mono_small_plain()).color(ink));
        }
        return r;
    }
    let ink = t.muted;
    text(c.fact.as_str()).font(theme::small()).color(ink)
}

/// An MCP server's mark: its monogram on a tile.
fn monogram(c: char, t: &Theme) -> El {
    el()
        .key("mono")
        .size(14.0, 14.0)
        .radius(3.5)
        .center()
        .fill(t.accent.alpha(0.22))
        .child(text(c.to_string()).font(theme::monogram()).color(t.text_2))
}

/// What an opened fixture call shows: its diff, else its output, with a failed call's reason first.
#[allow(dead_code)]
fn call_body(s: &State, c: &ToolCall) -> El {
    let th = &s.theme;
    let mut b = col()
        .key("body")
        .w_full()
        .pl(34.0)
        .pr(12.0)
        .pb(10.0)
        .gap(8.0)
        .transition(Transition::offset(0.0, -10.0).combined(Transition::opacity()))
        .transition_motion(theme::FOLD_SPRING, theme::FOLD_CLOSE);
    if !c.error.is_empty() && c.error.lines().count() > 1 {
        b = b.child(text(c.error.as_str()).font(theme::mono_small_plain()).color(th.muted).wrap());
    }
    if !c.diff.is_empty() {
        b = b.child(diff(th, &c.diff));
    } else if !c.output.is_empty() {
        b = b.child(output_block(th, &c.output));
    } else if c.error.is_empty() {
        b = b.child(text(if c.status == Status::Running { "Running…" } else { "No output" }).font(theme::small()).color(th.muted));
    }
    b
}

/// A labelled CopyButton for a JSON or output sheet: it uses the same confirmed feedback as a ghost copy icon.
pub(crate) fn copy_text_button(s: &State, key: String, label: &str, done: &str, content: String) -> El {
    let t = &s.theme;
    let shown = s.copy_button_label(&key, label, done);
    row().key(format!("text-{key}")).role("button").label(shown.clone()).focusable(true).h(28.0).px(12.0).radius(14.0).center_y().fill(t.hover()).hover(t.active()).motion(theme::SPRING)
        .on_press(move |_s: &mut State, tx: &mut rune::Tx| {
            let key = key.clone();
            tx.copy_then(content.clone(), move |s: &mut State, result, _tx| s.copy_feedback(key, result.is_ok()));
        })
        .child(text(shown).font(theme::small()).color(t.muted))
}

/// Head and tail plus a sheet opener and Copy. An output of forty lines already fits completely.
pub(crate) fn output_block_with_action(s: &State, c: &ToolCall, out: &str) -> El {
    let t = &s.theme;
    let mut wrap = col().key("output-wrap").w_full().gap(1.0);
    let lines = out.lines().count();
    let head = lines.min(20);
    let tail = lines.saturating_sub(head + 20);
    for (i, line) in out.lines().take(head).enumerate() {
        wrap = wrap.child(output_line(t, &format!("out-head-{i}"), line));
    }
    if tail > 0 {
        wrap = wrap.child(text(format!("… {tail} lines omitted in this row")).key("output-cut").font(theme::label()).color(t.muted));
        for (i, line) in out.lines().skip(lines - 20).enumerate() {
            wrap = wrap.child(output_line(t, &format!("out-tail-{i}"), line));
        }
    }
    if out.is_empty() {
        return col().key("output-block").w_full().radius(8.0).clip_rounded(8.0).fill(t.code_bg()).px(10.0).py(8.0).child(text("No output yet").font(theme::small()).color(t.muted));
    }
    // Copy and the full-output sheet sit at the box's top right as icon buttons, so the
    // output itself keeps the whole width and the box reads compact.
    let mut head = row().key("output-actions").w_full().gap(4.0).center_y().child(el().grow(1.0));
    head = head.child(copy_icon(s, format!("output-copy-{}", c.id), icons::COPY, "Copy output", "Copied", out.to_string()));
    if tail > 0 {
        let oid = c.id.clone();
        head = head.child(crate::ui::icon_button(format!("output-open-{oid}"), icons::EXPAND, "Show full output", t.muted, t).on_press(move |s: &mut State| s.output_full = Some(oid.clone())));
    }
    col().key("output-block").w_full().radius(8.0).clip_rounded(8.0).fill(t.code_bg()).px(10.0).py(8.0).gap(6.0).child(head).child(wrap)
}

fn output_line(t: &Theme, key: &str, line: &str) -> El {
    text(if line.is_empty() { " " } else { line }).key(key.to_string()).font(theme::mono_small_plain()).color(t.text_2).wrap()
}

#[allow(dead_code)]
pub(crate) fn output_block(t: &Theme, out: &str) -> El {
    let mut block = col().w_full().radius(8.0).clip_rounded(8.0).fill(t.code_bg()).px(10.0).py(8.0).gap(1.0);
    for (i, line) in out.lines().take(40).enumerate() {
        block = block.child(text(if line.is_empty() { " " } else { line }).key(format!("o{i}")).font(theme::mono()).color(t.text_2).truncate());
    }
    block
}

/// A diff with its two number columns: a hunk header in the info hue, additions and removals tinted
/// edge to edge, the sign in the gutter.
pub(crate) fn diff(t: &Theme, rows: &[DiffRow]) -> El {
    let mut block = col().key("diff").w_full().radius(8.0).clip_rounded(8.0).fill(t.code_bg()).py(4.0);
    for (i, r) in rows.iter().enumerate() {
        let (bg, fg, sign) = match r.kind {
            DiffKind::Add => (t.ok.alpha(0.12), t.ok, "+"),
            DiffKind::Remove => (t.danger.alpha(0.12), t.danger, "−"),
            DiffKind::Hunk => (Color::TRANSPARENT, t.info, ""),
            DiffKind::Context => (Color::TRANSPARENT, t.text_2, " "),
        };
        let num = |n: u32| if n == 0 { String::new() } else { n.to_string() };
        let mut line = row().key(format!("d{i}")).w_full().px(10.0).gap(8.0).fill(bg).center_y();
        if r.kind == DiffKind::Hunk {
            line = line.child(text(r.text.as_str()).font(theme::mono_small_plain()).color(fg).truncate());
        } else {
            line = line
                .child(el().w(26.0).child(text(num(r.old)).font(theme::mono_small_plain()).color(t.faint())))
                .child(el().w(26.0).child(text(num(r.new)).font(theme::mono_small_plain()).color(t.faint())))
                .child(el().w(10.0).child(text(sign).font(theme::mono_small_plain()).color(fg)))
                .child(text(if r.text.is_empty() { " " } else { r.text.as_str() }).font(theme::mono()).color(fg).truncate());
        }
        block = block.child(line);
    }
    block
}

fn thought_row(s: &State, id: &str, body: &str, secs: f32, streaming: bool) -> El {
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

/// A delegation: one head ("Ran 2 agents: scout, worker", how many finished) that opens onto a nested
/// group, one row per run with its name as a chip, its task, and what it cost.
fn agents_block(s: &State, id: &str, title: &str, runs: &[AgentRun]) -> El {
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

fn waiting_row(s: &State, id: &str, body: &str) -> El {
    let th = &s.theme;
    row()
        .key(format!("waiting-{id}"))
        .w_full()
        .min_h(appearance_ui::tool_row_height(s))
        .pl(10.0)
        .pr(12.0)
        .py(5.0)
        .gap(10.0)
        .center_y()
        .child(el().w(14.0).h(14.0).center().child(el().size(7.0, 7.0).radius(3.5).fill(th.warn).looping(crate::pulse())))
        .child(text(body).font(theme::small()).color(th.text_2).truncate())
}

fn settled_row(s: &State, id: &str, body: &str, approved: bool, _i: usize) -> El {
    let th = &s.theme;
    let ink = if approved { th.ok } else { th.danger };
    row()
        .key(format!("settled-{id}"))
        .w_full()
        .min_h(33.0)
        .pl(10.0)
        .pr(12.0)
        .py(5.0)
        .gap(10.0)
        .center_y()
        .child(el().w(14.0).h(14.0).child(icon("lead", if approved { icons::CHECK } else { icons::X }, 14.0, ink)))
        .child(text(body).font(theme::small()).color(th.text_2).truncate())
}

// ---------------------------------------------------------------------- answer

/// The answer's Markdown, then the three quiet actions under it (copy, the turn as Markdown, more).
fn answer(s: &State, t: &Turn) -> El {
    let th = &s.theme;
    let find_key = format!("find-ans-{}", t.id);
    let marks = crate::find_ui::Marks { current: crate::find_ui::holds_answer(s, &t.id), key: &find_key };
    let body = crate::ui::markdown_part(s, 0, 0, t.answer.as_str(), t.running, Some(marks));
    let hover = t.id.clone();
    let mut col_ = col().key(format!("ans-{}", t.id)).w_full().gap(8.0).child(body);
    if !t.answer_streaming && !t.answer.trim().is_empty() {
        let timing = s.source.iter().find(|web| web.id == t.id).and_then(crate::timeline_ui::turn_hover);
        if s.answer_hover.as_deref() == Some(t.id.as_str()) {
            if let Some(timing) = timing {
                col_ = col_.child(text(timing).key("answer-time-hover").font(theme::label()).color(th.muted));
            }
        }
        col_ = col_.child(
            row()
                .key("answer-actions")
                .gap(2.0)
                .on_hover_change(move |s: &mut State, inside: bool, _tx: &mut rune::Tx| {
                    s.answer_hover = inside.then(|| hover.clone());
                })
                .child(copy_icon(s, format!("ac-{}", t.id), icons::COPY, "Copy reply", "Copied", t.answer.clone()))
                .children(s.copy_turn_markdown(&t.id).map(|markdown| copy_icon(s, format!("am-{}", t.id), icons::FILE, "Copy turn as Markdown", "Turn copied", markdown)))
                .child(ghost_icon(format!("ax-{}", t.id), icons::MORE, "More actions for this reply", th).on_press({ let id = t.id.clone(); move |s: &mut State| s.turn_menu = Some((false, id.clone())) })),
        );
    }
    col_
}

/// The plan the agent proposed: a labelled card with the title large, the steps numbered, and the two
/// answers a person can give (Revise, Implement).
fn plan_card(s: &State, t: &Turn, p: &Plan) -> El {
    let th = &s.theme;
    let mut list = col().w_full().gap(5.0);
    for (i, item) in p.items.iter().enumerate() {
        list = list.child(
            row()
                .key(format!("plan-{i}"))
                .w_full()
                .gap(10.0)
                .child(el().w(22.0).child(text(format!("{}.", i + 1)).font(theme::body()).color(th.muted)))
                .child(text(item.replace('`', "")).font(theme::body()).color(th.text).wrap()),
        );
    }
    col()
        .key(format!("plan-{}", t.id))
        .w_full()
        .px(16.0)
        .pt(12.0)
        .pb(12.0)
        .gap(8.0)
        .radius(14.0)
        .fill(th.card())
        .border(1.0, th.hairline())
        .child(
            row()
                .gap(7.0)
                .center_y()
                .child(icon("plan", icons::PLAN, 13.0, th.accent))
                .child(text("PLAN").font(rune::TextStyle::new(11.0, 700.0).lh(14.0)).color(th.accent)),
        )
        .child(text(p.title.as_str()).font(rune::TextStyle::new(22.0, 700.0).lh(28.0)).color(th.text))
        .child(list)
        .children((!s.working && s.requests.is_empty() && s.transcript.busy.is_none() && s.turns.last().is_some_and(|last| last.id == t.id)).then(|| {
            row()
                .w_full()
                .gap(8.0)
                .pt(6.0)
                .justify_end()
                .child(button(th, "revise", "Revise", Tone::Outline, |s: &mut State| s.add_to_draft("About the plan: ")))
                .child(button_tx(th, "implement", "Implement", Tone::Primary, |s: &mut State, tx: &mut rune::Tx| {
                    s.draft = rune::TextEdit::new(crate::prompt_actions::IMPLEMENT_TEXT);
                    s.draft.focused = true;
                    s.send_mode(crate::composer_send::SendMode::Normal, tx);
                }))
        }))
}

/// "Edited 2 files +7 −2" with a Review button and one row per file: the directory dim, the name firm.
fn edit_summary(s: &State, t: &Turn) -> El {
    let workspace = s.workspace_path.as_str();
    let th = &s.theme;
    let added: u32 = t.files.iter().map(|f| f.added).sum();
    let removed: u32 = t.files.iter().map(|f| f.removed).sum();
    let head = row()
        .w_full()
        .h(38.0)
        .pl(10.0)
        .pr(8.0)
        .gap(8.0)
        .center_y()
        .child(icon("lead", icons::EDIT, 14.0, th.orange))
        .child(text(format!("Edited {} {}", t.files.len(), if t.files.len() == 1 { "file" } else { "files" })).font(theme::heading()).color(th.text))
        .child(counts(added, removed, th))
        .child(el().grow(1.0))
        .child(
            crate::ripple::on(
                Button::new("Review")
                    .on_press(|s: &mut State| s.open_review())
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Small)
                    .build(&s.kit)
                    .key(format!("review-{}", t.id)),
                &format!("review-{}", t.id),
                8.0,
                th.text,
                0.12,
            ),
        );
    let mut card = col()
        .key(format!("files-{}", t.id))
        .w_full()
        .radius(12.0)
        .clip_rounded(12.0)
        .fill(th.card())
        .border(1.0, th.hairline())
        .child(head);
    for (i, f) in t.files.iter().enumerate() {
        card = card.child(file_row(th, i, f, workspace));
    }
    card
}

fn counts(added: u32, removed: u32, t: &Theme) -> El {
    let mut r = row().gap(6.0).center_y();
    if added > 0 {
        r = r.child(text(format!("+{added}")).font(theme::mono_small_plain()).color(t.ok));
    }
    if removed > 0 {
        r = r.child(text(format!("−{removed}")).font(theme::mono_small_plain()).color(t.danger));
    }
    r
}

fn file_row(t: &Theme, i: usize, f: &FileChange, workspace: &str) -> El {
    let absolute = format!("{}{}", f.dir, f.name);
    let relative = awui_view::words::relative_path(&absolute, workspace);
    let (dir, name) = relative.rsplit_once('/').map_or(("", relative.as_ref()), |(dir, name)| (&relative[..dir.len() + 1], name));
    row()
        .key(format!("file-{i}"))
        .w_full()
        .h(33.0)
        .pl(10.0)
        .pr(12.0)
        .gap(10.0)
        .center_y()
        .hover(t.hover())
        .role("button")
        .label(format!("Review {}", f.name))
        .focusable(true)
        .on_press(|s: &mut State| s.open_review())
        .child(icon("lead", icons::FILE, 14.0, t.muted))
        .child(text(dir).font(theme::mono_small_plain()).color(t.muted))
        .child(text(name).font(theme::mono_target()).color(t.text).truncate())
        .child(el().grow(1.0))
        .child(counts(f.added, f.removed, t))
}

// -------------------------------------------------------------------- requests

/// The request card that stands above the composer: a still status line (the amber dot, "Waiting for
/// approval", the wait, Stop), the question in 16 px, what it is about in mono, and its answers. The
/// card carries one slow light round its edge, the only thing left moving while a person is the
/// bottleneck.
pub fn request_card(s: &State, r: &Request) -> El {
    let th = &s.theme;
    let id = r.id.clone();
    // A question's "(1/2)" rides in the status line as a chip ("1 of 2"), off the question itself.
    let split = match r.kind {
        RequestKind::Question { .. } | RequestKind::Text { .. } | RequestKind::Editor | RequestKind::Form => awui_view::questions::split_step(&r.title),
        RequestKind::Approval => awui_view::questions::SplitStep { text: r.title.clone(), step: None },
    };
    let head = row()
        .key("req-strip")
        .w_full()
        .min_h(22.0)
        .gap(8.0)
        .center_y()
        .child(el().w(6.0).h(6.0).radius(3.0).fill(th.warn))
        .child(
            text(match r.kind {
                RequestKind::Approval => "Waiting for approval",
                RequestKind::Question { .. } | RequestKind::Text { .. } | RequestKind::Editor | RequestKind::Form => "Waiting for your answer",
            })
            .font(TextStyleHelper::strip())
            .color(th.warn),
        )
        .children(split.step.as_ref().map(|step| {
            // `.approval-chip`: a quiet pill on the hover wash.
            row().key("req-step").px(7.0).py(1.0).radius(999.0).fill(th.hover())
                .child(text(step.as_str()).font(rune::TextStyle::new(11.0, 600.0).lh(15.0)).color(th.text_2))
        }))
        .child(text(format!("{}s", r.waited)).font(theme::label()).color(th.muted))
        .child(el().grow(1.0))
        .child(
            row()
                .key("req-stop")
                .role("button")
                .label("Stop the run instead of answering")
                .focusable(true)
                .h(32.0)
                .px(10.0)
                .gap(6.0)
                .radius(8.0)
                .center_y()
                .hover(th.danger.alpha(0.10))
                .motion(theme::PRESS)
                .on_press({ let id = r.id.clone(); move |s: &mut State| s.stop_request_run(&id) })
                .child(icon("stop", icons::STOP, 12.0, th.danger.alpha(0.8)))
                .child(text("Stop").font(theme::label()).color(th.danger.alpha(0.85))),
        );

    let mut body = col()
        .w_full()
        .px(14.0)
        .pt(12.0)
        .pb(10.0)
        .gap(6.0)
        .child(head)
        .child(text(split.text.as_str()).font(theme::request_title()).color(th.text).wrap());
    // What approving does, in one plain sentence under the headline (`.approval-consequence`); absent when the title
    // does not name it, so a guess never stands in for the payload below.
    if let (RequestKind::Approval, Some(said)) = (&r.kind, awui_view::approval_consequence::approval_consequence(r.title.lines().next().unwrap_or(""))) {
        body = body.child(text(said).font(rune::TextStyle::new(12.5, 400.0).lh(18.0)).color(th.text_2).wrap());
    }
    if !r.detail.is_empty() {
        body = body.child(text(r.detail.as_str()).font(theme::small()).color(th.muted).wrap());
    }
    if !r.subject.is_empty() {
        body = body.child(
            row()
                .w_full()
                .px(12.0)
                .py(9.0)
                .radius(8.0)
                .fill(th.code_bg())
                .child(text(r.subject.as_str()).font(theme::mono()).color(th.text_2).wrap()),
        );
    }
    let actions = match &r.kind {
        RequestKind::Approval => {
            let (a, d) = (id.clone(), id.clone());
            let reason_id = r.id.clone();
            let reason_visible = s.request_drafts.reason_open.contains(&r.id);
            let mut row_ = row()
                .w_full()
                .gap(8.0)
                .pt(4.0)
                .center_y();
            // The note is an aside, not a field every approval asks for: the web keeps it one quiet word
            // until someone writes one, so the card stays two decisions tall.
            if !reason_visible {
                row_ = row_.child(button(th, "reason", "Add reason…", Tone::Quiet, move |st: &mut State| { st.request_drafts.reason_open.insert(reason_id.clone()); }));
            }
            row_ = row_
                .child(el().grow(1.0))
                .child(button(th, "deny", "Deny", Tone::Outline, move |st: &mut State| {
                    let note = st.request_drafts.reasons.get(&d).map(|e| e.text.clone());
                    let answer = match note {
                        Some(note) if !note.trim().is_empty() => crate::session::Answer::DenyWithReason(note),
                        _ => crate::session::Answer::Deny,
                    };
                    st.fold_answer_with(&d, crate::session::Answer::Deny);
                    st.answer_request(&d, answer);
                }))
                .child(button(th, "approve", "Approve", Tone::Primary, move |st: &mut State| {
                    st.fold_answer_with(&a, crate::session::Answer::Approve);
                    st.answer_request(&a, crate::session::Answer::Approve);
                }));
            if reason_visible {
                col().w_full().child(row_).child(crate::request_ui::reason_field(s, r))
            } else {
                row_
            }
        }
        RequestKind::Text { .. } | RequestKind::Editor => crate::request_ui::input_body(s, r),
        RequestKind::Form => crate::request_ui::form_body(s, r),
        RequestKind::Question { choices } => {
            let request = awui_view::turns::InteractionRequest {
                id: r.id.clone(),
                kind: "select".into(),
                title: r.title.clone(),
                options: Some(choices.clone()),
                extra: serde_json::Map::from_iter([("optionDetails".into(), serde_json::json!(r.details))]),
            };
            // 1-9 pick an option while the card holds focus (the web's card `onKeyDown`); typing elsewhere is untouched.
            let (key_id, options) = (id.clone(), choices.clone());
            let mut list = col().key("choice-list").w_full().gap(4.0).pt(4.0).on_key(move |st: &mut State, k: &rune::KeyEvent, _tx: &mut rune::Tx| {
                let rune::Key::Text(typed) = &k.key else { return false };
                let Some(option) = typed.parse::<usize>().ok().filter(|n| (1..=9).contains(n)).and_then(|n| options.get(n - 1)) else { return false };
                st.fold_answer_with(&key_id, crate::session::Answer::Choice(option.clone()));
                st.answer_request(&key_id, crate::session::Answer::Choice(option.clone()));
                true
            });
            for (i, c) in awui_view::questions::choices_of(&request).into_iter().enumerate() {
                list = list.child(choice_row(th, &id, i, c));
            }
            // The card's foot: its key hints, then the way out of the question without an answer.
            col().w_full().child(list).child(crate::request_ui::question_foot(s, r))
        }
    };
    body = body.child(actions);

    // The light: a conic gradient on an outer box, the card's own face on an inner one inset by the
    // ring's 1 px, so only the edge shows it (`.approval-card::after` masked to its border).
    let ring = std::f32::consts::TAU * ((s.now / 12.0) as f32).fract();
    let stops = [
        (0.0, th.warn.alpha(0.0)),
        (0.06, th.warn.alpha(0.55)),
        (0.095, th.warn),
        (0.17, th.warn.alpha(0.0)),
        (1.0, th.warn.alpha(0.0)),
    ];
    el()
        .key(format!("req-{}", r.id))
        .w_full()
        .max_w(chat_col(s))
        .radius(16.0)
        .padding(1.0)
        .fill(th.warn.alpha(0.40))
        .conic_gradient([0.5, 0.5], if s.reduced { 0.0 } else { ring }, stops)
        .shadow(12.0, 40.0, th.bg.alpha(0.55))
        .child(el().w_full().radius(15.0).clip_rounded(15.0).fill(th.dock()).child(body))
        .transition(Transition::offset(0.0, -8.0).combined(Transition::opacity()))
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
}

/// One option as the web's `.choice` draws it: a numbered key tile (1-9 pick it), the label in 14/600 with a
/// "Recommended" pill, and the option's description under it. The recommended row wears the accent's edge and wash
/// so the eye lands there first; "Other (type your own)" reads quieter, since it asks for more rather than answering.
fn choice_row(th: &Theme, request_id: &str, i: usize, c: awui_view::questions::Choice) -> El {
    let ink = if c.recommended { th.accent } else { th.muted };
    let key = el()
        .size(20.0, 20.0)
        .mt(1.0)
        .radius(8.0)
        .center()
        .border(1.0, if c.recommended { th.accent } else { th.hairline_strong() })
        .child(text(if i < 9 { format!("{}", i + 1) } else { String::new() }).font(rune::TextStyle::new(11.0, 600.0).lh(14.0).mono()).color(ink));
    let mut label = row()
        .gap(8.0)
        .center_y()
        .child(text(c.label.as_str()).font(rune::TextStyle::new(14.0, 600.0).lh(20.0)).color(if c.other { th.text_2 } else { th.text }).wrap());
    if c.recommended {
        label = label.child(
            row().key("choice-tag").px(6.0).radius(999.0).fill(th.accent.alpha(0.16))
                .child(text("Recommended").font(rune::TextStyle::new(11.0, 600.0).lh(16.0)).color(th.accent)),
        );
    }
    let mut body = col().grow(1.0).gap(2.0).child(label);
    if let Some(detail) = &c.detail {
        body = body.child(text(detail.as_str()).font(rune::TextStyle::new(12.5, 400.0).lh(18.75)).color(th.muted).wrap());
    }
    let (id, value) = (request_id.to_string(), c.value.clone());
    row()
        .key(format!("choice-{i}"))
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(10.0)
        .items_start()
        .radius(10.0)
        .role("button")
        .label(if c.recommended { format!("{}, recommended", c.label) } else { c.label.clone() })
        .focusable(true)
        .border(1.0, if c.recommended { th.accent.alpha(0.40) } else { th.hairline() })
        .fill(if c.recommended { th.accent.alpha(0.07) } else { Color::TRANSPARENT })
        .hover(th.hover())
        .motion(theme::PRESS)
        .press_scale(0.99)
        .on_press(move |st: &mut State| st.answer_request(&id, crate::session::Answer::Choice(value.clone())))
        .child(key)
        .child(body)
}

/// The three faces awui's `.btn` wears: the accent for the answer you want, an outline for the other,
/// and a quiet text button for a side path.
#[derive(Clone, Copy)]
pub enum Tone {
    Primary,
    Outline,
    Quiet,
}

/// A 38 px, 10 px-radius button in awui's own face (`controls.css` `.btn`), drawn here rather than by
/// the kit so its height, radius and weight match the web's.
pub fn button(t: &Theme, key: &str, label: &str, tone: Tone, on_press: impl Fn(&mut State) + 'static) -> El {
    let (fill, hover, ink, edge) = match tone {
        Tone::Primary => (t.accent, t.accent_hover, t.accent_fg, Color::TRANSPARENT),
        Tone::Outline => (Color::TRANSPARENT, t.hover(), t.text, t.hairline_strong()),
        Tone::Quiet => (Color::TRANSPARENT, t.hover(), t.text_2, t.hairline_strong()),
    };
    el()
        .key(format!("btn-{key}"))
        .role("button")
        .label(label)
        .focusable(true)
        .h(38.0)
        .px(16.0)
        .radius(10.0)
        .center()
        .fill(fill)
        .hover(hover)
        .border(1.0, edge)
        .motion(theme::PRESS)
        .press_scale(0.97)
        .on_press(on_press)
        .child(text(label).font(rune::TextStyle::new(13.5, 600.0).lh(18.0)).color(ink))
}

/// The same button with a transaction: Implement must use the ordinary send path, not a second sender.
pub fn button_tx(t: &Theme, key: &str, label: &str, tone: Tone, on_press: impl Fn(&mut State, &mut rune::Tx) + 'static) -> El {
    let (fill, hover, ink, edge) = match tone {
        Tone::Primary => (t.accent, t.accent_hover, t.accent_fg, Color::TRANSPARENT),
        Tone::Outline => (Color::TRANSPARENT, t.hover(), t.text, t.hairline_strong()),
        Tone::Quiet => (Color::TRANSPARENT, t.hover(), t.text_2, t.hairline_strong()),
    };
    el()
        .key(format!("btn-{key}"))
        .role("button")
        .label(label)
        .focusable(true)
        .h(38.0)
        .px(16.0)
        .radius(10.0)
        .center()
        .fill(fill)
        .hover(hover)
        .border(1.0, edge)
        .motion(theme::PRESS)
        .press_scale(0.97)
        .on_press(rune::TxHandler::new(on_press))
        .child(text(label).font(rune::TextStyle::new(13.5, 600.0).lh(18.0)).color(ink))
}

/// The status line's weight (12 / 600).
struct TextStyleHelper;

/// The primary 38 px Submit with a transaction (`ApprovalStack`'s `type=submit`): it never starts a
/// send of its own; `request_ui::submit` is the only path an input/editor/form answer takes.
pub fn primary_tx(t: &Theme, key: &str, label: &str, on_press: impl Fn(&mut State, &mut rune::Tx) + 'static) -> El {
    button_tx(t, key, label, Tone::Primary, on_press)
}

impl TextStyleHelper {
    fn strip() -> rune::TextStyle {
        rune::TextStyle::new(12.0, 600.0).lh(16.0)
    }
}

/// The unused-import guard for `Step` helpers the rows above reach by name.
#[allow(dead_code)]
fn _kinds_exist(_: &[Kind]) {}
