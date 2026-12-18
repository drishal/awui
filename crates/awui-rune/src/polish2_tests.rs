//! POLISH-2 visual-defect repairs, proved through the real Rune runtime: rects and text at the
//! widths the coordinator's pictures were taken at (390 px phone, 1280 px desk).
use super::*;
use rune::Runtime;

fn runtime(mut s: State, width: f32, height: f32) -> Runtime<State> {
    s.player.no_stream = true;
    s.settings_kicked = true;
    let mut rt = Runtime::new(s, crate::view, (width, height), rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    rt
}

/// Frames until the layout memos the tiers read (`centre`) have converged.
fn settle(rt: &mut Runtime<State>) {
    rt.frame(0.0);
    for _ in 0..40 {
        rt.frame(1.0 / 120.0);
    }
}

fn rect(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).map(|e| e.rect).unwrap_or_else(|| panic!("{key} has no layout"))
}

fn text_rect(rt: &Runtime<State>, want: &str) -> [f32; 4] {
    rt.elements().into_iter().find(|e| e.text.as_deref() == Some(want)).map(|e| e.rect).unwrap_or_else(|| panic!("no laid-out text {want:?}"))
}

/// A recorded chat with the terminal pane open (the sample shell), pane width at its default.
fn terminal_state() -> State {
    crate::code_ui::set_pane_width_kind("terminal", None);
    let mut s = State::new();
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
    s.prefs = prefs::Prefs::memory();
    s.sidebar_pref = Some(true);
    s.open_terminal();
    s
}

#[test]
fn the_terminal_tab_words_share_the_header_marks_edge() {
    // The first tab's word sat 6 px left of the header mark's edge (tab flush at the pane border,
    // its 12 px padding against the head's 18 px inset). The strip insets 6 px so the word and the
    // mark start on the same line.
    let mut s = terminal_state();
    if let Some(local) = s.term.tabs.first_mut() { local.label = "awui".to_string(); }
    s.term.targets = vec![crate::terminal_ui::ComputerTarget { id: "lab00002".to_string(), name: "Lab".to_string() }];
    let tab = crate::terminal_ui::TermTab::computer(&s.term.targets[0].clone(), "/home/lab/awui");
    s.term.tabs.push(tab.clone());
    s.term.active_key = tab.key.clone();
    s.term_open_active();
    let mut rt = runtime(s, 1280.0, 800.0);
    settle(&mut rt);
    let mark = rect(&rt, "mark");
    let first = rect(&rt, "term-tab-local");
    let word = rt.elements().into_iter().find(|e| e.text.as_deref() == Some("awui") && e.rect[0] >= first[0] && e.rect[1] >= first[1] && e.rect[1] < first[1] + first[3]).expect("the first tab's word").rect;
    assert!((word[0] - mark[0]).abs() <= 0.5, "the first tab word starts at {} px, the header mark at {} px", word[0], mark[0]);
}

#[test]
fn the_todo_card_ends_at_its_last_row() {
    // The expanded todo card carried ~70 px of empty space under its last item in the CHAT-06b
    // stills. The card's own bottom padding is the web's 8 px (`.todo-card`), with the call body's
    // 10 px below it: neither stack may grow a second blank band.
    let mut s = State::new();
    s.prefs = prefs::Prefs::memory();
    crate::scene_todo_phases(&mut s, false);
    let mut rt = runtime(s, 390.0, 844.0);
    settle(&mut rt);
    let card = rect(&rt, "todo-card");
    let last = text_rect(&rt, "The old idea");
    let inner = (card[1] + card[3]) - (last[1] + last[3]);
    assert!(inner <= 10.0 && inner >= 0.0, "{inner} px between the last todo row and the card's bottom border");
    let body = rt.elements().into_iter().filter(|e| e.key.as_deref() == Some("body") && e.rect[0] <= card[0] && e.rect[1] <= card[1] && e.rect[0] + e.rect[2] >= card[0] + card[2] && e.rect[1] + e.rect[3] >= card[1] + card[3])
        .min_by_key(|e| (e.rect[2] * e.rect[3]) as i64).map(|e| e.rect).expect("the call body around the todo card");
    let outer = (body[1] + body[3]) - (card[1] + card[3]);
    assert!(outer <= 12.0 && outer >= 0.0, "{outer} px between the todo card and its body's bottom border");
}

#[test]
fn the_approval_status_reads_whole_when_queued_at_the_phone_width() {
    // With two more approvals queued, the strip's status was the only shrinkable text and cut to
    // "Waiting for app…" at 390 px. The status now never shrinks; the queue count gives way first,
    // and Stop stays inside the card either way.
    let mut s = State::new();
    s.prefs = prefs::Prefs::memory();
    s.load_fixture("ask");
    for (id, title) in [("q2", "Allow tool: write"), ("q3", "Allow tool: bash")] {
        let mut next = crate::fixture::approval();
        next.id = id.into();
        next.title = title.into();
        s.requests.push(next);
    }
    let mut rt = runtime(s, 390.0, 844.0);
    settle(&mut rt);
    let status = rt.elements().into_iter().find(|e| e.text.as_deref() == Some("Waiting for approval")).expect("the approval status");
    assert!(!status.text_cut, "the status is cut at 390 px ({} px wide)", status.rect[2]);
    // The wider phone card fits the count whole; if a narrower pane drops it, it must never fragment.
    let more = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("req-more"));
    assert!(more.as_ref().is_none_or(|more| !more.text_cut), "the queue count fragments at 390 px instead of reading whole");
    let (card, stop) = (rect(&rt, "req-q1"), rect(&rt, "req-stop"));
    assert!(stop[0] + stop[2] <= card[0] + card[2] - 12.0, "Stop ends at {} px, past the card's {} px right inset", stop[0] + stop[2], card[0] + card[2] - 12.0);
}

#[test]
fn the_second_opinion_title_reads_whole_at_the_phone_width() {
    // Title and route both shrank alike, cutting "Second opinion" to "Second opi…" at 390 px while
    // the route kept half its width. The route gives way first now (the web wraps it under the title).
    let mut s = State::new();
    s.prefs = prefs::Prefs::memory();
    crate::scene_chat_actions(&mut s, false);
    let mut rt = runtime(s, 390.0, 844.0);
    settle(&mut rt);
    let title = rt.elements().into_iter().find(|e| e.text.as_deref() == Some("Second opinion")).expect("the opinion title");
    assert!(!title.text_cut, "the title is cut at 390 px ({} px wide)", title.rect[2]);
    assert!(title.rect[2] >= 80.0, "the title is {} px wide at 390 px", title.rect[2]);
    // Open chat keeps the card's right inset.
    let card = rect(&rt, "second-opinion-op1");
    let button = rect(&rt, "open-opinion-op1");
    assert!(card[0] + card[2] - (button[0] + button[2]) >= 9.5, "Open chat leaves {} px of the card's right inset", card[0] + card[2] - (button[0] + button[2]));
}

#[test]
fn scheme_action_columns_line_up_across_rows() {
    // Every card reserves the four action slots (web's `theme-card-actions`), so a button sits
    // in the same column inside its card on every card, including a card that carries only Delete.
    let mut s = State::new();
    s.prefs = prefs::Prefs::memory();
    crate::theme_menu::scene_library(&mut s, false);
    let mut rt = runtime(s, 1280.0, 800.0);
    settle(&mut rt);
    let card = |key: &str| rect(&rt, &format!("scheme-card-{key}"));
    for action in ["scheme-duplicate", "scheme-export"] {
        let yml = rect(&rt, &format!("{action}-theme-yml"));
        let ocean = rect(&rt, &format!("{action}-ocean"));
        let yml_offset = yml[0] - card("scheme:")[0];
        let ocean_offset = ocean[0] - card("scheme:ocean")[0];
        assert!((yml_offset - ocean_offset).abs() <= 0.5, "{action} sits {} px into theme.yml's card and {} px into Ocean's", yml_offset, ocean_offset);
    }
    let broken_del = rect(&rt, "scheme-delete-broken");
    let ocean_del = rect(&rt, "scheme-delete-ocean");
    let broken_offset = broken_del[0] - card("scheme:broken")[0];
    let ocean_offset = ocean_del[0] - card("scheme:ocean")[0];
    assert!((broken_offset - ocean_offset).abs() <= 0.5, "Delete sits {} px into the broken card and {} px into Ocean's", broken_offset, ocean_offset);
}

#[test]
fn no_tab_runs_under_the_overflow_chevron() {
    // Tabs keep their web width floor and then scroll horizontally. Their titles
    // ellipsise inside the tab box rather than being squeezed into one letter.
    for (width, height, all_six) in [(1280.0, 800.0, true), (390.0, 844.0, false)] {
        let mut s = State::new();
        s.prefs = prefs::Prefs::memory();
        crate::scene_tabs(&mut s, false);
        let mut rt = runtime(s, width, height);
        settle(&mut rt);
        let chevron = rect(&rt, "tab-overflow");
        for i in 0..6 {
            if let Some(tab) = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(format!("tab-{i}").as_str())).map(|e| e.rect) {
                assert!(tab[2] >= 120.0 - 0.5, "at {width} px tab-{i} is crushed to {} px", tab[2]);
                let title = rt.elements().into_iter().find(|e| e.text.as_deref().is_some_and(|t| t.contains("Restore native tabs")));
                if let Some(title) = title {
                    assert!(title.rect[0] >= chevron[0] - 1.0 || title.rect[0] + title.rect[2] <= chevron[0] + 1.0,
                        "title crosses into the overflow chevron: {title:?} at {chevron:?}");
                }
            }
        }
        // Every tab remains in the strip's scrolling content; past the floor another is opened by the menu.
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("tab-overflow")), "at {width} px overflow menu stays available");
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("tab-0")), "at {width} px the active tab is not drawn");
        if all_six {
            assert_eq!(rt.elements().iter().filter(|e| e.role == "tab").count(), 6, "at {width} px every tab has its horizontal-scroll row");
        }
    }
}

#[test]
fn markdown_table_cells_keep_their_inset_at_the_phone_width() {
    // The web scrolls a wide table inside its column (`.md-table` overflow-x); Rune truncates the
    // cell text inside the cell's 10 px insets. The long first column used to size the row, pushing
    // the last column's text flush past the table's right border at 390 px.
    let mut s = State::new();
    crate::scene_markdown(&mut s, false);
    let mut rt = runtime(s, 390.0, 844.0);
    settle(&mut rt);
    let table = rt.elements().into_iter().find(|e| (e.key.as_deref().unwrap_or("")).starts_with("table-"))
        .map(|e| e.rect).expect("the markdown table");
    for want in ["read the two booleans", "every frame", "arm the settle timer", "after a scroll"] {
        let cell = text_rect(&rt, want);
        assert!(cell[0] >= table[0] + 9.0, "{want:?} starts at {} px, inside the table's left inset", cell[0] - table[0]);
        assert!(cell[0] + cell[2] <= table[0] + table[2] - 9.0, "{want:?} ends {} px from the table's right border, past its inset", table[0] + table[2] - (cell[0] + cell[2]));
    }
    // At desk width the same table fits whole: no cell is cut.
    let mut wide = State::new();
    crate::scene_markdown(&mut wide, false);
    let mut rt = runtime(wide, 1280.0, 800.0);
    settle(&mut rt);
    let cut = rt.elements().into_iter().filter(|e| e.text.is_some() && e.text_cut).map(|e| e.text.unwrap_or_default()).collect::<Vec<_>>();
    assert!(!cut.contains(&"read the two booleans".to_string()), "at 1280 px the long cell still truncates: {cut:?}");
}

#[test]
fn the_terminal_pane_takes_the_phone_width() {
    // At 390 px the web's terminal is a full-width sheet over the chat; Rune's slot took its
    // 320 px floor beside a squeezed chat sliver. The pane now takes the window, as the document
    // pane already did, and the chat column collapses behind it.
    let mut rt = runtime(terminal_state(), 390.0, 844.0);
    settle(&mut rt);
    let slot = rect(&rt, "file-slot-terminal");
    assert!(slot[2] >= 389.0, "the terminal slot is {} px wide at 390 px, not the window", slot[2]);
    let pane = rect(&rt, "terminal-pane");
    assert!(pane[0] + pane[2] >= 378.0, "the pane card ends at {} px, short of the window's right edge minus its well", pane[0] + pane[2]);
    let centre = rect(&rt, "centre");
    assert!(centre[2] < 40.0, "the chat column keeps {} px beside a phone terminal", centre[2]);
    // The grid follows the full-width pane instead of the 320 px floor it replaces.
    let cols = rt.state.term.grid.as_ref().expect("the terminal grid").cols;
    let expect = crate::terminal_ui::cells_for(390.0, 844.0).0;
    assert_eq!(cols, expect, "the grid is fitted to the full phone width (term size {:?})", rt.state.term.size);
    let (pane_r, grid_r) = (pane, rect(&rt, "term-grid"));
    assert!(grid_r[0] + grid_r[2] <= pane_r[0] + pane_r[2] + 0.5, "grid {grid_r:?} spills out of the pane {pane_r:?}");
}
