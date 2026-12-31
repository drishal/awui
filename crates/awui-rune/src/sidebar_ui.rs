//! The left column: the inbox as `unified-navigation.css` draws it. A header (the agent, new chat,
//! collapse), the search field with its view menu, then one virtual list of section heads (the web's unified inbox:
//! Pinned, Needs you, Working, Done, Idle, Snoozed; `inbox.rs`) and session rows, and the footer.
//!
//! A row is two lines: the title at 14 / 500, and under it the project's badge (a letter on a hue the
//! name picks), the project, and at the end the age, or the state when it is not idle: a turning mark
//! and "Working", or the amber dot of "needs you". The open row takes a wash and a 2 px accent rule on
//! its left edge. The list is one roving focus group, so 300 rows are one Tab stop.

use rune::{El, GrowthSpec, ScrollSpec, col, el, row, text};

use crate::inbox::{SECTIONS, Section};
use crate::session_nav::ListItem;
use crate::unified_sidebar;
use crate::theme;
#[path = "sidebar_view_ui.rs"]
mod views;
pub(crate) use views::{SESSION_ROW_INSET, row_height, session_row, session_row_after};
use views::{date_head, day_head, project_head, show_more, tail};
pub(crate) use views::harness_hue;
use crate::ui::{SIDEBAR_W, hairline, icon, icon_button, icons};
use crate::State;

/// The same size constraints as SidebarResizer.tsx, from the shared `awui-view::sidebar_layout` model.
pub(crate) fn sidebar_max(window_w: f32) -> f32 { awui_view::sidebar_layout::sidebar_max(window_w as f64) as f32 }
pub(crate) fn clamp_sidebar_width(width: f32, window_w: f32) -> f32 { awui_view::sidebar_layout::clamp_sidebar(width as f64, window_w as f64) as f32 }
pub(crate) fn sidebar_width(s: &State, window_w: f32) -> f32 { s.sidebar_width.map_or(SIDEBAR_W, |width| clamp_sidebar_width(width, window_w)) }



const ROW_H: f32 = 56.0;
pub(crate) const HEAD_H: f32 = 32.0;

/// The full sidebar's resizer: pure browser-equivalent bounds, not a fixed 292 pane.
fn sidebar_resizer(s: &State, drawn_width: f32, root_w: f32) -> El {
    let t = &s.theme;
    let width = sidebar_width(s, root_w);
    el().key("sidebar-resizer")
        .absolute(drawn_width - 4.0, 0.0)
        .instant_changes()
        .w(8.0)
        .h_full()
        .role("separator")
        .label("Resize sidebar")
        .focusable(true)
        .cursor(rune::Cursor::ResizeColumn)
        .range_value(width as f64, 236.0, sidebar_max(root_w) as f64)
        .hover(t.accent.alpha(0.10))
        .focus_fill(t.accent.alpha(0.16))
        .no_focus_ring()
        .child(el().absolute(2.0, 0.0).w(1.0).h_full().fill(t.hairline()))
        .on_drag(move |s: &mut State, d: &mut rune::Drag, tx: &mut rune::Tx| {
            tx.instant();
            match d.phase {
                rune::Phase::Down => {
                    if d.clicks >= 2 { s.set_sidebar_width(None, true); }
                    d.data = sidebar_width(s, root_w);
                }
                _ => {
                    if d.dx == 0.0 { return; }
                    let next = clamp_sidebar_width(d.data + d.dx, root_w);
                    s.set_sidebar_width(Some(next), matches!(d.phase, rune::Phase::Up));
                }
            }
        })

        .on_key(|s: &mut State, key: &rune::KeyEvent, tx: &mut rune::Tx| {
            tx.instant();
            let name = match key.key {
                rune::Key::Left => "ArrowLeft",
                rune::Key::Right => "ArrowRight",
                rune::Key::Home => "Home",
                rune::Key::End => "End",
                rune::Key::Enter => "Enter",
                _ => return false,
            };
            let root_w = crate::ui::window_width();
            let Some(next) = awui_view::sidebar_layout::sidebar_key(name, sidebar_width(s, root_w) as f64, root_w as f64, key.mods.shift) else { return false };
            if name == "Enter" { s.set_sidebar_width(None, true); } else { s.set_sidebar_width(Some(clamp_sidebar_width(next as f32, root_w)), true); }
            true
        })
}

/// The sidebar at a given width: its own 292 px inline, the phone drawer's `min(88vw, 340px)` as a sheet.
pub fn sidebar_at(s: &State, width: f32) -> El {
    let t = &s.theme;
    let head = row()
        .key("sidebar-head")
        .w_full()
        .h(40.0)
        .gap(2.0)
        .center_y()
        .child(if s.team.sidebar { team_back(s) } else { agent_chip(s) })
        .child(el().grow(1.0))
        .child(if unified_sidebar::enabled(s) { el() } else { icon_button("new-chat-button", icons::PLUS, "New chat", t.text_2, t).on_press(|s: &mut State| s.show_start()) })
        .child(if crate::ui::narrow() {
            icon_button("drawer-close", icons::X, "Close menu", t.muted, t).on_press(|s: &mut State, tx: &mut rune::Tx| { s.drawer_open = false; s.sidebar_pref = None; tx.return_focus("drawer-open", true); })
        } else {
            icon_button("collapse-sidebar", icons::SIDEBAR, "Collapse sidebar", t.muted, t).on_press(|s: &mut State, tx: &mut rune::Tx| s.toggle_sidebar(tx))
        });

    // Unified sessions (Settings → This device) replaces the grouped navigation with the one

    // inbox list: no view menu, since there is one view.
    let unified = unified_sidebar::enabled(s);
    let search = if unified { el() } else { crate::classic_sidebar::search(s) };
    let top = if unified { unified_sidebar::navigation(s) } else { el() };
    // One pass over every session per rebuild: the header's count and the list's rows share it.
    let sections = unified.then(|| unified_sidebar::sections(s));
    let heading = if unified && !s.nav.selecting { unified_sidebar::head_tools_with(s, sections.as_ref().expect("unified sections")) } else { el() };
    let empty = if unified && s.rows.is_empty() { unified_sidebar::empty(s) } else { el() };

    // One virtual list holds the heads and the rows together, so a folded section keeps its head. It is one
    // roving focus group (`focus_group`): Tab lands on the list once and the arrows walk it, which is what keeps
    // 300 rows from being 300 Tab stops.
    let mut classic_list_empty = false;
    let list = if unified {
        unified_list(s, sections.expect("unified sections"))
    } else if s.team.sidebar {
        classic_list_empty = crate::session_nav::items(s).is_empty();
        crate::team_ui::sidebar(s)
    } else {
        // The list is computed once per view and shared by the row callbacks. `items` walks every session the server
        // listed (dates parsed, titles flattened, rows rebuilt), and layout calls the height callback for every item and
        // the key and build callbacks for every row shown: calling `items` in each one cost dozens of full passes a frame.
        // The element tree is rebuilt whenever state changes, so the captured list always matches the `&State` passed in.
        let model = crate::session_nav::sidebar_model(s);
        let items = std::rc::Rc::new(model.items);
        let count = items.len();
        classic_list_empty = count == 0;
        let counts = model.counts;
        let tail_rows = [counts.snoozed, counts.settled, counts.archived].into_iter().filter(|count| *count > 0).count();
        let (key_items, build_items, height_items) = (items.clone(), items.clone(), items);
        let (compact, row_h) = (crate::appearance_ui::sidebar_compact(s), crate::appearance_ui::sidebar_row_height(s));
        col().key("sessions-list").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).child(
            col()
                .key("sessions-rows")
                .w_full()
                .growth(GrowthSpec::default())
                .role("list")
                .label("Sessions")
                .focus_group()
                .virtual_rows(
                    count,
                    crate::appearance_ui::sidebar_row_height(s),
                    move |_: &State, i| match key_items.get(i) {
                        Some(ListItem::Group(group, _)) => format!("head-{group}").into(),
                        Some(ListItem::Session(row)) => format!("session-{row}").into(),
                        Some(ListItem::Project { id, .. }) => format!("project-{id}").into(),
                        Some(ListItem::ProjectDate(label)) => format!("project-date-{label}").into(),
                        Some(ListItem::RecentDivider { key, .. }) => format!("date-{key}").into(),
                        Some(ListItem::ShowMore(_)) | Some(ListItem::ProjectMore(_)) => "recent-more".into(),
                        Some(ListItem::Tail) => "recent-tail".into(),
                        None => format!("none-{i}").into(),
                    },
                    move |s: &State, i| match build_items.get(i).cloned() {
                        Some(ListItem::Group(group, count)) => section_head(s, i, group, count),
                        Some(ListItem::Session(row)) => {
                            let workspace = |row: usize| s.rows.get(row).and_then(|r| r.detail.as_ref()).map(|d| d.workspace_id.as_str());
                            let same = i.checked_sub(1).and_then(|above| match build_items.get(above) { Some(ListItem::Session(above)) => Some(*above), _ => None })
                                .is_some_and(|above| workspace(above).is_some() && workspace(above) == workspace(row));
                            session_row_after(s, i, row, same)
                        }
                        Some(ListItem::Project { id, count, current, .. }) => project_head(s, &id, count, current),
                        Some(ListItem::ProjectDate(label)) => views::project_date_head(s, label),
                        Some(ListItem::RecentDivider { key, label, count, shown, folded }) => if compact { day_head(s, key, label, count, shown, folded) } else { date_head(s, label, count, shown) },
                        Some(ListItem::ProjectMore(count)) | Some(ListItem::ShowMore(count)) => show_more(s, count),
                        Some(ListItem::Tail) => tail(s, &counts),
                        None => el(),
                    },
                )
                .virtual_row_heights(move |_: &State, i| match height_items.get(i) {
                    Some(ListItem::Session(_)) => row_h,
                    Some(ListItem::Tail) => tail_rows as f32 * 28.0,
                    Some(_) => HEAD_H,
                    None => 0.0,
                }),
        )
    };
    let footer = row()
        .key("sidebar-foot")
        .w_full()
        .h(36.0)
        .gap(4.0)
        .center_y()
        .child(
            row()
                .key("usage")
                .role("button")
                .label("Usage")
                .focusable(true)
                .h(30.0)
                .px(8.0)
                .gap(8.0)
                .radius(8.0)
                .center_y()
                .hover(t.hover())
                .on_press(|s: &mut State| s.open_usage())
                .child(icon("usage-glyph", icons::GAUGE, 14.0, t.muted))
                .child(text("Usage").font(theme::small()).color(t.muted)),
        )
        .children(crate::remote_ui::presence(s))
        .child(el().grow(1.0))
        .child(crate::theme_menu::trigger(s, "themes"))
        .child(icon_button("settings", icons::SETTINGS, "Settings", t.muted, t).on_press(|s: &mut State| s.open_settings()));

    let mut shell = col()
        .key("sidebar")
        .w(width)
        .h_full()
        .fill(t.surface)
        .px(12.0)
        .pt(8.0)
        .pb(8.0)
        .gap(8.0)
        .child(head);
    if unified {
        // The unified list keeps its own sequence: navigation, head tools, the bulk bar when selecting, the list.
        shell = shell
            .child(search)
            .child(top)
            .children(crate::open_chats_ui::section(s))
            .child(heading)
            .child(if let Some(bar) = crate::browse_ui::bulk_bar(s) { bar } else { el() })
            .child(list)
            .child(empty);
    } else {
        // Classic navigation adds nothing between search and list when it has nothing to show: an empty
        // placeholder in the column still costs a gap, which read as an empty band above "Yesterday".
        shell = shell.children(crate::open_chats_ui::section(s)).child(search);
        if !s.nav.query.text.trim().is_empty() && classic_list_empty {
            shell = shell.child(crate::classic_sidebar::empty(s));
        }
        if let Some(bar) = crate::browse_ui::bulk_bar(s) {
            shell = shell.child(bar);
        }
        shell = shell.child(list);
    }
    shell
        .child(hairline(t))
        .child(footer)
        .on_focus_within_change(|s: &mut State, within, _tx: &mut rune::Tx| {
            s.nav.unified_focus = within && unified_sidebar::enabled(s) && !s.team.sidebar;
        })
}

/// The handle on the sidebar's right edge, a sibling of the frame so keyboard focus survives a width change.
pub(crate) fn sidebar_resizer_at(s: &State, width: f32) -> El {
    sidebar_resizer(s, width, crate::ui::window_width())
}

/// A harness's own logo in its ink, as the web's switcher and its menu draw it.
fn harness_mark(s: &State, id: &str, key: &str) -> El {
    let ink = theme::srgb_mix(harness_hue(s, id), s.theme.text, 0.20);
    match s.harnesses.iter().find(|harness| harness.id == id) {
        Some(harness) => crate::start_extras_ui::harness_mark_el(harness, 16.0, ink, key),
        None => crate::start_extras_ui::fallback_mark_el(16.0, ink, key),
    }
}

/// The agent this window talks to, with the switcher's chevron: a mark and a name.
fn agent_chip(s: &State) -> El {
    let t = &s.theme;
    if unified_sidebar::enabled(s) {
        return row().key("agent-app").h(30.0).px(8.0).center_y().child(text("awui").font(rune::TextStyle::new(14.0, 650.0).lh(20.0)).color(t.text));
    }
    let name = s.harnesses.iter().find(|h| h.id == s.nav.harness).map(|h| h.display_name.clone()).unwrap_or_else(|| crate::inbox::harness_name(&s.nav.harness).to_string());
    let chip = row()
        .key("agent-switch")
        .h(32.0)
        .px(8.0)
        .gap(7.0)
        .radius(8.0)
        .center_y()
        .child(harness_mark(s, &s.nav.harness, "agent-mark"))
        .child(text(name.clone()).font(theme::title()).color(t.text).truncate())
        .child(icon("agent-chevron", icons::CHEVRON_DOWN, 12.0, t.muted));
    if harnesses(s).len() == 1 {
        return chip.role("text").label(format!("Harness: {name}"));
    }
    chip.role("button")
        .label(format!("Harness: {name}"))
        .description("Filters the list; new chats start with this agent.")
        .expanded(s.nav.harness_menu)
        .focusable(true)
        .hover(t.hover())
        .on_press(|s: &mut State| s.nav.harness_menu = !s.nav.harness_menu)
}

/// Scope the classic list and new chat to one harness, as the web's HarnessMenu does.
pub(crate) fn harness_menu(s: &State) -> El {
    let t = &s.theme;
    let mut menu = crate::menus_ui::popup(t, "sidebar-harness-menu", "agent-switch", 252.0)
        .role("listbox").label("Harness").focus_group()
        .child(col().key("harness-menu-title").w_full().px(10.0).py(6.0).gap(4.0)
            .child(text("Harness").font(theme::heading()).color(t.text))
            .child(text("Filters the list; new chats start with this agent.").font(theme::subline()).color(t.muted).wrap()));
    for harness in harnesses(s).into_iter().filter(|h| h.enabled != Some(false)) {
        let id = harness.id.clone();
        let reason = if !harness.available { harness.reason.clone().unwrap_or_else(|| "Not available".into()) } else { String::new() };
        let note = if reason.is_empty() { harness.version.clone().unwrap_or_default() } else { reason };
        let pick = id.clone();
        menu = menu.child(row().key(format!("harness-option-{id}")).role("option").label(harness.display_name.clone()).description(note.clone())
            .w_full().h(36.0).px(10.0).gap(8.0).radius(8.0).center_y().focusable(harness.available).disabled(!harness.available)
            .fill(if id == s.nav.harness { t.accent.alpha(0.14) } else { rune::Color::TRANSPARENT }).hover(if harness.available { t.hover() } else { rune::Color::TRANSPARENT })
            .focus_selected(id == s.nav.harness).on_press(move |s: &mut State| { if harness.available { crate::session_nav::choose_harness(s, &pick); } })
            .child(harness_mark(s, &id, &format!("harness-option-mark-{id}")))
            .child(text(harness.display_name).font(theme::body_medium_13()).color(if id == s.nav.harness { t.accent } else { t.text }).truncate())
            .child(el().grow(1.0)).child(text(note).font(theme::label()).color(t.muted).truncate().max_w(108.0))
            .child(if id == s.nav.harness { icon("harness-check", icons::CHECK, 13.0, t.accent) } else { el() }));
    }
    // `.is-row > .harness-menu`: pop-down under its row, and `pop-down-leave` as it closes.
    crate::menus_ui::anchored(menu, "agent-switch", rune::Side::Bottom, rune::Align::Start, 8.0, true)
}

fn harnesses(s: &State) -> Vec<awui_client::HarnessStatus> {
    if s.harnesses.is_empty() { return vec![crate::start_ui::fixture_harness().clone()]; }
    s.harnesses.clone()
}

/// A section's head: its mark and name (Needs you's in the warning colour and full text, the others quiet), and the count at
/// the end.
/// Pressing it folds the section, by pointer or by Enter/Space while the roving group has the keyboard.
/// One unified-list entry: a section head (foldable ones carry their open state) or a session row index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum UnifiedItem { Project(String, usize), Head(String, usize), DoneMore(usize), Session(usize) }

/// The web's categories, all independently foldable and restored with the same client keys.
pub(crate) const UNIFIED_FOLD_KEYS: [(&str, &str); 6] = [
    ("inboxPinnedOpen", "Pinned"),
    ("inboxNeedsOpen", "Needs you"),
    ("inboxWorkingOpen", "Working"),
    ("inboxDoneOpen", "Done"),
    ("inboxIdleOpen", "Idle"),
    ("inboxSnoozedOpen", "Snoozed"),
];

/// Done and Snoozed start folded. The attention groups follow the browser's open default.
pub(crate) fn section_open(s: &State, key: &str) -> bool {
    s.prefs.value(key).as_bool().unwrap_or_else(|| !matches!(key, "inboxDoneOpen" | "inboxSnoozedOpen"))
}


pub(crate) fn unified_items(s: &State) -> Vec<UnifiedItem> {
    unified_sidebar::projected_items(s)
}



/// In Team the wordmark is a plain way back, not a harness menu.
pub(crate) fn team_back(s: &State) -> El {
    if !unified_sidebar::enabled(s) || !s.team.sidebar { return el(); }
    row().key("unified-back").h(32.0).px(8.0).gap(7.0).center_y().radius(8.0)
        .role("button").label("Back to sessions").focusable(true).hover(s.theme.hover()).motion(theme::SPRING)
        .on_press(|s: &mut State| s.team.sidebar = false)
        .child(icon("unified-back-glyph", icons::CHEVRON_LEFT, 14.0, s.theme.muted))
        .child(text("Sessions").font(theme::body_medium_13()).color(s.theme.text_2))
}

fn unified_head(s: &State, name: &str, count: usize) -> El {
    let t = &s.theme;
    let Some((pref, _)) = UNIFIED_FOLD_KEYS.iter().find(|(_, label)| *label == name) else { return el() };
    let pref = pref.to_string();
    let open = section_open(s, &pref);
    row()
        .key(format!("uhead-{name}"))
        .w_full()
        .h(HEAD_H)
        .px(10.0)
        .gap(7.0)
        .center_y()
        .role("button")
        .label(format!("{name}, {count} sessions"))
        .expanded(open)
        .focusable(true)
        .hover(t.active())
        .child(icon("unified-section-glyph", crate::inbox::SECTIONS.iter().find(|section| section.label() == name).map_or(icons::DOT, |section| section.glyph()), 14.0, if name == "Needs you" { t.warn } else { t.muted }))
        .child(text(name.to_string()).font(theme::heading()).color(t.text_2))
        .child(crate::chat_ui::turned(s, &unified_sidebar::fold_key(&pref), el()
            .size(12.0, 12.0)
            .rotate(if open { 90f32.to_radians() } else { 0.0 })
            .rotate_motion(theme::FOLD_TURN)
            .child(icon("unified-chevron", icons::CHEVRON_RIGHT, 12.0, t.muted)), 0.0, 90f32.to_radians()))
        .child(el().grow(1.0))
        .child(text(format!("{count}")).font(theme::label()).color(t.muted))
        .on_press({ let head = format!("uhead-{name}"); move |s: &mut State, tx: &mut rune::Tx| unified_sidebar::press(s, &pref, head.clone(), !open, |s| unified_sidebar::fold(s, &pref), tx) })
        .press_on_return()
        .focus_fill(t.active())
        .no_focus_ring()
}

/// One row of the drawn list: an item, or the rows a pressed head is unfurling or rolling up, as one moving body.
enum Drawn { Item(usize), Fold(String, std::ops::Range<usize>) }

fn drawn(s: &State, items: &[UnifiedItem]) -> Vec<Drawn> {
    let mut out = Vec::with_capacity(items.len());
    let mut i = 0;
    while i < items.len() {
        out.push(Drawn::Item(i));
        i += 1;
        let Some(fold) = unified_sidebar::head_id(&items[i - 1]).map(unified_sidebar::fold_key).filter(|fold| crate::fold_give::moving(s, fold)) else { continue };
        let end = items[i..].iter().position(|item| unified_sidebar::head_id(item).is_some()).map_or(items.len(), |n| i + n);
        out.push(Drawn::Fold(fold, i..end));
        i = end;
    }
    out
}

fn unified_item(s: &State, i: usize, item: &UnifiedItem) -> El {
    match item {
        UnifiedItem::Head(name, count) => unified_head(s, name, *count),
        UnifiedItem::Project(id, count) => unified_project(s, id, *count),
        UnifiedItem::DoneMore(count) => done_more(s, *count),
        UnifiedItem::Session(row) => session_row(s, i, *row),
    }
}

/// The rows under a pressed head at this frame's height, as the web's `Collapse` draws them: laid out whole, dropping from
/// under the head behind a soft moving edge. Only the rows the edge can reach (its spring's overshoot too) are built.
fn unified_fold(s: &State, fold: &str, items: &[UnifiedItem], range: std::ops::Range<usize>) -> El {
    let height = crate::fold_give::height(s, fold).unwrap_or(0.0);
    let reach = crate::fold_give::full_height(s, fold) * 1.1;
    let mut rows = col().key(format!("{fold}-rows")).w_full();
    if let Some(y) = crate::fold_give::ride(s, fold) { rows = rows.offset(0.0, y).offset_motion(rune::Spring::NONE); }
    let mut top = 0.0;
    for i in range {
        if top > reach { break; }
        top += unified_sidebar::item_height(s, &items[i]);
        rows = rows.child(unified_item(s, i, &items[i]));
    }
    let mut body = col().key(fold.to_string()).w_full().h(height).clip_rounded(0.0);
    if let Some(edge) = crate::fold_give::fill(s, fold, height) { body = body.mask_fade_y(0.0, edge); }
    if crate::fold_give::shutting(s, fold) { body = body.inert(); }
    body.child(rows)
}

/// The unified list in the classic list's own frame: one roving-focus virtual list of heads and rows.
fn unified_list(s: &State, sections: awui_view::unified_navigation::InboxSections) -> El {
    // Computed once per view and shared by the row callbacks, as the classic list does: `projected_items` walks every session.
    let items = std::rc::Rc::new(unified_sidebar::projected_items_with(s, sections));
    let rows = std::rc::Rc::new(drawn(s, &items));
    let count = rows.len();
    let (key_items, build_items, key_rows) = (items.clone(), items, rows.clone());
    col().key("sessions-list").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).child(
        col()
            .key("unified-rows")
            .w_full()
            .growth(crate::fold_give::growth(s))
            .role("list")
            .label("Sessions")
            .focus_group()
            .virtual_rows(
                count,
                ROW_H,
                move |s: &State, i| match key_rows.get(i) {
                    Some(Drawn::Fold(fold, _)) => fold.clone().into(),
                    Some(Drawn::Item(at)) => match &key_items[*at] {
                        UnifiedItem::Head(name, ..) => format!("uhead-{name}").into(),
                        UnifiedItem::Project(id, _) => format!("uproject-{id}").into(),
                        UnifiedItem::DoneMore(_) => "unified-done-more".into(),
                        UnifiedItem::Session(row) => s.rows.get(*row).map_or_else(|| format!("session-missing-{row}"), |session| format!("session-{}", session.id)).into(),
                    },
                    None => format!("none-{i}").into(),
                },
                move |s: &State, i| match rows.get(i) {
                    Some(Drawn::Fold(fold, range)) => crate::fold_give::riding(s, unified_fold(s, fold, &build_items, range.clone())),
                    Some(Drawn::Item(at)) => crate::fold_give::riding(s, unified_item(s, *at, &build_items[*at])),
                    None => el(),
                },
            ),
    )
}

fn unified_project(s: &State, id: &str, count: usize) -> El {
    let t = &s.theme;
    let open = !s.nav.project_folds.contains(id);
    let id = id.to_string();
    let name = s.sessions.workspaces.iter().find(|w| w.id == id).map_or_else(|| id.to_string(), |w| w.name.clone());
    let fold_id = id.to_string();
    row().key(format!("uproject-{id}")).role("button").label(format!("{name}, {count} sessions")).w_full().h(HEAD_H).px(10.0).gap(7.0).center_y().expanded(open).focusable(true).hover(t.active())
        .on_press(move |s: &mut State, tx: &mut rune::Tx| unified_sidebar::press(s, &fold_id, format!("uproject-{fold_id}"), !open, |s| unified_sidebar::toggle_project(s, &fold_id), tx))
        .child(views::project_badge(s, &id, &name, 14.0, 3.5, rune::TextStyle::new(9.0, 700.0).lh(12.0)))
        .child(text(name).font(theme::heading()).color(t.text_2))
        .child(crate::chat_ui::turned(s, &unified_sidebar::fold_key(&id), el().w(12.0).rotate(if open { 90f32.to_radians() } else { 0.0 }).rotate_motion(theme::FOLD_TURN).child(icon("unified-project-chevron", icons::CHEVRON_RIGHT, 12.0, t.muted)), 0.0, 90f32.to_radians()))
        .child(el().grow(1.0))
        .child(text(count.to_string()).font(theme::label()).color(t.muted))
}

fn done_more(s: &State, count: usize) -> El {
    row().key("unified-done-more").role("button").label(format!("Show {count} more done")).w_full().h(32.0).px(10.0).center_y().focusable(true)
        .hover(s.theme.active()).on_press(|s: &mut State| s.done_limit = s.done_limit.saturating_add(unified_sidebar::DONE_STEP))
        .child(text(format!("Show {count} more done")).font(theme::label()).color(s.theme.accent))
}

fn section_head(s: &State, i: usize, group: usize, count: usize) -> El {
    let t = &s.theme;
    let section = SECTIONS.get(group).copied().unwrap_or(Section::Idle);
    let name = section.label();
    let folded = s.folded.get(group).copied().unwrap_or(false);
    let needs = section == Section::Needs;
    let mut r = row()
        .key(format!("group-{i}"))
        .w_full()
        .h(HEAD_H)
        .px(8.0)
        .gap(7.0)
        .center_y()
        .role("button")
        .label(format!("{name}, {count} sessions"))
        .expanded(!folded)
        .focusable(true)
        // A list item draws no default ring (Rune keeps it for controls outside lists), so the head states
        // its keyboard focus as a fill; a ring would be clipped to the head's edges by the scroller.
        .focus_fill(t.active())
        .no_focus_ring();
    r = r.child(icon("section-mark", section.glyph(), 14.0, if needs { t.warn } else { t.muted }));
    r.child(text(name).font(theme::heading()).color(if needs { t.text } else { t.text_2 }))
        .child(el().grow(1.0))
        .child(text(format!("{count}")).font(theme::label()).color(t.muted))
        .child(
            el()
                .size(12.0, 12.0)
                .rotate(if folded { 0.0 } else { 90f32.to_radians() })
                .rotate_motion(theme::FOLD_TURN)
                .child(icon("group-chevron", icons::CHEVRON_RIGHT, 12.0, t.faint())),
        )
        .on_press(move |s: &mut State| s.toggle_fold(group))
}
