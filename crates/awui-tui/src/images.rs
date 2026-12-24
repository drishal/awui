//! Server-addressed transcript pictures. The harness supplies only opaque ids:
//! awui-client fetches /api/images/<id>, never a local path from tool output.
//! Placeholder rows exist before a fetch and in every unsupported terminal.
use crate::text::Cell;
use awui_client::Client;
use ratatui::layout::Rect;
use ratatui_image::{Resize, StatefulImage, picker::Picker, protocol::StatefulProtocol};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, SyncSender};

pub const MAX_ROWS: u16 = 12;
pub const MAX_COLS: u16 = 48;
/// Pictures asked for per chat.
const MAX_PICTURES: usize = 64;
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub key: String,
    pub reference: Reference,
    /// The content rectangle relative to the transcript's first cell.
    pub x: u16,
    pub width: u16,
    pub height: u16,
}

struct Loaded { width: u32, height: u32, protocol: StatefulProtocol }
struct Fetch { reference: Reference, decoded: Option<(image::DynamicImage, u32, u32)> }

pub struct Store {
    pub picker: Picker,
    pub graphics: Graphics,
    pictures: HashMap<String, Loaded>,
    requested: HashSet<String>,
    sender: Option<SyncSender<(Reference, Client)>>,
    receiver: Receiver<Fetch>,
    fixture: bool,
    revision: u64,
}

impl Store {
    pub fn offline() -> Self { Self::make(Picker::halfblocks(), Graphics::Auto, true) }
    pub fn fallback() -> Self { Self::make(Picker::halfblocks(), Graphics::Off, true) }

    /// Query before crossterm's event loop starts. Silent or unsupported terminal
    /// detection selects halfblocks; `Auto` therefore never invents a protocol.
    pub fn detect() -> Self {
        let graphics = Graphics::from_environment(&|name| std::env::var(name).ok());
        let picker = if matches!(graphics, Graphics::Off) { Picker::halfblocks() } else { Picker::from_query_stdio().unwrap_or_else(|_| Picker::halfblocks()) };
        Self::make(picker, graphics, false)
    }

    fn make(picker: Picker, graphics: Graphics, fixture: bool) -> Self {
        let (result_tx, receiver) = mpsc::channel();
        let sender = if fixture || matches!(graphics, Graphics::Off) { None } else {
            let (sender, requests): (SyncSender<(Reference, Client)>, _) = mpsc::sync_channel(16);
            std::thread::Builder::new().name("awui-tui-images".into()).spawn(move || {
                while let Ok((reference, client)) = requests.recv() {
                    let decoded = client.image(&reference.id).ok().and_then(|bytes| decode(&bytes));
                    // Closing the store closes both ends and ends this one worker.
                    if result_tx.send(Fetch { reference, decoded }).is_err() { break; }
                }
            }).expect("image worker thread");
            Some(sender)
        };
        Self { picker, graphics, pictures: HashMap::new(), requested: HashSet::new(), sender, receiver, fixture, revision: 0 }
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
    pub fn request(&mut self, client: &Client, references: &[Reference]) {
        for reference in references {
            if !self.requested.insert(reference.id.clone()) { continue; }
            if self.fixture {
                if let Some((dynamic, width, height)) = decode(&pixel_sample()) { self.insert(reference.clone(), dynamic, width, height); }
            } else if let Some(sender) = &self.sender {
                // A full queue leaves the placeholder; the picture is asked for again once one of those arrives.
                if sender.try_send((reference.clone(), client.clone())).is_err() { self.requested.remove(&reference.id); break; }
            }
        }
    }
    pub fn drain(&mut self) -> bool {
        let mut changed = false;
        while let Ok(result) = self.receiver.try_recv() {
            if let Some((dynamic, width, height)) = result.decoded { self.insert(result.reference, dynamic, width, height); }
            changed = true;
        }
        changed
    }
    fn insert(&mut self, reference: Reference, dynamic: image::DynamicImage, width: u32, height: u32) {
        let protocol = self.picker.new_resize_protocol(dynamic);
        self.pictures.insert(reference.id, Loaded { width, height, protocol });
        self.revision = self.revision.wrapping_add(1);
    }
    /// Changes whenever a decoded picture arrives, so a cached transcript rebuilds.
    pub fn revision(&self) -> u64 { self.revision }
    pub fn item(&self, reference: Reference, key: String, x: u16, width: u16, available: u16) -> Item {
        let cell_width = width.min(MAX_COLS).min(available.max(1));
        let height = self.pictures.get(&reference.id).filter(|_| self.enabled()).map_or(0, |picture| {
            let desired = picture.protocol.size_for(Resize::Fit(None), (cell_width, 100).into());
            desired.height.min(MAX_ROWS)
        });
        Item { key, reference, x, width: cell_width, height }
    }
    pub fn placeholder(&self, item: &Item) -> Vec<Cell> {
        let dimensions = self.pictures.get(&item.reference.id).map(|picture| (picture.width, picture.height));
        let kind = item.reference.mime_type.strip_prefix("image/").unwrap_or(&item.reference.mime_type);
        let label = match dimensions { Some((width, height)) => format!("[image {width}x{height} {kind}]"), None => format!("[image {kind}]") };
        vec![crate::text::span(&label, crate::theme::Role::SurfaceMuted)]
    }
    /// The protocol can reserve its whole grid area in TestBackend. A visible
    /// image is never overlaid on a card border or the transcript's next row.
    pub fn draw(&mut self, item: &Item, area: Rect, frame: &mut ratatui::Frame) {
        if !self.enabled() || item.height == 0 || area.width == 0 || area.height == 0 { return; }
        let Some(picture) = self.pictures.get_mut(&item.reference.id) else { return };
        frame.render_stateful_widget(StatefulImage::new().resize(Resize::Fit(None)), area, &mut picture.protocol);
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
    for item in value.get("items").and_then(serde_json::Value::as_array).into_iter().flatten().rev() {
        if !matches!(item.get("kind").and_then(serde_json::Value::as_str), Some("user" | "tool")) { continue; }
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
    use ratatui::widgets::{Block, Borders};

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
    fn an_image_preserves_a_cards_two_cell_insets() {
        let (image, _, _) = decode(&pixel_sample()).expect("sample");
        let mut protocol = Picker::halfblocks().new_resize_protocol(image);
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(36, 10)).expect("terminal");
        terminal.draw(|frame| {
            frame.render_widget(Block::new().borders(Borders::ALL), frame.area());
            frame.render_stateful_widget(StatefulImage::new().resize(Resize::Fit(None)), Rect::new(2, 2, 32, 5), &mut protocol);
        }).expect("draw");
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer.cell((0, 0)).unwrap().symbol(), "┌");
        assert_eq!(buffer.cell((35, 9)).unwrap().symbol(), "┘");
        assert_eq!(buffer.cell((1, 2)).unwrap().symbol(), " ");
        assert_eq!(buffer.cell((34, 2)).unwrap().symbol(), " ");
        assert!(buffer.content().iter().any(|cell| matches!(cell.symbol(), "▀" | "▄" | "█") || cell.style().fg.is_some()));
    }
}
