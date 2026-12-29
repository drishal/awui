//! One tool call: its row, fact, monogram, output block, diff and the copy-text button shared with other panels.

use rune::{Color, El, Transition, col, el, row, text};

use crate::appearance_ui;
use crate::model::{DiffKind, DiffRow, Kind, Process, Status, ToolCall, Turn};
use crate::theme::{self, Theme};
use crate::ui::{icon, icons};
use crate::State;

use super::process::{fold_body, fold_chevron, is_single, turned};
use super::prompt::copy_icon;
use super::{kind_mark, looks_only};

/// One call: lead glyph | verb + target | fact | chevron. A running row wears the rule and the tint;
/// a failed one a danger glyph and, opened, its reason.
/// The failure ink (`--tool-fail-ink`): danger at 60% toward the muted ink.
pub(crate) fn fail_ink(t: &Theme) -> Color {
    theme::srgb_mix(t.danger, t.muted, 0.4)
}

pub(super) fn tool_row(s: &State, t: &Turn, p: &Process, c: &ToolCall) -> El {
    let th = &s.theme;
    let key = format!("call-{}", c.id);
    let open = s.is_open(&key);
    // The three skins (`tool-card.css`): cards keep their held row; lines take the
    // flat 20 px lead slot and facts behind the words; zen is one 24 px line hung
    // from the rail, its chevron absent until the pointer, the keyboard or an open
    // body finds it, and no status column at all.
    let style = crate::appearance_ui::tool_style(s);
    let zen = matches!(style, awui_client::ToolStyle::Zen);
    let line_skin = !matches!(style, awui_client::ToolStyle::Cards);
    let hovered = zen && s.is_open(&format!("zen-hover-{}", c.id));
    let (path, kind_ink) = kind_mark(c.kind, th);
    let failed = c.status == Status::Failed;
    // A call fails two ways: the harness reports an error, or its result did (e.g., a test run with a failure).
    let item_failed = crate::tool_body::call_item(s, t, c)
        .and_then(|item| awui_view::output_facts::tool_facts(item).failed)
        .unwrap_or_else(|| c.fact.contains("failed") && !matches!(c.kind, Kind::Script));
    let outcome_failed = failed || item_failed;
    let ink = if zen {
        if failed {
            fail_ink(th)
        } else if hovered || open {
            kind_ink
        } else {
            th.muted
        }
    } else {
        kind_ink
    };
    // The lead slot: a running flat row spins in its glyph's slot (zen's status
    // column is gone, so the glyph itself says it); otherwise the kind's mark.
    let script_chips = matches!(c.kind, Kind::Script).then(|| crate::tool_body::call_item(s, t, c).map_or_else(Vec::new, awui_view::tool_kinds::script_call_chips));
    let lead = if line_skin && c.status == Status::Running && c.monogram.is_none() && script_chips.is_none() {
        super::process::spinner(s, "lead", 13.0, th.muted)
    } else if let Some(chips) = &script_chips {
        if chips.len() > 1 {
            let mut stack = row().key("kinds").gap(3.0).center_y();
            for (i, chip) in chips.iter().take(3).enumerate() {
                stack = stack.child(icon(format!("stack-{i}"), super::process::script_chip_glyph(chip), 13.0, th.muted));
            }
            if chips.len() > 3 {
                stack = stack.child(text(format!("+{}", chips.len() - 3)).key("more-kinds").font(theme::label()).color(th.muted));
            }
            stack
        } else if chips.len() == 1 {
            icon("lead", super::process::script_chip_glyph(&chips[0]), if zen { 13.0 } else { 14.0 }, ink)
        } else {
            icon("lead", path, if zen { 13.0 } else { 14.0 }, ink)
        }
    } else {
        let mark = match c.monogram {
            Some(m) => monogram(m, th),
            None => icon("lead", path, if zen { 13.0 } else { 14.0 }, ink),
        };
        // Seen running, the glyph pops in as the spinner gives way (cards/zen only).
        if line_skin && !zen { mark } else { crate::arrivals::pop(s, &c.id, zen, mark) }
    };
    let lead_box = if zen { 16.0 } else if line_skin { 20.0 } else { 14.0 };
    let quiet = looks_only(c.kind);
    let matching = s.find_hit.as_ref().is_some_and(|hit| matches!(hit, crate::find_exact::Target::Call { call_id, .. } if call_id == &c.id)) || crate::find_earlier::at_call(s, &c.id);
    // One truncating text (the web's `.tool-sentence`): at a phone width the whole sentence
    // ellipsises once, never word by word; the fact beside it gives way first (`fact_text`).
    let sentence = sentence_text(c, th, quiet, zen, line_skin, hovered || open, outcome_failed, open);
    // At a phone width a card's fact drops under the sentence, right-aligned (the web's
    // `max-width: 640px` tool-head rule); the flat skins keep theirs behind the words.
    let phone = rune::memo::layout_with("root", |r| r[2]).unwrap_or(1280.0) <= 640.0;
    let row_min_h = if zen {
        if phone { 44.0 } else { 24.0 }
    } else if line_skin {
        // The flat row pitch (`--drow-h` 26, 22 compact, plus 6); a thumb keeps 44 px.
        if phone { 44.0 } else if appearance_ui::compact(s) { 28.0 } else { 32.0 }
    } else {
        appearance_ui::tool_row_height(s)
    };
    let mut line = row()
        .w_full()
        .min_h(row_min_h)
        .pl(if zen { 6.0 } else if line_skin { 2.0 } else { 10.0 })
        .pr(if zen { 6.0 } else if line_skin { 2.0 } else { 12.0 })
        .py(if zen { 0.0 } else if line_skin { 3.0 } else { 5.0 })
        .gap(if zen { 8.0 } else { 10.0 })
        .center_y()
        // A mixed script's glyphs sit side by side, so the slot grows with them instead of centring them over the card's edge.
        .child(el().min_w(lead_box).h(lead_box).center().child(lead))
        .child(sentence);
    if zen {
        // The head reaches 6 px back toward the rail for its hover wash.
        line = line.ml(-6.0).mr(-6.0);
    }
    if c.status == Status::Running && !zen {
        // The harness rule: 2 px down the head's left edge. It rides inside the head row;
        // as a column sibling its height reserved a blank band above the meter/body.
        // Zen drops the rule and the tint: its rail segment says it.
        line = line.child(el().key("rule").absolute(0.0, 0.0).w(2.0).h(row_min_h).fill(th.accent));
    }
    if zen && !is_single(&p.steps) {
        // The rail segment, drawn on the rail itself: centred on the body's
        // 1 px border at 2 px (6 px behind the head's reached-back edge),
        // 5 px short of the line's ends. It pops on the spring as it lights:
        // accent under the pointer, the accent breathing while the call runs,
        // the failure ink once failed, quiet muted while open. It rides in the
        // head row (an absolute child of the row overlays; in the column it
        // would reserve its height in the stack and push the body down).
        let (seg_fill, seg_opacity) = if c.status == Status::Running {
            (th.accent, 1.0)
        } else if failed {
            (fail_ink(th), 1.0)
        } else if hovered {
            (th.accent, 1.0)
        } else if open {
            (th.muted, 0.55)
        } else {
            (th.accent, 0.0)
        };
        let mut segment = el().key("zen-segment").absolute(-6.0, 5.0).w(3.0).h((row_min_h - 10.0).max(0.0)).radius(1.5).fill(seg_fill).opacity(seg_opacity).motion(theme::SPRING);
        if c.status == Status::Running && !s.reduced {
            segment = segment.looping(crate::pulse());
        }
        line = line.child(segment);
    }
    if line_skin && (!phone || zen) && (!c.fact.is_empty() || outcome_failed) {
        // Lines and zen: the facts follow the words, a gap apart, never pushed right.
        line = line.child(fact_text(c, th, zen, outcome_failed));
    }
    if !phone && !line_skin && (!c.fact.is_empty() || outcome_failed) {
        line = line.child(fact_text(c, th, false, outcome_failed));
    }
    // How long an opened call has been going, then how long it took (`tool-time`), after the threshold the web shares. A shut
    // row says nothing of it, and a command says it beside its timeout instead (`tool_body::stopwatch`).
    let mut time = crate::tool_body::call_item(s, t, c)
        .filter(|item| open && !crate::tool_body::keeps_clock(c, item))
        .and_then(|item| awui_view::tool_row::call_duration(item, s.wall_now()))
        .map(|time| row().min_w(26.0).justify_end().child(crate::island_ui::rolling("tool-time", &time, if zen { rune::TextStyle::new(12.0, 400.0).lh(18.0) } else { theme::small() }, th.muted)));
    if !phone || line_skin {
        line = line.children(time.take());
    }
    if line_skin && !zen {
        // The status column stays on the right (`margin-left: auto` in the line skin).
        line = line.child(el().grow(1.0));
    }
    // The status column: a turning mark while it runs, one small muted failure mark once it failed, nothing when done.
    // A fixed 14 px slot, so every row's chevron keeps one column whatever its status is.
    // (Zen draws none of it: the lead spins, the failure ink and the rail carry the state.)
    if !zen {
        let mark: El = match c.status {
            Status::Running => super::process::spinner(s, "spinner", 14.0, th.muted),
            Status::Failed => icon("failed", icons::ALERT_CIRCLE, 12.0, fail_ink(th)).transition(rune::Transition::opacity()).transition_motion(theme::ENTER, theme::LEAVE),
            Status::Done if outcome_failed => icon("failed", icons::ALERT_CIRCLE, 12.0, fail_ink(th)).transition(rune::Transition::opacity()).transition_motion(theme::ENTER, theme::LEAVE),
            Status::Done => el(),
        };
        line = line.child(el().key("status").size(14.0, 14.0).center().child(mark));
    }
    if zen {
        // No status column, so the chevron keeps the row's right edge in its own slot;
        // it slides in on the spring (4 px) pointing at the words, and turns down open.
        // A finger has no hover to find it by, so a phone keeps it shown.
        let show = open || hovered || phone;
        if line_skin {
            line = line.child(el().grow(1.0));
        }
        let slide = if show || s.reduced { 0.0 } else { -4.0 };
        let chev = el().key(format!("{key}-chev"))
            .size(14.0, 14.0)
            .rotate(if open { 0.0 } else { -std::f32::consts::FRAC_PI_2 })
            .offset(slide, 0.0)
            .opacity(if show { 0.7 } else { 0.0 })
            // `.fold-chevron`: the turn and the slide on the open spring, the fade on the hover clock.
            .rotate_motion(theme::FOLD_TURN)
            .offset_motion(theme::FOLD_TURN)
            .opacity_motion(rune::Curve::tween(0.12, theme::EASE_OUT))
            .child(icon("g", icons::CHEVRON_DOWN, 14.0, th.muted));
        line = line.child(turned(s, &key, chev, -std::f32::consts::FRAC_PI_2, 0.0));
    } else {
        line = line.child(fold_chevron(s, &key, open, true));
    }
    // Every row opens, as the web's do: a call with no output yet shows its own sentence in full.
    let toggle_key = key.clone();
    let head_attrs = |head: El| {
        let head = head.role("button").label(format!("{} {}", c.verb, c.target)).expanded(open).focusable(true);
        // Every skin's head washes on hover; zen's wash is rounded like its line.
        if zen { head.radius(8.0).hover(th.hover()) } else { head.hover(th.hover()) }
    };
    // Only a card's fact drops under the sentence at a phone width; the flat
    let mut head = if phone && !line_skin {
        let mut head = col().key(format!("{key}-head")).w_full().child(line);
        let fact = (!c.fact.is_empty() || outcome_failed).then(|| fact_text(c, th, false, outcome_failed));
        if fact.is_some() || time.is_some() {
            head = head.child(row().key("fact-line").w_full().justify_end().gap(10.0).pr(12.0).pb(5.0).children(fact).children(time));
        }
        head_attrs(head)
    } else {
        head_attrs(line.key(format!("{key}-head")))
    };
    head = head.on_press(move |st: &mut State, tx: &mut rune::Tx| {
        st.toggle(&toggle_key);
        let opening = st.is_open(&toggle_key);
        crate::fold_give::start(st, &toggle_key, opening, tx);
    });
    if zen {
        // The pointer (or the keyboard: focus-inclusive) resting on the line
        // lights its rail segment and slides its chevron in; leaving either
        // lets both settle back. Stored as a hover fold key so the row memo
        // rebuilds exactly for this row (`fold_version`).
        let hover_key = format!("zen-hover-{}", c.id);
        let hover_in = hover_key.clone();
        head = head
            .on_hover_change(move |st: &mut State, inside: bool, _tx: &mut rune::Tx| {
                if inside { st.open.insert(hover_in.clone()); } else { st.open.remove(&hover_in); }
            })
            .on_focus_change(move |st: &mut State, focused: bool, _tx: &mut rune::Tx| {
                if focused { st.open.insert(hover_key.clone()); } else { st.open.remove(&hover_key); }
            });
    }

    let mut r = col().key(key.clone()).w_full().growth(crate::fold_give::growth(s));
    if matching {
        // Exact find paints the matching row itself rather than merely washing its whole turn.
        r = r.radius(4.0).outline(1.0, 2.0, th.accent.alpha(0.55));
    }
    if !zen && c.status == Status::Running {
        r = r.fill(th.accent.alpha(0.06));
    } else if !line_skin && open {
        // Cards skin: `.tool-row.is-open > .tool-line` fills head + body as one seamless `--code-bg` tile.
        r = r.fill(th.code_bg());
    }
    r = r.child(head);
    // A running test command that announced its total shows how far it has got under its row (web `TestMeter`).
    if c.status == Status::Running && matches!(c.kind, Kind::Command | Kind::Test) {
        if let Some(progress) = awui_view::output_facts::test_progress(&c.output) {
            r = r.child(if zen {
                test_meter_at(s, &progress, (24.0, 6.0, 2.0, 8.0), true)
            } else {
                test_meter(s, &progress)
            });
        }
    }
    // The row glides with its body (`fold_give`).
    r = r.fold_glide(crate::fold_give::spring(s, open));
    // The flat skins' bodies carry their own inset (tool_body's), and Cards' body runs edge-to-edge
    // inside the open tile, so the fold wrapper adds no extra 10 px gutter.
    let body_inset = Some((0.0, 0.0, 0.0));
    r = r.child(fold_body(s, &key, open, body_inset, || crate::tool_body::body(s, t, c)));
    r
}

/// The box a line told between calls stands in, in each skin: a call's height, insets, gap and lead slot.
pub(super) fn told_row(s: &State, key: String, lead: impl FnOnce(f32) -> El) -> El {
    let (zen, flat) = match crate::appearance_ui::tool_style(s) {
        awui_client::ToolStyle::Cards => (false, false),
        style => (matches!(style, awui_client::ToolStyle::Zen), true),
    };
    let min_h = if zen { 24.0 } else if !flat { appearance_ui::tool_row_height(s) } else if appearance_ui::compact(s) { 28.0 } else { 32.0 };
    let (pl, pr, py) = if zen { (0.0, 0.0, 0.0) } else if flat { (2.0, 2.0, 3.0) } else { (10.0, 12.0, 5.0) };
    let slot = if zen { 16.0 } else if flat { 20.0 } else { 14.0 };
    row().key(key).w_full().min_h(min_h).pl(pl).pr(pr).py(py).gap(if zen { 8.0 } else { 10.0 }).center_y()
        .child(el().key("lead-slot").w(slot).h(slot).center().child(lead(if zen { 13.0 } else { 14.0 })))
}

/// A background task's end among the calls (the web's `JobEndRow`): a call's row in every skin, told rather than
/// opened, so it takes no hover, press or chevron. The empty slots keep its fact in the rows' column.
pub(super) fn job_end_row(s: &State, id: &str, line: &str, sentence: &awui_view::tool_row::ToolSentence, agent: bool) -> El {
    let th = &s.theme;
    let style = crate::appearance_ui::tool_style(s);
    let zen = matches!(style, awui_client::ToolStyle::Zen);
    let flat = !matches!(style, awui_client::ToolStyle::Cards);
    let phone = crate::ui::window_width() <= 640.0;
    let failed = sentence.failed == Some(true);
    let mut call = ToolCall::new(id, if agent { Kind::Agent } else { Kind::Command }, &sentence.verb, &sentence.target).fact(&sentence.facts.join(" · "));
    call.tail = sentence.rest.clone().unwrap_or_default();
    call.error = sentence.error.clone().unwrap_or_default();
    let (glyph, ink) = kind_mark(call.kind, th);
    let ink = if !zen { ink } else if failed { fail_ink(th) } else { th.muted };
    let mut row = told_row(s, format!("job-end-{id}"), |size| icon("lead", glyph, size, ink))
        .label(line.to_string())
        .child(told_text(&call, th, zen, flat, failed))
        .children((!phone || flat).then(|| fact_text(&call, th, zen, failed)));
    if zen {
        return row;
    }
    if flat {
        row = row.child(el().grow(1.0));
    }
    let mark = if failed { icon("failed", icons::ALERT_CIRCLE, 12.0, fail_ink(th)) } else { el() };
    row.child(el().key("status").size(14.0, 14.0).center().child(mark)).child(el().key("chevron-slot").size(14.0, 14.0))
}

/// The end's words: a call's sentence, but the task's name is prose and not code.
fn told_text(c: &ToolCall, th: &Theme, zen: bool, flat: bool, failed: bool) -> El {
    let mut plain = c.clone();
    plain.verb = format!("{} {}", c.verb, c.target);
    plain.target.clear();
    sentence_text(&plain, th, false, zen, flat, false, failed, false)
}

/// The row's sentence as one rich text: verb in the small sans, target in mono (bolder unless the
/// call is only looked at), tail and a failure's first reason line muted. One element, so it
/// truncates as a whole at a phone width instead of each piece shrinking on its own.
fn sentence_text(c: &ToolCall, th: &Theme, quiet: bool, zen: bool, flat: bool, wake: bool, failed: bool, open: bool) -> El {
    // Zen's sentence: the verb quiet, its subject a step firmer, both waking one
    // step under the pointer or while open; no weight anywhere.
    let (ink, target_ink, target_bold) = if zen {
        if wake { (th.text_2, th.text, false) } else { (th.muted, th.text_2, false) }
    } else if quiet {
        (th.text_2, th.text_2, false)
    } else {
        (th.text, th.text, true)
    };
    let mut content = c.verb.clone();
    let mut spans: Vec<rune::Span> = Vec::new();
    if !c.target.is_empty() {
        let start = content.len() + 1;
        content.push(' ');
        content.push_str(&c.target);
        let span = rune::Span::new(start, content.len()).mono().size(12.5).color(target_ink);
        spans.push(if target_bold { span.weight(550.0) } else { span });
    }
    if !c.tail.is_empty() {
        let start = if c.tail.starts_with(':') {
            content.len()
        } else {
            content.push(' ');
            content.len()
        };
        content.push_str(&c.tail);
        spans.push(rune::Span::new(start, content.len()).color(th.muted));
    }
    if failed && !open && !c.error.is_empty() {
        let start = content.len();
        content.push_str(" · ");
        content.push_str(c.error.lines().next().unwrap_or(""));
        // Web `.tool-error`: " · <reason>" in sans `--text-2` (or `--tool-fail-ink` in zen).
        spans.push(rune::Span::new(start, content.len()).size(12.8).color(if zen { fail_ink(th) } else { th.text_2 }));
    }
    let mut text = rune::rich(content, spans).key("sentence").font(theme::small()).color(ink).truncate().min_w(0.0);
    if flat {
        // The flat skins' sentence is content-sized and shrinks first (`flex: 0 1 auto`):
        // the facts behind it keep their width, the words follow them.
        text = text.shrink();
    } else {
        // Basis 0 with grow 1 (the web's `flex: 1 1 0`): the sentence takes the leftover space
        // and never shrinks by its content width, so the fact (`flex: 0 1 auto`) gives way first.
        text = text.w(0.0).grow(1.0);
    }
    text
}

/// A running command's progress under its row (web `TestMeter.tsx`, `tool-card.css`): the count of done over
/// announced, the failures as their own red stretch at the end of the fill, and what runs now. A tool that never
/// says its total gets the count alone.
pub(crate) fn test_meter(s: &State, progress: &awui_view::output_facts::TestProgress) -> El {
    test_meter_at(s, progress, (40.0, 14.0, 2.0, 9.0), true)
}

/// The web's `TestMeter` at a caller's insets (a tool row's, or a job card's 22 px column).
/// While it runs, a sheen sweeps the fill on the working clock (still in reduced motion).
pub(crate) fn test_meter_at(s: &State, progress: &awui_view::output_facts::TestProgress, insets: (f32, f32, f32, f32), running: bool) -> El {
    let th = &s.theme;
    let total = progress.total;
    let done = if total > 0.0 { progress.done.min(total) } else { progress.done };
    let share = if total > 0.0 { (done / total) as f32 } else { 0.0 };
    let fail_share = if total > 0.0 { (progress.failed.min(done) / total) as f32 } else { 0.0 };
    let number = |n: f64| awui_view::words::js_number_to_string(n);
    let words = format!("{}{}{}", number(done), if progress.unit.as_deref() == Some("%") { "%".to_string() } else { format!(" of {} {}", number(total), progress.unit.as_deref().unwrap_or("tests")) }, if progress.failed > 0.0 { format!(", {} failed", number(progress.failed)) } else { String::new() });
    let (left, right, top, bottom) = insets;
    let mut meter = col().key("test-meter").w_full().gap(5.0).pl(left).pr(right).pt(top).pb(bottom);
    let top_font = rune::TextStyle::new(12.5, 400.0).lh(18.75);
    let done_font = rune::TextStyle::new(12.5, 600.0).lh(18.75);
    let mut top = row().key("test-meter-top").w_full().gap(10.0).center_y()
        .child(row().key("test-meter-count").gap(2.0).center_y()
            .child(text(number(done)).key("test-meter-done").font(done_font).color(th.text))
            .child(text(progress.rest()).font(top_font.clone()).color(th.muted)))
        .child(el().grow(1.0));
    if progress.failed > 0.0 {
        top = top.child(row().key("test-meter-failed").gap(4.0).center_y()
            .child(el().key("test-dot").size(4.0, 4.0).radius(2.0).fill(th.danger))
            .child(text(format!("{} failed", number(progress.failed))).font(top_font).color(th.danger)));
    }
    meter = meter.child(top);
    // The fill is the passed share; what failed sits at its end, so the bar reads green, then red, then the rest.
    // `.test-meter-fill` and `.test-meter-fail` move their widths over 0.5 s on `--ease-out`, never on a spring.
    let ease = rune::Curve::tween(0.5, theme::EASE_OUT);
    let fill_start = theme::srgb_mix(th.ok, th.accent, 0.30);
    let mut fill = el().key("test-meter-fill").h(6.0).grow((share - fail_share).max(0.0)).linear_gradient(90.0, [(0.0, fill_start), (1.0, th.ok)]).frame_motion(ease);
    if running && !s.reduced {
        // The running sheen: the fill breathes on the working pulse clock.
        fill = fill.looping(crate::pulse());
    }
    let mut track = row().key("test-meter-track").role("progressbar").label(format!("{}: {words}", match progress.unit.as_deref() { None => "Tests".to_string(), Some("%") => "Progress".into(), Some(unit) => format!("{}{}", unit[..1].to_uppercase(), &unit[1..]) })).w_full().h(6.0).radius(3.0).clip_rounded(3.0).fill(th.hover())
        .animate_layout()
        .child(fill);
    if fail_share > 0.0 {
        track = track.child(el().key("test-meter-fail").h(6.0).grow(fail_share).fill(th.danger).frame_motion(ease));
    }
    track = track.child(el().key("test-meter-rest").h(6.0).grow((1.0 - share).max(0.0)).frame_motion(ease));
    if total > 0.0 { meter = meter.child(track); }
    if let Some(current) = progress.current.as_deref() {
        meter = meter.child(text(current.to_string()).key("test-meter-now").label(format!("Running now: {current}")).font(rune::TextStyle::new(11.5, 400.0).lh(17.25).mono()).color(th.muted).truncate().grow(1.0).min_w(0.0));
    }
    meter
}

/// A row's number beside its sentence. A diff's "+3 −2" is two colours; failure facts (`exit N`,
/// `N failed`) take `--tool-fail-ink`; every other fact is one quiet string.
/// A zen fact keeps its intrinsic width. Between rows it may wrap beneath its
/// sentence, but a `w(0)` flex base must not erase its measured text.
fn fact_text(c: &ToolCall, t: &Theme, zen: bool, outcome_failed: bool) -> El {
    // A truthy shrink-by lets the solver distribute space. It is not a width
    // multiplier: zero refuses all flex sizing and lets siblings take the row.
    let shrink = 4.0;
    // The fact truncates before the sentence does (the web phone rule: counts give way, the
    // sentence is the subject): it may shrink to nothing, the sentence keeps its wide column.
    if c.fact.starts_with('+') || c.fact.starts_with('−') {
        let mut r = row().key("fact").gap(6.0).center_y().min_w(0.0).shrink_by(shrink);
        for part in c.fact.split(' ') {
            let ink = if zen {
                if part.starts_with('+') { theme::srgb_mix(t.ok, t.muted, 0.25) } else { theme::srgb_mix(t.danger, t.muted, 0.25) }
            } else if part.starts_with('+') {
                t.ok
            } else {
                t.danger
            };
            r = r.child(text(part).font(theme::mono_small_plain()).color(ink).truncate().min_w(0.0));
        }
        return r;
    }
    let font = if zen { rune::TextStyle::new(12.0, 400.0).lh(18.0) } else { theme::small() };
    let exit_font = if zen { rune::TextStyle::new(11.4, 400.0).lh(17.1).mono() } else { rune::TextStyle::new(12.35, 400.0).lh(18.5).mono() };
    let raw = if c.fact.is_empty() && outcome_failed { "failed" } else { c.fact.as_str() };
    let is_exit = |s: &str| {
        s.strip_prefix("exit ").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    };
    let is_failed_word = |s: &str| {
        s.split(|ch: char| !ch.is_ascii_alphanumeric()).any(|w| w.eq_ignore_ascii_case("failed"))
    };
    let needs_fail_color = (outcome_failed || c.kind == Kind::Script) && raw.split(" · ").any(|seg| is_failed_word(seg) || (outcome_failed && is_exit(seg)));
    if needs_fail_color {
        let fail = fail_ink(t);
        let mut content = String::new();
        let mut spans: Vec<rune::Span> = Vec::new();
        for (i, seg) in raw.split(" · ").enumerate() {
            if i > 0 {
                content.push_str(" · ");
            }
            let start = content.len();
            content.push_str(seg);
            if outcome_failed && is_exit(seg) {
                spans.push(rune::Span::new(start, content.len()).mono().size(exit_font.size).color(fail));
            } else if is_failed_word(seg) {
                spans.push(rune::Span::new(start, content.len()).color(fail));
            }
        }
        return rune::rich(content, spans).key("fact").font(font).color(t.muted).truncate().min_w(0.0).shrink_by(shrink);
    }
    text(raw).key("fact").font(font).color(t.muted).truncate().min_w(0.0).shrink_by(if zen { 0.0 } else { shrink })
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
    output_block_styled(s, c, out, false)
}

/// The same box with a failed test run's `FAIL`/`×` lines in the danger ink (the web `Output` colours them),
/// and a running command's blinking cursor after its output, as the web's terminal draws it.
pub(crate) fn output_block_styled(s: &State, c: &ToolCall, out: &str, highlight_failures: bool) -> El {
    let t = &s.theme;
    let running_command = c.status == Status::Running && matches!(c.kind, Kind::Command | Kind::Test);
    if out.is_empty() {
        let mut block = col().key("output-block").w_full().radius(8.0).clip_rounded(8.0).fill(t.code_bg()).px(10.0).py(8.0).child(text("No output yet").font(theme::small()).color(t.muted));
        if running_command {
            block = block.child(row().key("term-cursor-row").pt(4.0).child(term_cursor(s)));
        }
        return block;
    }
    // The corner actions (copy, plus the full-output sheet when lines are omitted) reserve
    // only the first line's right end, never a row of their own.
    let tail = out.lines().count() > 40;
    let (wrap, _) = output_wrap_inset(t, out, highlight_failures, if tail { 72.0 } else { 40.0 });
    // Copy and the full-output sheet sit in the box's top-right corner (10 px in, 8 px down,
    // the box's own padding), pinned over the first line so no row is reserved for them.
    let mut block = col().key("output-block").w_full().radius(8.0).clip_rounded(8.0).fill(t.code_bg()).px(10.0).py(8.0).gap(6.0)
        .child(wrap)
        .child(output_actions(s, c, out, tail).pin(None, Some(8.0), Some(10.0), None));
    if running_command {
        block = block.child(row().key("term-cursor-row").pt(2.0).child(term_cursor(s)));
    }
    block
}

/// The copy and full-output actions over an output, for the box's top-right corner.
pub(crate) fn output_actions(s: &State, c: &ToolCall, out: &str, tail: bool) -> El {
    let t = &s.theme;
    let mut head = row().key("output-actions").gap(4.0).center_y();
    head = head.child(copy_icon(s, format!("output-copy-{}", c.id), icons::COPY, "Copy output", "Copied", out.to_string()));
    if tail {
        let oid = c.id.clone();
        head = head.child(crate::ui::icon_button(format!("output-open-{oid}"), icons::EXPAND, "Show full output", t.muted, t).on_press(move |s: &mut State| s.output_full = Some(oid.clone())));
    }
    head
}

/// Head and tail lines with the omitted count between them; the second value says whether lines were omitted.
pub(crate) fn output_wrap(t: &Theme, out: &str, highlight_failures: bool) -> (El, bool) {
    output_wrap_inset(t, out, highlight_failures, 0.0)
}

/// `output_wrap` with the first head line ending `first_inset` short of the box's right edge,
/// where the corner actions sit, so no text runs under them; every other line keeps full width.
fn output_wrap_inset(t: &Theme, out: &str, highlight_failures: bool, first_inset: f32) -> (El, bool) {
    let mut wrap = col().key("output-wrap").w_full().gap(1.0);
    let lines = out.lines().count();
    let head = lines.min(20);
    let tail = lines.saturating_sub(head + 20);
    for (i, line) in out.lines().take(head).enumerate() {
        let line_el = output_line(t, &format!("out-head-{i}"), line, highlight_failures);
        wrap = wrap.child(if i == 0 && first_inset > 0.0 {
            row().w_full().items_start().child(line_el.grow(1.0).min_w(0.0)).child(el().w(first_inset))
        } else {
            line_el
        });
    }
    if tail > 0 {
        wrap = wrap.child(text(format!("… {tail} lines omitted in this row")).key("output-cut").font(theme::label()).color(t.muted));
        for (i, line) in out.lines().skip(lines - 20).enumerate() {
            wrap = wrap.child(output_line(t, &format!("out-tail-{i}"), line, highlight_failures));
        }
    }
    (wrap, tail > 0)
}

/// The running command's blinking block (the web's `.term-cursor`: 7 px wide, a 1.05 s blink).
/// Reduced motion keeps it solid.
pub(crate) fn term_cursor(s: &State) -> El {
    let mut cursor = el().key("term-cursor").w(7.0).h(14.0).fill(s.theme.text_2);
    if !s.reduced {
        cursor = cursor.looping(rune::LoopSpec::opacity(1.05, 0.0, 1.0, 0.0));
    }
    cursor
}

fn output_line(t: &Theme, key: &str, line: &str, highlight_failures: bool) -> El {
    let ink = if highlight_failures && awui_view::output_facts::test_failure_line(line) { t.danger } else { t.text_2 };
    text(if line.is_empty() { " " } else { line }).key(key.to_string()).font(theme::mono_small_plain()).color(ink).wrap()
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
