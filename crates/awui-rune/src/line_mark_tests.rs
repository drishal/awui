//! Runtime proof for the file viewer's line mark and Mention (`FileViewer.tsx`): a press on a
//! line number marks that line, a drag across numbers marks the range, the toolbar's Mention
//! names what is marked, and pressing it puts `@path:line` in the draft and closes the viewer.
use rune::Runtime;

use crate::{FileOpen, State};

const SOURCE: &str = "fn one() {}\nfn two() {}\nfn three() {}\nfn four() {}\nfn five() {}\nfn six() {}\n";

fn runtime(s: State, size: (f32, f32)) -> Runtime<State> {
    Runtime::new(s, crate::view, size, rune::Env::new(true, 1.0))
}

fn viewer() -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.open_file("src/main.rs", SOURCE);
    s
}

fn by_key<'a>(elements: &'a [rune::ElementInfo], key: &str) -> &'a rune::ElementInfo {
    elements.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn"))
}

/// The centres of the drawn line-number gutters, top first: the cells whose press and drag
/// the code viewer's line-selection gesture listens to.
fn gutter_points(rt: &Runtime<State>) -> Vec<(f32, f32)> {
    let mut points: Vec<(f32, f32)> = rt.elements().iter().filter(|e| e.key.as_deref() == Some("gutter")).map(|e| (e.rect[0] + e.rect[2] / 2.0, e.rect[1] + e.rect[3] / 2.0)).collect();
    points.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
    points.dedup_by(|a, b| (a.1 - b.1).abs() < 1.0);
    points
}

fn selection(s: &State) -> Option<(u32, u32)> {
    match s.file_open.as_ref() {
        Some(FileOpen::File(file)) => file.selection_range(),
        _ => None,
    }
}

#[test]
fn pressing_a_line_number_marks_it_and_mention_puts_it_in_the_draft() {
    let mut rt = runtime(viewer(), (1280.0, 800.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert_eq!(by_key(&elements, "file-mention").label.as_deref(), Some("Mention file"), "nothing marked yet");
    let gutters = gutter_points(&rt);
    assert!(gutters.len() >= 3, "line-number gutters are drawn: {:?}", gutters.len());
    // A press on the second line's number, released in place: that line is marked.
    let (x, y) = gutters[1];
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    assert_eq!(selection(&rt.state), Some((2, 2)), "the pressed line is marked");
    let elements = rt.elements();
    assert_eq!(by_key(&elements, "file-mention").label.as_deref(), Some("Mention line 2"));
    rt.click("file-mention");
    rt.frame(0.0);
    assert_eq!(rt.state.draft.text, "@src/main.rs:2");
    assert!(rt.state.draft.focused, "the composer takes the focus");
    assert!(rt.state.file_open.is_none(), "Mention closes the viewer");
}

#[test]
fn dragging_across_line_numbers_marks_the_range_mention_names() {
    let mut rt = runtime(viewer(), (1280.0, 800.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let gutters = gutter_points(&rt);
    assert!(gutters.len() >= 3, "line-number gutters are drawn: {:?}", gutters.len());
    let (x1, y1) = gutters[0];
    let (x3, y3) = gutters[2];
    rt.pointer_down(x1, y1);
    rt.pointer_move(x3, y3);
    rt.pointer_up(x3, y3);
    rt.frame(0.0);
    assert_eq!(selection(&rt.state), Some((1, 3)), "the drag marks the range");
    let elements = rt.elements();
    assert_eq!(by_key(&elements, "file-mention").label.as_deref(), Some("Mention lines 1-3"));
    rt.click("file-mention");
    rt.frame(0.0);
    assert_eq!(rt.state.draft.text, "@src/main.rs:1-3");
}

#[test]
fn mention_without_a_mark_names_the_file_and_fits_one_row_at_390() {
    let mut rt = runtime(viewer(), (1280.0, 800.0));
    rt.frame(0.0);
    rt.click("file-mention");
    rt.frame(0.0);
    assert_eq!(rt.state.draft.text, "@src/main.rs");

    // The Mention pill shares the toolbar row at phone width, inside the window.
    let mut rt = runtime(viewer(), (390.0, 844.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    let mention = by_key(&elements, "file-mention");
    assert!(mention.rect[0] >= -0.5 && mention.rect[0] + mention.rect[2] <= 390.5, "Mention fits 390: {:?}", mention.rect);
    let centre = |r: [f32; 4]| r[1] + r[3] / 2.0;
    let facts = by_key(&elements, "file-facts").rect;
    assert!((centre(mention.rect) - centre(facts)).abs() <= 1.0, "Mention shares the facts row: {:?} vs {:?}", mention.rect, facts);
    assert!(mention.rect[0] >= facts[0], "Mention sits after the facts: {:?}", mention.rect);
}
