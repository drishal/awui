//! OSC 8 targets as cell metadata, not escape bytes in untrusted assistant text.
//! Supported terminals get links only at the trusted terminal flush boundary.
//! Others see readable labels plus destinations exactly as ordinary terminal text.
use crate::text::Cell;
use crate::theme::Role;
use ratatui::buffer::{Buffer, CellDiffOption};
use ratatui::style::Modifier;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkSetting { Auto, On, Off }
impl LinkSetting {
    pub fn from_environment(env: &impl Fn(&str) -> Option<String>) -> Self {
        match env("AWUI_TUI_LINKS").as_deref().map(str::trim).map(str::to_ascii_lowercase).as_deref() {
            Some("on" | "true" | "yes" | "1") => Self::On,
            Some("off" | "false" | "no" | "0") => Self::Off,
            _ if supports_osc8(env) => Self::Auto,
            _ => Self::Off,
        }
    }
    pub fn enabled(self) -> bool { !matches!(self, Self::Off) }
}

/// Known OSC 8 implementations. A mu x may strip links unless explicitly
/// configured, so terminal names alone never opt a multiplexed session in.
pub fn supports_osc8(env: &impl Fn(&str) -> Option<String>) -> bool {
    if env("TMUX").is_some_and(|value| !value.is_empty()) { return false; }
    let program = env("TERM_PROGRAM").unwrap_or_default().to_ascii_lowercase();
    matches!(program.as_str(), "iterm.app" | "wezterm" | "ghostty" | "vscode" | "hyper" | "kitty" | "tabby" | "rio")
        || env("WT_SESSION").is_some_and(|value| !value.is_empty())
        || env("KITTY_WINDOW_ID").is_some_and(|value| !value.is_empty())
        || env("GHOSTTY_RESOURCES_DIR").is_some_and(|value| !value.is_empty())
        || env("WEZTERM_EXECUTABLE").is_some_and(|value| !value.is_empty())
        || env("VTE_VERSION").and_then(|value| value.parse::<u32>().ok()).is_some_and(|version| version >= 5000)
        || matches!(env("TERM").unwrap_or_default().to_ascii_lowercase().as_str(), "xterm-kitty" | "xterm-ghostty")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hot { pub y: u16, pub left: u16, pub right: u16, pub target: String }

fn safe_target(target: &str) -> bool {
    matches!(Uri::parse(target), Some(Uri::Web | Uri::Mail | Uri::File))
}
// Keep every URI ASCII so controls introduced by a harness cannot escape OSC 8.
#[derive(PartialEq, Eq)]
enum Uri { Web, Mail, File }
impl Uri {
    fn parse(target: &str) -> Option<Self> {
        let kind = if target.starts_with("http://") || target.starts_with("https://") { Self::Web }
            else if target.starts_with("mailto:") { Self::Mail }
            else if target.starts_with("file://") { Self::File } else { return None };
        (target.chars().all(|c| c.is_ascii() && !c.is_ascii_control() && c != '\u{7f}' && c != ' ')).then_some(kind)
    }
}

fn escape(target: &str) -> String { format!("\x1b]8;;{target}\x1b\\") }
pub const END: &str = "\x1b]8;;\x1b\\";

/// Wrap each drawn cell of a link in its own escape, so any part of a row can be repainted alone and
/// the cursor stays where the frame put it. A cell something else was drawn over has lost its underline.
pub fn mark(buffer: &mut Buffer, links: &[Hot]) {
    for hot in links.iter().filter(|link| safe_target(&link.target)) {
        let open = escape(&hot.target);
        for x in hot.left..hot.right.min(buffer.area.right()) {
            let Some(cell) = buffer.cell_mut((x, hot.y)).filter(|cell| cell.modifier.contains(Modifier::UNDERLINED)) else { continue };
            let Some(width) = std::num::NonZeroU16::new(crate::text::width(cell.symbol()) as u16) else { continue };
            let symbol = format!("{open}{}{END}", cell.symbol());
            cell.set_symbol(&symbol).set_diff_option(CellDiffOption::ForcedWidth(width));
        }
    }
}

pub fn mark_urls(cells: Vec<Cell>) -> Vec<Cell> {
    let mut out = Vec::new();
    for cell in cells {
        if cell.link.is_some() || matches!(cell.role, Role::InlineCode | Role::CodeComment | Role::CodeString | Role::CodeNumber | Role::CodeKeyword | Role::CodeType) { out.push(cell); continue; }
        // A single span cannot cross explicit link labels; the pure parser keeps
        // each URL exact, including its punctuation exclusions.
        let mut at = 0;
        while let Some(start) = next_url(&cell.text[at..]).map(|index| at + index) {
            let Some(len) = url_length(&cell.text[start..]) else { at = start + 4; continue };
            let end = start + len;
            if start > at { out.push(Cell { text: cell.text[at..start].into(), link: None, ..cell.clone() }); }
            out.push(Cell { text: cell.text[start..end].into(), link: Some(cell.text[start..end].into()), ..cell.clone() });
            at = end;
        }
        if at < cell.text.len() { out.push(Cell { text: cell.text[at..].into(), link: None, ..cell }); }
    }
    out
}
fn next_url(text: &str) -> Option<usize> { text.match_indices(['h', 'H']).map(|(at, _)| at).find(|at| text[*at..].starts_with("http://") || text[*at..].starts_with("https://")) }
fn url_length(text: &str) -> Option<usize> {
    let mut end = text.find(|c: char| c.is_whitespace() || matches!(c, '<' | '"' | '\'' | '[' | ']' | '{' | '}')).unwrap_or(text.len());
    while end > 0 && matches!(text.as_bytes()[end - 1], b'.' | b',' | b';' | b':' | b'!' | b'?') { end -= 1; }
    if end > 0 && text[..end].ends_with(')') && text[..end].chars().filter(|c| *c == '(').count() < text[..end].chars().filter(|c| *c == ')').count() { end -= 1; }
    (end >= 8 && safe_target(&text[..end])).then_some(end)
}

/// A project-shaped path can become a URI. A generic file name is unlinked so
/// ordinary words never become an unreliable terminal file opener.
pub fn file_target(target: &str) -> Option<String> {
    if target.contains("://") && !target.starts_with("file://") { return None; }
    let target = target.split('#').next().unwrap_or(target);
    let path = target.strip_prefix("file://").unwrap_or(target);
    if path.is_empty() || path.chars().any(|c| matches!(c, ' ' | '\t' | '\n' | '*' | '?' | '"' | '<' | '>' | '|')) { return None; }
    let rooted = path.starts_with('/') || path.starts_with("./") || path.starts_with("../") || path.starts_with("~/");
    let project = path.starts_with("src/") || path.starts_with("crates/") || path.starts_with("tests/") || path.starts_with("docs/") || path.starts_with("extensions/") || path.starts_with("scripts/");
    if !rooted && !project { return None; }
    let (_, extension) = path.rsplit('/').next()?.rsplit_once('.')?;
    if extension.is_empty() || !extension.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')) { return None; }
    let mut encoded = String::from("file://");
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'.' | b'-' | b'_' | b'~') { encoded.push(char::from(byte)); }
        else { encoded.push_str(&format!("%{byte:02X}")); }
    }
    Some(encoded)
}

/// The opener for a path a call names, or nothing when it is not one a terminal can open.
pub fn path_target(target: &str) -> Option<String> { file_target(target).filter(|target| safe_target(target)) }

pub fn mark_path(cells: &mut [Cell], target: &str) {
    let Some(path) = path_target(target) else { return };
    for cell in cells { if cell.text.contains(target) { cell.link = Some(path.clone()); } }
}
pub fn mark_markdown(cells: &mut [Cell], destination: &str) {
    let target = if let Some(path) = file_target(destination) { path } else { destination.to_string() };
    if !safe_target(&target) { return; }
    for cell in cells { if !cell.text.trim().is_empty() { cell.link = Some(target.clone()); } }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::span;
    fn env(entries: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let entries = entries.iter().map(|(key, val)| (key.to_string(), val.to_string())).collect::<Vec<_>>();
        move |name| entries.iter().find(|(key, _)| key == name).map(|(_, value)| value.clone())
    }
    #[test]
    fn detects_supported_terminals_and_explicit_defaults() {
        assert!(!supports_osc8(&env(&[("TERM", "xterm-256color")])));
        assert!(supports_osc8(&env(&[("TERM_PROGRAM", "iTerm.app")])));
        assert!(supports_osc8(&env(&[("WT_SESSION", "x")])));
        assert!(supports_osc8(&env(&[("VTE_VERSION", "5000")])));
        assert!(supports_osc8(&env(&[("TERM", "xterm-kitty")])));
        assert!(supports_osc8(&env(&[("TERM_PROGRAM", "ghostty")])));
        assert!(!supports_osc8(&env(&[("TERM_PROGRAM", "ghostty"), ("TMUX", "1")])));
        assert!(!supports_osc8(&env(&[("VTE_VERSION", "4600")])));
        assert!(LinkSetting::from_environment(&env(&[("TERM_PROGRAM", "ghostty")])).enabled());
        assert!(LinkSetting::from_environment(&env(&[("AWUI_TUI_LINKS", "on")])).enabled());
        assert!(!LinkSetting::from_environment(&env(&[("TERM_PROGRAM", "ghostty"), ("AWUI_TUI_LINKS", "off")])).enabled());
    }
    #[test]
    fn only_the_url_and_file_path_are_marked() {
        let cells = mark_urls(vec![span("See https://example.test/a, and http://example.test.", Role::Text)]);
        assert_eq!(cells.iter().map(|cell| cell.text.as_str()).collect::<String>(), "See https://example.test/a, and http://example.test.");
        assert_eq!(cells.iter().filter_map(|cell| cell.link.as_deref()).collect::<Vec<_>>(), ["https://example.test/a", "http://example.test"]);
        let mut path = vec![span("src/lib.rs", Role::Text)];
        mark_path(&mut path, "src/lib.rs");
        assert_eq!(path[0].link.as_deref(), Some("file://src/lib.rs"));
        assert_eq!(file_target("cargo test"), None);
        assert_eq!(file_target("README.md"), None);
    }
    #[test]
    fn a_link_is_part_of_its_own_cells_and_never_moves_the_cursor() {
        use ratatui::{Terminal, TerminalOptions, Viewport, backend::CrosstermBackend, layout::Rect, style::Style, widgets::Paragraph};
        let mut written = Vec::new();
        {
            let mut terminal = Terminal::with_options(CrosstermBackend::new(&mut written), TerminalOptions { viewport: Viewport::Fixed(Rect::new(0, 0, 20, 2)) }).unwrap();
            for words in ["ab c", "ab d"] {
                terminal.draw(|frame| {
                    frame.render_widget(Paragraph::new(ratatui::text::Line::from(vec![ratatui::text::Span::styled("ab", Style::default().add_modifier(Modifier::UNDERLINED)), words[2..].into()])), frame.area());
                    mark(frame.buffer_mut(), &[Hot { y: 0, left: 0, right: 4, target: "https://example.test".into() }]);
                    frame.set_cursor_position((3, 1));
                }).unwrap();
            }
        }
        let text = String::from_utf8(written).unwrap();
        for letter in ["a", "b"] { assert_eq!(text.matches(&format!("\x1b]8;;https://example.test\x1b\\{letter}\x1b]8;;\x1b\\")).count(), 1, "once, and not again while it stays: {text:?}"); }
        assert_eq!(text.matches("]8;;https").count(), 2, "only the underlined cells: {text:?}");
        assert!(text.ends_with("\x1b[2;4H"), "the cursor is the last thing placed: {text:?}");
    }
}
