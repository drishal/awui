//! Proof for the assistant Markdown path: lone tildes stay literal while `~~…~~` strikes, raw HTML
//! draws as text, only http(s)/mailto destinations become links that open through Rune's URL route,
//! and a Mermaid fence draws as the web's non-rendered source with its Mermaid/Source header.

use rune::Runtime;
use rune_kit::markdown::{Block, Style};

use crate::State;

fn markdown_state(answer: &str) -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    s.turns = vec![crate::model::Turn {
        id: "md".into(), prompt: "Show the Markdown".into(), time: "9:40 am".into(), answer: answer.into(),
        plan: None, process: None, running: false, answer_streaming: false, prompt_source: None, answer_error: None,
        ending: None, files: Vec::new(),
    }];
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:9", "md-fixture", serde_json::json!({"chatId":"md-fixture","harnessId":"fake","status":"idle","workspace":{"id":"ws","path":"/workspace/demo","name":"demo"},"items":[],"pending":[],"capabilities":{}})));
    s.ledger.merge(&mut s.turns_drawn, &s.turns.clone());
    s
}

fn runtime(s: State) -> Runtime<State> {
    let mut rt = Runtime::new(s, crate::view, (900.0, 1200.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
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

#[test]
fn a_mermaid_fence_draws_as_source_with_its_header_and_copy_label() {
    let answer = "```mermaid\nflowchart LR\n  A --> B\n```\n";
    let rt = runtime(markdown_state(answer));
    let elements = rt.elements();
    assert!(elements.iter().any(|e| e.text.as_deref() == Some("Mermaid")), "header carries the Mermaid label");
    let source = elements.iter().find(|e| e.key.as_deref() == Some("mermaid-source-label")).expect("Source label");
    assert_eq!(source.text.as_deref(), Some("Source"));
    let copy = rt.find_by_role("button", "Copy mermaid source").expect("mermaid copy action");
    assert_eq!(copy.help.as_deref(), Some("Copy mermaid source"));
    assert!(elements.iter().any(|e| e.text.as_deref() == Some("flowchart LR")), "the source lines draw");
    assert!(elements.iter().all(|e| !e.key.as_deref().is_some_and(|k| k.starts_with("wrap-"))), "Mermaid source has no Wrap toggle");
    assert!(elements.iter().all(|e| e.label.as_deref() != Some("Run (bash)")), "Mermaid is not runnable");
}
