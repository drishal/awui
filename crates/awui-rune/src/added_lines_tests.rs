//! Runtime proof for the file viewer's added-lines gutter: the recorded show-1 edit's file
//! shows its chip and marked rows, a number press marks the line for Mention, and an
//! unchanged file keeps the ordinary code view with no chip.
use rune::Runtime;

use crate::{FileOpen, State};

fn by_key<'a>(elements: &'a [rune::ElementInfo], key: &str) -> &'a rune::ElementInfo {
    elements.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn"))
}
fn present(elements: &[rune::ElementInfo], key: &str) -> bool {
    elements.iter().any(|e| !e.exiting && e.key.as_deref() == Some(key))
}

fn changed_state() -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    crate::code_ui::scene_changed(&mut s);
    s
}

#[test]
fn a_changed_file_marks_its_added_lines_and_mentions_them() {
    let mut rt = Runtime::new(changed_state(), crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    // The chip names the change with its totals.
    let chip = by_key(&elements, "file-changed-chip");
    assert_eq!(chip.help.as_deref(), Some("The lines this chat's edits added are marked"));
    assert_eq!(by_key(&elements, "file-changed-badge").text.as_deref(), Some("+3 −2"));
    // The recorded edit added lines 11, 13 and 14 of src/server.ts.
    let t = &rt.state.theme;
    let wash = crate::theme::srgb_mix(t.code_bg(), t.ok, 0.07);
    assert_eq!(by_key(&elements, "file-line-11").fill, wash);
    assert_eq!(by_key(&elements, "file-line-13").fill, wash);
    assert_eq!(by_key(&elements, "file-line-14").fill, wash);
    assert_ne!(by_key(&elements, "file-line-9").fill, wash, "a context line carries no wash");
    let num = by_key(&elements, "file-line-num-11").text_color;
    assert_eq!(num, Some(crate::theme::srgb_mix(t.ok, t.text, 0.2)), "an added line's number takes the ok ink");
    assert!(present(&elements, "file-added-code"));
    assert!(!present(&elements, "file-code"), "the marked rows replace the code widget");

    // Pressing the number marks the line; Mention names it; pressing again clears it.
    let gutter = by_key(&rt.elements(), "file-line-gutter-11").rect;
    let (gx, gy) = (gutter[0] + gutter[2] / 2.0, gutter[1] + gutter[3] / 2.0);
    rt.pointer_down(gx, gy);
    rt.pointer_up(gx, gy);
    rt.frame(0.0);
    let range = match rt.state.file_open.as_ref() {
        Some(FileOpen::File(file)) => file.selection_range(),
        _ => None,
    };
    assert_eq!(range, Some((11, 11)));
    assert_eq!(by_key(&rt.elements(), "file-mention").label.as_deref(), Some("Mention line 11"));
    rt.pointer_down(gx, gy);
    rt.pointer_up(gx, gy);
    rt.frame(0.0);
    assert_eq!(by_key(&rt.elements(), "file-mention").label.as_deref(), Some("Mention file"));
}

#[test]
fn a_line_opener_marks_the_line_in_a_changed_file_too() {
    let mut s = changed_state();
    s.read_file_at("src/server.ts", 13);
    let mut rt = Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    for step in 0..60 {
        rt.frame(step as f64 / 60.0);
    }
    assert!(present(&rt.elements(), "file-added-code"), "the changed rows are drawn");
    let range = match rt.state.file_open.as_ref() {
        Some(FileOpen::File(file)) => file.selection_range(),
        _ => None,
    };
    assert_eq!(range, Some((13, 13)), "the opened line is marked in a changed file");
    assert_eq!(by_key(&rt.elements(), "file-mention").label.as_deref(), Some("Mention line 13"));
    assert!(rt.state.file_viewer.pending_row_line.is_none(), "the pending line is taken");
    assert!(rt.state.file_viewer.pending_line.is_none(), "the code widget's pending line is taken");
}

#[test]
fn an_unchanged_file_keeps_the_code_view_without_a_chip() {
    let mut s = changed_state();
    s.open_file("src/theme.rs", "//! Theme tokens.\nfn token() {}\n");
    let mut rt = Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(!elements.iter().any(|e| !e.exiting && e.key.as_deref() == Some("file-changed-chip")), "no chip for an unchanged file");
    assert!(present(&elements, "file-code"), "the ordinary code view draws it");
    assert!(!present(&elements, "file-added-code"));
}
