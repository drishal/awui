//! A room header's own actions (`RoomHeader.tsx`): the subtitle's facts (status,
//! bots, tokens and spend), Copy room link and Export as Markdown. The export
//! downloads through the platform save dialog like the theme export, never a
//! browser anchor a native window cannot honour.

use crate::State;
use crate::team_ui::RoomReply;

/// The subtitle's facts after the room's name (`RoomHeadSub`): status word, bot
/// count, and the token spend with its cost tail.
pub fn head_sub(s: &State) -> (String, String, bool) {
    let Some(room) = s.room_ui.state.as_ref() else { return ("Idle".into(), "0 bots".into(), false) };
    let active = room.active_turn.as_ref().filter(|turn| awui_view::room_state::is_live_turn(Some(turn)));
    let status = match active {
        Some(turn) => match turn["state"].as_str().unwrap_or("") {
            "queued" => "Queued".to_string(),
            "running" => "Working".into(),
            "waiting_for_user" => "Waiting for you".into(),
            "stopping" => "Stopping".into(),
            "stopped" => "Stopped".into(),
            "done" => "Done".into(),
            "failed" => "Failed".into(),
            "interrupted" => "Interrupted by a restart".into(),
            other => other.to_string(),
        },
        None if !room.queued.is_empty() => format!("{} queued", room.queued.len()),
        None => "Idle".into(),
    };
    let bots = room.room["members"].as_array().map_or(0, Vec::len);
    let totals: awui_view::usage::UsageTotals = serde_json::from_value(room.usage.clone()).unwrap_or_default();
    let tokens = awui_view::usage::short_tokens(awui_view::usage::tokens_of(&totals));
    let cost = if let Some(value) = room.usage["cost"].as_f64() {
        format!(" · {}", awui_view::usage::dollars(value, true))
    } else if totals.unpriced > 0.0 {
        " · cost unavailable".into()
    } else {
        String::new()
    };
    (status, format!("{} {} · {tokens} tokens{cost}", bots, if bots == 1 { "bot" } else { "bots" }), room.room["archived"].as_bool().unwrap_or(false))
}

/// The link that opens this room again (`App.tsx`'s copy-link): the server origin
/// plus the room's hash key, on the shared pending-copy path.
pub fn copy_room_link(s: &mut State) {
    let Some(base) = s.base.clone() else { return };
    let room_id = s.room_id();
    s.pending_copy = Some(format!("{}/#room={}", base.trim_end_matches('/'), crate::palette_ui::encode_component(&room_id)));
    s.copy_label = Some("Copied room link".into());
}

/// Download the room as Markdown: fetch the export route, then save it through
/// the platform dialog. The file name is the server's (`<slug>-<date>.md`).
pub fn export_room(s: &mut State) {
    let Some(base) = s.base.clone() else { s.room_ui.error = Some("This fixture has no server to export from.".into()); return };
    if s.room_ui.busy == Some("export") { return; }
    s.room_ui.busy = Some("export");
    let seq = s.room_seq;
    let room_id = s.room_id();
    let name = s.room_ui.state.as_ref().map_or_else(|| "room".into(), |room| room.room["name"].as_str().unwrap_or("room").to_string());
    let (tx, rx) = std::sync::mpsc::channel();
    s.room_rx = Some(rx);
    std::thread::spawn(move || {
        let file_name = export_file_name(&name, crate::wall_ms());
        let value = awui_client::Client::new(&base).and_then(|client| client.room_export(&room_id)).map(|text| (file_name, text)).map_err(|error| error.to_string());
        let _ = tx.send(RoomReply::Exported { seq, value });
    });
}

/// The server's export file name (`app.ts`'s `/export`): the room name slugged
/// to 40 characters of lowercase letters, digits and dashes, plus the date.
pub fn export_file_name(name: &str, now_ms: f64) -> String {
    let mut slug = String::new();
    let mut dashed = false;
    for ch in name.to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch);
            dashed = false;
        } else if !slug.is_empty() && !dashed {
            slug.push('-');
            dashed = true;
        }
    }
    let slug = slug.trim_end_matches('-');
    // The server trims before slicing, so a dash at the cut stays (app.ts).
    let slug: String = slug.chars().take(40).collect();
    format!("{}-{}.md", if slug.is_empty() { "room" } else { &slug }, iso_day(now_ms))
}

/// A "YYYY-MM-DD" day for an epoch-ms time (UTC), Hinnant's civil-from-days.
fn iso_day(ms: f64) -> String {
    let days = (ms / 86_400_000.0).floor() as i64 + 719_468;
    let era = if days >= 0 { days } else { days - 146_096 } / 146_097;
    let doe = days - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    format!("{year:04}-{month:02}-{day:02}")
}

/// Consume a finished export: open the save dialog for its Markdown.
pub fn poll(s: &mut State, tx: &mut rune::Tx) -> bool {
    let Some((file_name, text)) = s.room_ui.export_wanted.take() else { return false };
    let mut options = rune::file_dialog::FileDialogOptions::default();
    options.title = "Export room as Markdown".into();
    options.file_name = Some(file_name);
    options.filters.push(("Markdown".into(), vec!["md".into()]));
    tx.pick_save_file(options, move |s: &mut State, answer, _tx| match answer {
        Ok(Some(handle)) => {
            if let Err(error) = handle.write_bytes(text.as_bytes()) {
                s.room_ui.error = Some(format!("Could not write {}: {error}", handle.name()));
            }
        }
        Ok(None) => {}
        Err(error) => s.room_ui.error = Some(format!("Could not open the save dialog: {error}")),
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_names_slug_like_the_server() {
        assert_eq!(export_file_name("Release room", 1_799_900_000_000.0), "release-room-2027-01-14.md");
        assert_eq!(export_file_name("!!!", 0.0), "room-1970-01-01.md");
        assert_eq!(export_file_name(&"a ".repeat(30), 0.0).len(), 40 + 1 + 10 + 3);
    }

    #[test]
    fn subtitle_counts_tokens_and_cost_like_the_web() {
        let mut s = State::new();
        crate::room_ui::open(&mut s, "release");
        let (status, facts, archived) = head_sub(&s);
        assert_eq!(status, "Idle");
        assert_eq!(facts, "2 bots · 10k tokens · $0.04");
        assert!(!archived);
    }
}
