//! The web's status stack above the composer, derived from awui-view's evidence models.
//! No terminal render starts a harness; the host supplies an already-read git status and clock.

use awui_view::{cold_resume, job_progress, limit_stop, work_recap};
use crate::{app::App, text::{Cell, span}, theme::Role};

#[derive(Clone, Debug)]
pub struct Card {
    pub title: String,
    pub meta: String,
    pub role: Role,
}

/// The composer/status order is the web deck's, not a separately invented TUI order.
pub fn cards(app: &App, now: f64) -> Vec<Card> {
    let Some(session) = &app.session else { return Vec::new() };
    // The typed items and web turns are already folded on change; rebuilding them per frame parsed the whole record again.
    let Some(folded) = &app.folded else { return Vec::new() };
    let value = &session.value;
    let items = &folded.items;
    let turns = &folded.source;
    let status = folded.source_status;
    let mut cards = Vec::new();
    // StatusStack's job strip precedes queued prompts and their evidence recap.
    if let Some(progress) = job_progress::job_progress(items, app.status().working) {
        let line = job_progress::job_line(&progress);
        cards.push(Card { title: format!("{} {}", crate::icons::WORKING.of(app.icons), line.label), meta: line.meta, role: Role::Accent });
    }
    for (kind, key) in [("Steering", "steering"), ("Follow-up", "followUp"), ("Follow-up", "follow_up")] {
        for text in value.pointer(&format!("/queue/{key}")).and_then(serde_json::Value::as_array).into_iter().flatten().filter_map(serde_json::Value::as_str) {
            cards.push(Card { title: format!("{} {kind}", crate::icons::CHEVRON_RIGHT.of(app.icons)), meta: text.to_owned(), role: if kind == "Steering" { Role::Accent } else { Role::Muted } });
        }
    }
    if let Some(recap) = work_recap::build_composer_recap(turns, value.pointer("/workspace/path").and_then(serde_json::Value::as_str).unwrap_or("")) {
        cards.push(Card { title: format!("{} Work recap", crate::icons::FILES.of(app.icons)), meta: work_recap::recap_counts(&recap.recap), role: Role::Muted });
    }
    let limits = value.get("limits").cloned().and_then(|value| serde_json::from_value(value).ok());
    let harness = value.get("harnessId").and_then(serde_json::Value::as_str).unwrap_or("");
    if !app.status().working && value.get("pending").and_then(serde_json::Value::as_array).is_none_or(|pending| pending.is_empty()) && let Some(stop) = limit_stop::limit_stop(items, status, limits.as_ref(), harness, now, 0.0, 0.0).filter(|stop| !stop.handled_in(items)) {
        let reset = stop.resets_at.map(|at| format!("resets {}", clock(at))).unwrap_or_else(|| "reset time unknown".into());
        cards.push(Card { title: format!("! Usage limit reached · {reset}"), meta: "Continue now".into(), role: Role::Warn });
    }
    if !app.status().working {
        let cold = cold_resume::cold_resume_hint(&cold_resume::ColdResumeInput {
            last_activity_at: cold_resume::last_activity(items), usage: value.get("usage").cloned().and_then(|value| serde_json::from_value(value).ok()),
            context_tokens: value.pointer("/context/tokens").and_then(serde_json::Value::as_f64), supports_compact: value.pointer("/capabilities/supportsCompact").and_then(serde_json::Value::as_bool).unwrap_or(false), off: false, now: Some(now),
        }, now);
        if let Some(hint) = cold { cards.push(Card { title: "Cold resume".into(), meta: format!("{} Compact first", cold_resume::cold_resume_text(&hint)), role: Role::Accent }); }
    }
    cards
}

fn clock(at: f64) -> String {
    // A reset is factual, never an invented timezone. The pure module accepts the host offset when one is configured.
    let seconds = (at / 1000.0).max(0.0) as i64;
    format!("{:02}:{:02} UTC", seconds.rem_euclid(86_400) / 3600, (seconds % 3600) / 60)
}

/// Every card and the git strip reserve three lines, so frontend and mouse geometry agree.
pub fn height_for(cards: &[Card], git: bool, screen_height: u16) -> u16 {
    let rows = cards.len() as u16 + usize::from(git) as u16;
    (rows * 3).min(screen_height.saturating_sub(7).min(15))
}
pub fn height(app: &App) -> u16 { height_for(&cards(app, crate::app::now_ms().max(0) as f64), app.dock_git().is_some(), app.viewport.1 + 13) }

/// Git uses the actual route response, or a fixture supplied through the snapshot boundary.
impl App {
    pub fn dock_git(&self) -> Option<awui_view::git_words::GitStatus> {
        self.git.clone().or_else(|| self.session.as_ref().and_then(|session| session.value.get("git").cloned()).or_else(|| self.overview.checkouts.get(self.workspace_id.as_deref().unwrap_or("")).cloned()).and_then(|value| serde_json::from_value(value.get("status").cloned().unwrap_or(value)).ok()))
    }

    /// Read the git status on a worker, one read in flight; `tick` applies the answer for the shown chat.
    pub fn refresh_git(&mut self) {
        if self.git_rx.is_some() { return; }
        let Some(session) = &self.session else { self.git = None; return };
        let chat_id = session.chat_id.clone();
        let client = self.client.clone();
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let status = client.git_status(&chat_id).ok().and_then(|value| serde_json::from_value(value.get("status").cloned().unwrap_or(value)).ok());
            let _ = sender.send((chat_id, status));
        });
        self.git_rx = Some(receiver);
    }
}

pub fn git_row(git: &awui_view::git_words::GitStatus, icons: crate::icons::Set) -> Vec<Cell> {
    use awui_view::git_words::{branch_words, counts_line, sync_words_of};
    let branch = branch_words(git.branch.as_deref(), git.head.as_deref());
    let sync = sync_words_of(git.upstream.as_deref(), git.ahead, git.behind);
    let operation = awui_view::git_words::operation_label(git.operation.as_deref().unwrap_or("")).map(|word| format!(" · {word}")).unwrap_or_default();
    vec![span(&format!("{} {branch} ✓ {} …{operation} ", crate::icons::BRANCH.of(icons), sync), Role::SurfaceMuted), span(&format!("● {} ›", counts_line(git.files.len(), git.counts)), Role::Ok)]
}

/// A card owns its border: no neighbour's title may overwrite it at narrow widths.
pub fn draw(frame: &mut ratatui::Frame, app: &App, cards: &[Card], area: ratatui::layout::Rect) {
    let mut y = area.y;
    let inner_width = area.width.saturating_sub(4) as usize;
    for card in cards {
        if y + 3 > area.bottom() { break; }
        let block = crate::header::surface(&app.theme, false);
        let inner = block.inner(ratatui::layout::Rect::new(area.x, y, area.width, 3));
        frame.render_widget(block, ratatui::layout::Rect::new(area.x, y, area.width, 3));
        let text = format!("{}   {}", crate::text::clip(&card.title, inner_width.saturating_sub(crate::text::width(&card.meta) + 3)), card.meta);
        frame.render_widget(ratatui::widgets::Paragraph::new(crate::view::line(&app.theme, &[span(&text, card.role)])).style(ratatui::style::Style::default().bg(app.theme.surface.unwrap_or(ratatui::style::Color::Reset))), inner);
        y += 3;
    }
    if y < area.bottom() {
        let git = app.dock_git();
        let Some(git) = git else { return };
        let content = crate::turn_cards::fit(git_row(&git, app.icons), "", inner_width);
        let git_area = ratatui::layout::Rect::new(area.x, y, area.width, area.bottom().saturating_sub(y).min(3));
        if git_area.height == 3 {
            let block = crate::header::surface(&app.theme, false);
            let inner = block.inner(git_area);
            frame.render_widget(block, git_area);
            frame.render_widget(ratatui::widgets::Paragraph::new(crate::view::line(&app.theme, &content)), inner);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn queued_evidence_and_recoveries_keep_the_webs_order() {
        let mut app = crate::app::App::recorded_snapshot(serde_json::json!({
            "status": "idle", "harnessId": "Claude Code", "capabilities": {"supportsCompact": true},
            "context": {"tokens": 250000, "window": 300000, "percent": 83},
            "workspace": {"path": "/repo"},
            "queue": {"followUp": ["next please"], "steering": ["adjust this"]},
            "items": [{"kind":"user","id":"u","text":"go"}, {"kind":"assistant","id":"stop","text":"","thinking":"","streaming":false,"error":"Rate limit exceeded|1796780000000"}]
        }));
        app.session.as_mut().unwrap().value["usage"] = serde_json::json!({"promptCacheExpiresAt": 0});
        let rows = cards(&app, 1_796_788_000_000.0);
        assert!(rows.iter().any(|row| row.title.contains("Usage limit")), "{rows:?}");
        let text = rows.iter().map(|row| format!("{} · {}", row.title, row.meta)).collect::<Vec<_>>().join("\n");
        assert!(text.find("Steering").expect(&text) < text.find("Follow-up").expect(&text), "{text}");
        assert!(text.find("Follow-up").expect(&text) < text.find("Usage limit").expect(&text), "{text}");
        assert!(text.contains("Continue now"));
        assert!(text.contains("Cold resume"));
    }

    #[test]
    fn git_strip_draws_a_real_clean_branch_inside_round_corners() {
        let git: awui_view::git_words::GitStatus = serde_json::from_value(serde_json::json!({"branch":"master","files":[],"counts":{"staged":0,"changed":0,"untracked":0,"conflicts":0}})).unwrap();
        let cells = crate::turn_cards::fit(git_row(&git, crate::icons::Set::Unicode), "", 66);
        let text = cells.iter().map(|cell| cell.text.as_str()).collect::<String>();
        assert!(text.contains("master") && text.contains("● clean ›"), "{text}");
        assert_eq!(crate::text::width(&text), 66);
    }

    #[test]
    fn dock_cards_and_git_have_real_rounded_cells_in_order() {
        use ratatui::{Terminal, backend::TestBackend};
        let mut app = crate::app::App::recorded_snapshot(serde_json::json!({"status":"idle", "workspace":{"path":"/repo"}, "queue":{"steering":["next prompt"]}, "items":[{"kind":"user","id":"u","text":"go","at":1}]}));
        app.git = Some(serde_json::from_value(serde_json::json!({"branch":"master"})).unwrap());
        assert_eq!(height_for(&cards(&app, 0.0), true, 40), 6);
        let mut terminal = Terminal::new(TestBackend::new(80, 13)).unwrap();
        terminal.draw(|frame| {
            crate::view::draw(frame, &mut app);
        }).unwrap();
        assert_eq!(app.session.as_ref().unwrap().value.pointer("/queue/steering").and_then(serde_json::Value::as_array).map(|rows| rows.len()), Some(1));
        assert_eq!(crate::view::areas_for(80, 13, true, false, 6).dock.height, 6);
        let view = terminal.backend().buffer();
        let text = (0..view.area.height).map(|y| (0..view.area.width).map(|x| view.cell((x,y)).unwrap().symbol()).collect::<String>()).collect::<Vec<_>>().join("\n");
        assert!(text.contains("Steering") && text.contains("next prompt"), "{text}");
        assert!(text.contains("next prompt"), "{text}");
        assert!(text.contains("master") && text.contains("clean"), "{text}");
    }
}
