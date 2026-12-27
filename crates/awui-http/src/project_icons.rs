// A project's icon in the sidebar, in three layers, the first that says something wins on the
// badge (`src/server/project-icons.ts`):
//   - the person's pick (a glyph or up to two characters, and a hue), kept here for every device
//     (project-icons.json);
//   - the repository's own logo, a raster file at a few well-known places (never an SVG: one
//     served from this origin could run script), checked by its magic bytes and confined to the
//     project's real folder;
//   - what the folder holds, from one marker file (flake.nix, package.json, Cargo.toml, …) or
//     where it is (the home folder, an agent's own folder), which picks a glyph; the hue stays
//     the sidebar's.
// Detection only stats a handful of names at the folder's top, never walks it, and is cached
// per folder.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use awui_core::workspaces::WorkspaceInfo;
use serde::Serialize;
use serde_json::{Map, Value};

/// How many picks the store keeps; a person has tens of projects, not thousands.
pub const MAX_PICKS: usize = 500;
/// How long a folder's detection is trusted before it is read again (a new flake.nix, a logo added).
const DETECT_TTL_MS: i64 = 5 * 60_000;
/// A logo past this is not a sidebar icon.
pub const MAX_LOGO_BYTES: u64 = 256 * 1024;

/// The glyphs the picker offers; a pick names one of these.
pub const GLYPHS: [&str; 16] = [
    "folder", "nix", "home", "braces", "gear", "python", "box", "globe", "terminal", "book", "bot", "pi", "flask", "palette", "database", "spark",
];

/// Where a repository keeps a small square logo, most specific first. Raster only (see the header).
const LOGO_CANDIDATES: [&str; 16] = [
    "icon.png",
    "logo.png",
    ".github/logo.png",
    ".github/icon.png",
    "assets/icon.png",
    "assets/logo.png",
    "design/icon.png",
    "public/favicon.png",
    "public/icon.png",
    "public/logo.png",
    "public/apple-touch-icon.png",
    "static/favicon.png",
    "src/web/public/icon-192.png",
    "favicon.png",
    "favicon.ico",
    "public/favicon.ico",
];

/// An agent's own folder by its name: Pi's gets its own mark, the rest the robot.
fn agent_folder(name: &str) -> Option<&'static str> {
    match name {
        ".pi" | ".omp" => Some("pi"),
        ".claude" | ".codex" | ".hermes" | ".opencode" | ".dsh" | ".grok" => Some("bot"),
        _ => None,
    }
}

/// Marker files at a folder's top, and the glyph each says, first match wins.
const MARKERS: [(&[&str], &str); 7] = [
    (&["flake.nix", "default.nix", "shell.nix", "devenv.nix"], "nix"),
    (&["Cargo.toml"], "gear"),
    (&["go.mod"], "box"),
    (&["pyproject.toml", "setup.py", "requirements.txt", "uv.lock"], "python"),
    (&["package.json", "deno.json", "bun.lock"], "braces"),
    (&["mkdocs.yml", "book.toml", ".obsidian"], "book"),
    (&["index.html"], "globe"),
];

/// A person's pick for one project.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pick {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glyph: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hue: Option<u8>,
}

impl Pick {
    fn is_empty(&self) -> bool {
        self.glyph.is_none() && self.text.is_none() && self.hue.is_none()
    }

    /// The pick as the request wrote it, cleaned: a known glyph, two characters of text, or a
    /// hue. Anything else in the object is not a pick.
    pub fn clean(raw: &Value) -> Self {
        let mut pick = Pick { glyph: None, text: None, hue: None };
        if let Some(glyph) = raw.get("glyph").and_then(Value::as_str)
            && GLYPHS.contains(&glyph)
        {
            pick.glyph = Some(glyph.to_string());
        } else if let Some(text) = raw.get("text").and_then(Value::as_str) {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                pick.text = Some(trimmed.chars().take(2).collect());
            }
        }
        if let Some(hue) = raw.get("hue").and_then(Value::as_u64)
            && (1..=6).contains(&hue)
        {
            pick.hue = Some(hue as u8);
        }
        pick
    }

    pub fn from_json(raw: &Value) -> Option<Self> {
        let pick = Pick::clean(raw);
        (!pick.is_empty()).then_some(pick)
    }

    fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// A project's icon as the badge draws it: any layer it has, or none.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProjectIcon {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<&'static str>,
    #[serde(skip_serializing_if = "is_false")]
    pub logo: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pick: Option<Pick>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl ProjectIcon {
    fn empty(&self) -> bool {
        self.kind.is_none() && !self.logo && self.pick.is_none()
    }
}

/// The logo file to serve and the type its bytes say.
#[derive(Debug, Clone, PartialEq)]
pub struct LogoFile {
    pub file: PathBuf,
    pub mime: &'static str,
}

#[derive(Clone)]
struct Detected {
    at: i64,
    kind: Option<&'static str>,
    logo: Option<LogoFile>,
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// The raster type of a file's first bytes, or None: the name's extension is not trusted.
pub fn raster_type(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(&[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]) {
        return Some("image/png");
    }
    if head.starts_with(&[0xff, 0xd8, 0xff]) {
        return Some("image/jpeg");
    }
    if head.starts_with(&[0x00, 0x00, 0x01, 0x00]) {
        return Some("image/x-icon");
    }
    // WebP: "RIFF", a size, "WEBP".
    if head.len() >= 12 && &head[0..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    None
}

/// The project's logo, when one of the candidates is a small raster file that really lives
/// inside the project.
pub fn find_logo(root: &str) -> Option<LogoFile> {
    let root_path = awui_core::platform::real_path(root).ok()?;
    for rel in LOGO_CANDIDATES {
        let file = root_path.join(rel);
        let Ok(real) = awui_core::platform::real_path(&file) else { continue };
        // A symlink out of the project is not the project's logo.
        if !real.starts_with(&root_path) {
            continue;
        }
        let Ok(stat) = std::fs::metadata(&real) else { continue };
        if !stat.is_file() || stat.len() == 0 || stat.len() > MAX_LOGO_BYTES {
            continue;
        }
        let Ok(bytes) = std::fs::read(&real) else { continue };
        if let Some(mime) = raster_type(&bytes[..bytes.len().min(12)]) {
            return Some(LogoFile { file: real, mime });
        }
    }
    None
}

/// What a folder holds, as a glyph: its place (home, an agent's folder) first, then its first
/// marker file.
pub fn detect_kind(root: &str, home: &Path) -> Option<&'static str> {
    let path = Path::new(root);
    if !home.as_os_str().is_empty() && path == home {
        return Some("home");
    }
    if let Some(name) = path.file_name().and_then(|name| name.to_str())
        && let Some(glyph) = agent_folder(name)
    {
        return Some(glyph);
    }
    for (names, glyph) in MARKERS {
        if names.iter().any(|name| path.join(name).exists()) {
            return Some(glyph);
        }
    }
    None
}

/// The picks, the detection cache, and the file they are kept in.
pub struct ProjectIcons {
    file: Option<PathBuf>,
    home: PathBuf,
    picks: Mutex<HashMap<String, Pick>>,
    detected: Mutex<HashMap<String, Detected>>,
}

impl ProjectIcons {
    pub fn in_memory(home: &Path) -> Self {
        Self { file: None, home: home.to_path_buf(), picks: Mutex::new(HashMap::new()), detected: Mutex::new(HashMap::new()) }
    }

    pub fn open(state_dir: &Path, home: &Path) -> Self {
        let file = state_dir.join("project-icons.json");
        let store = Self { file: Some(file.clone()), home: home.to_path_buf(), picks: Mutex::new(HashMap::new()), detected: Mutex::new(HashMap::new()) };
        if let Ok(text) = std::fs::read_to_string(&file)
            && let Ok(Value::Object(raw)) = serde_json::from_str::<Value>(&text)
            && let Some(Value::Object(picks)) = raw.get("picks")
            && let Ok(mut held) = store.picks.lock()
        {
            for (id, value) in picks.iter().take(MAX_PICKS) {
                if let Some(pick) = Pick::from_json(value) {
                    held.insert(id.chars().take(64).collect(), pick);
                }
            }
        }
        store
    }

    fn detect(&self, root: &str, now: i64) -> Detected {
        if let Ok(cache) = self.detected.lock()
            && let Some(cached) = cache.get(root)
            && now - cached.at < DETECT_TTL_MS
        {
            return cached.clone();
        }
        let entry = Detected { at: now, kind: detect_kind(root, &self.home), logo: find_logo(root) };
        if let Ok(mut cache) = self.detected.lock() {
            cache.insert(root.to_string(), entry.clone());
        }
        entry
    }

    /// A project's icon: the pick, the logo, the kind; None when it has none of them (the badge
    /// draws its letter).
    pub fn icon_of(&self, ws: &WorkspaceInfo) -> Option<ProjectIcon> {
        let now = now_ms();
        let detected = self.detect(&ws.path, now);
        let pick = self.picks.lock().ok().and_then(|picks| picks.get(&ws.id).cloned());
        let icon = ProjectIcon { kind: detected.kind, logo: detected.logo.is_some(), pick };
        (!icon.empty()).then_some(icon)
    }

    /// The logo file to serve, re-checked through detection (the cache), or None.
    pub fn logo_of(&self, root: &str) -> Option<LogoFile> {
        self.detect(root, now_ms()).logo
    }

    /// Set (or with None, clear) a project's pick: the clean pick it stored.
    pub fn set_pick(&self, id: &str, pick: Option<Pick>) -> Option<Pick> {
        let clean = pick.filter(|pick| !pick.is_empty());
        if let Ok(mut held) = self.picks.lock() {
            held.remove(id);
            if let Some(pick) = &clean {
                // The oldest pick makes room past the cap; a map has no order, so the one with
                // the smallest id stands in for it — a random pick for a random project, which
                // is all the bound needs.
                if held.len() >= MAX_PICKS
                    && let Some(oldest) = held.keys().min().cloned()
                {
                    held.remove(&oldest);
                }
                held.insert(id.to_string(), pick.clone());
            }
        }
        self.persist();
        clean
    }

    fn persist(&self) {
        let Some(file) = &self.file else { return };
        let Ok(held) = self.picks.lock() else { return };
        let mut picks = Map::new();
        for (id, pick) in held.iter() {
            picks.insert(id.clone(), pick.to_json());
        }
        let text = serde_json::to_string(&serde_json::json!({ "picks": Value::Object(picks) })).unwrap_or_default();
        let tmp = file.with_extension("json.tmp");
        if std::fs::write(&tmp, text.as_bytes()).is_ok() {
            let _ = std::fs::rename(&tmp, file);
        }
    }
}
