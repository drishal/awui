//! The Compare list's chart: a harness's models by score and price, and the frontier through them (the models no cheaper
//! one outscores). `src/shared/model-frontier.ts` ported, for the server (`catalogue_scores`) and for Rune; the golden cases
//! in `tests/fixtures/view` hold the answers to the web's.

use std::collections::HashMap;
use std::sync::LazyLock;

use awui_client::ModelScore;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::words::js_round;

/// What one catalogue keeps at most: it scores about sixty models today.
pub const MAX_MODEL_SCORES: usize = 400;

/// One model under every name a provider gives it: `us.anthropic.claude-opus-5-6-v1:0`, `anthropic/claude-opus-5.6` and
/// `claude-opus-5-6-20261101` are `claude-opus-5-6`. A `-fast` or `-free` route stays its own model: it has another price.
pub fn model_score_key(id: &str) -> String {
    static STEPS: LazyLock<[(Regex, &str); 5]> = LazyLock::new(|| {
        [(r"[:@\[(].*$", ""), (r"^(?:[a-z]+\.)+([a-z])", "$1"), (r"[._ ]+", "-"), (r"-v1$", ""), (r"-(?:[0-9]{8}|[0-9]{4}-[0-9]{2}-[0-9]{2}|[0-9]{4}|latest)$", "")]
            .map(|(pattern, with)| (Regex::new(pattern).expect("a fixed pattern"), with))
    });
    let lower = id.to_lowercase();
    let mut key = lower.rsplit('/').next().unwrap_or_default().to_string();
    for (step, (pattern, with)) in STEPS.iter().enumerate() {
        key = pattern.replace_all(&key, *with).into_owned();
        if step == 0 { key = key.trim().to_string(); }
    }
    key
}

/// The value most of the routes agree on; the lowest among equals.
fn common(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let runs = sorted.chunk_by(|a, b| a == b);
    runs.fold((0, 0.0), |best, run| if run.len() > best.0 { (run.len(), run[0]) } else { best }).1
}

/// The scored models of a catalogue (provider → `{ models: { id: { int, cost, name } } }`), one per model however many
/// providers sell it. The price is dollars per million tokens, blended three input to one output. Untrusted input: an
/// entry of another shape is left out.
pub fn catalogue_scores(catalogue: &Value) -> Vec<ModelScore> {
    #[derive(Default)]
    struct Found { names: HashMap<String, usize>, scores: Vec<f64>, prices: Vec<f64> }
    let positive = |v: &Value| v.as_f64().filter(|n| n.is_finite() && *n > 0.0);
    let mut found: HashMap<String, Found> = HashMap::new();
    for provider in catalogue.as_object().into_iter().flat_map(|c| c.values()) {
        for (id, model) in provider["models"].as_object().into_iter().flatten() {
            let Some(score) = positive(&model["int"]).filter(|n| *n <= 100.0) else { continue };
            let (Some(input), Some(output)) = (positive(&model["cost"]["input"]), positive(&model["cost"]["output"])) else { continue };
            let price = js_round((3.0 * input + output) / 4.0 * 1000.0) / 1000.0;
            let key = model_score_key(id);
            let plain = key.len() <= 96 && key.starts_with(|c: char| c.is_ascii_alphanumeric()) && key.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
            if price <= 0.0 || !plain { continue }
            let at = found.entry(key).or_default();
            let name = clean_name(model["name"].as_str().unwrap_or_default());
            if !name.is_empty() { *at.names.entry(name).or_default() += 1; }
            at.scores.push(score);
            at.prices.push(price);
        }
    }
    let mut out: Vec<ModelScore> = found
        .into_iter()
        .map(|(key, at)| {
            let name = at.names.into_iter().min_by(|a, b| b.1.cmp(&a.1).then(a.0.len().cmp(&b.0.len())).then_with(|| a.0.cmp(&b.0))).map(|(name, _)| name);
            ModelScore { name: name.unwrap_or_else(|| key.clone()), score: common(&at.scores), price: common(&at.prices), key }
        })
        .collect();
    out.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.price.total_cmp(&b.price)).then_with(|| a.key.cmp(&b.key)));
    out.truncate(MAX_MODEL_SCORES);
    out
}

/// A name as one short line of printable ASCII.
fn clean_name(name: &str) -> String {
    static OTHER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\x20-\x7e]+").expect("a fixed pattern"));
    let line = OTHER.replace_all(name, " ");
    line.trim().chars().take(64).collect::<String>().trim().to_string()
}

/// One dot: a scored model, and the list's own models it stands for (one model through two providers is one dot).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrontierPoint {
    #[serde(flatten)]
    pub score: ModelScore,
    /// `ModelInfo::key`s, in the list's order.
    pub models: Vec<String>,
    /// No cheaper model scores as high.
    pub frontier: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Frontier {
    /// Cheapest first.
    pub points: Vec<FrontierPoint>,
    /// Models of the list the catalogue has no score for.
    pub unscored: usize,
}

/// A model list, as (key, id) pairs, as dots.
pub fn model_frontier<'a>(models: impl IntoIterator<Item = (&'a str, &'a str)>, scores: &[ModelScore]) -> Frontier {
    let by_key: HashMap<&str, &ModelScore> = scores.iter().map(|s| (s.key.as_str(), s)).collect();
    let mut out = Frontier::default();
    let mut at: HashMap<String, usize> = HashMap::new();
    for (key, id) in models {
        let Some(score) = by_key.get(model_score_key(id).as_str()) else { out.unscored += 1; continue };
        let index = *at.entry(score.key.clone()).or_insert_with(|| {
            out.points.push(FrontierPoint { score: (*score).clone(), models: vec![], frontier: false });
            out.points.len() - 1
        });
        out.points[index].models.push(key.to_string());
    }
    out.points.sort_by(|a, b| a.score.price.total_cmp(&b.score.price).then(b.score.score.total_cmp(&a.score.score)).then_with(|| a.score.key.cmp(&b.score.key)));
    let mut best = 0.0;
    for point in &mut out.points {
        point.frontier = point.score.score > best;
        if point.frontier { best = point.score.score; }
    }
    out
}

/// The chart's size and the room its axes take inside it.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct ChartBox { pub width: f64, pub height: f64, pub left: f64, pub right: f64, pub top: f64, pub bottom: f64 }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChartDot { pub key: String, pub x: f64, pub y: f64 }

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChartTick { pub at: f64, pub label: String }

/// A name beside its dot: `x` is where the text starts, `y` its middle.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChartLabel { pub key: String, pub text: String, pub x: f64, pub y: f64 }

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FrontierChart {
    pub dots: Vec<ChartDot>,
    /// The frontier's corners, left to right: flat until the next model outscores it, then up.
    pub line: Vec<(f64, f64)>,
    /// Prices, on a log scale.
    pub x_ticks: Vec<ChartTick>,
    pub y_ticks: Vec<ChartTick>,
    pub labels: Vec<ChartLabel>,
}

const PRICES: [f64; 15] = [0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0];
/// How wide a letter of the chart's small type is taken to be, and how tall its line.
const LETTER: f64 = 5.8;
const LINE: f64 = 13.0;

/// "$0.12", "$1.4", "$25": a price as short as it stays useful.
pub fn price_words(price: f64) -> String {
    let digits = if price >= 10.0 { 1.0 } else if price >= 1.0 { 10.0 } else { 100.0 };
    format!("${}", js_round(price * digits) / digits)
}

/// A row's own words for its dot: "Score 62 · $10 per 1M".
pub fn score_words(model: &ModelScore) -> String {
    format!("Score {} · {} per 1M", model.score, price_words(model.price))
}

/// Where everything of the chart goes, in pixels of `area`.
pub fn frontier_chart(points: &[FrontierPoint], area: ChartBox) -> FrontierChart {
    if points.is_empty() { return FrontierChart::default() }
    let range = |of: fn(&ModelScore) -> f64| points.iter().map(|p| of(&p.score)).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)));
    let ((cheap, dear), (low, high)) = (range(|s| s.price), range(|s| s.score));
    let (x0, x1, y0, y1) = ((cheap / 1.4).ln(), (dear * 1.4).ln(), low - 4.0, high + 4.0);
    let px = |price: f64| area.left + ((price.ln() - x0) / (x1 - x0)) * (area.width - area.left - area.right);
    let py = |score: f64| area.top + ((y1 - score) / (y1 - y0)) * (area.height - area.top - area.bottom);

    let shown: Vec<f64> = PRICES.into_iter().filter(|p| (x0..=x1).contains(&p.ln())).collect();
    let x_ticks = shown.iter().step_by(shown.len().div_ceil(6).max(1)).map(|p| ChartTick { at: px(*p), label: price_words(*p) }).collect();
    let step = [5.0, 10.0, 20.0].into_iter().find(|s| (y1 - y0) / s <= 5.0).unwrap_or(50.0);
    let first = ((y0 / step).ceil() * step).max(0.0);
    let y_ticks = (0..).map(|i| first + f64::from(i) * step).take_while(|s| *s <= y1).map(|s| ChartTick { at: py(s), label: s.to_string() }).collect();

    let dots: Vec<ChartDot> = points.iter().map(|p| ChartDot { key: p.score.key.clone(), x: px(p.score.price), y: py(p.score.score) }).collect();
    let mut line: Vec<(f64, f64)> = vec![];
    for (_, dot) in points.iter().zip(&dots).filter(|(p, _)| p.frontier) {
        if let Some(&(_, y)) = line.last() { line.push((dot.x, y)); }
        line.push((dot.x, dot.y));
    }

    // The frontier's names, best model first, each where it covers no dot and no other name; one without room goes unnamed.
    let mut taken: Vec<[f64; 4]> = dots.iter().map(|d| [d.x - 5.0, d.y - 5.0, d.x + 5.0, d.y + 5.0]).collect();
    let mut labels = vec![];
    for (point, dot) in points.iter().zip(&dots).rev().filter(|(p, _)| p.frontier) {
        let (x, y) = (dot.x, dot.y);
        let wide = point.score.name.encode_utf16().count() as f64 * LETTER;
        // Up and to the left is the side no model can be on: one there would have taken this one's place on the line.
        for (left, middle) in [(x - 9.0 - wide, y - 7.0), (x - 9.0 - wide, y), (x - wide / 2.0, y - 14.0), (x + 9.0, y + 8.0)] {
            let rect = [left, middle - LINE / 2.0, left + wide, middle + LINE / 2.0];
            if rect[0] < area.left || rect[2] > area.width || rect[1] < 0.0 || rect[3] > area.height - area.bottom { continue }
            if taken.iter().any(|t| t[0] < rect[2] && t[2] > rect[0] && t[1] < rect[3] && t[3] > rect[1]) { continue }
            taken.push(rect);
            labels.push(ChartLabel { key: point.score.key.clone(), text: point.score.name.clone(), x: left, y: middle });
            break;
        }
    }
    FrontierChart { dots, line, x_ticks, y_ticks, labels }
}

/// The dot nearest a pointer, within `reach` pixels: a dot is smaller than a finger.
pub fn nearest_dot(dots: &[ChartDot], x: f64, y: f64, reach: f64) -> Option<&str> {
    let mut best = None;
    let mut least = reach * reach;
    for dot in dots {
        let far = (dot.x - x) * (dot.x - x) + (dot.y - y) * (dot.y - y);
        if far > least { continue }
        least = far;
        best = Some(dot.key.as_str());
    }
    best
}
