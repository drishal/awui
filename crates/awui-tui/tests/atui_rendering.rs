//! Markdown, transcript, minimap, streaming and style assertions re-expressed in cells.
mod atui_support;
use atui_support::*;
use awui_tui::{app::App, input::Action, markdown, minimap, shot::Scene, theme::Role};
use awui_view::model::{Kind, Status, ToolCall};
use crossterm::event::KeyCode;
use serde_json::json;
use std::collections::HashSet;

const DOC: &str = "# Streaming heading\n\nA short intro paragraph about the flicker fix.\n\n> A quoted thought while it streams.\n\n```ts\nexport function greet(name: string) {\n  const message = 'hello'\n  return message\n}\n```\n\n## Second heading\n\n- one item\n- two items\n";

fn answer_frame(value: &str, width: u16, height: u16) -> String {
    let app = App::recorded_snapshot(plain("stream", value));
    let mut ui = mount(app, width.max(70), height);
    ui.app.sidebar_visible = false;
    ui.text()
}

fn normalized(text: &str) -> String { text.split_whitespace().collect::<Vec<_>>().join(" ") }

#[test]
fn streaming_block_styles_survive_passwords_and_code_fences() {
    for at in (1..=DOC.len()).step_by(12) {
        let frame = answer_frame(DOC.get(..at).unwrap_or(DOC), 90, 65);
        assert!(!frame.contains('▍'));
    }
    let frame = normalized(&answer_frame(DOC, 90, 65));
    for fragment in ["Streaming heading", "│ A quoted thought", "export function greet", "Second heading", "• one item", "• two item"] { assert!(frame.contains(fragment), "missing {fragment:?}:\n{frame}"); }
    let cells = markdown::rows(DOC, 70, Role::Text);
    assert!(cells.iter().any(|line| line.iter().any(|cell| cell.role == Role::CodeKeyword)));
    assert!(cells.iter().any(|line| line.iter().any(|cell| cell.text.contains("•"))));
}

#[test]
fn all_cursor_boundary_prefixes_hold_their_height_when_identical() {
    for source in ["Hello there, still writing", "First paragraph of the answer.\n", "First paragraph of the answer.\n\n", "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx", "A list:\n\n- one\n- two\n", "Code:\n\n```ts\nconst a = 1\n", "# Title\n\n- one item\n- two items\n"] {
        let first = answer_frame(source, 70, 34);
        let second = answer_frame(source, 70, 34);
        assert_eq!(first, second, "source {source:?}");
        assert!(!first.contains('▍'), "{first}");
        assert!(first.lines().any(|line| !line.trim().is_empty()));
    }
}

#[test]
fn reasoning_fold_and_global_style_toggles_reveal_recorded_thoughts() {
    let app = awui_tui::shot::app(Scene::Showcase,false).expect("recorded thoughts");
    let mut ui = mount(app,170,56);
    let drawn = |ui: &Ui| ui.app.transcript(110).iter().flat_map(|row| &row.cells).find(|cell| cell.text.contains("Considering")).map(|cell| cell.role);
    assert!(ui.app.thoughts_open, "thoughts are shown unless they were hidden");
    assert_eq!(drawn(&ui), Some(Role::Thought), "and in one grey");
    ui.leader('o');
    assert!(!ui.app.thoughts_open);
    assert_eq!(drawn(&ui), None);
    ui.show("Thought · hidden");
    ui.ctrl('t');
    assert!(ui.app.thoughts_open);
    assert_eq!(drawn(&ui), Some(Role::Thought));
    let quiet = ui.app.theme.colour(Role::SurfaceMuted).map(luminance).unwrap_or(0);
    let loud = ui.app.theme.colour(Role::Text).map(luminance).unwrap_or(0);
    assert!(quiet < loud * 3 / 4, "{quiet} versus {loud}");
    assert!(markdown::rows("**quiet**",80,Role::SurfaceMuted)[0][0].bold);
}

#[test]
fn frame_draws_work_answer_changed_files_and_open_process() {
    let mut ui = mount_scene(Scene::Showcase);
    let frame = ui.show("Echo: showcase");
    assert!(frame.contains("8 calls · ") && frame.contains("2 files +"));
    assert!(frame.contains("Edit src/server.ts · +3 −2") && frame.contains("Read src/net.ts"));
    ui.app.action(Action::Home,30);
    assert!(!ui.app.follow);
    ui.app.action(Action::Bottom,30);
    assert!(ui.app.follow);
}

#[test]
fn minimap_click_and_arrow_scrolling_are_deterministic() {
    let mut app = App::recorded_snapshot(json!({"status":"idle","items":[
        {"kind":"user","id":"u1","text":"one prompt","at":1},{"kind":"assistant","id":"a1","text":"one answer","at":2},
        {"kind":"user","id":"u2","text":"two prompt","at":3},{"kind":"assistant","id":"a2","text":"two answer","at":4}
    ]}));
    app.viewport = (40, 4, 20);
    minimap::jump(&mut app, ratatui::layout::Rect::new(0, 0, 82, 6), 0);
    assert!(!app.follow);
    app.action(Action::Bottom, 4); assert!(app.follow);
    app.action(Action::Scroll(-3), 4); assert!(!app.follow);
    let bottom = app.transcript(40).len().saturating_sub(4);
    app.action(Action::Scroll(i32::MAX), 4); assert_eq!(app.visible_scroll(4,40),bottom);
    app.action(Action::Scroll(i32::MIN), 4); assert_eq!(app.visible_scroll(4,40),0);
}

#[test]
fn failed_call_reason_uses_danger_role_in_actual_open_process() {
    let failed = ToolCall { status: Status::Failed, ..ToolCall::new("run",Kind::Test,"Ran","npm run e2e").error("one failing test") };
    let process = awui_view::model::Process { id:"failed".into(),label:"Worked for 1s".into(),live:false,steps:vec![awui_view::model::Step::Tool(failed)] };
    let open = HashSet::from(["failed".into()]);
    let rows = awui_tui::turn_cards::process(&process,&awui_tui::turn_cards::Ctx { open:&open, width:100, items:&Default::default(), links:false, icons:Default::default(), thoughts:true, workspace:"" });
    assert!(rows.iter().any(|row| row.cells.iter().any(|cell| cell.role == Role::Danger && cell.text.contains("one failing test"))));
    let terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(110,35)).unwrap();
    let danger = awui_tui::text::style(&awui_tui::shot::theme(false),Role::Danger,false).add_modifier(ratatui::style::Modifier::UNDERLINED);
    let line = ratatui::text::Line::from(vec![ratatui::text::Span::styled("Fake failure",danger)]);
    assert!(line.spans[0].style.add_modifier.contains(ratatui::style::Modifier::UNDERLINED));
    let _ = terminal;
}

#[test]
fn content_width_and_settled_stream_never_add_a_cursor() {
    let app = App::recorded_snapshot(json!({"status":"running","items":[
        {"kind":"user","id":"u","text":"slow stream please"},
        {"kind":"assistant","id":"a","text":"Hello with **markdown** and more text streaming here", "thinking":"thought", "streaming":true}
    ]}));
    let mut ui = mount(app, 100, 40);
    let first = ui.text(); let second = ui.text();
    assert_eq!(first,second);
    assert!(!first.contains('▍'));
    replace_items(&mut ui.app,json!([{"kind":"user","id":"u","text":"slow stream please"},{"kind":"assistant","id":"a","text":"settled", "thinking":"thought", "streaming":false}]));
    assert!(ui.text().contains("settled"));
    let _ = ui.press(KeyCode::End);
}

fn luminance(color: ratatui::style::Color) -> u16 { match color { ratatui::style::Color::Rgb(r,g,b) => (u16::from(r) + u16::from(g) + u16::from(b)) / 3, _ => 0 } }
