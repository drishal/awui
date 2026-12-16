//! Proof that a streaming answer's newest words ride the kit's Markdown reveal (the early
//! spike's per-word fade): the in-progress tail line joins the Markdown so the last prose
//! block parses with `streaming(true)` + `reveal(0.18)`, and a burst of chunks fades in word
//! by word in reading order instead of popping as plain text. Settled answers and reopened
//! chats draw at once, and reduced motion drops the fade, not the words.

use rune::Runtime;

use crate::feed::Part;
use crate::State;

/// The demo transcript's first turn: prompt + answer under construction, the answer streaming.
fn running_state(answer: &str) -> (State, u64) {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    // The demo messages feed the real `view` (`s.turns` empty): prompt, then the answer.
    s.turns.clear();
    s.messages = crate::feed::seed_transcript();
    s.messages.truncate(2);
    s.messages[1].parts = vec![Part::Markdown(answer.to_string())];
    let answer_id = s.messages[1].id;
    // The player names the answer's message as its stream target: that message draws as streaming.
    s.player.stream = Some(crate::feed::Stream::new(answer_id, 0, answer));
    (s, answer_id)
}

/// A prose/table/prose answer so the blocks above the tail are two different kinds.
fn answer_underway() -> String {
    "First paragraph settles here.\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n\nSecond paragraph is still typ".to_string()
}

fn mount(s: State) -> Runtime<State> {
    let mut rt = Runtime::new(s, crate::view, (900.0, 1200.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    rt
}

fn key_sets(rt: &Runtime<State>) -> Vec<Option<String>> {
    rt.elements().iter().map(|e| e.key.clone()).collect()
}

#[test]
fn a_streaming_tail_fades_through_the_markdown_instead_of_a_plain_text_pop() {
    let mut answer = answer_underway();
    let (s, _) = running_state(&answer);
    let mut rt = mount(s);

    // The blocks above the tail are mounted with their stable keys before it arrives.
    let before = key_sets(&rt);
    assert!(before.iter().any(|k| k.as_deref() == Some("md-1-0-0")), "first prose block: {before:?}");
    assert!(before.iter().any(|k| k.as_deref() == Some("table-1-0-1")), "the table block: {before:?}");

    // One stream chunk lands mid word, as the real player does frame by frame.
    answer.push_str("ing mid word");
    rt.update(|s, _| s.messages[1].parts[0] = Part::Markdown(answer.clone()));
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);

    let elements = rt.elements();
    // The newest words draw…
    let carried = elements.iter().find(|e| e.text.as_deref().is_some_and(|t| t.contains("mid word")));
    assert!(carried.is_some(), "the in-progress tail is drawn: {:?}", elements.iter().filter_map(|e| e.text.clone()).collect::<Vec<_>>());
    // …through the Markdown reveal, not a plain tail: the reveal only reaches kit Markdown.
    assert!(
        carried.is_some_and(|e| e.revealing || elements.iter().any(|other| other.revealing && other.key.as_deref().is_some_and(|k| k.starts_with("md-1-0-")))),
        "the newest words fade in: {:?}",
        elements.iter().map(|e| (e.key.clone(), e.revealing)).collect::<Vec<_>>()
    );
    // The old plain-text tail row is gone; its words ride the block above instead.
    assert!(elements.iter().all(|e| e.key.as_deref() != Some("tail-1-0")), "no separate plain tail element");
    // The blocks above never re-key, so they neither re-parse nor re-fade.
    let after = key_sets(&rt);
    assert!(after.iter().any(|k| k.as_deref() == Some("md-1-0-0")), "the first prose block keeps its key");
    assert!(after.iter().any(|k| k.as_deref() == Some("table-1-0-1")), "the table keeps its key");
}

#[test]
fn a_settled_or_reopened_answer_shows_at_once_with_no_fade() {
    let answer = "First paragraph settles here.\n\nSecond paragraph is complete.";
    let (mut s, _) = running_state(&answer);
    // No stream runs: a settled answer, or a chat reopened from its record.
    s.player.stream = None;
    let rt = mount(s);

    let elements = rt.elements();
    let full = elements.iter().filter_map(|e| e.text.clone()).collect::<Vec<_>>().join("\n");
    assert!(full.contains("complete."), "the whole answer draws at once: {full}");
    let fading: Vec<Option<String>> = elements.iter().filter(|e| e.revealing).map(|e| e.key.clone()).collect();
    assert!(fading.is_empty(), "a settled answer never fades: {fading:?}");
}

#[test]
fn reduced_motion_ends_the_tails_fade_immediately_while_normal_motion_still_cascades() {
    let mut answer = answer_underway();
    let (s, _) = running_state(&answer);
    let mut rt = mount(s);
    // A large burst: normal motion staggers its words past 0.3 s; reduced motion fades them
    // together, so the whole tail is solid within the one 0.18 s fade.
    answer.push_str(&" one two three four five six seven eight nine ten".repeat(4));
    rt.set_system_reduced_motion(true);
    rt.update(|s, _| s.messages[1].parts[0] = Part::Markdown(answer.clone()));
    for _ in 0..20 { rt.frame(1.0 / 60.0); }

    let elements = rt.elements();
    assert!(elements.iter().any(|e| e.text.as_deref().is_some_and(|t| t.contains("seven eight"))), "reduced motion still draws every word: {:?}", elements.iter().filter_map(|e| e.text.clone()).collect::<Vec<_>>());
    let fading: Vec<Option<String>> = elements.iter().filter(|e| e.revealing).map(|e| e.key.clone()).collect();
    assert!(fading.is_empty(), "reduced motion's one short fade is over: {fading:?}");

    // The same burst under normal motion is still mid-cascade at that point.
    let mut answer = answer_underway();
    let (s, _) = running_state(&answer);
    let mut rt = mount(s);
    answer.push_str(&" one two three four five six seven eight nine ten".repeat(4));
    rt.update(|s, _| s.messages[1].parts[0] = Part::Markdown(answer.clone()));
    for _ in 0..18 { rt.frame(1.0 / 60.0); }
    assert!(rt.elements().iter().any(|e| e.revealing), "normal motion staggers the burst's words over time");
}
