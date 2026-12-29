//! Compare's chart in the model picker (`FrontierChart.tsx`): the listed models by score and price, and the frontier
//! through the ones no cheaper model outscores. Where everything goes is `awui_view::model_frontier`'s; this draws it and
//! hands a pointer to the list under it, which is also its table. The scores are the server's (config.yml's
//! `model_scores`, off by default): with the setting off it answers none, and Compare is the list alone.

use awui_client::{ModelInfo, ModelScore};
use awui_view::model_frontier::{frontier_chart, model_frontier, nearest_dot, price_words, ChartBox, FrontierPoint};
use rune::{Color, El, LineCap, Path, Shape, TextStyle, col, el, row, text};

use crate::State;
use crate::theme;

/// The chart's height and the room its axes take (`FrontierChart.tsx`).
pub(crate) const HEIGHT: f32 = 156.0;
const SHORT: f32 = 124.0;
/// What it takes of a panel with `room` beside its chip: less where that is short, so its list still has rows to show.
pub(crate) fn height(room: f32) -> f32 { if room < 480.0 { SHORT } else { HEIGHT } }
const LEFT: f32 = 28.0;
const RIGHT: f32 = 10.0;
/// Its own margin inside the panel (`.frontier`).
const MARGIN: f32 = 8.0;
/// How far from a dot a pointer still means it.
const REACH: f64 = 22.0;
/// A dot, and the ring that marks the highlighted one.
const DOT: f32 = 4.5;
const RING: f32 = 8.0;

/// The catalogue's scores as this window last read them, kept so the chart is there at once the next time.
#[derive(Default)]
pub(crate) struct Scores {
    pub models: Vec<ModelScore>,
    pub rx: Option<std::sync::mpsc::Receiver<Vec<ModelScore>>>,
}

/// Ask the server for the scores; it answers from its own copy, so each Compare may ask.
pub(crate) fn load(s: &mut State) {
    if s.scores.rx.is_some() { return; }
    let Some(client) = s.base.clone().and_then(|base| awui_client::Client::new(&base).ok()) else { return };
    let (tx, rx) = std::sync::mpsc::channel();
    s.scores.rx = Some(rx);
    std::thread::spawn(move || {
        // No chart is the whole effect of a server that cannot say: the sender drops, and the last answer stands.
        if let Ok(answer) = client.model_scores() { let _ = tx.send(answer.models); }
    });
}

/// Whether the scores have just arrived.
pub(crate) fn receive(s: &mut State, tx: &mut rune::Tx) -> bool {
    let Some(rx) = &s.scores.rx else { return false };
    match rx.try_recv() {
        Ok(models) => {
            s.scores.rx = None;
            let new = models != s.scores.models;
            s.scores.models = models;
            // The chart takes its room from the list: the highlight is brought back into it.
            if let Some(picker) = s.picker.as_mut().filter(|p| new && p.comparing) { picker.middle = true; }
            new
        }
        Err(std::sync::mpsc::TryRecvError::Empty) => { tx.wake_after(std::time::Duration::from_millis(16)); false }
        Err(std::sync::mpsc::TryRecvError::Disconnected) => { s.scores.rx = None; false }
    }
}

/// The rows' dots, cheapest first; none when there are not two to compare.
pub(crate) fn points(s: &State, rows: &[ModelInfo]) -> Vec<FrontierPoint> {
    if s.scores.models.is_empty() { return vec![]; }
    let points = model_frontier(rows.iter().map(|m| (m.key.as_str(), m.id.as_str())), &s.scores.models).points;
    if points.len() > 1 { points } else { vec![] }
}

fn small(weight: f32) -> TextStyle { TextStyle::new(11.0, weight).lh(14.0) }

/// The chart in its fold: `points` empty is the fold shut. `active` and `current` are model keys.
pub(crate) fn fold(s: &State, points: Vec<FrontierPoint>, active: Option<&str>, current: Option<&str>, near: bool, height: f32) -> El {
    let open = !points.is_empty();
    let body = crate::fold_give::sized(col(), open, None).key("model-frontier-fold").w_full().clip_rounded(0.0)
        .fold_glide(if open { theme::SPRING } else { theme::FOLD_CLOSE });
    if open { body.child(chart(s, points, active, current, near, height)) } else { body }
}

fn chart(s: &State, points: Vec<FrontierPoint>, active: Option<&str>, current: Option<&str>, near: bool, height: f32) -> El {
    let t = &s.theme;
    let panel = rune::memo::layout_with("model-sheet", |r| r[2]).filter(|w| *w > 0.0).unwrap_or(438.0);
    let width = panel - 2.0 * MARGIN;
    let drawn = frontier_chart(&points, ChartBox { width: width.into(), height: height.into(), left: LEFT.into(), right: RIGHT.into(), top: 20.0, bottom: 24.0 });
    let has = |p: &FrontierPoint, key: Option<&str>| key.is_some_and(|key| p.models.iter().any(|m| m == key));
    let lit = points.iter().position(|p| has(p, active));
    let word = |words: &str, ink: Color| text(words.to_string()).font(small(400.0)).color(ink);

    let mut face = el().key("model-frontier-face").size(width, height);
    for tick in &drawn.y_ticks {
        let y = tick.at as f32;
        face = face.child(el().absolute(LEFT, y.round()).size(width - LEFT - RIGHT, 1.0).fill(t.hairline()))
            .child(row().absolute(0.0, y - 7.0).w(LEFT - 6.0).justify_end().child(word(&tick.label, t.muted)));
    }
    for tick in &drawn.x_ticks {
        face = face.child(row().absolute(tick.at as f32 - 30.0, height - 16.0).w(60.0).center().child(word(&tick.label, t.muted)));
    }
    face = face.child(word("Score by price per million tokens", t.muted).absolute(8.0, 2.0));
    let corners: Vec<String> = drawn.line.iter().map(|(x, y)| format!("{x:.1} {y:.1}")).collect();
    if corners.len() > 1 {
        let line = Path::from_svg(&format!("M{}", corners.join(" L")));
        face = face.child(el().key("model-frontier-line").absolute(0.0, 0.0).size(width, height)
            .shape(Shape::new().view_box(width, height).stroke_path(&line, 2.0, LineCap::Round, t.accent.alpha(0.55))));
    }
    for (i, (point, dot)) in points.iter().zip(&drawn.dots).enumerate() {
        let ring = if Some(i) == lit { 1.0 } else if has(point, current) { 0.4 } else { 0.0 };
        // Each mark is cut out of what it overlaps by a ring of the panel's own face. A filter or a search moves a dot to
        // its new place on the new scale.
        face = face.child(el().key(format!("model-dot-{}", point.score.key)).absolute(0.0, 0.0).size(2.0 * RING + 2.0, 2.0 * RING + 2.0).center()
            .offset(dot.x as f32 - RING - 1.0, dot.y as f32 - RING - 1.0).offset_motion(theme::ENTER)
            .child(el().absolute(0.0, 0.0).size(2.0 * RING + 2.0, 2.0 * RING + 2.0).radius(RING + 1.0).border(2.0, t.text).opacity(ring).opacity_motion(theme::HOVER))
            .child(el().size(2.0 * DOT + 2.0, 2.0 * DOT + 2.0).radius(DOT + 1.0).fill(t.raised()).center()
                .child(el().size(2.0 * DOT, 2.0 * DOT).radius(DOT).fill(if point.frontier { t.accent } else { t.muted }))));
    }
    for label in drawn.labels.iter().filter(|l| lit.is_none_or(|i| points[i].score.key != l.key)) {
        face = face.child(word(&label.text, t.text_2).absolute(label.x as f32, label.y as f32 - 7.0));
    }
    if let Some(i) = lit {
        let (point, x, y) = (&points[i].score, drawn.dots[i].x as f32, drawn.dots[i].y as f32);
        let words = |words: String, weight: f32, ink: Color| text(words).font(TextStyle::new(12.0, weight).lh(16.0)).color(ink);
        let (left, right) = if x > width / 2.0 { (None, Some(width - x - 12.0)) } else { (Some(x - 12.0), None) };
        let (top, bottom) = if y < 52.0 { (Some(y + 12.0), None) } else { (None, Some(height - y + 12.0)) };
        face = face.child(row().key("model-frontier-tip").pin(left, top, right, bottom).px(8.0).py(4.0).gap(8.0).radius(8.0)
            .fill(t.raised()).border(1.0, t.hairline_strong())
            .child(words(point.name.clone(), 600.0, t.text))
            .child(words(format!("{} · {}", point.score, price_words(point.price)), 400.0, t.muted)));
    }

    let best: Vec<&str> = points.iter().filter(|p| p.frontier).map(|p| p.score.name.as_str()).collect();
    let words = format!("{} models by score and price. Best at their price: {}", points.len(), best.join(", "));
    let dots = drawn.dots;
    let models: Vec<(String, Vec<String>)> = points.into_iter().map(|p| (p.score.key, p.models)).collect();
    row().w_full().px(MARGIN).child(face.key("model-frontier").role("img").label(words).focusable(false)
        .cursor(if near { rune::Cursor::Pointer } else { rune::Cursor::Default })
        .on_pointer_move_local(move |s: &mut State, at: rune::PointerEvent, tx: &mut rune::Tx| {
            let hit = nearest_dot(&dots, at.x.into(), at.y.into(), REACH).and_then(|key| models.iter().find(|(k, _)| k == key));
            if !crate::picker_ui::point_at(s, hit.map(|(_, keys)| keys.as_slice()), tx) { tx.live_only(); }
        })
        .on_hover_change(|s: &mut State, inside, tx: &mut rune::Tx| {
            if inside || !crate::picker_ui::point_at(s, None, tx) { tx.live_only(); }
        })
        // A press is the row's own: the pointer that made it has already put the highlight on its dot.
        .on_press(|s: &mut State| if s.picker.as_ref().is_some_and(|p| p.near) { crate::picker_ui::choose_active(s) }))
}
