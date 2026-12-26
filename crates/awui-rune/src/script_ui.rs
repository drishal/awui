//! A script's body (Pi's codemode, omp's eval, `ScriptBody.tsx`): its inner calls as small
//! rows in the row's own words, newest eight first behind "Show N earlier
//! calls"; the source coloured and folded past ten lines behind "Show all";
//! the diff its edits made, drawn by the shared diff renderer; then Console,
//! Error and Returned. The folds' counts and words are
//! `awui_view::script_output`'s, shared with the web's. Section presence and
//! the failed/running/empty fallbacks follow the web's exactly: a fallback
//! draws only when nothing before the output pieces drew either. omp prints
//! rather than returns, so an eval cell has Output (`awui_view::eval_output`,
//! `EvalOutput.tsx`) in place of Console and Returned.

use awui_view::eval_output::{EvalFile, EvalPiece, Selected, eval_output};
use awui_view::highlight;
use awui_view::json_tree::parse_json_container;
use awui_view::script_output;
use awui_view::tool_row::script_call_sentence;
use awui_view::turns::ToolItem;
use rune::{Color, El, col, el, row, text};
use serde_json::Value;

use crate::model::ToolCall;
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
    let sentence = script_call_sentence(call, &s.workspace_path);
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
        _ => icon("script-call-mark", category_glyph(call.get("category").and_then(Value::as_str).unwrap_or("other")), 13.0, th.muted),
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
            span = span.mono().size(12.0);
        }
        spans.push(span);
    }
    if let Some(rest) = sentence.rest.as_deref().filter(|rest| !rest.is_empty()) {
        let start = if rest.starts_with(':') {
            content.len()
        } else {
            content.push(' ');
            content.len()
        };
        content.push_str(rest);
        spans.push(rune::Span::new(start, content.len()).color(th.muted));
    }
    let mut line = row().key(format!("script-call-{i}")).w_full().gap(8.0).items_start()
        .label(format!("{}, {state}", sentence.text))
        // As tall as the sentence's line, so the mark centres on its words.
        .child(el().key(format!("script-call-mark-{i}")).size(14.0, 20.15).center().child(mark))
        .child(El::rich_shared(content, std::rc::Rc::from(spans)).key(format!("script-call-text-{i}")).font(rune::TextStyle::new(13.0, 400.0).lh(20.15)).color(th.muted).truncate().grow(1.0).min_w(0.0));
    if let Some(time) = call_time_word(call) {
        line = line.child(text(time).key(format!("script-call-time-{i}")).font(rune::TextStyle::new(11.0, 400.0).lh(17.05)).color(th.muted));
    }
    if status == "stopped" {
        line = line.opacity(0.55);
    }
    if let Some(error) = call.get("error").and_then(Value::as_str).filter(|error| !error.is_empty()) {
        // Under the sentence, starting where the words start (mark 14 + gap 8).
        return col().key(format!("script-call-wrap-{i}")).w_full().gap(1.0)
            .child(line)
            .child(text(error.to_string()).key(format!("script-call-error-{i}")).font(rune::TextStyle::new(11.0, 400.0).lh(17.05).mono()).color(th.danger).wrap().pl(22.0));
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
        .child(text(label).font(rune::TextStyle::new(11.0, 400.0).lh(16.5)).color(th.link))
}

/// The calls section: the newer eight, the earlier calls (and a dropped note)
/// behind the fold's button, an incomplete note after the list.
fn calls_section(s: &State, item: &ToolItem, script: &Value) -> El {
    let th = &s.theme;
    let note_font = rune::TextStyle::new(11.0, 400.0).lh(16.5);
    let calls = script.get("calls").and_then(Value::as_array).cloned().unwrap_or_default();
    let dropped = script.get("dropped").and_then(Value::as_u64).unwrap_or(0) as usize;
    let incomplete = script.get("incomplete").and_then(Value::as_bool).unwrap_or(false);
    let fold_key = format!("script-calls-{}", item.id);
    let all = s.is_open(&fold_key);
    let hidden = script_output::hidden_calls(calls.len(), all);
    let mut rows = col().key("script-calls").w_full().gap(4.0);
    if hidden > 0 {
        rows = rows.child(more_button(s, "script-calls-more".into(), &fold_key, script_output::earlier_calls_label(hidden)));
    }
    if dropped > 0 && (all || hidden == 0) {
        rows = rows.child(text(script_output::dropped_note(dropped)).key("script-dropped").font(note_font.clone()).color(th.muted).wrap());
    }
    let mut list = col().key("script-call-list").w_full().gap(1.0);
    for (i, call) in calls.iter().enumerate().skip(hidden) {
        list = list.child(call_row(s, call, i));
    }
    rows = rows.child(list);
    if incomplete {
        rows = rows.child(text("Pi recorded only some of this script's calls").key("script-incomplete").font(note_font).color(th.muted).wrap());
    }
    crate::tool_body::io_section(s, "Calls", rows)
}

/// The source section: a script's code, or a published page's document, coloured in `lang` and folded past
/// ten lines behind "Show all N lines", with a bottom fade over the last lines.
pub(crate) fn source_section(s: &State, item: &ToolItem, code: &str, lang: &str, label: &str) -> El {
    let th = &s.theme;
    let code = code.trim_end_matches('\n');
    let total = code.split('\n').count();
    let fold_key = format!("script-source-{}", item.id);
    let all = s.is_open(&fold_key);
    let shown = script_output::source_shown(total, all);
    let folded = shown < total;
    let tokens = highlight::highlight_lines(code, Some(lang));
    let src_font = rune::TextStyle::new(12.0, 400.0).lh(18.0).mono();
    let mut lines_col = col().key("script-source-lines").w_full().gap(0.0);
    for (i, line) in code.split('\n').enumerate().take(shown) {
        let line_tokens = tokens.get(i).map(Vec::as_slice);
        let cell = crate::ui::code_line_el(th, line, line_tokens, src_font.clone());
        let cell = if line.is_empty() {
            text(" ").key(format!("script-source-line-{i}")).font(src_font.clone()).color(th.text_2)
        } else {
            cell.key(format!("script-source-line-{i}")).wrap_anywhere()
        };
        lines_col = lines_col.child(cell.grow(1.0).min_w(0.0));
    }
    if folded {
        let fade_frac = (36.0 / (shown.max(1) as f32 * 18.0)).min(0.45);
        lines_col = lines_col.mask_fade_y(0.0, fade_frac);
    }
    let mut wrap = col().key("script-source").w_full().gap(4.0).child(lines_col);
    if folded {
        wrap = wrap.child(more_button(s, "script-source-more".into(), &fold_key, script_output::source_all_label(total)));
    }
    crate::tool_body::io_section(s, label, wrap)
}

fn labelled(s: &State, key: &str, label: &str, content: String, ink: Color) -> El {
    crate::tool_body::labelled_text(s, label, content, ink).key(key.to_string())
}

/// A file's `+3 −1` (`DiffBadge`): two right-aligned columns at least three characters wide, so a list's counts line up,
/// and a side with nothing in it stays empty rather than reading "−0".
fn tally_badge(s: &State, added: usize, removed: usize) -> El {
    let side = |sign: &str, count: usize, ink: Color| {
        let words = if count > 0 { format!("{sign}{count}") } else { String::new() };
        row().min_w(21.6).justify_end().child(text(words).font(crate::theme::mono_small()).color(ink))
    };
    row().key("eval-tally").gap(6.0).center_y().shrink()
        .child(side("+", added, s.theme.ok)).child(side("\u{2212}", removed, s.theme.danger))
}

/// `commit`'s file listing (`eval-files`): whether the file goes into the commit, its name, omp's note and the tally.
fn eval_files(s: &State, item: &ToolItem, at: usize, files: &[EvalFile]) -> El {
    let th = &s.theme;
    let mut list = col().key(format!("eval-files-{at}")).w_full().gap(1.0).role("list").label("Files");
    for (i, file) in files.iter().enumerate() {
        let (glyph, ink, words) = match file.selected {
            Selected::All => (icons::CHECK, th.ok, "selected"),
            Selected::Some => (icons::DOT, th.muted, "partly selected"),
            Selected::None => (icons::CIRCLE, th.muted, "not selected"),
        };
        let mut line = row().key(format!("eval-file-{at}-{i}")).w_full().gap(8.0).center_y()
            .child(el().key("eval-file-mark").size(14.0, 14.0).center().label(words).child(icon("eval-file-glyph", glyph, 13.0, ink)))
            .child(crate::tool_body::file_link(s, format!("file-link-{}-{at}-{i}", item.id), file.path.clone(), None).shrink())
            .child(el().grow(1.0));
        if let Some(note) = &file.note {
            line = line.child(text(note.clone()).key("eval-file-note").font(rune::TextStyle::new(11.0, 400.0).lh(16.5)).color(th.muted).truncate().max_w(240.0));
        }
        list = list.child(line.child(tally_badge(s, file.added, file.removed)));
    }
    list
}

/// One file's hunks from `commit.show()` (`eval-diff`): its name and tally over the transcript's own diff, framed so
/// several files read apart. The diff's fold and language come off a stand-in item of its own.
fn eval_diff(s: &State, item: &ToolItem, at: usize, path: &str, tally: (usize, usize), note: Option<&str>, lines: &[awui_view::unified_diff::DiffLine]) -> El {
    let th = &s.theme;
    let mut own = ToolItem::new(&format!("{}:{at}", item.id), "edit", "edit");
    own.status = "done".into();
    own.paths = vec![path.to_string()];
    let mut head = row().key("eval-diff-head").w_full().px(12.0).pt(7.0).gap(8.0).center_y()
        .child(crate::tool_body::file_link(s, format!("file-link-{}-{at}", item.id), path.to_string(), None).shrink())
        .child(el().grow(1.0));
    if let Some(note) = note {
        head = head.child(text(note.to_string()).key("eval-diff-note").font(rune::TextStyle::new(11.0, 400.0).lh(16.5)).color(th.muted));
    }
    col().key(format!("eval-diff-{at}")).w_full().radius(8.0).clip_rounded(8.0).outline(1.0, -1.0, th.hairline())
        .child(head.child(tally_badge(s, tally.0, tally.1)))
        .child(crate::diff_ui::tool_diff(s, &own, lines))
}

/// What an omp cell printed (`EvalOutput.tsx`): text as it came, a shown value as a tree, `commit`'s files as rows and
/// its hunks as diffs.
fn eval_pieces(s: &State, item: &ToolItem, pieces: &[EvalPiece]) -> El {
    let plain = |i: usize, words: &str| text(words.to_string()).key(format!("eval-text-{i}")).font(rune::TextStyle::new(12.0, 400.0).lh(18.0).mono()).color(s.theme.text_2).wrap();
    let mut out = col().key("eval-pieces").w_full().gap(8.0);
    for (i, piece) in pieces.iter().enumerate() {
        out = out.child(match piece {
            EvalPiece::Text { text } => plain(i, text),
            EvalPiece::Json { json } => match parse_json_container(json) {
                Some(value) => crate::tool_body::json_tree(s, format!("shown-{}-{i}", item.id), &value, json, "Shown value as JSON"),
                None => plain(i, json),
            },
            EvalPiece::Files { files } => eval_files(s, item, i, files),
            EvalPiece::Diff { path, added, removed, note, lines } => eval_diff(s, item, i, path, (*added, *removed), note.as_deref(), lines),
        });
    }
    out
}

/// One codemode script's opened body. `changes` is the diff the script's edits
/// made, drawn by the shared diff renderer when the record carries one.
pub fn script_body(s: &State, c: &ToolCall, item: &ToolItem) -> El {
    let th = &s.theme;
    let mut sections: Vec<El> = Vec::new();
    let mut before = 0usize;
    if let Some(script) = item.extra.get("script") {
        let calls = script.get("calls").and_then(Value::as_array).map_or(0, Vec::len);
        let dropped = script.get("dropped").and_then(Value::as_u64).unwrap_or(0);
        if calls > 0 || dropped > 0 {
            sections.push(calls_section(s, item, script));
            before += 1;
        }
    }
    let source = awui_view::tool_row::script_source(item);
    let language = item.extra.get("script").and_then(|script| script.get("language")).and_then(Value::as_str).unwrap_or("js");
    if !source.trim().is_empty() {
        sections.push(source_section(s, item, &source, language, "Script"));
        before += 1;
    }
    // The diff the script's edits made, on the shared renderer (typed lines
    // first, the folded model as the fallback the web's DiffView also reads).
    if let Some(lines) = awui_view::diff_words::diff_lines_of(item) {
        sections.push(col().key("script-changes").w_full().py(2.0).child(crate::diff_ui::tool_diff(s, item, &lines)));
        before += 1;
    } else if !c.diff.is_empty() {
        sections.push(col().key("script-changes").w_full().py(2.0).child(crate::chat_ui::diff(&s.theme, &c.diff)));
        before += 1;
    }
    // omp prints rather than returns, in shapes of its own: an eval cell has Output, and what is left for Pi's shape is
    // only its failure.
    let cell = (item.name == "eval").then(|| {
        let views = item.extra.get("script").and_then(|script| script.get("views")).and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        eval_output(&item.output, views, item.status == "error")
    });
    let mut drew_output = false;
    let parts = match &cell {
        Some(cell) => script_output::ScriptOutputParts { error: cell.error.clone(), ..Default::default() },
        None => script_output::script_output_parts(&item.output),
    };
    if let Some(cell) = cell.as_ref().filter(|cell| !cell.printed.is_empty()) {
        let label = format!("Output{}", if item.truncated { " (truncated)" } else { "" });
        sections.push(crate::tool_body::io_section(s, &label, eval_pieces(s, item, &cell.printed)).key("output"));
        drew_output = true;
    }
    if !parts.console.is_empty() {
        sections.push(labelled(s, "console", "Console", parts.console.clone(), th.text_2));
        drew_output = true;
    }
    if let Some(error) = parts.error.clone() {
        sections.push(labelled(s, "error", "Error", error, th.danger));
        drew_output = true;
    }
    if !parts.results.is_empty() {
        let mut results = col().key("script-results").w_full().gap(8.0);
        for (i, result) in parts.results.iter().enumerate() {
            let mut part_col = col().key(format!("script-result-wrap-{i}")).w_full().gap(2.0);
            if parts.results.len() > 1 {
                part_col = part_col.child(text(format!("{} of {}", i + 1, parts.results.len())).key(format!("script-part-{i}")).font(rune::TextStyle::new(11.0, 400.0).lh(16.5)).color(th.muted));
            }
            if let Some(value) = (!item.truncated).then(|| parse_json_container(result)).flatten() {
                part_col = part_col.child(crate::tool_body::json_tree(s, format!("returned-{i}"), &value, result, "Returned value as JSON"));
            } else {
                part_col = part_col.child(text(result.clone()).key(format!("script-result-{i}")).font(rune::TextStyle::new(12.0, 400.0).lh(18.0).mono()).color(th.text_2).wrap());
            }
            results = results.child(part_col);
        }
        let label = format!("Returned{}", if item.truncated { " (truncated)" } else { "" });
        sections.push(crate::tool_body::io_section(s, &label, results).key("returned"));
        drew_output = true;
    }
    // The fallbacks, only when nothing at all drew (the web's `sections.length === before`).
    if before == 0 && !drew_output {
        if item.status == "error" {
            let words = awui_view::strings::trim_js(&item.output);
            sections.push(labelled(s, "error", "Error", if words.is_empty() { "(no output)".to_string() } else { words.to_string() }, th.danger));
        } else if item.status == "running" {
            let mut dots = row().key("script-pending").gap(4.0).center_y().role("status").label("Running");
            for i in 0..3 {
                let mut dot = el().key(format!("script-pending-dot-{i}")).size(5.0, 5.0).radius(2.5).fill(th.muted);
                if !s.reduced {
                    dot = dot.looping(rune::LoopSpec::sequence(rune::Sequence::new(DOT_WAVE).repeating().delay(f64::from(i) * 0.15)));
                }
                dots = dots.child(dot);
            }
            sections.push(crate::tool_body::io_section(s, "Output", dots).key("output"));
        } else {
            sections.push(labelled(s, "returned", if cell.is_some() { "Output" } else { "Returned" }, "(nothing)".to_string(), th.muted));
        }
    }
    let mut inner = col().key("script-card").w_full();
    for (i, section) in sections.into_iter().enumerate() {
        if i > 0 {
            inner = inner.child(crate::ui::hairline(th));
        }
        inner = inner.child(section);
    }
    crate::tool_body::wrap_tile(s, item.status == "error", inner)
}

/// `.io-pending`'s `dot-wave` (conversation.css): 1.1 s, each dot dim (0.3) at rest, lit and 3 px up at 30 %, dim and down again
/// by 60 %, then resting; `ease-in-out` each way, the second and third dots 0.15 s and 0.3 s behind the first.
const DOT_WAVE: &[rune::Beat] = &[
    rune::Beat::new(0.0).opacity(0.3),
    rune::Beat::new(0.33).opacity(1.0).translate(0.0, -3.0).easing(rune::Easing::EASE_IN_OUT),
    rune::Beat::new(0.66).opacity(0.3).easing(rune::Easing::EASE_IN_OUT),
    rune::Beat::new(1.1).opacity(0.3).easing(rune::Easing::EASE_IN_OUT),
];
