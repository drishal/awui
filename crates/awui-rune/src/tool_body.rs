//! A tool row's opened body (`ToolBody.tsx`, `ScriptBody.tsx`, `JsonTree.tsx`).
//!
//! The ordinary drawn call carries bounded text only. For a live record the typed `ToolItem` supplies
//! its original arguments and output once, as the web body reads them: a command's full line, remaining
//! argument rows, and its error are each shown once. A structured script is source, calls and returned values.
//! Only a run of over 40 lines starts behind a "Show full output" sheet; the sheet still reads the same record.

use awui_view::json_tree::{JsonKind, flatten_json, parse_json_container};
use awui_view::turns::ToolItem;
use rune::{Color, El, col, el, row, text};
use serde_json::Value;

use crate::model::{Kind, Status, ToolCall};
use crate::ui::{icon, icons};
use crate::theme;
use crate::State;

/// All the information the structured views need from a call, rather than looking the item up per row.
pub fn call_item<'a>(s: &'a State, turn: &crate::model::Turn, call: &ToolCall) -> Option<&'a ToolItem> {
    let web = s.source.iter().find(|web| web.id == turn.id)?;
    web.process.iter().chain(web.work_after.iter()).find_map(|item| match item {
        awui_view::turns::ChatItem::Tool(tool) if tool.id == call.id => Some(tool),
        _ => None,
    })
}

pub(crate) fn args(item: &ToolItem) -> serde_json::Map<String, Value> { awui_view::output_facts::tool_args(&item.args) }

/// Wrap an expanded call body in its skin's single seamless tile (`tool-card.css`):
/// - Cards: flat edge-to-edge inside `tool_row`'s already-tinted `--code-bg` tile.
/// - Lines: 32 px under the sentence, 8 px rounded `--code-bg` tile.
/// - Zen: 24 px into the line (38 px from the column edge), 8 px rounded `--code-bg` tile with a 1 px hairline outline.
pub(crate) fn wrap_tile(s: &State, failed: bool, content: El) -> El {
    let th = &s.theme;
    let mut card = content;
    if failed {
        card = card.border_sides([0.0, 0.0, 0.0, 2.0], th.danger.alpha(0.55));
    }
    match crate::appearance_ui::tool_style(s) {
        awui_client::ToolStyle::Zen => col()
            .key("body")
            .w_full()
            .pl(24.0)
            .pt(2.0)
            .pb(8.0)
            .child(col().key("tool-card").w_full().radius(8.0).clip_rounded(8.0).fill(th.code_bg()).outline(1.0, -1.0, th.hairline()).child(card)),
        awui_client::ToolStyle::Lines => col()
            .key("body")
            .w_full()
            .pl(32.0)
            .pt(2.0)
            .pb(6.0)
            .child(col().key("tool-card").w_full().radius(8.0).clip_rounded(8.0).fill(th.code_bg()).child(card)),
        _ => col().key("body").w_full().child(card),
    }
}

/// Web `.io-section`: sticky left label column (11 px sans `--muted-text`, 14 px gap) beside the section content.
pub(crate) fn io_section(s: &State, label: &str, content: El) -> El {
    let th = &s.theme;
    let label_font = rune::TextStyle::new(11.0, 400.0).lh(16.5);
    if label.is_empty() {
        return col().key("io-section").w_full().px(12.0).py(10.0).child(content);
    }
    row()
        .key(format!("io-{}", label.to_ascii_lowercase()))
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(14.0)
        .items_start()
        .child(text(label.to_string()).font(label_font).color(th.muted).w(52.0))
        .child(col().grow(1.0).min_w(0.0).child(content))
}

fn diff_note(s: &State, output: &str, failed: bool) -> El {
    let th = &s.theme;
    let ink = if failed { th.danger } else { th.muted };
    row()
        .key("tool-card-note")
        .w_full()
        .px(12.0)
        .py(7.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], th.hairline())
        .child(text(output.to_string()).font(rune::TextStyle::new(12.0, 400.0).lh(18.0)).color(ink).wrap().grow(1.0).min_w(0.0))
}

/// An opened call's body inset under its sentence, per skin: cards under the
/// 34 px sentence column, lines under theirs at 32 px, zen hanging 24 px into
/// its line (38 px from the column edge, under the sentence's start).
#[allow(dead_code)]
pub(crate) fn body_pl(s: &State) -> f32 {
    match crate::appearance_ui::tool_style(s) {
        awui_client::ToolStyle::Zen => 24.0,
        awui_client::ToolStyle::Lines => 32.0,
        _ => 34.0,
    }
}

fn string_arg(args: &serde_json::Map<String, Value>, names: &[&str]) -> Option<String> {
    names.iter().find_map(|name| args.get(*name).and_then(Value::as_str).filter(|value| !value.trim().is_empty()).map(str::to_string))
}

fn displayed(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        _ => serde_json::to_string_pretty(value).unwrap_or_default(),
    }
}

/// What was not used as the command itself stays named in rows (the web's `extra`).
fn argument_rows(args: &serde_json::Map<String, Value>, skip: &[&str]) -> Vec<(String, String)> {
    args.iter().filter(|(key, value)| !skip.contains(&key.as_str()) && !value.is_null() && value.as_str() != Some("")).map(|(key, value)| (key.clone(), displayed(value))).collect()
}

fn text_rows(s: &State, rows: Vec<(String, String)>) -> El {
    let t = &s.theme;
    let mono = rune::TextStyle::new(12.0, 400.0).lh(18.0).mono();
    let mut out = col().key("arguments").w_full().gap(4.0);
    for (i, (key, value)) in rows.into_iter().enumerate() {
        let block = value.contains('\n') || value.len() > 120;
        if block {
            out = out.child(
                col().key(format!("arg-{i}")).w_full().gap(3.0)
                    .child(text(key).font(mono.clone()).color(t.muted).wrap())
                    .child(col().w_full().radius(8.0).fill(t.surface_2.alpha(0.55)).px(9.0).py(6.0)
                        .child(text(value).key("value").font(mono.clone()).color(t.text_2).wrap())),
            );
        } else {
            out = out.child(
                row().key(format!("arg-{i}")).w_full().gap(12.0).items_start()
                    .child(text(key).font(mono.clone()).color(t.muted))
                    .child(text(value).key("value").font(mono.clone()).color(t.text_2).wrap().grow(1.0).min_w(0.0)),
            );
        }
    }
    out
}

/// The expanded process row, in the call body's original left inset and rounded face. A call whose
/// result carried pictures draws them first, the same numbered thumbnails a prompt's images get
/// and opening the same viewer (`tool-images` in the web's ToolRow).
pub fn body(s: &State, t: &crate::model::Turn, c: &ToolCall) -> El {
    if c.kind == Kind::Script {
        if let Some(item) = call_item(s, t, c) {
            return crate::script_ui::script_body(s, c, item);
        }
    }
    let thumbs = call_item(s, t, c).and_then(|item| {
        let images = crate::image_store::tool_images(item);
        // `.tool-images` sits inset inside the tile (8 px down, 12 px in).
        crate::image_store::thumbs(s, &format!("call-{}", item.id), &images, crate::ui::chat_col(s), crate::image_store::Place::Tool)
            .map(|strip| col().key("tool-images").w_full().px(12.0).pt(8.0).child(strip))
    });
    let inner = body_inner(s, t, c);
    let content = match thumbs {
        Some(thumbs) => col().key("body-with-images").w_full().gap(8.0).child(thumbs).child(inner),
        None => inner,
    };
    wrap_tile(s, c.status == Status::Failed, content)
}

fn body_inner(s: &State, t: &crate::model::Turn, c: &ToolCall) -> El {
    let Some(item) = call_item(s, t, c) else {
        // No typed record (a fixture): the model's own fact carries a failed test run.
        let highlight = matches!(c.kind, Kind::Command | Kind::Test) && (c.status == Status::Failed || c.fact.contains("failed"));
        return crate::chat_ui::output_block_styled(s, c, &c.output, highlight);
    };
    // A published page stands above the answer (`render_ui::pages`), as on the web; its row holds what made it. The
    // document itself is long, so it folds like a script's source.
    if item.html_render.is_some() {
        if item.extra.contains_key("script") { return crate::script_ui::script_body(s, c, item); }
        let parsed = args(item);
        let mut out = col().key("render-body").w_full();
        if let Some(html) = parsed.get("html").and_then(Value::as_str) {
            if parsed.keys().any(|key| key != "html") {
                out = out.child(io_section(s, "Input", text_rows(s, argument_rows(&parsed, &["html"]))).key("arguments")).child(crate::ui::hairline(&s.theme));
            }
            out = out.child(crate::script_ui::source_section(s, item, html, "html", "Page"));
        } else if !item.args.trim().is_empty() {
            out = out.child(generic_input(s, item));
        }
        if c.status == Status::Failed && !c.error.is_empty() { out = out.child(col().px(12.0).child(error_block(s, &c.error))); }
        return out.child(crate::ui::hairline(&s.theme)).child(output_section(s, item, "Output"));
    }
    // A call that watched background jobs shows them flat here and nothing else
    // (`Conversation.tsx`'s `watchedJobs`): the full progress lives with the composer.
    let jobs = awui_view::jobs::jobs_of_item(item);
    if !jobs.is_empty() {
        return col().key("jobs-body").w_full().px(12.0).py(8.0).child(crate::job_ui::flat_jobs(s, &jobs));
    }
    if c.kind == Kind::Command || c.kind == Kind::Test {
        if let Some(command) = command_of(item) {
            return command_body(s, c, item, &command);
        }
    }
    // The typed record's own lines carry gap rows and one gutter; the folded
    // rows are the fallback when a call has no typed diff (`DiffView`).
    let typed_diff = awui_view::diff_words::diff_lines_of(item);
    if typed_diff.is_some() || !c.diff.is_empty() {
        let diff_el = match &typed_diff {
            Some(lines) => crate::diff_ui::tool_diff(s, item, lines),
            None => crate::chat_ui::diff(&s.theme, &c.diff),
        };
        let mut out = col().key("diff-body").w_full().child(diff_el);
        let failed = c.status == Status::Failed;
        let echoes = !failed && item.diff.as_ref().is_some_and(|diff| awui_view::tool_row::echoes_diff(Some(&item.output), diff.added, diff.removed));
        if failed && !c.error.is_empty() {
            // A failed call's reason is in this body once, after its diff as the web's failure notes read.
            out = out.child(diff_note(s, &c.error, true));
        } else if !echoes && !item.output.is_empty() && item.status != "running" {
            if failed || item.output.len() < 400 {
                out = out.child(diff_note(s, &item.output, failed));
            } else {
                out = out.child(crate::ui::hairline(&s.theme)).child(output_section(s, item, "Output"));
            }
        }
        if !item.args.trim().is_empty() && !matches!(item.category.as_str(), "read" | "edit" | "write") {
            out = out.child(crate::ui::hairline(&s.theme)).child(generic_input(s, item));
        }
        return out;
    }
    // A read names its file over its text; a search's sentence already named its pattern;
    // a fetch or web search names its address over its result (each `ToolBody.tsx` branch).
    if item.category == "read" {
        if let Some(path) = item.paths.first() {
            return read_body(s, item, path);
        }
    }
    if item.category == "search" && string_arg(&args(item), &["pattern", "query", "glob", "regex", "q"]).is_some() {
        return section_body(s, item, None);
    }
    if item.category == "web" {
        let item_args = args(item);
        let url = string_arg(&item_args, &["url", "uri", "href"]);
        let query = if url.is_none() { string_arg(&item_args, &["query", "q", "search"]) } else { None };
        if url.is_some() || query.is_some() {
            return web_body(s, item, url, query);
        }
    }
    // A todo call's checklist in its own body (`TodoList`): the server's family
    // word first, the name's spelling only when the record carries none.
    let is_todo = match item.extra.get("toolKind").and_then(Value::as_str) {
        Some(kind) => kind == "todo",
        None => item.name.to_lowercase().contains("todo"),
    };
    if is_todo {
        if let Some(entries) = awui_view::todo_entries::todo_entries(Some(&args(item))) {
            return todo_body(s, c, item, &entries);
        }
    }
    let mut out = col().key("generic-body").w_full();
    if !item.args.trim().is_empty() {
        out = out.child(generic_input(s, item)).child(crate::ui::hairline(&s.theme));
    }
    if c.status == Status::Failed && !c.error.is_empty() {
        out = out.child(col().px(12.0).py(6.0).child(error_block(s, &c.error)));
    }
    out = out.child(output_section(s, item, "Output"));
    out
}

/// The web omits a short acknowledgement echoing a successful edit, but keeps a long real tool result.
#[allow(dead_code)]
fn should_show_diff_output(item: &ToolItem) -> bool {
    if item.status == "error" { return true; }
    let Some(diff) = item.diff.as_ref() else { return true };
    let output = awui_view::strings::trim_js(&item.output).replace("\r\n", "\n").replace('\r', "\n");
    let change = format!("+{} −{}", js_number(diff.added), js_number(diff.removed));
    !(output.len() < 400 && output.contains(&change))
}

#[allow(dead_code)]
fn js_number(value: f64) -> String { awui_view::words::js_number_to_string(value) }

fn generic_input(s: &State, item: &ToolItem) -> El {
    let t = &s.theme;
    let parsed = serde_json::from_str::<Value>(&item.args).ok();
    let object = parsed.as_ref().and_then(Value::as_object);
    if item.args.trim().is_empty() { return el().key("no-input"); }
    if object.is_some_and(|object| object.values().any(|value| matches!(value, Value::Object(_) | Value::Array(_)))) {
        let Some(value) = parsed else { return el() };
        return io_section(s, "Input", json_tree(s, format!("args-{}", item.id), &value, &item.args, "Input as JSON")).key("arguments");
    }
    let Some(object) = object else {
        return io_section(s, "Input", text(item.args.clone()).font(rune::TextStyle::new(12.0, 400.0).lh(18.0).mono()).color(t.text_2).wrap()).key("arguments");
    };
    io_section(s, "Input", text_rows(s, argument_rows(object, &[]))).key("arguments")
}

fn command_of(item: &ToolItem) -> Option<String> {
    string_arg(&args(item), &["command", "cmd", "script", "code", "input"])
}

/// Whether a call's opened body carries its own stopwatch, so its row leaves the time to it.
pub(crate) fn keeps_clock(c: &ToolCall, item: &ToolItem) -> bool {
    matches!(c.kind, Kind::Command | Kind::Test) && item.html_render.is_none() && awui_view::jobs::jobs_of_item(item).is_empty() && command_of(item).is_some()
}

/// How long a command has been going, as a chip beside its timeout: a clock and digits that roll each second, in the
/// accent while it runs, then quiet with the time it took. A quick command that has settled says nothing.
fn stopwatch(s: &State, item: &ToolItem) -> Option<El> {
    let th = &s.theme;
    let running = item.status == "running";
    let now = s.wall_now();
    let time = if running { awui_view::words::format_duration((now - item.at?).max(0.0)) } else { awui_view::tool_row::call_duration(item, now)? };
    let ink = if running { th.accent } else { th.muted };
    Some(row().key("stopwatch").shrink_by(0.0).radius(8.0).fill(if running { th.accent.alpha(0.08) } else { th.surface_2 }).px(7.0).py(2.0).gap(4.0).center_y()
        .label(if running { format!("Running for {time}") } else { format!("Took {time}") })
        .child(icon("stopwatch-glyph", icons::CLOCK, 11.0, ink))
        .child(crate::island_ui::rolling("stopwatch-time", &time, theme::mono_small(), ink)))
}

fn command_body(s: &State, c: &ToolCall, item: &ToolItem, command: &str) -> El {
    let th = &s.theme;
    let item_args = args(item);
    let extras: serde_json::Map<String, Value> = item_args.iter().filter(|(key, _)| !["command", "cmd", "script", "code", "description"].contains(&key.as_str())).map(|(key, value)| (key.clone(), value.clone())).collect();
    let chips = awui_view::tool_body_words::arg_chips(&extras, &[]);
    let meta = (!chips.is_empty()).then(|| arg_chips_row(s, &chips));
    let clock = stopwatch(s, item);
    let has_meta = meta.is_some() || clock.is_some();
    let mut meta = has_meta.then(|| row().key("command-meta").shrink_by(0.0).gap(6.0).center_y().children(clock).children(meta));
    let description = string_arg(&item_args, &["description"]);
    // A failed test run's FAIL and × lines take the danger ink, as the web's Output colours them.
    let highlight = item.category == "command" && awui_view::output_facts::tool_facts(item).failed == Some(true);
    let cmd_font = rune::TextStyle::new(12.0, 400.0).lh(18.0).mono();
    let mut out = col().key("command-body").w_full();
    // The description is the head's prose with the chips beside it; neither belongs in the terminal.
    // Without a description the chips float at the terminal's top right (the web's `.term-meta`).
    if let Some(description) = description.as_deref() {
        let mut head = row().key("command-head").w_full().px(12.0).py(7.0).gap(8.0).items_start()
            .fill(th.surface_2.alpha(0.4))
            .border_sides([0.0, 0.0, 1.0, 0.0], th.hairline())
            // As tall as the description's first line, so the mark centres on its words.
            .child(el().size(13.0, 19.5).center().child(icon("command-icon", icons::TERMINAL, 13.0, th.muted)))
            .child(text(description.to_string()).key("command-description").font(theme::small()).color(th.text_2).wrap().grow(1.0).min_w(0.0));
        head = head.children(meta.take());
        out = out.child(head);
    }
    let mut terminal = col().key("command").w_full().px(12.0).py(9.0).gap(6.0);
    if let Some(meta) = meta {
        terminal = terminal.child(row().key("term-meta").w_full().justify_end().child(meta));
    }
    let mut command_row = row().key("command-row").w_full().items_start().gap(8.0)
        .child(text("$").key("term-prompt").font(rune::TextStyle::new(12.0, 600.0).lh(18.0).mono()).color(th.ok))
        .child(text(command.to_string()).key("command-line").font(cmd_font).color(th.text).wrap().grow(1.0).min_w(0.0));
    if item.output.is_empty() {
        terminal = terminal.child(command_row);
    } else {
        let (wrap, tail) = crate::chat_ui::output_wrap(th, &item.output, highlight);
        // Copy and the full-output sheet pin into the terminal's top-right corner, level with
        // the command's first line (below the chips row when there is one), reserving no band;
        // the command line ends clear of them.
        let actions_w = if tail { 68.0 } else { 32.0 };
        command_row = command_row.pr(actions_w + 8.0);
        let chips_h = if description.is_none() && has_meta { 20.5 + 6.0 } else { 0.0 };
        terminal = terminal.child(command_row).child(wrap)
            .child(crate::chat_ui::output_actions(s, c, &item.output, tail).pin(None, Some(9.0 + chips_h), Some(12.0), None));
    }
    if c.status == Status::Running {
        terminal = terminal.child(row().key("term-cursor-row").child(crate::chat_ui::term_cursor(s)));
    }
    if c.status == Status::Failed && !c.error.is_empty() {
        terminal = terminal.child(error_block(s, &c.error));
    }
    if item.truncated {
        terminal = terminal.child(text("Output truncated").font(rune::TextStyle::new(11.0, 400.0).lh(16.5)).color(th.muted));
    }
    out.child(terminal)
}

/// A command's remaining arguments as quiet chips (`ArgChips`): a hover title carries the full value.
fn arg_chips_row(s: &State, chips: &[awui_view::tool_body_words::ArgChip]) -> El {
    let th = &s.theme;
    let mut row_ = row().key("arg-chips").gap(6.0).center_y();
    for chip in chips {
        row_ = row_.child(el().key(format!("chip-{}", chip.label)).radius(8.0).fill(th.surface_2).px(7.0).py(2.0).help(chip.title.clone())
            .child(text(chip.label.clone()).font(theme::mono_small()).color(th.muted).truncate()));
    }
    row_
}

/// A body whose only extra over its output is an optional head row (a search keeps just the output:
/// its sentence already named the pattern and the place).
fn section_body(s: &State, item: &ToolItem, head: Option<El>) -> El {
    let mut out = col().key("section-body").w_full();
    if let Some(head) = head {
        out = out.child(head);
    }
    out.child(output_section(s, item, ""))
}

/// A project file's name as a link (`FileLink`): pressing it opens the viewer, resting on it previews the file, and a
/// path the viewer cannot open stays plain text. `anchor` is the link's own key, unique on the page.
pub(crate) fn file_link(s: &State, anchor: String, rel: String, range: Option<&str>) -> El {
    let ink = s.theme.text_2;
    let font = rune::TextStyle::new(12.0, 400.0).lh(18.0).mono();
    if !awui_view::tool_body_words::file_linkable(&rel) {
        return text(rel).key("file-plain").font(font).color(ink).truncate().min_w(0.0);
    }
    let label = format!("Open {rel}{}", range.map_or_else(String::new, |range| format!(", {range}")));
    let open_path = rel.clone();
    let hover_path = rel.clone();
    let hover_anchor = anchor.clone();
    let press_anchor = anchor.clone();
    text(rel).key(anchor).role("button").label(label).focusable(true).font(font).color(ink).truncate().min_w(0.0).hover(s.theme.hover())
        .on_hover_change(move |st: &mut State, inside: bool, _tx: &mut rune::Tx| crate::file_preview_ui::hover(st, &hover_anchor, &hover_path, inside))
        .on_press(move |st: &mut State| { crate::file_preview_ui::hide(st, &press_anchor); st.read_file(&open_path); })
}

/// A read: the file's link and its line range over the file's text. The link opens the project
/// file in the viewer (the web's `FileLink`); a path outside the project stays plain text.
fn read_body(s: &State, item: &ToolItem, raw_path: &str) -> El {
    let th = &s.theme;
    let rel = awui_view::words::relative_path(raw_path, &s.workspace_path).into_owned();
    let range = awui_view::tool_body_words::line_range(&args(item));
    let mut head = row().key("read-head").w_full().px(12.0).pt(7.0).gap(8.0).center_y();
    // One anchor key per item, so resting this read's link never shows another read's card.
    head = head.child(file_link(s, format!("file-link-{}", item.id), rel, range.as_deref()).grow(1.0));
    if let Some(range) = range {
        head = head.child(text(range).key("read-range").font(rune::TextStyle::new(11.0, 400.0).lh(16.5)).color(th.muted));
    }
    section_body(s, item, Some(head))
}

/// A fetch or web search: its address as a link (only an http(s) address opens) or its query
/// as plain prose, over its result.
fn web_body(s: &State, item: &ToolItem, url: Option<String>, query: Option<String>) -> El {
    let th = &s.theme;
    let is_url = url.as_deref().is_some_and(|url| url.starts_with("http://") || url.starts_with("https://"));
    let title = url.clone().or(query);
    let glyph = if url.is_some() { icons::GLOBE } else { icons::SEARCH };
    let mut head = row().key("web-head").w_full().px(12.0).py(7.0).gap(8.0).items_start()
        .fill(th.surface_2.alpha(0.4))
        .border_sides([0.0, 0.0, 1.0, 0.0], th.hairline())
        .child(icon("web-icon", glyph, 13.0, th.muted));
    match title {
        Some(title) if is_url => {
            let open_url = title.clone();
            head = head.child(text(title).key("web-link").role("button").label(format!("Open {open_url}")).focusable(true).font(rune::TextStyle::new(12.0, 400.0).lh(18.0).mono()).color(th.link).truncate().grow(1.0).min_w(0.0).hover(th.hover())
                .on_press(move |st: &mut State, tx: &mut rune::Tx| {
                    if let Err(error) = tx.open_url(&open_url) {
                        st.toasts.push("open-url", &format!("Could not open the page: {error}"), crate::toasts::Kind::Danger, st.now);
                    }
                }));
        }
        Some(title) => {
            head = head.child(text(title).key("web-title").font(theme::small()).color(th.text_2).wrap().grow(1.0).min_w(0.0));
        }
        None => {}
    }
    section_body(s, item, Some(head))
}

/// A todo call's checklist (`TodoList`, `.todo-card`): a phase header where the
/// phase changes, one status icon per entry, done and cancelled rows muted.
/// (Rune text has no strikethrough, so the muted ink carries those two.)
fn todo_body(s: &State, c: &ToolCall, item: &ToolItem, entries: &[awui_view::todo_entries::TodoEntry]) -> El {
    let t = &s.theme;
    let mut card = col().key("todo-card").w_full().px(12.0).py(8.0).gap(2.0);
    let mut prev_phase: Option<&str> = None;
    let mut drawn = false;
    for (i, entry) in entries.iter().enumerate() {
        if let Some(phase) = entry.phase.as_deref() {
            if !phase.is_empty() && Some(phase) != prev_phase {
                card = card.child(text(phase.to_uppercase()).key(format!("todo-phase-{i}")).font(theme::label()).color(t.muted).mt(if drawn { 4.0 } else { 0.0 }));
            }
            prev_phase = Some(phase);
        }
        let (glyph, icon_ink, ink, font) = match entry.status.as_str() {
            "done" => (icons::CHECK, t.ok, t.muted, theme::small()),
            "active" => (icons::DOT, t.accent, t.text, rune::TextStyle::new(13.0, 500.0).lh(19.5)),
            "cancelled" => (icons::X, t.muted, t.muted, theme::small()),
            _ => (icons::CIRCLE, t.muted, t.text_2, theme::small()),
        };
        card = card.child(
            row().key(format!("todo-row-{i}")).w_full().gap(6.0).items_start()
                .child(el().key(format!("todo-icon-{i}")).w(18.0).center().child(if entry.status == "done" { crate::completion::check(i, &entry.text, &entry.status, 13.0, t.ok) } else { icon(format!("todo-glyph-{i}"), glyph, 13.0, icon_ink) }))
                .child(crate::completion::label(i, &entry.text, &entry.text, &entry.status, font, ink, t.muted)),
        );
        drawn = true;
    }
    let mut out = col().key("todo-body").w_full().child(card);
    if c.status == Status::Failed {
        let reason = if !c.error.is_empty() { c.error.as_str() } else { item.output.as_str() };
        if !reason.is_empty() {
            out = out.child(diff_note(s, reason, true));
        }
    }
    out
}

fn error_block(s: &State, error: &str) -> El {
    text(error.to_string()).key("call-error").font(rune::TextStyle::new(12.0, 400.0).lh(18.0).mono()).color(s.theme.danger).wrap()
}

fn output_section(s: &State, item: &ToolItem, label: &str) -> El {
    if item.output.is_empty() {
        if item.status == "running" { return text("Running…").font(theme::small()).color(s.theme.muted); }
        return crate::chat_ui::output_block_with_action(s, &ToolCall::new(item.id.as_str(), Kind::Other, "", ""), "");
    }
    // Only search, web and the generic fall-through draw JSON output as a tree; a read's
    // file text and a command's terminal stay plain (`json_output_tree`, the web's branches).
    if item.status != "error" && !item.truncated && awui_view::tool_body_words::json_output_tree(&item.category) {
        if let Some(value) = parse_json_container(&item.output) {
            return io_section(s, label, json_tree(s, format!("output-{}", item.id), &value, &item.output, "Output as JSON"));
        }
    }
    // A failed test run's FAIL and × lines take the danger ink, as the web's Output colours them.
    let highlight = item.category == "command" && awui_view::output_facts::tool_facts(item).failed == Some(true);
    crate::chat_ui::output_block_styled(s, &ToolCall::new(item.id.as_str(), Kind::Other, "", ""), &item.output, highlight)
}

/// JSON rows and their folds share the same `json_tree::flatten_json` as the web tree.
/// Matches web `.json-tree`: flat inside its `.io-section`, 12 px mono on a 1.55 line,
/// `.tk-*` colours from `file-viewer.css`, and a compact top-right Copy JSON button.
pub(crate) fn json_tree(s: &State, key: String, value: &Value, raw: &str, accessible: &str) -> El {
    let th = &s.theme;
    let toggled = s.json_toggled.iter().filter_map(|path| path.strip_prefix(&(key.clone() + ":json:")).map(str::to_string)).collect();
    let whole = s.json_whole.iter().filter_map(|path| path.strip_prefix(&(key.clone() + ":whole:")).map(str::to_string)).collect();
    let namespace = key.clone();
    let flat = flatten_json(value, &toggled, &whole);
    let mono = rune::TextStyle::new(12.0, 400.0).lh(18.6).mono();
    let key_ink = theme::srgb_mix(th.link, th.text, 0.15);
    let str_ink = theme::srgb_mix(th.ok, th.text, 0.15);
    let num_ink = theme::srgb_mix(th.orange, th.text, 0.15);
    let mut tree = col().key(key.clone()).w_full().gap(1.0).role("tree").label(accessible.to_string());
    for (i, node) in flat.rows.iter().enumerate() {
        let mut row_ = row().key(format!("json-{i}")).w_full().pl(node.depth as f32 * 14.0).gap(5.0).items_start();
        if i == 0 {
            row_ = row_.pr(78.0);
        }
        if node.foldable {
            let path = node.path.clone();
            let key = namespace.clone();
            row_ = row_.role("button").label(format!("{}, {}", node.key.clone().unwrap_or_else(|| "root".into()), node.preview)).expanded(node.open).focusable(true).hover(th.hover())
                .on_press(move |s: &mut State| {
                    let path = format!("{key}:json:{path}");
                    if !s.json_toggled.remove(&path) { s.json_toggled.insert(path); }
                });
        }
        let mut row__ = row_.child(el().w(14.0).child(text(if node.foldable { if node.open { "▾" } else { "▸" } } else { " " }).font(mono.clone()).color(th.muted)));
        if let Some(key) = node.key.as_deref() {
            row__ = row__.child(text(format!("{key}:")).font(mono.clone()).color(key_ink).wrap());
        }
        let ink = match node.kind {
            JsonKind::Object | JsonKind::Array => th.muted,
            JsonKind::String => str_ink,
            JsonKind::Number | JsonKind::Boolean | JsonKind::Null => num_ink,
        };
        row__ = row__.child(text(node.preview.clone()).font(mono.clone()).color(ink).wrap());
        if node.more {
            let path = node.path.clone();
            let key = namespace.clone();
            row__ = row__.child(text("…more").key("more").role("button").label("Show the whole string").focusable(true).font(mono.clone()).color(th.link)
                .on_press(move |s: &mut State| {
                    let path = format!("{key}:whole:{path}");
                    if !s.json_whole.remove(&path) { s.json_whole.insert(path); }
                }));
        }
        tree = tree.child(row__);
    }
    if flat.capped {
        tree = tree.child(text(format!("Only the first {} nodes are shown.", awui_view::json_tree::MAX_NODES)).font(rune::TextStyle::new(11.0, 400.0).lh(16.5)).color(th.muted));
    }
    let copy_key = key.clone();
    let copy_raw = raw.to_string();
    let copy_label = s.copy_button_label(&copy_key, "Copy JSON", "Copied");
    let copy_btn = row()
        .key(format!("text-{copy_key}"))
        .role("button")
        .label(copy_label.clone())
        .focusable(true)
        .px(7.0)
        .py(1.0)
        .radius(8.0)
        .fill(th.surface_2.alpha(0.7))
        .hover(th.active())
        .center_y()
        .on_press(move |_s: &mut State, tx: &mut rune::Tx| {
            let key = copy_key.clone();
            tx.copy_then(copy_raw.clone(), move |s: &mut State, result, _tx| s.copy_feedback(key, result.is_ok()));
        })
        .child(text(copy_label).font(rune::TextStyle::new(11.0, 400.0).lh(17.05)).color(th.muted));
    tree.child(copy_btn.pin(None, Some(0.0), Some(0.0), None))
}

/// One labelled plain-text section (a script's Console or Error): the section
/// label in the left column over the code surface.
pub(crate) fn labelled_text(s: &State, label: &str, content: String, ink: Color) -> El {
    io_section(s, label, text(content).font(rune::TextStyle::new(12.0, 400.0).lh(18.0).mono()).color(ink).wrap())
}

/// The item's original raw JSON survives Copy even while its tree is folded.
#[cfg(test)]
pub fn arg_json(item: &ToolItem) -> Option<Value> {
    serde_json::from_str::<Value>(&item.args).ok().filter(|value| matches!(value, Value::Object(_) | Value::Array(_)))
}

