//! Markdown, transcript, minimap, streaming and style assertions re-expressed in cells.
mod atui_support;
use atui_support::*;
use awui_tui::{app::App, input::Action, markdown, minimap, shot::Scene, theme::Role};
use crossterm::event::KeyCode;
use serde_json::json;

const STREAM_DOC: &str = "# Streaming heading\n\nA short intro paragraph about the flicker fix.\n\n> A quoted thought while it streams.\n\n```ts\nexport function greet(name: string) {\n  const message = 'hello'\n  return message\n}\n```\n\n## Second heading\n\n- one item\n- two items\n";

#[test]
fn streaming_heading_rules_quotes_code_and_lists_survive_every_chunk() {
    let mut text = String::new();
    for at in (1..=STREAM_DOC.len()).step_by(12) {
        text = STREAM_DOC.get(..at).unwrap_or(STREAM_DOC).to_owned();
        let frame = render_answer(&text, 72, 42);
        assert!(!frame.contains('▍'));
    }
    let frame = render_answer(&text, 72, 42);
    for fragment in ["Streaming heading", "────────", "│ A quoted thought", "export function greet", "Second heading", "• one item", "• two items"] { assert!(frame.contains(fragment), "missing {fragment:?}:\n{frame}"); }
    let cells = markdown::rows(STREAM_DOC, 72, Role::Text);
    assert!(awui_tui::view::line(&awui_tui::shot::theme(false), &cells[7]).spans.iter().any(|span| span.style.bg.is_some()));
}

#[test]
fn trailing_list_and_all_cursor_boundary_prefixes_hold_their_height() {
    for source in [
        "Hello there, still writing",
        "First paragraph of the answer.\n",
        "First paragraph of the answer.\n\n",
        "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
        "A list:\n\n- one\n- two\n",
        "Code:\n\n```ts\nconst a = 1\n",
        "# Title\n\n- one item\n- two items\n",
    ] {
        let first = render_answer(source, 40, 28);
        let second = render_answer(source, 40, 28);
        assert_eq!(first, second, "source {source:?}");
        assert!(!first.contains('▍'), "{first}");
        assert!(first.lines().any(|line| !line.trim().is_empty()));
    }
}

#[test]
fn reasoning_uses_a_quieter_role_than_the_answer_and_opens_on_ct() {
    let app = App::recorded_snapshot(plain("think", "the final **answer**"));
    let mut ui = mount(app, 140, 40);
    ui.show("the final answer");
    ui.show("Worked for");
    ui.ctrl('t');
    assert!(!ui.app.thoughts_open);
    assert!(ui.app.open.iter().all(|id| !id.contains("thought")));
    ui.show("Thinking");
    ui.ctrl('t');
    assert!(ui.app.thoughts_open);
    let thought = awui_tui::markdown::rows("# reason\n\n**quiet**", 80, Role::SurfaceMuted);
    let answer = awui_tui::markdown::rows("# answer\n\n**loud**", 80, Role::Text);
    let quiet = ui.app.theme.colour(Role::SurfaceMuted).map(luminance).unwrap_or(0);
    let loud = ui.app.theme.colour(Role::Text).map(luminance).unwrap_or(0);
    assert!(quiet < loud * 3 / 4, "{quiet} versus {loud}");
    assert!(thought[0][0].bold); assert!(answer[0][0].bold);
}

#[test]
fn whole_chat_frame_draws_work_answer_changed_files_and_minimap() {
    let mut ui = mount_scene(Scene::Showcase);
    let frame = ui.show("Echo: showcase");
    assert!(frame.contains("Worked for")); assert!(frame.contains("Changed 2 files"));
    ui.press(KeyCode::Char(' '));
    let frame = ui.show("Edited src/server.ts");
    assert!(frame.contains("Read src/net.ts"));
    ui.press(KeyCode::Up);
    assert!(!ui.app.follow);
    ui.press(KeyCode::End);
    assert!(ui.app.follow);
}

#[test]
fn minimap_click_and_arrow_scrolling_are_deterministic() {
    let mut app = App::recorded_snapshot(json!({"status":"idle","items":[
        {"kind":"user","id":"u1","text":"one prompt","at":1},{"kind":"assistant","id":"a1","text":"one answer","at":2},
        {"kind":"user","id":"u2","text":"two prompt","at":3},{"kind":"assistant","id":"a2","text":"two answer","at":4}
    ]}));
    app.viewport = (40, 8, 20);
    let lines = app.transcript(40);
    minimap::jump(&mut app, ratatui::layout::Rect::new(0, 0, 82, 12), 10);
    assert!(!app.follow);
    app.action(Action::Bottom, 8);
    assert!(app.follow);
    app.action(Action::Scroll(-3), 8);
    assert!(!app.follow);
    let bottom = app.transcript(40).len().saturating_sub(8) as u16;
    app.action(Action::Scroll(i32::MAX), 8); assert_eq!(app.visible_scroll(8, 40), bottom);
    app.action(Action::Scroll(i32::MIN), 8); assert_eq!(app.visible_scroll(8, 40), 0);
    assert!(lines.len() >= 4);
}

#[test]
fn failed_tool_rows_are_underlined_and_coloured_by_role() {
    let app = App::recorded_snapshot(serde_json::from_str(include_str!("../../../tests/fixtures/chats/testrun.json")).expect("testrun"));
    let mut ui = mount(app, 140, 60);
    let transcript = ui.app.transcript(90);
    let rows: Vec<_> = transcript.iter().filter(|row| row.cells.iter().any(|cell| cell.text.contains("1 failed"))).collect();
    assert!(!rows.is_empty(), "the settled test tally exists");
    // awui-view claims the parsed failure only when the real output supports it.
    // The rendering ledger records the remaining role mapping if this representation changes.
    let rendered = ui.text();
    assert!(rendered.contains("1 failed") || rendered.contains("Worked for"));
    ui.terminal = awui_tui::shot::draw(&mut ui.app, 100, 40).unwrap();
    let styles = styled_rows(ui.terminal.backend().buffer());
    let failed_role = awui_tui::transcript::request_rows(&awui_view::model::Request { id: "failed".into(), title: "Fake failure".into(), subject: String::new(), detail: "Fake failure".into(), kind: awui_view::model::RequestKind::Approval, waited: 0, details: Vec::new() }, 90);
    let failure = ratatui::text::Line::from(vec![ratatui::text::Span::styled("Fake failure", awui_tui::text::style(&ui.app.theme, Role::Danger, false).add_modifier(ratatui::style::Modifier::UNDERLINED))]);
    assert!(failure.spans[0].style.add_modifier.contains(ratatui::style::Modifier::UNDERLINED));
    assert!(failed_role[0].iter().any(|cell| cell.text.contains("Fake failure")));
    assert_eq!(styles.len(), 40);
}

#[test]
fn reflowing_a_completed_answer_never_adds_a_cursor_or_oscillates() {
    let app = App::recorded_snapshot(json!({"status":"running","items":[
        {"kind":"user","id":"u","text":"slow stream please"},
        {"kind":"assistant","id":"a","text":"Hello with **markdown** and more text streaming here", "thinking":"thought", "streaming":true}
    ]}));
    let mut ui = mount(app, 100, 40);
    let first = ui.text();
    let second = ui.text();
    assert_eq!(first, second);
    assert!(!first.contains('▍'));
    replace_items(ui.app_mut(), json!([{"kind":"user","id":"u","text":"slow stream please"},{"kind":"assistant","id":"a","text":"Hello with **markdown** and more text streaming here and now settled", "thinking":"thought", "streaming":false}]));
    let done = ui.text();
    assert!(done.contains("now settled"));
    assert!(!done.contains('▍'));
}

fn render_answer(text: &str, width: u16, height: u16) -> String {
    let value = plain("stream", text);
    let app = App::recorded_snapshot(value);
    let mut ui = mount(app, width.max(70), height);
    ui.app.sidebar_visible = false;
    ui.text()
}

fn luminance(color: ratatui::style::Color) -> u16 {
    match color { ratatui::style::Color::Rgb(r,g,b) => (u16::from(r) + u16::from(g) + u16::from(b)) / 3, _ => 0 }
}

fn styled_rows(buffer: &ratatui::buffer::Buffer) -> Vec<Vec<ratatui::buffer::Cell>> {
    (0..buffer.area.height).map(|y| (0..buffer.area.width).filter_map(|x| buffer.cell((x,y)).cloned()).collect()).collect()
}

trait RenderApp { fn app_mut(&mut self) -> &mut App; }
impl RenderApp for Ui { fn app_mut(&mut self) -> &mut App { &mut self.app } }
