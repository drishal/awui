//! A script's body (Pi's codemode, `ScriptBody.tsx`): its inner calls as small
//! rows in the row's own words, newest eight first behind "Show N earlier
//! calls"; the source coloured and folded past ten lines behind "Show all";
//! the diff its edits made, drawn by the shared diff renderer; then Console,
//! Error and Returned. The folds' counts and words are
//! `awui_view::script_output`'s, shared with the web's. Section presence and
//! the failed/running/empty fallbacks follow the web's exactly: a fallback
//! draws only when nothing before the output pieces drew either.

use awui_view::highlight;
use awui_view::json_tree::parse_json_container;
use awui_view::script_output;
use awui_view::tool_row::tool_sentence;
use awui_view::turns::ToolItem;
use rune::{Color, El, col, el, row, text};
use serde_json::Value;

use crate::model::ToolCall;
use crate::theme;
use crate::ui::{icon, icons};
use crate::State;

/// An inner call's category glyph (`ToolIcon`): the same families a row lead wears.
fn category_glyph(category: &str) -> crate::icons::Glyph {
    match category {
        "read" | "fetch" => icons::FILE,
        "search" => icons::SEARCH,
        "web" => icons::GLOBE,
        "edit" => icons::EDIT,
        "write" => icons::FILE_PLUS,
        "command" => icons::TERMINAL,
        "agent" => icons::AGENTS,
        _ => icons::TOOL,
    }
}

/// The call's time word: `stopped` for a cut-off call, else its duration when known.
fn call_time_word(call: &Value) -> Option<String> {
    if call.get("status").and_then(Value::as_str) == Some("stopped") {
        return Some("stopped".to_string());
    }
    call.get("durationMs").and_then(Value::as_f64).map(script_output::call_time)
}

/// One inner call as a small row: mark | verb + target + rest | time, its error
/// under the sentence in danger mono. The row's accessible name is the sentence
/// plus its state word, as the web's `aria-label` is.
fn call_row(s: &State, call: &Value, i: usize) -> El {
    let th = &s.theme;
    let status = call.get("status").and_then(Value::as_str).unwrap_or("done");
    let mut inner = ToolItem::new(call.get("id").and_then(Value::as_str).unwrap_or(""), call.get("name").and_then(Value::as_str).unwrap_or(""), call.get("category").and_then(Value::as_str).unwrap_or("other"));
    inner.args = call.get("args").and_then(Value::as_str).unwrap_or("{}").into();
    inner.status = match status {
        "running" => "running".into(),
        "error" => "error".into(),
        _ => "done".into(),
    };
    inner.output = call.get("error").and_then(Value::as_str).unwrap_or("").into();
    inner.summary = call.get("summary").and_then(Value::as_str).unwrap_or("").into();
    inner.paths = call.get("paths").and_then(Value::as_array).map(|paths| paths.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
    let sentence = tool_sentence(&inner, &s.workspace_path);
    let state = match status {
        "running" => "running",
        "error" => "failed",
        "stopped" => "stopped",
        _ => "done",
    };
    let mark = match status {
        "running" => {
            crate::chat_ui::spinner(s, "script-call-mark", 12.0, th.muted)
        }
        "error" => icon("script-call-mark", icons::ALERT_CIRCLE, 13.0, th.danger),
        _ => icon("script-call-mark", category_glyph(inner.category.as_str()), 13.0, th.muted),
    };
    // One truncating text, so the sentence ellipsises once: verb quiet, the
    // target firm (mono where the sentence marks it code), the rest quiet.
    let mut content = sentence.verb.clone();
    let mut spans: Vec<rune::Span> = Vec::new();
    if !sentence.target.is_empty() {
        let start = content.len() + 1;
        content.push(' ');
        content.push_str(&sentence.target);
        let mut span = rune::Span::new(start, content.len()).color(th.text);
        if sentence.code {
            span = span.mono().size(12.5);
        }
        spans.push(span);
    }
    if let Some(rest) = sentence.rest.as_deref().filter(|rest| !rest.is_empty()) {
        let start = content.len() + 1;
        content.push(' ');
        content.push_str(rest);
        spans.push(rune::Span::new(start, content.len()).color(th.muted));
    }
    let mut line = row().key(format!("script-call-{i}")).w_full().gap(8.0).items_start()
        .label(format!("{}, {state}", sentence.text))
        .child(el().key(format!("script-call-mark-{i}")).size(14.0, 14.0).center().child(mark))
        .child(El::rich_shared(content, std::rc::Rc::from(spans)).key(format!("script-call-text-{i}")).font(theme::small()).color(th.muted).truncate().grow(1.0).min_w(0.0));
    if let Some(time) = call_time_word(call) {
        line = line.child(text(time).key(format!("script-call-time-{i}")).font(theme::mono_small()).color(th.muted));
    }
    if status == "stopped" {
        line = line.opacity(0.55);
    }
    if let Some(error) = call.get("error").and_then(Value::as_str).filter(|error| !error.is_empty()) {
        // Under the sentence, starting where the words start (mark 14 + gap 8).
        return col().key(format!("script-call-wrap-{i}")).w_full().gap(1.0)
            .child(line)
            .child(text(error.to_string()).key(format!("script-call-error-{i}")).font(theme::mono_small_plain()).color(th.danger).wrap().pl(22.0));
    }
    line
}

/// The fold button both sections share (`script-more`): a quiet link-coloured
/// word that opens the rest.
fn more_button(s: &State, key: String, fold_key: &str, label: String) -> El {
    let th = &s.theme;
    let fold = fold_key.to_string();
    row().key(key).role("button").label(label.clone()).focusable(true).hover(th.hover())
        .on_press(move |st: &mut State| st.toggle(&fold))
        .child(text(label).font(theme::mono_small_plain()).color(th.link))
}

/// The calls section: the newer eight, the earlier calls (and a dropped note)
/// behind the fold's button, an incomplete note after the list.
fn calls_section(s: &State, item: &ToolItem, script: &Value) -> El {
    let th = &s.theme;
    let calls = script.get("calls").and_then(Value::as_array).cloned().unwrap_or_default();
    let dropped = script.get("dropped").and_then(Value::as_u64).unwrap_or(0) as usize;
    let incomplete = script.get("incomplete").and_then(Value::as_bool).unwrap_or(false);
    let fold_key = format!("script-calls-{}", item.id);
    let all = s.is_open(&fold_key);
    let hidden = script_output::hidden_calls(calls.len(), all);
    let mut rows = col().key("script-calls").w_full().radius(8.0).fill(th.code_bg()).px(10.0).py(8.0).gap(4.0).child(text("Calls").font(theme::label()).color(th.muted));
    if hidden > 0 {
        rows = rows.child(more_button(s, "script-calls-more".into(), &fold_key, script_output::earlier_calls_label(hidden)));
    }
    if dropped > 0 && (all || hidden == 0) {
        rows = rows.child(text(script_output::dropped_note(dropped)).key("script-dropped").font(theme::mono_small_plain()).color(th.muted).wrap());
    }
    let mut list = col().key("script-call-list").w_full().gap(1.0);
    for (i, call) in calls.iter().enumerate().skip(hidden) {
        list = list.child(call_row(s, call, i));
    }
    rows = rows.child(list);
    if incomplete {
        rows = rows.child(text("Pi recorded only some of this script's calls").key("script-incomplete").font(theme::mono_small_plain()).color(th.muted).wrap());
    }
    rows
}

/// The source section: the script's code coloured as JavaScript, folded past
/// ten lines behind "Show all N lines".
fn source_section(s: &State, item: &ToolItem, code: &str) -> El {
    let th = &s.theme;
    let code = code.trim_end_matches('\n');
    let total = code.split('\n').count();
    let fold_key = format!("script-source-{}", item.id);
    let all = s.is_open(&fold_key);
    let shown = script_output::source_shown(total, all);
    let tokens = highlight::highlight_lines(code, Some("js"));
    let mut rows = col().key("script-source").w_full().radius(8.0).fill(th.code_bg()).px(10.0).py(8.0).gap(1.0).child(text("Script").font(theme::label()).color(th.muted));
    for (i, line) in code.split('\n').enumerate().take(shown) {
        let line_tokens = tokens.get(i).map(Vec::as_slice);
        let cell = crate::ui::code_line_el(th, line, line_tokens, theme::mono());
        let cell = if line.is_empty() {
            text(" ").key(format!("script-source-line-{i}")).font(theme::mono()).color(th.text_2)
        } else {
            cell.key(format!("script-source-line-{i}")).wrap_anywhere()
        };
        rows = rows.child(cell.grow(1.0).min_w(0.0));
    }
    if shown < total {
        rows = rows.child(more_button(s, "script-source-more".into(), &fold_key, script_output::source_all_label(total)));
    }
    rows
}

fn labelled(s: &State, key: &str, label: &str, content: String, ink: Color) -> El {
    crate::tool_body::labelled_text(s, label, content, ink).key(key.to_string())
}

/// One codemode script's opened body. `changes` is the diff the script's edits
/// made, drawn by the shared diff renderer when the record carries one.
pub fn script_body(s: &State, c: &ToolCall, item: &ToolItem) -> El {
    let th = &s.theme;
    let mut body = col().key("body").w_full().pl(crate::tool_body::body_pl(s)).pr(12.0).pb(10.0).gap(8.0);
    if item.status == "error" {
        body = body.border_sides([0.0, 0.0, 0.0, 2.0], th.danger.alpha(0.55));
    }
    let mut before = 0usize;
    if let Some(script) = item.extra.get("script") {
        let calls = script.get("calls").and_then(Value::as_array).map_or(0, Vec::len);
        let dropped = script.get("dropped").and_then(Value::as_u64).unwrap_or(0);
        if calls > 0 || dropped > 0 {
            body = body.child(calls_section(s, item, script));
            before += 1;
        }
    }
    let source = awui_view::tool_row::script_source(item);
    if !source.trim().is_empty() {
        body = body.child(source_section(s, item, &source));
        before += 1;
    }
    // The diff the script's edits made, on the shared renderer (typed lines
    // first, the folded model as the fallback the web's DiffView also reads).
    if let Some(lines) = awui_view::diff_words::diff_lines_of(item) {
        body = body.child(crate::diff_ui::tool_diff(s, item, &lines));
        before += 1;
    } else if !c.diff.is_empty() {
        body = body.child(crate::chat_ui::diff(&s.theme, &c.diff));
        before += 1;
    }
    let parts = awui_view::script_output::script_output_parts(&item.output);
    let mut drew_output = false;
    if !parts.console.is_empty() {
        body = body.child(labelled(s, "console", "Console", parts.console.clone(), th.text_2));
        drew_output = true;
    }
    if let Some(error) = parts.error.clone() {
        body = body.child(labelled(s, "error", "Error", error, th.danger));
        drew_output = true;
    }
    if !parts.results.is_empty() {
        let mut returned = col().key("returned").w_full().radius(8.0).fill(th.code_bg()).px(10.0).py(8.0).gap(8.0).child(text(format!("Returned{}", if item.truncated { " (truncated)" } else { "" })).font(theme::label()).color(th.muted));
        for (i, result) in parts.results.iter().enumerate() {
            if parts.results.len() > 1 {
                returned = returned.child(text(format!("{} of {}", i + 1, parts.results.len())).key(format!("script-part-{i}")).font(theme::mono_small_plain()).color(th.muted));
            }
            if let Some(value) = (!item.truncated).then(|| parse_json_container(result)).flatten() {
                returned = returned.child(crate::tool_body::json_tree(s, format!("returned-{i}"), &value, result, "Returned value as JSON"));
            } else {
                returned = returned.child(text(result.clone()).key(format!("script-result-{i}")).font(theme::mono()).color(th.text_2).wrap());
            }
        }
        body = body.child(returned);
        drew_output = true;
    }
    // The fallbacks, only when nothing at all drew (the web's `sections.length === before`).
    if before == 0 && !drew_output {
        if item.status == "error" {
            let words = awui_view::strings::trim_js(&item.output);
            body = body.child(labelled(s, "error", "Error", if words.is_empty() { "(no output)".to_string() } else { words.to_string() }, th.danger));
        } else if item.status == "running" {
            let mut dots = row().key("script-pending").gap(4.0).center_y().role("status").label("Running");
            for i in 0..3 {
                let mut dot = el().key(format!("script-pending-dot-{i}")).size(5.0, 5.0).radius(2.5).fill(th.muted);
                if !s.reduced {
                    dot = dot.looping(rune::LoopSpec::sequence(rune::Sequence::new(DOT_WAVE).repeating().delay(f64::from(i) * 0.15)));
                }
                dots = dots.child(dot);
            }
            body = body.child(col().key("output").w_full().radius(8.0).fill(th.code_bg()).px(10.0).py(8.0).gap(4.0)
                .child(text("Output").font(theme::label()).color(th.muted)).child(dots));
        } else {
            body = body.child(labelled(s, "returned", "Returned", "(nothing)".to_string(), th.muted));
        }
    }
    body
}

/// `.io-pending`'s `dot-wave` (conversation.css): 1.1 s, each dot dim (0.3) at rest, lit and 3 px up at 30 %, dim and down again
/// by 60 %, then resting; `ease-in-out` each way, the second and third dots 0.15 s and 0.3 s behind the first.
const DOT_WAVE: &[rune::Beat] = &[
    rune::Beat::new(0.0).opacity(0.3),
    rune::Beat::new(0.33).opacity(1.0).translate(0.0, -3.0).easing(rune::Easing::EASE_IN_OUT),
    rune::Beat::new(0.66).opacity(0.3).easing(rune::Easing::EASE_IN_OUT),
    rune::Beat::new(1.1).opacity(0.3).easing(rune::Easing::EASE_IN_OUT),
];
