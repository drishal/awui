//! A run's process card: the head with its kind stack, the fold body, chevron, step rows and working rays.

use rune::{El, LoopSpec, Transition, col, el, row, text};

use crate::icons::Glyph;
use crate::model::{Kind, Process, Step, Turn};
use crate::theme::{self, Theme};
use crate::ui::{hairline, icon, icons};
use crate::State;


use super::agents::agents_block;
use super::notice::{compaction_chip, notice_row};
use super::request::{settled_row, waiting_row};
use super::thought::thought_row;
use super::tool::tool_row;

/// What stands before any prompt without a call of its own (`turns.ts` `isPreamble`).
pub(crate) fn is_preamble(t: &Turn) -> bool {
    t.prompt.is_empty() && !t.process.iter().chain(&t.work_after).any(|work| work.steps.iter().any(|step| matches!(step, Step::Tool(_) | Step::Agents { .. })))
}

/// The run's card: one head ("Worked for 1s · Used 8 tools"), a chevron that turns with the body's
/// spring, and when open one row per call, edge to edge, divided by hairlines.
pub(super) fn process_card(s: &State, t: &Turn, p: &Process) -> El {
    if is_preamble(t) {
        // A preamble (what stands before any prompt: startup notices, or a compaction's divider)
        // draws its items plain, no fold and no head. Calls a compaction
        // kept without their prompt fold like any turn's.
        let mut plain = col().key(format!("proc-{}", p.id)).w_full().growth(crate::fold_give::growth(s));
        for (i, step) in p.steps.iter().enumerate() {
            plain = plain.child(crate::fold_give::riding(s, step_row(s, t, p, i, step, false)));
        }
        return plain;
    }
    // A turn whose agent wrote back between calls draws in stretches (`SegmentedWork`): each
    // stretch of work folds, then the reply after it, then the next stretch. Without a reply the
    // one fold below is the whole run, exactly as before.
    if p.steps.iter().any(|step| matches!(step, Step::Reply { .. })) {
        return segmented_card(s, t, p);
    }
    // A settled stretch with no call and no head word (the notice a handoff or a continue-on left
    // after the answer) stands as its rows, unfolded (`Conversation.tsx` `process-inline`).
    if !p.live && p.label.is_empty() && !p.steps.iter().any(|step| matches!(step, Step::Tool(_) | Step::Agents { .. })) {
        let mut plain = col().key(format!("proc-{}", p.id)).w_full().growth(crate::fold_give::growth(s));
        for (i, step) in p.steps.iter().enumerate() {
            plain = plain.child(crate::fold_give::riding(s, step_row(s, t, p, i, step, false)));
        }
        return plain;
    }
    let key = format!("proc-{}", p.id);
    let open = fold_open(s, &key, p.live);
    fold_card(s, t, &key, &p.label, &p.steps, p, open, None, p.live)
}

/// One row of a run drawn in stretches (the web's `SegmentedWork`): a stretch's card, a stretch of thinking alone, or the
/// reply that ends a stretch. A long run has hundreds, so the transcript mounts, versions and rebuilds each by itself.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Stretch {
    /// The key its element draws under, which is also its row's.
    pub(crate) key: String,
    /// Which stretch of the run it belongs to.
    pub(crate) n: usize,
    /// The steps it draws.
    pub(crate) steps: std::ops::Range<usize>,
    shape: Shape,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    /// A fold of its own; `live` is the stretch the run is working in.
    Card { live: bool },
    /// Thinking alone, unfolded (`process-inline`).
    Inline,
    Reply,
}

impl Stretch {
    /// The fold a step of this row stands in, if it stands in one.
    pub(crate) fn fold(&self) -> Option<&str> { matches!(self.shape, Shape::Card { .. }).then_some(self.key.as_str()) }

    /// Whether this row is the live stretch the run is working in.
    pub(crate) fn live(&self) -> bool { matches!(self.shape, Shape::Card { live: true }) }

    /// A height to stand in for a row that has not been laid out yet.
    fn estimate(&self, steps: &[Step]) -> f32 {
        match (&self.shape, steps.get(self.steps.start)) {
            (Shape::Reply, Some(Step::Reply { text, .. })) => text.lines().map(|line| (line.len() / 100 + 1) as f32 * 24.0).sum(),
            (Shape::Inline, _) => 33.0 * self.steps.len() as f32,
            _ => 40.0,
        }
    }
}

/// A run split at its replies, in the order its rows draw; empty when it has none and draws as one card.
pub(crate) fn stretches(p: &Process) -> Vec<Stretch> {
    let is_reply = |step: &Step| matches!(step, Step::Reply { .. });
    let Some(last_reply) = p.steps.iter().rposition(is_reply) else { return Vec::new() };
    let replies = p.steps.iter().filter(|step| is_reply(step)).count();
    // Steps after the last reply are a stretch of their own, and a live run always has one: with nothing in it yet it owns the spinner.
    let last = if last_reply + 1 < p.steps.len() || p.live { replies } else { replies - 1 };
    let mut out = Vec::with_capacity(replies * 2 + 1);
    let mut start = 0;
    for n in 0..=last {
        let end = p.steps[start..].iter().position(is_reply).map_or(p.steps.len(), |at| start + at);
        let steps = &p.steps[start..end];
        let key = format!("proc-{}-seg{n}", p.id);
        let live = p.live && n == last && end == p.steps.len();
        if !steps.is_empty() && !live && steps.iter().all(|step| matches!(step, Step::Thought { .. })) {
            out.push(Stretch { key: format!("{key}-inline"), n, steps: start..end, shape: Shape::Inline });
        } else if !steps.is_empty() || live {
            out.push(Stretch { key, n, steps: start..end, shape: Shape::Card { live } });
        }
        if let Some(Step::Reply { id, .. }) = p.steps.get(end) {
            out.push(Stretch { key: format!("interim-{id}"), n, steps: end..end + 1, shape: Shape::Reply });
        }
        start = end + 1;
    }
    out
}

/// The way to a step of `turn` in the transcript: the fold it stands in, and the rows to go through to it. A long run lays
/// out only its rows near the view, so its column, then the step's own row, are each there only once the one before is.
pub(crate) fn way_to(turn: &Turn, step: &str) -> Option<(String, Vec<String>)> {
    let (p, at) = turn.work_after.iter().chain(&turn.process).find_map(|p| Some((p, p.steps.iter().position(|s| crate::arrivals::step_id(s) == step)?)))?;
    let run = format!("proc-{}", p.id);
    let Some(row) = stretches(p).into_iter().find(|row| row.steps.contains(&at)) else { return Some((run.clone(), vec![run])) };
    Some((row.fold().unwrap_or(&run).to_string(), vec![run, row.key]))
}

/// The column a run's stretches stand in, before its rows.
fn stretch_column(s: &State, p: &Process) -> El {
    col().key(format!("proc-{}", p.id)).w_full().growth(crate::fold_give::growth(s)).gap(10.0)
}

fn segmented_card(s: &State, t: &Turn, p: &Process) -> El {
    stretches(p).iter().fold(stretch_column(s, p), |out, stretch| out.child(crate::fold_give::riding(s, stretch_row(s, t, p, stretch))))
}

/// The transcript's run at `turn` (its work after the answer when `after`), its stretches lazy rows of their own: a run of
/// hundreds of calls mounts the few near the view, and a fold, an arriving row or a word rebuilds only the rows it moves.
/// The column keeps the keys and gaps the eager one ([`segmented_card`]) draws.
pub(crate) fn run_rows(s: &State, turn: usize, t: &Turn, after: bool) -> El {
    let Some(p) = (if after { &t.work_after } else { &t.process }) else { return el() };
    let rows: std::rc::Rc<[Stretch]> = if is_preamble(t) { Vec::new() } else { stretches(p) }.into();
    if rows.is_empty() { return crate::find_ui::mark(s, process_card(s, t, p), &format!("proc-{}", p.id)); }
    let count = rows.len();
    // Rune calls for a rekey only when the keys change, never for new words inside a row.
    let version = stretch_keys_version(&rows);
    let (keys, sizes) = (rows.clone(), rows.clone());
    stretch_column(s, p)
        .virtual_rows(count, 60.0,
            move |_: &State, i| keys.get(i).map_or("", |row| row.key.as_str()).to_string().into(),
            move |s: &State, i| {

                let source = s.transcript_rows();
                let (Some(row), Some(t)) = (rows.get(i), source.index.turns.get(turn)) else { return el() };
                let Some(p) = (if after { &t.work_after } else { &t.process }) else { return el() };
                let version = source.stretch_version(turn, p, row);
                let drawn = rune::memo(format!("transcript-{}", row.key), version, || crate::find_ui::mark(s, stretch_row(s, t, p, row), &row.key)).arrives_whole();
                crate::fold_give::riding(s, drawn)
            })
        .virtual_rows_version(version)
        .virtual_row_estimates(move |s: &State, i| {
            let steps = s.turns.get(turn).and_then(|t| if after { t.work_after.as_ref() } else { t.process.as_ref() }).map_or(&[][..], |p| &p.steps);
            sizes.get(i).map_or(60.0, |row| row.estimate(steps))
        })
        .virtual_row_estimates_version(version)
        .virtual_overscan(0.5, 0.25)
}

/// The row keys of a run's stretches, hashed in order: the one structural word `El::virtual_rows_version`
/// (and its estimates version) may read, so a streamed word never rekeys the run's rows.
fn stretch_keys_version(rows: &[Stretch]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    rows.len().hash(&mut hasher);
    for row in rows { row.key.hash(&mut hasher); }
    hasher.finish()
}

fn stretch_row(s: &State, t: &Turn, p: &Process, stretch: &Stretch) -> El {
    let steps = p.steps.get(stretch.steps.clone()).unwrap_or(&[]);
    match (stretch.shape, steps.first()) {
        (Shape::Reply, Some(Step::Reply { id, text, streaming })) => crate::arrivals::arrive(s, id, interim_reply(s, id, text, *streaming)),
        // A stretch of thinking alone stands as its rows, unfolded into a card (`process-inline`).
        (Shape::Inline, _) => steps.iter().fold(col().key(stretch.key.clone()).w_full().gap(1.0), |rows, step| rows.child(step_row(s, t, p, 0, step, false))),
        (Shape::Card { live }, _) => {
            let open = fold_open(s, &stretch.key, live);
            // Only the first fold carries the duration; a settled later stretch's head is its counts.
            let label = if stretch.n == 0 || live { p.label.as_str() } else { "" };
            fold_card(s, t, &stretch.key, label, steps, p, open, Some(stretch.n), live)
        }
        (Shape::Reply, _) => el(),
    }
}

/// A reply between calls (`InterimReply`): the answer's Markdown, no actions, after its stretch.
fn interim_reply(s: &State, id: &str, text: &str, streaming: bool) -> El {
    let index = id.bytes().fold(0usize, |acc, b| acc.wrapping_mul(31).wrapping_add(b as usize)) % 4096;
    col()
        .key(format!("interim-{id}"))
        .w_full()
        .child(crate::ui::markdown_part(s, index, 250, text, streaming, None))
}

/// One fold: the head ("Worked for 1s · Used 8 tools" on the first, its counts alone on a later
/// settled stretch), a chevron that turns with the body's spring, and when open one row per step.
/// The head moves its own fold only: a turn's stretches open and shut one by one, as the web's do.
#[allow(clippy::too_many_arguments)]
fn fold_card(s: &State, t: &Turn, key: &str, label: &str, steps: &[Step], p: &Process, open: bool, segment: Option<usize>, live_here: bool) -> El {
    let th = &s.theme;
    let count = steps.iter().map(|step| match step {
        Step::Tool(_) => 1,
        Step::Agents { runs, .. } => runs.len(),
        _ => 0,
    }).sum::<usize>();
    let head_label = if label.is_empty() {
        format!("Used {} {}", count, if count == 1 { "tool" } else { "tools" })
    } else {
        format!("{label}, used {count} {}", if count == 1 { "tool" } else { "tools" })
    };
    // One call is its own card, live or settled (`is-single`): a head saying "Used 1 tool" over
    // the row that says the same would only say it twice, so no head draws and the body stands open.
    let single = is_single(steps);
    // The three skins (`tool-card.css`): the card's held head, the line skin's
    // flat rule-under head, and zen's 26 px head with its chevron behind the words.
    let style = crate::appearance_ui::tool_style(s);
    let zen = matches!(style, awui_client::ToolStyle::Zen);
    let line_skin = !matches!(style, awui_client::ToolStyle::Cards);
    let head_h = if zen { 26.0 } else if line_skin { 30.0 } else { (40.0 * s.appearance.text_scale).round() };
    let mut head = row()
        .key(format!("{key}-head"))
        .w_full()
        .h(head_h)
        .pl(if zen { 0.0 } else if line_skin { 2.0 } else { 10.0 })
        .pr(if zen { 0.0 } else if line_skin { 2.0 } else { 12.0 })
        .pb(if line_skin && !zen { 5.0 } else { 0.0 })
        .gap(if zen { 6.0 } else { 10.0 })
        .center_y()
        .role("button")
        .label(head_label)
        .expanded(open)
        .focusable(true);
    if !line_skin {
        // Only the card's head takes a hover wash; the flat heads change ink instead.
        head = head.hover(th.hover());
    }
    {
        // Opened through the open set (so find's and a call row's reveal, which insert there, still
        // open), a live fold shut by hand through its `-shut` marker, which only its own head clears.
        let fold = key.to_string();
        head = head.on_press(move |st: &mut State, tx: &mut rune::Tx| {
            let opening = !fold_open(st, &fold, live_here);
            crate::fold_give::start(st, &fold, opening, tx);
            let shut = format!("{fold}-shut");
            if opening {
                st.open.insert(fold.clone());
                st.open.remove(&shut);
            } else {
                st.open.remove(&fold);
                st.open.insert(shut);
            }
        });
    }
    // The stack repeats the rows' glyphs, so an open settled fold hides it; a live one keeps it
    // (the rows are still arriving), and a phone width has room for its words or its icons, not both.
    if !line_skin && (!open || live_here) && crate::ui::window_width() >= 480.0 {
        head = head.child(match segment {
            None => kind_stack(s, t, p),
            Some(_) => seg_kind_stack(s, steps),
        });
    }
    if !label.is_empty() {
        // The label is the head's one shrinking text (`process-label` ellipsises on the web):
        // the counts, the Compacted chip and the chevron keep their widths, and the chevron
        // stays pinned at the head's right inset however long the label runs.
        let label_ink = if zen { th.text_2 } else { th.text };
        let label_font = if zen { rune::TextStyle::new(13.0, 500.0).lh(19.5) } else { theme::heading() };
        let mut label_el = text(label).key("label").font(label_font).color(label_ink).truncate().min_w(0.0).shrink();
        if live_here && line_skin && !s.reduced {
            // The flat heads' one live motion: a slow sheen breathing over the
            // label on the working clock (the web's label shimmer), still in reduced motion.
            label_el = label_el.looping(crate::pulse());
        }
        head = head.child(label_el);
    }
    if count > 0 {
        // A later settled stretch carries no duration word, and no dot before its counts either.
        // Cards count tools; the flat skins name what the run ran, by kind
        // (`countSummary`: "3 reads, 1 edit, 2 commands").
        let words = if line_skin {
            line_counts(s, t, steps)
        } else {
            format!("Used {} {}", count, if count == 1 { "tool" } else { "tools" })
        };
        // Web `.process-counts` is 13 px / 500 across all three skins.
        let count_font = rune::TextStyle::new(13.0, 500.0).lh(19.5);
        head = head.child(text(if label.is_empty() { words } else { format!("·  {words}") }).key("count").font(count_font).color(th.muted));
    }
    // This fold's own steps, never the whole run's: a turn split by its replies draws a fold per stretch, and only the one
    // the boundary stands in says so (`Conversation.tsx`'s `compacted` reads the segment's items the same way).
    if steps.iter().any(|step| matches!(step, Step::Notice(notice) if awui_view::fold::is_compaction_notice(notice))) {
        head = head.child(compaction_chip(s));
    }
    // The leading fold repeats the turn's change counts while it runs (the settled turn's file
    // summary below says them again): `+3 −2` in the diff inks, at the head's own small size.
    if segment.map_or(true, |n| n == 0) && (p.live || t.files.is_empty()) && !single {
        let added: u32 = t.files.iter().map(|f| f.added).sum();
        let removed: u32 = t.files.iter().map(|f| f.removed).sum();
        if added + removed > 0 {
            let stat_font = rune::TextStyle::new(12.0, 400.0).lh(16.0).mono();
            let mut stat = row().key("change-counts").gap(4.0).center_y();
            if added > 0 { stat = stat.child(text(format!("+{added}")).font(stat_font.clone()).color(th.ok)); }
            if removed > 0 { stat = stat.child(text(format!("\u{2212}{removed}")).font(stat_font).color(th.danger)); }
            head = head.child(stat);
        }
    }
    if !zen {
        // Cards and lines pin the chevron (and the live mark) to the head's right
        // edge; zen's chevron stays right behind its words, so no spacer draws.
        head = head.child(el().key("spacer").grow(1.0));
    }
    if live_here && steps.iter().any(|step| matches!(step, Step::Waiting { .. })) {
        // Held by a question, the head wears the still amber dot the request row wears, not the rays.
        head = head.child(el().key("process-wait-dot").size(14.0, 14.0).center().child(el().size(6.0, 6.0).radius(3.0).fill(th.warn)));
    } else if live_here {
        // The run's one sign of life sits at the head's end, beside the chevron (the rows carry their own).
        head = head.child(working_rays(th));
    }
    head = head.child(if zen {
        // Zen's one affordance: always shown, right behind the words, pointing
        // at them shut (turned a quarter) and down open.
        chevron_zen(s, key, open, th)
    } else {
        fold_chevron(s, key, open, true)
    });

    let mut card = col().key(key.to_string()).w_full().growth(crate::fold_give::growth(s));
    if !single {
        card = card.child(head);
        if line_skin && !zen {
            // The line skin's head rule (`border-bottom`): one hairline under the words.
            card = card.child(el().key(format!("{key}-head-rule")).w_full().h(1.0).fill(th.hairline()));
        }
        if live_here && !open {
            if let Some(pill) = live_thought_pill(s, t, key) {
                card = card.child(pill);
            }
        }
    }
    if !line_skin {
        card = card.radius(12.0).clip_rounded(12.0).fill(th.card()).border(1.0, th.hairline());
    }
    // Every skin's body carries its own gutter (edge-to-edge rows in cards,
    // 2 px gutter in lines, and zen's rail border in steps_body), so the fold
    // wrapper adds no extra 10 px inset around rows or open tool tiles.
    let body_inset = Some((0.0, 0.0, 0.0));
    card = card.child(fold_body(s, key, open || single, body_inset, || steps_body(s, t, p, steps, key, style, single)));
    card
}

/// One call is its own card, live or settled (`is-single`): a head saying "Used
/// 1 tool" over the row that says the same would only say it twice.
pub(super) fn is_single(steps: &[Step]) -> bool {
    steps.iter().filter(|step| matches!(step, Step::Tool(_) | Step::Agents { .. })).count() == 1
        && steps.iter().all(|step| matches!(step, Step::Tool(_) | Step::Agents { .. } | Step::Thought { .. }))
}

/// The flat skins' head counts (`countSummary` over the turn's own categories,
/// first three with an ellipsis): each call by its recorded category, a
/// delegation as one delegation. Falls back to the drawn kinds with no record.
fn line_counts(s: &State, t: &Turn, steps: &[Step]) -> String {
    let mut counts: std::collections::BTreeMap<String, f64> = std::collections::BTreeMap::new();
    for step in steps {
        match step {
            Step::Tool(call) => {
                let category = crate::tool_body::call_item(s, t, call).map_or_else(|| match call.kind {
                    Kind::Read => "read", Kind::Search => "search", Kind::Web => "web", Kind::Edit => "edit", Kind::Write => "write",
                    Kind::Command | Kind::Test => "command", Kind::Agent => "agent", Kind::Plan | Kind::Script | Kind::Mcp | Kind::Other => "other",
                }, |item| item.category.as_str());
                *counts.entry(category.to_string()).or_insert(0.0) += 1.0;
            }
            Step::Agents { .. } => *counts.entry("agent".to_string()).or_insert(0.0) += 1.0,
            _ => {}
        }
    }
    awui_view::turns::count_summary(&counts)
}

/// A fold's openness: opened through the open set, shut only through its `-shut` marker, and
/// otherwise following its default — a live fold starts open (the web's `open` follows
/// `turn.live` until touched), a settled one starts shut.
fn fold_open(s: &State, key: &str, live_default: bool) -> bool {
    s.is_open(key) || (live_default && !s.is_open(&format!("{key}-shut")))
}

/// The shut live fold's one-line thought (`process-thought`): the newest thinking's first
/// sentence under the head, so a closed card still says what the run is turning over.
fn live_thought_pill(s: &State, t: &Turn, key: &str) -> Option<El> {
    let th = &s.theme;
    let thought = s.source.iter().find(|web| web.id == t.id).and_then(awui_view::turns::latest_thought)?;
    Some(
        row()
            .key(format!("{key}-thought"))
            .w_full()
            .px(10.0)
            .pb(8.0)
            .gap(6.0)
            .center_y()
            .child(icon("spark", icons::SPARK, 12.0, th.thinking))
            .child(text("Thought").font(rune::TextStyle::new(13.0, 500.0).lh(19.5).mono()).color(th.text_2))
            .child(text(thought).font(theme::small()).color(th.muted).truncate().min_w(0.0).grow(1.0)),
    )
}

/// A fold's steps: a run can hold hundreds of calls; mount its tail until the person asks for all
/// of them, so one open card never lays out a whole run on every frame.
fn steps_body(s: &State, t: &Turn, p: &Process, steps: &[Step], key: &str, style: awui_client::ToolStyle, single: bool) -> El {
    let th = &s.theme;
    let zen = matches!(style, awui_client::ToolStyle::Zen);
    let line_skin = !matches!(style, awui_client::ToolStyle::Cards);
    let total = steps.len();
    let all_key = format!("{key}-all");
    let all = s.is_open(&all_key);
    let start = if total > VISIBLE_STEPS && !all { total - VISIBLE_STEPS } else { 0 };
    let mut body = col().key(format!("{key}-steps")).w_full().growth(crate::fold_give::growth(s));
    if zen && !single {
        // The rail: the body's 1 px left border at 2 px, its lines hanging 11 px
        // in (`tool-card.css` zen geometry); a single call has no head to hang from.
        body = body.ml(2.0).mr(-2.0).pl(11.0).pt(2.0).pb(6.0).border_sides([0.0, 0.0, 0.0, 1.0], th.hairline());
    } else if line_skin {
        body = body.pt(4.0);
    } else if let Some(last) = steps.last() {
        // Cards skin matches `.process-card .process-body`: zero bottom padding when the tail is
        // collapsed or an open tool tile (its tile fills the card foot); 12 px only for an open prose row.
        let tail_open_prose = match last {
            Step::Thought { id, streaming, .. } => s.is_open(&format!("thought-{id}")) ^ *streaming,
            Step::Notice(n) => n.detail.is_some() && s.is_open(&format!("notice-{}", n.id)),
            Step::Waiting { id, .. } | Step::Settled { id, .. } => s.is_open(&format!("request-{id}")),
            _ => false,
        };
        if tail_open_prose {
            body = body.pb(12.0);
        }
    }
    let more_px = if zen { 6.0 } else if line_skin { 2.0 } else { 12.0 };
    if start > 0 {
        let toggle = all_key.clone();
        let label = format!("Show {start} earlier {}", if start == 1 { "call" } else { "calls" });
        if !zen && !single {
            body = body.child(hairline(th));
        }
        body = body.child(
            row().key(format!("{key}-more")).w_full().h(36.0).px(more_px).gap(8.0).center_y().role("button").label(label.clone()).focusable(true).hover(th.hover())
                .on_press(move |st: &mut State| st.toggle(&toggle))
                .child(icon("more", icons::CHEVRON_DOWN, 13.0, th.muted))
                .child(text(label).font(theme::label()).color(th.muted)),
        );
    }
    for (i, step) in steps.iter().enumerate().skip(start) {
        // Cards and lines rule between rows; zen drops every hairline, and a single-call card has no top rule.
        if !zen && !(single && i == start) && !(line_skin && i == start && start == 0) {
            body = body.child(crate::fold_give::riding(s, hairline(th)));
        }
        body = body.child(crate::fold_give::riding(s, step_row(s, t, p, i, step, single)));
    }
    if all && total > VISIBLE_STEPS {
        let toggle = all_key.clone();
        body = body.child(hairline(th)).child(
            row().key(format!("{key}-fewer")).w_full().h(36.0).px(more_px).gap(8.0).center_y().role("button").label("Show fewer calls").focusable(true).hover(th.hover())
                .on_press(move |st: &mut State| st.toggle(&toggle))
                .child(icon("fewer", icons::CHEVRON_DOWN, 13.0, th.muted))
                .child(text("Show fewer calls").font(theme::label()).color(th.muted)),
        );
    }
    body
}

/// A stretch's icon stack from its own steps (the fallback `kind_stack` maps by kind, no record).
fn seg_kind_stack(s: &State, steps: &[Step]) -> El {
    use awui_view::tool_kinds::{icon_stack, ToolKindChip};
    let th = &s.theme;
    let mut chips: Vec<ToolKindChip> = Vec::new();
    for step in steps {
        let kind = match step {
            Step::Tool(call) => Some(call.kind),
            Step::Agents { .. } => Some(Kind::Agent),
            _ => None,
        };
        let Some(kind) = kind else { continue };
        let category = match kind {
            Kind::Read => "read", Kind::Search => "search", Kind::Web => "web", Kind::Edit => "edit", Kind::Write => "write",
            Kind::Command | Kind::Test => "command", Kind::Agent => "agent", Kind::Plan | Kind::Script | Kind::Mcp | Kind::Other => "other",
        };
        let chip = ToolKindChip { key: format!("{kind:?}"), category: category.into(), server: None, test: (kind == Kind::Test).then_some(true), plan: (kind == Kind::Plan).then_some(true), script: (kind == Kind::Script).then_some(true) };
        if !chips.iter().any(|c| c.key == chip.key && c.server == chip.server) {
            chips.push(chip);
        }
    }
    let stack = icon_stack(&chips, 3);
    let mut out = row().key("kinds").gap(1.0).center_y().transition(rune::Transition::opacity()).transition_motion(theme::ENTER, theme::LEAVE);
    for (i, chip) in stack.shown.iter().enumerate() {
        out = out.child(el().key(format!("k{i}")).size(18.0, 20.0).center().child(icon("g", script_chip_glyph(chip), 14.0, th.muted)));
    }
    if stack.more > 0 {
        out = out.child(text(format!("+{}", stack.more)).key("more").font(rune::TextStyle::new(11.0, 500.0).lh(14.0)).color(th.muted).pl(3.0));
    }
    out
}

/// Prose inside a fold (`process-text`): thought size and ink, under the sentences' column.
fn process_text(s: &State, id: &str, body: &str) -> El {
    let th = &s.theme;
    let style = crate::appearance_ui::markdown_style(s)
        .text(th.text_2)
        .body_font(crate::appearance_ui::scale_text(rune::TextStyle::new(13.0, 400.0).lh(21.06), s.appearance.text_scale))
        .code_block_font(crate::appearance_ui::scale_text(theme::mono(), s.appearance.text_scale))
        .code_block_text(th.text_2)
        .plain_code_text(th.text_2);
    let index = id.bytes().fold(0usize, |acc, b| acc.wrapping_mul(31).wrapping_add(b as usize)) % 4096;
    col()
        .key(format!("text-{id}"))
        .w_full()
        .pl(30.0)
        .pt(2.0)
        .pb(4.0)
        .child(crate::ui::markdown_part_styled(
            s,
            index,
            251,
            body,
            false,
            None,
            &style,
            crate::appearance_ui::scale_text(rune::TextStyle::new(13.0, 400.0).lh(21.06), s.appearance.text_scale),
            th.text_2,
        ))
}

/// An open run mounts at most this many step rows until asked for the rest.
const VISIBLE_STEPS: usize = 40;

/// A chevron that turns as every `.fold-chevron` does, on `--spring` over `--dur-open` both ways (`FOLD_TURN`):
/// a vector path rotated, never a scaled glyph.
/// `down_when_closed` is the card's own (down closed, up open); a row's chevron is the same turn.
pub(super) fn chevron(key: String, open: bool, t: &Theme, quiet: bool) -> El {
    let ink = if quiet { t.muted.alpha(0.7) } else { t.text_2 };
    el()
        .key(key)
        .size(14.0, 14.0)
        .rotate(if open { std::f32::consts::PI } else { 0.0 })
        .rotate_motion(theme::FOLD_TURN)
        .child(icon("g", icons::CHEVRON_DOWN, 14.0, ink))
}

/// [`chevron`] for the fold `fold` (its `{fold}-chev`): a press turns it frame by frame on the clock its
/// body moves on (`fold_give::turn`), so head and body land together; any other change turns on `FOLD_TURN`.
pub(crate) fn fold_chevron(s: &State, fold: &str, open: bool, quiet: bool) -> El {
    turned(s, fold, chevron(format!("{fold}-chev"), open, &s.theme, quiet), 0.0, std::f32::consts::PI)
}

/// A fold chevron `chev` turned to its pressed fold's frame (between its `shut` and `open` angles), if one drives it.
pub(super) fn turned(s: &State, fold: &str, chev: El, shut: f32, open: f32) -> El {
    match crate::fold_give::turn(s, fold) {
        Some(share) => chev.rotate(crate::fold_give::angle(shut, open, share)).rotate_motion(rune::Spring::NONE),
        None => chev,
    }
}

/// Zen's head chevron: always shown at 70% ink, turned a quarter toward the
/// words while shut and straight down while open, on the same turn.
pub(super) fn chevron_zen(s: &State, fold: &str, open: bool, t: &Theme) -> El {
    let chev = el()
        .key(format!("{fold}-chev"))
        .size(14.0, 14.0)
        .rotate(if open { 0.0 } else { -std::f32::consts::FRAC_PI_2 })
        .rotate_motion(theme::FOLD_TURN)
        .opacity(0.7)
        .child(icon("g", icons::CHEVRON_DOWN, 14.0, t.muted));
    turned(s, fold, chev, -std::f32::consts::FRAC_PI_2, 0.0)
}

/// A fold's body: the wrapper stays mounted while shut at zero height, so opening grows from it and
/// closing comes back down to it, even inside a virtual row. A pressed head drives its height on the
/// web's own curves (`fold_give`): opening, the contents mount whole at full strength and the moving
/// edge uncovers them (`--spring`, running 5.5 % past and back); shutting, they stay mounted and ride
/// 10 px up while the edge falls, gives and lands, and leave once it has. A fold moved any other way
/// (find, a reveal, a restore) glides on the fold springs, its contents leaving on the quick exit.
/// The parent must clip. The wrapper always glides: inside a step row the row carries its own fold glide too
/// (both on the same spring, in parallel), or the row's stack would pace this wrapper — a plain child
/// of the row — at its streaming velocity cap and tall folds would crawl.
pub(crate) fn fold_body(s: &State, key: &str, open: bool, inset: Option<(f32, f32, f32)>, contents: impl FnOnce() -> El) -> El {
    fold_body_with(s, key, open, inset, false, None, contents)
}

/// [`fold_body`] for a disclosure that fills down (a thought, a notice): its moving edge is soft.
/// `line` is a thought's folded preview against its body's first line (`[dx, dy, glyph height]`, preview less
/// body): a pressed fold glides that line between the two (`Collapse.tsx`'s `from` and `anchor`).
pub(super) fn fold_body_filled(s: &State, key: &str, open: bool, inset: Option<(f32, f32, f32)>, line: Option<[f32; 3]>, contents: impl FnOnce() -> El) -> El {
    fold_body_with(s, key, open, inset, true, line, contents)
}

fn fold_body_with(s: &State, key: &str, open: bool, inset: Option<(f32, f32, f32)>, fill: bool, line: Option<[f32; 3]>, contents: impl FnOnce() -> El) -> El {
    let driven = crate::fold_give::height(s, key);
    let shown = open || crate::fold_give::shutting(s, key);
    // The line glide (motion.css's `is-from`): the body's first line starts on the preview's words in the head above
    // and glides into place (or back), so the clip opens upward by the line's travel and its height, and the soft edge
    // reaches up with it. A box pinned over the body reaches that far up and pads back down, so nothing moves in the
    // layout; the press goes through to the head while it overlaps (the web's `pointer-events: none`). A filling body
    // always has that box (in the flow when nothing glides), so its contents never change parent: a reparented column
    // is a new one to Rune, and the old would stay behind on its exit fade while the new one glides.
    let glide = line.zip(crate::fold_give::line_share(s, key)).filter(|_| shown && driven.is_some());
    let rise = glide.map_or(0.0, |([_, dy, glyph], _)| ((-dy).max(0.0) + glyph).ceil());
    let mut body = crate::fold_give::sized(col(), open, driven)
        .key(format!("{key}-body"))
        .w_full()
        .fold_glide(crate::fold_give::spring(s, open));
    let mut reach = fill.then(|| {
        let reach = col().key(format!("{key}-reach"));
        if rise > 0.0 {
            reach.pin(Some(0.0), Some(-rise), Some(0.0), Some(0.0)).pt(rise).clip_rounded(0.0)
        } else {
            reach.w_full()
        }
    });
    if rise > 0.0 {
        body = body.inert();
    } else {
        body = body.clip_rounded(12.0);
    }
    // A line furling back into its preview needs no fade: it is the one line still showing as the edge closes.
    let fills = fill && !(glide.is_some() && !open);
    if let (true, Some(h)) = (fills, driven) {
        if let Some(edge) = crate::fold_give::fill(s, key, h + rise) {
            match reach {
                Some(r) if rise > 0.0 => reach = Some(r.mask_fade_y(0.0, edge)),
                _ => body = body.mask_fade_y(0.0, edge),
            }
        }
    }
    if shown {
        // No fade and no rise as it mounts: the web's body mounts at its open style, and the moving edge
        // is what uncovers it. Only a fold shut some other way lets its contents go on the quick exit.
        let mut inner = col().key(crate::fold_give::unfurl_key(key)).w_full().gap(5.0);
        if let Some(([dx, dy, _], share)) = glide {
            // The gliding line is the 10px ride's place: a line on its way to or from the preview never rides. It has no
            // exit, so it goes as the body does (unmounted at 330 ms), in the frame the preview shows again in its place.
            inner = inner.offset(dx * share, dy * share).offset_motion(rune::Spring::NONE);
        } else {
            inner = inner
                .transition(Transition::offset(0.0, -10.0).combined(Transition::opacity()))
                .transition_motion(rune::Spring::NONE, theme::LEAVE)
                .transition_opacity_motion(rune::Spring::NONE, theme::LEAVE);
            if let Some(y) = crate::fold_give::ride(s, key) {
                inner = inner.offset(0.0, y).offset_motion(rune::Spring::NONE);
            }
        }
        if inset.is_none() {
            inner = inner.padding(10.0).pb(12.0);
        }
        let inner = crate::fold_give::measured(inner.child(contents()), key);
        body = match reach {
            Some(r) => body.child(r.child(inner)),
            None => body.child(inner),
        };
    } else if let Some((x, y, w)) = inset {
        body = body.child(el().w(w).h(y).pl(x));
    }
    body
}

/// The head's icon stack (`tool-kinds.ts`'s `iconStack` over the turn's own items): one bare glyph per kind the run used,
/// first use first, in the quiet `--cat-run` ink so the stack reads as a summary rather than a second row of leads; an MCP
/// server is a tinted monogram square, since its hue is what tells two servers apart; "+N" counts the rest. A demo scene
/// has no record behind its turns, so its drawn calls stand in.
fn kind_stack(s: &State, t: &Turn, p: &Process) -> El {
    use awui_view::tool_kinds::{icon_stack, monogram, server_hue, tool_kinds, ToolKindChip};
    let th = &s.theme;
    let chips = match s.source.iter().find(|web| web.id == t.id) {
        // The stack is this fold's own kinds; work after the answer has its own card and stack.
        Some(web) => tool_kinds(&web.process),
        None => p.kinds().into_iter().map(|kind| {
            let category = match kind {
                Kind::Read => "read", Kind::Search => "search", Kind::Web => "web", Kind::Edit => "edit", Kind::Write => "write",
                Kind::Command | Kind::Test => "command", Kind::Agent => "agent", Kind::Plan | Kind::Script | Kind::Mcp | Kind::Other => "other",
            };
            ToolKindChip { key: format!("{kind:?}"), category: category.into(), server: None, test: (kind == Kind::Test).then_some(true), plan: (kind == Kind::Plan).then_some(true), script: (kind == Kind::Script).then_some(true) }
        }).collect(),
    };
    let stack = icon_stack(&chips, 3);
    // It arrives by fading in: the label beside it glides to its new place at the same time, and a stack that
    // popped in at full strength showed through the label for the first frames of every fold.
    let mut out = row().key("kinds").gap(1.0).center_y().transition(Transition::opacity()).transition_motion(theme::ENTER, theme::LEAVE);
    for (i, chip) in stack.shown.iter().enumerate() {
        out = out.child(match &chip.server {
            Some(server) => {
                let hue = match server_hue(server) { 0 => th.accent, 1 => th.ok, 2 => th.warn, _ => th.thinking };
                el().key(format!("k{i}")).size(18.0, 18.0).radius(4.0).center().fill(hue.alpha(0.25))
                    .child(text(monogram(server)).font(rune::TextStyle::new(10.0, 600.0).lh(12.0)).color(th.text))
            }
            None => el().key(format!("k{i}")).size(18.0, 20.0).center().child(icon("g", script_chip_glyph(chip), 14.0, th.muted)),
        });
    }
    if stack.more > 0 {
        out = out.child(text(format!("+{}", stack.more)).key("more").font(rune::TextStyle::new(11.0, 500.0).lh(14.0)).color(th.muted).pl(3.0));
    }
    out
}

/// A chip's glyph, by the same rule as a row's lead: the flags first (a test run, a plan, a script), then the category.
pub(super) fn script_chip_glyph(chip: &awui_view::tool_kinds::ToolKindChip) -> Glyph {
    if chip.test == Some(true) { return icons::FLASK; }
    if chip.plan == Some(true) { return icons::PLAN; }
    if chip.script == Some(true) { return icons::BRACES; }
    match chip.category.as_str() {
        "read" => icons::FILE,
        "search" => icons::SEARCH,
        "fetch" | "web" => icons::GLOBE,
        "edit" => icons::EDIT,
        "write" => icons::FILE_PLUS,
        "command" => icons::TERMINAL,
        "agent" => icons::AGENTS,
        _ => icons::TOOL,
    }
}

/// The run's sign of life (`RaySpinner`, `.rays` in tool-card.css): eight rays that swell in a ring travelling round the circle
/// without turning, each on the working clock (`ray-fade` over `--dur-pulse`: lit, 0.4 at half, lit again, ease-in-out each
/// way) and each an eighth of it ahead of the one before. 14 px in the head's 16 px status slot, in the muted ink. Reduced
/// motion leaves every ray lit.
pub(super) fn working_rays(t: &Theme) -> El {
    let mut rays = el().key("rays").size(16.0, 16.0).center();
    let mut ring = el().size(14.0, 14.0);
    for (k, ray) in RAY_PATHS.iter().enumerate() {
        let shape = rune::Shape::new().view_box(16.0, 16.0).stroke_svg(ray, 1.5 * 14.0 / 16.0, rune::LineCap::Round, t.muted);
        // A negative delay of k/8 of the clock on the web: this ray stands k/8 further on.
        let fade = rune::Cycle { period: theme::PULSE_SECONDS as f32, phase: -(k as f32) / 8.0, stops: RAY_FADE, still: 1.0, fps: theme::INDICATOR_FPS };
        ring = ring.child(el().key(format!("ray-{k}")).absolute(0.0, 0.0).size(14.0, 14.0).shape(shape).looping(LoopSpec::cycle(fade)));
    }
    rays = rays.child(ring);
    rays
}

/// `RaySpinner`'s eight rays, clockwise from the top (`icons.tsx`).
const RAY_PATHS: [&str; 8] = ["M8 1.5v3", "M12.6 3.4l-2.1 2.1", "M14.5 8h-3", "M12.6 12.6l-2.1-2.1", "M8 14.5v-3", "M3.4 12.6l2.1-2.1", "M1.5 8h3", "M3.4 3.4l2.1 2.1"];

/// `ray-fade` sampled every 1/32 of the loop (CSS `ease-in-out` down to 0.4 and back); a straight line between stops is within
/// 0.0013 of the curve.
const RAY_FADE: &[(f32, f32)] = &[
    (0.0, 1.0), (0.03125, 0.9954), (0.0625, 0.9813), (0.09375, 0.9571), (0.125, 0.9225), (0.15625, 0.8779), (0.1875, 0.8243), (0.21875, 0.764),
    (0.25, 0.7), (0.28125, 0.636), (0.3125, 0.5757), (0.34375, 0.5221), (0.375, 0.4775), (0.40625, 0.4429), (0.4375, 0.4187), (0.46875, 0.4046),
    (0.5, 0.4), (0.53125, 0.4046), (0.5625, 0.4187), (0.59375, 0.4429), (0.625, 0.4775), (0.65625, 0.5221), (0.6875, 0.5757), (0.71875, 0.636),
    (0.75, 0.7), (0.78125, 0.764), (0.8125, 0.8243), (0.84375, 0.8779), (0.875, 0.9225), (0.90625, 0.9571), (0.9375, 0.9813), (0.96875, 0.9954),
    (1.0, 1.0),
];

/// A loading mark (`Spinner`, `.spinner` in tokens.css): a faint ring and a quarter arc that turns once every 0.8 s, linear.
/// It is progress, not the working clock, so it keeps turning as the web's does; reduced motion holds it still.
pub(crate) fn spinner(s: &State, key: &str, size: f32, color: rune::Color) -> El {
    let width = 2.0 * size / 16.0;
    let shape = rune::Shape::new()
        .view_box(16.0, 16.0)
        .stroke_svg("M2 8a6 6 0 1 0 12 0a6 6 0 1 0 -12 0", width, rune::LineCap::Round, color.alpha(0.25))
        .stroke_svg("M8 2a6 6 0 0 1 6 6", width, rune::LineCap::Round, color);
    let mark = el().key(key.to_string()).size(size, size).shape(shape);
    if s.reduced { mark } else { crate::indicator::indicator(mark, LoopSpec::rotation(0.8)) }
}

fn step_row(s: &State, t: &Turn, p: &Process, _i: usize, step: &Step, single: bool) -> El {
    // A row the run brought while the chat is on screen slides in (`arrivals`).
    crate::arrivals::arrive(s, crate::arrivals::step_id(step), step_body(s, t, p, step, single))
}

fn step_body(s: &State, t: &Turn, p: &Process, step: &Step, single: bool) -> El {
    match step {
        Step::Tool(call) => tool_row(s, t, p, call),
        Step::Thought { id, text: body, took, streaming } => thought_row(s, id, body, took.as_deref(), *streaming, !single),
        Step::Agents { id, title, runs, .. } => agents_block(s, id, title, runs),
        Step::Waiting { id, kind_word, subject, detail, .. } => waiting_row(s, id, kind_word, subject, detail),
        Step::Settled { id, kind_word, title, outcome, detail, .. } => settled_row(s, id, kind_word, title, outcome, detail),
        // A reply is drawn by the segmented card between its stretches; one reaching a single
        // fold (it cannot today) still reads as a reply, never as a thought.
        Step::Reply { id, text, streaming } => interim_reply(s, id, text, *streaming),
        Step::Text { id, text } => process_text(s, id, text),
        // A divider alone above the thread keeps the column's edge; in a card it takes the rows' gutter.
        Step::Notice(notice) if awui_view::fold::is_compaction_notice(notice) => super::notice::compaction_divider(s, notice, !is_preamble(t)),
        Step::Notice(notice) => notice_row(s, notice, !is_preamble(t)),
    }
}
