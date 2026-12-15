//! A run's process card: the head with its kind stack, the fold body, chevron, step rows and working rays.

use rune::{El, GrowthSpec, LoopSpec, Transition, col, el, row, text};

use crate::icons::Glyph;
use crate::model::{Kind, Process, Step, Turn};
use crate::theme::{self, Theme};
use crate::ui::{hairline, icon, icons};
use crate::State;

use super::agents::agents_block;
use super::request::{settled_row, waiting_row};
use super::thought::thought_row;
use super::tool::tool_row;

/// The run's card: one head ("Worked for 1s · Used 8 tools"), a chevron that turns with the body's
/// spring, and when open one row per call, edge to edge, divided by hairlines.
pub(super) fn process_card(s: &State, t: &Turn, p: &Process) -> El {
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
pub(super) fn chevron(key: String, open: bool, t: &Theme, quiet: bool) -> El {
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
pub(super) fn fold_body(s: &State, key: &str, open: bool, inset: Option<(f32, f32, f32)>, contents: impl FnOnce() -> El) -> El {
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
pub(super) fn working_rays(t: &Theme, spinning: bool) -> El {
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
