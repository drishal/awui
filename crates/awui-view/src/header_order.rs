//! The chat header's tools in a person's stored order, ported from `src/web/header-order.ts`.
//! Hidden tools retain their whole-order slots during a shown-tool move. Browser state and pointer events stay in the host.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HeaderTool { Document, Terminal, Github, Context, Split, Commands, Menu }

pub const HEADER_DEFAULT: [HeaderTool; 7] = [HeaderTool::Document, HeaderTool::Terminal, HeaderTool::Github, HeaderTool::Context, HeaderTool::Split, HeaderTool::Commands, HeaderTool::Menu];

/// Read unknown JSON defensively; retain known ids once, and place missing ids beside their default neighbours.
pub fn read_header_order(raw: &serde_json::Value) -> Vec<HeaderTool> {
    let mut out = Vec::new();
    if let Some(ids) = raw.as_array() {
        for id in ids {
            let Ok(tool) = serde_json::from_value::<HeaderTool>(id.clone()) else { continue; };
            if !out.contains(&tool) { out.push(tool); }
        }
    }
    for (i, id) in HEADER_DEFAULT.into_iter().enumerate() {
        if out.contains(&id) { continue; }
        let before = HEADER_DEFAULT[..i].iter().rev().find(|previous| out.contains(previous));
        let at = before.map_or(0, |previous| out.iter().position(|tool| tool == previous).unwrap() + 1);
        out.insert(at, id);
    }
    out
}

pub fn same_order(a: &[HeaderTool], b: &[HeaderTool]) -> bool { a == b }

/// Move one visible tool and deal the visible set back into its former slots; hidden entries stay put.
pub fn move_shown(order: &[HeaderTool], shown: &[HeaderTool], from: f64, to: f64) -> Option<Vec<HeaderTool>> {
    let target = js_clamp_index(to, shown.len());
    if from < 0.0 || from >= shown.len() as f64 || target == from { return None; }
    let from = from as usize;
    let target = target as usize;
    let mut moved = shown.to_vec();
    let id = moved.remove(from);
    moved.insert(target, id);
    let mut next = 0;
    Some(order.iter().map(|tool| {
        if !shown.contains(tool) { return *tool; }
        let replacement = moved[next];
        next += 1;
        replacement
    }).collect())
}

/// An icon's position when its drag began, in viewport pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ToolRect { pub left: f64, pub width: f64 }

/// Compute the new slot from the dragged tool's middle and every row middle.
pub fn tool_slot(rects: &[ToolRect], from: f64, dx: f64) -> f64 {
    let Some(mine) = rect_at(rects, from) else { return from; };
    let middle = mine.left + mine.width / 2.0 + dx;
    let mut slot = 0.0;
    for (i, rect) in rects.iter().enumerate() {
        let theirs = rect.left + rect.width / 2.0;
        if ((i as f64) < from && theirs < middle) || ((i as f64) > from && theirs <= middle) { slot += 1.0; }
    }
    slot
}

/// Keep a dragged tool's middle between the outer tools' middles.
pub fn clamp_tool_drag(rects: &[ToolRect], from: f64, dx: f64) -> f64 {
    let Some(mine) = rect_at(rects, from) else { return 0.0; };
    let Some(first) = rects.first() else { return 0.0; };
    let Some(last) = rects.last() else { return 0.0; };
    let middle = mine.left + mine.width / 2.0;
    (first.left + first.width / 2.0 - middle).max((last.left + last.width / 2.0 - middle).min(dx))
}

/// Move passed icons one dragged width plus gap toward the dragged icon's origin.
pub fn tool_shift(rects: &[ToolRect], i: f64, from: f64, to: f64) -> f64 {
    let Some(mine) = rect_at(rects, from) else { return 0.0; };
    if i == from { return 0.0; }
    let gap = match (rects.first(), rects.get(1)) {
        (Some(a), Some(b)) => (b.left - (a.left + a.width)).max(0.0),
        _ => 0.0,
    };
    let step = mine.width + gap;
    if from < to && i > from && i <= to { return -step; }
    if to < from && i >= to && i < from { return step; }
    0.0
}

/// JavaScript's Math.min and Math.max produce a fractional or NaN bound rather than an extra validity check.
fn js_clamp_index(value: f64, len: usize) -> f64 { 0.0f64.max((len as f64 - 1.0).min(value)) }
fn rect_at(rects: &[ToolRect], index: f64) -> Option<ToolRect> {
    if !index.is_finite() || index.fract() != 0.0 || index < 0.0 { return None; }
    rects.get(index as usize).copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const ALL: [HeaderTool; 7] = HEADER_DEFAULT;
    const TOOLS: [HeaderTool; 4] = [HeaderTool::Context, HeaderTool::Split, HeaderTool::Commands, HeaderTool::Menu];

    fn tools(values: &[HeaderTool]) -> Vec<HeaderTool> { values.to_vec() }
    fn rects() -> Vec<ToolRect> { [0.0, 36.0, 72.0, 108.0].into_iter().map(|left| ToolRect { left, width: 32.0 }).collect() }

    #[test]
    fn reads_the_default_when_storage_is_not_a_list() {
        assert_eq!(read_header_order(&json!(null)), ALL);
        assert_eq!(read_header_order(&json!({"menu": 1})), ALL);
    }

    #[test]
    fn restores_unknown_repeated_and_missing_tools_in_default_neighbourhoods() {
        assert_eq!(read_header_order(&json!(["menu", "commands", "split", "context", "github", "terminal", "document"])), [HeaderTool::Menu, HeaderTool::Commands, HeaderTool::Split, HeaderTool::Context, HeaderTool::Github, HeaderTool::Terminal, HeaderTool::Document]);
        assert_eq!(read_header_order(&json!(["menu", "bogus", 7, "menu", "document"])), [HeaderTool::Menu, HeaderTool::Document, HeaderTool::Terminal, HeaderTool::Github, HeaderTool::Context, HeaderTool::Split, HeaderTool::Commands]);
        assert_eq!(read_header_order(&json!(["commands", "context", "document", "terminal", "github", "menu"])), [HeaderTool::Commands, HeaderTool::Context, HeaderTool::Split, HeaderTool::Document, HeaderTool::Terminal, HeaderTool::Github, HeaderTool::Menu]);
        assert_eq!(read_header_order(&json!(["menu"]))[0], HeaderTool::Document);
    }

    #[test]
    fn moves_among_every_icon_and_keeps_hidden_icons_in_their_slots() {
        assert_eq!(move_shown(&ALL, &ALL, 6.0, 0.0).unwrap(), [HeaderTool::Menu, HeaderTool::Document, HeaderTool::Terminal, HeaderTool::Github, HeaderTool::Context, HeaderTool::Split, HeaderTool::Commands]);
        assert_eq!(move_shown(&ALL, &ALL, 0.0, 2.0).unwrap(), [HeaderTool::Terminal, HeaderTool::Github, HeaderTool::Document, HeaderTool::Context, HeaderTool::Split, HeaderTool::Commands, HeaderTool::Menu]);
        assert_eq!(move_shown(&ALL, &TOOLS, 3.0, 2.0).unwrap(), [HeaderTool::Document, HeaderTool::Terminal, HeaderTool::Github, HeaderTool::Context, HeaderTool::Split, HeaderTool::Menu, HeaderTool::Commands]);
        assert_eq!(move_shown(&ALL, &TOOLS, 0.0, 3.0).unwrap()[..3], ALL[..3]);
    }

    #[test]
    fn no_change_returns_none_and_a_move_past_the_end_clamps() {
        assert_eq!(move_shown(&ALL, &ALL, 2.0, 2.0), None);
        assert_eq!(move_shown(&ALL, &ALL, 9.0, 0.0), None);
        assert_eq!(move_shown(&ALL, &ALL, 5.0, 40.0).unwrap(), [HeaderTool::Document, HeaderTool::Terminal, HeaderTool::Github, HeaderTool::Context, HeaderTool::Split, HeaderTool::Menu, HeaderTool::Commands]);
        assert!(!same_order(&move_shown(&ALL, &ALL, 0.0, 1.0).unwrap(), &ALL));
        assert_eq!(tools(&ALL), ALL);
    }

    #[test]
    fn middle_crossings_select_a_drop_slot() {
        let rects = rects();
        for (from, dx, expected) in [(0.0, 0.0, 0.0), (0.0, 21.0, 0.0), (0.0, 40.0, 1.0), (0.0, 80.0, 2.0), (0.0, 108.0, 3.0), (3.0, -40.0, 2.0), (3.0, -108.0, 0.0)] {
            assert_eq!(tool_slot(&rects, from, dx), expected);
        }
    }

    #[test]
    fn clamps_the_drag_to_outer_middles() {
        let rects = rects();
        assert_eq!(clamp_tool_drag(&rects, 0.0, -50.0), 0.0);
        assert_eq!(clamp_tool_drag(&rects, 0.0, 500.0), 108.0);
        assert_eq!(clamp_tool_drag(&rects, 2.0, -500.0), -72.0);
    }

    #[test]
    fn passed_icons_step_aside_by_width_and_gap() {
        let rects = rects();
        assert_eq!((0..4).map(|i| tool_shift(&rects, i as f64, 0.0, 2.0)).collect::<Vec<_>>(), [0.0, -36.0, -36.0, 0.0]);
        assert_eq!((0..4).map(|i| tool_shift(&rects, i as f64, 3.0, 1.0)).collect::<Vec<_>>(), [0.0, 36.0, 36.0, 0.0]);
        assert_eq!(tool_shift(&rects, 1.0, 1.0, 1.0), 0.0);
    }
}
