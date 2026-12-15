//! One tool call: its row, fact, monogram, output block, diff and the copy-text button shared with other panels.

use rune::{Color, El, GrowthSpec, Transition, col, el, row, text};

use crate::appearance_ui;
use crate::model::{DiffKind, DiffRow, Kind, Process, Status, ToolCall, Turn};
use crate::theme::{self, Theme};
use crate::ui::{icon, icons};
use crate::State;

use super::process::{chevron, fold_body, working_rays};
use super::prompt::copy_icon;
use super::{kind_mark, looks_only};

/// One call: lead glyph | verb + target | fact | chevron. A running row wears the rule and the tint;
/// a failed one a danger glyph and, opened, its reason.
pub(super) fn tool_row(s: &State, t: &Turn, _p: &Process, c: &ToolCall) -> El {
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
    // A running test command that announced its total shows how far it has got under its row (web `TestMeter`).
    if c.status == Status::Running && matches!(c.kind, Kind::Command | Kind::Test) {
        if let Some(progress) = awui_view::output_facts::test_progress(&c.output) {
            r = r.child(test_meter(s, &progress));
        }
    }
    r = r.fold_glide(if open { theme::SPRING } else { theme::FOLD_CLOSE });
    r = r.child(fold_body(s, &key, open, None, || crate::tool_body::body(s, t, c)));
    r
}

/// A running test command's progress under its row (web `TestMeter.tsx`, `tool-card.css`): the count of
/// done over announced, the failures as their own red stretch at the end of the fill, and the test running now.
fn test_meter(s: &State, progress: &awui_view::output_facts::TestProgress) -> El {
    let th = &s.theme;
    let total = progress.total;
    let done = progress.done.min(total);
    let share = if total > 0.0 { (done / total) as f32 } else { 0.0 };
    let fail_share = if total > 0.0 { (progress.failed.min(done) / total) as f32 } else { 0.0 };
    let number = |n: f64| awui_view::words::js_number_to_string(n);
    let words = format!("{} of {} tests{}", number(done), number(total), if progress.failed > 0.0 { format!(", {} failed", number(progress.failed)) } else { String::new() });
    let mut meter = col().key("test-meter").w_full().gap(5.0).pl(40.0).pr(14.0).pt(2.0).pb(9.0);
    let mut top = row().key("test-meter-top").w_full().gap(10.0).center_y()
        .child(row().key("test-meter-count").gap(2.0).center_y()
            .child(text(number(done)).key("test-meter-done").font(theme::heading()).color(th.text))
            .child(text(format!("/{} tests", number(total))).font(theme::small()).color(th.muted)))
        .child(el().grow(1.0));
    if progress.failed > 0.0 {
        top = top.child(row().key("test-meter-failed").gap(4.0).center_y()
            .child(el().key("test-dot").size(4.0, 4.0).radius(2.0).fill(th.danger))
            .child(text(format!("{} failed", number(progress.failed))).font(theme::small()).color(th.danger)));
    }
    meter = meter.child(top);
    // The fill is the passed share; what failed sits at its end, so the bar reads green, then red, then the rest.
    let mut track = row().key("test-meter-track").role("progressbar").label(format!("Tests: {words}")).w_full().h(6.0).radius(3.0).clip_rounded(3.0).fill(th.hover())
        .child(el().key("test-meter-fill").h(6.0).grow((share - fail_share).max(0.0)).fill(th.ok));
    if fail_share > 0.0 {
        track = track.child(el().key("test-meter-fail").h(6.0).grow(fail_share).fill(th.danger));
    }
    track = track.child(el().key("test-meter-rest").h(6.0).grow((1.0 - share).max(0.0)));
    meter = meter.child(track);
    if let Some(current) = progress.current.as_deref() {
        meter = meter.child(text(current.to_string()).key("test-meter-now").label(format!("Running now: {current}")).font(theme::mono_small_plain()).color(th.muted).truncate().grow(1.0).min_w(0.0));
    }
    meter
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
    let (wrap, tail) = output_wrap(t, out, highlight_failures);
    // Copy and the full-output sheet sit at the box's top right as icon buttons, so the
    // output itself keeps the whole width and the box reads compact.
    let mut block = col().key("output-block").w_full().radius(8.0).clip_rounded(8.0).fill(t.code_bg()).px(10.0).py(8.0).gap(6.0)
        .child(output_actions(s, c, out, tail)).child(wrap);
    if running_command {
        block = block.child(row().key("term-cursor-row").pt(2.0).child(term_cursor(s)));
    }
    block
}

/// The copy and full-output actions over an output, at its top right.
pub(crate) fn output_actions(s: &State, c: &ToolCall, out: &str, tail: bool) -> El {
    let t = &s.theme;
    let mut head = row().key("output-actions").w_full().gap(4.0).center_y().child(el().grow(1.0));
    head = head.child(copy_icon(s, format!("output-copy-{}", c.id), icons::COPY, "Copy output", "Copied", out.to_string()));
    if tail {
        let oid = c.id.clone();
        head = head.child(crate::ui::icon_button(format!("output-open-{oid}"), icons::EXPAND, "Show full output", t.muted, t).on_press(move |s: &mut State| s.output_full = Some(oid.clone())));
    }
    head
}

/// Head and tail lines with the omitted count between them; the second value says whether lines were omitted.
pub(crate) fn output_wrap(t: &Theme, out: &str, highlight_failures: bool) -> (El, bool) {
    let mut wrap = col().key("output-wrap").w_full().gap(1.0);
    let lines = out.lines().count();
    let head = lines.min(20);
    let tail = lines.saturating_sub(head + 20);
    for (i, line) in out.lines().take(head).enumerate() {
        wrap = wrap.child(output_line(t, &format!("out-head-{i}"), line, highlight_failures));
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
