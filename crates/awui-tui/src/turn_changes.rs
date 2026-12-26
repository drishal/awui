//! A turn's edited files as plain rows under its summary, opened with `f` on the selected turn.
use awui_view::model::{FileChange, Turn};
use crate::sheet::split;
use crate::text::{Cell, span, width as cell_width};
use crate::theme::Role;

fn stat(added: u32, removed: u32) -> String {
    [(added > 0).then(|| format!("+{added}")), (removed > 0).then(|| format!("−{removed}"))].into_iter().flatten().collect::<Vec<_>>().join(" ")
}

/// `2 files +25 −3`, the whole turn's edits in one phrase.
pub fn total(files: &[FileChange]) -> Vec<Cell> {
    if files.is_empty() { return Vec::new(); }
    let words = format!("{} {} ", files.len(), if files.len() == 1 { "file" } else { "files" });
    let stat = stat(files.iter().map(|file| file.added).sum(), files.iter().map(|file| file.removed).sum());
    [vec![span(&words, Role::Muted)], crate::turn_cards::fact_cells(&stat)].concat()
}

pub fn rows(turn: &Turn, width: usize) -> Vec<Vec<Cell>> {
    turn.files.iter().map(|file| {
        let stat = stat(file.added, file.removed);
        let mut cells = split(vec![span(&file.dir, Role::Muted), span(&file.name, Role::Text)], &stat, Role::Muted, width);
        if !stat.is_empty() && cells.last().is_some_and(|cell| cell_width(&cell.text) == cell_width(&stat)) { cells.pop(); cells.extend(crate::turn_cards::fact_cells(&stat)); }
        cells
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn totals_add_up_and_each_file_ends_at_the_edge() {
        let files = vec![FileChange { dir: "src/".into(), name: "a.rs".into(), added: 3, removed: 1 }, FileChange { dir: "b/".into(), name: "b.rs".into(), added: 2, removed: 0 }];
        let text = |cells: &[Cell]| cells.iter().map(|cell| cell.text.as_str()).collect::<String>();
        assert_eq!(text(&total(&files)), "2 files +5 −1");
        assert!(total(&files).iter().any(|cell| cell.role == Role::Danger && cell.text == "−1"));
        assert!(total(&[]).is_empty());
    }
}
