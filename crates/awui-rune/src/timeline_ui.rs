//! Turn timing and file timeline. Time values come from `awui-view::waterfall`; file comparisons
//! and restore previews come from the server. Local state never projects a restore that isn't complete.
use rune::{col, el, row, text, El};
use rune_kit::*;
use serde_json::Value;
use crate::theme::{self, Theme};
use crate::ui::icons;
use crate::{State, dialog};
use awui_view::side::End;

#[derive(Default)]
pub struct Restore {
    pub turn: Option<u64>,
    pub preview: Option<Value>,
    pub skipped: std::collections::BTreeSet<String>,
    pub fork: bool,
    pub busy: bool,
    pub error: Option<String>,
    pub undo: Option<(String, Vec<String>)>,
    pub receipt: Option<String>,
    pub hold_at: Option<f64>,

}
impl Restore {
    pub fn paths(&self) -> Vec<String> {
        let empty = Vec::new();
        awui_view::side::selected_paths(self.preview.as_ref().and_then(|x| x.get("files")).and_then(Value::as_array).unwrap_or(&empty), &self.skipped)
    }
}

#[derive(Default)]
pub struct Timeline {
    pub open: bool,
    pub side: bool,
    pub chat_id: String,
    pub turn: Option<usize>,
    pub points: Option<Value>,
    pub from: Option<End>,
    pub to: End,
    pub comparison: Option<Value>,
    pub error: Option<String>,
    pub restore: Restore,
    /// The timing row whose hover/focus holds its start/end and slowest facts.
    pub timing_hover: Option<usize>,
}
impl Timeline {
    pub fn choose(&mut self, pick: End) -> (u64, End) {
        let mut from = self.from.clone().unwrap_or(End::Turn(1));
        awui_view::side::choose_end(&mut from, &mut self.to, &pick);
        self.from = Some(from.clone());
        self.comparison = None;
        let answer_from = if matches!(from, End::Now) { 1 } else { match from { End::Turn(n) => n, _ => 1 } };
        (answer_from, self.to.clone())
    }
}

pub fn timing_dialog(s: &State, window: (f32, f32)) -> Option<El> {
    let at = s.timeline.turn?;
    let turn = if s.timeline.side { &s.side.source } else { &s.source }.get(at)?;
    let t = &s.theme;
    let width = (window.0 * 0.68).clamp(560.0, window.0 - 24.0);
    Some(dialog::shell(s, "timing", "Timing", width, window, close_timeline, timing_body(s, turn, width - 40.0)))
}

pub fn file_dialog(s: &State, window: (f32, f32)) -> Option<El> {
    if !s.timeline.open || s.timeline.turn.is_some() { return None; }
    let width = (window.0 * 0.68).clamp(560.0, window.0 - 24.0);
    Some(dialog::shell(s, "timeline", "File timeline", width, window, close_timeline, body(s, width)))
}

pub fn restore_dialog(s: &State, window: (f32, f32)) -> Option<El> {
    let turn = s.timeline.restore.turn?;
    let t = &s.theme;
    let r = &s.timeline.restore;
    let mut body = col().w_full().px(20.0).py(16.0).gap(12.0)
        .child(text(format!("Puts files back as they were before turn {turn}'s prompt. The conversation stays as it is.")).font(theme::small()).color(t.muted).wrap());
    if let Some(files) = r.preview.as_ref().and_then(|x| x.get("files")).and_then(Value::as_array) {
        for (i, file) in files.iter().enumerate() {
            let path = file["path"].as_str().unwrap_or("").to_string();
            let selected = !r.skipped.contains(&path);
            let held = path.clone();
            let change = match file["change"].as_str().unwrap_or("") {
                "delete" => "deleted (new since)",
                "recreate" => "brought back (deleted since)",
                _ => "put back",
            };
            body = body.child(row().w_full().h(36.0).px(10.0).gap(8.0).radius(8.0).center_y().hover(t.hover())
                .role("checkbox").label(format!("{path}, {change}")).checked(selected).focusable(true)
                .on_press(move |s: &mut State| {
                    if !s.timeline.restore.skipped.remove(&held) { s.timeline.restore.skipped.insert(held.clone()); }
                })
                .child(crate::ui::icon(format!("restore-selected-{i}"), if selected { icons::CHECK } else { icons::CIRCLE }, 14.0, if selected { t.accent } else { t.muted }))
                .child(text(path.clone()).font(theme::mono_target()).color(t.text).truncate().grow(1.0).min_w(0.0))
                .child(text(change).font(theme::label()).color(t.muted)));
        }
    } else {
        body = body.child(note(t, "Comparing the saved files to the working tree…"));
    }
    let supports_fork = s.session.as_ref().is_some_and(|session| session.value["capabilities"]["supportsFork"].as_bool().unwrap_or(false));
    if supports_fork && turn > 1 {
        body = body.child(crate::controls::switch(s, "restore-fork".into(), r.fork, &format!("Also fork the conversation from before turn {turn}"), |s: &mut State| s.timeline.restore.fork = !s.timeline.restore.fork));
    }
    if let Some(error) = &r.error {
        body = body.child(text(error.clone()).font(theme::small()).color(t.danger).wrap());
    }
    if let Some(receipt) = &r.receipt {
        body = body.child(note(t, receipt));
        body = body.child(Button::new("Put back").variant(ButtonVariant::Outline).control_size(ControlSize::Small).on_press(|s: &mut State| s.put_back()).build(&s.kit).key("restore-put-back"));
    }
    body = body.child(note(t, "Hold Undo for 600 ms. Releasing early cancels. Only selected files are changed."));
    let hold = el().key("restore-hold").on_drag(|s: &mut State, d: &mut rune::Drag, _tx: &mut rune::Tx| {
        if d.phase == rune::Phase::Down { s.timeline.restore.hold_at = Some(s.now); }
        if d.phase == rune::Phase::Up { s.timeline.restore.hold_at = None; }
    }).child(Button::new(if r.busy { "Undoing…".into() } else { format!("Undo {} files", r.paths().len()) }).variant(ButtonVariant::Contrast).disabled(r.paths().is_empty() || r.busy).build(&s.kit).key("restore-undo"));
    body = body.child(row().w_full().gap(8.0)
        .child(el().grow(1.0))
        .child(Button::new("Cancel").variant(ButtonVariant::Outline).on_press(close_restore).build(&s.kit).key("restore-cancel"))
        .child(hold));
    Some(dialog::shell(s, "restore", "Undo file changes", 680.0, window, close_restore, body))
}
fn note(t: &Theme, content: &str) -> El { text(content.to_string()).font(theme::small()).color(t.muted).wrap() }
fn close_restore(s: &mut State) { s.timeline.restore.turn = None; s.timeline.restore.hold_at = None; }
fn close_timeline(s: &mut State) { s.timeline.open = false; s.timeline.turn = None; }

pub(crate) fn turn_hover(turn: &awui_view::turns::Turn) -> Option<String> {
    // The answer hover is the turn's own speed, never a session average; no measurements yet means no invented label.
    let timing = awui_view::turn_time::turn_timing(turn, None);
    awui_view::turn_time::timing_label(&timing)
}

fn timing_body(s: &State, turn: &awui_view::turns::Turn, width: f32) -> El {
    let t = &s.theme;
    let mut tools = serde_json::Map::new();
    for item in turn.process.iter().chain(&turn.work_after) {
        let awui_view::turns::ChatItem::Tool(tool) = item else { continue };
        let sentence = awui_view::tool_row::tool_sentence(tool, &s.workspace_path);
        tools.insert(tool.id.clone(), serde_json::json!({"label":sentence.text,"chip":awui_view::tool_kinds::tool_kind(tool)}));
    }
    let waterfall = awui_view::waterfall::turn_waterfall(turn, &Value::Object(tools), s.now * 1000.0);
    let mut body = col().key("timing-body").w_full().px(20.0).py(16.0).gap(6.0);
    if waterfall.rows.is_empty() {
        return body.child(note(t, "The harness did not report times for this turn."));
    }
    let end = waterfall.rows.iter().map(|row| row.end).fold(0.0f64, f64::max);
    body = body.child(text(format!("{} from prompt to settle", awui_view::waterfall::at_label(end))).font(theme::small()).color(t.muted));
    if let Some(hovered) = s.timeline.timing_hover.filter(|hovered| *hovered < waterfall.rows.len()) {
        body = body.child(row().key("waterfall-hover").w_full().radius(8.0).fill(t.code_bg()).px(10.0).py(6.0)
            .child(text(awui_view::waterfall::row_name(&waterfall.rows[hovered])).font(theme::small()).color(t.muted).wrap()));
    }
    let labels = (width * 0.35).clamp(150.0, 240.0);
    let track = (width - labels - 80.0).max(64.0);
    for (i, row) in waterfall.rows.iter().enumerate() {
        let ink = if row.slowest { t.warn } else { match row.kind {
            awui_view::waterfall::WaterfallKind::Thinking => t.thinking,
            awui_view::waterfall::WaterfallKind::Reply => t.ok,
            awui_view::waterfall::WaterfallKind::Agent | awui_view::waterfall::WaterfallKind::Subagent => t.orange,
            _ => t.accent,
        }};
        let left = (row.start / waterfall.total.max(1.0) * track as f64) as f32;
        let w = ((row.end - row.start).max(1.0) / waterfall.total.max(1.0) * track as f64).max(2.0) as f32;
        let tick = el().w(track).h(14.0).child(el().absolute(left, 2.0).w(w).h(10.0).radius(2.0).fill(ink.alpha(if row.running { 0.55 } else { 1.0 })));
        body = body.child(rune::row().key(format!("timing-{i}")).w_full().h(30.0).center_y().hover(t.hover()).role("listitem").label(awui_view::waterfall::row_name(row)).focusable(true)
            .on_hover_change(move |s: &mut State, inside: bool, _tx: &mut rune::Tx| {
                s.timeline.timing_hover = inside.then_some(i);
            })
            .child(text("  ".repeat(row.depth as usize) + &row.label).font(theme::label()).color(if row.depth > 0 { t.muted } else { t.text_2 }).truncate().w(labels))
            .child(tick)
            .child(text(awui_view::waterfall::at_label(row.end - row.start)).font(theme::mono_small()).color(t.muted).w(60.0)));
    }
    body
}

fn body(s: &State, width: f32) -> El {
    let t = &s.theme;
    let mut rail = row().key("timeline-stops").w_full().pb(12.0).gap(4.0).scroll(rune::ScrollSpec { stick_bottom: false });
    for point in s.timeline.points.as_ref().and_then(|x| x.get("points")).and_then(Value::as_array).into_iter().flatten() {
        let turn = point["turn"].as_u64().unwrap_or(1);
        let end = End::Turn(turn);
        let active = s.timeline.from.as_ref() == Some(&end);
        let selected = s.timeline.to == end;
        let key = format!("timeline-stop-{turn}");
        rail = rail.child(stop(s, key, &point["prompt"].as_str().unwrap_or("Prompt"), end, active || selected));
    }
    rail = rail.child(stop(s, "timeline-now".into(), "now", End::Now, s.timeline.to == End::Now));
    let mut body = col().key("timeline-body").w_full().px(18.0).py(16.0).gap(12.0).child(rail);
    let empty = Vec::new();
    for (i, file) in s.timeline.comparison.as_ref().and_then(|x| x.get("files")).and_then(Value::as_array).unwrap_or(&empty).iter().enumerate() {
        let path = file["path"].as_str().unwrap_or("").to_string();
        let mut card = col().key(format!("timeline-file-{i}")).w_full().px(12.0).py(10.0).radius(10.0).gap(8.0).fill(t.surface).border(1.0, t.hairline())
            .child(row().w_full().gap(6.0)
                .child(text(path).font(theme::mono_small()).color(t.text).wrap().grow(1.0).min_w(0.0))
                .child(text(file["change"].as_str().unwrap_or("modified")).font(theme::label()).color(t.muted))
                .child(text(format!("+{} −{}", file["diff"]["added"].as_f64().unwrap_or(0.0), file["diff"]["removed"].as_f64().unwrap_or(0.0))).font(theme::mono_small()).color(t.muted)));
        let rows = awui_view::fold::diff_rows(file);
        card = card.child(crate::chat_ui::diff(t, &rows));
        body = body.child(card);
    }
    if s.timeline.comparison.is_some() && !s.timeline.comparison.as_ref().and_then(|x| x.get("files")).and_then(Value::as_array).is_some_and(|x| !x.is_empty()) {
        body = body.child(note(t, "There is no file difference to show between these points."));
    }
    if s.timeline.comparison.is_none() {
        body = body.child(note(t, "Pick a named checkpoint to compare it with the next one."));
    }
    let can_restore = s.timeline.from.is_some() && !s.timeline.side;
    body = body.child(row().w_full().gap(8.0)
        .child(text(if let Some(from) = &s.timeline.from { format!("From {} to {}", match from { End::Turn(n) => format!("#{n}"), End::Now => "now".into() }, match &s.timeline.to { End::Turn(n) => format!("#{n}"), End::Now => "now".into() }) } else { "Loading your checkpoints…".into() }).font(theme::small()).color(t.muted).grow(1.0).min_w(0.0))
        .child(Button::new("Undo to before…").variant(ButtonVariant::Outline).control_size(ControlSize::Small).disabled(!can_restore)
            .on_press(|s: &mut State| s.open_restore()).build(&s.kit).key("timeline-undo")));
    body
}

fn stop(s: &State, key: String, prompt: &str, end: End, selected: bool) -> El {
    let t = &s.theme;
    let short: String = prompt.chars().take(16).collect();
    let label = match &end { End::Turn(n) => format!("#{n}"), End::Now => "Now".into() };
    col().key(key).w(104.0).items_center().gap(5.0)
        .child(el().w_full().h(2.0).fill(if selected { t.accent } else { t.hairline_strong() }))
        .child(row().h(30.0).px(9.0).radius(15.0).center().role("button").label(format!("{prompt}, {label}")).focusable(true).hover(t.hover())
            .checked(selected).fill(if selected { t.accent } else { t.surface }).border(2.0, if selected { t.accent } else { t.hairline_strong() })
            .on_press({ let end = end.clone(); move |s: &mut State| s.pick_timeline_end(end.clone()) })
            .child(text(label).font(theme::label()).color(if selected { t.accent_fg } else { t.text_2 })))
        .child(text(short).font(theme::label()).color(t.text_2).truncate().max_w(104.0))
}
