//! Proof for the assistant Markdown path: lone tildes stay literal while `~~…~~` strikes, raw HTML
//! draws as text, only http(s)/mailto destinations become links that open through Rune's URL route,
//! and Mermaid fences draw the native Rune diagrams responsively, with their source toggle and
//! safe source fallback.

use rune::Runtime;
use rune_kit::markdown::{Block, Style};

use crate::State;

fn markdown_state(answer: &str) -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    s.turns = vec![crate::model::Turn {
        id: "md".into(), prompt: "Show the Markdown".into(), time: "9:40 am".into(), answer: answer.into(),
        plan: None, process: None, work_after: None, pages: Vec::new(), model_switch: None, running: false, answer_streaming: false, prompt_source: None, answer_error: None,
        ending: None, errors: Vec::new(), after: Vec::new(), files: Vec::new(),
    }];
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:9", "md-fixture", serde_json::json!({"chatId":"md-fixture","harnessId":"fake","status":"idle","workspace":{"id":"ws","path":"/workspace/demo","name":"demo"},"items":[],"pending":[],"capabilities":{}})));
    s.ledger.merge(&mut s.turns_drawn, &s.turns.clone());
    s
}

fn runtime(s: State) -> Runtime<State> {
    runtime_at(s, (900.0, 1200.0))
}

fn runtime_at(s: State, viewport: (f32, f32)) -> Runtime<State> {
    let mut rt = Runtime::new(s, crate::view, viewport, rune::Env::new(true, 1.0));
    for _ in 0..3 { rt.frame(0.0); }
    rt
}

fn all_text(rt: &Runtime<State>) -> String {
    rt.elements().iter().filter_map(|e| e.text.as_deref()).collect::<Vec<_>>().join("\n")
}

#[test]
fn a_lone_tilde_stays_literal_and_double_tildes_strike_in_the_transformed_parse() {
    let src = "growth of ~5% to ~10%, and ~~this part is gone~~";
    let blocks = rune_kit::markdown::parse_with_transform(src, crate::markdown_ui::dialect(), &crate::markdown_ui::transform());
    let Block::Para(inline) = &blocks[0] else { panic!("one paragraph") };
    assert_eq!(inline.text, "growth of ~5% to ~10%, and this part is gone");
    let struck: Vec<&str> = inline.spans.iter().filter(|(_, _, style)| *style == Style::Strike).map(|(a, b, _)| &inline.text[*a as usize..*b as usize]).collect();
    assert_eq!(struck, ["this part is gone"], "only the double-tilde span strikes");
    // `~label~` inside a link label and a URL's tilde stay as written; the URL survives intact.
    let blocks = rune_kit::markdown::parse_with_transform("[~label~](https://ex.com/~d) and https://ex.com/~u", crate::markdown_ui::dialect(), &crate::markdown_ui::transform());
    let Block::Para(inline) = &blocks[0] else { panic!("one paragraph") };
    assert!(inline.spans.iter().all(|(_, _, style)| *style != Style::Strike), "lone tildes never strike");
    assert_eq!(inline.links.first().map(|link| link.2.as_str()), Some("https://ex.com/~d"));
    assert!(inline.links.iter().any(|link| link.2 == "https://ex.com/~u"));
    // The find ranges still map onto the raw source when the transform injected backslashes.
    let found = crate::markdown_ui::find(src, "gone");
    assert!(found.iter().flatten().any(|range| &src[range.clone()] == "gone"));
}

#[test]
fn raw_html_draws_as_text_and_links_open_safely_through_the_url_route() {
    let answer = "Raw <script>alert(1)</script> and <the thought>.\n\n[ok](https://example.com/docs) [bad](javascript:alert(1)) [mail](mailto:help@example.com)\n\ngrowth of ~5% to ~10%, and ~~gone~~\n";
    let mut rt = runtime(markdown_state(answer));
    let text = all_text(&rt);
    assert!(text.contains("<script>alert(1)</script>"), "raw HTML is shown as its text: {text}");
    assert!(text.contains("<the thought>"), "inline HTML tag is shown as text");
    assert!(text.contains("~5%") && text.contains("~10%") && text.contains("and gone"), "tilde text renders once: {text}");
    assert!(!text.contains("\\~"), "no escape leaks into the drawn text");

    let ok = rt.find_by_role("link", "ok").expect("the safe link is a link");
    assert_eq!(ok.role, "link");
    assert!(rt.elements().iter().all(|e| !(e.role == "link" && e.label.as_deref() == Some("bad"))), "javascript: is not a link");
    assert!(rt.find_by_role("link", "mail").is_ok(), "mailto: is a link");

    rt.click_by_role("link", "ok");
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.take_url_requests(), ["https://example.com/docs"]);
    rt.click_by_role("link", "mail");
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.take_url_requests(), ["mailto:help@example.com"]);
}

const D13_FLOWCHART: &str = "flowchart LR\n  A[Prompt] --> B{Needs you?}\n  B -->|yes| C[Approve]\n  B -->|no| D[Continue]";

fn mermaid_panel(prompt: &str) -> String {
    format!("```mermaid\n{prompt}\n```\n")
}

fn rect_of(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements().iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn")).rect
}

fn has_edge(rt: &Runtime<State>, key: &str) -> bool {
    rt.elements().iter().any(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k == key || k.starts_with(&format!("{key}|"))))
}

#[test]
fn a_mermaid_flowchart_draws_native_nodes_responsively_and_toggles_source_and_copy() {
    let clipboard = rune::clipboard::memory();
    let mut rt = runtime_at(markdown_state(&mermaid_panel(D13_FLOWCHART)), (1280.0, 800.0));
    rt.use_clipboard(&clipboard);
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(elements.iter().any(|e| e.text.as_deref() == Some("Mermaid")), "header carries the Mermaid label");
    for (id, label) in [("A", "Prompt"), ("B", "Needs you?"), ("C", "Approve"), ("D", "Continue")] {
        assert!(rect_of(&rt, &format!("n:{id}"))[2] > 0.0, "node {id} draws");
        assert!(elements.iter().any(|e| e.text.as_deref() == Some(label)), "node label {label} draws once");
    }
    for edge in ["e:A>B", "e:B>C", "e:B>D"] { assert!(has_edge(&rt, edge), "{edge} draws"); }
    assert!(elements.iter().any(|e| e.text.as_deref() == Some("yes")), "yes edge label draws");
    assert!(elements.iter().any(|e| e.text.as_deref() == Some("no")), "no edge label draws");
    assert!(elements.iter().all(|e| e.text.as_deref() != Some("flowchart LR")), "the diagram is shown, not its source");
    assert!(elements.iter().all(|e| e.key.as_deref() != Some("mermaid-source-code-0-0-0")), "no source body while drawn");
    // Wide: LR stays horizontal: A left of B, C and D in the column to its right.
    let a = rect_of(&rt, "n:A");
    let b = rect_of(&rt, "n:B");
    let c = rect_of(&rt, "n:C");
    let d = rect_of(&rt, "n:D");
    assert!(a[0] < b[0] && b[0] < c[0], "LR levels run left to right: {a:?} {b:?} {c:?}");
    assert!(((c[0] + c[2] / 2.0) - (d[0] + d[2] / 2.0)).abs() < 1.0, "C and D share the third column");
    assert!(c[1] < d[1], "C sits above D in the shared column");
    assert!(elements.iter().all(|e| !e.key.as_deref().is_some_and(|k| k.starts_with("wrap-"))), "Mermaid has no Wrap toggle");
    assert!(elements.iter().all(|e| e.label.as_deref() != Some("Run (bash)")), "Mermaid is not runnable");

    let source_btn = rt.find_by_role("button", "Source").expect("source toggle");
    assert_eq!(source_btn.help.as_deref(), Some("Show the mermaid source"));
    let source_label = elements.iter().find(|e| e.key.as_deref() == Some("mermaid-source-label")).expect("Source label");
    assert_eq!(source_label.text.as_deref(), Some("Source"));
    let copy = rt.find_by_role("button", "Copy mermaid source").expect("mermaid copy action");
    assert_eq!(copy.help.as_deref(), Some("Copy mermaid source"));

    rt.click_by_role("button", "Source");
    for _ in 0..4 { rt.frame(1.0 / 60.0); }
    let elements = rt.elements();
    assert!(elements.iter().any(|e| e.text.as_deref() == Some("flowchart LR")), "the source lines draw after toggling");
    assert!(elements.iter().all(|e| e.exiting || !e.key.as_deref().is_some_and(|k| k.starts_with("n:") || k.starts_with("e:") || k.starts_with("mermaid-diagram-"))), "diagram leaves when source is up");
    let toggle = rt.find_by_role("button", "Source").expect("source toggle stays available");
    assert_eq!(toggle.help.as_deref(), Some("Show the diagram"));

    rt.click_by_role("button", "Source");
    for _ in 0..4 { rt.frame(1.0 / 60.0); }
    assert!(rect_of(&rt, "n:A")[2] > 0.0, "the diagram returns after toggling back");

    rt.click_by_role("button", "Copy mermaid source");
    rt.frame(0.02);
    let copied = clipboard.text().unwrap_or_default();
    assert!(copied.starts_with("flowchart LR"), "copy carries the source: {copied:?}");
    assert!(copied.contains("A[Prompt] --> B{Needs you?}"), "copy carries the whole source");
    assert!(!copied.ends_with('\n'), "one trailing newline is trimmed like the web");
}

#[test]
fn a_narrow_mermaid_flowchart_switches_to_a_vertical_layout_inside_the_column() {
    let rt = runtime_at(markdown_state(&mermaid_panel(D13_FLOWCHART)), (390.0, 844.0));
    let a = rect_of(&rt, "n:A");
    let b = rect_of(&rt, "n:B");
    let c = rect_of(&rt, "n:C");
    let d = rect_of(&rt, "n:D");
    assert!(a[1] < b[1] && b[1] < c[1], "narrow LR turns top to bottom: {a:?} {b:?} {c:?}");
    assert!(((c[1] + c[3] / 2.0) - (d[1] + d[3] / 2.0)).abs() < 1.0, "branches share one row");
    assert!(c[0] < d[0], "yes/Approve stays left of no/Continue");
    let canvas = rect_of(&rt, "mermaid-diagram-code-0-0-0");
    assert!(canvas[2] <= 350.5, "the diagram fits the phone column: {canvas:?}");
}

#[test]
fn unsupported_invalid_and_oversized_mermaid_sources_fall_back_to_source() {
    let long = (0..45).map(|i| format!("N{i} --> N{}", i + 1)).collect::<Vec<_>>().join("\n");
    let too_big = format!("flowchart LR\n  A --> B\n%% {}\n", "x".repeat(17 * 1024));
    let too_many_lines = format!("flowchart LR\n  A --> B\n{}", "%% filler\n".repeat(205));
    let cases = [
        ("kanban\n  Todo\n  Doing".to_string(), "unsupported diagram type"),
        ("flowchart LR\nA -->".to_string(), "truncated edge"),
        ("flowchart LR\n  %% only a comment".to_string(), "no diagram items"),
        (long, "too many items"),
        (too_big, "too many bytes"),
        (too_many_lines, "too many lines"),
    ];
    for (source, why) in cases {
        let rt = runtime(markdown_state(&mermaid_panel(&source)));
        let elements = rt.elements();
        assert!(elements.iter().all(|e| !e.key.as_deref().is_some_and(|k| k.starts_with("n:") || k.starts_with("e:") || k.starts_with("mermaid-diagram-"))), "{why}: no diagram nodes draw");
        let first = source.lines().next().expect("first line");
        assert!(elements.iter().any(|e| e.text.as_deref() == Some(first)), "{why}: the source draws");
        assert!(rt.find_by_role("button", "Source").is_err(), "{why}: no dead source toggle is shown");
        assert!(rt.find_by_role("button", "Copy mermaid source").is_ok(), "{why}: the source can still be copied");
    }
}

#[test]
fn common_mermaid_flowchart_shapes_edges_and_td_direction_render() {
    let source = "graph TD\n  %% comment\n  A(Start) --> B([Ready]) --> C((Done))\n  A -.->|skip| D{{Other}}\n  B ==> E[End]";
    let rt = runtime_at(markdown_state(&mermaid_panel(source)), (1280.0, 800.0));
    let elements = rt.elements();
    for (id, label) in [("A", "Start"), ("B", "Ready"), ("C", "Done"), ("D", "Other"), ("E", "End")] {
        assert!(rect_of(&rt, &format!("n:{id}"))[2] > 0.0, "node {id} ({label}) draws");
        assert!(elements.iter().any(|e| e.text.as_deref() == Some(label)), "label {label} draws");
    }
    assert!(elements.iter().any(|e| e.text.as_deref() == Some("skip")), "dotted edge label draws");
    let a = rect_of(&rt, "n:A");
    let b = rect_of(&rt, "n:B");
    let c = rect_of(&rt, "n:C");
    assert!(a[1] < b[1] && b[1] < c[1], "TD runs top to bottom: {a:?} {b:?} {c:?}");
    assert!(elements.iter().all(|e| e.text.as_deref() != Some("graph TD")), "the source is not drawn over the diagram");
}

#[test]
fn native_mermaid_sequence_state_class_and_pie_diagrams_render_without_source() {
    let cases = [
        (
            "sequenceDiagram\n  participant A as Alice\n  participant B as Bob\n  A->>B: Hello Bob\n  B-->>A: Hi Alice",
            "sequenceDiagram",
            &["Alice", "Bob", "Hello Bob", "Hi Alice"][..],
        ),
        (
            "stateDiagram-v2\n  [*] --> Idle\n  Idle --> Running : start\n  Running --> [*]",
            "stateDiagram-v2",
            &["Idle", "Running", "start"][..],
        ),
        (
            "classDiagram\n  class Animal {\n    +String name\n    +eat()\n  }\n  class Dog\n  Animal <|-- Dog",
            "classDiagram",
            &["Animal", "Dog", "+String name", "+eat()"][..],
        ),
        (
            "pie showData\n  title Pets\n  \"Dogs\" : 60\n  \"Cats\" : 40",
            "pie showData",
            &["Pets", "Dogs", "Cats", "60%", "40%"][..],
        ),
    ];
    for (source, header, labels) in cases {
        let rt = runtime(markdown_state(&mermaid_panel(source)));
        let elements = rt.elements();
        assert!(rect_of(&rt, "mermaid-diagram-code-0-0-0")[2] > 0.0, "{header} draws");
        let text = elements.iter().filter_map(|e| e.text.as_deref()).collect::<Vec<_>>().join("\n");
        for label in labels { assert!(text.contains(label), "{header} draws {label}: {text}"); }
        assert!(!text.contains(header), "{header} source is not drawn over its diagram");
        assert!(elements.iter().all(|e| e.key.as_deref() != Some("mermaid-source-code-0-0-0")), "{header} has no source body while drawn");
        assert!(rt.find_by_role("button", "Source").is_ok(), "{header} has its source toggle");
    }
}

#[test]
fn mermaid_labels_stay_literal_text_and_never_become_markup_or_links() {
    let source = "flowchart LR\n  A[\"<script>alert(1)</script>\"] --> B[\"javascript:alert(1)\"]\n  B --> C[\"<img src=https://example.com/x.png onerror=alert(1)>\"]";
    let mut rt = runtime_at(markdown_state(&mermaid_panel(source)), (1280.0, 800.0));
    let text = all_text(&rt);
    assert!(text.contains("<script>alert(1)</script>"), "raw markup in a label draws as its literal text");
    assert!(text.contains("javascript:alert(1)"), "the unsafe URL is just a label");
    assert!(text.contains("<img src=https://example.com/x.png onerror=alert(1)>"), "other markup stays literal");
    assert!(rt.elements().iter().all(|e| e.role != "link"), "diagram labels never become links");
    rt.frame(1.0 / 60.0);
    assert!(rt.take_url_requests().is_empty(), "no label opened or requested a URL");
}

#[test]
fn a_settled_long_code_fence_is_numbered_and_scrolls_sideways_until_wrap() {
    let long = "const longLine = \"this line is deliberately long so the code block scrolls sideways instead of truncating its text\";";
    let mut answer = String::from("```typescript\nconst v1 = 1;\n");
    for n in 2..=6 { answer.push_str(&format!("const v{n} = {n};\n")); }
    answer.push_str(long);
    answer.push_str("\nconst v8 = 8;\n```\n");
    let mut state = markdown_state(&answer);
    state.prefs = crate::prefs::Prefs::memory();
    let mut rt = Runtime::new(state, crate::view, (390.0, 900.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert_eq!(elements.iter().filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("code-no-"))).count(), 8, "eight lines get a gutter");
    let scroll = elements.iter().find(|e| e.key.as_deref() == Some("code-scroll-code-0-0-0")).expect("unwrapped block has a sideways viewport");
    assert_eq!(scroll.scroll_axes, [true, false], "the code block scrolls horizontally");
    let long_el = elements.iter().find(|e| e.text.as_deref().is_some_and(|t| t.contains("deliberately long"))).expect("long line drawn");
    assert!(long_el.text.as_deref().is_some_and(|t| t.ends_with("truncating its text\";")));
    assert!(!long_el.truncate && !long_el.text_cut, "the long line is not truncated: {:?}", long_el.key);
    let line_row = elements.iter().find(|e| e.key.as_deref() == Some("code-line-6")).expect("long line row");
    assert!(line_row.rect[2] > scroll.rect[2], "the line is wider than the viewport: line {} viewport {}", line_row.rect[2], scroll.rect[2]);

    rt.click_by_role("button", "Wrap long lines");
    for _ in 0..4 { rt.frame(1.0 / 60.0); }
    rt.frame(0.0);
    assert!(rt.state.prefs.flag("codeWrap"));
    let elements = rt.elements();
    assert!(rt.find_by_role("button", "Scroll long lines sideways").is_ok(), "the wrap name reverses");
    assert!(elements.iter().all(|e| e.exiting || e.key.as_deref() != Some("code-scroll-code-0-0-0")), "wrapped code has no sideways viewport");
    assert_eq!(elements.iter().filter(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.starts_with("code-no-"))).count(), 8, "wrapped lines keep their gutter");
    let long_el = elements.iter().find(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.contains("deliberately long"))).expect("long line still drawn");
    assert!(long_el.wrap, "the wrapped line turns wrapping on");
}

#[test]
fn a_short_or_streaming_code_fence_has_no_gutter() {
    let short = runtime(markdown_state("```rust\nlet a = 1;\nlet b = 2;\n```\n"));
    assert!(short.elements().iter().all(|e| !e.key.as_deref().is_some_and(|k| k.starts_with("code-no-"))), "two lines are not numbered");

    let many = "```typescript\nconst a = 1;\nconst b = 2;\nconst c = 3;\nconst d = 4;\nconst e = 5;\nconst f = 6;\nconst g = 7;\n```\n";
    let mut state = markdown_state(many);
    state.turns[0].running = true;
    let rt = runtime(state);
    assert!(rt.elements().iter().all(|e| !e.key.as_deref().is_some_and(|k| k.starts_with("code-no-"))), "a streaming block stays plain without a gutter");
}

const D13_WIDE_SEQUENCE: &str = "sequenceDiagram\n  participant B as Browser on a laptop\n  participant E as Edge cache in front\n  participant A as Auth service cluster\n  participant P as Payments API server\n  participant W as Billing worker pool\n  participant S as Search index shard\n  B->>E: a request arrives at the edge\n  E->>A: is this session token still valid?\n  P->>W: enqueue the invoice with the scope\n  W->>S: index the invoice";

fn mermaid_state_turns(chat: &str, ids: &[&str], answer: &str) -> State {
    let mut s = markdown_state(answer);
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:9", chat, serde_json::json!({"chatId":chat,"harnessId":"fake","status":"idle","workspace":{"id":"ws","path":"/workspace/demo","name":"demo"},"items":[],"pending":[],"capabilities":{}})));
    let template = s.turns[0].clone();
    s.turns = ids.iter().map(|id| crate::model::Turn { id: (*id).into(), ..template.clone() }).collect();
    s.turns_drawn.clear();
    s.ledger.merge(&mut s.turns_drawn, &s.turns.clone());
    s
}

#[test]
fn a_failed_mermaid_diagram_notes_it_once_settled_and_never_while_streaming() {
    let source = "flowchart LR\n  A -->";
    for (running, answer_streaming) in [(true, false), (false, true)] {
        let mut streaming_state = markdown_state(&mermaid_panel(source));
        streaming_state.turns[0].running = running;
        streaming_state.turns[0].answer_streaming = answer_streaming;
        let rt = runtime_at(streaming_state, (900.0, 1200.0));
        let elements = rt.elements();
        assert!(elements.iter().any(|e| e.text.as_deref() == Some("flowchart LR")), "the source fallback draws while streaming ({running}/{answer_streaming})");
        assert!(elements.iter().all(|e| !e.key.as_deref().is_some_and(|k| k.starts_with("mermaid-note-"))), "no failure note while the answer streams ({running}/{answer_streaming})");
        assert!(rt.find_by_role("button", "Source").is_err(), "no dead source toggle on a failed diagram");
    }

    let mut streaming_state = markdown_state(&mermaid_panel(source));
    streaming_state.turns[0].running = true;
    streaming_state.turns[0].answer_streaming = true;
    let mut rt = runtime_at(streaming_state, (900.0, 1200.0));
    rt.update(|s, _| {
        s.turns[0].running = false;
        s.turns[0].answer_streaming = false;
        s.ledger.invalidate();
    });
    for _ in 0..4 { rt.frame(1.0 / 60.0); }
    let elements = rt.elements();
    let note = elements.iter().find(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.starts_with("mermaid-note-"))).expect("settled failure note");
    assert_eq!(note.role, "status");
    assert!(note.text.as_deref().is_some_and(|t| t.starts_with("Couldn't draw this diagram as Mermaid. ")), "the quiet note carries the web wording: {:?}", note.text);
    assert_eq!(note.label.as_deref(), note.text.as_deref(), "the note is its own accessible name");
    assert_eq!(note.accessible_name.as_deref(), note.text.as_deref(), "the screen reader reads the note");
    assert!(note.wrap && !note.text_cut, "the quiet note wraps instead of clipping");
    assert_eq!(note.text_color, Some(rt.state.theme.muted), "the note stays muted, not an error banner");
    assert!(note.visible[2] > 0.0 && note.visible[3] > 0.0, "the note is visible: {:?}", note.visible);
    assert!(elements.iter().any(|e| !e.exiting && e.text.as_deref() == Some("flowchart LR")), "the source fallback stays visible beside the note");
    assert!(rt.find_by_role("button", "Copy mermaid source").is_ok(), "the failed source can still be copied");
}

#[test]
fn a_wide_mermaid_diagram_scrolls_and_has_bounded_zoom_with_reset() {
    let mut rt = runtime_at(markdown_state(&mermaid_panel(D13_WIDE_SEQUENCE)), (1280.0, 1600.0));
    let elements = rt.elements();
    let scroll = elements.iter().find(|e| e.key.as_deref() == Some("code-scroll-code-0-0-0")).expect("the diagram scroll viewport");
    assert_eq!(scroll.scroll_axes, [true, false], "the wide diagram scrolls sideways");
    let fitted = rect_of(&rt, "mermaid-diagram-code-0-0-0");
    assert!(rt.find_by_role("button", "Zoom diagram out").expect("zoom out").disabled, "zoom out starts disabled at the fitted frame");
    assert!(rt.find_by_role("button", "Reset diagram zoom").is_err(), "Reset only shows once zoomed");

    rt.click_by_role("button", "Zoom diagram in");
    let zoomed = rect_of(&rt, "mermaid-diagram-code-0-0-0");
    assert!((zoomed[2] / fitted[2] - 1.5625).abs() < 0.02, "one zoom step grows the drawing by 1.5625: {zoomed:?} vs {fitted:?}");
    assert!(!rt.find_by_role("button", "Zoom diagram out").expect("zoom out").disabled);
    assert!(rt.find_by_role("button", "Reset diagram zoom").is_ok(), "Reset shows once zoomed");
    assert!(zoomed[2] > scroll.rect[2], "the zoomed drawing overflows into the horizontal scroller");
    let before_x = rect_of(&rt, "mermaid-diagram-code-0-0-0")[0];
    rt.update(|_, tx| tx.scroll_to_x("code-scroll-code-0-0-0", 180.0));
    rt.frame(0.1);
    let after_x = rect_of(&rt, "mermaid-diagram-code-0-0-0")[0];
    assert!(after_x < before_x - 100.0, "the zoomed diagram scrolls sideways: {before_x} -> {after_x}");

    for _ in 0..12 {
        if rt.find_by_role("button", "Zoom diagram in").expect("zoom in").disabled { break; }
        rt.click_by_role("button", "Zoom diagram in");
    }
    let bounded = rect_of(&rt, "mermaid-diagram-code-0-0-0");
    assert!(rt.find_by_role("button", "Zoom diagram in").expect("zoom in").disabled, "Zoom in stops at the bound");
    assert!(bounded[2] <= fitted[2] * 4.0 + 0.5, "zoom is bounded to 4x the fitted frame: {:?} vs {fitted:?}", bounded);
    assert!(bounded[2] > fitted[2] * 3.9, "the bound is reachable: {:?} vs {fitted:?}", bounded);

    rt.click_by_role("button", "Reset diagram zoom");
    let reset = rect_of(&rt, "mermaid-diagram-code-0-0-0");
    assert!((reset[2] - fitted[2]).abs() < 0.01 && (reset[3] - fitted[3]).abs() < 0.01, "Reset restores the first frame: {reset:?} vs {fitted:?}");
    assert!(rt.find_by_role("button", "Zoom diagram out").expect("zoom out").disabled, "zoom out disables again at the fitted frame");
    assert!(rt.find_by_role("button", "Reset diagram zoom").is_err(), "Reset leaves once back at the fitted frame");
}

#[test]
fn a_wide_mermaid_header_keeps_every_control_usable_at_phone_width() {
    for width in [390.0_f32, 320.0] {
        let mut rt = runtime_at(markdown_state(&mermaid_panel(D13_WIDE_SEQUENCE)), (width, 844.0));
        rt.click_by_role("button", "Zoom diagram in");
        let panel = rect_of(&rt, "code-0-0-0");
        let head = rect_of(&rt, "code-head");
        assert!(head[2] <= panel[2] + 0.5, "the header stays inside the card at {width}: {head:?} vs {panel:?}");
        for label in ["Source", "Zoom diagram out", "Zoom diagram in", "Reset diagram zoom", "Copy mermaid source"] {
            let button = rt.find_by_role("button", label).unwrap_or_else(|e| panic!("{label} at {width}: {e}"));
            let (bx, by, bw, bh) = (button.rect[0], button.rect[1], button.rect[2], button.rect[3]);
            assert!(bx >= panel[0] - 0.5 && bx + bw <= panel[0] + panel[2] + 0.5, "{label} stays inside the card at {width}: {button:?}");
            assert!(by >= head[1] - 0.5 && by + bh <= head[1] + head[3] + 0.5, "{label} stays inside the header at {width}: {button:?} vs {head:?}");
            assert!(button.visible[2] > 0.0 && button.visible[3] > 0.0, "{label} is not clipped at {width}: {:?}", button.visible);
            assert!(!button.disabled || label == "Zoom diagram out" || label == "Zoom diagram in", "{label} is usable at {width}");
        }
        let buttons: Vec<_> = ["Source", "Zoom diagram out", "Zoom diagram in", "Reset diagram zoom", "Copy mermaid source"].iter().map(|label| (*label, rt.find_by_role("button", label).unwrap().rect)).collect();
        let title = rt.elements().into_iter().find(|e| !e.exiting && e.text.as_deref() == Some("Mermaid")).expect("Mermaid label");
        for (i, (a_label, a)) in buttons.iter().enumerate() {
            assert!(a[0] >= title.rect[0] + title.rect[2] - 0.5, "{a_label} clears the Mermaid label at {width}: {a:?} vs {:?}", title.rect);
            for (b_label, b) in buttons.iter().skip(i + 1) {
                let overlap_x = (a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0]);
                let overlap_y = (a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1]);
                assert!(overlap_x <= 0.5 || overlap_y <= 0.5, "{a_label} and {b_label} overlap at {width}: {a:?} vs {b:?}");
            }
        }
        assert!(head[3] >= 30.0, "the header keeps its 30 px band at {width}: {head:?}");
        let scroll = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("code-scroll-code-0-0-0")).expect("the diagram scroll viewport");
        assert_eq!(scroll.scroll_axes, [true, false], "the phone diagram stays horizontally scrollable at {width}");
        assert!(rect_of(&rt, "mermaid-diagram-code-0-0-0")[2] > scroll.rect[2], "the wide drawing extends past the phone card at {width}");
    }
}

#[test]
fn mermaid_source_toggles_are_scoped_by_chat_and_turn() {
    let answer = mermaid_panel(D13_FLOWCHART);
    let mut rt = runtime_at(mermaid_state_turns("chat-a", &["u1", "u2"], &answer), (900.0, 1200.0));
    assert_eq!(rt.elements().iter().filter(|e| !e.exiting && e.key.as_deref() == Some("n:A")).count(), 2, "both turns draw their diagram");
    let sources = rt.find_all_by_role("button", "Source");
    assert_eq!(sources.len(), 2);
    rt.click(&sources[0].path);
    for _ in 0..4 { rt.frame(1.0 / 60.0); }
    assert_eq!(rt.elements().iter().filter(|e| !e.exiting && e.text.as_deref() == Some("flowchart LR")).count(), 1, "only the first turn shows its source");
    assert_eq!(rt.elements().iter().filter(|e| !e.exiting && e.key.as_deref() == Some("n:A")).count(), 1, "the other turn still draws its diagram");
    let sources = rt.find_all_by_role("button", "Source");
    assert_eq!(sources[0].help.as_deref(), Some("Show the diagram"));
    assert_eq!(sources[1].help.as_deref(), Some("Show the mermaid source"));

    rt.update(|s, _| {
        s.session.as_mut().expect("recorded session").chat_id = "chat-b".into();
        s.ledger.invalidate();
    });
    for _ in 0..4 { rt.frame(1.0 / 60.0); }
    assert_eq!(rt.elements().iter().filter(|e| !e.exiting && e.text.as_deref() == Some("flowchart LR")).count(), 0, "another chat does not inherit the source toggle");
    assert_eq!(rt.elements().iter().filter(|e| !e.exiting && e.key.as_deref() == Some("n:A")).count(), 2, "both diagrams draw in the other chat");
}

#[test]
fn matching_mermaid_node_moves_between_layouts_with_a_real_offset() {
    let mut rt = runtime_at(markdown_state(&mermaid_panel(D13_FLOWCHART)), (1280.0, 800.0));
    let before = rect_of(&rt, "n:A");
    rt.update(|s, _tx| {
        s.turns[0].answer = mermaid_panel("flowchart TD\n  A[Prompt] --> B[Next]\n  A --> C[Other]");
        s.ledger.merge(&mut s.turns_drawn, &s.turns.clone());
    });
    rt.frame(0.016);
    let mid = rect_of(&rt, "n:A");
    assert_ne!(before, mid, "a matching id is carried through the update");
    rt.frame(0.4);
    assert_ne!(mid, rect_of(&rt, "n:A"), "the mid-frame centre is not the settled centre");
}

#[test]
fn headings_match_web_scale_and_remote_images_show_alt_text_without_broken_glyph() {
    let md = "# One\n\n## Two\n\n### Three\n\n#### Four\n\nLook: ![architecture diagram](https://example.com/arch.png)\n";
    let rt = runtime_at(markdown_state(md), (1280.0, 800.0));
    let elements = rt.elements();
    let heading = |label: &str| {
        elements.iter().find(|e| e.text.as_deref() == Some(label)).unwrap_or_else(|| panic!("heading {label} drawn"))
    };
    let h1 = heading("One").text_style.as_ref().expect("h1 text style");
    let h2 = heading("Two").text_style.as_ref().expect("h2 text style");
    let h3 = heading("Three").text_style.as_ref().expect("h3 text style");
    let h4 = heading("Four").text_style.as_ref().expect("h4 text style");
    assert!((h1.size - 14.5 * 1.35).abs() < 0.05 && (h1.weight - 600.0).abs() < 1.0, "h1 {h1:?}");
    assert!((h2.size - 14.5 * 1.38).abs() < 0.05 && (h2.weight - 700.0).abs() < 1.0, "h2 {h2:?}");
    assert!((h3.size - 14.5 * 1.07).abs() < 0.05 && (h3.weight - 600.0).abs() < 1.0, "h3 {h3:?}");
    assert!((h4.size - 14.5).abs() < 0.05 && (h4.weight - 600.0).abs() < 1.0, "h4 {h4:?}");
    assert_eq!(heading("Four").text_color, Some(rt.state.theme.text), "h4 uses body text colour, not muted");
    let img = elements.iter().find(|e| e.role == "image" && e.label.as_deref() == Some("architecture diagram")).expect("remote image fallback");
    assert_eq!(elements.iter().filter(|e| e.parent == Some(elements.iter().position(|x| x.path == img.path).unwrap()) && e.role != "text" && e.text.is_none()).count(), 0, "no broken-image pixel glyph child");
}

#[test]
fn checked_tasks_use_an_accent_filled_box() {
    let rt = runtime(markdown_state("- [x] tested\n- [ ] pending\n  - nested bullet\n"));
    let elements = rt.elements();
    let task_path = |words: &str| {
        let row = elements.iter().find(|row| row.role == "checkbox" && row.label.as_deref() == Some(words)).expect("the task row");
        format!("{}/control", row.path)
    };
    let checked = elements.iter().find(|e| e.path == task_path("tested")).expect("the checked task's box");
    assert_eq!(checked.fill, rt.state.theme.accent, "a checked task is filled, not a bare open square");
    let pending = elements.iter().find(|e| e.path == task_path("pending")).expect("the pending task's box");
    assert_eq!(pending.fill, rt.state.theme.bg, "a pending task stays an empty box");
}
#[test]
fn tables_render_borderless_zebra_rows_inline_markdown_and_scroll_sideways_when_narrow() {
    let md = "| Step | Cost | Where | Note |\n| --- | --- | --- | --- |\n| read **two** | `0.02 ms` | every frame | fast path |\n| settle timer | 600 ms | after scroll | [docs](https://example.com) |\n| restore blur | 1 frame | no spring | extra wide column value here |\n";
    let rt = runtime_at(markdown_state(md), (1280.0, 800.0));
    let elements = rt.elements();
    let table = elements.iter().find(|e| e.key.as_deref() == Some("table-0-0-0")).expect("table drawn");
    assert_eq!(table.radius, 0.0, "table has no rounded card frame");
    assert!(table.border_color.is_none(), "table has no outer border");
    let row0 = elements.iter().find(|e| e.key.as_deref() == Some("table-row-0")).expect("first body row");
    let row1 = elements.iter().find(|e| e.key.as_deref() == Some("table-row-1")).expect("second body row");
    assert_eq!(row0.fill, rune::Color::TRANSPARENT, "odd 1-indexed body row stays transparent");
    assert_eq!(row1.fill, rt.state.theme.surface_2, "even 1-indexed body row wears surface_2");
    assert!(rt.find_by_role("link", "docs").is_ok(), "inline link renders inside table cell");
    assert!(elements.iter().any(|e| e.text.as_deref().is_some_and(|t| t.contains("0.02 ms"))), "inline code renders inside table cell");

    let narrow = runtime_at(markdown_state(md), (390.0, 844.0));
    let narrow_els = narrow.elements();
    let scroll = narrow_els.iter().find(|e| e.key.as_deref() == Some("table-0-0-0-scroll")).expect("narrow table wraps in horizontal scroll");
    assert_eq!(scroll.scroll_axes, [true, false], "wide table scrolls sideways at phone width");
    let cost_row = narrow_els.iter().find(|e| e.key.as_deref() == Some("table-row-0")).expect("first narrow body row");
    assert!(cost_row.rect[3] <= 42.0, "inline code cell stays on one line instead of wrapping: {:?}", cost_row.rect);
}
