//! Offline snapshots of the real TUI view. The fixture supplies data through
//! the public Session seam; the interactive main.rs owns its own event loop.
use std::path::{Path, PathBuf};
use awui_client::{Client, SessionsOverview};
use awui_view::session::Session;
use ratatui::{Terminal, backend::TestBackend};
use serde_json::{Value, json};
use crate::app::App;
use crate::theme::Theme;

/// The named recordings offered by `tui-shot --scene`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scene { Plain, Showcase, Toolfail, Planned, Ask, Imagecall, Codemode, Evalcells, Edit, Todo, Subagents, Longlog, Manycalls, Testrun, Interleaved, Unfinished, Imagefallback }

impl Scene {
    const ALL: [(Self, &'static str); 17] = [
        (Self::Plain, "plain"), (Self::Showcase, "showcase"), (Self::Toolfail, "toolfail"), (Self::Planned, "planned"), (Self::Ask, "ask"), (Self::Imagecall, "imagecall"), (Self::Codemode, "codemode"), (Self::Evalcells, "evalcells"), (Self::Edit, "edit"), (Self::Todo, "todo"), (Self::Subagents, "subagents"), (Self::Longlog, "longlog"), (Self::Manycalls, "manycalls"), (Self::Testrun, "testrun"), (Self::Interleaved, "interleaved"), (Self::Unfinished, "unfinished"),
        (Self::Imagefallback, "imagecall-fallback"),
    ];
    pub fn parse(value: &str) -> Result<Self, String> {
        Self::ALL.iter().find(|(_, name)| *name == value).map(|(scene, _)| *scene)
            .ok_or_else(|| format!("unknown scene {value:?}: choose {}", Self::ALL.map(|(_, name)| name).join(", ")))
    }
    pub fn name(self) -> &'static str { Self::ALL.iter().find(|(scene, _)| *scene == self).map_or("", |(_, name)| name) }
    fn source(self) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/chats").join(if matches!(self, Self::Imagefallback) { "imagecall" } else { self.name() }).with_extension("json")
    }
    fn value(self) -> Result<Value, String> {
        let path = self.source();
        let text = std::fs::read_to_string(&path).map_err(|error| format!("read fixture {}: {error}", path.display()))?;
        serde_json::from_str(&text).map_err(|error| format!("parse fixture {}: {error}", path.display()))
    }
}

/// The dimensions, appearance and initial local navigation of one frame.
pub struct Options { pub scene: Scene, pub cols: u16, pub rows: u16, pub light: bool, pub keys: String,
    /// A running server to draw instead of a recorded scene.
    pub live: Option<String>,
    pub icons: crate::icons::Set,
    /// Colours to draw a scene in, over `light`.
    pub theme: Option<Theme>, }

/// The built-in palettes, at the depth a picture needs.
/// A base16 or base24 scheme file in the roles the server gives it, to look at a scene in any palette.
fn scheme(file: &str) -> Result<Theme, String> {
    let text = std::fs::read_to_string(file).map_err(|error| format!("{file}: {error}"))?;
    let scheme = awui_core::theme::parse_scheme(&text).map_err(|error| error.0)?;
    let server = awui_client::ServerTheme { source: "file".into(), vars: awui_core::theme::build_theme_vars(&scheme).0.into_iter().collect(), ..Default::default() };
    Ok(Theme::from_server_at(Some(&server), crate::theme::Depth::Truecolor))
}

pub fn theme(light: bool) -> Theme { Theme::from_server_at(Some(&crate::theme::built_in(light)), crate::theme::Depth::Truecolor) }

/// Build an actual App whose recorded transport is deliberately unreachable.
/// No server, SSE stream, config file or harness is needed for a snapshot.
pub fn app(scene: Scene, light: bool) -> Result<App, String> {
    let base = "http://127.0.0.1:9";
    // Offline scenes keep Unicode stylistic intentions; runtime icon settings are read only by the endpoint.
    let mut record = scene.value()?;
    let root = record.as_object_mut().ok_or_else(|| format!("fixture {} is not a chat object", scene.source().display()))?;
    root.insert("context".into(), json!({"tokens":33000,"window":100000,"percent":33}));
    if matches!(scene, Scene::Imagecall | Scene::Imagefallback) {
        if let Some(prompt) = root.get_mut("items").and_then(Value::as_array_mut).and_then(|items| items.first_mut()) {
            prompt["images"] = json!([{"id":"21ae735a7862b737f2441f7e7679db84","mimeType":"image/png"}]);
        }
    }
    for (key, value) in [
        ("chatId", json!("recorded")), ("harnessId", json!("fake")), ("sessionId", json!("fake:recorded")),
        ("workspace", json!({"id":"fixture","name":"Fixture project","path":"/tmp/awui-tui-fixture"})),
        ("config", json!({"model":"fake/echo","thinkingLevel":"high","permissionMode":"build","models":[{"key":"fake/echo","id":"echo","provider":"fake","name":"Echo"}],"thinkingLevels":["low","high"],"permissionModes":[{"id":"build","label":"Build","description":"Build mode"}]})),
    ] { root.insert(key.into(), value); }
    let overview: SessionsOverview = serde_json::from_value(json!({
        "workspaces":[{"id":"fixture","name":"Fixture project","path":"/tmp/awui-tui-fixture"}],
        "sessions":[{"id":"fake:recorded","harnessId":"fake","title":root.get("title").cloned().unwrap_or_else(|| json!(scene.name())),"liveChatId":"recorded","workspaceId":"fixture","updatedAt":"2026-12-05T00:00:00Z","messageCount":2}]
    })).map_err(|error| error.to_string())?;
    let mut app = App::new(base.into(), Client::new(base).map_err(|error| error.to_string())?, overview, theme(light), String::new());
    app.icons = crate::icons::Set::Unicode;
    if matches!(scene, Scene::Imagefallback) { app.images = crate::images::Store::fallback(); }
    if matches!(scene, Scene::Imagecall | Scene::Imagefallback) {
        if let Some(answer) = record.get_mut("items").and_then(Value::as_array_mut).and_then(|items| items.iter_mut().find(|item| item.get("kind").and_then(Value::as_str) == Some("assistant")).map(|item| &mut item["text"])) {
            *answer = json!("Echo: imagecall\n\nDocs: https://example.test and [source](src/lib.rs).\n\nSee https://example.test/path/ reference.");
        }
    }
    app.set_session(Session::recorded(base, "recorded", record));
    if matches!(scene, Scene::Imagecall) {
        app.work_expanded = true;
        if let Some(process) = app.latest_process() { app.open.insert(process); }
    }
    // Fixture commands cannot contact a server; suppress their offline notice.
    app.notice.clear();
    let rows = crate::sidebar::rows(&app);
    app.set_rows(rows);
    app.selected = crate::sidebar_nav::selected(&app.rows, Some("fake:recorded"));
    app.remember_selection();
    Ok(app)
}

/// Size the app before delivering keys, exactly as the event loop's first draw.
pub fn prepare(app: &mut App, cols: u16, rows: u16) -> Result<(), String> {
    if cols >= 110 && app.tabs.tabs.len() < 2 && app.images.len() == 0 && app.images.len() == 0 {
        let Some(current) = app.session.as_ref().map(|session| (session.chat_id.clone(), session.value.clone())) else { return draw(app, cols, rows).map(|_| ()) };
        let mut other = current.1.clone();
        other["chatId"] = json!("other");
        other["sessionId"] = json!("fake:other");
        other["title"] = json!("Earlier chat");
        app.set_session_in_tab(Session::recorded(&app.base, "other", other), true);
        app.set_session_in_tab(Session::recorded(&app.base, &current.0, current.1), true);
    }
    draw(app, cols, rows).map(|_| ())
}

/// Draw the real view, then give the caller every complete styled cell.
pub fn draw(app: &mut App, cols: u16, rows: u16) -> Result<Terminal<TestBackend>, String> {
    let mut terminal = Terminal::new(TestBackend::new(cols, rows)).map_err(|error| error.to_string())?;
    terminal.draw(|frame| crate::view::draw(frame, app)).map_err(|error| error.to_string())?;
    Ok(terminal)
}

/// Serialize all cells rather than a textual approximation. Explicit style
/// fields avoid enabling Ratatui's global serde feature and preserve indices.
pub fn frame(terminal: &Terminal<TestBackend>) -> Value {
    let buffer = terminal.backend().buffer();
    let cells = (0..buffer.area.height).map(|y| {
        (0..buffer.area.width).map(|x| buffer.cell((x, y)).map(|cell| {
            json!({"x":x,"y":y,"symbol":cell.symbol(),"style":style(cell.style())})
        }).unwrap_or_else(|| json!({"x":x,"y":y,"symbol":" ","style":style(Default::default())}))).collect::<Vec<_>>()
    }).collect::<Vec<_>>();
    json!({"version":1,"cols":buffer.area.width,"rows":buffer.area.height,"cells":cells})
}

fn style(style: ratatui::style::Style) -> Value {
    use ratatui::style::Modifier;
    let modifiers = style.add_modifier.difference(style.sub_modifier);
    let flags = [(Modifier::BOLD, "bold"), (Modifier::DIM, "dim"), (Modifier::ITALIC, "italic"), (Modifier::UNDERLINED, "underline"), (Modifier::REVERSED, "reversed")];
    let mut object = flags.into_iter().map(|(flag, name)| (name.into(), json!(modifiers.contains(flag)))).collect::<serde_json::Map<_, _>>();
    for (name, color) in [("fg", style.fg), ("bg", style.bg)] {
        let (value, rgb) = colour(color);
        object.insert(name.into(), value);
        object.insert(format!("{name}_rgb"), rgb);
    }
    Value::Object(object)
}

/// True colours become both a CSS hex string and explicit channels. Indexed
/// and named terminal colours stay identifiable instead of being guessed.
fn colour(color: Option<ratatui::style::Color>) -> (Value, Value) {
    use ratatui::style::Color::*;
    match color {
        None | Some(Reset) => (Value::Null, Value::Null),
        Some(Rgb(red, green, blue)) => (json!(format!("#{red:02x}{green:02x}{blue:02x}")), json!([red, green, blue])),
        Some(Indexed(index)) => (json!(format!("indexed({index})")), json!({"indexed":index})),
        Some(named) => (json!(named.to_string()), json!({"ansi":named.to_string()})),
    }
}

/// Let a live server's answers arrive.
fn settle(app: &mut App) {
    let until = std::time::Instant::now() + std::time::Duration::from_millis(400);
    while std::time::Instant::now() < until { app.tick(); app.recompute(false); std::thread::sleep(std::time::Duration::from_millis(20)); }
}

/// Render the fixture and put the full JSON document on stdout.
pub fn run(options: Options) -> Result<String, String> {
    if options.cols == 0 || options.rows == 0 { return Err("cols and rows must both be greater than zero".into()); }
    let mut app = match &options.live {
        Some(url) => { let mut app = App::connect_project(std::env::current_dir().map_err(|error| error.to_string())?, url)?; app.images = crate::images::Store::blocks(); if options.light { app.theme.follow_terminal((255, 255, 255)); } settle(&mut app); draw(&mut app, options.cols, options.rows)?; app }
        None => { let mut app = app(options.scene, options.light)?; app.icons = options.icons; if let Some(theme) = options.theme { app.theme = theme; } prepare(&mut app, options.cols, options.rows)?; app }
    };
    for token in options.keys.split(|character: char| character == ',' || character.is_whitespace()).filter(|token| !token.is_empty()) {
        // `text:words_like_this` types a phrase; a comma or a space would end the token.
        if let Some(words) = token.strip_prefix("text:") { for character in words.replace('_', " ").chars() { press(&mut app, &if character == ' ' { "space".to_owned() } else { character.to_string() })?; } }
        else if token != "wait" { press(&mut app, token)?; }
        if options.live.is_some() { settle(&mut app); draw(&mut app, options.cols, options.rows)?; }
        if app.quit { return Err("the key sequence quit the app before it could take a screenshot".into()); }
    }
    let terminal = draw(&mut app, options.cols, options.rows)?;
    let mut document = frame(&terminal);
    let value = document.as_object_mut().expect("frame is an object");
    value.insert("scene".into(), json!(options.scene.name()));
    value.insert("appearance".into(), json!(if options.light { "light" } else { "dark" }));
    serde_json::to_string_pretty(&document).map_err(|error| error.to_string())
}

/// The --scene branch bypasses server discovery and terminal-mode setup.
pub fn run_from_args(arguments: impl Iterator<Item = String>) -> Result<(), String> {
    let mut options = Options { scene: Scene::Plain, cols: 160, rows: 48, light: false, keys: String::new(), live: None, icons: Default::default(), theme: None };
    let mut arguments = arguments.peekable();
    if arguments.peek().is_some_and(|arg| arg == "--scene") { options.scene = Scene::parse(&arguments.next().and_then(|_| arguments.next()).ok_or("--scene needs a name")?)?; }
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--scene" => options.scene = Scene::parse(&arguments.next().ok_or("--scene needs a name")?)?,
            "--cols" => options.cols = arguments.next().ok_or("--cols needs a number")?.parse().map_err(|_| "--cols needs a u16".to_string())?,
            "--rows" => options.rows = arguments.next().ok_or("--rows needs a number")?.parse().map_err(|_| "--rows needs a u16".to_string())?,
            "--live" => options.live = Some(arguments.next().ok_or("--live needs a server address")?),
            "--light" => options.light = true,
            "--icons" => options.icons = crate::icons::Set::parse(Some(&arguments.next().ok_or("--icons needs nerd or unicode")?)),
            "--theme" => options.theme = Some(scheme(&arguments.next().ok_or("--theme needs a base16 scheme file")?)?),
            "--keys" => options.keys = arguments.next().ok_or("--keys needs comma-separated presses")?,
            "--help" | "-h" => {
                println!("usage: cargo run -p awui-tui --example tui-shot -- --scene plain|showcase|codemode|… [--cols 160] [--rows 48] [--light] [--icons nerd|unicode] [--theme SCHEME.yaml] [--keys \"space,ctrl+x,e\"]\n\nSeparate key presses by commas or spaces. Named keys: enter, escape, tab,\nbacktab, arrows, pageup, pagedown, home, end, backspace, delete and space. text:some_words types\na phrase. --live http://127.0.0.1:PORT draws a running server from the current\nproject folder instead of a scene; wait gives it time to answer.\nThe complete styled terminal-cell dump is written to stdout as JSON.");
                return Ok(());
            }
            other => return Err(format!("unknown screenshot option {other:?}")),
        }
    }
    println!("{}", run(options)?);
    Ok(())
}
/// Parse the small, comma- or whitespace-separated `--keys` grammar. No
/// terminal is required to create these crossterm press events.
fn parse_key(token: &str) -> Result<crossterm::event::KeyEvent, String> {
    use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
    let normalized = token.to_ascii_lowercase();
    let mut parts = normalized.split('+').collect::<Vec<_>>();
    let mut modifiers = KeyModifiers::NONE;
    while parts.first().is_some_and(|part| matches!(*part, "ctrl" | "control" | "alt" | "meta" | "shift")) {
        match parts.remove(0) {
            "ctrl" | "control" => modifiers |= KeyModifiers::CONTROL,
            "alt" | "meta" => modifiers |= KeyModifiers::ALT,
            _ => modifiers |= KeyModifiers::SHIFT,
        }
    }
    if parts.len() != 1 { return Err(format!("unknown key {token:?}: use comma-separated presses and + for modifiers")); }
    let code = match parts[0] {
        "enter" | "return" => KeyCode::Enter, "escape" | "esc" => KeyCode::Esc, "tab" => KeyCode::Tab, "backtab" => KeyCode::BackTab,
        "up" => KeyCode::Up, "down" => KeyCode::Down, "left" => KeyCode::Left, "right" => KeyCode::Right,
        "home" => KeyCode::Home, "end" => KeyCode::End, "pageup" => KeyCode::PageUp, "pagedown" => KeyCode::PageDown,
        "backspace" => KeyCode::Backspace, "delete" => KeyCode::Delete, "space" => KeyCode::Char(' '),
        one if one.chars().count() == 1 => KeyCode::Char(token.chars().last().expect("one character")),
        other => return Err(format!("unknown key {other:?}")),
    };
    Ok(KeyEvent { code, modifiers, kind: KeyEventKind::Press, state: crossterm::event::KeyEventState::NONE })
}

/// Deliver a parsed key after the sizing frame, exactly as the event loop does.
fn press(app: &mut App, token: &str) -> Result<(), String> {
    crate::events::key(app, &parse_key(token)?);
    // A recorded chat has no server, so a refused refresh must not look like a fault of the screen.
    if app.session.as_ref().is_some_and(|session| session.chat_id == "recorded") { app.notice.clear(); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(document: &Value) -> String {
        document["cells"].as_array().into_iter().flatten().map(|row| row.as_array().into_iter().flatten().map(|cell| cell["symbol"].as_str().unwrap_or("")).collect::<String>()).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn a_known_fixture_frame_dumps_every_cell_and_style() {
        let mut app = app(Scene::Plain, false).expect("recorded app");
        let terminal = draw(&mut app, 160, 48).expect("draw fixture");
        let document = frame(&terminal);
        assert_eq!((document["cols"].as_u64(), document["rows"].as_u64()), (Some(160), Some(48)));
        let rows = document["cells"].as_array().expect("rows");
        assert_eq!(rows.len(), 48);
        assert!(rows.iter().all(|row| row.as_array().is_some_and(|row| row.len() == 160)));
        assert_eq!(document.pointer("/cells/0/0/style/bg").and_then(Value::as_str), Some("#171a20"));
        assert!(text(&document).contains("Echo: hello there"));
        let answer = rows.iter().filter(|row| text(&json!({"cells": [row]})).contains("  Echo: hello there")).flat_map(|row| row.as_array().into_iter().flatten().skip(40)).find(|cell| cell["symbol"] == "E").expect("echo cell");
        assert_eq!(answer["style"]["fg"], json!("#f5f6f7"));
        assert!(["bold", "italic", "underline", "dim", "reversed"].iter().all(|name| answer["style"].get(name).is_some()));
    }

    #[test]
    fn screenshot_finds_real_image_cells_and_text_backed_fallbacks() {
        let mut app = app(Scene::Imagecall, false).expect("imagecall app");
        prepare(&mut app, 160, 48).expect("prepare imagecall");
        let terminal = draw(&mut app, 160, 48).expect("draw imagecall");
        // The rows over the input, whose own foot is half a row too.
        let cells = &terminal.backend().buffer().content()[..160 * 40];
        // A prompt's face ends in half a row of its own colour, which is no picture.
        let foot = app.theme.prompt;
        let pixel = |cell: &ratatui::buffer::Cell| matches!(cell.symbol(), "▀" | "▄" | "█") && Some(cell.fg) != foot;
        assert!(cells.iter().any(pixel), "halfblocks show an actual decoded image");
        let document = frame(&terminal);
        assert!(text(&document).contains("[image 16x8 png]"), "{}", text(&document));
        assert!(!text(&document).contains('╭'), "no boxes");
        assert!(text(&document).contains("Echo: imagecall"));
        assert_eq!(app.images.len(), 1);
        let mut fallback = super::app(Scene::Imagefallback, false).expect("fallback app");
        prepare(&mut fallback, 160, 48).expect("prepare fallback");
        if let Some(id) = fallback.latest_process() { fallback.open.insert(id); }
        let terminal = draw(&mut fallback, 160, 48).expect("draw fallback");
        let document = frame(&terminal);
        assert!(text(&document).contains("[image 16x8 png]"), "{}", text(&document));
        assert!(!terminal.backend().buffer().content()[..160 * 40].iter().any(pixel), "unsupported images draw no graphics");
        assert!(text(&document).contains("Echo: imagecall"));
        let document = text(&frame(&terminal));
        let rows = fallback.transcript(100);
        let model = rows.iter().map(|row| row.cells.iter().map(|cell| cell.text.as_str()).collect::<String>()).collect::<Vec<_>>().join("\n");
        assert_eq!(model.matches("[image 16x8 png]").count(), 2, "{model}; prompt={:?}", fallback.folded.as_ref().unwrap().source[0].prompt.as_ref().unwrap().images);
        assert!(rows.iter().all(|row| row.image.is_none()), "off images stay wholly text");
        assert!(app.transcript(100).iter().any(|row| row.image.as_ref().is_some_and(|item| item.key.starts_with("prompt:"))), "the prompt owns a rendered picture");
        assert!(document.contains("Echo: imagecall"));
    }

    #[test]
    fn osc8_targets_are_cells_not_unsanitised_escape_input() {
        let mut app = app(Scene::Imagecall, false).expect("imagecall app");
        app.links = crate::links::LinkSetting::On;
        if let Some(id) = app.latest_process() { app.open.insert(id); }
        prepare(&mut app, 160, 48).expect("prepare");
        let terminal = draw(&mut app, 160, 48).expect("draw");
        let value = frame(&terminal);
        assert!(text(&value).contains("Echo: imagecall"));
        assert!(app.transcript(100).iter().flat_map(|row| &row.cells).any(|cell| cell.link.as_deref() == Some("https://example.test")));
        assert!(app.transcript(100).iter().flat_map(|row| &row.cells).any(|cell| cell.link.as_deref() == Some("https://example.test/path/")));
        let urls = app.transcript(100).iter().flat_map(|row| row.cells.iter().filter_map(|cell| cell.link.clone()).collect::<Vec<_>>()).collect::<Vec<_>>();
        assert!(urls.iter().any(|url| url == "file:///tmp/awui-tui-fixture/docs/screenshots/usage.png"), "{urls:?}");
        app.folded.as_mut().unwrap().turns[0].process.as_mut().unwrap().steps.iter_mut().for_each(|step| if let awui_view::model::Step::Tool(call) = step { call.target = "/tmp/bad\x1b[2J.rs".into(); });
        app.invalidate_transcript();
        assert!(app.transcript(100).iter().flat_map(|row| &row.cells).any(|cell| cell.link.as_deref() == Some("file:///tmp/bad%1B%5B2J.rs")), "escape bytes stay inert");
        app.links = crate::links::LinkSetting::Off;
        assert!(!app.transcript(100).iter().flat_map(|row| &row.cells).any(|cell| cell.link.is_some()));
    }

    #[test]
    fn keys_and_light_change_a_recorded_frame() {
        let mut dark = run(Options { scene: Scene::Showcase, cols: 160, rows: 48, light: false, keys: "tab,space".into(), live: None, icons: crate::icons::Set::Unicode, theme: None }).expect("dark frame");
        let json: Value = serde_json::from_str(&dark).expect("dump JSON");
        assert!(text(&json).contains("Edit src/server.ts"), "{}", text(&json));
        dark.push('\n');
        let light = run(Options { scene: Scene::Plain, cols: 100, rows: 40, light: true, keys: String::new(), live: None, icons: crate::icons::Set::Unicode, theme: None }).expect("light frame");
        let light: Value = serde_json::from_str(&light).expect("light JSON");
        assert_eq!(light.pointer("/cells/0/0/style/bg").and_then(Value::as_str), Some("#f2f3f6"));
        assert_eq!(light["appearance"], json!("light"));
        assert!(run(Options { scene: Scene::Plain, cols: 100, rows: 40, light: false, keys: "nonsense".into(), live: None, icons: crate::icons::Set::Unicode, theme: None }).is_err());
    }
}
