//! A folded chat as visible rows. `awui-view` owns the transcript semantics; this module only decides
//! which rows a turn takes. Every row starts with the band's three lead columns: focus stroke, mark, gap.
use std::collections::HashSet;
use awui_view::model::{Notice, Turn};
use crate::text::{Cell, bold, span, wrap};
use crate::theme::Role;
use crate::icons::Mark;
use crate::turn_cards::{Ctx, heading, process, prose, records, tally};

/// The face a whole row is painted with, apart from its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face { Prompt, /** The half row a prompt ends on. */ PromptFoot, /** From this column of the band. */ Code(u16), /** A line an edit added, from this column. */ Added(u16), Removed(u16) }

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Visible {
    pub cells: Vec<Cell>,
    /// The step this row belongs to and opens.
    pub process: Option<String>,
    /// The run whose first connector this row draws; the mark column folds it.
    pub run: Option<String>,
    pub turn_index: Option<usize>,
    pub image: Option<crate::images::Item>,
    pub face: Option<Face>,
    /// When a call that is still going started (0: unknown). Its clock is drawn per frame, never cached.
    pub live: Option<i64>,
    /// The selected turn's keys, each with the columns a click covers.
    pub actions: Vec<(u16, u16, char)>,
}

/// A sent prompt's left edge, the input's own.
const STROKE: &str = "┃";

/// The first row of the prompt at or above `at`.
pub fn prompt_above(lines: &[Visible], at: usize) -> Option<usize> {
    (0..lines.len().min(at + 1)).rev().find(|&row| lines[row].face == Some(Face::Prompt) && (row == 0 || lines[row - 1].face != Some(Face::Prompt)))
}

/// What a frame knows beyond the turns themselves.
pub struct Look<'a> {
    pub open: &'a HashSet<String>,
    pub width: usize,
    /// The turn being read and the keys that work on it: `('r', "retry")`.
    pub picked: Option<(usize, Vec<(char, &'static str)>)>,
    pub images: &'a crate::images::Store,
    pub links: bool,
    pub icons: crate::icons::Set,
    /// Whether thoughts are shown unless one was hidden by hand.
    pub thoughts: bool,
    /// The project's folder, which paths inside a script's calls are said against.
    pub workspace: &'a str,
    /// The server and the chat, which is where a rendered page lives.
    pub base: &'a str,
    pub chat: &'a str,
}

/// Every turn in order. Each row remembers the turn that owns it, so the map and a click stay exact.
pub fn rows(turns: &[Turn], source: &[awui_view::turns::Turn], look: &Look) -> Vec<Visible> {
    let mut out: Vec<Visible> = Vec::new();
    for (index, item) in turns.iter().enumerate() {
        if index > 0 { out.push(Visible::default()); }
        out.extend(turn_rows(index, item, source.get(index), look).into_iter().map(|row| Visible { turn_index: Some(index), ..row }));
    }
    out
}

/// One turn's rows before `rows` adds the separator and the turn index.
pub(crate) fn turn_rows(index: usize, item: &Turn, raw: Option<&awui_view::turns::Turn>, look: &Look) -> Vec<Visible> {
    let actions = look.picked.as_ref().filter(|(at, _)| *at == index).map(|(_, actions)| actions.as_slice());
    turn(item, raw, look, actions)
}

/// A turn made only of a prompt, tools and an answer has no explicit endedAt in
/// `turns.rs`. Its latest recorded clock is still its own measured end, not an estimate.
fn with_tool_clock(source: &awui_view::turns::Turn) -> awui_view::turns::Turn {
    let mut turn = source.clone();
    if turn.ended_at.is_none() {
        let end = turn.process.iter().chain(&turn.work_after).filter_map(|item| match item {
            awui_view::turns::ChatItem::Tool(item) => item.ended_at.or(item.at),
            awui_view::turns::ChatItem::Assistant(item) => item.ended_at.or(item.at),
            _ => None,
        }).chain(turn.answer.as_ref().and_then(|item| item.ended_at.or(item.at)))
            .fold(None, |latest: Option<f64>, at| Some(latest.map_or(at, |latest| latest.max(at))));
        turn.ended_at = end;
    }
    turn
}

fn turn(source: &Turn, raw: Option<&awui_view::turns::Turn>, look: &Look, actions: Option<&[(char, &'static str)]>) -> Vec<Visible> {
    let width = look.width;
    let mut rows: Vec<Visible> = Vec::new();
    // One blank between the prompt, the work, the answer and the summary; none inside them.
    let gap = |rows: &mut Vec<Visible>| if rows.last().is_some_and(|row| *row != Visible::default()) { rows.push(Visible::default()); };
    if !source.prompt.is_empty() {
        // The input's own card: a stroke, a row of air over the words and half a row under them.
        rows.push(Visible { face: Some(Face::Prompt), ..prose(Vec::new(), STROKE, Role::Accent) });
        for line in crate::markdown::rows(&source.prompt, width, Role::Text) { rows.push(Visible { face: Some(Face::Prompt), ..prose(line, STROKE, Role::Accent) }); }
        let id = raw.and_then(|turn| turn.prompt.as_ref()).map(|prompt| prompt.id.as_str()).unwrap_or_default();
        for (index, image) in raw.and_then(|turn| turn.prompt.as_ref()).and_then(|prompt| prompt.images.as_deref()).unwrap_or_default().iter().enumerate() {
            let reference = crate::images::Reference { id: image.id.clone(), mime_type: image.mime_type.clone() };
            picture(&mut rows, &look.images.item(reference, format!("prompt:{id}:{index}:{}", image.id), 0, width as u16, crate::images::MAX_COLS), look.images, Some(Face::Prompt));
        }
        rows.push(Visible { face: Some(Face::PromptFoot), ..prose(Vec::new(), "╹", Role::Accent) });
    }
    let items = raw.map(|turn| records(turn.process.iter().chain(&turn.work_after))).unwrap_or_default();
    let ctx = Ctx { open: look.open, width, items: &items, links: look.links, icons: look.icons, thoughts: look.thoughts, workspace: look.workspace };
    let work = |rows: &mut Vec<Visible>, run: &awui_view::model::Process| {
        let mut drawn = process(run, &ctx).into_iter().peekable();
        while let Some(row) = drawn.next() {
            // A call's pictures follow its last row.
            let call = row.process.clone().filter(|id| drawn.peek().is_none_or(|next| next.process.as_ref() != Some(id)));
            rows.push(row);
            let Some(item) = call.as_deref().and_then(|id| items.get(id)) else { continue };
            for (index, reference) in references(item).into_iter().enumerate() { picture(rows, &look.images.item(reference, format!("tool:{}:{index}", item.id), 2, width.saturating_sub(4) as u16, width.saturating_sub(4) as u16), look.images, None); }
        }
    };
    if let Some(run) = source.process.as_ref().filter(|run| !run.steps.is_empty()) { gap(&mut rows); work(&mut rows, run); }
    if let Some(plan) = &source.plan {
        gap(&mut rows);
        rows.push(Visible { cells: heading(&plan.title, "", width), ..Default::default() });
        let digits = plan.items.len().to_string().len();
        for (at, item) in plan.items.iter().enumerate() {
            for (line, cells) in crate::markdown::rows(item, width.saturating_sub(digits + 2).max(1), Role::Text).into_iter().enumerate() {
                let lead = if line == 0 { format!("{:>digits$}  ", at + 1) } else { " ".repeat(digits + 2) };
                rows.push(prose([vec![span(&lead, Role::Muted)], cells].concat(), " ", Role::Muted));
            }
        }
    }
    for page in &source.pages {
        gap(&mut rows);
        let reference = crate::images::Reference::page(look.chat, &page.id);
        let mut head = heading(&awui_view::rendered_page::page_title(&page.title), if look.images.waiting(&reference) { "drawing the page…" } else { "page" }, width);
        if look.links && let Some(title) = head.iter_mut().find(|cell| cell.bold) { title.link = Some(format!("{}{}", look.base.trim_end_matches('/'), reference.id)); }
        rows.push(Visible { cells: head, ..Default::default() });
        let item = look.images.item(reference, format!("page:{}", page.id), 0, width as u16, width as u16);
        for at in 0..item.height { rows.push(Visible { cells: vec![span(" ", Role::Muted)], image: (at == 0).then(|| item.clone()), ..Default::default() }); }
    }
    if !source.answer.is_empty() {
        gap(&mut rows);
        rows.extend(crate::markdown::linked_rows(&source.answer, width, Role::Text, look.links).into_iter().enumerate().map(|(at, line)| prose(line, if at == 0 { look.icons.mark(Mark::Answer) } else { " " }, Role::Accent)));
    }
    if let Some(run) = source.work_after.as_ref().filter(|run| !run.steps.is_empty()) { gap(&mut rows); work(&mut rows, run); }
    let notices = source.errors.iter().chain(&source.after).filter(|notice| notice.fallback.is_none()).collect::<Vec<_>>();
    if !notices.is_empty() { gap(&mut rows); }
    for notice in &notices { rows.extend(told(notice, width, look.icons)); }
    if let Some(error) = source.answer_error.as_deref().filter(|error| notices.is_empty() && !error.is_empty()) {
        gap(&mut rows);
        rows.extend(wrap(&[span(error, Role::Danger)], width).into_iter().enumerate().map(|(at, line)| prose(line, if at == 0 { look.icons.mark(Mark::Failed) } else { " " }, Role::Danger)));
    }
    if let Some(actions) = actions { gap(&mut rows); rows.push(action_row(actions)); }
    else if !source.running {
        let cells = summary(source, raw, &ctx);
        if !cells.is_empty() { gap(&mut rows); rows.push(prose(crate::sheet::split(cells, "", Role::Muted, width), "Σ", Role::Muted)); }
    }
    if look.open.contains(&format!("files:{}", source.id)) { rows.extend(crate::turn_changes::rows(source, width).into_iter().map(|line| prose(line, " ", Role::Muted))); }
    rows
}

fn told(notice: &Notice, width: usize, icons: crate::icons::Set) -> Vec<Visible> {
    let (mark, role) = match notice.level.as_str() { "error" => (Mark::Failed, Role::Danger), "warning" => (Mark::Failed, Role::Warn), _ => (Mark::Notice, Role::Muted) };
    wrap(&[span(&notice.text, role)], width).into_iter().enumerate().map(|(at, line)| prose(line, if at == 0 { icons.mark(mark) } else { " " }, role)).collect()
}

/// `3 calls · 12s · 1 file +2 −1`: what the turn measured, once.
fn summary(source: &Turn, raw: Option<&awui_view::turns::Turn>, ctx: &Ctx) -> Vec<Cell> {
    let calls = source.process.iter().chain(&source.work_after).map(|run| tally(run, ctx.items).calls).sum::<usize>();
    let took = raw.and_then(|raw| awui_view::turn_time::timing_label(&awui_view::turn_time::turn_timing(&with_tool_clock(raw), None))).and_then(|label| label.split(" · ").next().map(str::to_owned));
    let mut parts = Vec::new();
    if calls > 0 { parts.push(vec![span(&format!("{calls} {}", if calls == 1 { "call" } else { "calls" }), Role::Muted)]); }
    if let Some(took) = took { parts.push(vec![span(&took, Role::Muted)]); }
    if !source.files.is_empty() { parts.push(crate::turn_changes::total(&source.files)); }
    parts.join(&span(" · ", Role::Muted))
}

/// The selected turn's keys in place of its summary, each one a click too.
fn action_row(actions: &[(char, &'static str)]) -> Visible {
    let mut row = Visible { cells: vec![span("   ", Role::Muted)], ..Default::default() };
    let mut x = 3;
    for (key, words) in actions.iter().copied().chain([('\n', "more")]) {
        let shown = if key == '\n' { "Enter".to_owned() } else { key.to_string() };
        let wide = (shown.len() + 1 + words.len()) as u16;
        row.actions.push((x, wide, key));
        row.cells.extend([bold(&shown, Role::Accent), span(&format!(" {words}   "), Role::Muted)]);
        x += wide + 3;
    }
    row
}

/// A picture keeps its cells; where the terminal cannot draw one, its size and kind say what is there.
fn picture(rows: &mut Vec<Visible>, item: &crate::images::Item, store: &crate::images::Store, face: Option<Face>) {
    let mark = if face == Some(Face::Prompt) { STROKE } else { " " };
    for at in 0..item.height { rows.push(Visible { cells: vec![span(" ", Role::Muted), span(mark, Role::Accent)], image: (at == 0).then(|| item.clone()), face, ..Default::default() }); }
    rows.push(Visible { face, ..prose([vec![span(&" ".repeat(item.x as usize), Role::Muted)], store.placeholder(item)].concat(), mark, Role::Accent) });
}

fn references(tool: &awui_view::turns::ToolItem) -> Vec<crate::images::Reference> {
    tool.extra.get("images").and_then(serde_json::Value::as_array).into_iter().flatten().filter_map(|image| {
        let mime = image.get("mimeType")?.as_str()?;
        matches!(mime, "image/png" | "image/jpeg" | "image/gif" | "image/webp").then_some(())?;
        Some(crate::images::Reference { id: image.get("id")?.as_str()?.into(), mime_type: mime.into() })
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use awui_view::fold::fold;
    use serde_json::Value;

    fn text(rows: &[Visible]) -> Vec<String> { rows.iter().map(|row| row.cells.iter().map(|cell| cell.text.as_str()).collect::<String>().trim_end().to_owned()).collect() }
    fn drawn(value: &Value, open: &HashSet<String>, width: usize, picked: Option<(usize, Vec<(char, &'static str)>)>) -> Vec<Visible> {
        let folded = fold(value);
        rows(&folded.turns, &folded.source, &Look { open, width, picked, images: &crate::images::Store::offline(), links: false, icons: crate::icons::Set::Unicode, thoughts: true, workspace: "", base: "http://server", chat: "c" })
    }

    #[test]
    fn a_recorded_turn_reads_prompt_work_answer_and_summary() {
        let value: Value = serde_json::from_str(include_str!("../../../tests/fixtures/chats/showcase.json")).unwrap();
        let rows = drawn(&value, &HashSet::new(), 99, None);
        let lines = text(&rows);
        assert_eq!(lines[..4], [" ┃", " ┃ showcase", " ╹", ""], "{lines:#?}");
        assert_eq!(rows[..3].iter().map(|row| row.face).collect::<Vec<_>>(), [Some(Face::Prompt), Some(Face::Prompt), Some(Face::PromptFoot)]);
        assert!(lines.iter().any(|line| line.contains("Edit src/server.ts · +3 −2")), "{lines:#?}");
        assert!(lines.iter().any(|line| line.starts_with(" ● Echo: showcase")), "{lines:#?}");
        assert!(lines.last().is_some_and(|line| line.contains("8 calls · ") && line.contains("2 files +")), "{lines:#?}");
        assert!(lines.windows(2).all(|pair| !(pair[0].is_empty() && pair[1].is_empty())), "one blank at a time: {lines:#?}");
        assert!(lines.iter().all(|line| crate::text::width(line) <= 102), "{lines:#?}");
        let id = fold(&value).turns[0].id.clone();
        assert!(text(&drawn(&value, &HashSet::from([format!("files:{id}")]), 99, None)).len() == lines.len() + 2, "f lists the two files");
    }

    #[test]
    fn the_answers_mark_never_clips_a_wide_document_and_code_has_one_face() {
        let value = serde_json::json!({"status":"idle", "items":[
            {"kind":"user","id":"u","text":"explain\nin two lines","at":1000},
            {"kind":"assistant","id":"a","text":"# Heading\n\n[docs](https://example.test)\n\n```rust\nlet x = 1;\n\nlet y = 2;\n```\n","streaming":false,"thinking":"","at":3000,"endedAt":6400}
        ]});
        let rows = drawn(&value, &HashSet::new(), 32, None);
        let lines = text(&rows);
        assert_eq!(lines[..4], [" ┃", " ┃ explain", " ┃ in two lines", " ╹"]);
        assert!(rows[..3].iter().all(|row| row.face == Some(Face::Prompt)), "the prompt's face covers every line");
        assert!(lines.contains(&" ● Heading".into()), "{lines:#?}");
        let code = rows.iter().map(|row| row.face == Some(Face::Code(3))).collect::<Vec<_>>();
        assert_eq!(code.iter().filter(|face| **face).count(), 4, "label, two lines and the blank between them: {lines:#?}");
        assert!(lines.iter().all(|line| crate::text::width(line) <= 35), "{lines:#?}");
        assert_eq!(lines.last().map(String::as_str), Some(" Σ 5.4s"), "the turn's own measured time");
    }

    #[test]
    fn the_selected_turn_offers_only_its_own_keys() {
        let value = serde_json::json!({"status":"idle", "items":[{"kind":"user","id":"u","text":"go","at":1}, {"kind":"assistant","id":"a","text":"done","streaming":false,"thinking":"","at":2,"endedAt":3000}]});
        let rows = drawn(&value, &HashSet::new(), 80, Some((0, vec![('y', "copy"), ('r', "retry")])));
        let row = rows.last().unwrap();
        assert_eq!(text(&rows).last().map(String::as_str), Some("   y copy   r retry   Enter more"));
        assert_eq!(row.actions, vec![(3, 6, 'y'), (12, 7, 'r'), (22, 10, '\n')]);
    }
}
