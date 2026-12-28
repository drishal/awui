//! One background job (`JobCard.tsx`): its mark, title and tally or headline,
//! its id and clock, then its progress as the harness drew it — meters, stats,
//! bars, a spark, a grid — or the test progress read from its output. Full above
//! the composer and in the context panel; flat (the head alone) in the thread,
//! where every call that watched the job would repeat the same bar.

use awui_view::jobs::{JobBlock, JobTone, JobView, counted_stat, failed_share, view_elapsed, view_stage, view_title};
use rune::{Color, El, LoopSpec, col, el, row, text};

use crate::theme::{self, Theme};
use crate::ui::{icon, icons};
use crate::State;

/// Which face a job card wears: the whole card, or the thread's one flat line.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Variant {
    Full,
    Flat,
}

fn tone_ink(t: &Theme, tone: Option<JobTone>) -> Color {
    match tone {
        Some(JobTone::Success) => t.ok,
        Some(JobTone::Error) => t.danger,
        Some(JobTone::Warning) => t.warn,
        Some(JobTone::Info) => t.info,
        Some(JobTone::Muted) => t.muted,
        _ => t.accent,
    }
}

fn edge_ink(t: &Theme, status: &str) -> Color {
    match status {
        "done" => t.ok,
        "failed" => t.danger,
        "stopped" => t.muted,
        _ => t.info,
    }
}

fn mark(t: &Theme, status: &str) -> El {
    let glyph = match status {
        "done" => {
            return el().key("job-mark").size(14.0, 14.0).center().child(icon("job-glyph", icons::CHECK, 13.0, t.ok));
        }
        "stopped" => icons::STOP,
        "failed" => icons::X,
        _ => icons::RAYS,
    };
    let ink = if status == "running" { t.info } else { edge_ink(t, status) };
    let icon = icon("job-glyph", glyph, 13.0, ink);
    let icon = if status == "running" { crate::indicator::indicator(icon, LoopSpec::rotation(2.6)) } else { icon };
    el().key("job-mark").size(14.0, 14.0).center().child(icon)
}

fn track(s: &State, key: &str, label: &str, share: f32, failed: f32, fill_ink: Color) -> El {
    let t = &s.theme;
    let share = share.clamp(0.0, 1.0);
    let failed = failed.clamp(0.0, share);
    // The parent is a growth row: without this opt-in its children's horizontal edges still snap.
    let mut track = row().key(key.to_string()).w_full().h(4.0).radius(999.0).clip_rounded(999.0).fill(t.hover())
        .role("progressbar")
        .label(label.to_string())
        .animate_layout();
    // `.job-track-fill` and `.job-track-fail` move their edges over 0.5 s on `--ease-out`, never on a spring.
    let ease = rune::Curve::tween(0.5, crate::theme::EASE_OUT);
    track = track.child(el().key("job-track-fill").h(4.0).grow((share - failed).max(0.001)).fill(fill_ink).frame_motion(ease));
    if failed > 0.0 {
        // Eight points at least: a segment too small to see still reads as a colour.
        track = track.child(el().key("job-track-fail").h(4.0).grow(failed).min_w(8.0).fill(t.danger).frame_motion(ease));
    }
    track.child(el().key("job-track-rest").h(4.0).grow((1.0 - share).max(0.001)).frame_motion(ease))
}

fn block_top(s: &State, key: &str, left: &str, right: &str) -> El {
    let t = &s.theme;
    row().key(key.to_string()).w_full().gap(10.0).center_y()
        .child(text(left.to_string()).key("job-block-label").font(theme::label()).color(t.muted).truncate().grow(1.0).min_w(0.0))
        .child(text(right.to_string()).key("job-block-value").font(theme::label()).color(t.text_2))
}

fn block_label(s: &State, key: &str, label: &str) -> El {
    text(label.to_string()).key(key.to_string()).font(theme::label()).color(s.theme.muted)
}

fn draw_block(s: &State, i: usize, block: &JobBlock, failed: f32, counted: bool) -> El {
    let t = &s.theme;
    let key = format!("job-block-{i}");
    match block {
        JobBlock::Meter { label, value, text, tone } => {
            let mut meter = col().key(key).w_full().gap(4.0);
            if !counted {
                if let Some(label) = label {
                    let right = text.clone().unwrap_or_else(|| format!("{}%", (value * 100.0).round()));
                    meter = meter.child(block_top(s, "job-meter-top", label, &right));
                }
            }
            let fill_ink = if failed > 0.0 { t.ok } else { tone_ink(t, *tone) };
            let aria = label.as_deref().unwrap_or("Progress");
            meter.child(track(s, "job-meter-track", &format!("{aria}: {}%", (value * 100.0).round()), *value as f32, failed, fill_ink))
        }
        JobBlock::Stat { items } => {
            let mut pills = row().key(key).w_full().gap(6.0).flex_wrap();
            for (j, item) in items.iter().enumerate() {
                let ink = tone_ink(t, item.tone);
                pills = pills.child(
                    row().key(format!("job-stat-{j}")).gap(4.0).center_y().px(9.0).py(2.0).radius(999.0).fill(ink.alpha(0.10)).min_w(0.0).shrink()
                        .child(text(item.text.clone()).key("job-stat-text").font(theme::label()).color(ink).truncate().shrink())
                        .child(text(item.label.clone()).key("job-stat-label").font(theme::label()).color(t.muted).truncate().shrink()),
                );
            }
            pills
        }
        JobBlock::Text { text: words } => {
            let ink = t.text_2;
            text(words.clone()).key(key).font(theme::small()).color(ink).wrap()
        }
        JobBlock::Bars { label, items, max } => {
            let mut bars = col().key(key).w_full().gap(4.0);
            if let Some(label) = label {
                bars = bars.child(block_label(s, "job-bars-label", label));
            }
            let max = max.unwrap_or_else(|| items.iter().map(|item| item.value).fold(1.0f64, f64::max));
            // The web's label column (`minmax(2ch, auto)`): every track starts on the widest label.
            let label_w = items.iter().map(|item| item.label.chars().count()).max().unwrap_or(0) as f32 * 7.0 + 4.0;
            for (j, item) in items.iter().enumerate() {
                let share = if max > 0.0 { (item.value / max) as f32 } else { 0.0 };
                let value = item.text.clone().unwrap_or_else(|| awui_view::words::js_number_to_string(item.value));
                bars = bars.child(
                    row().key(format!("job-bar-{j}")).w_full().gap(8.0).center_y()
                        .child(el().key("job-bar-label-box").w(label_w).shrink_by(2.0).child(text(item.label.clone()).key("job-bar-label").font(theme::label()).color(t.muted).truncate().min_w(0.0)))
                        .child(row().key("job-bar-track").grow(1.0).min_w(0.0).h(4.0).radius(999.0).clip_rounded(999.0).fill(t.hover())
                            .child(el().key("job-bar-fill").h(4.0).grow(share.max(0.001)).fill(tone_ink(t, item.tone)))
                            .child(el().key("job-bar-rest").h(4.0).grow((1.0 - share.clamp(0.0, 1.0)).max(0.001))))
                        .child(text(value).key("job-block-value").font(theme::label()).color(t.text_2)),
                );
            }
            bars
        }
        JobBlock::Spark { label, values, last, min, max } => {
            let t = &s.theme;
            let lo = min.unwrap_or(0.0);
            let hi = max.unwrap_or_else(|| values.iter().cloned().fold(1.0f64, f64::max));
            let mut bars = row().key("job-spark-bars").grow(1.0).min_w(0.0).h(30.0).gap(2.0).items_end();
            for (j, value) in values.iter().enumerate() {
                let frac = ((value - lo) / (hi - lo).max(1e-9)).clamp(0.0, 1.0) as f32;
                let last_cell = j + 1 == values.len();
                bars = bars.child(
                    el().key(format!("job-spark-bar-{j}")).grow(1.0).max_w(7.0).h((frac.max(0.06)) * 30.0).radius(2.0)
                        .fill(if last_cell { t.accent } else { t.accent.alpha(0.55) }),
                );
            }
            let mut side = col().key("job-spark-side").gap(1.0).items_end().min_w(0.0).shrink();
            if let Some(last) = last {
                side = side.child(text(last.clone()).key("job-spark-last").font(rune::TextStyle::new(13.0, 600.0).lh(18.0)).color(t.text).truncate().max_w(112.0));
            }
            if let Some(label) = label {
                side = side.child(text(label.clone()).key("job-spark-label").font(theme::label()).color(t.muted).truncate().max_w(240.0));
            }
            row().key(key).w_full().gap(12.0).items_end().child(bars).child(side.w_full().min_w(0.0))
        }
        JobBlock::Grid { label, items } => {
            // Past twenty a square a test stops being a shape and becomes a texture.
            if items.len() > 20 {
                return el().key(key);
            }
            let mut grid = col().key(key).w_full().gap(4.0);
            if let Some(label) = label {
                grid = grid.child(block_label(s, "job-grid-label", label));
            }
            let mut cells = row().key("job-grid-cells").w_full().gap(3.0).flex_wrap();
            for (j, item) in items.iter().enumerate() {
                let ink = item.tone.map_or_else(|| t.text.alpha(0.14), |tone| tone_ink(t, Some(tone)));
                cells = cells.child(
                    el().key(format!("job-cell-{j}")).size(10.0, 10.0).radius(3.0).fill(ink)
                        .help(format!("{}{}", item.label, item.text.as_deref().map_or_else(String::new, |text| format!(" {text}")))),
                );
            }
            grid.child(cells)
        }
    }
}

/// One job card: full (head, command, widget or test progress, stage) or flat (the head alone,
/// plus its exit code when it failed). `s.now` is the frame clock; the elapsed words read the
/// wall clock, as the web's `jobElapsed` does.
pub fn job_card(s: &State, job: &JobView, variant: Variant) -> El {
    job_card_titled(s, job, variant, true)
}

/// A job card whose row above already speaks its title (the context panel's): the head keeps
/// its tally, id and clock, which at panel width would otherwise squeeze the title to nothing.
pub fn job_card_untitled(s: &State, job: &JobView, variant: Variant) -> El {
    job_card_titled(s, job, variant, false)
}

fn job_card_titled(s: &State, job: &JobView, variant: Variant, titled: bool) -> El {
    let t = &s.theme;
    let flat = variant == Variant::Flat;
    let status = job.status.as_str();
    let edge = edge_ink(t, status);
    let title = view_title(job).unwrap_or(&job.label).to_string();
    let widget = job.widget.clone();
    let blocks = widget.as_ref().map_or(&[][..], |widget| &widget.blocks);
    let counted = counted_stat(blocks).and_then(|index| blocks.get(index).map(|_| index));
    let failed = failed_share(blocks) as f32;
    let mut head = row().key("job-head").w_full().gap(8.0).center_y()
        .child(mark(t, status));
    if titled {
        head = head.child(text(title.clone()).key("job-title").font(rune::TextStyle::new(13.0, 500.0).lh(19.5)).color(t.text).truncate().grow(1.0).min_w(0.0));
    }
    // Untitled, the tally/headline itself opens the head's text column: it starts where the
    // command and widget start (mark slot + gap past the card's left padding), with the check
    // in that gutter, as the web's head does; its spare room (or a spacer) keeps the chip at the right inset.
    if let Some(index) = counted {
        if let Some(JobBlock::Stat { items }) = blocks.get(index) {
            // Untitled, the tally takes the row's spare room itself: an empty spacer would cost the head a second gap,
            // which at panel width pushed the id chip through the card's right inset.
            let mut tally = row().key("job-tally").gap(6.0).center_y();
            if !titled { tally = tally.grow(1.0); }
            for (j, item) in items.iter().enumerate() {
                if j > 0 {
                    tally = tally.child(el().key("job-tally-dot").size(3.0, 3.0).radius(1.5).fill(t.muted));
                }
                let ink = tone_ink(t, item.tone);
                tally = tally.child(
                    row().key(format!("job-tally-{j}")).gap(4.0).center_y()
                        .child(text(item.text.clone()).key("job-tally-text").font(rune::TextStyle::new(12.0, 600.0).lh(16.0)).color(ink))
                        .child(text(item.label.clone()).key("job-tally-label").font(theme::label()).color(t.muted)),
                );
            }
            head = head.child(tally);
        }
    } else if let Some((words, label)) = widget.as_ref().and_then(|widget| widget.headline.as_ref()) {
        let mut headline = row().key("job-headline").gap(4.0).center_y().w_full().min_w(0.0).shrink()
            .child(text(words.clone()).key("job-headline-text").font(rune::TextStyle::new(15.0, 650.0).lh(20.0)).color(t.text).truncate().shrink());
        if let Some(label) = label {
            headline = headline.child(text(label.clone()).key("job-headline-label").font(theme::label()).color(t.muted).truncate().shrink());
        }
        head = head.child(headline);
    }
    if !titled && counted.is_none() {
        head = head.child(el().key("job-head-spacer").grow(1.0));
    }
    if !flat {
        head = head.child(
            el().key("job-id").px(7.0).py(1.0).radius(999.0).fill(t.text.alpha(0.08)).center().shrink_by(0.0).max_w(140.0)
                .child(text(job.id.clone()).font(theme::mono_small()).color(t.text_2).truncate().min_w(0.0).shrink()),
        );
    }
    // The panel row above already carries the duration; repeating it here would push the
    // tally and chip past the card's right edge at rail width.
    if titled {
        if let Some(elapsed) = view_elapsed(job, s.wall_now()) {
            head = head.child(text(awui_view::words::format_duration(elapsed)).key("job-time").font(theme::small()).color(t.muted));
        }
    }
    let mut card = col().key("job-card")
        .w_full()
        .pl(if flat { 9.0 } else { 14.0 })
        .pr(if flat { 0.0 } else { 12.0 })
        .pt(if flat { 3.0 } else { 9.0 })
        .pb(if flat { 3.0 } else { 10.0 })
        .gap(if flat { 0.0 } else { 4.0 })
        .radius(if flat { 0.0 } else { 14.0 })
        .clip_rounded(if flat { 0.0 } else { 14.0 })
        .fill(if status == "failed" && !flat { t.danger.alpha(0.05) } else if flat { rune::Color::TRANSPARENT } else { t.surface })
        .role("group")
        .label(format!("{title}, {}", status_word(status)))
        .child(head);
    if !flat {
        card = card.border(1.0, t.hairline());
    }
    // The state edge down the card's left side (3 px full, 2 px flat), clear of its corners.
    let (ew, ev) = if flat { (2.0, 3.0) } else { (3.0, 8.0) };
    card = card.child(
        el().key("job-edge").w(ew).radius(2.0).fill(edge).pin(Some(0.0), Some(ev), None, Some(ev)),
    );
    if !flat {
        if view_title(job).is_some() {
            let glyph = if job.kind == "task" { "task" } else { "$" };
            card = card.child(
                row().key("job-command").w_full().gap(4.0).center_y().pl(22.0)
                    .help(job.label.clone())
                    .child(text(glyph.to_string()).key("job-command-mark").font(theme::mono_small()).color(t.muted))
                    .child(text(job.label.clone()).key("job-command-label").font(theme::mono_small()).color(t.muted).truncate().grow(1.0).min_w(0.0)),
            );
        }
        match &widget {
            Some(widget) if !widget.blocks.is_empty() => {
                let mut body = col().key("job-widget").w_full().gap(8.0).pl(22.0).pt(4.0);
                for (i, block) in widget.blocks.iter().enumerate() {
                    if counted == Some(i) {
                        continue;
                    }
                    body = body.child(draw_block(s, i, block, failed, counted.is_some()));
                }
                card = card.child(body);
            }
            _ => {
                if let Some(output) = &job.output {
                    if let Some(progress) = awui_view::output_facts::test_progress(output) {
                        // The card's 14 px left padding plus this 8 px is the web's 22 px column.
                        card = card.child(crate::chat_ui::test_meter_at(s, &progress, (8.0, 0.0, 4.0, 0.0), status == "running"));
                    }
                }
            }
        }
        if counted.is_none() {
            if let Some(stage) = view_stage(job) {
                card = card.child(text(stage.to_string()).key("job-stage").font(theme::mono_small()).color(t.muted).truncate().pl(22.0));
            }
        }
    }
    if status == "failed" {
        if let Some(code) = job.exit_code {
            card = card.child(text(format!("exit {code}")).key("job-exit").font(theme::mono_small()).color(t.danger).truncate().pl(if flat { 22.0 } else { 22.0 }));
        }
    }
    card
}

fn status_word(status: &str) -> &str {
    match status {
        "running" => "Running",
        "done" => "Done",
        "failed" => "Failed",
        "stopped" => "Stopped",
        _ => status,
    }
}

/// The flat cards one call that watched these jobs shows in the thread (`.tool-jobs`).
pub fn flat_jobs(s: &State, jobs: &[JobView]) -> El {
    let mut list = col().key("tool-jobs").w_full().gap(6.0);
    for job in jobs {
        list = list.child(job_card(s, job, Variant::Flat));
    }
    list
}

#[cfg(test)]
mod tests {
    //! A job/test meter's fill against the web's width transition: `.job-track-fill` and `.test-meter-fill`
    //! both change over 0.5 s on `--ease-out`, across growth rows too.
    use std::cell::Cell;
    use std::sync::Mutex;

    use rune::{Cx, El, GrowthSpec, Runtime, col};

    use crate::State;
    use crate::motion_presence_tests::{FRAME, ease_out};

    // The two meter tests share this process-wide static: serialize them.
    static METER: Mutex<()> = Mutex::new(());

    thread_local! { static SHARE: Cell<f32> = const { Cell::new(0.2) }; }

    fn meter(s: &State, _: &mut Cx<State>) -> El {
        // Exercise the actual growth-row case, since Rune otherwise snaps the fill's horizontal edges.
        col().w(400.0).growth(GrowthSpec::default()).child(super::track(s, "job-track", "Progress", SHARE.with(Cell::get), 0.0, s.theme.ok))
    }

    #[test]
    fn a_job_meter_moves_its_fill_as_the_web_frame_by_frame() {
        let _guard = METER.lock().unwrap();
        let mut rt = Runtime::new(State::new(), meter, (400.0, 40.0), rune::Env::new(true, 1.0));
        rt.settle_all();
        rt.frame(FRAME);
        let from = rt.presented("job-track-fill").expect("the fill stands").0[2];
        SHARE.with(|c| c.set(0.7));
        rt.update(|_, _| {});
        let mut worst = 0.0f32;
        let mut report = String::from("t ms | web w | rune w | diff\n");
        let mut got = Vec::new();
        for i in 0..72 {
            rt.frame(FRAME);
            got.push((i, rt.presented("job-track-fill").expect("the fill stands").0[2]));
        }
        rt.settle_all();
        rt.frame(FRAME);
        let to = rt.presented("job-track-fill").unwrap().0[2];
        for (i, w) in got {
            let t = (i + 1) as f64 * FRAME;
            let web = from + (to - from) * ease_out(t, 0.5);
            worst = worst.max((web - w).abs());
            report.push_str(&format!("{:5.1} | {web:6.2} | {w:6.2} | {:5.2}\n", t * 1000.0, w - web));
        }
        println!("job meter fill {from:.1} -> {to:.1}\n{report}");
        assert!(worst <= 0.5, "the fill is {worst} px off the web's 0.5 s ease-out\n{report}");
    }

    #[test]
    fn a_meter_eases_inside_a_growth_row_as_well() {
        let _guard = METER.lock().unwrap();
        let mut rt = Runtime::new(State::new(), meter, (400.0, 40.0), rune::Env::new(true, 1.0));
        rt.settle_all();
        rt.frame(FRAME);
        assert!(rt.presented("job-track").is_some(), "the track is drawn");
        let from = rt.presented("job-track-fill").expect("the fill stands").0[2];
        SHARE.with(|c| c.set(0.7));
        rt.update(|_, _| {});
        let mut worst = 0.0f32;
        for i in 0..72 {
            rt.frame(FRAME);
            let w = rt.presented("job-track-fill").expect("the fill stands").0[2];
            let t = (i + 1) as f64 * FRAME;
            let web = from + (280.0 - from) * ease_out(t, 0.5);
            worst = worst.max((web - w).abs());
        }
        assert!(worst <= 0.5, "growth-row meter is {worst} px off the web curve");
    }
}
