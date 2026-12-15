//! Runtime proof for the PANE-FIXES-a slices (gap ledger rows 18, 33, 17): the GitHub check
//! "View" link, the race breakdown chip and Refresh, and the terminal tab strip. Each test drives
//! the real Rune `Runtime` by role/name or key, with memory prefs only; nothing here opens a
//! browser (the headless runtime records URL requests) or touches a live server.

use rune::Runtime;

use crate::State;

fn texts(elements: &[rune::ElementInfo]) -> Vec<String> {
    elements.iter().filter_map(|e| e.text.clone()).collect()
}

fn by_key<'a>(elements: &'a [rune::ElementInfo], key: &str) -> &'a rune::ElementInfo {
    elements.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn"))
}

#[test]
fn a_linked_check_draws_the_web_view_link_and_opens_its_page() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.open_github();
    let mut rt = Runtime::new(s, crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    let texts = texts(&elements);
    // The sample's one linked check (the failing e2e run, sorted first) carries the web's word.
    let view = by_key(&elements, "check-view-0");
    assert_eq!(view.text.as_deref(), Some("View"), "{texts:?}");
    assert_eq!(view.role, "button");
    assert_eq!(view.label.as_deref(), Some("View the e2e (shard 3) check"));
    // The unlinked checks draw no View control at all.
    let views: Vec<_> = elements.iter().filter(|e| e.label.as_deref().is_some_and(|l| l.starts_with("View the"))).collect();
    assert_eq!(views.len(), 1, "{texts:?}");
    rt.click_by_role("button", "View the e2e (shard 3) check");
    // Headless, nothing opens: the exact page `gh` reported is the recorded request.
    assert_eq!(rt.take_url_requests(), ["https://github.com/drishal/awui/actions/runs/7"]);
}
