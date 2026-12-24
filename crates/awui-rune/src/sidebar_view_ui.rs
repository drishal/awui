//! One sidebar session row, shared by the unified inbox, Recent, and Projects. Menus are siblings
//! to the real button, not nested controls. This keeps pointer targets unambiguous and lets Shift+F10
//! reach the same menu from the row's roving focus group.
use rune::{Color, El, SurfaceFit, col, el, row, text};
use crate::{State, theme};
use crate::theme::srgb_mix;
use crate::unified_sidebar;

use crate::feed::{Row, RowState};
use crate::ui::{icon, icons};

pub fn row_height(s: &State) -> f32 { crate::appearance_ui::sidebar_row_height(s) }
const HEAD_H: f32 = 32.0;

/// A project's badge as the server's icon folds it (`project_icon_ui.rs`): pick, logo, kind, or letter.
pub(crate) fn project_badge(s: &State, workspace_id: &str, name: &str, size: f32, radius: f32, font: rune::TextStyle) -> El {
    crate::project_icon_ui::badge_el(s, Some(workspace_id), name, size, radius, font)
}

/// The project badge at another size: a session row's second line draws it at 12 (radius 3), under the avatar's own mark.
pub(crate) fn badge_sized(t: &crate::theme::Theme, name: &str, size: f32, radius: f32, font: rune::TextStyle) -> El {
    let palette = [t.accent, t.ok, t.orange, t.info, t.thinking, t.danger, t.warn];
    let hash = name.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
    let hue = palette[(hash as usize) % palette.len()];
    let letter = name.chars().next().map(|c| c.to_ascii_uppercase().to_string()).unwrap_or_default();
    el().key("badge").size(size, size).radius(radius).center().fill(hue.alpha(0.22)).child(text(letter).font(font).color(hue))
}

/// A harness's hue: the accent token the server gave it (`HarnessStatus.accent`, by its place in the configured list), as this
/// theme has it. The web's `--rare` and `--brown` have no Rune token, so they borrow the nearest hue the theme does have.
pub(crate) fn harness_hue(s: &State, id: &str) -> Color {
    crate::harness_mark::accent(&s.theme, s.harnesses.iter().find(|h| h.id == id).map(|h| h.accent.as_str()).unwrap_or(""))
}

/// The 28px avatar tile spanning both lines: the harness's mark on a 16% wash of its hue, the run as a pulsing ring in that hue,
/// a question as a still amber ring and wash. Selecting swaps the whole tile's content for the checkbox so no text moves.
fn avatar(s: &State, r: &Row, index: usize) -> El {
    let t = &s.theme;
    let quiet = r.state == RowState::Done || r.detail.as_ref().is_some_and(|session| session.snoozed_until.is_some_and(|at| at as f64 > crate::wall_ms()));
    let hue = harness_hue(s, &r.harness_id);
    let ink = srgb_mix(hue, t.text, 0.18);
    let mut tile = el().key("avatar").size(28.0, 28.0).radius(8.0).center().fill(if r.state == RowState::Asking { t.warn.alpha(0.18) } else { hue.alpha(0.16) }).motion(theme::SPRING).opacity(if quiet { 0.6 } else { 1.0 });
    if s.nav.selecting {
        return tile.child(selection_checkbox(s, index));
    }
    tile = match crate::harness_mark::mark(&r.harness_id) {
        Some(pixels) => tile.child(el().key("mark").size(16.0, 16.0).pixels_fit(&pixels, SurfaceFit::Fit).pixels_tint(ink)),
        None => {
            let letter = crate::inbox::harness_name(&r.harness_id).chars().next().map(|c| c.to_ascii_uppercase().to_string()).unwrap_or_default();
            tile.child(text(letter).font(theme::row_title()).color(ink))
        }
    };
    match r.state {
        RowState::Working => tile.child(el().key("ring").absolute(0.0, 0.0).size(28.0, 28.0).radius(8.0).border(1.5, ink).looping(crate::pulse())),
        RowState::Asking => tile.child(el().key("ring").absolute(0.0, 0.0).size(28.0, 28.0).radius(8.0).border(1.5, t.warn)),
        _ => tile,
    }
}

/// The computer a row names in its age slot (owner decision 5): the linked computer a remote session lives on, or, once any
/// computer is linked, this one's own name, so every row reads alike. `None` while nothing is linked.
fn host_of(s: &State, r: &Row) -> Option<(String, bool)> {
    if let Some(info) = &r.computer {
        return Some((info.name.clone(), awui_view::computers::info_online(info)));
    }
    let data = s.computers.data.as_ref();
    let linked = data.is_some_and(|d| !d.computers.is_empty()) || s.rows.iter().any(|row| row.computer.is_some());
    linked.then(|| (data.map(|d| d.this_computer.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| "This computer".into()), true))
}

/// The second line's end: the age, elapsed run time, or the same one state word the web puts here.
/// Once a computer is linked its name leads the slot; offline replaces the age but not attention words.
fn status(s: &State, r: &Row) -> (String, El) {
    let t = &s.theme;
    let hue = harness_hue(s, &r.harness_id);
    let now = crate::wall_ms();
    if let Some(wake) = r.detail.as_ref().and_then(|session| session.snoozed_until).filter(|at| *at as f64 > now) {
        let words = awui_view::session_groups::wake_label(wake as f64, now, crate::local_offset_ms());
        let end = row().key("status-end").gap(6.0).center_y()
            .child(icon("wake-clock", icons::CLOCK, 11.0, t.muted))
            .child(text(words.clone()).key("end").font(theme::meta()).color(t.muted));
        return (format!("snoozed until {words}"), end);
    }
    let detail = r.detail.as_ref();
    let working = detail.map(|session| awui_view::session_groups::is_working(session.status.as_ref())).unwrap_or(r.state == RowState::Working);
    let model = detail.map(|session| awui_view::session_state::row_state(session, &awui_view::session_state::RowStateOptions { working, show_harness:true, now:Some(now as i64), ..Default::default() }));
    let word = model.as_ref().and_then(|model| model.word.as_ref()).map(|word| word.text.clone()).or_else(|| match r.state { RowState::Working if working => Some("Working".into()), RowState::Asking => Some("Needs you".into()), _ => None });
    let elapsed = detail.and_then(|session| awui_view::session_state::run_elapsed(session, now));
    let quiet = word.is_none();
    let text_age = if working && elapsed.is_some() { elapsed.unwrap_or_else(|| r.time.clone()) } else { r.time.clone() };
    let (word_style, word_color) = match model.as_ref().and_then(|model| model.word.as_ref()).map(|word| word.tone.as_str()) {
        Some("ok") => (theme::meta_strong(), srgb_mix(t.ok, t.text, 0.15)),
        Some("warn") => (theme::meta_strong(), srgb_mix(t.warn, t.text, 0.15)),
        _ => (theme::meta_strong(), srgb_mix(hue, t.text, 0.18)),
    };
    let end = if let Some(word) = word.clone() { text(word).key("end").font(word_style).color(word_color) }
        else { text(text_age.clone()).key("end").font(if working { theme::meta_strong() } else { theme::meta() }).color(if working { t.text_2 } else { t.muted }) };
    let label = word.unwrap_or_else(|| if working { "working" } else { "idle" }.into());
    let empty_age = quiet && text_age.is_empty();
    let lifecycle = model.as_ref().and_then(|model| model.glyph.as_ref());
    let end = row().key("status-end").gap(6.0).center_y().child(if let Some(glyph) = lifecycle {
        let diamond = glyph.kind != "parked";
        el().key("lifecycle-mark").size(6.0, 6.0).radius(if diamond { 1.0 } else { 3.0 }).rotate(if diamond { std::f32::consts::FRAC_PI_4 } else { 0.0 }).fill(if glyph.kind == "handover" { rune::Color::TRANSPARENT } else { t.muted }).border(if glyph.kind == "handover" { 1.0 } else { 0.0 }, t.muted).label(glyph.label.clone()).role("img")
    } else { el() }).child(end);
    let Some((host, online)) = host_of(s, r) else { return (label, end) };
    let host_text = |words: String| text(words).key("end-host").font(theme::meta()).color(t.muted).truncate().min_w(0.0);
    let mut slot = row().key("end-slot").gap(4.0).center_y().min_w(0.0).max_w(160.0);
    if !online {
        let words = awui_view::computers::age_slot(&host, "", false);
        slot = slot.child(el().key("offline-dot").size(6.0, 6.0).radius(3.0).border(1.0, t.muted)).child(host_text(words.clone()));
        if !quiet { slot = slot.child(text("·").font(theme::meta()).color(t.faint())).child(end); }
        return (format!("{label}, {words}"), slot);
    }
    slot = slot.child(host_text(host.clone()));
    if !empty_age { slot = slot.child(text("·").font(theme::meta()).color(t.faint())).child(end); }
    (format!("{label}, on {host}"), slot)
}

fn selection_checkbox(s: &State, index: usize) -> El {
    if !s.nav.selecting { return el() };
    let Some(row) = s.rows.get(index) else { return el() };
    let checked = s.nav.selection.contains(&row.id);
    let mark: El = if checked { icon("selection-check", icons::CHECK, 12.0, s.theme.accent) } else { el() };
    el().key(format!("selection-{index}")).size(16.0, 16.0).radius(5.0).fill(s.theme.surface).border(1.0, s.theme.accent).center().child(mark)
}

pub(crate) const SESSION_ROW_INSET: f32 = 10.0;

pub fn session_row(s: &State, position: usize, index: usize) -> El { session_row_after(s, position, index, false) }

/// The compact line's end, the web's quiet `rowState`: a run is its ring and how long it has gone, a finished agent a small
/// green dot, and only Needs you, Review and Blocked stay words. A row with no detail keeps its age.
/// `hide`: the row owns its ⋯, which sits over the words (the web's age fading under it); a state mark stays.
fn compact_end(s: &State, r: &Row, hide: bool) -> El {
    let t = &s.theme;
    let now = crate::wall_ms();
    let Some(session) = r.detail.as_ref() else { return text(r.time.clone()).key("end").font(theme::meta()).color(t.muted) };
    if let Some(wake) = session.snoozed_until.filter(|at| *at as f64 > now) {
        return row().key("status-end").gap(6.0).center_y()
            .child(icon("wake-clock", icons::CLOCK, 11.0, t.muted))
            .child(text(awui_view::session_groups::wake_label(wake as f64, now, crate::local_offset_ms())).key("end").font(theme::meta()).color(t.muted));
    }
    let working = awui_view::session_groups::is_working(session.status.as_ref());
    let model = awui_view::session_state::row_state(session, &awui_view::session_state::RowStateOptions { working, now: Some(now as i64), quiet: true, ..Default::default() });
    let ink = srgb_mix(harness_hue(s, &r.harness_id), t.text, 0.18);
    let mut end = row().key("status-end").gap(6.0).center_y();
    end = match model.meta_mark {
        Some(awui_view::session_state::RowMetaMark::Working) => { let ring = el().key("run-ring").size(10.0, 10.0).radius(5.0).border(1.5, ink).role("img").label("Working"); end.child(if s.reduced { ring } else { ring.looping(crate::pulse()) }) }
        Some(awui_view::session_state::RowMetaMark::Needs) => end.child(el().key("asking-dot").size(7.0, 7.0).radius(3.5).fill(t.warn).role("img").label("Needs you")),
        None => end,
    };
    if let Some(glyph) = &model.glyph {
        let diamond = glyph.kind != "parked";
        end = end.child(el().key("lifecycle-mark").size(6.0, 6.0).radius(if diamond { 1.0 } else { 3.0 }).rotate(if diamond { std::f32::consts::FRAC_PI_4 } else { 0.0 }).fill(if glyph.kind == "handover" { rune::Color::TRANSPARENT } else { t.muted }).border(if glyph.kind == "handover" { 1.0 } else { 0.0 }, t.muted).label(glyph.label.clone()).role("img"));
    }
    // The web's `--row-ok`: the ok hue a step toward the text, so the dot reads on either ground.
    if model.done { end = end.child(el().key("done-dot").size(6.0, 6.0).radius(3.0).fill(srgb_mix(t.ok, t.text, 0.15)).role("img").label("Done")); }
    end.child(match &model.word {
        Some(word) => text(word.text.clone()).key("end").font(theme::meta_strong()).color(srgb_mix(if word.tone == "warn" { t.warn } else { ink }, t.text, 0.15)),
        None if working => text(awui_view::session_state::run_elapsed(session, now).unwrap_or_else(|| r.time.clone())).key("end").font(theme::meta_strong()).color(t.text_2),
        None => text(r.time.clone()).key("end").font(theme::meta()).color(t.muted),
    }.opacity(if hide { 0.0 } else { 1.0 }).opacity_motion(theme::HOVER))
}

/// A session row. `same_project`: the row above is out of the same project, so a compact row leaves its badge out and a
/// badge marks where the project changes (the web's `sameProject`).
pub fn session_row_after(s: &State, position: usize, index: usize, same_project: bool) -> El {
    let t = &s.theme;
    let compact = crate::appearance_ui::sidebar_compact(s);
    let Some(r) = s.rows.get(index) else { return el() };
    let open = index == s.active_tab_row();
    let unified = unified_sidebar::enabled(s) && !s.team.sidebar;
    let (status, end) = status(s, r);
    let hue = harness_hue(s, &r.harness_id);
    let quiet = r.state == RowState::Done || r.detail.as_ref().is_some_and(|session| session.snoozed_until.is_some_and(|at| at as f64 > crate::wall_ms()));
    let marker_position = position;
    // The ⋯ is for the pointer: it fades in over a hovered or menu-open row and is out of the tab order while it is not drawn
    // (Shift+F10 on the row opens the same menu). It stays drawn while it holds focus, so a closed menu can hand focus back to it. It keeps its 28px (4px past the text, the row's 10px gap pulled in by 6), so a row never reflows on hover.
    let shown = s.nav.hover == Some(index) || s.nav.row_menu == Some(index) || s.nav.more_focus == Some(index);
    // The subline is the web's whole line (`TagLine`: the fact that changed, then the project, then a branch); only a project tag
    // (its last piece naming a known project) wears the badge, and a list grouped by project drops the name its head already says.
    let tagged = r.detail.as_ref().and_then(|session| {
        matches!(awui_view::session_state::row_subline(session, &awui_view::session_state::RowOptions::default())?, awui_view::session_state::RowSubline::Tag { .. }).then_some(session.workspace_id.clone())
    });
    let project = tagged.as_ref().and_then(|id| s.sessions.workspaces.iter().find(|workspace| &workspace.id == id)).map(|workspace| workspace.name.clone())
        .unwrap_or_else(|| r.subtitle.rsplit(" · ").next().unwrap_or_default().to_string());
    let project_id = tagged;
    let grouped = unified && unified_sidebar::grouped(s) && project_id.is_some();
    let row_tag = if grouped || project_id.is_none() { String::new() } else { project.clone() };
    let subline = if grouped { r.subtitle.strip_suffix(project.as_str()).unwrap_or(&r.subtitle).trim_end_matches(" · ") } else { r.subtitle.as_str() };
    let mut line = row()
        .key(if unified { format!("session-{}", r.id) } else { format!("session-{marker_position}") })
        .w_full()
        .h(row_height(s) - 2.0)
        .px(SESSION_ROW_INSET)
        .gap(10.0)
        .center_y()
        .radius(8.0)
        .role("button")
        .label(format!("{} — {}, {}", r.title, r.subtitle, status))
        .description("Enter open, Shift F10 session actions")
        .focusable(true)
        // The wash follows the hover state (or stays on while the row's menu is open, matching web
        // `.session-item.is-menu-open > .session:not(.is-active)`), not the pointer lane: over the
        // ⋯ button the lane belongs to the button, and the row would read unhovered while its preview is up.
        .fill(if s.nav.hover == Some(index) || s.nav.row_menu == Some(index) { t.hover() } else { rune::Color::TRANSPARENT })
        .focus_fill(t.active())
        .no_focus_ring()
        .motion(theme::SPRING)
        .on_hover_change(move |s: &mut State, inside: bool, _tx: &mut rune::Tx| {
            if inside { crate::session_nav::queue_preview(s, index); }
            else { unified_sidebar::hover(s, None, crate::millis_now_seconds()); if s.nav.hover == Some(index) { s.nav.hover = None; } }
        if unified && inside { unified_sidebar::hover(s, Some(index), crate::millis_now_seconds()); }
        })
        .on_key(move |s: &mut State, key: &rune::KeyEvent, _tx: &mut rune::Tx| {
            if key.mods.shift && key.key == rune::Key::Function(10) { s.nav.row_menu = Some(index); return true; }
            // Alt+Up/Down moves this session in its project's hand order (the web row's keyboard leg, beside
            // its Move up/down menu rows): not while selecting sessions or searching, where a hand order does
            // not apply. `order` itself refuses at either end.
            if key.mods.alt && !key.mods.ctrl && !key.mods.cmd && matches!(key.key, rune::Key::Up | rune::Key::Down)
                && !s.nav.selecting && s.nav.query.text.trim().is_empty() {
                crate::session_nav::order(s, index, key.key == rune::Key::Up);
                return true;
            }
            false
        })
        .on_press(move |s: &mut State| {
            if s.nav.selecting {
                let id = s.rows.get(index).map(|row| row.id.clone()).unwrap_or_default();
                if !s.nav.selection.remove(&id) { s.nav.selection.insert(id); }
            } else { s.open_row(index); }
        })
        // Mod+click opens the session in a new tab (the web row's onOpen(isModKey(e))): retained beside the
        // shown chat, then foregrounded — the row menu's "Open in new tab" path, which browse's Ctrl+Enter
        // also takes. While selecting, the chord toggles like a plain click, as the web's does.
        .on_press_with(rune::Mods::CMD, move |s: &mut State| {
            if s.nav.selecting {
                let id = s.rows.get(index).map(|row| row.id.clone()).unwrap_or_default();
                if !s.nav.selection.remove(&id) { s.nav.selection.insert(id); }
            } else {
                let id = s.rows.get(index).map(|row| row.id.clone()).unwrap_or_default();
                if let Some(session) = s.sessions.sessions.iter().find(|session| session.id == id).cloned() {
                    crate::session_nav::retain_tab(s, &session);
                }
                s.open_row(index);
            }
        })
        // A compact row has no tile (the web's has none): its line starts at the text edge, and selecting puts the checkbox there.
        .children((!compact || s.nav.selecting).then(|| if compact { selection_checkbox(s, index) } else { avatar(s, r, index) }))
        .child(if compact {
            // One line: the title fades over its last 24px instead of ending in "…", then the project's badge where it
            // changes, then the end. The subline's words stay in the row's accessible name and its hover card.
            let title_font = theme::row_title();
            row().grow(1.0).min_w(0.0).gap(6.0).center_y()
                .child(text(r.title.as_str()).font(title_font).color(if quiet { t.muted } else if open { t.text } else { srgb_mix(t.text, t.muted, 0.12) }).truncate_fade_width(24.0 / title_font.size).grow(1.0).min_w(0.0))
                // A compact row has no subline to tag, so its badge is the row's known project (the web's `projectTag`), not the tag's.
                .children(r.detail.as_ref().and_then(|session| s.sessions.workspaces.iter().find(|workspace| workspace.id == session.workspace_id))
                    .filter(|_| !same_project && !(unified && unified_sidebar::grouped(s)))
                    .map(|workspace| project_badge(s, &workspace.id, &workspace.name, 12.0, 3.0, rune::TextStyle::new(9.0, 700.0).lh(12.0))))
                .child(compact_end(s, r, shown))
        } else {
            col().grow(1.0).min_w(0.0).gap(4.0).justify_center()
                .child(text(r.title.as_str()).font(theme::row_title()).color(if quiet { t.muted } else if open { t.text } else { srgb_mix(t.text, t.muted, 0.12) }).truncate())
                .child(row().w_full().gap(6.0).center_y()
                    .child(if row_tag.is_empty() { el() } else { match &project_id { Some(id) => project_badge(s, id, &project, 12.0, 3.0, rune::TextStyle::new(9.0, 700.0).lh(12.0)), None => badge_sized(t, &project, 12.0, 3.0, rune::TextStyle::new(9.0, 700.0).lh(12.0)) } })
                    .child(text(subline).font(theme::subline()).color(t.muted).truncate().grow(1.0).min_w(0.0))
                    .child(end))
        });
    if !s.nav.selecting {
        let mut menu = el().key(format!("session-menu-anchor-{index}")).size(28.0, 28.0).role("button").label("Session actions").focusable(shown).radius(8.0).hover(t.active()).motion(theme::SPRING).opacity(if shown { 1.0 } else { 0.0 }).center()
            .child(icon(format!("session-menu-{index}"), icons::MORE, 16.0, t.muted))
            .on_press(move |s: &mut State| s.nav.row_menu = Some(index))
            .on_focus_change(move |s: &mut State, on, _tx| { if on { s.nav.more_focus = Some(index) } else if s.nav.more_focus == Some(index) { s.nav.more_focus = None } });
        // The compact row's ⋯ sits over its words as the unified row's does, so the end column reaches the row's edge.
        menu = if unified || compact {
            let row_w = rune::memo::layout_with(&format!("session-{}", r.id), |rect| rect[2]).unwrap_or(258.0);
            menu.absolute((row_w - 38.0).max(0.0), (row_height(s) - 2.0 - 28.0) / 2.0)
        } else {
            menu.ml(-6.0)
        };
        let key = format!("session-menu-anchor-{index}");
        menu = crate::ripple::surface(menu, &key, 8.0, t.text, 0.14, theme::PILL_PRESS);
        line = line.child(menu);
    }
    if open {
        // The open row: a wash of its own harness's hue (the web's `--sidebar-active-wash`) and a free-standing 3 x 18 rule 3px in
        // from the edge, never a sliver cut by the corner radius.
        line = line.fill(srgb_mix(t.surface_2, hue, 0.12)).child(el().key("rule").absolute(3.0, (row_height(s) - 2.0 - 18.0) / 2.0).size(3.0, 18.0).radius(1.5).fill(srgb_mix(hue, t.text, 0.15)));
    }
    // The browser ripples the `.session` button, but its full-width row never scales. Clip to that row's own radius.
    line = crate::ripple::row(line, &format!("session-{}", r.id), 8.0, t.text, 0.16);
    let housing = col().key(format!("slot-{index}")).w_full().h(row_height(s)).child(if unified { unified_sidebar::travelling(s, line, index) } else { line });
    housing
    // Group command's arrival budget follows the same four 20ms steps as the web, not a streamed
    // status/listing update. A preview update never conceals newly enabled interactive sessions.
    .enter_delay(if s.reduced { 0.0 } else {         s.nav.grouped_index(position, unified_sidebar::grouped(s), s.now) })
}

pub fn project_head(s: &State, id: &str, count: usize, current: bool) -> El {
    let t = &s.theme;
    let name = s.sessions.workspaces.iter().find(|workspace| workspace.id == id).map(|workspace| workspace.name.clone()).unwrap_or_else(|| id.into());
    let folded = current || s.nav.project_folds.contains(id);
    let r = row().key(format!("project-{id}")).w_full().h(HEAD_H).px(10.0).gap(7.0).radius(10.0).center_y()
        .role("button").label(format!("{name}, {count} sessions; {}", if current { "current project; Shift F10 folds" } else { "focus project" })).focusable(true).fill(if current { t.hover() } else { t.surface }).hover(t.active())
        .expanded(!folded)
        .on_key({ let id = id.to_string(); move |s: &mut State, key: &rune::KeyEvent, _tx: &mut rune::Tx| {
            if key.mods.shift && key.key == rune::Key::Function(10) { crate::session_nav::toggle_project(s, &id); true } else { false }
        } })
        .on_press({ let id = id.to_string(); move |s: &mut State| {
            if current {
                crate::session_nav::toggle_project(s, &id);
            } else if s.nav.project_focus.is_some() {
                crate::session_nav::focus_project(s, Some(id.clone()));
            } else {
                crate::session_nav::toggle_project(s, &id);
            }
        } })
        .child(project_badge(s, id, &name, 16.0, 4.0, theme::monogram())).child(text(if current { format!("{name} · current") } else { name }).font(theme::row_title()).color(t.text).truncate().grow(1.0))
        .child(el().size(12.0, 12.0).rotate(if folded { 0.0 } else { std::f32::consts::FRAC_PI_2 }).rotate_motion(theme::FOLD_TURN).child(icon("project-fold", icons::CHEVRON_RIGHT, 12.0, t.muted)))
        .child(text(count.to_string()).font(theme::label()).color(t.muted));
    crate::ripple::row(r, &format!("project-{id}"), 10.0, t.text, 0.16)
}

/// A date within a focused project's history. Other projects' previews suppress it.
pub fn project_date_head(s: &State, label: String) -> El {
    row().key(format!("project-date-{label}")).w_full().h(HEAD_H).px(10.0).center_y().role("heading").label(label.clone()).child(text(label).font(theme::label()).color(s.theme.muted))
}

pub fn show_more(s: &State, count: usize) -> El {
    let label = format!("Show {count} more");
    let r = row().key("recent-more").w_full().h(38.0).px(10.0).center_y().role("button").label(&label).focusable(true).hover(s.theme.hover()).radius(8.0)
        .on_press(|s: &mut State| s.nav.recent_page += awui_view::recent_view::SHOW_MORE)
        .child(text(label).font(theme::small()).color(s.theme.accent));
    crate::ripple::row(r, "recent-more", 8.0, s.theme.text, 0.16)
}

/// A compact day's heading: the button that folds the day (the web's `.day-toggle`), its chevron turning on the fold clock.
pub fn day_head(s: &State, key: String, label: String, count: usize, shown: usize, folded: bool) -> El {
    let t = &s.theme;
    let id = format!("date-{key}");
    let part = !folded && shown < count;
    let r = row().key(id.clone()).w_full().h(HEAD_H).pt(6.0).center_y().child(
        row().key(format!("{id}-toggle")).w_full().h(22.0).px(SESSION_ROW_INSET).gap(4.0).center_y().radius(8.0)
            .role("button").label(format!("{label}, {count} sessions")).expanded(!folded).focusable(true).hover(t.hover()).motion(theme::SPRING)
            .on_press(move |s: &mut State| crate::session_nav::toggle_day(s, &key))
            .child(text(label).font(theme::label()).color(t.muted))
            .child(el().size(12.0, 12.0).rotate(if folded { 0.0 } else { std::f32::consts::FRAC_PI_2 }).rotate_motion(theme::FOLD_TURN).child(icon(format!("{id}-fold"), icons::CHEVRON_RIGHT, 12.0, t.muted)))
            .child(el().grow(1.0))
            .child(text(if part { format!("{shown} of {count}") } else { count.to_string() }).font(theme::label()).color(t.faint())));
    crate::ripple::row(r, &format!("{id}-toggle"), 8.0, t.text, 0.16)
}

pub fn date_head(s: &State, label: String, count: usize, shown: usize) -> El {
    row().key(format!("date-{label}")).w_full().h(HEAD_H).px(10.0).center_y().role("heading").label(format!("{label}, {shown} of {count} sessions"))
        .child(text(label).font(theme::label()).color(s.theme.muted))
        .child(el().grow(1.0))
        .child(text(if shown < count { format!("{shown} of {count}") } else { count.to_string() }).font(theme::label()).color(s.theme.faint()))
}

/// Recent's three quiet tails are individually reversible; they do not belong to the sidebar's hide filters.
pub fn tail(s: &State, counts: &awui_view::session_groups::PlaceCounts) -> El {
    let t = &s.theme;
    let mut list = col().key("recent-tail").w_full().px(10.0);
    for (kind, count, glyph) in [("snoozed", counts.snoozed, icons::CLOCK), ("settled", counts.settled, icons::CHECK), ("archived", counts.archived, icons::ARCHIVE)] {
        if count == 0 { continue; }
        let visible = s.prefs.flag(match kind { "snoozed" => "classicSnoozed", "settled" => "classicSettled", _ => "classicArchived" });
        let label = if visible { format!("Hide {kind}") } else { format!("{count} {kind}") };
        let key = format!("recent-tail-{kind}");
        list = list.child(crate::ripple::row(row().key(key.clone()).w_full().h(28.0).px(8.0).gap(8.0).center_y().radius(8.0).role("button").label(&label).checked(visible).focusable(true).hover(t.hover()).motion(theme::SPRING)
            .on_press(move |s: &mut State| match kind { "snoozed" => s.prefs.set_flag("classicSnoozed", !s.prefs.flag("classicSnoozed")), "settled" => s.prefs.set_flag("classicSettled", !s.prefs.flag("classicSettled")), _ => s.prefs.set_flag("classicArchived", !s.prefs.flag("classicArchived")) })
            .child(icon(format!("{kind}-glyph"), glyph, 13.0, t.muted))
            .child(text(label).font(theme::small()).color(t.muted)), &key, 8.0, t.text, 0.16));
    }
    list
}
