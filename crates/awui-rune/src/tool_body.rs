//! A tool row's opened body (`ToolBody.tsx`, `ScriptBody.tsx`, `JsonTree.tsx`).
//!
//! The ordinary drawn call carries bounded text only. For a live record the typed `ToolItem` supplies
//! its original arguments and output once, as the web body reads them: a command's full line, remaining
//! argument rows, and its error are each shown once. A structured script is source, calls and returned values.
//! Only a run of over 40 lines starts behind a "Show full output" sheet; the sheet still reads the same record.

use awui_view::json_tree::{JsonKind, flatten_json, parse_json_container};
use awui_view::turns::ToolItem;
use awui_view::tool_row::tool_sentence;
use rune::{Color, El, Transition, col, el, row, text};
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

fn text_rows(s: &State, label: Option<&str>, rows: Vec<(String, String)>) -> El {
    let t = &s.theme;
    let mut out = col().key(if label.is_some() { "arguments" } else { "body" }).w_full().gap(6.0);
    if let Some(label) = label {
        out = out.child(text(label.to_string()).font(theme::label()).color(t.muted));
    }
    for (i, (key, value)) in rows.into_iter().enumerate() {
        out = out.child(col().key(format!("arg-{i}")).w_full().gap(1.0)
            .child(text(key).font(theme::mono_small_plain()).color(t.info).wrap())
            .child(text(value).key("value").font(theme::mono_small_plain()).color(t.text_2).wrap()));
    }
    out
}

/// The expanded process row, in the call body's original left inset and rounded face. A call whose
/// result carried pictures draws them first, the same numbered thumbnails a prompt's images get
/// and opening the same viewer (`tool-images` in the web's ToolRow).
pub fn body(s: &State, t: &crate::model::Turn, c: &ToolCall) -> El {
    let thumbs = call_item(s, t, c).and_then(|item| {
        let images = crate::image_store::tool_images(item);
        // `.tool-images` sits inset like the body's own blocks, above them (8 px down, 12 px in).
        crate::image_store::thumbs(s, &format!("call-{}", item.id), &images, crate::ui::chat_col(s), crate::image_store::Place::Tool)
            .map(|strip| col().key("tool-images").w_full().pl(34.0).pr(12.0).pt(8.0).child(strip))
    });
    let inner = body_inner(s, t, c);
    match thumbs {
        Some(thumbs) => col().key("body-with-images").w_full().gap(8.0).child(thumbs).child(inner),
        None => inner,
    }
}

fn body_inner(s: &State, t: &crate::model::Turn, c: &ToolCall) -> El {
    if c.kind == Kind::Script {
        if let Some(item) = call_item(s, t, c) {
            return script_body(s, item);
        }
    }
    let Some(item) = call_item(s, t, c) else {
        // No typed record (a fixture): the model's own fact carries a failed test run.
        let highlight = matches!(c.kind, Kind::Command | Kind::Test) && (c.status == Status::Failed || c.fact.contains("failed"));
        return crate::chat_ui::output_block_styled(s, c, &c.output, highlight);
    };
    // A published page is body content, not a synthesized success tale under raw tool JSON.
    // The real owning chat ID, not the harness-native session id, scopes the server's page route.
    if let Some(render) = item.html_render.as_ref() {
        let mut out = col().key("body").w_full().pl(34.0).pr(12.0).pb(10.0).gap(8.0)
            .child(crate::render_ui::card(s, s.session.as_ref().map_or(t.id.as_str(), |session| session.chat_id.as_str()), render));
        out = out.child(generic_input(s, item));
        if c.status == Status::Failed && !c.error.is_empty() { out = out.child(error_block(s, &c.error)); }
        out = out.child(output_section(s, item, "Output"));
        return out;
    }
    // A call that watched background jobs shows them flat here and nothing else
    // (`Conversation.tsx`'s `watchedJobs`): the full progress lives with the composer.
    let jobs = awui_view::jobs::jobs_of_item(item);
    if !jobs.is_empty() {
        return col().key("body").w_full().pl(34.0).pr(12.0).pb(10.0).pt(8.0).child(crate::job_ui::flat_jobs(s, &jobs));
    }
    if c.kind == Kind::Command || c.kind == Kind::Test {
        if let Some(command) = string_arg(&args(item), &["command", "cmd", "script", "code", "input"]) {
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
        let mut out = col().key("body").w_full().pl(34.0).pr(12.0).pb(10.0).gap(8.0).child(diff_el);
        if c.status == Status::Failed && !c.error.is_empty() {
            // A failed call's reason is in this body once, after its diff as the web's failure notes read.
            out = out.child(error_block(s, &c.error));
        } else if !item.output.is_empty() && should_show_diff_output(item) {
            out = out.child(output_section(s, item, "Output"));
        }
        if !item.args.trim().is_empty() && !matches!(item.category.as_str(), "read" | "edit" | "write") {
            out = out.child(generic_input(s, item));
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
    let mut out = col().key("body").w_full().pl(34.0).pr(12.0).pb(10.0).gap(8.0);
    out = out.child(generic_input(s, item));
    if c.status == Status::Failed && !c.error.is_empty() {
        out = out.child(error_block(s, &c.error));
    }
    out = out.child(output_section(s, item, "Output"));
    out
}

/// The web omits a short acknowledgement echoing a successful edit, but keeps a long real tool result.
fn should_show_diff_output(item: &ToolItem) -> bool {
    if item.status == "error" { return true; }
    let Some(diff) = item.diff.as_ref() else { return true };
    let output = awui_view::strings::trim_js(&item.output).replace("\r\n", "\n").replace('\r', "\n");
    let change = format!("+{} −{}", js_number(diff.added), js_number(diff.removed));
    !(output.len() < 400 && output.contains(&change))
}

fn js_number(value: f64) -> String { awui_view::words::js_number_to_string(value) }

fn generic_input(s: &State, item: &ToolItem) -> El {
    let t = &s.theme;
    let parsed = serde_json::from_str::<Value>(&item.args).ok();
    let object = parsed.as_ref().and_then(Value::as_object);
    if item.args.trim().is_empty() { return el().key("no-input"); }
    if object.is_some_and(|object| object.values().any(|value| matches!(value, Value::Object(_) | Value::Array(_)))) {
        let Some(value) = parsed else { return el() };
        return col().key("arguments").w_full().gap(4.0).child(text("Input").font(theme::label()).color(t.muted)).child(json_tree(s, format!("args-{}", item.id), &value, &item.args, "Input as JSON"));
    }
    let Some(object) = object else {
        return col().key("arguments").w_full().gap(4.0).child(text("Input").font(theme::label()).color(t.muted)).child(text(item.args.clone()).font(theme::mono_small_plain()).color(t.text_2).wrap());
    };
    text_rows(s, Some("Input"), argument_rows(object, &[]))
}

fn command_body(s: &State, c: &ToolCall, item: &ToolItem, command: &str) -> El {
    let th = &s.theme;
    let item_args = args(item);
    let extras: serde_json::Map<String, Value> = item_args.iter().filter(|(key, _)| !["command", "cmd", "script", "code", "description"].contains(&key.as_str())).map(|(key, value)| (key.clone(), value.clone())).collect();
    let chips = awui_view::tool_body_words::arg_chips(&extras, &[]);
    let description = string_arg(&item_args, &["description"]);
    // A failed test run's FAIL and × lines take the danger ink, as the web's Output colours them.
    let highlight = item.category == "command" && awui_view::output_facts::tool_facts(item).failed == Some(true);
    let mut out = col().key("body").w_full().pl(34.0).pr(12.0).pb(10.0).gap(8.0);
    // The description is the head's prose with the chips beside it; neither belongs in the terminal.
    // Without a description the chips float at the terminal's top right (the web's `.term-meta`).
    if let Some(description) = description.as_deref() {
        let mut head = row().key("command-head").w_full().gap(8.0).items_start()
            .child(icon("command-icon", icons::TERMINAL, 13.0, th.muted))
            .child(text(description.to_string()).key("command-description").font(theme::small()).color(th.text_2).wrap().grow(1.0).min_w(0.0));
        if !chips.is_empty() { head = head.child(arg_chips_row(s, &chips)); }
        out = out.child(head);
    }
    let mut terminal = col().key("command").w_full().radius(8.0).clip_rounded(8.0).fill(th.code_bg()).px(10.0).py(8.0).gap(7.0);
    if description.is_none() && !chips.is_empty() {
        terminal = terminal.child(row().key("term-meta").w_full().justify_end().child(arg_chips_row(s, &chips)));
    }
    let mut command_row = row().key("command-row").w_full().items_start().gap(8.0)
        .child(text("$").key("term-prompt").font(theme::mono_small_plain()).color(th.ok))
        .child(text(command.to_string()).key("command-line").font(theme::mono()).color(th.text).wrap().grow(1.0).min_w(0.0));
    if item.output.is_empty() {
        terminal = terminal.child(command_row);
    } else {
        let (wrap, tail) = crate::chat_ui::output_wrap(th, &item.output, highlight);
        // Copy and the full-output sheet pin into the terminal's top-right corner, level with
        // the command's first line (below the chips row when there is one), reserving no band;
        // the command line ends clear of them.
        let actions_w = if tail { 68.0 } else { 32.0 };
        command_row = command_row.pr(actions_w + 8.0);
        let chips_h = if description.is_none() && !chips.is_empty() { 20.5 + 7.0 } else { 0.0 };
        terminal = terminal.child(command_row).child(wrap)
            .child(crate::chat_ui::output_actions(s, c, &item.output, tail).pin(None, Some(8.0 + chips_h), Some(10.0), None));
    }
    if c.status == Status::Running {
        terminal = terminal.child(row().key("term-cursor-row").child(crate::chat_ui::term_cursor(s)));
    }
    if c.status == Status::Failed && !c.error.is_empty() {
        terminal = terminal.child(error_block(s, &c.error));
    }
    if item.truncated {
        terminal = terminal.child(text("Output truncated").font(theme::label()).color(th.muted));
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
    let mut out = col().key("body").w_full().pl(34.0).pr(12.0).pb(10.0).gap(8.0);
    if let Some(head) = head {
        out = out.child(head);
    }
    out.child(output_section(s, item, ""))
}

/// A read: the file's link and its line range over the file's text. The link opens the project
/// file in the viewer (the web's `FileLink`); a path outside the project stays plain text.
fn read_body(s: &State, item: &ToolItem, raw_path: &str) -> El {
    let th = &s.theme;
    let rel = awui_view::words::relative_path(raw_path, &s.workspace_path).into_owned();
    let range = awui_view::tool_body_words::line_range(&args(item));
    let mut head = row().key("read-head").w_full().gap(8.0).center_y();
    if awui_view::tool_body_words::file_linkable(&rel) {
        let label = format!("Open {rel}{}", range.as_deref().map_or_else(String::new, |range| format!(", {range}")));
        let open_path = rel.clone();
        // One anchor key per item, so resting this read's link never shows another read's card.
        let anchor = format!("file-link-{}", item.id);
        let hover_path = rel.clone();
        let hover_anchor = anchor.clone();
        let press_anchor = anchor.clone();
        head = head.child(text(rel).key(anchor).role("button").label(label).focusable(true).font(theme::mono_small_plain()).color(th.text_2).truncate().grow(1.0).min_w(0.0).hover(th.hover())
            .on_hover_change(move |st: &mut State, inside: bool, _tx: &mut rune::Tx| crate::file_preview_ui::hover(st, &hover_anchor.clone(), &hover_path.clone(), inside))
            .on_press(move |st: &mut State| { crate::file_preview_ui::hide(st, &press_anchor); st.read_file(&open_path); }));
    } else {
        head = head.child(text(rel).key("file-plain").font(theme::mono_small_plain()).color(th.text_2).truncate().grow(1.0).min_w(0.0));
    }
    if let Some(range) = range {
        head = head.child(text(range).key("read-range").font(theme::label()).color(th.muted));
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
    let mut head = row().key("web-head").w_full().gap(8.0).items_start()
        .child(icon("web-icon", glyph, 13.0, th.muted));
    match title {
        Some(title) if is_url => {
            let open_url = title.clone();
            head = head.child(text(title).key("web-link").role("button").label(format!("Open {open_url}")).focusable(true).font(theme::mono_small_plain()).color(th.link).truncate().grow(1.0).min_w(0.0).hover(th.hover())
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
                .child(el().key(format!("todo-icon-{i}")).w(18.0).center().child(icon(format!("todo-glyph-{i}"), glyph, 13.0, icon_ink)))
                .child(text(entry.text.clone()).key(format!("todo-text-{i}")).font(font).color(ink).wrap().grow(1.0).min_w(0.0)),
        );
        drawn = true;
    }
    let mut out = col().key("body").w_full().pl(34.0).pr(12.0).pb(10.0).gap(8.0).child(card);
    if c.status == Status::Failed {
        let reason = if !c.error.is_empty() { c.error.as_str() } else { item.output.as_str() };
        if !reason.is_empty() {
            out = out.child(error_block(s, reason));
        }
    }
    out
}

fn error_block(s: &State, error: &str) -> El {
    text(error.to_string()).key("call-error").font(theme::mono_small_plain()).color(s.theme.danger).wrap()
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
            let mut section = col().w_full().gap(4.0);
            if !label.is_empty() {
                section = section.child(text(label.to_string()).font(theme::label()).color(s.theme.muted));
            }
            return section.child(json_tree(s, format!("output-{}", item.id), &value, &item.output, "Output as JSON"));
        }
    }
    // A failed test run's FAIL and × lines take the danger ink, as the web's Output colours them.
    let highlight = item.category == "command" && awui_view::output_facts::tool_facts(item).failed == Some(true);
    crate::chat_ui::output_block_styled(s, &ToolCall::new(item.id.as_str(), Kind::Other, "", ""), &item.output, highlight)
}

/// JSON rows and their folds share the same `json_tree::flatten_json` as the web tree.
fn json_tree(s: &State, key: String, value: &Value, raw: &str, accessible: &str) -> El {
    let th = &s.theme;
    let toggled = s.json_toggled.iter().filter_map(|path| path.strip_prefix(&(key.clone() + ":json:")).map(str::to_string)).collect();
    let whole = s.json_whole.iter().filter_map(|path| path.strip_prefix(&(key.clone() + ":whole:")).map(str::to_string)).collect();
    let namespace = key.clone();
    let flat = flatten_json(value, &toggled, &whole);
    let mut tree = col().key(key.clone()).w_full().radius(8.0).fill(th.code_bg()).px(10.0).py(8.0).gap(2.0).role("tree").label(accessible.to_string());
    tree = tree.child(row().justify_end().child(crate::chat_ui::copy_text_button(s, key.clone(), "Copy JSON", "Copied", raw.to_string())));
    for (i, node) in flat.rows.iter().enumerate() {
        let mut row_ = row().key(format!("json-{i}")).w_full().pl(node.depth as f32 * 14.0).gap(5.0).items_start();
        if node.foldable {
            let path = node.path.clone();
            let key = namespace.clone();
            row_ = row_.role("button").label(format!("{}, {}", node.key.clone().unwrap_or_else(|| "root".into()), node.preview)).expanded(node.open).focusable(true).hover(th.hover())
                .on_press(move |s: &mut State| {
                    let path = format!("{key}:json:{path}");
                    if !s.json_toggled.remove(&path) { s.json_toggled.insert(path); }
                });
        }
        let mut row__ = row_.child(text(if node.foldable { if node.open { "▾" } else { "▸" } } else { " " }).font(theme::mono_small_plain()).color(th.muted));
        if let Some(key) = node.key.as_deref() {
            row__ = row__.child(text(format!("{key}:")).font(theme::mono_small_plain()).color(th.info).wrap());
        }
        let ink = match node.kind {
            JsonKind::Object | JsonKind::Array => th.muted,
            JsonKind::String => th.ok,
            JsonKind::Number | JsonKind::Boolean | JsonKind::Null => th.thinking,
        };
        row__ = row__.child(text(node.preview.clone()).font(theme::mono_small_plain()).color(ink).wrap());
        if node.more {
            let path = node.path.clone();
            let key = namespace.clone();
            row__ = row__.child(text("…more").key("more").role("button").label("Show the whole string").focusable(true).font(theme::mono_small_plain()).color(th.accent)
                .on_press(move |s: &mut State| {
                    let path = format!("{key}:whole:{path}");
                    if !s.json_whole.remove(&path) { s.json_whole.insert(path); }
                }));
        }
        tree = tree.child(row__);
    }
    if flat.capped {
        tree = tree.child(text(format!("Only the first {} nodes are shown.", awui_view::json_tree::MAX_NODES)).font(theme::label()).color(th.muted));
    }
    tree
}

fn script_body(s: &State, item: &ToolItem) -> El {
    let th = &s.theme;
    let mut body = col().key("body").w_full().pl(34.0).pr(12.0).pb(10.0).gap(8.0);
    if let Some(calls) = item.extra.get("script").and_then(|script| script.get("calls")).and_then(Value::as_array) {
        let mut rows = col().key("script-calls").w_full().radius(8.0).fill(th.code_bg()).px(10.0).py(8.0).gap(6.0).child(text("Calls").font(theme::label()).color(th.muted));
        for (i, call) in calls.iter().enumerate() {
            let mut item = ToolItem::new(call.get("id").and_then(Value::as_str).unwrap_or(""), call.get("name").and_then(Value::as_str).unwrap_or(""), call.get("category").and_then(Value::as_str).unwrap_or("other"));
            item.args = call.get("args").and_then(Value::as_str).unwrap_or("{}").into();
            item.status = call.get("status").and_then(Value::as_str).unwrap_or("done").into();
            item.output = call.get("error").and_then(Value::as_str).unwrap_or("").into();
            item.summary = call.get("summary").and_then(Value::as_str).unwrap_or("").into();
            item.paths = call.get("paths").and_then(Value::as_array).map(|paths| paths.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
            let sentence = tool_sentence(&item, &s.workspace_path);
            let (verb, target, rest) = (sentence.verb, sentence.target, sentence.rest);
            let mut line = row().key(format!("script-call-{i}")).w_full().gap(8.0).items_start()
                .child(text(verb).font(theme::small()).color(th.text_2))
                .child(text(target).font(theme::mono_target()).color(th.text).truncate().grow(1.0).min_w(0.0));
            if let Some(rest) = rest { line = line.child(text(rest).font(theme::small()).color(th.muted).truncate()); }
            if let Some(ms) = call.get("durationMs").and_then(Value::as_f64) {
                line = line.child(text(if ms < 1000.0 { format!("{}ms", ms.max(0.0).round()) } else { awui_view::turn_time::format_span(ms) }).font(theme::mono_small_plain()).color(th.muted));
            }
            rows = rows.child(line);
            if let Some(error) = item.extra.get("error").and_then(Value::as_str) {
                rows = rows.child(text(error.to_string()).font(theme::small()).color(th.danger).wrap());
            }
        }
        body = body.child(rows);
    }
    let source = awui_view::tool_row::script_source(item);
    if !source.trim().is_empty() {
        let mut source_rows = col().key("script-source").w_full().radius(8.0).fill(th.code_bg()).px(10.0).py(8.0).gap(1.0).child(text("Script").font(theme::label()).color(th.muted));
        for (i, line) in source.trim_end_matches(['\n']).lines().enumerate() {
            source_rows = source_rows.child(text(if line.is_empty() { " " } else { line }).key(format!("source-{i}")).font(theme::mono()).color(th.text_2).wrap());
        }
        body = body.child(source_rows);
    }
    let parts = awui_view::script_output::script_output_parts(&item.output);
    if !parts.console.is_empty() {
        body = body.child(labelled_text(s, "Console", parts.console, th.text_2));
    }
    if let Some(error) = parts.error {
        body = body.child(labelled_text(s, "Error", error, th.danger));
    }
    if !parts.results.is_empty() {
        let mut returned = col().key("returned").w_full().radius(8.0).fill(th.code_bg()).px(10.0).py(8.0).gap(8.0).child(text(format!("Returned{}", if item.truncated { " (truncated)" } else { "" })).font(theme::label()).color(th.muted));
        for (i, result) in parts.results.iter().enumerate() {
            if parts.results.len() > 1 { returned = returned.child(text(format!("{} of {}", i + 1, parts.results.len())).font(theme::label()).color(th.muted)); }
            if let Some(value) = (!item.truncated).then(|| parse_json_container(result)).flatten() {
                returned = returned.child(json_tree(s, format!("returned-{i}"), &value, result, "Returned value as JSON"));
            } else {
                returned = returned.child(text(result.clone()).font(theme::mono()).color(th.text_2).wrap());
            }
        }
        body = body.child(returned);
    }
    body
}

fn labelled_text(s: &State, label: &str, content: String, ink: Color) -> El {
    col().key(label.to_ascii_lowercase()).w_full().radius(8.0).fill(s.theme.code_bg()).px(10.0).py(8.0).gap(4.0)
        .child(text(label.to_string()).font(theme::label()).color(s.theme.muted))
        .child(text(content).font(theme::mono()).color(ink).wrap())
}

/// The item's original raw JSON survives Copy even while its tree is folded.
pub fn arg_json(item: &ToolItem) -> Option<Value> {
    serde_json::from_str::<Value>(&item.args).ok().filter(|value| matches!(value, Value::Object(_) | Value::Array(_)))
}

