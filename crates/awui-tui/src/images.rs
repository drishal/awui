//! Server-addressed transcript pictures. The harness supplies only opaque ids:
//! awui-client fetches /api/images/<id>, never a local path from tool output.
//! A page an agent rendered is a picture too: the server's browser draws it and this fetches the PNG.
//! Placeholder rows exist before a fetch and in every unsupported terminal.
use crate::text::Cell;
use awui_client::Client;
use ratatui::layout::Rect;
use ratatui_image::{Resize, picker::Picker, sliced::{SlicedImage, SlicedProtocol}};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, SyncSender};

pub const MAX_ROWS: u16 = 12;
pub const MAX_COLS: u16 = 48;
/// Pictures asked for per chat.
const MAX_PICTURES: usize = 64;
/// An agent's page is read, not glanced at: it takes the text column and up to this many rows.
pub const PAGE_ROWS: u16 = 60;
const PAGE_COLS: u16 = 100;
const MAX_PIXELS: u64 = 32_000_000;
const PIXEL_SAMPLE: &str = "iVBORw0KGgoAAAANSUhEUgAAABAAAAAICAYAAADwdn+XAAAANElEQVR4nGO4Y2P0Hxm7LTiBggnJM1CiGSTGQIlmuAHkagYbQIlmDAPICVAGSjTDDaAkKgE0pj2QQ+g3uQAAAABJRU5ErkJggg==";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Graphics { Auto, On, Off }
impl Graphics {
    pub fn from_environment(env: &impl Fn(&str) -> Option<String>) -> Self {
        match env("AWUI_TUI_IMAGES").as_deref().map(str::to_ascii_lowercase).as_deref() {
            Some("off" | "false" | "0") => Self::Off,
            Some("on" | "true" | "1") => Self::On,
            _ => Self::Auto,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference { pub id: String, pub mime_type: String }
impl Reference {
    /// A stored page, named by where the server serves it.
    pub fn page(chat_id: &str, render_id: &str) -> Self { Self { id: awui_client::endpoints::chat_page_path(chat_id, render_id), mime_type: "text/html".into() } }
    fn is_page(&self) -> bool { self.mime_type == "text/html" }
}

/// How the server's browser should draw a page: this client's colours, in this terminal's pixels.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Paper { pub appearance: &'static str, pub variables: Vec<(&'static str, String)> }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub key: String,
    pub reference: Reference,
    /// The content rectangle relative to the transcript's first cell.
    pub x: u16,
    pub width: u16,
    pub height: u16,
}

/// `drawn` is the picture encoded once for the size it is shown at, whole: scrolling cuts rows from it.
struct Loaded { width: u32, height: u32, image: image::DynamicImage, drawn: Option<((u16, u16), SlicedProtocol)> }
struct Asked { reference: Reference, client: Client, paper: Paper, scale: f64 }
struct Fetch { reference: Reference, decoded: Option<(image::DynamicImage, u32, u32)> }

pub struct Store {
    pub picker: Picker,
    pub graphics: Graphics,
    pictures: HashMap<String, Loaded>,
    requested: HashSet<String>,
    waiting: HashSet<String>,
    paper: Paper,
    sender: Option<SyncSender<Asked>>,
    receiver: Receiver<Fetch>,
    fixture: bool,
    revision: u64,
    /// The terminal's own background, when it answered.
    pub background: Option<(u8, u8, u8)>,
}

impl Store {
    pub fn offline() -> Self { Self::make(Picker::halfblocks(), Graphics::Auto, true) }
    /// Real pictures as half blocks, for a frame drawn without a terminal.
    pub fn blocks() -> Self { Self::make(Picker::halfblocks(), Graphics::On, false) }
    pub fn fallback() -> Self { Self::make(Picker::halfblocks(), Graphics::Off, true) }

    /// Query before crossterm's event loop starts. Silent or unsupported terminal
    /// detection selects halfblocks; `Auto` therefore never invents a protocol.
    pub fn detect() -> Self {
        let graphics = Graphics::from_environment(&|name| std::env::var(name).ok());
        // The background is asked for in the same round trip: it says whether the terminal is light or dark.
        let options = ratatui_image::picker::cap_parser::QueryStdioOptions { terminal_background_color_osc: true, ..Default::default() };
        let (picker, said) = if matches!(graphics, Graphics::Off) { None } else { Picker::from_query_stdio_with_options(options).ok() }.unwrap_or_else(|| (Picker::halfblocks(), Vec::new()));
        let background = said.into_iter().find_map(|one| match one { ratatui_image::picker::Capability::Background(r, g, b) => Some((r, g, b)), _ => None });
        Self { background, ..Self::make(picker, graphics, false) }
    }

    fn make(picker: Picker, graphics: Graphics, fixture: bool) -> Self {
        let (result_tx, receiver) = mpsc::channel();
        let sender = if fixture || matches!(graphics, Graphics::Off) { None } else {
            let (sender, requests): (SyncSender<Asked>, _) = mpsc::sync_channel(16);
            std::thread::Builder::new().name("awui-tui-images".into()).spawn(move || {
                while let Ok(Asked { reference, client, paper, scale }) = requests.recv() {
                    let bytes = if reference.is_page() { capture(&client, &reference.id, &paper, scale) } else { client.image(&reference.id).ok() };
                    let decoded = bytes.and_then(|bytes| decode(&bytes));
                    // Closing the store closes both ends and ends this one worker.
                    if result_tx.send(Fetch { reference, decoded }).is_err() { break; }
                }
            }).expect("image worker thread");
            Some(sender)
        };
        Self { picker, graphics, pictures: HashMap::new(), requested: HashSet::new(), waiting: HashSet::new(), paper: Paper::default(), sender, receiver, fixture, revision: 0, background: None }
    }
    pub fn enabled(&self) -> bool {
        match self.graphics {
            Graphics::Off => false,
            Graphics::On => true,
            Graphics::Auto => self.fixture || !matches!(self.picker.protocol_type(), ratatui_image::picker::ProtocolType::Halfblocks),
        }
    }
    pub fn protocol_name(&self) -> &'static str { protocol_name(&self.picker) }
    pub fn len(&self) -> usize { self.pictures.len() }
    /// A repeat request is suppressed before a failed fetch, not only after it.
    pub fn request(&mut self, client: &Client, references: &[Reference], theme: &crate::theme::Theme) {
        let paper = theme.paper();
        if self.paper != paper {
            // A page drawn in the old colours is drawn again.
            for id in references.iter().filter(|reference| reference.is_page()).map(|reference| &reference.id) { self.requested.remove(id); self.pictures.remove(id); }
            self.paper = paper;
        }
        // The page is laid out as wide as it was measured for, in enough pixels for the widest text column.
        let scale = (f64::from(self.picker.font_size().width) * f64::from(PAGE_COLS) / awui_view::rendered_page::COLUMN_WIDTH * 4.0).ceil() / 4.0;
        for reference in references {
            if reference.is_page() && !self.enabled() { continue; }
            if !self.requested.insert(reference.id.clone()) { continue; }
            if self.fixture {
                if let Some((dynamic, width, height)) = decode(&pixel_sample()) { self.insert(reference.clone(), dynamic, width, height); }
            } else if let Some(sender) = &self.sender {
                // A full queue leaves the placeholder; the picture is asked for again once one of those arrives.
                if sender.try_send(Asked { reference: reference.clone(), client: client.clone(), paper: self.paper.clone(), scale: scale.clamp(1.0, 3.0) }).is_err() { self.requested.remove(&reference.id); break; }
                self.waiting.insert(reference.id.clone());
            }
        }
    }
    pub fn drain(&mut self) -> bool {
        let mut changed = false;
        while let Ok(result) = self.receiver.try_recv() {
            self.waiting.remove(&result.reference.id);
            self.revision = self.revision.wrapping_add(1);
            if let Some((dynamic, width, height)) = result.decoded { self.insert(result.reference, dynamic, width, height); }
            changed = true;
        }
        changed
    }
    fn insert(&mut self, reference: Reference, dynamic: image::DynamicImage, width: u32, height: u32) {
        self.pictures.insert(reference.id, Loaded { width, height, image: dynamic, drawn: None });
        self.revision = self.revision.wrapping_add(1);
    }
    /// Whether this picture is still on its way.
    pub fn waiting(&self, reference: &Reference) -> bool { self.waiting.contains(&reference.id) }
    /// Changes whenever a decoded picture arrives, so a cached transcript rebuilds.
    pub fn revision(&self) -> u64 { self.revision }
    pub fn item(&self, reference: Reference, key: String, x: u16, width: u16, available: u16) -> Item {
        let (cols, rows) = if reference.is_page() { (PAGE_COLS, PAGE_ROWS) } else { (MAX_COLS, MAX_ROWS) };
        let cell_width = width.min(cols).min(available.max(1));
        let height = self.pictures.get(&reference.id).filter(|_| self.enabled()).map_or(0, |picture| {
            let desired = Resize::Fit(None).size_for(&picture.image, self.picker.font_size(), (cell_width, 100).into());
            desired.height.min(rows)
        });
        Item { key, reference, x, width: cell_width, height }
    }
    pub fn placeholder(&self, item: &Item) -> Vec<Cell> {
        let dimensions = self.pictures.get(&item.reference.id).map(|picture| (picture.width, picture.height));
        let kind = item.reference.mime_type.strip_prefix("image/").unwrap_or(&item.reference.mime_type);
        let label = match dimensions { Some((width, height)) => format!("[image {width}x{height} {kind}]"), None => format!("[image {kind}]") };
        vec![crate::text::span(&label, crate::theme::Role::SurfaceMuted)]
    }
    /// Draw the rows of a picture that fall inside `area`; `top` is its first row, above the area when negative.
    pub fn draw(&mut self, item: &Item, top: i16, area: Rect, frame: &mut ratatui::Frame) {
        if !self.enabled() || item.height == 0 || area.width == 0 || area.height == 0 { return; }
        let Some(picture) = self.pictures.get_mut(&item.reference.id) else { return };
        let size = (item.width.min(area.width), item.height);
        if picture.drawn.as_ref().is_none_or(|(at, _)| *at != size) {
            let mut picker = self.picker.clone();
            // A page rarely ends on a whole row: its own colour fills the last one, not black.
            if item.reference.is_page() && picture.height > 0 {
                let image::Rgba([red, green, blue, _]) = image::GenericImageView::get_pixel(&picture.image, 0, picture.height - 1);
                picker.set_background_color(Some((red, green, blue)));
            }
            let Ok(whole) = SlicedProtocol::new(&picker, picture.image.clone(), Some(size.into())) else { return };
            picture.drawn = Some((size, whole));
        }
        if let Some((_, whole)) = &picture.drawn { frame.render_widget(SlicedImage::new(whole, (0, top).into()), area); }
    }
}

pub fn protocol_name(picker: &Picker) -> &'static str {
    match picker.protocol_type() {
        ratatui_image::picker::ProtocolType::Kitty => "kitty",
        ratatui_image::picker::ProtocolType::Sixel => "sixel",
        ratatui_image::picker::ProtocolType::Iterm2 => "iterm2",
        ratatui_image::picker::ProtocolType::Halfblocks => "halfblocks",
    }
}
/// Have the server draw a stored page, then fetch the PNG it kept.
fn capture(client: &Client, path: &str, paper: &Paper, scale: f64) -> Option<Vec<u8>> {
    let theme = paper.variables.iter().map(|(name, value)| ((*name).to_owned(), value.clone().into())).collect::<serde_json::Map<_, _>>();
    let answer = client.render_preview(path, &theme.into(), paper.appearance, awui_view::rendered_page::COLUMN_WIDTH as u32, scale).ok()?;
    client.image(answer.get("id")?.as_str()?).ok()
}
fn decode(bytes: &[u8]) -> Option<(image::DynamicImage, u32, u32)> {
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let (width, height) = reader.into_dimensions().ok()?;
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > MAX_PIXELS { return None; }
    let image = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.decode().ok()?;
    Some((image, width, height))
}
fn pixel_sample() -> Vec<u8> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.decode(PIXEL_SAMPLE).expect("valid built-in sample")
}

/// The newest pictures of a chat, newest first. Each is held decoded, so a chat full of screenshots keeps only its last ones.
pub fn references(value: &serde_json::Value) -> Vec<Reference> {
    let mut refs = Vec::new();
    let chat = value.get("chatId").and_then(serde_json::Value::as_str).unwrap_or("");
    for item in value.get("items").and_then(serde_json::Value::as_array).into_iter().flatten().rev() {
        if !matches!(item.get("kind").and_then(serde_json::Value::as_str), Some("user" | "tool")) { continue; }
        if let Some(page) = item.pointer("/htmlRender/id").and_then(serde_json::Value::as_str).filter(|_| !chat.is_empty()) { refs.push(Reference::page(chat, page)); }
        for image in item.get("images").and_then(serde_json::Value::as_array).into_iter().flatten().take(16) {
            let id = image.get("id").and_then(serde_json::Value::as_str).unwrap_or("");
            let mime_type = image.get("mimeType").and_then(serde_json::Value::as_str).unwrap_or("");
            if !id.is_empty() && matches!(mime_type, "image/png" | "image/jpeg" | "image/gif" | "image/webp") { refs.push(Reference { id: id.into(), mime_type: mime_type.into() }); }
        }
        if refs.len() >= MAX_PICTURES { break; }
    }
    refs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_chat_asks_for_its_newest_pictures_first() {
        let items: Vec<_> = (0..500).map(|n| serde_json::json!({"kind":"user","images":[{"id":format!("p{n}"),"mimeType":"image/png"}]})).collect();
        let refs = references(&serde_json::json!({"items":items}));
        assert_eq!((refs.len(), refs[0].id.as_str(), refs[MAX_PICTURES - 1].id.as_str()), (MAX_PICTURES, "p499", "p436"));
    }

    #[test]
    fn pictures_and_fallbacks_keep_their_bounds_and_labels() {
        let reference = Reference { id: "picture".into(), mime_type: "image/png".into() };
        let mut store = Store::fallback();
        let item = store.item(reference.clone(), "picture".into(), 2, 12, 16);
        assert_eq!((item.height, store.placeholder(&item)[0].text.as_str()), (0, "[image png]"));
        let (image, width, height) = decode(&pixel_sample()).expect("valid sample");
        store.insert(reference.clone(), image, width, height);
        assert_eq!(store.placeholder(&item)[0].text, "[image 16x8 png]");
        let item = Store::offline().item(reference, "p".into(), 2, 60, 60);
        assert_eq!((item.width, item.height), (48, 0));
        assert_eq!(protocol_name(&store.picker), "halfblocks");
        assert_eq!(references(&serde_json::json!({"items":[{"kind":"tool","images":[{"id":"p","mimeType":"image/png"},{"id":"bad","mimeType":"text/plain"}]}]})).len(), 1);
        assert!(decode(&[0; 10]).is_none());
    }

    #[test]
    fn a_rendered_page_is_a_picture_of_its_own_width_and_colours() {
        let value = serde_json::json!({"chatId":"c 1","items":[{"kind":"tool","id":"t","htmlRender":{"id":"page","title":"Chart","height":520}}]});
        let refs = references(&value);
        assert_eq!((refs.len(), refs[0].id.as_str()), (1, "/api/chats/c%201/html-render/page"));
        let mut store = Store::offline();
        let client = Client::new("http://127.0.0.1:9").expect("client");
        let theme = |light| crate::shot::theme(light);
        store.insert(refs[0].clone(), image::DynamicImage::new_rgb8(1000, 700), 1000, 700);
        store.requested.insert(refs[0].id.clone());
        store.paper = theme(false).paper();
        assert_eq!((store.paper.appearance, theme(true).paper().appearance), ("dark", "light"));
        let item = store.item(refs[0].clone(), "p".into(), 0, 99, 99);
        assert_eq!((item.width, item.height > MAX_ROWS), (99, true), "a page takes the text column: {item:?}");
        store.request(&client, &refs, &theme(false));
        assert_eq!(store.pictures[&refs[0].id].width, 1000, "the same colours keep the picture");
        store.request(&client, &refs, &theme(true));
        assert_eq!(store.pictures[&refs[0].id].width, 16, "new colours draw it again");
        assert_eq!(Store::fallback().item(refs[0].clone(), "p".into(), 0, 99, 99).height, 0);
    }

    #[test]
    fn a_picture_scrolled_half_away_shows_its_other_half_and_nothing_outside_its_area() {
        let reference = Reference { id: "picture".into(), mime_type: "image/png".into() };
        let mut store = Store::offline();
        store.insert(reference.clone(), image::DynamicImage::new_rgb8(200, 200), 200, 200);
        let item = store.item(reference, "p".into(), 0, 20, 20);
        assert!(item.height >= 6, "{item:?}");
        for (top, shown) in [(0, item.height), (-2, item.height - 2), (18 - 3, 3)] {
            let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(36, 20)).expect("terminal");
            terminal.draw(|frame| store.draw(&item, top, Rect::new(4, 1, 20, 18), frame)).expect("draw");
            let buffer = terminal.backend().buffer();
            let painted = |x: u16, y: u16| buffer.cell((x, y)).is_some_and(|cell| cell.style().bg.is_some_and(|colour| colour != ratatui::style::Color::Reset) || cell.symbol() != " ");
            assert_eq!((1..19).filter(|y| painted(5, *y)).count(), shown as usize, "top {top}");
            assert!((0..36).all(|x| !painted(x, 0) && !painted(x, 19)) && (0..20).all(|y| !painted(3, y) && !painted(24, y)));
        }
    }
}
