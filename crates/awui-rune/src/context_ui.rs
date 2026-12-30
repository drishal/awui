//! The Active work panel on the chat's right (`ContextPanel.tsx`, `context-panel.css`): the chat's own
//! state as one stack of cards over a quiet well. Chapters (one row per prompt, the newest marked), the
//! delegated agents of its runs, the requests waiting on a person, and the context window.
//!
//! One card is a 32 px head (name, an attention dot, a count, a chevron that turns on the spring) over rows
//! that unfurl; a row is a 24 px icon column, a 12.5 title with its 11.5 second line, and a status at the end.
//! Cards sit 6 px apart on the well: `--inset-well` is the dark scheme's card and the light scheme's grey
//! page, and a card's face lifts one step off it (`--dock-face` dark, `--surface` light). Folds follow the
//! web's `context.folds`: chapters, side chats, questions and usage start open (`DEFAULT_OPEN`), a saved
//! fold wins over the default, a group that first appears with live work opens once unless the saved fold
//! was an explicit close, and every toggle is written back whole through prefs.

use awui_view::chapters::Chapter;
use rune::{Color, El, GrowthSpec, ScrollSpec, Shadow, TextStyle, Transition, col, el, row, text};

use crate::icons::Glyph;
use crate::model::Step;
use crate::theme::{self, Theme};
use crate::ui::{hairline, icon, icon_button, icons};
use crate::State;

/// The web's section order and which start open (`ContextPanel.tsx`'s `DEFAULT_OPEN`): usage
/// rides the id `memory`, as the web names it.
const CONTEXT_DEFAULTS: [(&str, bool); 10] = [
    ("chapters", true), ("agents", false), ("tasks", false), ("jobs", false), ("sideChats", true),
    ("questions", true), ("races", false), ("opinions", false), ("review", false), ("memory", true),
];

/// The saved folds (`context.folds` in prefs), validated like the web's `validatedFolds`.
fn saved_context_folds(s: &State) -> std::collections::BTreeMap<String, bool> {
    let raw = s.prefs.value("context.folds").as_object().cloned().unwrap_or_default();
    let as_values: std::collections::BTreeMap<String, serde_json::Value> = raw.into_iter().collect();
    awui_view::context_panel::validated_folds(&as_values)
}

fn default_open(id: &str) -> bool {
    CONTEXT_DEFAULTS.iter().find(|(known, _)| *known == id).map(|(_, open)| *open).unwrap_or(true)
}

fn init_context_cards(s: &mut State) {
    if s.ctx_init { return; }
    s.ctx_init = true;
    s.ctx_saved0 = saved_context_folds(s);
    for (id, open) in CONTEXT_DEFAULTS {
        s.ctx_cards.insert(id.to_string(), s.ctx_saved0.get(id).copied().unwrap_or(open));
    }
    for (id, open) in &s.ctx_saved0 {
        s.ctx_cards.entry(id.clone()).or_insert(*open);
    }
}

/// Whether a card stands open: the window's fold map once synced, else the saved fold over the default.
fn context_card_open(s: &State, id: &str) -> bool {
    if let Some(open) = s.ctx_cards.get(id) { return *open; }
    saved_context_folds(s).get(id).copied().unwrap_or_else(|| default_open(id))
}

/// Flip one card and save the whole map, as the web's `toggle` saves `context.folds` whole.
pub(crate) fn toggle_context_card(s: &mut State, id: &str, tx: &mut rune::Tx) {
    init_context_cards(s);
    let next = !context_card_open(s, id);
    // Only a pressed approval summary uses the measured fold. Other groups retain their spring.
    if id == "questions" { crate::fold_give::start(s, &fold_key(id), next, tx); }
    s.ctx_cards.insert(id.to_string(), next);
    let saved: serde_json::Map<String, serde_json::Value> = s.ctx_cards.iter().map(|(known, open)| (known.clone(), serde_json::Value::Bool(*open))).collect();
    s.prefs.set_value("context.folds", serde_json::Value::Object(saved));
}

/// Open one card when it is folded. A section jump never toggles an already open group.
fn unfold_context_card(s: &mut State, id: &str) {
    if !context_card_open(s, id) {
        init_context_cards(s);
        s.ctx_cards.insert(id.to_string(), true);
        save_folds(s);
    }
}

fn save_folds(s: &mut State) {
    let saved: serde_json::Map<String, serde_json::Value> = s.ctx_cards.iter().map(|(known, open)| (known.clone(), serde_json::Value::Bool(*open))).collect();
    s.prefs.set_value("context.folds", serde_json::Value::Object(saved));
}

/// A saved fold and its measured driver share the one section identity.
fn fold_key(id: &str) -> &str { id }

/// Whether each section exists and holds live work, in the web's hasLive terms: a running or
/// queued agent, task or job, a waiting side chat or question; chapters and races never
/// auto-open, and usage always stands open by default anyway.
fn section_facts(s: &State) -> Vec<(&'static str, bool, bool)> {
    use awui_view::model::JobStatus;
    use awui_view::work::StatusTone;
    let runs = agent_rows(s);
    let jobs = if s.chat_items.is_empty() { awui_view::model::background_jobs(&s.turns) } else { s.background_jobs.clone() };
    let jobs_live = if s.chat_items.is_empty() {
        jobs.iter().any(|job| job.status == JobStatus::Running)
    } else {
        let entries = awui_view::context_panel::job_entries(&s.chat_items);
        // Read from every poll: the turns are rebuilt only for the one question that needs them, a failed job's age.
        entries.iter().any(|job| job.status == "running") || (entries.iter().any(|job| job.status == "failed") && {
            let turns = awui_view::context_panel::turns_of_items(&s.chat_items);
            entries.iter().any(|job| job.status == "failed" && awui_view::context_panel::job_in_latest_turn(job, &turns))
        })
    };
    let section_live = |id: &str| s.work.section(id).is_some_and(|section| section.attention || section.rows.iter().any(|row| row.readout.tone == StatusTone::Failed));
    CONTEXT_DEFAULTS.iter().map(|(id, _)| {
        let (exists, live) = match *id {
            "chapters" => (chapter_count(s) >= 3, false),
            "agents" => (!runs.is_empty() || lineage_of(s).is_some(), runs.iter().any(|run| matches!(run.tone.as_str(), "working" | "waiting"))),
            "tasks" => (s.work.section("tasks").is_some(), section_live("tasks")),
            "jobs" => (!jobs.is_empty(), jobs_live),
            "sideChats" => (s.work.section("sideChats").is_some(), section_live("sideChats")),
            "questions" => (!s.requests.is_empty(), !s.requests.is_empty()),
            "races" => (s.work.section("races").is_some(), false),
            "opinions" => (s.work.section("opinions").is_some(), false),
            "review" => (s.work.section("review").is_some(), false),
            "memory" => (crate::context_details::data(s).is_some(), true),
            _ => (false, false),
        };
        (*id, exists, live)
    }).collect()
}

/// The web's appearance effect, run from `poll`: a group that was not there while this window
/// lived and now appears with live work opens once, unless the fold loaded at start was an
/// explicit close. A person's later fold is saved, so it holds.
pub(crate) fn sync_autopen(s: &mut State) {
    if s.session.is_none() && s.source.is_empty() && s.turns.is_empty() && s.chat_items.is_empty() { return; }
    init_context_cards(s);
    for (id, exists, live) in section_facts(s) {
        let seen = s.ctx_seen.get(id).copied().unwrap_or(false);
        if exists && !seen && live && !context_card_open(s, id) && s.ctx_saved0.get(id) != Some(&false) {
            s.ctx_cards.insert(id.to_string(), true);
        }
        s.ctx_seen.insert(id.to_string(), exists);
    }
}

/// The chat's delegation lineage, as the header chip reads it (`session.value["lineage"]`).
fn lineage_of(s: &State) -> Option<awui_view::session_groups::ChatLineage> {
    serde_json::from_value(s.session.as_ref()?.value.get("lineage")?.clone()).ok()
}

/// Scroll the conversation to the first waiting request, without answering it (`onQuestions`).
/// Transcript cards key by their item id, not the request id, so the item carrying the request
/// gives the key; a demo waiting step keys by the request id itself.
pub(crate) fn jump_to_request(s: &State, tx: &mut rune::Tx) {
    let Some(request) = s.requests.first() else { return };
    let item = s.chat_items.iter().find_map(|item| match item {
        awui_view::turns::ChatItem::Request(item) if item.request.id == request.id => Some(item.id.clone()),
        _ => None,
    });
    let target = item.unwrap_or_else(|| request.id.clone());
    go_to_step(s, &target, format!("request-{target}"), tx);
}

/// Open the transcript call behind an agent run and scroll to it (`onSubagents`): the call's own
/// fold and its turn's process fold open, so the run row lands on a mounted card.
fn open_agent_run(s: &mut State, tool_id: &str, tx: &mut rune::Tx) {
    s.open.insert(format!("call-{tool_id}"));
    let holds = |process: &crate::model::Process| process.steps.iter().any(|step| match step {
        Step::Tool(call) => call.id == tool_id,
        Step::Agents { id, .. } => id == tool_id,
        _ => false,
    });
    for turn in &s.turns {
        if turn.process.iter().chain(&turn.work_after).any(holds) { s.open.extend(crate::chat_ui::way_to(turn, tool_id).map(|(fold, _)| fold)); }
    }
    go_to_step(s, tool_id, format!("call-{tool_id}"), tx);
}

/// Bring the row `key` of a run's step to the top, through the rows it stands in.
fn go_to_step(s: &State, step: &str, key: String, tx: &mut rune::Tx) {
    let mut places = s.turns.iter().find_map(|turn| crate::chat_ui::way_to(turn, step)).map_or_else(Vec::new, |(_, rows)| rows);
    places.push(key);
    crate::find_ui::land(places.into(), "transcript", 0.0, tx);
}

/// The explicit float's width. The optional dock uses the remembered pane width.
pub const PANEL_W: f32 = 320.0;
const HEAD_H: f32 = crate::ui::HEADER_H;
const CARD_HEAD_H: f32 = 32.0;

/// The well the cards lift off (`--inset-well`).
fn well(t: &Theme) -> Color {
    if t.raise_mix > 0.0 { t.card() } else { t.bg }
}

/// A card's face (`--inset-face`).
pub(crate) fn face(t: &Theme) -> Color {
    if t.raise_mix > 0.0 { t.dock() } else { t.surface }
}

/// A row's title: 12.5 on a 1.35 line.
fn row_title() -> TextStyle {
    TextStyle::new(12.5, 400.0).lh(17.0)
}

/// A row's second line and a status word.
fn row_meta() -> TextStyle {
    TextStyle::new(11.5, 400.0).lh(15.5)
}

/// How many chapters there are, without wording them: every poll asks.
fn chapter_count(s: &State) -> usize {
    if s.source.is_empty() { s.turns.len() } else { s.source.iter().filter(|turn| turn.prompt.is_some()).count() }
}

/// The genuine prompt turns as chapters, by the ported `chapters.ts`: true ordinals, the web's label,
/// and its mark (waiting on you, or how the last turn stopped).
fn chapters(s: &State) -> Vec<Chapter> {
    if !s.source.is_empty() {
        return awui_view::chapters::chapters(&s.source);
    }
    s.turns
        .iter()
        .enumerate()
        .map(|(i, turn)| Chapter {
            id: turn.id.clone(),
            ordinal: i + 1,
            label: crate::ui::rail_label(&turn.prompt),
            mark: turn.process.as_ref().is_some_and(|p| p.steps.iter().any(|st| matches!(st, Step::Waiting { .. })))
                .then(|| awui_view::chapters::ChapterMark { kind: "waiting".into(), text: "Waiting for you".into() }),
        })
        .collect()
}

/// A delegated run as its row says it: the label (else the agent), the agent, its activity and status.
#[derive(Clone)]
struct AgentRow {
    title: String,
    meta: String,
    tone: String,
    word: String,
    /// The run's agent name, for its Open press's label.
    agent: String,
    /// The transcript call that carries the run, when the record knows it.
    tool_id: Option<String>,
}


/// The chat's delegated runs, deduplicated by their reported run reference (`context-panel.ts`'s `runEntries`), every
/// one counted and the latest eight drawn. A demo scene has no record behind it, so its drawn agent steps stand in.
fn agent_rows(s: &State) -> Vec<AgentRow> {
    use awui_view::context_panel::{run_entries, run_readout};
    if !s.chat_items.is_empty() {
        return run_entries(&s.chat_items).into_iter().map(|run| {
            let readout = run_readout(&run.status);
            let title = if run.label.is_empty() { run.agent.clone() } else { run.label.clone() };
            let meta = format!("Agent · {}{}", run.agent, run.activity.as_ref().map(|activity| format!(" · {activity}")).unwrap_or_default());
            AgentRow { title, meta, tone: readout.tone, word: readout.word, agent: run.agent.clone(), tool_id: Some(run.tool_id.clone()) }
        }).collect();
    }
    let mut rows = Vec::new();
    for turn in &s.turns {
        let Some(p) = &turn.process else { continue };
        for step in &p.steps {
            if let Step::Agents { runs, .. } = step {
                rows.extend(runs.iter().map(|r| AgentRow {
                    title: if r.task.is_empty() { r.name.clone() } else { r.task.clone() },
                    meta: format!("Agent · {}{}", r.name, if r.meta.is_empty() { String::new() } else { format!(" · {}", r.meta) }),
                    tone: if r.done { "done".into() } else { "working".into() },
                    word: if r.done { "Done".into() } else { "Working".into() },
                    agent: r.name.clone(),
                    tool_id: None,
                }));
            }
        }
    }
    rows
}

/// What the status island lists of the panel: the runs and lineage, the jobs that are over and that it no longer shows
/// itself, and the server's own sections. Its delegated tasks, its questions and the usage have places of their own there.
struct IslandWork<'a> {
    agents: Vec<AgentRow>,
    lineage: Option<awui_view::session_groups::ChatLineage>,
    jobs: Vec<awui_view::model::BackgroundJob>,
    sections: Vec<&'a awui_view::work::WorkSection>,
}

fn island_work<'a>(s: &'a State, shown: &[awui_view::jobs::JobView]) -> IslandWork<'a> {
    let agents = if crate::island_ui::tasks(s).is_empty() { agent_rows(s) } else { Vec::new() };
    let mut jobs = if s.chat_items.is_empty() { awui_view::model::background_jobs(&s.turns) } else { s.background_jobs.clone() };
    jobs.retain(|job| job.status != awui_view::model::JobStatus::Running && !shown.iter().any(|one| one.id == job.id));
    IslandWork { agents, lineage: lineage_of(s), jobs, sections: s.work.sections.iter().filter(|section| section.id != "tasks").collect() }
}

/// How many rows that is.
pub(crate) fn island_more(s: &State, shown: &[awui_view::jobs::JobView]) -> usize {
    let work = island_work(s, shown);
    work.agents.len() + usize::from(work.lineage.is_some()) + work.jobs.len() + work.sections.iter().map(|section| section.count).sum::<usize>()
}

/// Those rows as the island's Activity draws them, a card each.
pub(crate) fn island_cards(s: &State, shown: &[awui_view::jobs::JobView]) -> Vec<(&'static str, Option<El>)> {
    let work = island_work(s, shown);
    let mut cards = vec![
        ("agents", (!work.agents.is_empty() || work.lineage.is_some()).then(|| agents_card(s, &work.agents, work.lineage.as_ref()))),
        ("ended-jobs", (!work.jobs.is_empty()).then(|| jobs_card(s, "Finished jobs", &work.jobs))),
    ];
    cards.extend(work.sections.into_iter().map(|section| (section.id, Some(work_card(s, section)))));
    cards
}

/// The island's Context section: the chat's computer, its chapters, then the usage.
pub(crate) fn island_context(s: &State, width: f32) -> Vec<(&'static str, Option<El>)> {
    let chapters = chapters(s);
    vec![
        ("computer", computer_card(s)),
        ("chapters", (chapters.len() >= 3).then(|| chapters_card(s, &chapters, false))),
        ("usage", Some(island_usage(s, width))),
    ]
}

/// How long the island takes to close over a report that folds.
const COVERED: rune::Curve = rune::Curve::tween(0.24, rune::Easing::Linear);

/// The panel's own usage row until it is pressed; then the whole report unfolds under it and the island grows with it.
fn island_usage(s: &State, width: f32) -> El {
    let t = &s.theme;
    let Some(data) = crate::context_details::data(s) else { return crate::context_details::inline(s, width) };
    let open = s.island.report;
    let head = row_on("island-usage-head".into(), crate::context_details::pie(data, t, 18.0), "Context used", Some(&data.meta()), None, Some(crate::composer_ui::fold_mark(t, open)), false, true, t)
        .role("button")
        .label(format!("Context used, {}", data.meta()))
        .expanded(open)
        .focusable(true)
        .on_press(|s: &mut State| s.island.fold_report());
    let mut body = crate::fold_give::sized(col(), open, None).key("island-usage-body").w_full().clip_rounded(8.0).fold_glide(if open { theme::SPRING } else { theme::FOLD_CLOSE });
    if open {
        body = body.child(col().key("island-usage-report").w_full()
            .transition(Transition::offset(0.0, -10.0).combined(Transition::opacity()))
            // It stays to be read until the surface has closed over it: gone any sooner, an empty box would shrink.
            .transition_motion(theme::SPRING_ANIM, COVERED)
            .transition_opacity_motion(theme::ENTER, COVERED)
            .child(crate::context_details::inline(s, width)));
    }
    col().key("island-usage").w_full().child(head).child(body)
}

/// The whole column: its header, then the stack of cards in a scroller.
pub fn panel_at(s: &State, window_width: f32, sheet: bool) -> El {
    let t = &s.theme;
    let chapters = chapters(s);
    let agents = agent_rows(s);
    let asking = s.requests.len();
    let jobs = if s.chat_items.is_empty() { awui_view::model::background_jobs(&s.turns) } else { s.background_jobs.clone() };
    // The server's delegated-task card supersedes the transcript-derived runs when it has rows
    // (it knows the child chats); the lineage row still stands, as the web's agents group does.
    let lineage = lineage_of(s);
    let agents = if s.work.section("tasks").is_some() { Vec::new() } else { agents };
    let idle = agents.is_empty() && lineage.is_none() && asking == 0 && jobs.is_empty() && s.work.sections.is_empty();

    // The outer stationary slot owns width and entry motion. Only these real rows and cards draw here.
    let mut cards = col().key("context-cards").w_full().gap(6.0).growth(GrowthSpec::default());
    // The chat's computer leads the panel once a computer is linked (owner decision 5): which one, and whether it is up.
    if let Some(computer) = computer_card(s) {
        cards = cards.child(computer);
    }
    // The composer's status stack, when `status_place` puts it here: first, since it is what happens next.
    let stack = crate::composer_ui::panel_stack(s);
    let idle = idle && stack.is_none();
    if let Some(stack) = stack {
        cards = cards.child(col().key("context-status").w_full().gap(6.0).child(stack));
    }
    if chapters.len() >= 3 {
        cards = cards.child(chapters_card(s, &chapters, sheet));
    }
    if idle {
        cards = cards.child(idle_card(t));
    }
    if !agents.is_empty() || lineage.is_some() {
        cards = cards.child(agents_card(s, &agents, lineage.as_ref()));
    }
    if !jobs.is_empty() {
        cards = cards.child(jobs_card(s, "Background jobs", &jobs));
    }
    if asking > 0 {
        cards = cards.child(questions_card(s, asking, sheet));
    }
    for section in &s.work.sections {
        cards = cards.child(work_card(s, section));
    }
    cards = cards.child(usage_card(s));

    let head = row()
        .key("context-head")
        .w_full()
        .h(HEAD_H)
        .px(12.0)
        .gap(6.0)
        .center_y()
        .child(text(if sheet { "Active chat context" } else { "Active work" }).font(theme::heading()).color(t.text_2).max_lines(2).grow(1.0))
        .child(if sheet { el().size(0.0, 0.0) } else { el() })
        .child(icon_button("collapse-context", icons::X, "Close chat context", t.muted, t).on_press(move |s: &mut State| {
            if sheet { s.ctx_sheet = false; } else { s.ctx_open = false; s.ctx_selected = false; s.prefs.set_flag("context.open", false); }
        }))
        .child(el().key("context-divider").w_full().absolute(0.0, HEAD_H - 1.0).h(1.0).fill(t.hairline()));
    // Web's `.context-top` is 44px including the border; the panel itself supplies the rounded face.
    let head = el().w_full().h(HEAD_H).child(head);
    let jumps = jump_row(s, &chapters);

    let scroller = col()
        .key("context-scroller")
        .w_full()
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(col().key("context-pad").w_full().padding(12.0).child(cards)
            // CSS has each bordered group inside its 1px rim; Rune reports its rim plus that same intrinsic group.
            // Eight net pixels compensates the panel/body model, not the visible cards or typography.
            .on_layout_tx(|s: &mut State, [_, _, _, height], tx| { s.ctx_content_h = height; if s.sidebar_animating { tx.live_only(); } }));
    // Measure the stack intrinsically, then cap only its scroll body. The outer face follows the clamped result.
    let chrome = HEAD_H + jump_row_height(s, &chapters) + if sheet { 12.0 } else { 0.0 } + 2.0;
    let available = rune::memo::layout_with("context-dock-slot", |r| r[3]).unwrap_or_else(|| rune::memo::layout_with("root", |r| r[3]).unwrap_or(800.0));
    let body_limit = (available - chrome - 24.0).max(0.0);
    let content_body = if sheet { s.ctx_content_h.min(available * 0.92 - chrome) } else { s.ctx_content_h.min(body_limit) };
    let scroller = scroller.h(content_body);
    let panel = row()
        .key(if sheet { "context-sheet-panel" } else { "context-panel" })
        .role(if sheet { "dialog" } else { "region" })
        .label(if sheet { "Active chat context" } else { "Chat context" })
        .w(if sheet { window_width } else { crate::code_ui::pane_width_kind("context") })
        .radius(if sheet { 14.0 } else { 16.0 })
        .clip_rounded(if sheet { 14.0 } else { 16.0 })
        .border(if sheet { 0.0 } else { 1.0 }, t.hairline())
        .fill(if sheet { t.surface } else { well(t) })
        .transition(Transition::identity())
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .transition_opacity_motion(theme::SPRING_ANIM, theme::LEAVE)
        .on_escape(move |s: &mut State, tx: &mut rune::Tx| {
            if sheet { s.ctx_sheet = false; } else { s.ctx_open = false; s.ctx_selected = false; s.prefs.set_flag("context.open", false); }
            tx.focus_when_shown("head-tool-context", true);
        });
    let panel = if sheet { panel.h(12.0 + HEAD_H + jump_row_height(s, &chapters) + content_body) } else {
        panel.h(HEAD_H + jump_row_height(s, &chapters) + content_body + 2.0)
            .box_shadow(Shadow { x: 0.0, y: 4.0, blur: 18.0, spread: -4.0, color: t.shadow_far(), inset: false })
    };
    let content = col().key("context-col").w(if sheet { window_width } else { crate::code_ui::pane_width_kind("context") - 2.0 });
    let content = content.min_w(0.0)
        // Only the panel carries its surface; a second filled wrapper would touch its rim.
        .fill(Color::TRANSPARENT)
        .child(if sheet {
            // Web Dialog's quiet 36×4 drag handle sits above the phone sheet's header and Close button.
            row().key("context-sheet-grip").w_full().h(12.0).center_y().on_drag(|s: &mut State, d: &mut rune::Drag, tx: &mut rune::Tx| {
                if !d.touch() { return; }
                match d.phase {
                    rune::Phase::Down => s.ctx_motion.start(d.time()),
                    rune::Phase::Move => s.ctx_motion.sample_sheet(d.time(), d.dy),
                    rune::Phase::Up => {
                        if !d.cancelled() { s.ctx_motion.sample_sheet(d.time(), d.dy); }
                        let y = s.ctx_motion.position();
                        let v = s.ctx_motion.release(d.time(), d.cancelled(), s.reduced_motion());
                        if !d.cancelled() && (y > 90.0 || (y > 0.0 && v > 400.0)) {
                            s.ctx_motion = Default::default();
                            s.ctx_sheet = false;
                        }
                        tx.animated();
                    }
                }
            }).child(el().grow(1.0)).child(el().key("context-sheet-handle").size(36.0, 4.0).radius(2.0).fill(t.faint())).child(el().grow(1.0))
        } else { el() })
        .child(head).child(jumps).child(scroller);
    panel.child(content)
}

/// The dock's outer slot and its 12px face inset. The raw panel remains the same real widget tree
/// used by the float and phone; parent-relative coordinates never leak through a generic flex child.
pub(crate) fn dock(s: &State, _window_width: f32) -> El {
    let width = crate::code_ui::pane_width_kind("context");
    let available = rune::memo::layout_with("root", |r| r[3]).unwrap_or(800.0);
    el()
        .key("context-dock-slot")
        // The width and both 12px boundaries stay still while the face glides.
        .w(width + 24.0)
        .h_full()
        // The slot has a fixed width; the face's offset and opacity retain the web's pane motion.
        .transition(Transition::offset(16.0, 0.0).combined(Transition::opacity()))
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .transition_opacity_motion(theme::SPRING_ANIM, theme::LEAVE)
        .child(crate::code_ui::resizer(&s.theme, "context").offset(6.0, 12.0))
        .child(panel_at(s, available, false).offset(12.0, 12.0))
}


/// The phone's sheet takes the window; an ordinary desktop portrait keeps its right-hand dock.
#[cfg(test)]
pub fn placement_width(window: f32, narrow: bool) -> f32 {
    if narrow { window } else { PANEL_W }
}

/// On a phone the panel is a modal over the whole conversation, never a second compressed transcript.
/// Its cards, insets and scroller are the inline panel's; the scrim and Close button answer like any other sheet.
pub fn sheet(s: &State, width: f32) -> El {
    let height = rune::memo::layout_with("context-sheet-panel", |r| r[3]).unwrap_or(844.0 * 0.92);
    col()
        .key("context-sheet-scrim")
        .absolute(0.0, 0.0)
        .w(width)
        .h_full()
        .fill(Color::p3(0.0, 0.0, 0.0).alpha(0.45))
        .on_press(|s: &mut State| { s.ctx_sheet = false; })
        // Match the web phone's content-height, bottom-anchored 14px sheet, not a full-window dialog.
        .child(panel_at(s, width, true).offset(0.0, s.ctx_motion.position()).offset_motion(rune::Anim::INSTANT).absolute(0.0, (rune::memo::layout_with("root", |r| r[3]).unwrap_or(844.0) - height).max(0.0)).on_press(|_s: &mut State| {}))
}

#[cfg(test)]
mod phone_layout_tests {
    #[test]
    fn context_is_a_full_width_phone_sheet_but_a_clamped_desktop_pane() {
        for width in [320.0, 390.0, 819.0] {
            assert_eq!(super::placement_width(width, true), width);
        }
        assert_eq!(super::placement_width(1280.0, false), super::PANEL_W);
        assert_eq!(super::placement_width(1100.0, false), super::PANEL_W);
    }
}

/// The chat's computer as one card: Settings → Computers' round mark (its status dot for a linked computer), the name, and
/// Online or Offline under it; this computer's own name with "This computer" once any is linked. Nothing while none is.
fn computer_card(s: &State) -> Option<El> {
    use awui_view::computers::{self as words, DotTone};
    let t = &s.theme;
    let (name, state, tone) = match crate::remote_ui::open_remote(s) {
        Some(remote) => {
            let online = remote.online;
            (remote.name, if online { "Online" } else { "Offline" }.to_string(), Some(if online { DotTone::Online } else { DotTone::Offline }))
        }
        None => {
            let data = s.computers.data.as_ref().filter(|d| !d.computers.is_empty())?;
            (data.this_computer.name.clone(), "This computer".to_string(), None)
        }
    };
    let label = words::panel_line(&name, tone.map(|tone| tone == DotTone::Online));
    Some(
        row()
            .key("ctx-computer")
            .w_full()
            .min_h(48.0)
            .px(12.0)
            .py(8.0)
            .gap(10.0)
            .center_y()
            .radius(12.0)
            .fill(if in_island(s) { Color::TRANSPARENT } else { face(t) })
            .border(if in_island(s) { 0.0 } else { 1.0 }, t.hairline())
            .label(label)
            .child(crate::computers_ui::mark(s, "ctx-computer-mark", tone, false))
            .child(
                col().grow(1.0).min_w(0.0).gap(1.0)
                    .child(text(name).font(row_title()).color(t.text).truncate())
                    .child(text(state).font(row_meta()).color(t.muted).truncate()),
            ),
    )
}

/// A card: the face, the hairline, a 12 px radius clipped; its head, and the rows when it is open.
fn context_head(s: &State, id: &str, fold_id: &str, label: &str, count: Option<usize>, attention: Option<Color>) -> El {
    let t = &s.theme;
    let open = context_card_open(s, fold_id);
    let key = fold_id.to_string();
    let button = key.clone();
    let island = in_island(s);
    let turned = |shut: f32| {
        el()
            .key(format!("ctx-{id}-chev"))
            .size(12.0, 12.0)
            .rotate(crate::fold_give::angle(shut, 0.0, crate::fold_give::turn(s, &key).unwrap_or(if open { 1.0 } else { 0.0 })))
            .rotate_motion(if crate::fold_give::driving(s, &key) { rune::Anim::INSTANT } else { theme::FOLD_TURN })
            .child(icon("g", icons::CHEVRON_DOWN, 12.0, t.muted))
    };
    let mut head = row()
        .key(format!("ctx-{id}-head"))
        .w_full()
        .min_h(if island { 34.0 } else { CARD_HEAD_H - 2.0 })
        .px(8.0)
        .py(4.0)
        .gap(if island { 8.0 } else { 6.0 })
        .center_y()
        .role("button")
        .label(format!("{label}, {}", if open { "open" } else { "folded" }))
        .expanded(open)
        .focusable(true)
        .hover(t.hover())
        .on_press(move |s: &mut State, tx: &mut rune::Tx| toggle_context_card(s, &button, tx));
    // On the island's face it is one of its groups' heads (`composer_ui::group_head`): name, count, chevron.
    if island { head = head.radius(8.0); }
    head = head.child(text(label.to_string()).truncate().font(theme::heading()).color(t.text_2).grow(1.0).min_w(0.0));
    if let Some(ink) = attention {
        // A dot, not a coloured heading: the card is asking for you, and its rows say why. A 2 px halo of the same ink.
        head = head.child(el().key("attention").size(6.0, 6.0).radius(3.0).fill(ink).border(2.0, ink.alpha(0.2)));
    }
    if let Some(n) = count {
        head = head.child(text(format!("{n}")).font(if island { theme::count() } else { TextStyle::new(11.0, 400.0).lh(14.0) }).color(t.muted));
    }
    head.child(turned(-std::f32::consts::FRAC_PI_2))
}

/// `fold_id` is the web's section id its fold is stored under (the usage card folds as `memory`).
fn card(s: &State, id: &str, fold_id: &str, label: &str, count: Option<usize>, attention: Option<Color>, rows: El) -> El {
    let t = &s.theme;
    let open = context_card_open(s, fold_id);
    if fold_id == "questions" {
        let key = fold_id;
        let mut body = crate::fold_give::sized(col(), open, crate::fold_give::height(s, &key)).key(format!("ctx-questions-body")).w_full().clip_rounded(12.0).fold_glide(crate::fold_give::spring(s, open));
        if open || crate::fold_give::shutting(s, &key) {
            let inner = col().key(crate::fold_give::unfurl_key(&key)).w_full().child(hairline(t)).child(rows)
                .transition(Transition::offset(0.0, -10.0).combined(Transition::opacity()))
                .transition_motion(rune::Spring::NONE, theme::LEAVE).transition_opacity_motion(rune::Spring::NONE, theme::LEAVE);
            body = body.child(crate::fold_give::measured(inner, &key));
        }
        return col().key(format!("ctx-{id}")).w_full().radius(12.0).clip_rounded(12.0).fill(face(t)).border(1.0, t.hairline()).growth(GrowthSpec::default())
            .child(context_head(s, id, fold_id, label, count, attention)).child(body);
    }
    let bare = in_island(s);
    let card = col().key(format!("ctx-{id}")).w_full().growth(GrowthSpec::default());
    let card = if bare { card } else { card.radius(12.0).clip_rounded(12.0).fill(face(t)).border(1.0, t.hairline()) }
        .child(context_head(s, id, fold_id, label, count, attention));
    // The fold body stays mounted while shut at zero height (chat_ui's `fold_body`, so
    // both folds glide the same way): opening grows it on the spring, closing glides
    // back down on the shut curve with the contents retained and clipped by the card,
    // instead of the card snapping shut under a fading body.
    let mut body = crate::fold_give::sized(col(), open, None)
        .key(format!("ctx-{id}-body"))
        .w_full()
        .clip_rounded(12.0)
        .fold_glide(if open { theme::SPRING } else { theme::FOLD_CLOSE });
    if open {
        body = body.child(
            col()
                .w_full()
                .transition(Transition::offset(0.0, -10.0).combined(Transition::opacity()))
                .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
                .transition_opacity_motion(theme::ENTER, theme::LEAVE)
                .children((!bare).then(|| hairline(t)))
                .child(rows),
        );
    }
    card.child(body)
}

/// Whether the status island holds what this panel does (`status_place: composer`, "Live Island"): the same cards, bare on
/// the island's one face, and no panel beside the chat.
pub(crate) fn in_island(s: &State) -> bool { s.status_place == awui_api::StatusPlace::Composer }

/// The rows' column inside a card's body: 3 px in, 2 px apart; on the island's face they keep its own rows' edge.
fn list(s: &State) -> El {
    let rows = col().w_full().gap(2.0);
    if in_island(s) { rows } else { rows.padding(3.0) }
}

/// A row on the island's face: 8 px in like its heads, with the icon starting where their words do. `end` is the mark in
/// its last column (`arrow`, or `composer_ui::fold_mark`).
pub(crate) fn island_row(key: String, lead: El, title: &str, meta: Option<&str>, aside: Option<El>, end: Option<El>, current: bool, t: &Theme) -> El {
    row_on(key, lead, title, meta, aside, end, current, true, t)
}

/// One row: a 24 px icon column, the title and its second line, the status at the end. `current` takes the chosen wash.
fn context_row(s: &State, key: String, lead: El, title: &str, meta: Option<&str>, aside: Option<El>, end: Option<El>, current: bool) -> El {
    row_on(key, lead, title, meta, aside, end, current, in_island(s), &s.theme)
}

fn row_on(key: String, lead: El, title: &str, meta: Option<&str>, aside: Option<El>, end: Option<El>, current: bool, island: bool, t: &Theme) -> El {
    // A chapter is one line (`.is-chapter`: 32 px, centred, a single-line title); every other row may wrap to two.
    let chapter = key.starts_with("chapter-");
    // HTML's ordinary title whitespace rule: an embedded paragraph separator collapses,
    // preserving the words without inventing a blank line the web never shows.
    let title_text = text(title.split_whitespace().collect::<Vec<_>>().join(" ")).font(row_title()).color(t.text);
    let title_text = if chapter { title_text.truncate() } else { title_text.wrap() };
    let mut text_col = col().grow(1.0).min_w(0.0).gap(1.0).child(title_text);
    if let Some(m) = meta {
        text_col = text_col.child(text(m.to_string()).font(row_meta()).color(t.muted).wrap());
    }
    let mut r = row()
        .key(key)
        .w_full()
        .min_h(if chapter { 32.0 } else { 44.0 })
        .px(if island { 8.0 } else { 6.0 })
        .py(if chapter { 3.0 } else { 5.0 })
        .gap(if island { 8.0 } else { 6.0 })
        .radius(if island { 8.0 } else { 6.0 })
        .hover(t.hover())
        .child(if island { row().w(18.0).h(18.0).shrink_by(0.0).center_y().child(lead) } else { el().w(24.0).h(18.0).center().child(lead) })
        .child(text_col);
    r = if chapter { r.center_y() } else { r.items_start() };
    if current {
        r = r.fill(t.active());
    }
    r = r.children(aside);
    // The last 12 px stay the marks' own on the island, so a status ends where the counts above it do on every tab.
    if island || end.is_some() { r = r.child(el().w(12.0).h(18.0).shrink_by(0.0).center().children(end)); }
    r
}

/// A status at a row's end: a 5 px dot and a word, nudged to share the first line.
/// A status readout as the web's `.context-status` draws it by tone: working in the accent, waiting amber, failed red,
/// and done or quiet in the muted voice, done keeping only its dot green (a finished row is not news).
/// The mark of a row that leads elsewhere, on its first line. A chevron is only ever a fold (`composer_ui::fold_mark`).
pub(crate) fn arrow(t: &Theme) -> El { icon("go", icons::ARROW_RIGHT, 12.0, t.muted) }

pub(crate) fn readout(tone: &str, word: &str, t: &Theme) -> El {
    let (ink, dot) = match tone {
        "working" => (t.accent, t.accent),
        "waiting" => (t.warn, t.warn),
        "failed" => (t.danger, t.danger),
        "done" => (t.muted, t.ok),
        _ => (t.muted, t.muted),
    };
    row()
        .gap(4.0)
        .center_y()
        .mt(1.0)
        .child(el().size(5.0, 5.0).radius(2.5).fill(dot))
        .child(text(word.to_string()).font(TextStyle::new(11.0, 400.0).lh(16.0)).color(ink))
}

fn chapters_card(s: &State, chapters: &[Chapter], sheet: bool) -> El {
    let t = &s.theme;
    // The chapter in view, from the same reading position the tick rail uses (`turn-spy.ts`): an outline that
    // marked only the newest prompt would light the wrong row as soon as the reader scrolled back.
    let active = crate::transcript_nav::active_id(s);
    let mut rows = list(s);
    for (i, c) in chapters.iter().enumerate() {
        let ordinal = text(format!("{:02}", c.ordinal)).font(TextStyle::new(10.5, 500.0).lh(14.0).mono()).color(t.muted);
        // `.chapter-mark`: waiting is the amber dot with its halo, an error one solid danger dot, a stop a hollow ring
        // (an ending the person chose, not a breakage).
        let aside = c.mark.as_ref().map(|mark| {
            let dot = el().key("mark").size(6.0, 6.0).radius(3.0).label(mark.text.clone());
            match mark.kind.as_str() {
                "waiting" => dot.fill(t.warn).border(2.0, t.warn.alpha(0.2)),
                "error" => dot.fill(t.danger),
                _ => dot.border(1.5, t.muted),
            }
        });
        let current = active.as_deref() == Some(c.id.as_str());
        // A chapter row is a jump to its turn (`ContextPanel.tsx`'s `onChapter`): a phone's sheet closes first so the
        // transcript it reveals is not left behind the scrim.
        let target = c.id.clone();
        let label = c.label.clone();
        let mark = c.mark.as_ref().map(|mark| format!(", {}", mark.text)).unwrap_or_default();
        let row = context_row(s, format!("chapter-{i}"), ordinal, &label, None, aside, None, current)
            .role("button")
            .focusable(true)
            .label(format!("Chapter {}: {label}{mark}", c.ordinal))
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                if sheet { s.ctx_sheet = false; }
                s.island.close();
                tx.scroll_key_to(format!("turn-{target}"), 0.0);
            })
            .hover(t.hover());
        rows = rows.child(row);
    }
    card(s, "chapters", "chapters", "Chapters", Some(chapters.len()), None, rows)
}

fn agents_card(s: &State, agents: &[AgentRow], lineage: Option<&awui_view::session_groups::ChatLineage>) -> El {
    let t = &s.theme;
    let mut rows = list(s);
    // The lineage row leads, as the web's: who delegated this chat, at what depth, and the way
    // back to the parent. Its chevron is the press; the row is the button.
    if let Some(lineage) = lineage {
        let title = format!("Delegated from {}", lineage.parent_title.as_deref().filter(|title| !title.is_empty()).unwrap_or("another chat"));
        let meta = format!("Depth {}", lineage.depth);
        let parent = lineage.parent_chat_id.clone();
        rows = rows.child(context_row(s, "agent-lineage".into(), icon("g", icons::FORK, 13.0, t.muted), &title, Some(&meta), None, Some(arrow(t)), false)
            .role("button")
            .label("Open parent")
            .focusable(true)
            .hover(t.hover())
            .on_press(move |s: &mut State| { s.island.close(); s.open_work_chat(&parent); }));
    }
    let shown = &agents[agents.len().saturating_sub(8)..];
    for (i, a) in shown.iter().enumerate() {
        let mut row = context_row(s, format!("agent-{i}"), icon("g", icons::AGENTS, 13.0, t.muted), &a.title, Some(&a.meta), Some(readout(&a.tone, &a.word, t)), a.tool_id.is_some().then(|| arrow(t)), false);
        // "Open {agent} run": the call behind the run opens in the transcript.
        if let Some(tool_id) = &a.tool_id {
            let tool_id = tool_id.clone();
            row = row.role("button").label(format!("Open {} run", a.agent)).focusable(true).hover(t.hover())
                .on_press(move |s: &mut State, tx: &mut rune::Tx| { s.island.close(); open_agent_run(s, &tool_id, tx); });
        }
        rows = rows.child(row);
    }
    // The web's agents group never calls for attention: a run that needs the person raises its own request.
    // Its count is the runs' count; a lineage on its own carries none.
    card(s, "agents", "agents", "Agents and lineage", (!agents.is_empty()).then_some(agents.len()), None, rows)
}

/// Background jobs the agent left running: the command or task, how long it has gone or took,
/// and its state at the end. A row opens onto the job's full card (`JobCard.tsx`): its widget,
/// or the test progress its output printed.
fn jobs_card(s: &State, heading: &str, jobs: &[awui_view::model::BackgroundJob]) -> El {
    use awui_view::model::{JobKind, JobStatus};
    let t = &s.theme;
    // The whole job (widget included) rides the typed items; the folded model drops it.
    let views: std::collections::HashMap<String, awui_view::jobs::JobView> = awui_view::jobs::chat_jobs(&s.chat_items).iter().map(|job| {
        let view = awui_view::jobs::job_view(job);
        (view.id.clone(), view)
    }).collect();
    // One row per job: the folded list repeats a job per call that reported it, so
    // keep only its newest report (the web's `shownJobs` folds the same way).
    let mut latest: Vec<&awui_view::model::BackgroundJob> = Vec::new();
    for j in jobs.iter().rev() {
        if !latest.iter().any(|seen| seen.id == j.id) {
            latest.push(j);
        }
    }
    latest.reverse();
    let mut rows = list(s);
    for (i, j) in latest.iter().take(8).enumerate() {
        let (tone, word) = match j.status {
            JobStatus::Running => ("working", "Running"),
            JobStatus::Done => ("done", "Done"),
            JobStatus::Failed => ("failed", "Failed"),
            JobStatus::Stopped => ("quiet", "Stopped"),
        };
        let j: &awui_view::model::BackgroundJob = j;
        let title = j.title.as_deref().filter(|x| !x.is_empty()).unwrap_or(&j.label);
        let kind = if j.kind == JobKind::Task { "Task" } else { "Command" };
        let meta = match j.duration_ms {
            Some(ms) => format!("{kind} · {}", awui_view::words::format_duration(ms as f64)),
            None => kind.to_string(),
        };
        let glyph = if j.kind == JobKind::Task { icons::AGENTS } else { icons::TERMINAL };
        let toggle = format!("ctx-job-{}", j.id);
        let open = s.is_open(&toggle);
        let label = format!("{title}, {word}");
        let row = context_row(s, format!("job-{i}"), icon("g", glyph, 13.0, t.muted), title, Some(&meta), Some(readout(tone, word, t)), Some(crate::composer_ui::fold_mark(t, open)), false)
            .role("button")
            .label(label)
            .expanded(open)
            .focusable(true)
            .on_press(move |st: &mut State, _tx: &mut rune::Tx| { st.toggle(&toggle); });
        let mut entry = col().key(format!("job-entry-{i}")).w_full().child(row);
        if open {
            let view = views.get(&j.id).cloned().unwrap_or_else(|| awui_view::jobs::JobView {
                id: j.id.clone(),
                kind: if j.kind == JobKind::Task { "task".into() } else { "shell".into() },
                status: match j.status { JobStatus::Running => "running", JobStatus::Done => "done", JobStatus::Failed => "failed", JobStatus::Stopped => "stopped" }.into(),
                label: j.label.clone(),
                title: j.title.clone(),
                started_at: j.started_at.map(|v| v as f64),
                ended_at: j.ended_at.map(|v| v as f64),
                duration_ms: j.duration_ms.map(|v| v as f64),
                exit_code: j.exit_code,
                output: j.output.clone(),
                widget: None,
            });
            entry = entry.child(col().key("job-detail").w_full().px(6.0).pb(8.0).child(crate::job_ui::job_card_untitled(s, &view, crate::job_ui::Variant::Full)));
        }
        rows = rows.child(entry);
    }
    // Attention follows the web: a running job, or a failed one from the latest turn (an old
    // failure outlives its turn and stops being news).
    let running = jobs.iter().any(|j| j.status == JobStatus::Running);
    let failed_latest = !s.chat_items.is_empty() && {
        let entries = awui_view::context_panel::job_entries(&s.chat_items);
        entries.iter().any(|job| job.status == "failed") && {
            let turns = awui_view::context_panel::turns_of_items(&s.chat_items);
            entries.iter().any(|job| job.status == "failed" && awui_view::context_panel::job_in_latest_turn(job, &turns))
        }
    };
    card(s, "jobs", "jobs", heading, Some(jobs.len()), (running || failed_latest).then_some(t.accent), rows)
}

/// One server-backed section (delegated tasks, side chats, comparisons, second opinions, review comments), drawn like the
/// transcript-derived cards beside it: a lead glyph, the title, a meta line, and the status word with its tone at the end.
fn work_card(s: &State, section: &awui_view::work::WorkSection) -> El {
    use awui_view::work::StatusTone;
    let t = &s.theme;
    let glyph = match section.id {
        "tasks" => icons::AGENTS,
        "sideChats" => icons::CHAT,
        "races" => icons::FLASK,
        "opinions" => icons::SWAP,
        _ => icons::EDIT,
    };
    let mut rows = list(s);
    for (i, r) in section.rows.iter().enumerate() {
        let tone = match r.readout.tone {
            StatusTone::Working => "working",
            StatusTone::Waiting => "waiting",
            StatusTone::Done => "done",
            StatusTone::Failed => "failed",
            StatusTone::Quiet => "quiet",
        };
        let meta = match &r.note {
            Some(note) => format!("{} · {note}", r.meta),
            None => r.meta.clone(),
        };
        let meta = match &r.target {
            // A side chat may answer from another agent than the chat it belongs to; the cut-off sentence stands alone.
            awui_view::work::WorkTarget::SideChat(id) if !meta.ends_with('.') => crate::side_tabs_ui::other_agent(s, id).map(|name| format!("{name} · {meta}")).unwrap_or(meta),
            _ => meta,
        };
        // A row that leads somewhere is a button: a chat, a side chat (resumed when it has no live chat any more), a review comment (the
        // Review pane), a race (the Races room).
        let target = r.target.clone();
        let opens = match &target {
            awui_view::work::WorkTarget::Chat(_) | awui_view::work::WorkTarget::SideChat(_) | awui_view::work::WorkTarget::Review(_) | awui_view::work::WorkTarget::Race(_) => true,
            _ => false,
        };
        let mut row = context_row(s, format!("{}-{i}", section.id), icon("g", glyph, 13.0, t.muted), &r.title, Some(&meta), Some(readout(tone, r.readout.word, t)), opens.then(|| arrow(t)), false);
        if opens {
            row = row.role("button").label(format!("Open {}", r.title)).focusable(true).hover(t.hover()).on_press(move |s: &mut State| { s.island.close(); s.open_work_target(&target); });
        }
        rows = rows.child(row);
    }
    if section.count > section.rows.len() {
        rows = rows.child(text(format!("{} more", section.count - section.rows.len())).font(row_meta()).color(t.muted).px(6.0).py(4.0));
    }
    if section.id == "sideChats" {
        rows = rows.child(row().key("context-new-side").w_full().center().gap(5.0).padding(6.0).radius(6.0).role("button").label("New side chat").focusable(true).hover(t.hover())
            .on_press(|s: &mut State| { s.island.close(); crate::side_ui::ask(s, None); })
            .child(icon("plus", icons::PLUS, 12.0, t.text_2)).child(text("New side chat").font(TextStyle::new(12.0, 400.0).lh(16.0)).color(t.text_2)));
    }
    card(s, section.id, &section.id, section.label, Some(section.count), section.attention.then_some(t.accent), rows)
}

/// Recorded responses for the headless `work` scene: the same fixtures the data layer's tests read.
pub(crate) fn sample_work() -> awui_view::work::WorkView {
    use awui_client::{DelegatedTasks, Races, ReviewThreads, SecondOpinions, SideChats};
    let tasks: DelegatedTasks = serde_json::from_str(include_str!("../../awui-api/tests/fixtures/work-tasks.json")).unwrap_or_default();
    let sides: SideChats = serde_json::from_str(include_str!("../../awui-api/tests/fixtures/work-side-chats.json")).unwrap_or_default();
    let races: Races = serde_json::from_str(include_str!("../../awui-api/tests/fixtures/work-races.json")).unwrap_or_default();
    let opinions: SecondOpinions = serde_json::from_str(include_str!("../../awui-api/tests/fixtures/work-opinions.json")).unwrap_or_default();
    let threads: ReviewThreads = serde_json::from_str(include_str!("../../awui-api/tests/fixtures/work-review-threads.json")).unwrap_or_default();
    awui_view::work::WorkView::from_responses(&tasks.tasks, &sides.side_chats, &races.races, "ws-alpha", &opinions.opinions, &threads.threads)
}

fn questions_card(s: &State, count: usize, sheet: bool) -> El {
    let t = &s.theme;
    let body = col()
        .w_full()
        .padding(3.0)
        .gap(2.0)
        .child(
            row()
                .w_full()
                .gap(6.0)
                .pt(6.0)
                .px(7.0)
                .pb(2.0)
                .child(el().mt(2.0).child(icon("warn", icons::WARNING, 13.0, t.warn)))
                .child(text(s.requests.first().map(|r| r.subject.trim()).filter(|m| !m.is_empty()).unwrap_or("This chat needs a human answer before it can proceed.").to_string()).font(TextStyle::new(12.0, 400.0).lh(16.8)).color(t.text_2).wrap().grow(1.0).min_w(0.0)),
        )
        .child(
            row()
                .key("jump")
                .w_full()
                .gap(5.0)
                .padding(6.0)
                .pl(7.0)
                .radius(6.0)
                .center_y()
                .role("button")
                .label("Jump to the request")
                .focusable(true)
                .hover(t.hover())
                // Scroll the conversation to the waiting request, never answering it; a phone
                // sheet closes first so the transcript it reveals is not behind the scrim.
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                    if sheet { s.open_context(); }
                    jump_to_request(s, tx);
                })
                .child(text("Jump to the request").font(TextStyle::new(12.0, 400.0).lh(16.0)).color(t.warn))
                .child(icon("go", icons::ARROW_RIGHT, 12.0, t.warn)),
        );
    let summary = s.requests.first().map_or_else(|| "Questions and permissions".to_string(), |request| {
        let title = request.title.lines().next().unwrap_or("request").trim();
        // The web's words: a plain approval is an "Approval", any other ask a "Request".
        let kind = if matches!(request.kind, awui_view::model::RequestKind::Approval) { "Approval" } else { "Request" };
        format!("{kind}: {}", if title.is_empty() { "request" } else { title })
    });
    card(s, "questions", "questions", &summary, Some(count), Some(t.warn), body)
}

/// The panel with nothing running says so once, in words, in a card of its own.
fn idle_card(t: &Theme) -> El {
    row()
        .key("ctx-idle")
        .w_full()
        .min_h(32.0)
        .px(10.0)
        .py(6.0)
        .radius(12.0)
        .fill(face(t))
        .border(1.0, t.hairline())
        .center_y()
        .child(text("No agents, jobs or comments.").font(TextStyle::new(12.0, 400.0).lh(16.8)).color(t.muted).wrap())
}

fn usage_card(s: &State) -> El {
    let t = &s.theme;
    let Some(data) = crate::context_details::data(s) else {
        return card(s, "usage", "memory", "Context and usage", None, None, list(s).child(context_row(s, "usage-unreported".into(), el().w(24.0), "Context unreported", Some("No context figures reported"), None, None, false)));
    };
    let mut rows = list(s);
    // The delegated children's own totals, kept apart from this chat's window (`ContextPanel.tsx`):
    // only completed children that reported usage count, and the first one's chat opens from here.
    if let Some(report) = &data.delegates {
        let meta = format!("{} tokens across {} {} with reported usage · {} cached input",
            awui_view::context_panel::token_count(Some(report.tokens)), report.children as u64,
            if report.children == 1.0 { "child" } else { "children" }, awui_view::context_panel::token_count(Some(report.cached_input)));
        let mut row = context_row(s, "delegated-tokens".into(), icon("g", icons::AGENTS, 13.0, t.muted), "Delegated work tokens", Some(&meta), None, Some(arrow(t)), false);
        if let Some(child) = report.child_session_ids.first() {
            let child = child.clone();
            row = row.role("button").label("Open delegated child usage").focusable(true).hover(t.hover())
                .on_press(move |s: &mut State| s.open_work_chat(&child));
        }
        rows = rows.child(row).child(text("Actual completed child-session totals, separate from the parent's window and session usage. Running or unreported child work is excluded.").font(row_meta()).color(t.muted).wrap().px(6.0).py(2.0));
    }
    rows = rows.child(
        context_row(s, "usage".into(), crate::context_details::pie(data, t, 24.0), "Context used", Some(&data.meta()), None, Some(arrow(t)), false)
            .role("button")
            .label("Open context and timings")
            .focusable(true)
            .on_press(crate::open_context_details),
    );
    card(s, "usage", "memory", "Context and usage", None, (data.percent() >= awui_view::context_tone::CONTEXT_WARN_PERCENT).then_some(t.warn), rows)
}


fn jump_row_height(s: &State, chapters: &[Chapter]) -> f32 {
    let _ = (s, chapters);
    if crate::ui::narrow() { 61.0 } else { 45.0 }
}

/// A fixed row of ordinary navigation actions. They reveal real groups and focus their disclosures,
/// never tabs, and never answer a request. Counts stay inside the 32px targets.
fn jump_row(s: &State, chapters: &[Chapter]) -> El {
    let t = &s.theme;
    let h = if crate::ui::narrow() { 48.0 } else { 32.0 };
    let mut nav = row().key("context-jumps").role("navigation").label("Jump to section").w_full().h(h + 13.0).px(12.0).py(6.0).gap(6.0);
    if chapters.len() >= 3 {
        nav = nav.child(jump_button("jump-chapters", icons::MENU, &format!("Jump to chapters, {}", chapters.len()), chapters.len(), true, h, t, |s, tx| {
            unfold_context_card(s, "chapters");
            tx.scroll_into_view_in("context-scroller", "ctx-chapters-head".to_string());
            tx.focus_when_shown("ctx-chapters-head", true);
        }));
    }
    let requests = s.requests.len();
    let work = crate::context_summary(s).count;
    let work_label = if requests > 0 { "Jump to the request" } else { "Jump to active work" };
    let work_name = if work > 0 { format!("{work_label}, {work}") } else { work_label.to_string() };
    nav = nav.child(jump_button("jump-work", icons::AGENTS, &work_name, work, false, h, t, move |s, tx| {
        if requests > 0 {
            if crate::ui::narrow() { s.open_context(); }
            jump_to_request(s, tx);
            return;
        }
        if crate::ui::narrow() { s.open_context(); }
        let agents = agent_rows(s);
        let runs = if s.work.section("tasks").is_some() { Vec::new() } else { agents };
        let first = if !runs.is_empty() || lineage_of(s).is_some() { "agents" }
            else if s.work.section("tasks").is_some() { "tasks" }
            else if !s.background_jobs.is_empty() { "jobs" }
            else if s.work.section("sideChats").is_some() { "sideChats" }
            else { "memory" };
        unfold_context_card(s, first);
        let head = if first == "memory" { "ctx-usage-head".to_string() } else { format!("ctx-{first}-head") };
        tx.scroll_into_view_in("context-scroller", head.clone());
        tx.focus_when_shown(head, true);
    }));
    let races = s.work.section("races").is_some();
    let count = s.work.race_count;
    let race_label = if count > 0 { format!("Inspect project races, {count}") } else { "Inspect project races".to_string() };
    nav = nav.child(jump_button("jump-races", icons::FLASK, &race_label, count, false, h, t, move |s, tx| {
        if crate::ui::narrow() { s.open_context(); }
        if !races { s.open_race(None); return; }
        unfold_context_card(s, "races");
        tx.scroll_into_view_in("context-scroller", "ctx-races-head".to_string());
        tx.focus_when_shown("ctx-races-head", true);
    }));
    nav
}

/// One 16px glyph, an optional 14px count and 6px between them, on the shared 32px control radius.
fn jump_button(key: &str, glyph: Glyph, label: &str, count: usize, chapters: bool, height: f32, t: &Theme, on_press: impl Fn(&mut State, &mut rune::Tx) + 'static) -> El {
    let action = std::sync::Arc::new(on_press);
    let keyboard = action.clone();
    let mut b = row()
        .key(key.to_string()).role("button").label(label.to_string()).focusable(true)
        .grow(1.0).min_w(0.0).h(height).px(6.0).gap(6.0).center().radius(8.0)
        .hover(t.hover()).on_press(move |s: &mut State, tx: &mut rune::Tx| action(s, tx))
        .on_key(move |s, key, tx| {
            let activate = match key.key { rune::Key::Enter => true, rune::Key::Text(ref text) if text == " " => true, _ => false };
            if !activate { return false; }
            keyboard(s, tx);
            true
        })
        .child(icon("g", glyph, 16.0, t.muted));
    if count > 0 {
        let (fill, ink) = if chapters { (crate::theme::srgb_mix(face(t), t.text, 0.12), t.text_2) } else { (t.accent, t.accent_fg) };
        b = b.child(el().key("badge").min_w(14.0).h(14.0).px(3.0).radius(7.0).fill(fill).center()
            .child(text(awui_view::context_panel::summary_badge(count)).font(TextStyle::new(9.5, 600.0).lh(14.0)).color(ink)));
    }
    b
}
