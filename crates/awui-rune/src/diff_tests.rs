//! Runtime proof for CHAT-06b's edit diff body: the recorded showcase edit
//! draws its gap row, one aligned number gutter and muted signs; a generated
//! multi-file diff past 400 lines folds behind "Show all", labels its files
//! relative to the workspace, wraps its long lines at phone width instead of
//! truncating them, and opens in full from the fold row.

use rune::Runtime;

use crate::State;

fn by_key<'a>(elements: &'a [rune::ElementInfo], key: &str) -> &'a rune::ElementInfo {
    elements.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn"))
}

fn keys_with<'a>(elements: &'a [rune::ElementInfo], prefix: &str) -> Vec<&'a rune::ElementInfo> {
    // Only `prefix` + digits: `diff-no-3`, not `diff-no-cell-3`.
    elements.iter().filter(|e| e.key.as_deref().is_some_and(|key| key.strip_prefix(prefix).is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit())))).collect()
}

fn has_key(elements: &[rune::ElementInfo], key: &str) -> bool {
    elements.iter().any(|e| e.key.as_deref() == Some(key))
}

/// The recorded showcase chat opened on its edit call (`show-1`).
fn record_runtime(width: f32) -> Runtime<State> {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
    for turn in &s.turns {
        if let Some(process) = &turn.process {
            if process.steps.iter().any(|step| matches!(step, crate::model::Step::Tool(call) if call.id == "show-1")) {
                s.open.insert(format!("proc-{}", process.id));
                s.open.insert("call-show-1".to_string());
            }
        }
    }
    Runtime::new(s, crate::view, (width, 1800.0), rune::Env::new(true, 1.0))
}

#[test]
fn the_recorded_edit_draws_gap_marks_and_one_gutter() {
    let mut rt = record_runtime(1280.0);
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    let block = by_key(&elements, "diff");
    assert_eq!(block.role, "table");
    assert_eq!(block.label.as_deref(), Some("Changes"));
    // The gap row between the hunks, rendered as three midline dots labelled `⋯` (Inter.ttf lacks U+22EF).
    let gap = by_key(&elements, "diff-gap-8");
    assert!(gap.rect[3] >= 24.0, "gap row matches web 24.5 px height: {}", gap.rect[3]);
    let dots = by_key(&elements, "gap-dots");
    assert_eq!(dots.label.as_deref(), Some("⋯"), "an empty gap draws the ⋯ dots");
    assert!(!elements.iter().any(|e| e.text.as_deref() == Some("⋯")), "no raw U+22EF tofu glyph is emitted");
    // One number column: every number starts on the same x, and the signs share theirs.
    let numbers = keys_with(&elements, "diff-no-");
    let signs = keys_with(&elements, "diff-sign-");
    assert_eq!(numbers.len(), 9, "one gutter cell per code line, none on the gap: {:?}", numbers.iter().filter_map(|n| n.text.clone()).collect::<Vec<_>>());
    assert!(numbers.iter().all(|n| n.rect[0] + n.rect[2] == numbers[0].rect[0] + numbers[0].rect[2]), "the number column's right edges line up");
    assert!(signs.iter().all(|n| n.rect[0] == signs[0].rect[0]), "the sign column lines up");
    assert_eq!(signs[0].text_color, Some(rt.state.theme.muted), "signs stay the muted ink, as the web's");
    // The recorded numbers, gaps and all: 9, 10, 11−, 11+, 12, 13−, 13+, 14+, 40.
    let shown: Vec<&str> = numbers.iter().filter_map(|n| n.text.as_deref()).collect();
    assert_eq!(shown, ["9", "10", "11", "11", "12", "13", "13", "14", "40"]);
    // The syntax-coloured addition keeps its words whole, marked or not.
    assert_eq!(by_key(&elements, "diff-text-6").text.as_deref(), Some("listen(port, host);"));
    assert_eq!(by_key(&elements, "diff-text-3").text.as_deref(), Some("const port = Number(process.env.PORT ?? 3000);"));
    // Nothing runs past the diff box's own right edge.
    let last = by_key(&elements, "diff-text-9");
    assert!(last.rect[0] + last.rect[2] <= block.rect[0] + block.rect[2] + 0.5, "code ends inside its box");
}

#[test]
fn a_long_diff_folds_at_400_and_opens_from_show_all() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    crate::scene_edit_large(&mut s, false, false);
    let mut rt = Runtime::new(s, crate::view, (1280.0, 1800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    // Folded: the first 400 lines (indexes 0–399), then the expander naming the whole count.
    assert!(has_key(&elements, "diff-hunk-0"));
    assert!(has_key(&elements, "diff-line-1"));
    assert!(has_key(&elements, "diff-line-399"), "the 400th line is drawn");
    assert!(!has_key(&elements, "diff-line-400"), "the 401st line waits behind the fold");
    let more = by_key(&elements, "diff-more");
    assert_eq!(more.role, "button");
    assert_eq!(more.label.as_deref(), Some("Show all 439 lines"));
    // Multi-file labels are workspace-relative; the row's own file keeps its syntax language.
    let hunks: Vec<Option<String>> = elements.iter().filter(|e| e.key.as_deref() == Some("diff-hunk-text")).map(|e| e.text.clone()).collect();
    assert_eq!(hunks, [Some("src/big.ts".to_string())], "the second file waits behind the fold");
    assert_eq!(by_key(&elements, "diff-text-3").text.as_deref(), Some("const label = buildLabel(user, options, locale);"));
    // The gutter takes the widest number's width: 530 is three digits.
    assert_eq!(by_key(&elements, "diff-no-cell-1").rect[2], 3.0 * 7.5 + 20.0);

    rt.click("diff-more");
    assert!(rt.state.is_open("diff-big-1"), "the fold row opened the diff");
    rt.frame(0.0);
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(has_key(&elements, "diff-line-438"), "every line is drawn once opened");
    assert!(has_key(&elements, "diff-gap-435"), "the gap before the second file survives the fold");
    let hunks: Vec<Option<String>> = elements.iter().filter(|e| e.key.as_deref() == Some("diff-hunk-text")).map(|e| e.text.clone()).collect();
    assert_eq!(hunks, [Some("src/big.ts".to_string()), Some("crates/awui-rune/src/theme.rs".to_string())], "both files are labelled once opened");
}

#[test]
fn long_lines_wrap_at_phone_width_and_signs_stay_on_the_first_line() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    crate::scene_edit_large(&mut s, false, false);
    let mut rt = Runtime::new(s, crate::view, (390.0, 1800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    let block = by_key(&elements, "diff");
    // The 140-x digest line wraps inside its cell: taller than one line, and
    // its right edge never passes the box's.
    let digest = by_key(&elements, "diff-text-4");
    assert!(digest.rect[3] > 40.0, "the long line wrapped: height {}", digest.rect[3]);
    assert!(digest.rect[0] + digest.rect[2] <= block.rect[0] + block.rect[2] + 0.5, "wrapped code ends inside its box");
    // The wrapped addition's sign sits on its first line, level with the number.
    let sign = by_key(&elements, "diff-sign-3");
    let number = by_key(&elements, "diff-no-3");
    assert!((sign.rect[1] - number.rect[1]).abs() <= 2.0, "sign and number share the first line: {} vs {}", sign.rect[1], number.rect[1]);
    assert!(sign.rect[1] < by_key(&elements, "diff-text-3").rect[1] + by_key(&elements, "diff-text-3").rect[3], "sign starts inside the wrapped row's first lines");
}
