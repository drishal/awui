//! The agent dashboard (`Dashboard.tsx`, `dashboard.css`): every unarchived session across
//! projects, and Board's rooms beside them, in three columns — Needs you, Working, Done —
//! from the same overview the sidebar draws. A session card previews the session's last
//! answer (the shared bounded preview read, eager for the first eight per column and on
//! hover after that), names its project and harness mark, shows the line its agent set,
//! badges its project's pull request, and nests the delegated children running under it.
//! Filters narrow by project, by bot and by pull-request state; each project's pull
//! request is read once per opening (up to eight projects, as the web reads them).

use std::collections::BTreeMap;
use std::sync::mpsc::Receiver;

use awui_view::dashboard::{
    BOARD_EMPTY, BoardCard, BoardColumn, BoardOptions, PullRequestShape, RoomSummary, board_bots, board_cards, board_projects,
    board_rooms, card_title, child_host, pr_badge, pr_state_of,
};
use awui_view::session_groups::ProjectSession;
use rune::{Align, Color, El, ScrollSpec, Side, Transition, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize};

use crate::theme::{self, Theme};
use crate::ui::{hairline, icon, icon_button, icons, pill};
use crate::State;

/// How many cards fetch a preview on opening, per column (`EAGER_PREVIEWS` in Dashboard.tsx).
const EAGER_PREVIEWS: usize = 8;
/// How many projects' pull requests one opening reads (`Dashboard.tsx`'s slice).
const PR_PROJECTS: usize = 8;

/// Which filter's menu stands open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterKind {
    Project,
    Bot,
    Pr,
}

impl FilterKind {
    fn anchor(self) -> &'static str {
        match self {
            FilterKind::Project => "dashboard-filter-project",
            FilterKind::Bot => "dashboard-filter-bot",
            FilterKind::Pr => "dashboard-filter-pr",
        }
    }
    fn word(self) -> &'static str {
        match self {
            FilterKind::Project => "Project",
            FilterKind::Bot => "Bot",
            FilterKind::Pr => "Pull request",
        }
    }
}

/// What the board keeps: open, the three filters, each read project's pull request, and
/// the PR read in flight (one worker, one seq: a reopened board never takes a late answer).
#[derive(Default)]
pub struct DashboardState {
    pub open: bool,
    pub project: String,
    pub bot: String,
    pub pr: String,
    pub prs: BTreeMap<String, Option<PullRequestShape>>,
    pub prs_read: bool,
    pub filter_menu: Option<FilterKind>,
    rx: Option<Receiver<(u64, Vec<(String, Option<PullRequestShape>)>)>>,
    seq: u64,
}

fn client(s: &State) -> Option<awui_client::Client> {
    s.base.clone().and_then(|base| awui_client::Client::new(&base).ok())
}

/// Open the board fresh, as the web mounts it: filters reset, each project's pull request
/// read once, and the rooms/bots read when they have not arrived yet. With no server
/// behind the window there is nothing to read, and the board says so by its empty states.
pub fn open(s: &mut State) {
    s.dashboard = DashboardState { open: true, pr: "any".into(), ..Default::default() };
    s.draft.focused = false;
    if s.team.bots.is_none() || s.team.rooms.is_none() {
        crate::team_ui::refresh(s);
    }
    let Some(client) = client(s) else {
        s.dashboard.prs_read = true;
        return;
    };
    let wanted: Vec<String> = board_projects(&s.sessions).into_iter().take(PR_PROJECTS).map(|p| p.workspace.id).collect();
    s.dashboard.seq = s.dashboard.seq.wrapping_add(1);
    let seq = s.dashboard.seq;
    let (tx, rx) = std::sync::mpsc::channel();
    s.dashboard.rx = Some(rx);
    std::thread::spawn(move || {
        let read = wanted
            .iter()
            .map(|id| {
                let pr = client.github_pr(id).ok().flatten().map(|pr| {
                    let state = match &pr.state {
                        awui_api::PullRequestState::Open => "OPEN".to_string(),
                        awui_api::PullRequestState::Closed => "CLOSED".to_string(),
                        awui_api::PullRequestState::Merged => "MERGED".to_string(),
                        awui_api::PullRequestState::Other(other) => other.clone(),
                    };
                    PullRequestShape { url: pr.url, title: pr.title, state, is_draft: pr.is_draft }
                });
                (id.clone(), pr)
            })
            .collect();
        let _ = tx.send((seq, read));
    });
}

/// Close the board and hand the composer its focus back.
pub fn close(s: &mut State) {
    s.dashboard.open = false;
    s.dashboard.filter_menu = None;
    s.draft.focused = true;
}

/// Fold the PR read in when it lands, and keep the eager previews asked for while the
/// board stands (the shared preview cache refuses repeats, hovered or eager).
pub fn poll(s: &mut State, tx: &mut rune::Tx) -> bool {
    let mut changed = false;
    if let Some(rx) = &s.dashboard.rx {
        match rx.try_recv() {
            Ok((seq, read)) if seq == s.dashboard.seq => {
                s.dashboard.prs = read.into_iter().collect();
                s.dashboard.prs_read = true;
                s.dashboard.rx = None;
                changed = true;
            }
            Ok(_) => changed = true,
            Err(_) => tx.wake_after(std::time::Duration::from_millis(16)),
        }
    }
    if s.dashboard.open {
        let cards = board_cards(&s.sessions, &options(s));
        for column in [&cards.needs, &cards.working, &cards.done] {
            for card in column.iter().take(EAGER_PREVIEWS) {
                queue_preview(s, &card.session.id);
            }
        }
        changed = true;
    }
    changed
}

/// Ask the shared preview cache for one session by id (through its sidebar row, the one
/// reader the hover card uses), without leaving a sidebar hover standing behind the board.
fn queue_preview(s: &mut State, session_id: &str) {
    let Some(index) = s.rows.iter().position(|row| row.id == session_id) else { return };
    crate::session_nav::queue_preview(s, index);
    s.nav.hover = None;
}

fn options(s: &State) -> BoardOptions {
    let d = &s.dashboard;
    BoardOptions {
        project: (!d.project.is_empty()).then(|| d.project.clone()),
        bot: (!d.bot.is_empty()).then(|| d.bot.clone()),
        pr: Some(d.pr.clone()),
        pr_states: d.prs.iter().map(|(id, pr)| (id.clone(), pr_state_of(pr.as_ref()))).collect(),
    }
}

fn unarchived(s: &State) -> usize {
    s.sessions.sessions.iter().filter(|session| session.archived != Some(true)).count()
}

/// The Project filter's choices: every project with its count, as the web words them.
fn project_options(s: &State) -> Vec<(String, String)> {
    let mut out = vec![(String::new(), format!("Every project ({})", unarchived(s)))];
    out.extend(board_projects(&s.sessions).iter().map(|p| (p.workspace.id.clone(), format!("{} ({})", p.workspace.name, p.count))));
    out
}

/// The Bot filter's choices: every bot with the threads it started, most first.
fn bot_options(s: &State) -> Vec<(String, String)> {
    let mut out = vec![(String::new(), format!("Every bot ({})", unarchived(s)))];
    out.extend(board_bots(&s.sessions, s.team.bots.as_deref()).iter().map(|b| (b.id.clone(), format!("{} ({})", b.name, b.count))));
    out
}

fn pr_options() -> Vec<(String, String)> {
    awui_view::dashboard::PR_FILTER_LABELS.iter().map(|(value, label)| (value.to_string(), label.to_string())).collect()
}

fn current_words(s: &State, kind: FilterKind) -> String {
    let d = &s.dashboard;
    let chosen = match kind {
        FilterKind::Project => &d.project,
        FilterKind::Bot => &d.bot,
        FilterKind::Pr => &d.pr,
    };
    let options = match kind {
        FilterKind::Project => project_options(s),
        FilterKind::Bot => bot_options(s),
        FilterKind::Pr => pr_options(),
    };
    options.iter().find(|(value, _)| value == chosen).map_or_else(|| options.first().map_or_default(|(_, label)| label.clone()), |(_, label)| label.clone())
}

fn toggle_filter(s: &mut State, kind: FilterKind) {
    s.dashboard.filter_menu = if s.dashboard.filter_menu == Some(kind) { None } else { Some(kind) };
}

/// The open filter's menu, anchored under its pill (the web Select's popover): current
/// choice checked, a pick closes it. Pushed onto the overlay layer from `ui::view`.
pub fn menus(s: &State, layer: &mut Vec<El>, window: (f32, f32)) {
    let Some(kind) = s.dashboard.filter_menu else { return };
    let t = &s.theme;
    let width = (window.0 - 24.0).clamp(200.0, 300.0);
    let mut menu = col()
        .key("dashboard-filter-menu")
        .anchored(kind.anchor().to_string(), Side::Bottom, Align::Start, 6.0)
        .w(width)
        .max_h((window.1 * 0.55).min(420.0))
        .padding(6.0)
        .gap(2.0)
        .radius(14.0)
        .fill(t.raised())
        .border(1.0, t.hairline())
        .shadow(16.0, 28.0, t.bg.alpha(0.55))
        .scroll(ScrollSpec { stick_bottom: false })
        .on_escape(|s: &mut State, _tx: &mut rune::Tx| s.close_pops())
        .transition(Transition::scale(0.96).combined(Transition::opacity()))
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE);
    let options = match kind {
        FilterKind::Project => project_options(s),
        FilterKind::Bot => bot_options(s),
        FilterKind::Pr => pr_options(),
    };
    let chosen = match kind {
        FilterKind::Project => s.dashboard.project.clone(),
        FilterKind::Bot => s.dashboard.bot.clone(),
        FilterKind::Pr => s.dashboard.pr.clone(),
    };
    for (i, (value, label)) in options.iter().enumerate() {
        let value = value.clone();
        menu = menu.child(crate::menus_ui::item(
            t,
            format!("dashboard-filter-{kind:?}-{i}").to_lowercase(),
            label,
            "",
            *value == chosen,
            move |s: &mut State| {
                match kind {
                    FilterKind::Project => s.dashboard.project = value.clone(),
                    FilterKind::Bot => s.dashboard.bot = value.clone(),
                    FilterKind::Pr => s.dashboard.pr = value.clone(),
                }
                s.dashboard.filter_menu = None;
            },
        ));
    }
    layer.push(menu);
}

fn harness_ink(s: &State, harness_id: &str) -> Color {
    s.harnesses.iter().find(|h| h.id == harness_id).map_or(s.theme.muted, |h| crate::harness_mark::accent(&s.theme, &h.accent))
}

fn harness_name(s: &State, harness_id: &str) -> String {
    s.harnesses.iter().find(|h| h.id == harness_id).map_or_else(|| crate::inbox::harness_name(harness_id).to_string(), |h| h.display_name.clone())
}

/// The harness dot a card title leads with (the web's `harness-dot`): a small disc in the
/// harness's own hue, named for the harness.
fn dot(s: &State, key: &str, harness_id: &str) -> El {
    el()
        .key(key.to_string())
        .size(8.0, 8.0)
        .radius(4.0)
        .fill(harness_ink(s, harness_id))
        .role("img")
        .label(harness_name(s, harness_id))
}

fn ago_words(at: f64) -> String {
    if at > 0.0 { awui_view::words::ago(at, crate::wall_ms()) } else { String::new() }
}

fn flag(t: &Theme, key: &str, words: &str, needs: bool) -> El {
    // The web's `.dashboard-flag`: a quiet chip on the second surface, the warn ink when
    // it is the person's to answer.
    row()
        .key(key.to_string())
        .h(20.0)
        .px(5.0)
        .radius(6.0)
        .fill(t.surface_2)
        .center()
        .child(text(words.to_string()).font(theme::label()).color(if needs { t.warn } else { t.muted }))
}

/// One session card: its opening press carries title, meta, status line and preview;
/// the PR badge and the nested delegated children are the card's own rows under it.
fn session_card(s: &State, card: &BoardCard, project_name: &str) -> El {
    let t = &s.theme;
    let session = &card.session;
    let title = card_title(session);
    let mut meta = row().key(format!("dashboard-card-meta-{}", session.id)).w_full().gap(10.0).flex_wrap().center_y();
    if !project_name.is_empty() {
        meta = meta.child(text(project_name.to_string()).font(theme::label()).color(t.muted));
    }
    if let Some(model) = awui_view::team::bot_of(session, s.team.bots.as_deref()).and_then(|bot| bot.model) {
        meta = meta.child(text(awui_view::team::short_model(&model)).font(theme::label()).color(t.muted));
    }
    let ago = ago_words(awui_view::session_groups::recency(session));
    if !ago.is_empty() {
        meta = meta.child(text(ago).font(theme::label()).color(t.muted));
    }
    if session.asking == Some(true) {
        meta = meta.child(flag(t, &format!("dashboard-flag-needs-{}", session.id), "needs you", true));
    }
    if session.origin.as_deref() == Some("agent") {
        meta = meta.child(flag(t, &format!("dashboard-flag-delegated-{}", session.id), "delegated", false));
    }
    let mut main = col()
        .key(format!("dashboard-card-main-{}", session.id))
        .w_full()
        .px(12.0)
        .pt(8.0)
        .pb(8.0)
        .gap(3.0)
        .role("button")
        .label(format!("Open {title}"))
        .focusable(true)
        .hover(t.hover())
        .on_press({
            let id = session.id.clone();
            move |s: &mut State| {
                s.dashboard.open = false;
                s.dashboard.filter_menu = None;
                s.open_session_row(&id);
            }
        })
        .on_hover_change({
            let id = session.id.clone();
            move |s: &mut State, inside: bool, _tx: &mut rune::Tx| {
                if inside { queue_preview(s, &id); }
            }
        })
        .child(
            row()
                .key(format!("dashboard-card-title-{}", session.id))
                .w_full()
                .gap(6.0)
                .center_y()
                .child(dot(s, &format!("dashboard-dot-{}", session.id), &session.harness_id))
                .child(text(title.clone()).font(theme::body_medium_13()).color(t.text).truncate().grow(1.0).min_w(0.0)),
        )
        .child(meta);
    if let Some(status) = &session.agent_status {
        let ink = match status.state {
            awui_view::session_groups::AgentStatusState::Blocked => t.warn,
            awui_view::session_groups::AgentStatusState::Review | awui_view::session_groups::AgentStatusState::Done => t.ok,
            awui_view::session_groups::AgentStatusState::Working => t.muted,
        };
        main = main.child(
            text(awui_view::agent_status::agent_status_text(status))
                .key(format!("dashboard-card-status-{}", session.id))
                .font(theme::subline())
                .color(ink)
                .truncate(),
        );
    }
    let key = awui_view::session_preview::preview_key(&session.id, session.updated_at.as_deref());
    let preview = s.nav.previews.iter().find(|(known, _)| known == &key).and_then(|(_, data)| data.as_ref()).and_then(|data| awui_view::session_preview::preview_line(Some(data)));
    if let Some(line) = preview {
        main = main.child(
            text(line)
                .key(format!("dashboard-card-line-{}", session.id))
                .font(theme::subline())
                .color(t.text_2)
                .wrap()
                .max_lines(2),
        );
    }
    // The outer card carries the hairline and radius; everything inside it insets by the
    // same 12 px (the card main above, the badge and children below).
    let mut out = col()
        .key(format!("dashboard-card-{}", session.id))
        .w_full()
        .radius(10.0)
        .clip_rounded(10.0)
        .fill(t.card())
        .border(1.0, t.hairline())
        .transition(Transition::opacity().combined(Transition::offset(0.0, 6.0)))
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .child(main);
    if let Some(badge) = pr_badge(session, Some(&s.dashboard.prs)) {
        let url = badge.url.clone();
        out = out.child(
            row()
                .key(format!("dashboard-pr-row-{}", session.id))
                .w_full()
                .px(12.0)
                .pb(8.0)
                .child(
                    text(badge.words.clone())
                        .key(format!("dashboard-pr-{}", session.id))
                        .font(theme::label())
                        .color(t.link)
                        .role("link")
                        .label(badge.words)
                        .focusable(true)
                        .on_press(move |s: &mut State| s.pending_open_url = Some(url.clone())),
                ),
        );
    }
    if !card.children.is_empty() {
        // The divider runs edge to edge (the one full-bleed exception); the child rows
        // under it inset 12 px from the card plus a 6 px nest, as the web indents them.
        let mut children = col()
            .key(format!("dashboard-children-{}", session.id))
            .w_full()
            .role("list")
            .label(format!("Agents working under {}", awui_view::plain_title::plain_title(&session.title)));
        for child in &card.children {
            children = children.child(child_row(s, child));
        }
        out = out.child(el().w_full().h(1.0).fill(t.hairline())).child(children);
    }
    out
}

fn child_row(s: &State, child: &ProjectSession) -> El {
    let t = &s.theme;
    let (words, ink) = if child.asking == Some(true) {
        ("needs you", t.warn)
    } else if awui_view::session_groups::is_working(child.status.as_ref()) {
        ("working", t.accent)
    } else {
        ("done", t.muted)
    };
    let mut title_row = row()
        .key(format!("dashboard-child-title-{}", child.id))
        .gap(6.0)
        .center_y()
        .grow(1.0)
        .min_w(0.0)
        .child(dot(s, &format!("dashboard-child-dot-{}", child.id), &child.harness_id))
        .child(text(awui_view::plain_title::plain_title(&child.title)).font(theme::subline()).color(t.text_2).truncate().grow(1.0).min_w(0.0));
    if let Some(host) = child_host(child) {
        title_row = title_row.child(text(host).key(format!("dashboard-child-host-{}", child.id)).font(theme::label()).color(t.muted));
    }
    let id = child.id.clone();
    row()
        .key(format!("dashboard-child-{}", child.id))
        .w_full()
        .px(12.0)
        .py(5.0)
        .pl(18.0)
        .gap(8.0)
        .center_y()
        .role("button")
        .label(format!("Open {}, {words}", awui_view::plain_title::plain_title(&child.title)))
        .focusable(true)
        .hover(t.hover())
        .on_press(move |s: &mut State| {
            s.dashboard.open = false;
            s.dashboard.filter_menu = None;
            s.open_session_row(&id);
        })
        .child(title_row)
        .child(text(words.to_string()).key(format!("dashboard-child-state-{}", child.id)).font(theme::label()).color(ink))
}

/// One room card: its lead and bots, as the summary states them; no harness mark or
/// model is drawn, because the summary does not state either.
fn room_card(s: &State, room: &RoomSummary) -> El {
    let t = &s.theme;
    let mut meta = row().key(format!("dashboard-room-meta-{}", room.id)).w_full().gap(10.0).flex_wrap().center_y();
    let lead = room.lead_name.as_ref().map_or_else(|| "No lead".to_string(), |name| format!("Lead: {name}"));
    meta = meta.child(text(lead).font(theme::label()).color(t.muted));
    let bots = room.member_count as u64;
    meta = meta.child(text(format!("{bots} {}", if bots == 1 { "bot" } else { "bots" })).font(theme::label()).color(t.muted));
    let ago = ago_words(room.last_activity_at.unwrap_or(0.0));
    if !ago.is_empty() {
        meta = meta.child(text(ago).font(theme::label()).color(t.muted));
    }
    meta = meta.child(flag(t, &format!("dashboard-room-flag-{}", room.id), "room", false));
    if room.pending_count > 0.0 {
        meta = meta.child(flag(t, &format!("dashboard-room-pending-{}", room.id), &format!("{} waiting for you", room.pending_count as u64), true));
    }
    let id = room.id.clone();
    col()
        .key(format!("dashboard-room-{}", room.id))
        .w_full()
        .radius(10.0)
        .clip_rounded(10.0)
        .fill(t.card())
        .border(1.0, t.hairline())
        .transition(Transition::opacity().combined(Transition::offset(0.0, 6.0)))
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .child(
            col()
                .key(format!("dashboard-room-main-{}", room.id))
                .w_full()
                .px(12.0)
                .py(8.0)
                .gap(3.0)
                .role("button")
                .label(format!("Open room {}", room.name))
                .focusable(true)
                .hover(t.hover())
                .on_press(move |s: &mut State| {
                    s.dashboard.open = false;
                    s.dashboard.filter_menu = None;
                    crate::room_ui::open(s, &id);
                })
                .child(
                    row()
                        .key(format!("dashboard-room-title-{}", room.id))
                        .w_full()
                        .gap(6.0)
                        .center_y()
                        .child(icon("rooms-mark", icons::ROOMS, 12.0, t.muted))
                        .child(text(awui_view::plain_title::plain_title(&room.name)).font(theme::body_medium_13()).color(t.text).truncate().grow(1.0).min_w(0.0)),
                )
                .child(meta),
        )
}

fn column_head(t: &Theme, column: BoardColumn, count: usize) -> El {
    let words = match column {
        BoardColumn::Needs => "Needs you",
        BoardColumn::Working => "Working",
        BoardColumn::Done => "Done",
    };
    row()
        .key(format!("dashboard-column-head-{words}"))
        .w_full()
        .gap(6.0)
        .center_y()
        .child(text(words.to_string()).font(theme::heading()).color(t.text_2))
        .child(text(count.to_string()).key(format!("dashboard-count-{words}")).font(theme::label()).color(t.muted))
}

fn empty_words(column: BoardColumn) -> &'static str {
    match column {
        BoardColumn::Needs => BOARD_EMPTY[0].1,
        BoardColumn::Working => BOARD_EMPTY[1].1,
        BoardColumn::Done => BOARD_EMPTY[2].1,
    }
}

/// The board: three columns where there is room, stacked Needs-you-first under the web's
/// 900 px breakpoint, so nothing sits off to the side on a phone.
pub fn dialog(s: &State, window: (f32, f32)) -> El {
    let t = &s.theme;
    let opts = options(s);
    let cards = board_cards(&s.sessions, &opts);
    let rooms = board_rooms(s.team.rooms.as_deref().unwrap_or(&[]), &opts);
    let room_lists: [&Vec<RoomSummary>; 3] = [&rooms.needs, &rooms.working, &rooms.done];
    let card_lists: [&Vec<BoardCard>; 3] = [&cards.needs, &cards.working, &cards.done];
    let columns = [BoardColumn::Needs, BoardColumn::Working, BoardColumn::Done];
    let stacked = window.0 <= 900.0;

    let mut board = if stacked {
        col().key("dashboard-board").w_full().gap(12.0)
    } else {
        row().key("dashboard-board").w_full().gap(12.0).items_start()
    };
    for (i, column) in columns.iter().enumerate() {
        let count = card_lists[i].len() + room_lists[i].len();
        let mut body = col()
            .key(format!("dashboard-column-{column:?}").to_lowercase())
            .gap(6.0)
            .child(column_head(t, *column, count));
        if card_lists[i].is_empty() && room_lists[i].is_empty() {
            body = body.child(
                text(empty_words(*column).to_string())
                    .key(format!("dashboard-empty-{column:?}").to_lowercase())
                    .font(theme::subline())
                    .color(t.muted),
            );
        } else {
            let mut list = col().key(format!("dashboard-cards-{column:?}").to_lowercase()).w_full().gap(6.0);
            for room in room_lists[i] {
                list = list.child(room_card(s, room));
            }
            for card in card_lists[i] {
                let project = s.sessions.workspaces.iter().find(|w| w.id == card.session.workspace_id).map_or("", |w| w.name.as_str());
                list = list.child(session_card(s, card, project));
            }
            body = body.child(list);
        }
        board = if stacked {
            board.child(body.w_full().min_w(0.0))
        } else {
            board.child(body.grow(1.0).min_w(0.0))
        };
    }

    let filter = |kind: FilterKind| {
        let words = current_words(s, kind);
        row()
            .key(format!("dashboard-filter-row-{kind:?}").to_lowercase())
            .gap(6.0)
            .center_y()
            .child(text(kind.word().to_string()).font(theme::small()).color(t.text_2))
            .child(pill(kind.anchor(), &format!("{}: {words}", kind.word()), &words, true, s.dashboard.filter_menu == Some(kind), t).on_press(move |s: &mut State| toggle_filter(s, kind)))
    };
    let close_button = Button::new("Close")
        .variant(ButtonVariant::Outline)
        .control_size(ControlSize::Small)
        .on_press(|s: &mut State| close(s))
        .build(&s.kit)
        .key("dashboard-close");
    // On a phone the three filters stack one per row (their pills truncating inside the
    // row) with Close at the pull-request row's right end, so nothing overflows the
    // dialog; on a desk they share one wrapping row and Close pushes to its right edge.
    let filters = if stacked {
        let wide_filter = |kind: FilterKind| {
            let words = current_words(s, kind);
            row()
                .key(format!("dashboard-filter-row-{kind:?}").to_lowercase())
                .w_full()
                .gap(6.0)
                .center_y()
                .child(text(kind.word().to_string()).font(theme::small()).color(t.text_2).w(100.0))
                .child(el().grow(1.0).min_w(0.0).child(pill(kind.anchor(), &format!("{}: {words}", kind.word()), &words, true, s.dashboard.filter_menu == Some(kind), t).w_full().on_press(move |s: &mut State| toggle_filter(s, kind))))
        };
        let mut rows = col()
            .key("dashboard-filters")
            .w_full()
            .gap(8.0)
            .child(wide_filter(FilterKind::Project))
            .child(wide_filter(FilterKind::Bot))
            .child(
                row()
                    .key("dashboard-filter-row-pr-close")
                    .w_full()
                    .gap(6.0)
                    .center_y()
                    .child(wide_filter(FilterKind::Pr).grow(1.0))
                    .child(close_button),
            );
        if !s.dashboard.prs_read && s.dashboard.pr != "any" {
            rows = rows.child(text("Reading each project's pull request…".to_string()).key("dashboard-pr-reading").font(theme::small()).color(t.muted));
        }
        rows
    } else {
        let mut filters = row()
            .key("dashboard-filters")
            .w_full()
            .gap(16.0)
            .center_y()
            .wrap()
            .child(filter(FilterKind::Project))
            .child(filter(FilterKind::Bot))
            .child(filter(FilterKind::Pr));
        if !s.dashboard.prs_read && s.dashboard.pr != "any" {
            filters = filters.child(text("Reading each project's pull request…".to_string()).key("dashboard-pr-reading").font(theme::small()).color(t.muted));
        }
        filters.child(el().key("dashboard-filters-gap").grow(1.0).min_w(0.0)).child(close_button)
    };

    // The web's dialog is `min(1100px, 100vw - 32px)`; the shared dialog shell's 16 px
    // radius and spring entrance carry it here too.
    let width = (window.0 - 32.0).clamp(280.0, 1100.0);
    let head = row()
        .key("dashboard-head")
        .w_full()
        .h(56.0)
        .px(20.0)
        .gap(8.0)
        .center_y()
        .child(text("Agents").font(theme::title()).color(t.text).truncate().grow(1.0).min_w(0.0))
        .child(icon_button("dashboard-x", icons::X, "Close", t.muted, t).on_press(|s: &mut State| close(s)));
    let room = col()
        .key("dashboard-room")
        .w(width)
        .max_h((window.1 - 36.0).max(200.0))
        .radius(14.0)
        .clip_rounded(14.0)
        .fill(t.card())
        .border(1.0, t.hairline())
        .shadow(2.0, 6.0, t.shadow_near()).shadow(16.0, 40.0, t.shadow_far())
        .on_press(|_s: &mut State| {})
        .on_escape(|s: &mut State, _tx: &mut rune::Tx| close(s))
        .transition(Transition::scale(0.98).combined(Transition::opacity()))
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .child(head)
        .child(hairline(t))
        .child(
            col()
                .key("dashboard-scroll")
                .w_full()
                .max_h((window.1 - 140.0).max(72.0))
                .scroll(ScrollSpec { stick_bottom: false })
                // Body insets: 12 px on every side, the shared container rule; the
                // filters close-pushes right inside that inset, never on its edge.
                .child(col().key("dashboard-body").w_full().px(12.0).py(12.0).gap(12.0).child(filters).child(board)),
        );
    col()
        .key("dashboard-scrim")
        .absolute(0.0, 0.0)
        .w(window.0)
        .h(window.1)
        .center()
        .fill(Color::p3(0.0, 0.0, 0.0).alpha(0.40))
        .backdrop_blur(6.0)
        .on_press(|s: &mut State| close(s))
        .child(room)
}


/// An ISO UTC stamp for the still's relative times (the view crate's own formatter is
/// crate-private, so the fixture formats its minutes-ago offsets here).
fn iso_utc(ms: f64) -> String {
    let secs = (ms / 1000.0) as i64;
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    let (hour, min, sec) = (tod / 3600, (tod % 3600) / 60, tod % 60);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{min:02}:{sec:02}Z")
}

/// A busy board for the stills: an asking card, a working parent with a delegated child
/// and a PR badge, a bot's done card, and a waiting room. No server behind the window.
pub fn sample(s: &mut State) {
    use awui_view::session_groups::{AgentStatusLine, AgentStatusState, BotProfile, ChatLineage, SessionsOverview};
    use awui_client::{ChatStatus, Workspace};

    let ws = |id: &str, name: &str| Workspace { id: id.into(), path: format!("/{id}"), name: name.into(), direnv: None };
    let now = crate::wall_ms();
    let at = |minutes_ago: f64| iso_utc(now - minutes_ago * 60_000.0);
    let base = |id: &str, harness: &str, title: &str, workspace: &str, minutes_ago: f64| ProjectSession {
        id: id.into(),
        harness_id: harness.into(),
        title: title.into(),
        updated_at: Some(at(minutes_ago)),
        workspace_id: workspace.into(),
        ..Default::default()
    };
    s.sessions = SessionsOverview {
        workspaces: vec![ws("ws1", "awui"), ws("ws2", "dotfiles")],
        sessions: vec![
            ProjectSession {
                asking: Some(true),
                agent_status: Some(AgentStatusLine { state: AgentStatusState::Blocked, comment: "waiting on you".into(), at: 1 }),
                ..base("s-ask", "claude", "Approve the migration plan", "ws1", 24.0)
            },
            ProjectSession {
                status: Some(ChatStatus::Running),
                live_chat_id: Some("c-busy".into()),
                agent_status: Some(AgentStatusLine { state: AgentStatusState::Working, comment: "building the board".into(), at: 1 }),
                ..base("s-busy", "pi", "Port the dashboard board", "ws1", 13.0)
            },
            ProjectSession {
                status: Some(ChatStatus::Running),
                live_chat_id: Some("c-kid".into()),
                origin: Some("agent".into()),
                lineage: Some(ChatLineage { task_id: "t1".into(), parent_chat_id: "c-busy".into(), host: Some("lab-vm-3".into()), ..Default::default() }),
                ..base("s-kid", "codex", "Draft the card layout", "ws1", 11.0)
            },
            ProjectSession {
                bot: Some("atlas".into()),
                agent_status: Some(AgentStatusLine { state: AgentStatusState::Review, comment: "notes drafted".into(), at: 1 }),
                ..base("s-bot", "claude", "Write the release notes", "ws2", 110.0)
            },
            base("s-done", "opencode", "Fix the flaky align guard", "ws1", 155.0),
        ],
        ..Default::default()
    };
    s.team.bots = Some(vec![
        BotProfile { id: "atlas".into(), name: "Atlas".into(), harness_id: Some("pi".into()), model: Some("opencode-go/deepseek-v4.1-flash".into()), ..Default::default() },
        BotProfile { id: "scout".into(), name: "Scout".into(), harness_id: Some("claude".into()), model: Some("sonnet-4.6".into()), ..Default::default() },
    ]);
    s.team.rooms = Some(vec![
        RoomSummary {
            id: "release".into(),
            name: "Release room".into(),
            workspace_id: "ws1".into(),
            lead_name: Some("Atlas".into()),
            member_count: 3.0,
            bot_ids: vec!["atlas".into(), "scout".into()],
            status: "waiting".into(),
            pending_count: 2.0,
            last_activity_at: Some(crate::wall_ms() - 12.0 * 60_000.0),
            ..Default::default()
        },
        RoomSummary {
            id: "design".into(),
            name: "Design review".into(),
            workspace_id: "ws2".into(),
            lead_name: Some("Scout".into()),
            member_count: 1.0,
            bot_ids: vec!["scout".into()],
            status: "running".into(),
            last_activity_at: Some(crate::wall_ms() - 42.0 * 60_000.0),
            ..Default::default()
        },
    ]);
    s.team.harnesses = [("pi", "Pi", "orange"), ("claude", "Claude Code", "thinking"), ("codex", "Codex", "accent"), ("opencode", "OpenCode", "info")]
        .into_iter()
        .map(|(id, name, accent)| awui_client::HarnessStatus {
            id: id.into(),
            display_name: name.into(),
            available: true,
            capabilities: awui_client::HarnessCapabilities { ..Default::default() },
            accent: accent.into(),
            base_id: None,
            version: None,
            version_detail: None,
            reason: None,
            warnings: vec![],
            overrides: Default::default(),
            enabled: None,
            setup_command: None,
            icon: None,
        })
        .collect();
    s.harnesses = s.team.harnesses.clone();
    let preview = |id: &str, minutes_ago: f64, answer: &str| {
        let key = awui_view::session_preview::preview_key(id, Some(&at(minutes_ago)));
        (key, Some(awui_view::session_preview::SessionPreview { prompt: Some("…".into()), answer: Some(answer.into()), turns: 2.0, model: None, files: vec![] }))
    };
    s.nav.previews = vec![
        preview("s-busy", 13.0, "Columns are wired; the cards still need their preview lines."),
        preview("s-ask", 24.0, "The plan is ready — approve it and the migration starts."),
    ];
    s.dashboard.prs = BTreeMap::from([(
        "ws1".to_string(),
        Some(PullRequestShape { url: "https://github.com/example/awui/pull/42".into(), title: "Add the dashboard board".into(), state: "OPEN".into(), is_draft: false }),
    )]);
}
