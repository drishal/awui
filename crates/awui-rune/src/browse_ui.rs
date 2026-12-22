//! Browse sessions and the sidebar's row menus. Search follows `ChatSearch.tsx`: Titles is local
//! metadata; Messages reads the server only after two characters, debounced at 220 ms and tagged
//! with a request generation. A late answer cannot replace a newer query or a closed dialog.

use awui_view::sidebar_filter::{HIDE_GROUPS, HideGroup, quick_label, hide_label};
use awui_view::sidebar_view::SidebarView;
use rune::{Color, El, Transition, col, el, row, text};
use rune_kit::{Button, ButtonVariant, TextInput};
use crate::{State, session_nav, theme};
use crate::ui::{icon, icons};

pub fn open(s: &mut State) { session_nav::open(s, session_nav::Scope::Sessions); }
pub fn close(s: &mut State) { session_nav::close(s); }

fn chip(key: String, name: String, on: bool, t: &crate::theme::Theme, press: impl Fn(&mut State) + 'static) -> El {
    let control = row().key(key.clone()).h(32.0).px(10.0).radius(8.0).center_y().role("button").label(name.clone()).focusable(on).checked(on).fill(if on { t.active() } else { t.hover() }).hover(t.active()).motion(theme::SPRING).press_scale(theme::PILL_PRESS).press_motion(theme::PRESS_DOWN, theme::PRESS_UP).on_press(press).child(text(name).font(theme::small()).color(if on { t.text } else { t.text_2 }));
    crate::ripple::on(control, &key, 8.0, t.text, 0.14)
}

pub fn filters(s: &State) -> El {
    let t = &s.theme;
    let (quick_counts, hide_counts) = session_nav::counts(s);
    let width = crate::sidebar_ui::sidebar_width(s, crate::ui::window_width());
    let menu_width = 272.0f32.min(width - 20.0).min(crate::ui::window_width() - 24.0);
    let mut body = col().key("filter-menu").w(menu_width).radius(10.0).fill(t.dock()).border(1.0, t.hairline_strong()).px(8.0).py(8.0).gap(4.0)
        .on_press(|_s: &mut State| {})
        .role("dialog").label("Filters")
        .on_escape(|s: &mut State, _tx| s.nav.filters_open = false)
        .child(text("View").font(theme::label()).color(t.muted));
    fn filter_row(key: String, name: String, count: Option<usize>, selected: bool, radio: bool, t: &crate::theme::Theme, press: impl Fn(&mut State) + 'static) -> rune::El {
        row().key(key).w_full().h(32.0).px(8.0).gap(8.0).radius(8.0).center_y().role(if radio { "radio" } else { "checkbox" }).label(name.clone()).checked(selected).focusable(true).hover(t.hover()).on_press(press)
            .child(icon("filter-check", if selected { icons::CHECK_SQUARE } else { icons::CIRCLE }, 14.0, if selected { t.accent } else { t.muted }))
            .child(text(name).font(theme::small()).color(t.text).grow(1.0).min_w(0.0).truncate())
            .children(count.into_iter().map(|count: usize| text(count.to_string()).font(theme::small()).color(t.muted)))
    }
    for view in [SidebarView::Recent, SidebarView::Projects, SidebarView::Team] {
        if !crate::ui::narrow() { break; }
        body = body.child(filter_row(format!("view-{}", view.as_str()), match view { SidebarView::Recent => "Recent", SidebarView::Projects => "Projects", SidebarView::Team => "Team" }.into(), None, s.nav.view == view, true, t, move |s| session_nav::choose_view(s, view)));
    }
    body = body.child(text("Show").font(theme::label()).color(t.muted));
    for filter in awui_view::sidebar_filter::chips_shown(quick_counts, s.nav.quick) {
        let count = match filter { awui_view::sidebar_filter::QuickFilter::Running => quick_counts.running, awui_view::sidebar_filter::QuickFilter::Needs => quick_counts.needs, awui_view::sidebar_filter::QuickFilter::Today => quick_counts.today };
        body = body.child(filter_row(format!("quick-{filter:?}"), quick_label(filter).into(), Some(count), s.nav.quick == Some(filter), true, t, move |s| session_nav::toggle_quick(s, filter)));
    }
    let mut heading = row().w_full().center_y().child(text("Hide").font(theme::label()).color(t.muted)).child(el().grow(1.0));
    if !s.nav.hide.is_empty() { heading = heading.child(Button::new("Show all").variant(ButtonVariant::Ghost).control_size(rune_kit::ControlSize::Small).on_press(|s: &mut State| { for group in HIDE_GROUPS.iter().copied() { if s.nav.hide.contains(&group) { session_nav::toggle_hide(s, group); } } }).build(&s.kit).key("filters-reset")); }
    body = body.child(el().w_full().h(1.0).fill(t.hairline())).child(heading);
    for group in HIDE_GROUPS.iter().copied() {
        let count = match group { HideGroup::Sleeping => hide_counts.sleeping, HideGroup::DefaultBranch => hide_counts.default_branch, HideGroup::Automation => hide_counts.automation, HideGroup::Agent => hide_counts.agent, HideGroup::Bot => hide_counts.bot };
        body = body.child(row().key(format!("hide-{group:?}")).w_full().h(32.0).radius(8.0).px(10.0).gap(7.0).center_y().role("checkbox").label(format!("{}; {}", hide_label(group), awui_view::sidebar_filter::hide_hint(group))).checked(s.nav.hide.contains(&group)).focusable(true).fill(if s.nav.hide.contains(&group) { t.active() } else { t.hover() }).hover(t.active()).on_press(move |s: &mut State| session_nav::toggle_hide(s, group))
            .child(icon("hide-check", if s.nav.hide.contains(&group) { icons::CHECK_SQUARE } else { icons::CIRCLE }, 14.0, t.muted))
            .child(text(hide_label(group)).font(theme::small()).color(t.text).grow(1.0))
            .child(text(count.to_string()).font(theme::label()).color(t.muted)));
    }
    // `SidebarFilters`: under the funnel, with no exit animation.
    crate::menus_ui::anchored(body, "filter", rune::Side::Bottom, rune::Align::Start, 4.0, false)
}

// Browse filter options use a tiny anchored menu rather than another model picker.
pub fn filter_choices(s: &State) -> El {
    let Some(kind) = s.nav.browse_filter.clone() else { return el() };
    let t = &s.theme;
    let mut options: Vec<(String, String)> = match kind.as_str() {
        "harness" => [(String::new(), "Any harness".into())].into_iter().chain(s.harnesses.iter().map(|harness| (harness.id.clone(), harness.display_name.clone()))).collect(),
        "project" => [(String::new(), "Any project".into())].into_iter().chain(s.sessions.workspaces.iter().map(|workspace| (workspace.id.clone(), workspace.name.clone()))).collect(),
        "status" => [(String::new(), String::from("Any state")), ("needs".into(), "Needs you".into()), ("working".into(), "Working".into()), ("settled".into(), "Settled".into()), ("snoozed".into(), "Snoozed".into()), ("archived".into(), "Archived".into())].into_iter().map(|(id, name)| (id.into(), name.into())).collect(),
        _ => [(String::new(), String::from("Any time")), ("today".into(), "Today".into()), ("week".into(), "Past 7 days".into()), ("month".into(), "Past 30 days".into()), ("older".into(), "Before today".into())].into_iter().map(|(id, name)| (id.into(), name.into())).collect(),
    };
    let key = format!("browse-filter-{}", if kind == "status" { "state".into() } else { kind.clone() });
    let mut menu = col().key(format!("{key}-menu")).w(196.0).px(5.0).py(5.0).radius(10.0).fill(t.dock()).border(1.0, t.hairline()).role("menu").label(kind.clone()).focus_group().on_escape(|s: &mut State, _tx| s.nav.browse_filter = None);
    for (value, name) in options.drain(..) {
        let chosen = match kind.as_str() {
            "harness" => s.nav.filters.harness_id.as_deref().unwrap_or_default() == value.as_str(),
            "project" => s.nav.filters.workspace_id.as_deref().unwrap_or_default() == value.as_str(),
            "status" => s.nav.filters.status == value,
            _ => s.nav.filters.age == value,
        };
        menu = menu.child(crate::menus_ui::item(t, format!("browse-{kind}-{value}"), &name, "", chosen, {let chosen_value = value.clone(); let id = kind.to_string(); move |s: &mut State| {
            match id.as_str() {
                "harness" => s.nav.filters.harness_id = (!chosen_value.is_empty()).then_some(chosen_value.clone()),
                "project" => s.nav.filters.workspace_id = (!chosen_value.is_empty()).then_some(chosen_value.clone()),
                "status" => s.nav.filters.status = chosen_value.clone(),
                _ => s.nav.filters.age = chosen_value.clone(),
            }
            s.nav.browse_filter = None;
            session_nav::edit(s);
            if s.nav.mode == session_nav::SearchMode::Titles { s.nav.results = session_nav::titles(s); }
        }}));
    }
    crate::menus_ui::anchored(menu, &key, rune::Side::Bottom, rune::Align::Start, 4.0, false)
}

fn session_result(s: &State, index: usize) -> El {
    let t = &s.theme;
    let Some(session) = s.nav.results.get(index) else { return el() };
    let project = s.sessions.workspaces.iter().find(|workspace| workspace.id == session.workspace_id).map(|workspace| workspace.name.clone()).unwrap_or_else(|| session.workspace_id.clone());
    let harness = s.harnesses.iter().find(|harness| harness.id == session.harness_id).map(|harness| harness.display_name.as_str()).unwrap_or_else(|| crate::inbox::harness_name(&session.harness_id));
    let state = awui_view::session_state::row_state(session, &Default::default());
    let word = state.word.map(|word| (word.text, word.tone));
    let age = session.updated_at.as_deref().map(|_| awui_view::words::ago(awui_view::session_groups::recency(session), crate::wall_ms())).unwrap_or_default();
    let mut body = col().grow(1.0).min_w(0.0).gap(3.0)
        .child(row().gap(8.0).center_y()
            .child(text(session.title.clone()).font(theme::row_title()).color(t.text).truncate().grow(1.0))
            .children(word.map(|(words, tone)| text(words).font(theme::meta_strong()).color(if tone == "warn" { t.muted } else { t.accent })))
            .child(text(age).font(theme::meta()).color(t.muted)))
        .child(row().gap(5.0).child(text(project.clone()).font(theme::subline()).color(t.muted))
            .child(text(format!("· {harness}")).font(theme::subline()).color(t.muted))
            .children(session.live_chat_id.as_ref().map(|_| text("· Open").font(theme::subline()).color(t.accent))));
    let entries = s.nav.hits.get(index).into_iter().flat_map(|result| result.hits.iter().filter(|hit| hit.kind != "title"));
    for hit in entries {
        body = body.child(row().w_full().gap(6.0).child(text(match hit.kind.as_str() { "answer" => "Reply", "prompt" => "You", "tool" => "Tool", _ => "Hit" }).font(theme::label()).color(t.accent)).child(text(hit.snippet.clone()).font(theme::small()).color(t.text_2).truncate()));
    }
    if s.nav.hits.get(index).is_some_and(|result| result.more > 0) {
        body = body.child(text(format!("+{} more in this session", s.nav.hits[index].more)).font(theme::small()).color(t.muted));
    }
    let chosen = index == s.nav.selected;
    row().key(format!("browse-result-{index}")).w_full().radius(10.0).px(10.0).py(8.0).gap(10.0).items_start().fill(if chosen { t.hover() } else { rune::Color::TRANSPARENT }).hover(t.hover()).role("option").label(format!("{}, {}, {}", session.title, project, harness)).focusable(false).a11y_selected(chosen).on_press(move |s: &mut State| { s.nav.selected = index; session_nav::select(s, false); })
        .child(if let Some(pixels) = crate::harness_mark::mark(&session.harness_id) { el().size(15.0, 15.0).pixels_fit(&pixels, rune::SurfaceFit::Fit).pixels_tint(crate::sidebar_ui::harness_hue(s, &session.harness_id)) } else { icon("search-mark", icons::CHAT, 15.0, t.muted) }).child(body)
}

/// The overlay stays closed in ordinary mode, so the transcript retains keyboard focus.
pub fn dialog(s: &State, window: (f32, f32)) -> El {
    let t = &s.theme;
    let fields = TextInput::new(&s.nav.text).label("Search sessions").plain().width(None).placeholder(if s.nav.mode == session_nav::SearchMode::Titles { "Find a session by title, project, or harness" } else { "Search what was said in every session" })
        .on_edit(|s: &mut State| { session_nav::edit(s); &mut s.nav.text })
        .on_key(|s: &mut State, key: &rune::KeyEvent, tx: &mut rune::Tx| session_nav::key(s, key, tx))
        .on_submit(|s: &mut State, _tx: &mut rune::Tx| session_nav::select(s, false)).build(&s.kit).key("browse-input");
    let status = if let Some(error) = &s.nav.error { error.clone() } else if s.nav.mode == session_nav::SearchMode::Messages && s.nav.text.text.trim().chars().count() < 2 { "Type two characters or more to search what was said in every session.".into() } else if s.nav.busy || s.nav.answered_seq != s.nav.sent_seq { "Searching…".into() } else if s.nav.results.is_empty() && !s.nav.text.text.trim().is_empty() { "No title, message, project, or harness matches".into() } else if s.nav.results.is_empty() { "No sessions match these filters".into() } else if s.nav.unavailable > 0 { format!("{} sessions · {} transcripts could not be read", s.nav.results.len(), s.nav.unavailable) } else { format!("{} sessions, newest first", s.nav.results.len()) };
    let options: Vec<(&'static str, String, Vec<(String, String)>)> = vec![
        ("harness", "Any harness".into(), [(String::new(), "Any harness".into())].into_iter().chain(s.harnesses.iter().map(|harness| (harness.id.clone(), harness.display_name.clone()))).collect()),
        ("project", "Any project".into(), [(String::new(), "Any project".into())].into_iter().chain(s.sessions.workspaces.iter().map(|workspace| (workspace.id.clone(), workspace.name.clone()))).collect()),
        ("status", "Any state".into(), [(String::new(), String::from("Any state")), ("needs".to_string(), "Needs you".to_string()), ("working".to_string(), "Working".to_string()), ("settled".to_string(), "Settled".to_string()), ("snoozed".to_string(), "Snoozed".to_string()), ("archived".to_string(), "Archived".to_string())].into_iter().collect()),
        ("age", "Any time".into(), [(String::new(), String::from("Any time")), ("today".to_string(), "Today".into()), ("week".to_string(), "Past 7 days".into()), ("month".to_string(), "Past 30 days".to_string()), ("older".to_string(), "Before today".to_string())].into_iter().map(|(id, name)| (id.into(), name.into())).collect()),
    ];
    let controls = row().flex_wrap().gap(6.0).child(chip("browse-titles".into(), "Titles".into(), s.nav.mode == session_nav::SearchMode::Titles, t, |s| { s.nav.mode = session_nav::SearchMode::Titles; s.nav.text.focused = true; session_nav::edit(s); }))
        .child(chip("browse-messages".into(), "Messages".into(), s.nav.mode == session_nav::SearchMode::Messages, t, |s| { s.nav.mode = session_nav::SearchMode::Messages; s.nav.text.focused = true; session_nav::edit(s); }));
    let control_span = controls;
    let controls = col().gap(6.0).child(control_span);
    let mut filter_controls = row().flex_wrap().gap(6.0);
    for (kind, label, values) in options {
        let (current, key) = match kind {
            "harness" => (s.nav.filters.harness_id.clone(), "browse-filter-harness"),
            "project" => (s.nav.filters.workspace_id.clone(), "browse-filter-project"),
            "status" => ((!s.nav.filters.status.is_empty()).then_some(s.nav.filters.status.clone()), "browse-filter-state"),
            _ => ((!s.nav.filters.age.is_empty()).then_some(s.nav.filters.age.clone()), "browse-filter-age"),
        };
        let caption = current.as_deref().and_then(|id| values.iter().find(|(value, _)| value == id).map(|(_, name)| name.as_str())).unwrap_or(label.as_str());
        filter_controls = filter_controls.child(row().key(key).h(32.0).px(10.0).gap(6.0).radius(8.0).center_y().role("button").label(caption).focusable(true).fill(t.card()).border(1.0, t.hairline()).hover(t.hover()).on_press({let kind = kind.to_string(); move |s: &mut State| s.nav.browse_filter = (s.nav.browse_filter.as_deref() != Some(kind.as_str())).then_some(kind.clone())})
            .child(text(caption).font(rune::TextStyle::new(13.0, 500.0).lh(18.0)).color(t.text_2))
            .child(icon("chevron", icons::CHEVRON_DOWN, 10.0, t.muted)));
    }
    let mut body = col().key("browse-body").w_full().px(20.0).py(12.0).gap(8.0).child(fields).child(controls.clone()).child(filter_controls)
        .child(text(status).font(theme::small()).color(if s.nav.error.is_some() { t.danger } else { t.muted }).wrap())
        .child(el().w_full().h(1.0).fill(t.hairline()));
    for index in 0..s.nav.results.len() { body = body.child(session_result(s, index)); }
    body = body.child(text("↑ ↓ move · Enter open · Ctrl Enter new tab · Hermes offline sessions can match only by title.").font(theme::label()).color(t.muted).wrap());
    crate::dialog::shell(s, "browse", "Browse sessions", 820.0, window, close, body)
}

/// A title's menu is independent of the transcript: no optimistic mark is painted while the server decides.
pub fn row_actions(s: &State, index: usize) -> El {
    let t = &s.theme;
    let Some(entry) = s.rows.get(index).cloned() else { return el() };
    let Some(session) = s.sessions.sessions.iter().find(|session| session.id == entry.id).cloned() else { return el() };
    let pinned = session.pinned.unwrap_or(false);
    let settled = session.settled.unwrap_or(false);
    let snoozed = session.snoozed_until.is_some_and(|until| until as f64 > crate::wall_ms());
    let unread = session.unread.unwrap_or(false);
    let archived = session.archived.unwrap_or(false);
    let busy = s.nav.busy_ids.contains(&session.id);
    // The web's menu-list (at least 190 px, wider for a long label) with 5 px padding and 32 px items: nine actions no longer hide
    // eight rows behind one row's actions (sidebar.css's `.menu-list.row-menu`). Escape hands the
    // focus back to the ⋯ button that opened it (`El::focus_return`, as the web's useMenuKeys does),
    // `focus_group` roves Up/Down/Home/End across items, and Tab closes without trapping.
    let menu_row_font = rune::TextStyle::new(13.5, 400.0).lh(20.25);
    let mut list = col().key("session-actions").min_w(190.0).min_h(0.0).radius(10.0).px(5.0).py(5.0).fill(t.dock()).border(1.0, t.hairline_strong()).scroll(rune::ScrollSpec { stick_bottom: false }).on_press(|_s: &mut State| {}).role("menu").label("Session actions").focus_group().on_escape(move |s: &mut State, _tx| { s.nav.row_menu = None; s.nav.snooze_open_for = None; s.nav.more_focus = Some(index); }).on_key(|s: &mut State, key: &rune::KeyEvent, _tx: &mut rune::Tx| {
        if key.key == rune::Key::Tab && !key.mods.alt && !key.mods.ctrl && !key.mods.cmd {
            s.nav.row_menu = None;
            s.nav.snooze_open_for = None;
            return false;
        }
        false
    }).focus_return(format!("session-menu-anchor-{index}"));
    list = crate::ui::float_shadow(list, t);
    // The web's order (`Sidebar.tsx`'s RowMenu): every way out first, then the marks, then organise,
    // then Archive — a hairline between groups. Beside needs a main chat to sit beside; the bot row
    // needs the session tagged with a bot whose profiles have arrived; Reclaim needs the handover lock.
    let main_native = s.session.as_ref().and_then(|main| main.value.get("sessionId")).and_then(|id| id.as_str());
    let can_beside = s.session.is_some() && main_native != Some(session.id.as_str());
    let bot = awui_view::team::bot_of(&session, s.team.bots.as_deref());
    let handed_over = session.handover.unwrap_or(false);
    // The web's Move pair: real only while arranging (not selecting, not searching) and when the
    // moved order stands at either end (`Sidebar.tsx` passes `onMove` only then); elsewhere the
    // two rules leave Select alone in its group.
    let can_move = !s.nav.selecting && s.nav.query.text.trim().is_empty() && !crate::unified_sidebar::enabled(s);
    let mut actions: Vec<(&'static str, String, crate::icons::Glyph)> = vec![("new-tab", "Open in new tab".into(), icons::NEW_TAB)];
    if can_beside { actions.push(("beside", "Open beside".into(), icons::SPLIT)); }
    if let Some(bot) = &bot { actions.push(("bot", format!("Open {} in Team", bot.name), icons::AGENTS)); }
    actions.push(("resume", "Copy resume command".into(), icons::TERMINAL));
    if handed_over { actions.push(("reclaim", "Reclaim session".into(), icons::TERMINAL)); }
    actions.push(("sep", String::new(), icons::COPY));
    actions.push(("pin", if pinned { "Unpin".into() } else { "Pin".into() }, icons::PIN));
    actions.push(("unread", if unread { "Mark read".into() } else { "Mark unread".into() }, icons::DOT));
    actions.push(("settle", if settled { "Unsettle".into() } else { "Settle".into() }, icons::CHECK));
    actions.push(("snooze", if snoozed { "Wake now".into() } else { "Snooze".into() }, icons::CLOCK));
    // With Move up/down the pair is a real organise group and keeps the rule between it and Select
    // (the web's `{onMove ? <MenuSeparator /> : null}`); without it Select joins the state group.
    if can_move { actions.push(("sep", String::new(), icons::COPY)); }
    actions.push(("select", "Select sessions".into(), icons::CHECK_SQUARE));
    if can_move {
        actions.push(("up", "Move up".into(), icons::ARROW_UP));
        actions.push(("down", "Move down".into(), icons::CHEVRON_DOWN));
    }
    actions.push(("sep", String::new(), icons::COPY));
    actions.push(("archive", if archived { "Unarchive".into() } else { "Archive".into() }, icons::ARCHIVE));
    let bot_id = bot.map(|bot| bot.id);
    // The snooze fold rides under its row (the web's `Snooze` disclosure): presets, the limit reset
    // once read, and the custom dialog's "Until a time…". A snoozed row trades the fold for Wake now.
    let snooze_fold_open = !snoozed && s.nav.snooze_open_for.as_deref() == Some(session.id.as_str());
    let mut row_count = 0usize;
    let mut sep_count = 0usize;
    let mut snooze_choices_count = 0usize;
    let mut separates = 0usize;
    for (action, name, glyph) in actions {
        if action == "sep" {
            separates += 1;
            sep_count += 1;
            // The rule inset 8 px each side, 4 px above and below (`margin: 4px 8px`): a padded line, since w_full plus a margin overruns the menu.
            list = list.child(row().key(format!("row-sep-{index}-{separates}")).w_full().px(8.0).py(4.0).role("separator").child(el().w_full().h(1.0).fill(t.hairline())));
            continue;
        }
        row_count += 1;
        let index_of = index;
        let id = entry.id.clone();
        let owned_session = session.clone();
        let name = name.as_str();
        let bot_id = bot_id.clone();
        let mut menu_row = row().key(format!("row-{action}-{index}")).w_full().h(32.0).radius(8.0).px(10.0).py(6.0).gap(8.0).center_y().hover(t.active()).fill(if busy { t.hover() } else { Color::TRANSPARENT }).role("menuitem").label(if busy { format!("{name}; waiting for server") } else { name.to_string() }).focusable(!busy).disabled(busy).on_press(move |s: &mut State| {
            if s.nav.busy_ids.contains(&id) { return; }
            match action {
                "new-tab" => { s.nav.row_menu = None; session_nav::retain_tab(s, &owned_session); s.open_row(index_of); }
                "beside" => { s.nav.row_menu = None; crate::side_ui::open_beside_session(s, &owned_session); }
                "bot" => { s.nav.row_menu = None; if let Some(bot_id) = &bot_id { crate::team_ui::open_bot(s, bot_id); } }
                // The web's reclaim: the lock goes and the session opens here, in one move — the
                // handover pick stands held so the existing reclaim path (reclaim route, then resume) runs.
                "reclaim" => { s.nav.row_menu = None; s.handover.pick = Some(owned_session.clone()); s.handover.held = true; s.handover.command = None; s.handover.error = None; s.reclaim_session(); }
                "resume" => session_nav::resume(s, index_of),
                "select" => { s.nav.row_menu = None; s.nav.selecting = true; s.nav.selection.insert(id.clone()); },
                "snooze" if snoozed => session_nav::wake(s, &id),
                "snooze" => {
                    if s.nav.snooze_open_for.as_deref() == Some(id.as_str()) { s.nav.snooze_open_for = None; }
                    else { session_nav::fetch_snooze_limit(s); s.nav.snooze_open_for = Some(id.clone()); }
                }
                "up" => session_nav::order(s, index_of, true),
                "down" => session_nav::order(s, index_of, false),
                _ => session_nav::mark(s, vec![id.clone()], action),
            }
        }).child(icon("action-mark", glyph, 14.0, t.text)).child(text(if busy { format!("{name}…") } else { name.to_string() }).font(menu_row_font).color(t.text));
        if action == "snooze" && !snoozed {
            menu_row = menu_row.child(el().grow(1.0)).child(
                el().key("snooze-chevron")
                    .size(12.0, 12.0)
                    .rotate(if snooze_fold_open { std::f32::consts::PI } else { 0.0 })
                    .rotate_motion(theme::FOLD_TURN)
                    .child(icon("snooze-chevron-glyph", icons::CHEVRON_DOWN, 12.0, t.muted)),
            );
        }
        list = list.child(crate::ripple::row(menu_row, &format!("row-{action}-{index}"), 8.0, t.text, 0.16));
        if action == "snooze" && snooze_fold_open {
            let mut choices: Vec<(String, Option<i64>)> = Vec::new();
            if let Some(reset) = s.nav.snooze_reset { choices.push(("Until the limit resets".into(), Some(reset + 20_000))); }
            for option in awui_view::session_groups::snooze_options(crate::wall_ms(), crate::local_offset_ms()) {
                choices.push((option.label, Some(option.until)));
            }
            choices.push(("Until a time…".into(), None));
            snooze_choices_count = choices.len();
            let rail_h = choices.len() as f32 * 32.0 + choices.len().saturating_sub(1) as f32;
            let mut group = col().key(format!("row-snooze-choices-{index}")).grow(1.0).min_w(0.0).pl(8.0).gap(1.0);
            for (choice_index, (label, until)) in choices.into_iter().enumerate() {
                let id = entry.id.clone();
                let key = format!("row-snooze-choice-{choice_index}-{index}");
                let choice = row().key(key.clone()).w_full().h(32.0).radius(8.0).px(10.0).py(6.0).gap(8.0).center_y().hover(t.active()).fill(Color::TRANSPARENT).role("menuitem").label(if busy { format!("{label}; waiting for server") } else { label.clone() }).focusable(!busy).disabled(busy).on_press(move |s: &mut State| {
                    if s.nav.busy_ids.contains(&id) { return; }
                    match until {
                        Some(at) => session_nav::snooze_until(s, &id, at),
                        None => session_nav::open_snooze_until(s, &id),
                    }
                }).child(text(label).font(menu_row_font).color(t.text_2));
                group = group.child(crate::ripple::row(choice, &key, 8.0, t.text, 0.16));
            }
            // `.menu-fold [role="group"]`: indented 22px under Snooze with a 1px hairline rail and 8px inner inset.
            list = list.child(
                row().key(format!("row-snooze-fold-{index}")).w_full().pl(22.0).pt(1.0).pb(2.0)
                    .child(
                        row().key(format!("row-snooze-group-{index}")).role("group").label("Snooze until").w_full()
                            .child(el().w(1.0).h(rail_h).fill(t.hairline()))
                            .child(group),
                    ),
            );
        }
    }
    // `Sidebar.tsx`'s `menu-list row-menu`: below the ⋯ button when it fits (or room below >= room above);
    // otherwise flipped above the whole session row (`slot-{index}`), keeping its title readable, and clamped
    // inside the sidebar list's top ceiling and the viewport with internal scrolling.
    let est_h = row_count as f32 * 32.0
        + sep_count as f32 * 9.0
        + snooze_choices_count as f32 * 32.0
        + snooze_choices_count.saturating_sub(1) as f32
        + if snooze_choices_count > 0 { 3.0 } else { 0.0 }
        + 10.0;
    if let (Some(anchor), Some(root)) = (
        // Where the window shows the row now: a plain layout read leaves the list's scroll out.
        rune::memo::window_layout_with(&format!("session-menu-anchor-{index}"), |r| r),
        rune::memo::layout_with("root", |r| r),
    ) {
        let room_below = root[1] + root[3] - (anchor[1] + anchor[3]) - 12.0;
        let row_top = anchor[1] - ((crate::appearance_ui::sidebar_row_height(s) - 2.0 - anchor[3]) / 2.0).max(0.0);
        let room_above = row_top - root[1] - 12.0;
        let ceiling = rune::memo::layout_with("sessions-list", |r| r[1] + 4.0).unwrap_or(root[1] + 8.0);
        if est_h > room_below && room_above > room_below {
            let max_h = room_above.min(row_top - 4.0 - ceiling).max(0.0);
            let h = est_h.min(max_h);
            let menu_w = rune::memo::layout_with("session-actions", |r| r[2]).unwrap_or(207.0);
            let x = (anchor[0] + anchor[2] - menu_w).clamp(root[0] + 8.0, (root[0] + root[2] - 8.0 - menu_w).max(root[0] + 8.0));
            let y = (row_top - 4.0 - h).max(ceiling);
            return list
                .max_h(max_h)
                .absolute(x, y)
                .instant_changes()
                .transition(theme::pop_down())
                .transition_motion(theme::SPRING_ANIM, rune::Anim::INSTANT)
                .transition_opacity_motion(theme::SPRING_ANIM, rune::Anim::INSTANT);
        }
    }
    crate::menus_ui::anchored(list, &format!("session-menu-anchor-{index}"), rune::Side::Bottom, rune::Align::End, 4.0, false)
}

pub fn preview(s: &State) -> Option<El> {
    let index = s.nav.hover?;
    let data = session_nav::hover_card(s)?;
    let t = &s.theme;
    // Where the window shows the row now: a plain layout read leaves the list's scroll out, and in a scrolled
    // list the card then opened that far below the row under the pointer.
    let [x, y, width, height] = rune::memo::window_layout_with(&format!("session-menu-anchor-{index}"), |r| r)?;
    // The menu button is inset and centered on the row; preview beside the row, not beside the button.
    let inset = crate::sidebar_ui::SESSION_ROW_INSET;
    let row_top = y - (crate::appearance_ui::sidebar_row_height(s) - 2.0 - height) / 2.0;
    let row_right = x + width + inset;
    let root = rune::memo::layout_with("root", |r| r).unwrap_or([0.0, 0.0, 1280.0, 800.0]);
    let w = (root[2] - 16.0).clamp(0.0, 300.0);
    let mut card = col().key("session-preview-card").w(w).self_start().radius(12.0).px(12.0).py(10.0).gap(5.0).fill(t.dock()).border(1.0, t.hairline_strong()).role("tooltip").label(format!("Preview of {}", data.title)).hover_passes_below()
        // `session-card`'s `fade-in 0.14s ease-out`; the web unmounts it at once.
        .transition(Transition::opacity()).transition_motion(rune::Curve::tween(0.14, rune::Easing::EASE_OUT), rune::Anim::INSTANT)
        .child(text(data.title).font(theme::row_title()).color(t.text).truncate())
        // The agent's status sentence wraps inside the card like the web's `session-card-status` block.
        .child(text(data.subtitle).font(theme::label()).color(t.accent).wrap());
    if let Some(turns) = data.turns { card = card.child(text(turns).font(theme::label()).color(t.muted)); }
    if let Some(model) = data.model { card = card.child(text(model).font(theme::label()).color(t.muted).truncate()); }
    if let Some(provenance) = data.provenance { card = card.child(text(provenance).font(theme::small()).color(t.muted).wrap()); }
    card = card.child(text(data.line.unwrap_or_else(|| "Loading…".into())).font(theme::small()).color(t.text_2).wrap());
    for file in data.files.into_iter().take(4) { card = card.child(text(file).font(theme::mono()).color(t.muted).truncate()); }
    // Placed by hand at the anchor row's measured rect, not anchored_fit: an anchored surface repositions
    // outside layout, so it cuts between rows. The glide rides an invisible shim's frame only, and the shim
    // never changes size (tall enough for the tallest card, since children clip to it): the card's own height
    // snaps when the preview lands instead of scaling through a frame change (the zoom). Neither shim nor
    // card takes the pointer (the web card is `pointer-events: none`), so resting on the card's edge cannot
    // steal the row's hover.
    let last = rune::memo::layout_with("session-preview-card", |r| r).unwrap_or([0.0, 0.0, w, 120.0]);
    let mut left = row_right + 8.0;
    if left + w > root[0] + root[2] - 8.0 {
        let row_left = rune::memo::layout_with("sidebar", |r| r[0]).unwrap_or(root[0]);
        left = (row_left - 8.0 - w).max(root[0] + 8.0);
    }
    let y = row_top.clamp(root[1] + 8.0, (root[1] + root[3] - 8.0 - last[3]).max(root[1] + 8.0));
    Some(el().key("session-preview").absolute(left, y).w(w).h(360.0).hover_passes_below().frame_motion(rune::Curve::tween(0.22, theme::EASE_OUT)).child(card))
}

pub fn bulk_bar(s: &State) -> Option<El> {
    if !s.nav.selecting { return None; }
    let t = &s.theme;
    let count = s.nav.selection.len();
    // Fully round action chips inside a rounded bar (DESIGN.md: rounded over square).
    let action = |key: &'static str, name: &'static str, press: fn(&mut State)| row().key(key).h(28.0).px(10.0).radius(14.0).center_y().role("button").label(name).focusable(true).fill(t.hover()).hover(t.active()).motion(theme::SPRING).on_press(press).child(text(name).font(theme::label()).color(t.text));
    // The web's selection bar wraps (`flex-wrap`): count, then chips, spilling to a second line at
    // sidebar width rather than clipping the last chip at the bar's edge.
    Some(row().key("session-bulk-bar").w_full().min_h(44.0).px(12.0).py(8.0).gap(6.0).center_y().flex_wrap().radius(12.0).role("toolbar").label(format!("{count} sessions selected")).fill(t.surface_2).child(text(format!("{count} selected")).font(theme::label()).color(t.text))
        .child(action("bulk-read", "Read", |s| session_nav::bulk_mark_read(s)))
        .child(action("bulk-pin", "Pin", |s| session_nav::mark_selected(s, "pin")))
        .child(action("bulk-snooze", "Snooze an hour", |s| session_nav::mark_selected(s, "snooze-hour")))
        .child(action("bulk-archive", "Archive", |s| session_nav::mark_selected(s, "archive"))))
}
