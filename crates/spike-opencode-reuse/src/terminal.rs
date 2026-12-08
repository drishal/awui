//! Checks the terminal crate apart from code-view: its VT and stream API are not the pane's painter.
use terminal::{VtCore, TerminalTheme};

fn main() -> Result<(), String> {
    let mut core = VtCore::new(80, 24, 100, TerminalTheme::default())?;
    core.feed(b"$ cargo build\r\n  Finished spike [unoptimized + debuginfo]\r\n");
    let snapshot = core.snapshot();
    let lines = snapshot.screen_rows.iter().map(|row| row.cells.iter().map(|cell| cell.grapheme.as_str()).collect::<String>()).collect::<Vec<_>>();
    assert!(lines.iter().any(|line| line.contains("Finished spike")));
    println!("terminal VtCore: {} columns, {} rows", snapshot.cols, snapshot.rows);
    Ok(())
}
