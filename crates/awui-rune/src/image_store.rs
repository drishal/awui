//! The transcript's and composer's pictures: one bounded worker and cache keyed by the server's
//! image id (`Conversation.tsx`'s `SentImages`, `ImageViewer.tsx`, `Composer.tsx`'s chips).
//!
//! The web points `<img src="/api/images/<id>">` at the server and lets the browser decode; the
//! native client has no browser, so this module fetches the same route through the shared client
//! (`awui_client`), decodes PNG/JPEG/GIF/WebP within fixed bounds, and keeps the decoded pixels
//! for as many pictures as the budgets allow. No file path ever crosses this seam: a thumbnail is
//! always addressed by the id the server issued, and a picture the server no longer holds answers
//! a 404, which the row draws as nothing at all — where the web removes the broken thumbnail.
//!
//! The budgets are counted per store: entries, decoded bytes, and pixels per picture (checked
//! before decoding, so a 60000×60000 header cannot allocate). A chat's pictures are kept as copies
//! no larger than a tile can show (`TILE_SIDE`); the viewer asks for the sharp one (`MAX_SIDE`) when
//! it opens. A picture the budgets let go keeps its size, so its tile keeps its place, and drawing
//! that tile asks for the picture again. At most `WORKERS` threads fetch and decode, newest first.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use awui_view::turns::{ImageRef, ToolItem};
use rune::{El, Pixels, SurfaceFit, Transition, col, el, row, text};

use crate::theme;
use crate::ui::{icon, icons};
use crate::State;

/// How many pictures one window keeps decoded. A longer chat refetches the oldest when drawn again.
pub const MAX_ENTRIES: usize = 200;
/// The decoded-byte budget across every kept picture (RGBA, so four bytes a pixel).
pub const MAX_BYTES: u64 = 48 * 1024 * 1024;
/// The largest picture that may be decoded at all, checked before any allocation.
pub const MAX_PIXELS: u64 = 24_000_000;
/// The longest side a kept picture is scaled down to.
pub const MAX_SIDE: u32 = 2048;
/// The longest side of the copy a tile draws: its widest, 480 points, on a 2x screen.
pub const TILE_SIDE: u32 = 960;
/// A project badge's copy.
const LOGO_SIDE: u32 = 128;
/// Threads that fetch and decode at once.
pub const WORKERS: usize = 4;

/// What one fetch or decode produced, and what it can be drawn with. The size is the picture's own, whatever copy is kept.
#[derive(Clone)]
pub struct Picture {
    pub pixels: Pixels,
    pub width: u32,
    pub height: u32,
    /// The decoded RGBA byte count, for the store's budget.
    pub bytes: u64,
}

impl Picture {
    /// A picture from raw RGBA bytes: what the decoder produces, and what a still seeds.
    pub fn rgba(width: u32, height: u32, rgba: Vec<u8>) -> Picture {
        Picture { pixels: Pixels::from_rgba(width, height, rgba), width, height, bytes: (width as u64) * (height as u64) * 4 }
    }
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Picture").field("width", &self.width).field("height", &self.height).field("bytes", &self.bytes).finish()
    }
}

/// Where a picture is in its life. `Loading` draws the tile's empty face, `Lost` draws nothing.
#[derive(Clone, Debug)]
pub enum Load {
    /// On its way, with its size when it was here before.
    Loading(Option<(u32, u32)>),
    Ready(Picture),
    /// Let go to keep the budgets; it had this size.
    Dropped(u32, u32),
    Lost,
}

/// One worker's answer: the key it was asked for, and the picture or why there is none.
pub type Reply = (String, Result<Picture, String>);

/// A fetch's input: the server's own route for an id, or bytes the composer already holds.
pub enum Source {
    /// `/api/images/<id>` through the shared client, with the chat's cookie.
    Server { client: awui_client::Client, id: String },
    /// A project's raster logo (`/api/workspaces/<id>/logo`); the id is the workspace id, never a path.
    ProjectLogo { client: awui_client::Client, id: String },
    /// A pending attachment's own bytes: the composer's chips show what was attached before it
    /// was ever on the server.
    Bytes(Vec<u8>),
}

impl Source {
    fn read(self, side: u32) -> Result<Picture, String> {
        match self {
            Source::Server { client, id } => client.image(&id).map_err(|error| error.to_string()).and_then(|bytes| decode_to(&bytes, side)),
            Source::ProjectLogo { client, id } => client.project_logo(&id).map_err(|error| error.to_string()).and_then(|bytes| decode_to(&bytes, LOGO_SIDE)),
            Source::Bytes(bytes) => decode_to(&bytes, side),
        }
    }
}

/// What waits for a worker, last in first out: a chat opens at its end, so its newest pictures come first.
#[derive(Default)]
struct Jobs {
    waiting: Vec<(String, Source, u32)>,
    running: usize,
}

/// One worker: it ends when nothing waits, and a later request starts another.
fn work(jobs: &Mutex<Jobs>, tx: &Sender<Reply>) {
    loop {
        let (key, source, side) = {
            let Ok(mut jobs) = jobs.lock() else { return };
            match jobs.waiting.pop() {
                Some(job) => job,
                None => { jobs.running -= 1; return; }
            }
        };
        // A decoder that panics on a broken file loses that picture, not the worker's place.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| source.read(side))).unwrap_or_else(|_| Err("The image could not be decoded".into()));
        if tx.send((key, result)).is_err() { return; }
    }
}

/// The bounded picture cache and its workers' channel.
pub struct Store {
    entries: HashMap<String, Load>,
    /// Insertion order, oldest first: what the budgets evict.
    order: VecDeque<String>,
    bytes: u64,
    /// Bumped whenever a picture arrives, is lost, or is forgotten: the transcript's drawn rows
    /// read it, so a thumbnail appears the moment its decode lands.
    version: u64,
    /// Pictures a frame wanted and did not have: `tick` asks for them.
    wanted: RefCell<BTreeSet<String>>,
    jobs: Arc<Mutex<Jobs>>,
    tx: Sender<Reply>,
    rx: Receiver<Reply>,
}

impl Default for Store {
    fn default() -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        Store { entries: HashMap::new(), order: VecDeque::new(), bytes: 0, version: 0, wanted: RefCell::default(), jobs: Arc::default(), tx, rx }
    }
}

impl Store {
    /// What the key is doing now, if it was ever asked for.
    pub fn state(&self, key: &str) -> Option<&Load> {
        self.entries.get(key)
    }

    /// The drawn-rows version: a row that reads pictures compares it against what it drew.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// The pixels to draw, once they are here.
    pub fn picture(&self, key: &str) -> Option<&Picture> {
        match self.entries.get(key) {
            Some(Load::Ready(picture)) => Some(picture),
            _ => None,
        }
    }

    /// The picture's own size, here or let go.
    pub fn size(&self, key: &str) -> Option<(u32, u32)> {
        match self.entries.get(key)? {
            Load::Ready(picture) => Some((picture.width, picture.height)),
            Load::Dropped(width, height) => Some((*width, *height)),
            Load::Loading(size) => *size,
            Load::Lost => None,
        }
    }

    /// The pixels for something being drawn now. One that is not here is asked for.
    pub fn draw(&self, key: &str) -> Option<&Picture> {
        let picture = self.picture(key);
        if picture.is_none() && !matches!(self.entries.get(key), Some(Load::Loading(_) | Load::Lost)) { self.wanted.borrow_mut().insert(key.to_string()); }
        picture
    }

    /// Not here, and nobody is fetching it.
    pub fn absent(&self, key: &str) -> bool {
        matches!(self.entries.get(key), None | Some(Load::Dropped(..)))
    }

    /// Whether anything at all is still in flight, so `poll` keeps waking.
    pub fn any_loading(&self) -> bool {
        self.entries.values().any(|entry| matches!(entry, Load::Loading(_)))
    }

    /// Ask for one picture, once: a key that is loading, ready, or already lost is not asked again
    /// (the web's `<img>` tries once per mount; a new chat clears the store, as a remount would).
    pub fn request(&mut self, key: &str, source: Source) {
        let was = match self.entries.get(key) {
            None => None,
            Some(Load::Dropped(width, height)) => Some((*width, *height)),
            Some(_) => return,
        };
        self.entries.insert(key.to_string(), Load::Loading(was));
        self.order.push_back(key.to_string());
        let side = if key.starts_with(SHARP) { MAX_SIDE } else { TILE_SIDE };
        let Ok(mut jobs) = self.jobs.lock() else { return };
        jobs.waiting.push((key.to_string(), source, side));
        if jobs.running < WORKERS {
            jobs.running += 1;
            let (jobs, tx) = (self.jobs.clone(), self.tx.clone());
            std::thread::spawn(move || work(&jobs, &tx));
        }
    }

    /// Take every finished picture, or mark it lost. Returns whether anything changed.
    pub fn drain(&mut self) -> bool {
        let mut changed = false;
        while let Ok((key, result)) = self.rx.try_recv() {
            let Some(slot) = self.entries.get_mut(&key) else { continue };
            match result {
                Ok(picture) => *slot = Load::Ready(picture),
                Err(_) => *slot = Load::Lost,
            }
            changed = true;
        }
        if changed {
            self.version = self.version.wrapping_add(1);
            self.trim();
        }
        changed
    }

    /// Keep a picture the caller already decoded (a still's seed, or the loader's result).
    pub fn admit(&mut self, key: &str, picture: Picture) {
        if !self.entries.contains_key(key) { self.order.push_back(key.to_string()); }
        self.entries.insert(key.to_string(), Load::Ready(picture));
        self.version = self.version.wrapping_add(1);
        self.trim();
    }

    /// Let go of the oldest pictures the budgets no longer allow; their sizes stay. The byte count is summed from what is
    /// actually kept, so an evicted or replaced picture never leaves a stale charge behind.
    fn trim(&mut self) {
        loop {
            let kept = self.entries.values().filter_map(|entry| match entry { Load::Ready(picture) => Some(picture.bytes), _ => None });
            let (count, bytes) = kept.fold((0, 0), |(count, bytes), more| (count + 1, bytes + more));
            self.bytes = bytes;
            if count <= MAX_ENTRIES && bytes <= MAX_BYTES { break; }
            let Some(at) = self.order.iter().position(|key| self.picture(key).is_some()) else { break };
            let Some(key) = self.order.remove(at) else { break };
            if let Some((width, height)) = self.size(&key) { self.entries.insert(key, Load::Dropped(width, height)); }
        }
    }

    /// Forget every picture: a new chat, or one reopened, is a new mount on the web.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.wanted.borrow_mut().clear();
        if let Ok(mut jobs) = self.jobs.lock() { jobs.waiting.clear(); }
        self.bytes = 0;
        self.version = self.version.wrapping_add(1);
    }
}

/// Decode the server's bytes into Rune pixels: PNG, JPEG, GIF (its first frame) or WebP, refused
/// before decoding when its header declares more pixels than the store may allocate.
pub fn decode(bytes: &[u8]) -> Result<Picture, String> {
    decode_to(bytes, MAX_SIDE)
}

/// [`decode`], keeping a copy no longer than `side`.
fn decode_to(bytes: &[u8], side: u32) -> Result<Picture, String> {
    let reader = || image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|error| format!("The image could not be read: {error}"));
    let (declared_width, declared_height) = reader()?.into_dimensions().map_err(|error| format!("The image could not be read: {error}"))?;
    if declared_width == 0 || declared_height == 0 {
        return Err("The image was empty".into());
    }
    if u64::from(declared_width) * u64::from(declared_height) > MAX_PIXELS {
        return Err(format!("That image is too large to show ({declared_width}×{declared_height})"));
    }
    let decoded = reader()?.decode().map_err(|error| format!("The image could not be decoded: {error}"))?;
    let own = (decoded.width(), decoded.height());
    let decoded = if own.0.max(own.1) > side { decoded.thumbnail(side, side) } else { decoded };
    let rgba = decoded.into_rgba8();
    let (width, height) = rgba.dimensions();
    let rgba = rgba.into_raw();
    if width == 0 || height == 0 {
        return Err("The image was empty".into());
    }
    Ok(Picture { width: own.0, height: own.1, ..Picture::rgba(width, height, rgba) })
}

// ---- what the transcript asks for ----

/// The store key of a picture the server holds. Opaque ids are namespaced so a composer chip's
/// local key can never collide with a server id.
pub fn key(id: &str) -> String {
    format!("id:{id}")
}

/// The store key of a pending composer image.
pub fn pending_key(id: f64) -> String {
    format!("pending:{id}")
}

/// The key prefix of a picture's sharp copy, the viewer's.
const SHARP: &str = "sharp:";

/// Where a chat's or the composer's picture comes from.
fn source_of(s: &State, key: &str) -> Option<Source> {
    let key = key.strip_prefix(SHARP).unwrap_or(key);
    if let Some(id) = key.strip_prefix("id:") {
        return Some(Source::Server { client: s.session.as_ref()?.action_client().0, id: id.to_string() });
    }
    let image = s.composer.images.iter().find(|image| pending_key(image.id) == key)?;
    base64::engine::general_purpose::STANDARD.decode(&image.data).ok().map(Source::Bytes)
}

fn ask(s: &mut State, key: &str) {
    if let Some(source) = source_of(s, key) { s.images.request(key, source); }
}

/// Every picture the open chat's transcript names: a prompt's images and a call's result pictures.
/// Called from `poll`; a key the store already knows is skipped.
pub fn sync(s: &mut State) {
    if s.session.is_none() { return; }
    let mut keys: Vec<String> = Vec::new();
    for turn in s.source.iter() {
        if let Some(prompt) = turn.prompt.as_ref() {
            for image in prompt.images.iter().flatten() {
                keys.push(key(&image.id));
            }
        }
        for item in turn.process.iter().chain(turn.work_after.iter()) {
            let awui_view::turns::ChatItem::Tool(tool) = item else { continue };
            for image in tool_images(tool) {
                keys.push(key(&image.id));
            }
        }
    }
    for key in keys {
        if s.images.state(&key).is_none() { ask(s, &key); }
    }
}

/// Fold the workers' answers, and ask for what the transcript names while any fetch is out or the
/// chat's own pictures changed. Returns whether the frame should redraw.
pub fn tick(s: &mut State) -> bool {
    let changed = s.images.drain();
    // The walk over every item is not a per-frame cost: four times a second, and at once after a
    // chat's pictures were cleared (so its first drawn frame shows the thumbnails it can).
    if s.now >= s.images_sync_at {
        s.images_sync_at = s.now + 0.25;
        sync(s);
    }
    for key in s.images.wanted.take() { ask(s, &key); }
    changed || s.images.any_loading()
}

/// A tool item's result pictures, as the protocol carries them (`ToolItem.images`), parsed from
/// the item's retained protocol fields.
pub fn tool_images(item: &ToolItem) -> Vec<ImageRef> {
    item.extra.get("images").and_then(|images| serde_json::from_value::<Vec<ImageRef>>(images.clone()).ok()).unwrap_or_default()
}

/// A prompt's images and how many the prompt carried (`imageCount`): a prompt whose pictures the
/// server no longer lists keeps its count, and the bubble says how many it had.
pub fn prompt_images<'a>(s: &'a State, turn_id: &str) -> (Vec<ImageRef>, Option<f64>) {
    let Some(turn) = s.source.iter().find(|turn| turn.id == turn_id) else { return (Vec::new(), None) };
    let Some(prompt) = turn.prompt.as_ref() else { return (Vec::new(), None) };
    (prompt.images.clone().unwrap_or_default(), prompt.image_count)
}

// ---- drawing: thumbnails ----

/// The web's `.sent-images`: numbered tiles above the bubble, opening the viewer. A picture the
/// server no longer holds is not drawn at all; with every one gone the strip is absent.
pub fn thumbs(s: &State, scope: &str, images: &[ImageRef], max_w: f32, place: Place) -> Option<El> {
    if images.is_empty() { return None; }
    let shown: Vec<usize> = (0..images.len()).filter(|index| s.images.size(&key(&images[*index].id)).is_some()).collect();
    if shown.is_empty() { return None; }
    let keys: Vec<String> = shown.iter().filter_map(|index| images.get(*index)).map(|image| key(&image.id)).collect();
    // A prompt's pictures sit on the person's side (right); a call's result pictures sit at the
    // body's left edge (`.tool-images .sent-images { justify-content: flex-start }`).
    let mut strip = row().key(format!("sent-images-{scope}")).w_full().gap(8.0).flex_wrap();
    strip = match place {
        Place::Prompt => strip.justify_end(),
        Place::Tool => strip.justify_start(),
    };
    for (position, index) in shown.into_iter().enumerate() {
        let Some(image) = images.get(index) else { continue };
        strip = strip.child(tile(s, format!("sent-image-{scope}-{index}"), index, image, place, max_w, keys.clone(), position));
    }
    Some(strip)
}

/// Where a strip is drawn: above a prompt bubble, or inside a call's opened body.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Prompt,
    Tool,
}

/// "1 image", or "+2 more" when the prompt carried more than the server still lists
/// (`bubble-images` in the web's prompt).
pub fn count_line(s: &State, scope: &str, images: &[ImageRef], image_count: Option<f64>) -> Option<El> {
    let count = image_count?;
    if count <= images.len() as f64 { return None; }
    let extra = count - images.len() as f64;
    let words = if images.is_empty() { format!("{extra} {}", if extra == 1.0 { "image" } else { "images" }) } else { format!("+{extra} more") };
    Some(
        row().key(format!("bubble-images-{scope}")).gap(5.0).center_y()
            .child(icon("image-mark", icons::IMAGE, 13.0, s.theme.muted))
            .child(text(words).font(theme::label()).color(s.theme.muted)),
    )
}

/// One numbered thumbnail with its `#N` and size on the lower edge; pressing it opens the viewer
/// over the strip's pictures at this one.
fn tile(s: &State, key: String, index: usize, image: &ImageRef, place: Place, max_w: f32, keys: Vec<String>, position: usize) -> El {
    let t = &s.theme;
    let store_key = self_key(image);
    let picture = s.images.draw(&store_key);
    // A prompt's one picture shows as the web's preview card: up to 480 px wide at its own aspect,
    // no taller than 260 px; several are the 132 × 100 tiles. A call's result picture is always
    // the 168 × 112 tile the tool body gives it.
    let (w, h) = match place {
        Place::Prompt if keys.len() == 1 => {
            let w = max_w.min(480.0);
            let aspect = s.images.size(&store_key).map(|(width, height)| height as f32 / width.max(1) as f32).unwrap_or(0.62);
            (w, (w * aspect).min(260.0))
        }
        Place::Prompt => (132.0, 100.0),
        Place::Tool => (168.0, 112.0),
    };
    let mut face = el().key(format!("{key}-face")).w_full().h_full().radius(12.0).clip_rounded(12.0).cursor(rune::Cursor::ZoomIn);
    if let Some(picture) = picture {
        face = face.pixels_fit(&picture.pixels, SurfaceFit::Fill).hover_brightness(0.92).hover_scale(1.02);
    }
    el()
        .key(key.clone())
        .role("button")
        .label(format!("View image #{}", index + 1))
        .focusable(true)
        .w(w)
        .h(h)
        .radius(12.0)
        .clip_rounded(12.0)
        .border(1.0, t.hairline_strong())
        .fill(t.surface_2)
        .hover(t.hover())
        .on_press(move |s: &mut State| open(s, keys.clone(), position))
        .child(face)
        .child(label_pill(s, format!("{key}-label"), &store_key, index))
}

/// The web's `.image-label`: `#N` (bold) and the pixel size in a dark pill on the picture's lower
/// edge, in white on the dark face in every theme.
fn label_pill(s: &State, key: String, store_key: &str, index: usize) -> El {
    let mut pill = el().key(key).pin(Some(6.0), None, None, Some(6.0))
        .gap(5.0).px(7.0).py(2.0).radius(999.0).center_y().fill(rune::Color::BLACK.alpha(0.62))
        .child(text(format!("#{}", index + 1)).font(rune::TextStyle::new(11.0, 700.0).lh(16.5).mono()).color(rune::Color::WHITE));
    if let Some(size) = s.images.size(store_key).map(|(width, height)| format!("{width}×{height}")) {
        pill = pill.child(text(size).font(theme::mono_small()).color(rune::Color::WHITE.alpha(0.75)));
    }
    pill
}


fn self_key(image: &ImageRef) -> String {
    key(&image.id)
}

// ---- the viewer ----

/// What the viewer shows: the pictures it steps through, and which one is up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Viewer {
    pub keys: Vec<String>,
    pub index: usize,
    /// The composer held the keyboard when the picture opened: closing hands it back, as the web's
    /// dialog returns focus to the thumbnail it grew from.
    pub refocus: bool,
}

/// Open the viewer over a set of pictures, at `index` (the web's `setViewing`). The composer lets go
/// of the keyboard: a focused text editor would eat the arrows and Escape the viewer answers to.
pub fn open(s: &mut State, keys: Vec<String>, index: usize) {
    if keys.is_empty() { return; }
    let index = index.min(keys.len() - 1);
    let refocus = s.draft.focused;
    s.draft.focused = false;
    s.image_viewer = Some(Viewer { keys, index, refocus });
    sharpen(s);
}

/// Ask for the sharp copy of the picture that is up, when its tile's copy is a smaller one.
fn sharpen(s: &mut State) {
    let Some(key) = s.image_viewer.as_ref().and_then(|viewer| viewer.keys.get(viewer.index)).cloned() else { return };
    if s.images.size(&key).is_some_and(|(width, height)| width.max(height) > TILE_SIDE) { ask(s, &format!("{SHARP}{key}")); }
}

/// Step to the next (`by` 1) or previous (`by` -1) picture, wrapping at the ends as the web's
/// arrow keys do.
pub fn step(s: &mut State, by: i32) {
    let Some(viewer) = s.image_viewer.as_mut() else { return };
    let count = viewer.keys.len();
    if count < 2 { return; }
    let at = viewer.index as i64 + i64::from(by);
    viewer.index = at.rem_euclid(count as i64) as usize;
    sharpen(s);
}

/// Close the viewer, handing the keyboard back to the composer when it had it.
pub fn close(s: &mut State) {
    if let Some(viewer) = s.image_viewer.take() {
        s.draft.focused = viewer.refocus;
    }
}

/// The viewer's keys, which belong to it while it is up: Escape closes, the arrows step. Returns
/// whether the key was the viewer's.
pub fn viewer_key(s: &mut State, key: &rune::Key) -> bool {
    if s.image_viewer.is_none() { return false; }
    match key {
        rune::Key::Escape => { close(s); true }
        rune::Key::Left => { step(s, -1); true }
        rune::Key::Right => { step(s, 1); true }
        _ => false,
    }
}

/// The web's image count words: `3 of 5`, nothing for a single picture.
pub fn count_words(index: usize, total: usize) -> Option<String> {
    (total > 1).then(|| format!("{} of {total}", index + 1))
}

/// The lightbox itself: a dimmed backdrop, the picture fit inside the window, close and step
/// buttons, and the caption carrying the same `#N`, size and `N of M` as the web's viewer.
pub fn viewer(s: &State, window: (f32, f32)) -> Option<El> {
    let viewer = s.image_viewer.as_ref()?;
    let store_key = viewer.keys.get(viewer.index)?;
    let (width, height) = s.images.size(store_key)?;
    let picture = s.images.picture(&format!("{SHARP}{store_key}")).or_else(|| s.images.draw(store_key));
    let many = viewer.keys.len() > 1;
    // A phone has no room beside the picture (`@media (max-width: 640px)`): the width is the whole
    // window less its margin, and the step buttons move to the bottom corners.
    let phone = window.0 <= 640.0;
    let (max_w, max_h) = if phone { ((window.0 - 24.0).max(120.0), (window.1 - 150.0).max(80.0)) } else { ((window.0 - 140.0).max(120.0).min(window.0 - 24.0), (window.1 - 120.0).max(80.0)) };
    let scale = (max_w / width.max(1) as f32).min(max_h / height.max(1) as f32).min(1.0);
    let (w, h) = ((width as f32 * scale).max(1.0), (height as f32 * scale).max(1.0));
    let mut stage = row().key("image-viewer-stage").w_full().gap(14.0).center();
    if many && !phone {
        stage = stage.child(round_button("Previous image", icons::CHEVRON_LEFT, |s: &mut State| step(s, -1)));
    }
    let mut face = el().key("image-viewer-picture").w(w).h(h).radius(12.0).clip_rounded(12.0);
    if let Some(picture) = picture { face = face.pixels_fit(&picture.pixels, SurfaceFit::Fill); }
    stage = stage.child(
        face
            .border(1.0, rune::Color::WHITE.alpha(0.12))
            .box_shadow(rune::Shadow { x: 0.0, y: 24.0, blur: 60.0, spread: 0.0, color: rune::Color::BLACK.alpha(0.5), inset: false }),
    );
    if many && !phone {
        stage = stage.child(round_button("Next image", icons::CHEVRON_RIGHT, |s: &mut State| step(s, 1)));
    }
    let caption_font = rune::TextStyle::new(12.0, 400.0).lh(18.0).mono();
    let tag_font = rune::TextStyle::new(12.0, 700.0).lh(18.0).mono();
    let mut caption = row().key("image-viewer-caption").gap(10.0).px(12.0).py(6.0).radius(999.0).center_y().fill(rune::Color::BLACK.alpha(0.45))
        .child(text(format!("#{}", viewer.index + 1)).font(tag_font).color(rune::Color::WHITE));
    caption = caption.child(text(format!("{width}×{height}")).font(caption_font).color(rune::Color::WHITE.alpha(0.85)));
    if let Some(words) = count_words(viewer.index, viewer.keys.len()) {
        caption = caption.child(text(words).font(caption_font).color(rune::Color::WHITE.alpha(0.55)));
    }
    Some(
        // A real modal, as the web's `<dialog>.showModal()`: focus moves inside (the close button
        // takes it), the background goes inert, and the arrows and Escape reach this panel wherever
        // focus sits inside it. The close button is pinned top-right (`.image-lightbox-close`:
        // `position: fixed; top: 14px; right: 14px;`) so the stage stays centred vertically.
        col().key("image-viewer-scrim").absolute(0.0, 0.0).w(window.0).h(window.1).center().gap(14.0)
            .role("dialog")
            .label(format!("Image #{}", viewer.index + 1))
            .fill(rune::Color::BLACK.alpha(0.78))
            // The web blurs what is behind the lightbox as well (its 6 px `--glass-blur-overlay`),
            // gated off while a run streams or a scroll settles like the composer's glass.
            .backdrop_blur(s.blur_sigma())
            .modal(false, |s: &mut State| close(s))
            .on_press(|s: &mut State| close(s))
            .on_escape(|s: &mut State, _tx| close(s))
            .on_key(|s: &mut State, ev: &rune::KeyEvent, _tx: &mut rune::Tx| viewer_key(s, &ev.key))
            .transition(Transition::opacity())
            .child(stage)
            .child(round_button("Close", icons::X, |s: &mut State| close(s)).autofocus().pin(None, Some(14.0), Some(14.0), None))
            .children((many && phone).then(|| round_button("Previous image", icons::CHEVRON_LEFT, |s: &mut State| step(s, -1)).pin(Some(16.0), None, None, Some(18.0))))
            .children((many && phone).then(|| round_button("Next image", icons::CHEVRON_RIGHT, |s: &mut State| step(s, 1)).pin(None, None, Some(16.0), Some(18.0))))
            .child(caption),
    )
}

/// A 38 px round control on the dim backdrop (`.image-lightbox-close`, `.image-lightbox-nav`).
fn round_button(label: &str, path: crate::icons::Glyph, action: impl Fn(&mut State) + 'static) -> El {
    el()
        .key(format!("image-viewer-{}", label.to_lowercase().replace(' ', "-")))
        .role("button")
        .label(label.to_string())
        .focusable(true)
        .size(38.0, 38.0)
        .radius(19.0)
        .fill(rune::Color::WHITE.alpha(0.10))
        .hover(rune::Color::WHITE.alpha(0.20))
        .center()
        .on_press(action)
        .child(icon("glyph", path, 18.0, rune::Color::WHITE))
}
