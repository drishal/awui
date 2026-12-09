//! File rows and the cursor contract of the terminal git panel (`src/atui/git.ts`).
use crate::git_words::{GitDiffSide, GitStatus, GroupedFile, state_letter};

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct GitRow { pub group: String, pub entry: Option<GroupedFile> }

pub fn git_rows(status: &GitStatus) -> Vec<GitRow> {
    let mut rows = Vec::new();
    for group in crate::git_words::group_files(&status.files) {
        rows.push(GitRow { group: group.group.clone(), entry: None });
        for entry in group.files { rows.push(GitRow { group: group.group.clone(), entry: Some(entry) }); }
    }
    rows
}
pub fn settle_cursor(rows: &[GitRow], at: isize) -> isize {
    if rows.get(at.max(0) as usize).is_some_and(|row| row.entry.is_some()) { return at; }
    if rows.is_empty() { return -1;
    }
    let from = at.max(0).min(rows.len().saturating_sub(1) as isize);
    for index in from..rows.len() as isize { if rows[index as usize].entry.is_some() { return index; } }
    for index in (0..=from).rev() { if rows[index as usize].entry.is_some() { return index; } }
    -1
}
/// The first file row, or -1 for a clean repository.
pub fn first_stop(rows: &[GitRow]) -> isize { rows.iter().position(|row| row.entry.is_some()).map_or(-1, |index| index as isize) }
pub fn move_cursor(rows: &[GitRow], at: isize, by: i32) -> isize {
    let mut cursor = at;
    for _ in 0..by.abs() {
        let mut next = cursor + by.signum() as isize;
        while next >= 0 && next < rows.len() as isize && rows.get(next as usize).is_some_and(|row| row.entry.is_none()) { next += by.signum() as isize; }
        if next < 0 || next >= rows.len() as isize { break; }
        cursor = next;
    }
    cursor
}

pub fn move_group(rows: &[GitRow], at: isize, by: i32) -> isize {
    let Some(current) = rows.get(at.max(0) as usize) else { return at };
    let heads = rows.iter().enumerate().filter(|(_, row)| row.entry.is_none()).map(|(index, row)| (index, row.group.clone())).collect::<Vec<_>>();
    let mine = heads.iter().position(|(_, group)| group == &current.group);
    let Some(mine) = mine else { return at };
    let next = mine as i32 + by;
    if next < 0 { return at; }
    let Some((target, _)) = heads.get(next as usize) else { return at };
    rows.iter().enumerate().find(|(index, row)| *index >= *target && row.entry.is_some()).map_or(at, |(index, _)| index as isize)
}

pub fn row_words(entry: &GroupedFile) -> (char, String, String, String, &'static str) {
    let moved = entry.file.from.as_ref().filter(|_| entry.side != GitDiffSide::Unstaged).map(|from| format!("{from} → ")).unwrap_or_default();
    let counted = entry.lines.as_ref().and_then(|lines| Some((lines.added?, lines.removed?)));
    let text = format!("{moved}{}", entry.file.path);
    match counted {
        Some((added, removed)) => (state_letter(entry.state).chars().next().unwrap_or('M'), text, format!("+{}", added), format!("−{}", removed), ""),
        None => (state_letter(entry.state).chars().next().unwrap_or('M'), text, String::new(), String::new(), if entry.state == crate::git_words::GitFileState::Untracked { "new" } else if entry.state == crate::git_words::GitFileState::Conflict { "conflict" } else if entry.lines.is_some() { "binary" } else { "" }),
    }
}

pub const fn window_start(total: usize, at: isize, height: usize) -> isize {
    let wanted = at - (height / 3) as isize;
    let limit = if total > height { total - height } else { 0 } as isize;
    if wanted < 0 { 0 } else if wanted > limit { limit } else { wanted }
}
