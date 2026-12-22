//! An agent-rendered page's frame words and pin targets (`HtmlRenderFrame.tsx`, `PageFrameMenu.tsx`,
//! `shared/html-render.ts`, `page-owner.ts`), pure. The web sizes its sandboxed frame from the page's
//! measured heights; the native client has no live document, so it draws the captured raster inside a
//! frame of that measured height. Pin targets are the chat's own bot first, then its unarchived rooms.

use crate::dashboard::RoomSummary;
use crate::session_groups::BotProfile;

/// The shortest frame a page gets (`HTML_RENDER_MIN_HEIGHT`).
pub const MIN_HEIGHT: f64 = 80.0;
/// The tallest (`HTML_RENDER_MAX_HEIGHT`).
pub const MAX_HEIGHT: f64 = 2000.0;
/// The most title a page may carry (`HTML_RENDER_MAX_TITLE`).
pub const MAX_TITLE: usize = 200;
/// The frame width the heights were measured for the fallback against (`HTML_RENDER_COLUMN_WIDTH`).
pub const COLUMN_WIDTH: f64 = 728.0;
/// How tall the native frame stands while its picture is on the way. The measured height is the page's own, so the
/// picture usually lands without moving anything; past this a wait would be a blank screenful.
pub const EMPTY_FRAME_MAX_HEIGHT: f64 = 720.0;
/// The frame widths the server captures (`htmlRenderPreviewSchema`'s `width`).
pub const CAPTURE_WIDTHS: std::ops::RangeInclusive<f64> = 200.0..=2000.0;

/// A page height clamped to the frame's range (the web's `clampHtmlRenderHeight`, rounded).
pub fn clamp_height(height: f64) -> f64 {
    if !height.is_finite() {
        return MIN_HEIGHT;
    }
    height.round().clamp(MIN_HEIGHT, MAX_HEIGHT)
}

/// The taller of the heights measured at the nearest widths on each side: a breakpoint between two
/// measured widths can make the page as tall as either.
pub fn measured_height(heights: &[[f64; 2]], width: f64) -> f64 {
    let mut sorted: Vec<[f64; 2]> = heights.iter().filter(|[w, h]| *w >= 1.0 && *w <= 10_000.0 && h.is_finite()).copied().collect();
    sorted.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap_or(std::cmp::Ordering::Equal));
    sorted.dedup_by(|a, b| a[0] == b[0]);
    if sorted.is_empty() {
        return MIN_HEIGHT;
    }
    let high = sorted.iter().position(|[w, _]| *w >= width).unwrap_or(sorted.len() - 1);
    let low = if sorted[high][0] == width { high } else { high.saturating_sub(1) };
    clamp_height(sorted[low][1].max(sorted[high][1]))
}

/// The frame height for a page at a frame width: the server's measurement for that width when it has
/// one, else the page's own height, clamped. (The web also honours the live document's reported
/// height; a native client never has one.)
pub fn frame_height(height: f64, heights: Option<&[[f64; 2]]>, width: f64) -> f64 {
    match heights {
        Some(heights) if !heights.is_empty() => measured_height(heights, width),
        _ => clamp_height(height),
    }
}

/// The height of the frame before any capture: the measured height, capped so an unmeasured tall
/// page does not reserve a blank band in the transcript.
pub fn empty_frame_height(height: f64, heights: Option<&[[f64; 2]]>, width: f64) -> f64 {
    frame_height(height, heights, width).min(EMPTY_FRAME_MAX_HEIGHT)
}

/// The width to capture a page at for a frame this wide: whole pixels, within the server's bounds.
pub fn capture_width(frame: f64) -> u32 {
    if !frame.is_finite() { return COLUMN_WIDTH as u32; }
    frame.round().clamp(*CAPTURE_WIDTHS.start(), *CAPTURE_WIDTHS.end()) as u32
}

/// The live page's own address, themed as the web's frame is: its fragment is what the page's bootstrap reads before it
/// paints (`htmlRenderThemeFragment`).
pub fn live_url(base: &str, page_path: &str, appearance: &str, variables: &[(&str, String)]) -> String {
    let variables: serde_json::Map<String, serde_json::Value> = variables.iter().map(|(name, value)| (name.to_string(), value.clone().into())).collect();
    let theme = encode(&serde_json::json!({ "appearance": appearance, "variables": variables }).to_string());
    format!("{}{page_path}#awui-theme={theme}", base.trim_end_matches('/'))
}

/// `encodeURIComponent`, near enough: everything but the unreserved characters as percent bytes.
fn encode(text: &str) -> String {
    text.bytes().map(|byte| if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) { char::from(byte).to_string() } else { format!("%{byte:02X}") }).collect()
}

/// A page's title as the frame shows it: trimmed, bounded, with the web preview's fallback words.
pub fn page_title(title: &str) -> String {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        return "Rendered page".to_string();
    }
    trimmed.chars().take(MAX_TITLE).collect()
}

/// The captured raster's accessible name (`Preview of <title or "rendered page">`).
pub fn preview_alt(title: &str) -> String {
    let trimmed = title.trim();
    format!("Preview of {}", if trimmed.is_empty() { "rendered page" } else { trimmed })
}

/// One place a page can be pinned: the web's `PageOwner` plus the label its menu row shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinTarget {
    /// `"bot"` or `"room"`.
    pub kind: &'static str,
    pub id: String,
    pub label: String,
}

/// Where a bot chat's page may be pinned (`page-owner.ts`'s `roomsForBot` plus the bot itself):
/// the bot first under its own name, then each unarchived room that holds it, under the room's name.
pub fn pin_targets(bot: Option<&BotProfile>, rooms: &[RoomSummary]) -> Vec<PinTarget> {
    let Some(bot) = bot else { return Vec::new() };
    let mut targets = vec![PinTarget { kind: "bot", id: bot.id.clone(), label: bot.name.clone() }];
    for room in rooms.iter().filter(|room| !room.archived && room.bot_ids.iter().any(|id| id == &bot.id)) {
        targets.push(PinTarget { kind: "room", id: room.id.clone(), label: room.name.clone() });
    }
    targets
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dashboard::RoomSummary;

    fn room(id: &str, name: &str, bots: &[&str], archived: bool) -> RoomSummary {
        RoomSummary { id: id.into(), name: name.into(), topic: None, archived, workspace_id: "w".into(), lead_name: None, member_count: 0.0, bot_ids: bots.iter().map(|bot| bot.to_string()).collect(), status: "idle".into(), pending_count: 0.0, last_activity_at: None, extra: Default::default() }
    }

    fn bot(id: &str, name: &str) -> BotProfile {
        BotProfile { id: id.into(), name: name.into(), ..Default::default() }
    }

    #[test]
    fn frame_height_takes_the_taller_neighbour_and_clamps() {
        let heights = [[320.0, 900.0], [728.0, 640.0], [1144.0, 480.0]];
        // Between 320 and 728 the taller side wins; exactly on a width its own height stands.
        assert_eq!(frame_height(100.0, Some(&heights), 500.0), 900.0);
        assert_eq!(frame_height(100.0, Some(&heights), 728.0), 640.0);
        assert_eq!(frame_height(100.0, Some(&heights), 2000.0), 640.0);
        assert_eq!(frame_height(100.0, Some(&heights), 100.0), 900.0);
        // No measurement: the page's own height, clamped to the frame's range.
        assert_eq!(frame_height(10.0, None, 728.0), MIN_HEIGHT);
        assert_eq!(frame_height(99999.0, None, 728.0), MAX_HEIGHT);
        assert_eq!(frame_height(f64::NAN, None, 728.0), MIN_HEIGHT);
        assert_eq!(frame_height(200.4, None, 728.0), 200.0);
    }

    #[test]
    fn the_empty_frame_never_reserves_a_blank_band() {
        assert_eq!(empty_frame_height(1200.0, None, 728.0), EMPTY_FRAME_MAX_HEIGHT);
        assert_eq!(empty_frame_height(180.0, None, 728.0), 180.0);
        assert_eq!(empty_frame_height(10.0, None, 728.0), MIN_HEIGHT);
    }

    #[test]
    fn a_capture_is_whole_pixels_within_the_servers_bounds() {
        assert_eq!([capture_width(727.6), capture_width(90.0), capture_width(9000.0), capture_width(f64::INFINITY)], [728, 200, 2000, 728]);
    }

    #[test]
    fn the_live_address_carries_the_theme_the_pages_bootstrap_reads() {
        let url = live_url("http://127.0.0.1:4783/", "/api/chats/a/html-render/b", "dark", &[("--bg", "#0e1014".to_string())]);
        // `encodeURIComponent` of the same JSON.
        assert_eq!(url, "http://127.0.0.1:4783/api/chats/a/html-render/b#awui-theme=%7B%22appearance%22%3A%22dark%22%2C%22variables%22%3A%7B%22--bg%22%3A%22%230e1014%22%7D%7D");
    }

    #[test]
    fn titles_trim_bound_and_fall_back_to_the_preview_words() {
        assert_eq!(page_title("  Chart "), "Chart");
        assert_eq!(page_title(""), "Rendered page");
        assert_eq!(page_title(&"x".repeat(300)).chars().count(), MAX_TITLE);
        assert_eq!(preview_alt("Chart"), "Preview of Chart");
        assert_eq!(preview_alt(""), "Preview of rendered page");
    }

    #[test]
    fn pin_targets_lead_with_the_bot_then_its_live_rooms() {
        let atlas = bot("atlas", "Atlas");
        let rooms = vec![room("r1", "Launch", &["atlas"], false), room("r2", "Old", &["atlas"], true), room("r3", "Other", &["other"], false)];
        let targets = pin_targets(Some(&atlas), &rooms);
        assert_eq!(targets.iter().map(|target| (target.kind, target.id.as_str(), target.label.as_str())).collect::<Vec<_>>(), [("bot", "atlas", "Atlas"), ("room", "r1", "Launch")]);
        assert!(pin_targets(None, &rooms).is_empty(), "an ordinary chat has nowhere to pin");
    }
}
