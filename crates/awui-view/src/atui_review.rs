//! The terminal review's row cursor and folded gaps (`src/atui/review.ts`).
use awui_client::DiffLine;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
#[allow(clippy::large_enum_variant)]
pub enum ReviewRow {
    File { file: usize, path: String, added: f64, removed: f64 },
    Edit { file: usize, label: String },
    Line {
        file: usize,
        path: String,
        key: String,
        line: DiffLine,
        #[serde(default, skip_serializing_if = "no_show")]
        shown: bool
    },
}

fn no_show(shown: &bool) -> bool { !*shown }

pub fn review_rows(files: &[crate::review::FileChanges]) -> Vec<ReviewRow> {
    let mut rows = Vec::new();
    for (file, change) in files.iter().enumerate() {
        rows.push(ReviewRow::File { file, path: change.path.clone(), added: change.added, removed: change.removed });
        for edit in &change.edits {
            let Some(diff) = &edit.tool.diff else { continue };
            let lines = diff.extra.get("lines").or_else(|| edit.tool.extra.get("diff").and_then(|diff| diff.get("lines"))).and_then(|lines| serde_json::from_value::<Vec<DiffLine>>(lines.clone()).ok()).unwrap_or_default();
            rows.push(ReviewRow::Edit { file, label: format!("{}{}", if edit.turn > 0.0 { format!("turn {} · ", edit.turn) } else { String::new() }, edit.tool.name) });
            for (index, line) in lines.into_iter().enumerate() {
                rows.push(ReviewRow::Line { file, path: change.path.clone(), key: crate::review::comment_key(&edit.tool.id, index), line, shown: false });
            }
        }
    }
    rows
}

pub fn stop(row: Option<&ReviewRow>) -> bool {
    matches!(row, Some(ReviewRow::Line { line, shown: false, .. }) if crate::review::commentable(line))
}

pub fn first_stop(rows: &[ReviewRow]) -> isize { rows.iter().position(|row| stop(Some(row))).map_or(-1, |index| index as isize) }

pub fn move_cursor(rows: &[ReviewRow], at: isize, by: i32) -> isize {
    let mut cursor = at;
    for _ in 0..by.abs() {
        let mut next = cursor + by.signum() as isize;
        while next >= 0 && next < rows.len() as isize && !stop(rows.get(next as usize)) { next += by.signum() as isize; }
        if next < 0 || next >= rows.len() as isize { break; }
        cursor = next;
    }
    cursor
}

pub fn move_file(rows: &[ReviewRow], at: isize, by: i32) -> isize {
    let file = match rows.get(at.max(0) as usize) { Some(ReviewRow::Line { file, .. }) => *file, _ => 0 };
    rows.iter().position(|row| matches!(row, ReviewRow::Line { file: found, .. } if *found == (file as i32 + by) as usize) && stop(Some(row))).map_or(at, |index| index as isize)
}

pub fn window_start(total: usize, at: isize, height: usize) -> usize { (at - (height / 3) as isize).max(0).min(total.saturating_sub(height) as isize) as usize }
pub const GAP_LINES_MAX: usize = 80;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct GapSpan { pub from: u64, pub count: usize }

pub fn gap_span(rows: &[ReviewRow], at: usize) -> Option<GapSpan> {
    let Some(ReviewRow::Line { file, line: awui_client::DiffLine { kind, text, .. }, .. }) = rows.get(at) else { return None };
    if kind != "gap" { return None; }
    let Some(ReviewRow::Line { file: before_file, line: before, .. }) = at.checked_sub(1).and_then(|index| rows.get(index)) else { return None };
    if before_file != file || !matches!(before.kind.as_str(), "ctx" | "add") { return None; }
    let before = before.line?;
    let said = text.strip_suffix(" unchanged lines").or_else(|| text.strip_suffix(" unchanged line")).and_then(|prefix| prefix.parse::<usize>().ok());
    let between = match rows.get(at + 1) {
        Some(ReviewRow::Line { file: next_file, line: next, .. }) if next_file == file && matches!(next.kind.as_str(), "ctx" | "add") && text.is_empty() => next.line.and_then(|line| (line > before + 1).then_some((line - before - 1) as usize)),
        _ => None,
    };
    let count = said.or(between).filter(|count| *count > 0)?;
    Some(GapSpan { from: before + 1, count })
}

pub fn nearest_gap(rows: &[ReviewRow], at: isize) -> isize {
    let file = match rows.get(at.max(0) as usize) { Some(ReviewRow::Line { file, .. }) | Some(ReviewRow::File { file, .. }) | Some(ReviewRow::Edit { file, .. }) => Some(*file), _ => None };
    for index in at.max(0) as usize..rows.len() {
        if matches!(rows.get(index), Some(ReviewRow::Line { file: found, .. }) if Some(*found) != file) { break; }
        if gap_span(rows, index).is_some() { return index as isize; }
    }
    for index in (0..at.max(0) as usize).rev() {
        if matches!(rows.get(index), Some(ReviewRow::Line { file: found, .. }) if Some(*found) != file) { break; }
        if gap_span(rows, index).is_some() { return index as isize; }
    }
    -1
}

pub fn open_gaps(rows: &[ReviewRow], opened: &std::collections::BTreeMap<String, Vec<String>>) -> Vec<ReviewRow> {
    let mut out = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let okay = match row { ReviewRow::Line { key, .. } => opened.get(key).and_then(|lines| gap_span(rows, index).map(|span| (lines, span))), _ => None };
        let Some((lines, span)) = okay else { out.push(row.clone()); continue };
        let ReviewRow::Line { file, path, key, .. } = row else { continue };
        for (n, text) in lines.iter().enumerate() {
            out.push(ReviewRow::Line { file: *file, path: path.clone(), key: format!("{key}+{n}"), line: DiffLine { kind: "ctx".into(), text: text.clone(), line: Some(span.from + n as u64) }, shown: true });
        }
        if span.count > lines.len() {
            out.push(ReviewRow::Line { file: *file, path: path.clone(), key: format!("{key}~"), line: DiffLine { kind: "gap".into(), text: format!("{} more unchanged lines", span.count - lines.len()), line: None }, shown: false });
        }
    }
    out
}

pub fn diff_rows(lines: &[DiffLine]) -> Vec<crate::model::DiffRow> {
    lines.iter().map(|line| {
        let number = line.line.unwrap_or(0) as u32;
        crate::model::DiffRow { kind: match line.kind.as_str() { "add" => crate::model::DiffKind::Add, "del" => crate::model::DiffKind::Remove, "hunk" | "gap" => crate::model::DiffKind::Hunk, _ => crate::model::DiffKind::Context }, old: number, new: number, text: line.text.clone() }
    }).collect()
}
