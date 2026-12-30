//! The dock under the transcript: the status stack (queued prompts and the work recap), a waiting
//! request's card, and the composer, laid out the way `composer.css` and `status-stack.css` lay them out.
//!
//! The composer is one 24 px-radius glass card: the message field on top, and under it a single row of
//! controls: three ghost icons, the agent/model/effort group, the permission pill, then the context
//! figure and the send. While a run is going the saved Steer/Queue action moves beside the caret,
//! with the other sends held in its menu and Stop separate, as the web's does. At the phone tier the agent chip keeps its mark alone, the model ellipsises to
//! its floor and the effort keeps its word, and permission and Send drop to a second row, so no control
//! leaves the card and no chip stops naming its choice. A queued prompt is a row of the status stack, not a chip inside the composer:
//! it can be edited, sent now or dropped, and when its turn starts its bubble flies from that row into
//! the transcript (matched geometry), so the person sees which prompt was taken.

use crate::icons::Glyph;
use rune::{Color, El, GrowthSpec, TextStyle, Transition, col, el, row, text};

use crate::theme::{self, Theme};
use crate::ui::{self, icon, icons};
use crate::appearance_ui;
use crate::State;

#[cfg(test)]
pub(crate) fn fresh_motion(s: &State) -> bool { s.rotation.is_some() }

/// The composer input kit: the web's 15 px on a 1.5 line (scaled by the device text size), with
/// the textarea's own padding set by the composer (`4px 2px`) rather than the kit's 8 px default.
pub(crate) fn text_kit(s: &State) -> rune_kit::Kit {
    let mut kit = s.kit.clone();
    kit.metrics.text_area = Some(rune_kit::TextAreaMetrics {
        style: appearance_ui::scale_text(TextStyle::new(15.0, 400.0).lh(22.5), s.appearance.text_scale),
        padding: 0.0,
    });
    kit.metrics.text_area_min_height = Some(0.0);
    kit
}

/// The key a composer's text draft saves under: the session's stable native id while a chat is
/// open, else the active start tab's own key (the keys capture and restore already use).
pub(crate) fn draft_key(s: &State) -> Option<String> {
    if let Some(session) = &s.session {
        return Some(crate::tab_state::canonical(session));
    }
    let index = s.tab_lifecycle.active_index();
    if s.tab_lifecycle.tab_is_draft(index) {
        return s.tab_lifecycle.state.tabs.get(index).map(|tab| tab.key.clone()).filter(|key| !key.is_empty());
    }
    None
}

/// Save the composer's text where the web's effect saves it (`save(draftKey, text)` on every
/// change), called from poll: a quit without a tab switch keeps the words, and a cleared
/// composer (sent, stashed) forgets them, exactly as the web's storage does. Images and parked
/// pastes stay in memory across tab switches only, as the web's draft maps do.
pub(crate) fn save_draft_now(s: &mut State) {
    // Words on a start screen that belongs to no tab (the last one was closed) get one, so they are kept like any others.
    if s.tab_lifecycle.state.active < 0 && s.session.is_none() && s.opening.is_none() && !s.start.busy && !s.room_ui.view && s.base.is_some() && !s.draft.text.trim().is_empty() {
        let folder = s.start.workspace.as_ref().map(|workspace| workspace.path.clone()).unwrap_or_default();
        s.tab_lifecycle.new_draft(&s.start.harness.clone(), &folder);
        s.sync_tab_projection();
    }
    let Some(key) = draft_key(s) else { return };
    if s.prefs.tab_draft_is(&key, &s.draft.text) {
        return;
    }
    let text = s.draft.text.clone();
    s.prefs.type_tab_draft(&key, if text.trim().is_empty() { None } else { Some(&text) });
}

/// The band above the dock's first card, in points, as the web's `.conversation-wrap::after`: the transcript runs on under
/// the dock and dissolves into the page over the band's top `FADE_H`, so it is gone before the
/// jump arrow that floats in the band's solid part, and the page is solid behind every card.
pub const SCRIM_H: f32 = 50.0;
pub const FADE_H: f32 = 24.0;
/// The whole dock: stack, request cards, composer.
pub fn dock(s: &State, layer: &mut Vec<El>) -> El {
    // The dock floats over the transcript: its own face is a scrim that is the page's colour from the bottom up to a
    // third of the way and then fades out, so a line of text slides under the card and is gone before the card's top edge.
    let bg = s.theme.bg;
    // Angle 0 runs bottom to top, so the solid part ends `FADE_H` below the dock's top edge (last frame's height).
    let dock_h = rune::memo::layout_with("dock", |r| r[3]).unwrap_or(150.0).max(SCRIM_H + 1.0);
    let solid = 1.0 - FADE_H / dock_h;
    let phone = crate::ui::narrow();
    let mut dock = col()
        .key("dock")
        .w_full()
        .px(if phone { 8.0 } else { ui::CHAT_GUTTER })
        .pr(if phone { 8.0 } else { ui::CHAT_GUTTER + ui::CHAT_SCROLL_GUTTER })
        .pb(if phone { 8.0 } else { 14.0 })
        .pt(SCRIM_H)
        .items_center()
        .linear_gradient(0.0, [(0.0, bg), (solid, bg), (1.0, bg.alpha(0.0))]);
    // The web renders the status stack first (`Composer.tsx`'s StatusStack), then the approval in
    // place of the composer card. The field and its draft stay in state, unsent and untouched, so
    // answering the last request takes focus back to the same words and staged images.
    let island = crate::island_ui::view(s);
    let has_island = island.is_some();
    if let Some(island) = island {
        dock = dock.child(island);
    }
    // A project's environment that waits for a word from the person asks for it in the open, not inside the island.
    if !status_in_panel(s) && let Some(note) = crate::git_panel_ui::direnv_note(s) {
        dock = dock.child(note.max_w(ui::dock_col(s))).child(el().h(6.0));
    }
    // The answered card's quiet last moment above the composer (ApprovalFolded), leaving on its own clock.
    if s.requests.is_empty() {
        if let Some((folded, _)) = &s.request_drafts.folded {
            dock = dock.child(crate::request_ui::folded_line(s, folded)).child(el().h(6.0));
        }
    }
    if s.turns.is_empty() && !s.approvals.is_empty() && !s.messages.is_empty() {
        dock = dock.child(ui::approvals_card(s));
    }
    if let Some(sending) = crate::lanes::row_of(s) {
        dock = dock.child(sending).child(el().h(6.0));
    }
    if let Some(card) = limit_card(s) {
        dock = dock.child(card).child(el().h(6.0));
    }
    if let Some(hint) = crate::rotation_ui::card(s) {
        dock = dock.child(hint).child(el().h(6.0));
    } else if let Some(hint) = cold_card(s) {
        dock = dock.child(hint).child(el().h(6.0));
    }
    if s.requests.is_empty()
        && let Some(offer) = crate::composer_images::pending_paste_offer(s) {
        dock = dock.child(offer).child(el().h(6.0));
    }
    if let Some(dialog) = crate::git_panel_ui::dialog(s) {
        layer.push(dialog);
    }
    // The web springs only the composer card's own resize (`useMorph` on a ResizeObserver: `--spring` over 0.38 s, the
    // rows above riding its top); a row standing above the card, or the request card taking the composer's place, comes
    // and goes with no move at all ("never its height": the dock sits over the transcript). So the dock follows a new
    // height on the web's curve unless one of those rows has just come or gone, when it lands at once.
    let rows = {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hash::hash(&dock_rows(s, has_island), &mut hasher);
        std::hash::Hasher::finish(&hasher)
    };
    // One card at a time, as the web's stack draws it: the front request's card, with the queued
    // depth behind it and its count in the strip. Answering it brings the next one forward. The
    // composer itself is not drawn while a request waits: the web replaces that card with the
    // approval, so there is no second input or second Stop below it.
    if let Some(first) = s.requests.first() {
        dock = dock.child(crate::chat_ui::request_card(s, first, s.requests.len()));
    } else {
        // Its place in the dock moves with those rows too, and a glide there would lag the dock's own step.
        let card = composer(s, layer);
        dock = dock.child(if rows != s.dock_rows_seen { card.frame_motion(rune::Anim::INSTANT) } else { card });
    }
    // The web's anchored height uses --spring on growth and the quick --ease-out exit on removal.
    // The measured layout handler picks the quick curve only for a smaller native target.
    dock
        .frame_motion(if rows != s.dock_rows_seen { rune::Anim::INSTANT } else if s.dock_shrink_seen { rune::Curve::tween_proportional(0.12, theme::EASE_OUT) } else { rune::Anim::from(theme::SPRING_ANIM) })
        .on_layout_tx(move |s: &mut State, rect: [f32; 4], tx: &mut rune::Tx| {
            if s.dock_height_seen > 0.0 { s.dock_shrink_seen = rect[3] < s.dock_height_seen; }
            s.dock_height_seen = rect[3];
            if s.dock_rows_seen == rows {
                tx.live_only();
                return;
            }
            s.dock_rows_seen = rows;
            if s.sidebar_animating { tx.live_only(); }
        })
}

/// The dock's rows that stand apart from the composer card, by key, and whether each is drawn now: one appearing or
/// leaving is no resize of the card's, so the dock does not glide for it (the last laid-out set is `dock_rows_seen`).
fn dock_rows(s: &State, island: bool) -> Vec<(String, bool)> {
    let mut rows = vec![
        ("status-island".into(), island),
        (format!("island-row-{:?}", crate::island_ui::row_moving(s)), true),
        ("direnv-note".into(), !status_in_panel(s) && crate::git_panel_ui::direnv_note(s).is_some()),
        ("approvals".into(), s.turns.is_empty() && !s.approvals.is_empty() && !s.messages.is_empty()),
        ("sending-card".into(), crate::lanes::row_of(s).is_some()),
        ("limit-recovery".into(), limit_card(s).is_some()),
        ("rotation-hint".into(), crate::rotation_ui::card(s).is_some()),
        ("cold-resume".into(), crate::rotation_ui::card(s).is_none() && cold_card(s).is_some()),
        ("paste-offer".into(), s.requests.is_empty() && s.composer.pending_paste.is_some()),
        ("composer-card".into(), s.requests.is_empty()),
    ];
    // The answered card's folded line arrives with a new id each time; its leaving is its own fade, not a resize.
    if s.requests.is_empty() && let Some((folded, _)) = &s.request_drafts.folded {
        rows.push((format!("folded-{}", folded.id), true));
    }
    rows
}

/// The cold-resume hint (`ColdResumeHint.tsx`): the chat sat idle past its prompt cache, so its next prompt re-sends a big
/// prefix. It offers a compaction and nothing else, and only while nothing runs or waits on the person; "Don't ask again"
/// is this device's answer, kept in its prefs. One row tall while the sentence fits, the stack's card face around it.
fn cold_card(s: &State) -> Option<El> {
    use awui_view::cold_resume::{cold_resume_hint, cold_resume_text, ColdResumeInput, COLD_RESUME_OFF_KEY};
    if s.working || !s.requests.is_empty() {
        return None;
    }
    let input = ColdResumeInput { off: s.prefs.flag(COLD_RESUME_OFF_KEY), ..s.cold.clone()? };
    let hint = cold_resume_hint(&input, s.wall_now())?;
    let t = &s.theme;
    let compact = rune_kit::Button::new("Compact first")
        .variant(rune_kit::ButtonVariant::Outline)
        .control_size(rune_kit::ControlSize::Small)
        .on_press(|s: &mut State| s.compact_chat())
        .build(&s.kit)
        .key("cold-compact");
    let dismiss = rune_kit::Button::new("Don't ask again")
        .variant(rune_kit::ButtonVariant::Ghost)
        .control_size(rune_kit::ControlSize::Small)
        .on_press(|s: &mut State| s.prefs.set_flag(COLD_RESUME_OFF_KEY, true))
        .build(&s.kit)
        .key("cold-dismiss");
    Some(
        stack_card(s, t, "cold-resume")
            .role("status")
            // `.cold-resume` has no motion: it stands and goes at once.
            .transition(Transition::none())
            .child(
                row()
                    .w_full()
                    .min_h(30.0)
                    .pl(12.0)
                    .pr(4.0)
                    .py(7.0)
                    .gap(8.0)
                    .center_y()
                    .child(text(cold_resume_text(&hint)).font(theme::small()).color(t.text_2).wrap().grow(1.0).min_w(0.0))
                    .child(compact)
                    .child(dismiss),
            ),
    )
}

/// A little after the reset, so the first request does not race it (`AFTER_RESET_MS` in `LimitRecovery.tsx`).
const AFTER_RESET_MS: f64 = 20_000.0;

/// The recovery card (`LimitRecovery.tsx`): the last run stopped on a usage limit, so it says when the limit resets and
/// offers to send "continue" then (the server keeps that appointment, so no window has to stay open) or right now.
/// It wears the warn tint of the web's `.limit-recovery`: the card face with the warn token mixed in at 9 %, a hairline
/// toward warn, and the gauge in warn. Dismissing is remembered per chat and per stop, so the next limit asks again.
fn limit_card(s: &State) -> Option<El> {
    if s.working || !s.requests.is_empty() {
        return None;
    }
    let stop = s.limit_stop()?;
    if s.prefs.flag(&s.limit_dismiss_key(&stop.id)) {
        return None;
    }
    let t = &s.theme;
    let now = s.wall_now();
    let offset = crate::local_offset_ms();
    let at = s.continue_at.or(stop.resets_at);
    let when = at.map(|at| awui_view::turn_time::format_when(at, now, offset, "en-US"));
    let detail = match (s.continue_at, &when) {
        (Some(_), Some(when)) => format!("continues at {when}, no window has to stay open"),
        (None, Some(when)) => format!("resets {when} ({})", awui_view::limit_words::resets_in(stop.resets_at, now).unwrap_or_else(|| "soon".into())),
        _ => "reset time unknown".into(),
    };
    let button = |label: &str, _key: &str, variant: rune_kit::ButtonVariant| rune_kit::Button::new(label).variant(variant).control_size(rune_kit::ControlSize::Small);
    let primary = match (s.continue_at, stop.resets_at) {
        (Some(_), _) => Some(button("Cancel", "limit-cancel", rune_kit::ButtonVariant::Ghost).on_press(|s: &mut State| s.schedule_continue(None)).build(&s.kit).key("limit-cancel")),
        (None, Some(reset)) => Some(
            button("Continue when it resets", "limit-schedule", rune_kit::ButtonVariant::Outline)
                .on_press(move |s: &mut State| s.schedule_continue(Some(reset + AFTER_RESET_MS)))
                .build(&s.kit)
                .key("limit-schedule"),
        ),
        _ => None,
    };
    let now_button = button("Continue now", "limit-now", rune_kit::ButtonVariant::Ghost).on_press(|s: &mut State| s.continue_now()).build(&s.kit).key("limit-now");
    let id = stop.id.clone();
    let dismiss = ui::icon_button("limit-dismiss", icons::X, "Dismiss", t.muted, t).on_press(move |s: &mut State| s.dismiss_limit(&id));
    let mut actions = row().gap(4.0).center_y().shrink();
    if let Some(primary) = primary {
        actions = actions.child(primary);
    }
    let actions = actions.child(now_button).child(dismiss);
    Some(
        col()
            .key("limit-recovery")
            .role("status")
            .w_full()
            .max_w(ui::dock_col(s))
            .radius(12.0)
            .clip_rounded(12.0)
            .fill(theme::srgb_mix(t.card(), t.warn, 0.09))
            .border(1.0, t.warn.alpha(0.42))
            .growth(GrowthSpec::default())
            // `.limit-recovery`: `rise-in` 8 px over 0.2 s on cubic-bezier(0.2, 0.8, 0.2, 1); it has no leave.
            .transition(Transition::asymmetric(Transition::offset(0.0, 8.0).combined(Transition::opacity()), Transition::opacity()))
            .transition_motion(theme::LIMIT_IN, rune::Anim::INSTANT)
            .transition_opacity_motion(theme::LIMIT_IN, rune::Anim::INSTANT)
            .child(
                row()
                    .w_full()
                    .min_h(38.0)
                    .pl(12.0)
                    .pr(4.0)
                    .py(3.0)
                    .gap(10.0)
                    .center_y()
                    .child(icon("limit-gauge", icons::GAUGE, 15.0, t.warn))
                    .child(
                        row()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(6.0)
                            .flex_wrap()
                            .child(text("Usage limit reached").font(theme::heading()).color(t.text))
                            .child(text(detail).font(theme::small()).color(t.muted).wrap()),
                    )
                    .child(actions),
            ),
    )
}

// ---------------------------------------------------------------- status stack

/// Whether the status stack lives in the context panel on this window (config.yml's `status_place`, `status-place.ts`):
/// `panel` everywhere, `composer` never, and `auto` only at the phone width, where a stack above the composer would cost
/// the conversation its height.
pub fn status_in_panel(s: &State) -> bool {
    use awui_api::StatusPlace;
    match &s.status_place {
        StatusPlace::Panel => true,
        StatusPlace::Composer => false,
        _ => crate::ui::narrow(),
    }
}

/// What the stack counts while it sits in the panel, so the panel's button can show it (nothing hides a waiting queue).

/// The count while the panel does not draw the stack (`ContextButton.tsx`):
/// `StatusStack.news`, which leaves out the work recap, and no badge while its slot is showing.
pub fn hidden_status_news(s: &State) -> usize {
    if !status_in_panel(s) || (if crate::ui::narrow() { s.ctx_sheet && s.side.open == false && s.file_open.is_none() } else { crate::header_tools::context_active(s) }) {
        return 0;
    }
    status_news(s)
}

/// `StatusStack.tsx`'s `news`: everything but the newest turn's recap, which is evidence rather than news.
fn status_news(s: &State) -> usize {
    status_count(s).unwrap_or(0) - usize::from(s.recap().is_some())
}

/// The stack as the context panel's slot draws it (the same cards, so the queue's edits and the recap's fold still work).
pub fn panel_stack(s: &State) -> Option<El> {
    if status_in_panel(s) { status_stack(s) } else { None }
}

/// How many things the stack holds (`StatusStack.tsx`'s count): queued prompts, one group per
/// backgrounded/running job or notice, todos, chain steps and delegated work, then the work recap.
fn status_count(s: &State) -> Option<usize> {
    let n = s.queued.len() + usize::from(s.jobs.is_some()) + usize::from(!shown_background(s).is_empty()) + usize::from(crate::git_panel_ui::harness_notice(s).is_some()) + usize::from(!s.todos.is_empty()) + usize::from(s.lost_queue_notice) + usize::from(s.recap().is_some()) + crate::chain_ui::steps(s).len() + usize::from(s.work.section("tasks").is_some());
    (n > 0).then_some(n)
}

/// The web's phone shelf (`StatusStack.tsx`: `(max-width: 600px)`): cards start shut there.
fn phone_stack() -> bool {
    crate::ui::window_width() <= 600.0
}

/// A stack group's openness: picked open, or its default (`awui_view::status_stack`) until the
/// person picks it shut — the `-shut` marker in the open set, as a live process fold does.
pub(crate) fn group_open(s: &State, key: &str, default: bool) -> bool {
    s.is_open(key) || (default && !s.is_open(&format!("{key}-shut")))
}

/// Pick a group's other state: open picks it, shut marks it, either way overriding the default.
fn pick_group(s: &mut State, key: &str, open: bool) {
    if open {
        s.open.remove(key);
        s.open.insert(format!("{key}-shut"));
    } else {
        s.open.remove(&format!("{key}-shut"));
        s.open.insert(key.to_string());
    }
}

/// The background jobs to show now, whole (`jobs.ts`'s `shownJobs` over the typed record):
/// still running, and one that just ended, each as its full view with its widget intact.
pub(crate) fn shown_background(s: &State) -> Vec<awui_view::jobs::JobView> {
    let all = awui_view::jobs::chat_jobs(&s.chat_items);
    awui_view::jobs::shown_jobs(&all, s.wall_now()).iter().map(awui_view::jobs::job_view).collect()
}

/// A face a stack card wears: the composer's own, a step quieter, with the hairline and the 12 px radius.
pub(crate) fn stack_card(s: &State, t: &Theme, key: &str) -> El {
    col()
        .key(key.to_string())
        .w_full()
        .max_w(ui::dock_col(s))
        .radius(12.0)
        .clip_rounded(12.0)
        .fill(t.card())
        .border(1.0, t.hairline())
        .growth(GrowthSpec::default())
}

/// What a group of the status wears: a card of its own in the context panel, and nothing in the island, whose one face
/// holds them all.
fn group_face(s: &State, key: &str) -> El {
    if status_in_panel(s) { stack_card(s, &s.theme, key) } else { col().key(key.to_string()).w_full().growth(GrowthSpec::default()) }
}

/// A row of a group: 12 px in from its card's edge, or, in the island, 8 px inside a rounded wash that is itself 4 px in.
pub(crate) fn lane(s: &State, row: El) -> El {
    if status_in_panel(s) { row.px(12.0) } else { row.px(8.0).radius(8.0) }
}

/// A row's mark in the island's 18 px lead column, starting on the heads' own text edge.
fn lead(mark: El) -> El { row().w(18.0).h(18.0).shrink_by(0.0).center_y().child(mark) }

/// The chevron of whatever folds, always the last thing in its row: right while shut, down while open. The 12 px it takes
/// are the island's last column on every tab (`context_ui::row_on` keeps them free on a row that has no mark).
pub(crate) fn fold_mark(t: &Theme, open: bool) -> El {
    el().size(12.0, 12.0).shrink_by(0.0).rotate(if open { 0.0 } else { -std::f32::consts::FRAC_PI_2 }).rotate_motion(theme::FOLD_TURN).child(icon("chev", icons::CHEVRON_DOWN, 12.0, t.muted))
}

/// A group's head: its name, what it holds, and its chevron.
pub(crate) fn group_head(s: &State, key: &'static str, name: &str, meta: String, open: bool) -> El {
    let t = &s.theme;
    lane(s, row())
        .key(format!("{key}-head"))
        .w_full()
        .h(34.0)
        .gap(8.0)
        .center_y()
        .role("button")
        .label(name.to_string())
        .expanded(open)
        .focusable(true)
        .hover(t.hover())
        .on_press(move |st: &mut State| pick_group(st, key, open))
        .child(text(name.to_string()).font(theme::heading()).color(t.text_2).truncate().grow(1.0).min_w(0.0))
        .child(text(meta).font(theme::count()).color(t.muted).shrink())
        .child(fold_mark(t, open))
}

/// The status as the context panel's slot draws it: a card per group, in the web's order (`StatusStack.tsx`). Above the
/// composer the same groups are the island's sections (`island_ui.rs`).
fn status_stack(s: &State) -> Option<El> {
    let t = &s.theme;
    let recap = s.recap();
    let chain = crate::chain_ui::steps(s);
    let background = shown_background(s);
    let notice = crate::git_panel_ui::harness_notice(s);
    let direnv = crate::git_panel_ui::direnv_note(s).or_else(|| crate::git_panel_ui::direnv_row(s));
    let git = crate::git_panel_ui::git_row(s);
    if s.queued.is_empty() && recap.is_none() && s.todos.is_empty() && s.jobs.is_none() && chain.is_empty() && background.is_empty() && notice.is_none() && direnv.is_none() && git.is_none() && !s.lost_queue_notice {
        return None;
    }
    // `stack-grow`: the stack fades in where it belongs over 0.18 s on `--ease-out`, never moving or growing, and goes at once.
    let mut stack = col().key("status-stack").w_full().max_w(ui::dock_col(s)).gap(6.0).growth(GrowthSpec::default())
        .transition(Transition::opacity())
        .transition_motion(theme::ENTER, rune::Anim::INSTANT)
        .transition_opacity_motion(theme::ENTER, rune::Anim::INSTANT);
    if let Some(direnv) = direnv {
        stack = stack.child(direnv);
    }
    if let Some(jobs) = &s.jobs {
        stack = stack.child(stack_card(s, t, "jobs-card").child(jobs_row(s, jobs)));
    }
    if !background.is_empty() {
        stack = stack.child(background_card(s, &background));
    }
    if let Some(notice) = &notice {
        stack = stack.child(notice_card(s, notice));
    }
    if s.lost_queue_notice {
        stack = stack.child(lost_queue_card(s));
    }
    if !s.queued.is_empty() {
        stack = stack.child(queue_card(s));
    }
    if !chain.is_empty() {
        stack = stack.child(chain_card(s, &chain));
    }
    if let Some(recap) = recap {
        stack = stack.child(recap_card(s, &recap));
    }
    if !s.todos.is_empty() {
        stack = stack.child(todos_card(s));
    }
    if let Some(git) = git {
        stack = stack.child(git);
    }
    Some(stack)
}

/// The queued prompts (`.stack-queue`): one genuine row per prompt, no summary head.
pub(crate) fn queue_card(s: &State) -> El {
    let mut card = group_face(s, "queue-card");
    for (i, q) in s.queued.iter().enumerate() {
        let edited = matches!(&s.queue_edit, Some(edit) if edit.steering == q.steering && s.index_for_edit(edit) == Some(i));
        card = card.child(if edited { crate::queue_ui::editor(s) } else { queue_row(s, q, i) });
    }
    card
}

/// `StatusStack.tsx`'s recoverable lost queue edit: keep the notice and its count until Dismiss.
pub(crate) fn lost_queue_card(s: &State) -> El {
    let t = &s.theme;
    group_face(s, "queue-lost-card").child(
        lane(s, row())
            .key("queue-lost-notice")
            .w_full()
            .min_h(34.0)
            .gap(8.0)
            .center_y()
            .role("status")
            .label("That message ran before the edit was saved; the edit is in the composer.")
            .child(text("That message ran before the edit was saved; the edit is in the composer.").font(theme::small()).color(t.text_2).wrap().grow(1.0).min_w(0.0))
            .child(crate::ui::icon_button("dismiss-lost-queue", icons::X, "Dismiss", t.muted, t).on_press(|s: &mut State| s.lost_queue_notice = false)),
    )
}

/// The harness's own status line as one stack row (`StatusStack.tsx`'s `stack-notice`): the clock
/// mark and its words, saying what the run is doing when that is not plain thinking.
pub(crate) fn notice_card(s: &State, notice: &str) -> El {
    let t = &s.theme;
    group_face(s, "harness-status-card").child(
        lane(s, row())
            .key("harness-status")
            .w_full()
            .min_h(34.0)
            .gap(8.0)
            .center_y()
            .role("status")
            .label(notice.to_string())
            .child(lead(icon("notice-clock", icons::CLOCK, 13.0, t.muted)))
            .child(text(notice.to_string()).key("harness-status-text").font(theme::small()).color(t.text_2).truncate().grow(1.0).min_w(0.0)),
    )
}

/// The delegated runs as one stack row (`.stack-jobs`): what moves leads ("2 running agents"), the rest follows as quiet
/// metadata. Backgrounded jobs wear the agents mark, since they go on while the chat is idle; inline ones turn the rays.
pub(crate) fn jobs_row(s: &State, jobs: &awui_view::job_progress::JobProgress) -> El {
    let t = &s.theme;
    let line = awui_view::job_progress::job_line(jobs);
    let mark = if jobs.mode == "background" {
        icon("jobs-mark", icons::AGENTS, 13.0, t.muted)
    } else {
        let rays = icon("jobs-mark", icons::RAYS, 12.0, t.accent);
        if s.reduced { rays } else { crate::indicator::indicator(rays, rune::LoopSpec::rotation(2.6)) }
    };
    lane(s, row())
        .key("jobs-row")
        .w_full()
        .h(34.0)
        .gap(8.0)
        .center_y()
        .role("status")
        .label(if line.meta.is_empty() { line.label.clone() } else { format!("{}, {}", line.label, line.meta) })
        .child(lead(mark))
        .child(text(line.label).font(theme::small()).color(t.text_2).truncate().min_w(0.0).shrink())
        .child(el().grow(1.0))
        .child(text(line.meta).font(theme::label()).color(t.muted))
}

/// The newest turn's evidence as one stack group (`.work-recap`): the head counts the rows ("2 files · 1 check"), and
/// opened, each row is one piece of evidence. Severity sits on the mark alone (a check green, a failed one or an issue
/// red, a waiting request the amber dot), so the words keep the quiet --text-2 that stays legible in both schemes; a path
/// is the one mono message, its diff counts small after it. A file row opens the file; any other row brings its turn
/// into view with its run open, where the call it names is.
fn recap_card(s: &State, recap: &awui_view::work_recap::ComposeRecap) -> El {
    use awui_view::status_stack::{StackGroup, group_default_open};
    let t = &s.theme;
    let open = group_open(s, "recap", group_default_open(StackGroup::Recap, phone_stack(), s.working));
    let head = row()
        .key("recap-head")
        .w_full()
        .h(32.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .role("button")
        .label("Work recap")
        .expanded(open)
        .focusable(true)
        .hover(t.hover())
        .on_press(move |st: &mut State| pick_group(st, "recap", open))
        // The recap is evidence, not news: its head is quieter than the other groups' (weight 500, muted), as the web's is.
        .child(text("Work recap").font(TextStyle::new(13.0, 500.0).lh(18.0)).color(t.muted))
        .child(el().grow(1.0))
        .child(text(awui_view::work_recap::recap_counts(&recap.recap)).font(theme::label()).color(t.muted))
        .child(fold_mark(t, open));
    let card = stack_card(s, t, "recap-card").child(head);
    if open { card.child(recap_body(s, recap)) } else { card }
}

/// The recap's rows. A press that leads into the transcript or a file takes the island out of its way.
pub(crate) fn recap_body(s: &State, recap: &awui_view::work_recap::ComposeRecap) -> El {
    use awui_view::work_recap::EvidenceKind;
    let t = &s.theme;
    {
        let mut body = col()
            .key("recap-body")
            .w_full()
            .px(if status_in_panel(s) { 4.0 } else { 0.0 })
            .pb(6.0)
            .gap(0.0)
            .transition(Transition::opacity())
            .transition_motion(theme::SPRING_ANIM, theme::LEAVE);
        let r = &recap.recap;
        for e in r.files.iter().chain(&r.tests).chain(&r.issues).chain(&r.pending) {
            let failed = e.failed == Some(true);
            let mark = match e.kind {
                EvidenceKind::Edit => icon("mark", icons::FILE, 13.0, t.muted),
                EvidenceKind::Test => icon("mark", icons::FLASK, 13.0, if failed { t.danger } else { t.ok }),
                EvidenceKind::Waiting => el().key("mark").size(6.0, 6.0).radius(3.0).fill(t.warn).border(2.0, t.warn.alpha(0.2)),
                _ => icon("mark", icons::ALERT_CIRCLE, 13.0, t.danger),
            };
            let kind_word = match e.kind {
                EvidenceKind::Edit => "File",
                EvidenceKind::Test if failed => "Check failed",
                EvidenceKind::Test => "Check",
                EvidenceKind::Waiting => "Waiting",
                _ => "Issue",
            };
            let counts = e.added.map(|added| format!(" +{} \u{2212}{}", added, e.removed.unwrap_or(0.0)));
            let font = if e.kind == EvidenceKind::Edit { TextStyle::new(12.0, 400.0).lh(17.0).mono() } else { TextStyle::new(12.5, 400.0).lh(17.0) };
            let mut words = row().grow(1.0).min_w(0.0).gap(0.0).child(text(e.label.as_str()).font(font).color(t.text_2).wrap().min_w(0.0).shrink());
            if let Some(counts) = &counts {
                words = words.child(text(counts.as_str()).font(TextStyle::new(11.0, 400.0).lh(17.0)).color(t.muted));
            }
            let (path, turn_id, item) = (e.path.clone(), recap.turn_id.clone(), e.item_id.clone());
            body = body.child(
                row()
                    .key(e.id.clone())
                    .w_full()
                    .min_h(26.0)
                    .px(8.0)
                    .py(4.0)
                    .gap(8.0)
                    .items_start()
                    .radius(8.0)
                    .role("button")
                    .label(format!("{kind_word}: {}{}", e.label, counts.clone().unwrap_or_default()))
                    .focusable(true)
                    .hover(t.hover())
                    .on_press(move |st: &mut State, tx: &mut rune::Tx| {
                        st.island.close();
                        if let Some(path) = &path {
                            st.read_file(path);
                            return;
                        }
                        // Open the run that holds the named call, then bring the turn into view.
                        if item.is_some()
                            && let Some(p) = st.turns.iter().find(|t| t.id == turn_id).and_then(|t| t.process.as_ref()) {
                            st.open.insert(format!("proc-{}", p.id));
                        }
                        tx.scroll_into_view(format!("turn-{turn_id}"));
                    })
                    .child(lead(mark))
                    .child(words),
            );
        }
        body
    }
}

/// The jobs shown now (`StatusStack.tsx`): the head names the group and how much of it runs;
/// opened, each shown job stands as its full card (`job_ui`), one gap apart.
pub(crate) fn background_card(s: &State, jobs: &[awui_view::jobs::JobView]) -> El {
    use awui_view::status_stack::{StackGroup, group_default_open, jobs_head};
    let default = group_default_open(StackGroup::Background, phone_stack(), s.working);
    let open = group_open(s, "background", default);
    let running = jobs.iter().filter(|job| job.status == "running").count();
    let (title, meta) = jobs_head(running, jobs.len());
    let mut card = group_face(s, "background-card").child(group_head(s, "background", title, meta, open));
    if open {
        let mut body = col()
            .key("background-body")
            .w_full()
            .px(if status_in_panel(s) { 12.0 } else { 8.0 })
            .pb(10.0)
            .gap(6.0)
            .transition(Transition::opacity())
            .transition_motion(theme::SPRING_ANIM, theme::LEAVE);
        for job in jobs {
            body = body.child(crate::job_ui::job_card(s, job, crate::job_ui::Variant::Full));
        }
        card = card.child(body);
    }
    card
}

/// One todo row's mark (`TodoTree.tsx`'s `TodoIcon`): a check when done; while the chat works an
/// in-progress task turns, and at rest it wears the clock — started, not running now.
fn todo_mark(s: &crate::State, status: &str, text: &str, index: usize) -> El {
    let t = &s.theme;
    let slot = |child: El| el().key("todo-icon").size(18.0, 18.0).center().child(child);
    if awui_view::todo_tree::is_done(status) {
        slot(crate::completion::check(index, text, status, 13.0, t.ok))
    } else if awui_view::todo_tree::is_active(status) {
        if s.working {
            let rays = icon("todo-running", icons::RAYS, 12.0, t.accent);
            slot(if s.reduced { rays } else { crate::indicator::indicator(rays, rune::LoopSpec::rotation(2.6)) })
        } else {
            slot(icon("todo-stalled", icons::CLOCK, 13.0, t.muted))
        }
    } else {
        slot(icon("todo-circle", icons::CIRCLE, 13.0, t.muted))
    }
}

/// A job chip at a todo row's end (`TodoTree.tsx`'s `JobChip`): the job's id and state word,
/// carrying that state's ink on a tinted ground.
fn todo_job_chip(s: &State, job: &awui_view::jobs::ChatJob) -> El {
    let t = &s.theme;
    let (word, ink, glyph) = match job.status() {
        "running" => ("running", t.info, icons::RAYS),
        "done" => ("done", t.ok, icons::CHECK),
        "failed" => ("failed", t.danger, icons::X),
        "stopped" => ("stopped", t.danger, icons::X),
        other => (other, t.muted, icons::X),
    };
    let mark = icon("todo-job-glyph", glyph, 10.0, ink);
    let mark = if job.status() == "running" && !s.reduced { crate::indicator::indicator(mark, rune::LoopSpec::rotation(2.6)) } else { mark };
    row()
        .key(format!("todo-job-{}", job.id()))
        .gap(4.0)
        .center_y()
        .shrink()
        .radius(999.0)
        .clip_rounded(999.0)
        .help(format!("{}: {}", job.id(), awui_view::jobs::view_title(&awui_view::jobs::job_view(job)).unwrap_or(job.id())))
        .fill(ink.alpha(0.14))
        .px(7.0)
        .py(1.0)
        .child(mark)
        .child(text(format!("{} · {}", job.id(), word)).font(theme::mono_small()).color(ink).truncate())
}

/// The agent's checklist as its phase tree (`TodoTree.tsx`): each phase a head with its progress
/// ring, numeral, name and done/total, its tasks hanging under it, a task naming a background
/// job carrying that job's chip. A finished phase folds itself away until picked.
fn todos_card(s: &State) -> El {
    use awui_view::status_stack::{StackGroup, group_default_open};
    let open = group_open(s, "todos", group_default_open(StackGroup::Todos, phone_stack(), s.working));
    let done = s.todos.iter().filter(|x| awui_view::todo_tree::is_done(&x.status)).count();
    let card = stack_card(s, &s.theme, "todos-card").child(group_head(s, "todos", "Todos", format!("{done}/{}", s.todos.len()), open));
    if open { card.child(todos_body(s)) } else { card }
}

/// The checklist's phases, without a head of their own (the island's Plan section is this alone).
pub(crate) fn todos_body(s: &State) -> El {
    use awui_view::status_stack::phase_default_open;
    let t = &s.theme;
    {
        let mut body = col()
            .key("todos-body")
            .w_full()
            .px(if status_in_panel(s) { 12.0 } else { 0.0 })
            .pb(10.0)
            .gap(2.0)
            .transition(Transition::opacity())
            .transition_motion(theme::SPRING_ANIM, theme::LEAVE);
        let items: Vec<awui_view::todo_tree::TodoItem> = s.todos.iter().map(|todo| awui_view::todo_tree::TodoItem { phase: todo.phase.clone(), text: todo.text.clone(), status: todo.status.clone() }).collect();
        let tree = awui_view::todo_tree::todo_tree(&items);
        let all_jobs = awui_view::jobs::chat_jobs(&s.chat_items);
        let known: std::collections::HashSet<String> = all_jobs.iter().map(|job| job.id().to_string()).collect();
        let job_row = |text: &str| -> Vec<El> {
            awui_view::todo_tree::job_ids_in(text, &known).iter().filter_map(|id| all_jobs.iter().find(|job| job.id() == id)).map(|job| todo_job_chip(s, job)).collect()
        };
        let todo_row = |index: usize, item: &awui_view::todo_tree::TodoItem| {
            let finished = awui_view::todo_tree::is_done(&item.status);
            let active = awui_view::todo_tree::is_active(&item.status);
            let ink = if finished { t.muted } else if active { t.text } else { t.text_2 };
            let font = if active && !finished { TextStyle::new(13.0, 500.0).lh(19.5) } else { theme::small() };
            let mut r = row()
                .key(format!("todo-row-{index}"))
                .w_full()
                .min_h(26.0)
                .gap(6.0)
                .center_y()
                .child(todo_mark(s, &item.status, &item.text, index))
                .child(crate::completion::label(index, &item.text, &item.text, &item.status, font, if finished { t.muted } else { ink }, t.muted));
            for chip in job_row(&item.text) {
                r = r.child(chip);
            }
            r
        };
        let flat = tree.len() == 1 && tree[0].name.is_none();
        let mut index = 0usize;
        for (p, phase) in tree.iter().enumerate() {
            if flat {
                for item in &phase.items {
                    body = body.child(todo_row(index, item).px(if status_in_panel(s) { 0.0 } else { 8.0 }));
                    index += 1;
                }
                continue;
            }
            let total = phase.items.len();
            let finished = phase.done == total;
            let key = format!("todos-phase-{p}");
            let phase_open = group_open(s, &key, phase_default_open(phase.done, total));
            let mut head = row()
                .key(format!("todo-phase-head-{p}"))
                .w_full()
                .min_h(28.0)
                .px(8.0)
                .gap(8.0)
                .center_y()
                .radius(8.0)
                .role("button")
                .label(format!("{}, {}/{}", phase.name.as_deref().unwrap_or("Other"), phase.done, total))
                .expanded(phase_open)
                .focusable(true)
                .hover(t.hover())
                .on_press(move |st: &mut State| pick_group(st, &key.clone(), phase_open))
                .child(el().key(format!("todo-ring-{p}")).mr(4.0).size(14.0, 14.0).radius(7.0).border(2.0, if finished { t.ok } else if phase.active { t.accent } else { t.muted.alpha(0.35) }).fill(if finished { t.ok.alpha(0.2) } else { t.accent.alpha(0.0) }).shrink().center()
                    .child(if phase.active && !finished { el().key(format!("todo-ring-dot-{p}")).size(4.0, 4.0).radius(2.0).fill(t.accent) } else { el() }));
            if let Some(numeral) = &phase.numeral {
                head = head.child(text(numeral.clone()).font(TextStyle::new(13.0, 600.0).lh(19.5)).color(if finished { t.muted } else { t.accent }));
            }
            let name_font = TextStyle::new(13.0, 500.0).lh(19.5);
            head = head.child(text(phase.name.clone().unwrap_or_else(|| "Other".into())).key(format!("todo-phase-name-{p}")).font(name_font).color(if finished { t.muted } else { t.text }).truncate().grow(1.0).min_w(0.0));
            if tree.len() > 1 {
                head = head.child(text(format!("{}/{}", phase.done, total)).font(theme::count()).color(t.muted));
            }
            head = head.child(fold_mark(t, phase_open));
            body = body.child(head);
            if phase_open {
                // The branch indent (15 px margin + 11 px padding in the web): the tasks hang
                // under their phase, past its ring.
                let mut branch = col().key(format!("todo-branch-{p}")).ml(26.0).pr(if status_in_panel(s) { 0.0 } else { 8.0 }).pb(1.0).gap(0.0);
                for item in &phase.items {
                    branch = branch.child(todo_row(index, item));
                    index += 1;
                }
                body = body.child(branch);
            } else {
                index += phase.items.len();
            }
        }
        body
    }
}

/// The still's record (`status-todos` scenes): a working chat whose checklist runs in phases,
/// one task naming the running background job whose widget the Background group draws whole.
/// The job started a minute ago, so the shown-jobs window holds whenever the still runs.
pub(crate) fn todos_record(working: bool) -> serde_json::Value {
    let started = crate::wall_ms() - 60_000.0;
    let job = serde_json::json!({
        "id": "bg_1", "kind": "shell", "status": "running", "label": "npm run test:e2e:fast",
        "title": "Running the e2e suite", "startedAt": started as u64,
        "widget": {
            "title": "e2e fast · 12 tests", "stage": "running shard 3",
            "headline": {"text": "8", "label": "passed"},
            "blocks": [
                {"kind": "meter", "label": "tests done", "value": 0.75, "text": "9/12", "tone": "success"},
                {"kind": "bars", "label": "shards", "items": [{"label": "unit", "value": 3, "text": "3"}, {"label": "e2e", "value": 6, "text": "6"}]},
                {"kind": "text", "text": "waiting on shard 3"},
            ],
        },
    });
    serde_json::json!({
        "status": if working { "running" } else { "idle" }, "title": "Ship the diff view", "pending": [],
        "items": [
            {"kind": "user", "id": "u1", "text": "Ship the diff view", "at": 1_700_000_000_000_u64},
            {"kind": "tool", "id": "call-todos", "name": "todo_write", "category": "other", "args": "{}", "status": "done", "output": "", "truncated": false, "summary": "", "paths": [], "at": 1_700_000_001_000_u64, "endedAt": 1_700_000_002_000_u64,
             "facts": {"todos": [
                 {"phase": "Build", "text": "Normalize each harness's diff", "status": "completed"},
                 {"phase": "Build", "text": "Run the e2e suite as bg_1", "status": "in_progress"},
                 {"phase": "Ship", "text": "Tag the release", "status": "pending"},
             ]}},
            {"kind": "tool", "id": "call-bash", "name": "bash", "category": "command", "args": "{\"command\":\"npm run test:e2e:fast\"}", "status": "done", "output": "Backgrounded as job bg_1.", "truncated": false, "summary": "", "paths": [], "at": 1_700_000_003_000_u64, "endedAt": 1_700_000_004_000_u64, "jobs": [job]},
            {"kind": "assistant", "id": "a1", "text": "Suite is running in the background.", "at": 1_700_000_005_000_u64},
        ],
    })
}

pub fn scene_todos(s: &mut State, working: bool) {
    s.load_record(&todos_record(working).to_string());
}

/// One queued prompt: the web's queue glyph, text, and explicit edit/remove actions. The
/// matched key is the one its bubble takes in the transcript, so the prompt that starts flies out of this row.
fn queue_row(s: &State, q: &crate::Queued, index: usize) -> El {
    let t = &s.theme;
    let kind = if q.steering { "steering" } else { "follow-up" };
    let steering = q.steering;
    let edit_text = q.text.clone();
    let prompt = text(q.text.clone()).key(format!("queued-{}-{index}__prompt", q.id)).font(theme::small()).color(t.text_2).wrap().min_w(0.0).shrink();
    let body = col().key("queue-prompt-inset").child(if status_in_panel(s) { prompt } else { prompt.max_lines(2) });
    let editable = s.session.as_ref().is_none_or(|session| session.capability("supportsQueueEdit")
        && !(steering && session.capability("readOnlySteering")));
    let actions = editable && (crate::ui::narrow() || s.queue_hover == Some(index) || s.queue_focus == Some(index));
    // Web's composer keeps kind, glyphs and text on one row. Only `status_place: panel` stacks them.
    let inline = !status_in_panel(s) && s.queue_edit.is_none();
    row()
        .focusable(editable)
        .on_hover_change(move |s: &mut State, inside: bool, _tx: &mut rune::Tx| {
            if inside || s.queue_hover == Some(index) { s.queue_hover = inside.then_some(index); }
        })
        .on_focus_within_change(move |s: &mut State, inside: bool, _tx: &mut rune::Tx| {
            if inside || s.queue_focus == Some(index) { s.queue_focus = inside.then_some(index); }
        })
        .key(format!("queued-{}-{index}",q.id))
        .matched(crate::queue_ui::motion_key(&s.queued, index))
        .matched_motion(theme::SPRING_ANIM)
        // `.stack-queue > .stack-row`: a queued row fades in with `stack-grow` (0.18 s, `--ease-out`).
        .transition(Transition::opacity())
        .transition_motion(theme::ENTER, rune::Anim::INSTANT)
        .transition_opacity_motion(theme::ENTER, rune::Anim::INSTANT)
        .w_full()
        .min_h(36.0)
        .px(if inline { 8.0 } else { 12.0 })
        .py(7.0)
        .gap(if inline { 8.0 } else { 10.0 })
        .radius(if inline { 8.0 } else { 0.0 })
        .items_start()
        .hover(t.hover())
        .child(if inline {
            let kind = row().key("queue-inline-kind").gap(8.0).center_y().mt(2.0)
                .child(lead(icon("lead", if q.steering { icons::STEER } else { icons::QUEUE }, 13.0, t.muted)))
                .child(text(if q.steering { "Steer now" } else { "Queue (follow-up)" }).font(TextStyle::new(12.0, 600.0).lh(16.0)).color(t.muted).max_lines(2));
            row().grow(1.0).w_full().min_w(0.0).gap(8.0).items_start().child(kind.shrink_by(0.0)).child(body.grow(1.0).min_w(0.0).shrink())
        } else {
            col().grow(1.0).w_full().min_w(0.0).items_start()
                .child(row().w_full().gap(10.0).center_y().child(el().w(14.0).h(18.0).center().child(icon("lead", icons::QUEUE, 14.0, t.muted))).child(text(if q.steering { "Steer now" } else { "Queue (follow-up)" }).font(theme::label()).color(t.faint()).max_lines(2).grow(1.0).min_w(0.0)))
                .child(body)
        })
        .children(actions.then(|| small_icon(format!("edit-{}",q.id), icons::EDIT, &format!("Edit the queued {kind}"), t, move |s: &mut State| s.edit_queued(&edit_text, steering))))
        .children(actions.then(|| small_icon(format!("drop-{}",q.id), icons::X, &format!("Remove the queued {kind}"), t, move |s: &mut State| crate::queue_ui::remove(s, steering, index))))
        .children(s.queue_busy.then(|| icon("queue-pending", icons::CLOCK, 12.0, t.muted)))
}

/// The chain's card (`.stack-chain`): a paused chain says why it waits and offers Resume and
/// Clear; each step names its place (Then, and then), its words, and a remove mark that puts
/// the remaining steps back whole.
pub(crate) fn chain_card(s: &State, chain: &[crate::chain_ui::ChainStep]) -> El {
    let t = &s.theme;
    let mut card = group_face(s, "chain-card");
    let paused = crate::chain_ui::paused(s);
    if let Some(reason) = &paused {
        let resume = rune_kit::Button::new("Resume")
            .variant(rune_kit::ButtonVariant::Outline)
            .control_size(rune_kit::ControlSize::Small)
            .on_press(|s: &mut State| crate::chain_ui::resume(s))
            .build(&s.kit)
            .key("chain-resume");
        let clear = rune_kit::Button::new("Clear")
            .variant(rune_kit::ButtonVariant::Ghost)
            .control_size(rune_kit::ControlSize::Small)
            .on_press(|s: &mut State| crate::chain_ui::clear(s))
            .build(&s.kit)
            .key("chain-clear");
        card = card.child(
            lane(s, row())
                .key("chain-paused")
                .w_full()
                .min_h(36.0)
                .gap(8.0)
                .center_y()
                .role("status")
                .label(format!("Paused: {reason}"))
                .child(icon("chain-warn", icons::WARNING, 13.0, t.warn))
                .child(text(format!("Paused: {reason}")).font(theme::small()).color(t.text_2).truncate().grow(1.0).min_w(0.0).shrink())
                .child(resume)
                .child(clear),
        );
    }
    for (n, step) in chain.iter().enumerate() {
        if n > 0 || paused.is_some() {
            card = card.child(ui::hairline(t));
        }
        card = card.child(chain_row(s, step, n));
    }
    card
}

fn chain_row(s: &State, step: &crate::chain_ui::ChainStep, n: usize) -> El {
    let t = &s.theme;
    let glyph = match step {
        crate::chain_ui::ChainStep::Send { .. } => icons::QUEUE,
        crate::chain_ui::ChainStep::Handoff { .. } => icons::SWAP,
    };
    let words = crate::chain_ui::step_text(s, step);
    let id = step.id().to_string();
    lane(s, row())
        .key(format!("chain-row-{n}"))
        .w_full()
        .min_h(36.0)
        .gap(10.0)
        .center_y()
        .hover(t.hover())
        .child(lead(icon("lead", glyph, 14.0, t.muted)))
        .child(text(if n == 0 { "Then, after the run" } else { "and then" }).font(theme::label()).color(t.faint()))
        .child(text(words.clone()).font(theme::small()).color(t.text).truncate().grow(1.0).min_w(0.0).label(words))
        .child(small_icon(format!("chain-remove-{id}"), icons::X, &format!("Remove step {} of the chain", n + 1), t, move |s: &mut State| crate::chain_ui::remove_step(s, &id)))
}

fn small_icon(key: String, path: Glyph, label: &str, t: &Theme, on_press: impl Fn(&mut State) + 'static) -> El {
    el()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .size(26.0, 26.0)
        .radius(7.0)
        .hover(t.active())
        .center()
        .on_press(on_press)
        .child(icon("glyph", path, 14.0, t.muted))
}

// -------------------------------------------------------------------- composer

/// The next prompt the chat's model suggests, while the composer can take it: the box empty, nothing attached or being dictated,
/// no send on its way. The chat's own side of the rule is `awui_view::suggestion`.
pub(crate) fn suggestion(s: &State) -> Option<&str> {
    let c = &s.composer;
    let empty = s.draft.text.is_empty() && c.images.is_empty() && c.pastes.is_empty() && c.pending_paste.is_none();
    if !empty || s.sending() || c.dragging || s.working || s.compacting || s.voice.speaking() || crate::remote_ui::open_remote(s).is_some_and(|remote| remote.read_only) { return None; }
    s.declined_suggestions.offered(&s.session.as_ref()?.value)
}

/// Tab, the right arrow or the key itself: the words become the draft, the caret after them. Nothing is sent.
pub(crate) fn take_suggestion(s: &mut State) -> bool {
    let Some(words) = suggestion(s).map(str::to_string) else { return false };
    let mut draft = rune::TextEdit::new(&words);
    draft.focused = true;
    draft.set_caret(words.len());
    s.draft = draft;
    true
}

/// A chat at rest whose model suggested what to ask next.
pub(crate) fn suggestion_scene(s: &mut State, words: &str) {
    crate::island_ui::scene_clean(s, false);
    if let Some(session) = &mut s.session {
        session.value["status"] = "idle".into();
        session.value["suggestion"] = words.into();
    }
}

fn ghost(s: &State, words: &str) -> El {
    let t = &s.theme;
    let style = appearance_ui::scale_text(TextStyle::new(15.0, 400.0).lh(22.5), s.appearance.text_scale);
    row()
        .key("composer-ghost")
        .w_full()
        .px(2.0)
        .py(4.0)
        .gap(8.0)
        .items_end()
        .transition(Transition::opacity())
        .transition_motion(theme::ENTER, rune::Anim::INSTANT)
        .child(text(words.to_string()).font(style).color(t.muted).min_w(0.0).shrink().wrap())
        .child(crate::palette_ui::keycap("⇥ Tab", t).key("key-tab").role("button").label("Use suggested prompt").mb(1.0).hover(t.hover()).on_press(|s: &mut State| { take_suggestion(s); }))
}

fn composer(s: &State, layer: &mut Vec<El>) -> El {
    let t = &s.theme;
    let sigma = s.blur_sigma();
    // The solid tier is opaque when there is no blur, so text never shows through it.
    let glass = if sigma > 0.0 { t.dock().alpha(0.92) } else { t.dock() };

    let input_kit = text_kit(s);
    let suggested = suggestion(s);
    let field = rune_kit::TextArea::new(&s.draft)
        .label("Message")
        .plain()
        .width(None)
        .rows(1)
        .auto_grow(1, 12)
        .max_height(260.0)
        .wrap_anywhere()
        .placeholder(if suggested.is_some() { "" } else if crate::remote_ui::open_remote(s).is_some_and(|remote| remote.read_only) { "This linked chat is read only." } else if s.working { "Working · Steer the agent, or queue a follow-up…" } else { "Message the agent…" })
        .on_edit(|s: &mut State| &mut s.draft)
        .on_submit(|s: &mut State, tx: &mut rune::Tx| s.send_mode(if s.working { s.effective_followup() } else { crate::composer_send::SendMode::Normal }, tx))
        .on_key(|s: &mut State, ev: &rune::KeyEvent, tx: &mut rune::Tx| {
            // The @/#// popover claims arrows, Tab, Enter and Escape while it is up.
            if crate::mention_ui::menu_key(s, ev, tx) { return true; }
            crate::composer_keys::composer_key(s, ev, tx)
        })
        .on_input_paste(|s: &mut State, content: &rune::ClipboardContent, _tx: &mut rune::Tx| {
            // Consumed when an image attached or the big-paste offer took the blob; otherwise the
            // editor inserts the text as usual.
            crate::composer_images::handle_paste(s, content)
        })
        .on_focus_change(|s: &mut State, focused, _tx| s.draft.focused = focused)
        .build(&input_kit)
        .key("composer-input")
        .px(2.0)
        .py(4.0);
    // The suggestion sits exactly where it lands when taken, and gives the empty box its height: the box lies over it whole.
    let field = match suggested {
        Some(words) => el().key("composer-write").w_full()
            .child(field.description(format!("Suggested: {words}. Press Tab to use it.")).absolute(0.0, 0.0).w_full().h_full())
            .child(ghost(s, words)),
        None => el().key("composer-write").w_full().child(field),
    };

    // The row never overflows: as the chat column narrows, what gives way is chosen by how much it says, not by where it sits.
    // Tier 0 shows everything; 1 drops the two extra attach buttons; 2 keeps the branch as a mark with no words, shows the
    // permission as its shield alone and drops the context figure; 3 drops the branch and the agent chip's words; 4 moves
    // attach, permission and Send onto their own row. The model ellipsises to a floor and the effort keeps its
    // word at every tier (the web's folded phone chip keeps the model sentence too), so the chips and Send never go.
    let tier = tier_for(ui::chat_width());
    let narrow = tier >= 4;
    let mut bar = row().key("composer-bar").w_full().h(40.0).gap(6.0).center_y();
    // 6 px into the card's gutter, so its glyph stands on the draft's left edge.
    let attach = ui::composer_tool("attach", icons::IMAGE, "Attach images", t.muted, t, 32.0).ml(-6.0).on_press(|_s: &mut State, tx: &mut rune::Tx| crate::composer_images::pick_images(tx));
    let mut attach = Some(attach);
    if !narrow { bar = bar.child(attach.take().expect("attach is placed once")); }
    // The voice button sits after Attach and before Stash, as the web's composer-bar does; it is
    // absent when no provider is configured (`s.voice.mode` is None).
    if let Some(voice) = crate::voice_ui::composer_button(s) {
        bar = bar.child(voice);
    }
    // The screenshot capture is not wired on the native host yet, so its button stays hidden rather than
    // inert (the parity audit's rule: no Attach affordance that nothing answers).
    // The stash button shows at the widest tier, and at every narrower one while it holds drafts
    // (the web's phone rule: nothing parked is ever out of reach).
    if tier == 0 || !s.prefs.stashed().is_empty() {
        bar = bar.child(crate::stash_ui::button(s));
    }
    bar = bar.child(composer_pickers(s, tier));
    // One running send, its alternatives, and Stop. The mode above the row is the actual action.
    if s.working {
        layer.push(el().key("running-send-mode").role("status").label(format!("{} · Enter", crate::composer_send::send_label(s.effective_followup()))).absolute(0.0, 0.0).size(1.0, 1.0));
    }
    fn send_more(s: &State) -> El {
        let t = &s.theme;
        // The web's icon-only caret: its accessible name is never visible text.
        row()
            .key("seg-send-more")
            .role("button")
            .label("More send actions")
            .focusable(true)
            .size(32.0, 32.0)
            .radius(16.0)
            .center()
            .border(1.0, t.hairline_strong())
            .hover(t.hover())
            .expanded(s.composer.send_menu)
            .on_press(|s: &mut State| s.pop(4))
            .press_on_return()
            .focus_selected(s.composer.send_menu)
            .child(icon("send-more-chevron", icons::CHEVRON_DOWN, 12.0, t.muted))
    }
    // The actual action and its caret, 4 px apart: one pair, well clear of Stop.
    let sending = |s: &State, narrow| row().key("running-send").gap(4.0).min_w(0.0).center_y().child(running_send_action(s, narrow)).child(send_more(s));
    let permission = permission_supported(s);
    let controls = if narrow {
        // The phone's second row: attach, permission (its shield alone while a run needs the room), the run's
        // actual action and caret, then Stop last. The first row is the capsule's, out to Send's right edge.
        let mut actions = row().key("composer-actions-narrow").w_full().h(40.0).gap(6.0).center_y().children(attach);
        if permission { actions = actions.child(permission_pill(s, s.working)); }
        if s.working {
            actions = actions.child(sending(s, true));
        }
        actions = actions.child(el().grow(1.0).min_w(0.0)).child(send_button(s));
        col().key("composer-controls").w_full().gap(4.0).child(bar).child(actions)
    } else {
        if permission { bar = bar.child(permission_pill(s, tier >= 2)); }
        if tier <= 2 {
            if let Some(chip) = branch_chip(s, tier >= 2) {
                bar = bar.child(chip);
            }
        }
        bar = bar.child(el().grow(1.0).min_w(0.0));
        if tier <= 1 {
            if let Some(context) = context_figure(s) { bar = bar.child(context); }
        }
        if s.working {
            // 12 px before Stop: the row's 6 px on either side of nothing.
            bar = bar.child(sending(s, false)).child(el().w(0.0));
        }
        bar.child(send_button(s))
    };

    layer.push(row().key("composer-actions").gap(6.0).center_y());
    let menu_anchor = crate::menus_ui::menus(s, layer);
    crate::stash_ui::menu(s, layer);

    let focused = s.composer_focus || s.draft.focused;
    let mut card = col()
        .key("composer-card")
        .w_full()
        .max_w(ui::dock_col(s))
        .gap(0.0)
        .px(14.0)
        .pt(if appearance_ui::compact(s) { 8.0 } else { 12.0 })
        .pb(if appearance_ui::compact(s) { 7.0 } else { 10.0 })
        .radius(20.0)
        .fill(glass)
        .backdrop_blur(sigma)
        .border(1.0, if focused { Color::TRANSPARENT } else { t.hairline() })
        // The composer accepts OS drops of image files (image chips) and other paths (@references).
        .on_drop_files(|s: &mut State, paths: &[std::path::PathBuf], _tx: &mut rune::Tx| crate::composer_images::drop_files(s, paths))
        .on_drop_hover(|s: &mut State, inside: bool, _tx: &mut rune::Tx| s.composer.dragging = inside);
    if let Some(note) = crate::composer_images::note_line(s) {
        card = card.child(note);
    }
    if let Some(chips) = crate::composer_images::composer_chips(s) {
        card = card.child(chips);
    }
    card = card.child(field);
    if crate::context_details::data(s).is_none() {
        // The web keeps a large draft's estimate when no harness can supply a percentage.
        if let Some(draft) = s.context_data.as_ref().and_then(|data| data.draft.as_ref()) {
            card = card.child(text(draft.label.clone()).font(theme::label()).color(if draft.near { t.warn } else { t.muted }).mt(4.0));
        }
    }
    let bar_top = if crate::ui::window_width() <= 600.0 { 2.0 } else { 6.0 };
    card = card
        .child(controls.mt(bar_top))
        .child(menu_anchor)
        .matched("start-card")
        .matched_motion(theme::SPRING_ANIM)
        // Its resize runs on the dock's clock (`useMorph`'s `--spring`), so its bottom edge holds while its top rises.
        .frame_motion(if s.dock_shrink_seen { rune::Curve::tween_proportional(0.12, theme::EASE_OUT) } else { rune::Anim::from(theme::SPRING_ANIM) });
    if let Some(menu) = crate::mention_ui::mention_menu(s, layer) {
        card = card.child(menu);
    }
    if let Some(note) = crate::stash_ui::note_line(s) {
        card = card.child(note);
    }
    // The focus pulse (composer_pulse.rs): focus entering the card from outside arms the ring's
    // expand-and-settle at the State clock; focus leaving the card clears a running pulse, so a
    // quick refocus from outside starts a second one. Focus moving between the card's own
    // descendants (a menu the composer opened, its chips) fires neither arm.
    card = card.on_focus_within_change(|s: &mut State, within, _tx: &mut rune::Tx| {
        s.composer_focus = within;
        if within && s.draft.focused { crate::composer_pulse::arm(crate::composer_pulse::COMPOSER, s.now); }
        else { crate::composer_pulse::clear(crate::composer_pulse::COMPOSER); }
    });
    crate::ui::composer_surface(crate::ui::glass_rim(card, t), t, focused, crate::composer_pulse::COMPOSER)
}

/// How much of the composer's bar fits at a chat-column width, from the measured sizes of its parts (the chip group is about
/// 330 px, the permission pill 110, the branch chip up to 160, the context figure 66, Send 50): 0 everything; 1 without the two extra
/// attach buttons; 2 the permission as its shield, the branch as a mark, no context figure; 3 without the branch and with the
/// agent chip as its mark alone; 4 also without the attach button, with permission and Send on their own row. The model word
/// ellipsises toward `MODEL_MIN_W` and the effort word never shrinks, at any width.
pub fn tier_for(width: f32) -> u8 {
    match width {
        w if w >= 1000.0 => 0,
        w if w >= 900.0 => 1,
        w if w >= 740.0 => 2,
        w if w >= 540.0 => 3,
        _ => 4,
    }
}

/// The branch the chat is on (the git strip's `⎇ main`, folded into the bar so the dock is one card): the server's own
/// answer once the GitHub status is read, the sample's with no server. It opens the GitHub pane. `mark_only` keeps just the icon.
fn branch_chip(s: &State, mark_only: bool) -> Option<El> {
    let t = &s.theme;
    let (name, ahead) = match (&s.github.status, s.session.is_some()) {
        (Some(g), _) => (g.branch.clone()?, g.remote_ahead),
        (None, false) => ("rust-spike-rune".to_string(), 2),
        (None, true) => return None,
    };
    let shown = if name.chars().count() > 18 { format!("{}…", name.chars().take(17).collect::<String>()) } else { name.clone() };
    let mut r = row()
        .key("branch-chip")
        .role("button")
        .label(format!("Branch {name}"))
        .focusable(true)
        .h(32.0)
        .px(12.0)
        .gap(6.0)
        .radius(CAPSULE_R)
        .center_y()
        .fill(t.hover())
        .hover(t.active())
        .on_press(|s: &mut State| s.open_github())
        .child(icon("branch", icons::FORK, 14.0, t.muted));
    if !mark_only {
        r = r.child(text(shown).font(theme::pill_label()).color(t.text_2).truncate().min_w(0.0));
        if ahead > 0 {
            r = r.child(text(format!("↑{ahead}")).font(theme::label()).color(t.muted));
        }
    }
    r = r.press_scale(theme::PILL_PRESS).press_motion(theme::PRESS_DOWN, theme::PRESS_UP);
    Some(crate::ripple::on(r, "branch-chip", CAPSULE_R, t.text, 0.12))
}

/// The model's word never ellipsises below this (about five characters and the "…" at the chip's
/// face): below it a chip stops naming its choice, which is the defect the web's folded phone chip
/// also guards (its box shrinks, then the chip, never to nothing).
const MODEL_MIN_W: f32 = 52.0;

/// The composer row's one shape (composer.css's capsules): 32 px high, fully round, 12 px inside the round ends and
/// 8 px either side of a rule between segments.
pub(crate) const CAPSULE_R: f32 = 16.0;

/// The 1 x 14 px rule at a joined segment's leading edge. Drawn over the segment, so the whole 32 px stays its target.
pub(crate) fn segment_rule(t: &Theme, phone: bool) -> El {
    el().key("segment-rule").absolute(0.0, if phone { 15.0 } else { 9.0 }).size(1.0, 14.0).fill(t.hairline_strong())
}

/// The primary-agent trigger ahead of the composer pill (the web's `.agent-trigger`): a quiet trigger
/// with no face of its own. Narrow tiers spend its words first, keeping its mark and chevron.
fn agent_chip(s: &State, tier: u8) -> El {
    let t = &s.theme;
    let open = s.picker.as_ref().is_some_and(|p| p.kind == crate::picker_ui::PickKind::Agent);
    let mut chip = row()
        .key("agent-chip")
        .role("button")
        .label(crate::picker_ui::agent_chip_label(s))
        .focusable(true)
        .expanded(open)
        .h(32.0)
        .pl(12.0)
        .pr(12.0)
        .gap(6.0)
        .radius(CAPSULE_R)
        .shrink().min_w(0.0)
        .max_w(230.0)
        .center_y()
        .fill(if open { t.active() } else { Color::TRANSPARENT })
        .hover(t.active())
        .on_press(|s: &mut State| {
            if s.picker.as_ref().is_some_and(|p| p.kind == crate::picker_ui::PickKind::Agent) { crate::picker_ui::close(s); } else { s.open_agent_picker(); }
        })
        .child(icon("lead", icons::SPARK, 16.0, t.muted));
    if tier < 3 {
        chip = chip.child(text(crate::picker_ui::agent_chip_text(s).as_str()).font(theme::pill_label()).color(t.text_2).truncate().min_w(0.0).max_w(150.0));
    }
    chip.child(icon("chevron", icons::CHEVRON_DOWN, 12.0, t.muted).rotate(if open { std::f32::consts::PI } else { 0.0 }).rotate_motion(theme::PILL_TURN))
}

/// The chat's harness name, falling back to the capitalised harness id before bootstrap loads the list.
fn harness_display_name(s: &State, id: &str) -> String {
    s.harnesses.iter().find(|h| h.id == id).map(|h| h.display_name.clone()).unwrap_or_else(|| {
        let mut chars = id.chars();
        match chars.next() {
            Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
            None => "Agent".into(),
        }
    })
}

/// The harness chip that leads the chat's split pill (ComposerControls' HandoffChip): the chat harness's
/// mark and name, opening the handoff target chooser. The mark alone carries the harness's hue; a disposed
/// chat or one with no other harness dims it.
fn handoff_chip(s: &State) -> El {
    let t = &s.theme;
    let own = s.session.as_ref().and_then(|session| session.value["harnessId"].as_str()).unwrap_or("");
    let harness = s.harnesses.iter().find(|h| h.id == own);
    let name = harness_display_name(s, own);
    let hue = harness.map_or(t.muted, |h| crate::harness_mark::accent(t, &h.accent));
    let ink = theme::srgb_mix(hue, t.text, 0.20);
    let mark = match harness {
        Some(h) => crate::start_extras_ui::harness_mark_el(h, 16.0, ink, "handoff-agent-mark"),
        None => crate::start_extras_ui::fallback_mark_el(16.0, ink, "handoff-agent-mark"),
    };
    let disposed = s.session.as_ref().is_some_and(|session| session.value["status"].as_str() == Some("disposed"));
    let has_other = s.harnesses.is_empty() || s.harnesses.iter().any(|h| h.id != own && h.available && !h.capabilities.web_only);
    let enabled = !disposed && has_other;
    let mut chip = row()
        .key("handoff-chip")
        .role("button")
        .label(format!("Hand off from {name} to another harness"))
        .focusable(enabled)
        .disabled(!enabled)
        .h(32.0)
        .pl(12.0)
        .pr(8.0)
        .gap(6.0)
        .shrink().min_w(32.0)
        .max_w(180.0)
        .center_y()
        .hover(t.active())
        .on_press(|s: &mut State| { s.close_pops(); s.open_handoff_menu(); })
        .child(mark)
        .child(text(name).font(theme::pill_label()).color(t.text_2).truncate().min_w(0.0))
        .child(icon("chevron", icons::CHEVRON_DOWN, 12.0, t.muted));
    if !enabled { chip = chip.opacity(0.6); }
    chip
}

/// The chat composer's picker row (the web's `.composer-pickers`): an optional primary-role trigger,
/// then the joined pill of the harness, model and effort. The agent is a separate quiet trigger 6 px
/// ahead of the pill, not a fourth segment inside it.
fn composer_pickers(s: &State, tier: u8) -> El {
    // The primary-agent chip is a harness setting, not a composer control: a harness that
    // declares no roles (Pi, omp, Awui) would only ever say "Harness default" here. The
    // web hides it on the same capability and shows it on the start screen only when the
    // harness lists roles.
    let roles = match s.session.as_ref() {
        Some(session) => session.value["capabilities"]["supportsAgentSelection"].as_bool().unwrap_or(false),
        None => s.harnesses.iter().find(|harness| harness.id == s.start.harness).is_some_and(|harness| harness.capabilities.supports_agent_selection) && !s.start.catalog.agents.is_empty(),
    };
    let inner = rune::memo::layout_with("composer-card", |r| (r[2] - 28.0).max(160.0)).unwrap_or(928.0);
    let mut row = row().key("composer-pickers").gap(6.0).min_w(0.0).max_w(inner).shrink().center_y();
    if roles { row = row.child(agent_chip(s, tier)); }
    row.child(chip_group(s))
}

/// The joined chat pill (`.composer-pill` / `.chip-group`): the harness chip leads, then model and
/// effort on the shared face with one height (32 px) and no fill of their own, each with its own
/// chevron. The wrapper has the face and clips the outer corners; a short rule stands at each seam.
fn chip_group(s: &State) -> El {
    let t = &s.theme;
    let model_open = s.picker.as_ref().is_some_and(|p| p.kind == crate::picker_ui::PickKind::Model && p.host != crate::picker_ui::PickerHost::Side);
    let effort_title = awui_view::model_label::level_title(&s.effort_label());
    let inner = rune::memo::layout_with("composer-card", |r| (r[2] - 28.0).max(160.0)).unwrap_or(928.0);
    let mut group = row().key("chip-group").h(32.0).min_w(0.0).shrink().max_w(inner).radius(CAPSULE_R).clip_rounded(CAPSULE_R).fill(t.hover());
    group = group.child(handoff_chip(s));
    let label = text(s.model.as_str()).font(theme::pill_label()).color(if model_open { t.text } else { t.text_2 }).min_w(MODEL_MIN_W).truncate().max_w(240.0);
    let label = match s.session.as_ref().and_then(|session| session.value["config"]["model"].as_str()) {
        Some(key) => label.key(format!("model-label-{key}")).transition_motion(rune::Anim::INSTANT, rune::Anim::INSTANT).matched(format!("choice-model-{key}")).matched_motion(theme::SPRING_ANIM),
        None => label,
    };
    let model = row()
        .key("model-chip")
        .role("button")
        .label("Model")
        .focusable(true)
        .expanded(model_open)
        .h(32.0)
        .px(8.0)
        .gap(6.0)
        .shrink_by(20.0)
        .min_w(MODEL_MIN_W + 36.0)
        .center_y()
        .fill(if model_open { t.active() } else { Color::TRANSPARENT })
        .hover(t.active())
        .on_press(|s: &mut State| {
            if s.picker.as_ref().is_some_and(|p| p.kind == crate::picker_ui::PickKind::Model) { crate::picker_ui::close(s); } else { s.open_model_picker(""); }
        })
        .on_key(|s: &mut State, k: &rune::KeyEvent, _tx: &mut rune::Tx| {
            // Type-ahead: a letter on the focused chip opens the picker already searched.
            if s.picker.is_some() { return false; }
            match k.key {
                rune::Key::Text(ref c) if c.chars().all(char::is_alphanumeric) && !k.mods.ctrl && !k.mods.cmd && !k.mods.alt => { s.open_model_picker(c); true }
                _ => false,
            }
        })
        .press_scale(theme::PILL_PRESS)
        .press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
        .child(segment_rule(t, false))
        .child(label)
        .child(icon("chevron", icons::CHEVRON_DOWN, 12.0, t.muted).rotate(if model_open { std::f32::consts::PI } else { 0.0 }).rotate_motion(theme::PILL_TURN));
    let model = crate::ripple::on(model, "model-chip", 0.0, t.text, 0.16);
    let effort = row()
        .key("effort-chip")
        .role("button")
        .label("Effort")
        .focusable(true)
        .expanded(s.effort_open)
        .h(32.0)
        .pl(8.0)
        .pr(12.0)
        .gap(6.0)
        .min_w(0.0)
        .center_y()
        .fill(if s.effort_open { t.active() } else { Color::TRANSPARENT })
        .hover(t.active())
        .on_press(|s: &mut State| s.pop(1))
        .press_scale(theme::PILL_PRESS)
        .press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
        .child(segment_rule(t, false))
        .child({
            let label = text(effort_title).font(theme::pill_label()).color(if s.effort_open { t.text } else { t.text_2 });
            if s.effort_open { label } else { s.effort_motion(label) }
        })
        .child(icon("effort-chevron", icons::CHEVRON_DOWN, 12.0, t.muted).rotate(if s.effort_open { std::f32::consts::PI } else { 0.0 }).rotate_motion(theme::PILL_TURN));
    let effort = crate::ripple::on(effort, "effort-chip", 0.0, t.text, 0.16);
    let settings = row().key("chip-group-settings").h(32.0).min_w(0.0).shrink_by(20.0).child(model).child(effort);
    group.child(settings)
}

/// Whether the shown surface has a permission mode at all: the chat's declared capability
/// (and the modes the harness lists), or the start screen's harness. Pi offers none, so
/// its composer must not draw a control the server refuses with 400.
fn permission_supported(s: &State) -> bool {
    match s.session.as_ref() {
        Some(session) => session.value["capabilities"]["supportsPermissionMode"].as_bool().unwrap_or(false)
            && session.value["config"]["permissionModes"].as_array().is_some_and(|modes| !modes.is_empty()),
        None => {
            let harnesses = if s.start.harnesses.is_empty() { &s.harnesses } else { &s.start.harnesses };
            harnesses.iter().find(|harness| harness.id == s.start.harness).is_some_and(|harness| harness.capabilities.supports_permission_mode)
                && !s.start.catalog.permission_modes.is_empty()
        }
    }
}

/// Whether the chat's current permission mode is flagged cautious (the web's is-caution warn wash).
fn permission_caution(s: &State) -> bool {
    s.session.as_ref()
        .and_then(|session| session.value["config"]["permissionModes"].as_array())
        .and_then(|modes| modes.iter().find(|mode| mode["id"].as_str() == Some(s.permission.as_str())))
        .and_then(|mode| mode["caution"].as_bool())
        .unwrap_or(false)
}

fn permission_pill(s: &State, compact: bool) -> El {
    let t = &s.theme;
    let caution = permission_caution(s);
    let open = s.perm_open;
    let mut chip = row()
        .key("permission-chip")
        .role("button")
        .label("Permission mode")
        .expanded(open)
        .on_press(|s: &mut State| s.pop(2))
        .focusable(true)
        .press_scale(theme::PILL_PRESS)
        .press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
        .h(32.0)
        .pl(12.0)
        .pr(12.0)
        .gap(6.0)
        .radius(CAPSULE_R)
        .center_y()
        .fill(if caution { t.warn.alpha(0.16) } else if open { t.active() } else { t.hover() })
        .hover(if caution { t.warn.alpha(0.16) } else { t.active() })
        .child(icon("shield", icons::SHIELD, 14.0, if caution { t.warn } else { t.ok }))
        .child(if compact { el() } else { text(s.permission.clone()).font(theme::pill_label()).color(if caution { t.text } else { t.text_2 }).truncate().min_w(0.0) })
        .child(icon("chevron", icons::CHEVRON_DOWN, 12.0, t.muted).rotate(if open { std::f32::consts::PI } else { 0.0 }).rotate_motion(theme::PILL_TURN));
    if caution { chip = chip.border(1.0, t.warn.alpha(0.40)); }
    crate::ripple::on(chip, "permission-chip", CAPSULE_R, t.text, 0.16)
}

/// A composer action: outlined by default; optionally interrupted by a capability's disabled state.
/// The solid primary action: arrow first and the shared 6px gap before its one-line label.
/// One whole element keeps the entire glyph-and-label area clickable, like the web pill.
fn running_send_action(s: &State, narrow: bool) -> El {
    let t = &s.theme;
    let mode = s.effective_followup();
    let label = crate::composer_send::send_label(mode);
    row()
        .key("seg-running-send")
        .role("button")
        .label(label)
        .focusable(true)
        .h(32.0)
        .pl(11.0)
        .pr(14.0)
        .gap(6.0)
        .radius(CAPSULE_R)
        .center_y()
        .min_w(0.0)
        // Reserve the phone row's Stop, More and gaps. The Queue label truncates
        // inside its pill rather than turning Stop into an edge-hanging circle.
        .max_w(if narrow { 126.0 } else { 300.0 })
        .fill(t.accent)
        .hover(t.accent_hover)
        .on_press(move |s: &mut State, tx: &mut rune::Tx| s.send_mode(mode, tx))
        .child(icon("running-send-arrow", icons::ARROW_UP, 14.0, t.accent_fg))
        .child(text(label).key("running-send-label").font(TextStyle { weight: 600.0, ..theme::pill_label() }).color(t.accent_fg).truncate().min_w(0.0))
}

/// The context figure: a small ring that fills, and its share beside it.
fn context_figure(s: &State) -> Option<El> {
    let data = crate::context_details::data(s)?;
    Some(row()
        .key("context-figure")
        .role("button")
        .label(data.label())
        .expanded(s.context_details_open)
        .focusable(true)
        .gap(6.0)
        .center_y()
        .h(32.0)
        .px(6.0)
        .radius(CAPSULE_R)
        .hover(s.theme.active())
        .motion(theme::PRESS)
        .on_press(crate::open_context_details_from_composer)
        .child(crate::context_details::pie_at(data, &s.theme, 18.0, s.context_sweep.shown(data.share().unwrap_or(0.0).clamp(0.0, 1.0))))
        .child(text(format!("{:.0}%", data.percent().round())).font(theme::label()).color(data.ink(&s.theme))))
}

/// Send, or Stop while a run is going: a 40 px round button, the accent with an up arrow, the
/// danger wash with a square, or the disabled quiet face (muted glyph on the hover surface).
pub(super) fn send_button(s: &State) -> El {
    let t = &s.theme;
    if s.working {
        let status = s.session.as_ref().and_then(|sess| sess.value.get("status")).and_then(|v| v.as_str());
        let stopping = status == Some("stopping");
        let btn = el()
            .key("composer-send")
            .role("button")
            .label("Stop the agent")
            .disabled(stopping)
            .focusable(!stopping)
            .size(40.0, 40.0)
            .radius(20.0)
            .motion(theme::PRESS)
            .press_scale(theme::PILL_PRESS).press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
            .center()
            .child(stop_orbit(s));
        if stopping {
            return btn
                .fill(t.hover())
                .hover(t.hover())
                .child(crate::indicator::indicator(icon("sending", icons::RAYS, 14.0, t.muted), rune::LoopSpec::rotation(2.6)));
        }
        let b = btn
            .fill(t.danger.alpha(0.30))
            .hover(t.danger.alpha(0.40))
            .border(1.0, t.danger.alpha(0.55))
            .on_press(|st: &mut State| st.stop_run())
            .child(el().key("send-state-glyph")
                .transition(Transition::scale(0.85).combined(Transition::opacity()))
                .transition_motion(theme::PRESS_DOWN, theme::LEAVE)
                .transition_opacity_motion(theme::PRESS_DOWN, theme::LEAVE)
                .child(icon("stop", icons::STOP, 14.0, t.danger)));
        crate::ripple::on(b, "composer-send", 20.0, t.danger, 0.30)
    } else {
        let value = crate::composer_send::image_only_text(&s.draft.text, &s.composer.refs);
        let closed = s.session.as_ref().and_then(|sess| sess.value.get("status")).and_then(|v| v.as_str()) == Some("disposed");
        let disabled = value.is_empty() || s.draft.text.len() > crate::composer_send::MAX_MESSAGE_CHARS || s.sending() || closed;
        let btn = el()
            .key("composer-send")
            .role("button")
            .label("Send")
            .disabled(disabled)
            .focusable(!disabled)
            .size(40.0, 40.0)
            .radius(20.0)
            .motion(theme::PRESS)
            .press_scale(theme::PILL_PRESS).press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
            .center()
            .child(stop_orbit(s));
        if disabled {
            return btn
                .fill(t.hover())
                .hover(t.hover())
                .child(send_state_glyph(s, true));
        }
        let b = btn
            .fill(t.accent)
            .hover(t.accent_hover)
            .on_press(|s: &mut State, tx: &mut rune::Tx| s.send_mode(crate::composer_send::SendMode::Normal, tx))
            .child(send_state_glyph(s, false));
        crate::ripple::on(b, "composer-send", 20.0, t.accent_fg, 0.30)
    }
}

/// The arrow, muted while there is nothing to send. Its transition is the bounded fixed-place swap
/// with Stop's square; no hit-target or tooltip change waits on motion.
fn send_state_glyph(s: &State, disabled: bool) -> El {
    let t = &s.theme;
    icon("send-arrow", icons::ARROW_UP, 16.0, if disabled { t.muted } else { t.accent_fg })
    .transition(Transition::scale(0.85).combined(Transition::opacity()))
    .transition_motion(theme::PRESS_DOWN, theme::LEAVE)
    .transition_opacity_motion(theme::PRESS_DOWN, theme::LEAVE)
}

/// A 22-degree bright arc on the existing button's rim. It rotates, not the glyph or any layout box:
/// the inset keeps its 1-point stroke within the same circle at every angle.
fn stop_orbit(s: &State) -> El {
    // LoopSpec::rotation turns Rune icon ink. A Shape on the same node samples the
    // clock but paints at its original angle. Radius 17.5, from twelve o'clock to 22°.
    static ARC: rune::Icon = rune::Icon {
        name: "stop-orbit",
        view: 40.0,
        body: r#"<path d="M20 2.5 A17.5 17.5 0 0 1 26.556 3.774" stroke="currentColor" stroke-width="1" fill="none"/>"#,
    };
    // Freeze only the ink. Its parent fades on the normal clock while Send takes
    // over, so the last angle survives the entire exit without a loop wake.
    let ink = rune::icon(&ARC, 40.0)
        .key("stop-orbit")
        .color(s.theme.accent.alpha(0.95))
        .transition(Transition::none());
    let ink = if s.reduced_motion() || !appearance_ui::liquid(s) {
        ink
    } else {
        crate::indicator::indicator(ink, rune::LoopSpec::rotation(theme::ORBIT_PERIOD))
            .time_scale(if s.working && s.window_focused { 1.0 } else { 0.0 })
    };
    el().key("stop-orbit-fade")
        .absolute(0.0, 0.0)
        .size(40.0, 40.0)
        .transition(Transition::none())
        .opacity(if s.working { 1.0 } else { 0.0 })
        .opacity_motion(if s.working { rune::Anim::INSTANT } else { theme::LEAVE.into() })
        .child(ink)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nothing typed and nothing running: Send waits, muted, and never wears the running chat's Stop square.
    #[test]
    fn an_empty_idle_composer_shows_a_waiting_send_not_a_stop() {
        let mut s = crate::State::new();
        s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "idle", serde_json::json!({"chatId": "idle", "harnessId": "fake", "status": "idle", "items": [], "pending": []})));
        s.player.no_stream = true;
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        let elements = rt.elements();
        let send = elements.iter().find(|e| e.key.as_deref() == Some("composer-send")).expect("send");
        assert_eq!(send.label.as_deref(), Some("Send"));
        assert!(elements.iter().any(|e| e.key.as_deref() == Some("send-arrow")) && !elements.iter().any(|e| e.key.as_deref() == Some("stop")));
    }

    #[test]
    fn the_bar_gives_things_up_as_the_column_narrows_and_never_the_other_way() {
        let tiers: Vec<u8> = [1200.0, 1000.0, 950.0, 900.0, 800.0, 740.0, 700.0, 540.0, 500.0, 360.0].iter().map(|w| tier_for(*w)).collect();
        assert_eq!(tiers, [0, 0, 1, 1, 2, 2, 3, 3, 4, 4]);
        assert!(tiers.windows(2).all(|p| p[0] <= p[1]));
    }

    /// The phone tier's two rows hold every control inside a 390 px chat column: the chip group (the
    /// agent as a mark, the model ellipsised to its floor, the effort whole) fits the first row and
    /// permission plus the 40 px Send fit the second, measured
    /// through the real layout solver (the composer mounts at the phone width, and every fixed
    /// control stays inside the card's padding box).
    #[test]
    fn the_phone_tier_holds_every_control_inside_the_card() {
        let mut s = crate::State::new();
        s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "phone", serde_json::json!({
            "chatId": "phone", "harnessId": "fake", "status": "idle", "title": "phone",
            "items": [], "pending": [], "capabilities": {"supportsAgentSelection": true, "supportsPermissionMode": true},
            "config": {"permissionMode": "default", "permissionModes": [{"id": "default", "label": "Ask first"}]},
            "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
        })));
        s.player.no_stream = true;
        let mut rt = rune::Runtime::new(s, crate::view, (390.0, 844.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        for _ in 0..30 { rt.frame(1.0 / 120.0); }
        let rect = |key: &str| rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).map(|e| e.rect).unwrap_or_else(|| panic!("{key} has no layout"));
        // The wide measured group is about 330 px; at the phone tier, with the agent collapsed and the
        // model ellipsised, it must fit the card's padding box (390 - 2 * 20 dock inset - 2 * 16 card padding).
        let (send, card) = (rect("composer-send"), rect("composer-card"));
        // Card side padding is 14 px on the web after P09.
        let inner = card[2] - 28.0;
        let group = rect("chip-group");
        assert!(group[2] <= inner, "chip group {} overflows the card's {} inner width", group[2], inner);
        assert!(send[0] >= card[0] + 14.0 && send[0] + send[2] <= card[0] + card[2] - 14.0, "send {:?} leaves the card {:?}", send, card);
        // The second row exists and carries permission and Send; the first row carries the group.
        let (bar, actions) = (rect("composer-bar"), rect("composer-actions-narrow"));
        assert!(actions[1] > bar[1], "the second row sits below the first: {:?} then {:?}", bar, actions);
        let (attach, window) = (rect("attach"), 390.0);
        assert!(attach[1] > bar[1] && attach[0] + attach[2] <= rect("permission-chip")[0], "attach leads the action row: {attach:?}");
        let perm = rect("permission-chip");
        assert!(perm[0] >= 0.0 && perm[0] + perm[2] <= window && send[0] + send[2] <= window, "controls leave the 390 px window");
        // Nothing relies on a hidden or clipped fallback: every fixed control is visible.
        for key in ["agent-chip", "model-chip", "effort-chip", "attach", "composer-send"] {
            let e = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is missing"));
            assert!(e.opacity > 0.0 && !e.inert && !e.exiting, "{key} is not visible: opacity {}, inert {}, exiting {}", e.opacity, e.inert, e.exiting);
        }
    }

    #[test]
    fn attachments_sit_above_the_prompt_and_the_controls() {
        let mut s = crate::State::new();
        s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "images", serde_json::json!({
            "chatId":"images", "harnessId":"fake", "status":"idle", "title":"images",
            "items":[], "pending":[], "capabilities":{}, "config":{},
            "workspace":{"id":"ws","path":"/workspace/demo","name":"demo"}
        })));
        s.player.no_stream = true;
        let mut rt = rune::Runtime::new(s, crate::view, (1200.0,844.0), rune::Env::new(true,1.0));
        rt.frame(0.0);
        rt.update(|s,_| crate::composer_images::add_image_from_bytes(s,"image/png",b"png",Some(1920.0),Some(1080.0)));
        rt.frame(0.0);
        rt.settle_all();
        rt.frame(0.0);
        let rect = |key:&str| rt.elements().into_iter().find(|e|e.key.as_deref()==Some(key)&&!e.exiting).map(|e|e.rect).unwrap_or_else(||panic!("{key} has no layout"));
        let (input,chips,bar) = (rect("composer-input"),rect("composer-chips"),rect("composer-bar"));
        assert!(chips[1]+chips[3]<=input[1] && input[1]+input[3]<=bar[1],"attachments {:?}, then the prompt {:?}, then the controls {:?}",chips,input,bar);
    }

    /// The quit path: the draft is saved as it changes, with no tab-switch capture, so a
    /// rebuilt window over the same prefs file brings the words back; clearing the composer
    /// (a send, a stash) forgets them again, as the web's per-change save does.
    #[test]
    fn the_draft_saves_as_it_changes_without_a_tab_switch() {
        let dir = std::env::temp_dir().join(format!("awui-rune-draft-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("prefs.json");
        let mut s = crate::State::new();
        s.prefs = crate::prefs::Prefs::at(path.clone());
        s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "chat-1", serde_json::json!({
            "chatId": "chat-1", "harnessId": "fake", "status": "idle", "title": "live",
            "items": [], "pending": [], "capabilities": {}, "config": {},
            "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
        })));
        s.draft = rune::TextEdit::new("half-written");
        save_draft_now(&mut s);
        s.prefs.flush();
        assert_eq!(crate::prefs::Prefs::at(path.clone()).tab_draft("chat-1").as_deref(), Some("half-written"), "saved with no capture call");
        // Typing more moves the saved words; a cleared composer forgets them.
        s.draft = rune::TextEdit::new("half-written, continued");
        save_draft_now(&mut s);
        s.prefs.flush();
        assert_eq!(crate::prefs::Prefs::at(path.clone()).tab_draft("chat-1").as_deref(), Some("half-written, continued"));
        s.draft = rune::TextEdit::new("");
        save_draft_now(&mut s);
        s.prefs.flush();
        assert_eq!(crate::prefs::Prefs::at(path).tab_draft("chat-1"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A harness without a permission mode (Pi) must not draw the pill: the server
    /// refuses the change with 400, and the web hides it on the same capability.
    #[test]
    fn the_permission_chip_is_not_drawn_without_a_permission_mode() {
        let mut s = crate::State::new();
        s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "plain", serde_json::json!({
            "chatId": "plain", "harnessId": "pi", "status": "idle", "title": "plain",
            "items": [], "pending": [], "capabilities": {},
            "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
        })));
        s.player.no_stream = true;
        let mut rt = rune::Runtime::new(s, crate::view, (1200.0, 844.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("permission-chip")), "no permission pill on Pi");
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("model-chip")), "the rest of the bar stays");
    }

    /// A harness without primary roles has no agent to name: Pi, omp and Awui would
    /// only draw "Harness default", so the chip is absent (the web hides it the same way).
    #[test]
    fn the_agent_chip_is_not_drawn_without_primary_roles() {
        let mut s = crate::State::new();
        s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "plain", serde_json::json!({
            "chatId": "plain", "harnessId": "pi", "status": "idle", "title": "plain",
            "items": [], "pending": [], "capabilities": {},
            "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
        })));
        s.player.no_stream = true;
        let mut rt = rune::Runtime::new(s, crate::view, (1200.0, 844.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("agent-chip")), "a role-less harness draws no agent chip");
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("model-chip")), "the rest of the group stays");
    }
}
