//! An answer's code-fence actions (`CodeBlock.tsx`): Wrap, Copy, and a one-line shell command's
//! real `/run` result. The shared view model decides which blocks run; the server, not the transcript,
//! owns the shell and the output. Device Wrapping follows the web's one `codeWrap` preference.

use rune::{Color, El, ScrollSpec, TextStyle, Transition, col, el, row, text};

mod mermaid;
use crate::{CodeRun, State};
use crate::icons;
use crate::theme::{self, Theme};
use crate::ui::icon;

fn run_label(busy: bool, shell: &str) -> String {
    if busy { "Running…".into() } else { format!("Run ({shell})") }
}

/// A 28 px icon-only ghost button matching `.code-action.is-icon` (`conversation.css`): 13 px glyph
/// (`12` for Close), 8 px radius inside a header or 14 px pill inside a bare floating capsule, and
/// `--active` fill + `--accent` ink while pressed.
fn code_icon(key: String, glyph: icons::Glyph, label: &str, color: Color, th: &Theme, glyph_size: f32, radius: f32, active: bool) -> El {
    let control = el()
        .key(key.clone())
        .role("button")
        .label(label)
        .focusable(true)
        .size(28.0, 28.0)
        .radius(radius)
        .fill(if active { th.active() } else { Color::TRANSPARENT })
        .hover(th.hover())
        .press_scale(theme::PILL_PRESS)
        .press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
        .center()
        .child(icon("glyph", glyph, glyph_size, if active { th.accent } else { color }));
    crate::ripple::on(control, &key, radius, th.text, 0.14)
}

/// The head's Wrap ghost: a wrap glyph, its checked face while wrapping, and the words it toggles
/// between as its name and tooltip, as in the file viewer's Wrap.
fn wrap_action(s: &State, key: &str, radius: f32) -> El {
    let th = &s.theme;
    let on = wrap(s);
    let label = if on { "Scroll long lines sideways" } else { "Wrap long lines" };
    // The key carries the toggle state: a transcript row is memoized by turn, so without it neither
    // the name nor the checked face would change until the row next rebuilds.
    code_icon(format!("wrap-{key}-{}", on as u8), icons::WRAP, label, th.muted, th, 13.0, radius, on).checked(on).help(label).on_press(|s: &mut State| {
        let wrapped = wrap(s);
        s.prefs.set_flag("codeWrap", !wrapped);
    })
}

/// The head's Wrap toggle is one per device, so all blocks change together.
pub fn wrap(s: &State) -> bool { s.prefs.flag("codeWrap") }

/// True when a block has neither a language label nor a runnable shell command (`.code-block.is-bare`).
pub fn is_bare(lang: &str, code: &str) -> bool {
    let lang = Some(lang).filter(|lang| !lang.is_empty());
    awui_view::code_blocks::language_label(lang).is_none() && awui_view::code_blocks::runnable(lang, code).is_none()
}

fn copy(s: &State, key: String, code: &str) -> El {
    copy_named_r(s, key, "Copy code", "Copied", code, 8.0, true)
}

fn copy_named(s: &State, key: String, label: &str, done: &str, code: &str) -> El {
    copy_named_r(s, key, label, done, code, 8.0, true)
}

fn copy_named_r(s: &State, key: String, label: &str, done: &str, code: &str, radius: f32, strip_trailing_nl: bool) -> El {
    let content = if strip_trailing_nl { code.strip_suffix('\n').unwrap_or(code) } else { code }.to_string();
    copy_button(s, key, icons::COPY, label, done, radius, move |_s, tx, key| {
        tx.copy_then(content.clone(), move |s: &mut State, result, _tx| s.copy_feedback(key, result.is_ok()));
    })
}

/// The block as a picture (`code_picture.rs`).
fn picture(s: &State, key: &str, lang: &str, code: &str, radius: f32) -> El {
    let (lang, code) = (lang.to_string(), code.to_string());
    copy_button(s, format!("code-picture-{key}"), icons::IMAGE, "Copy as image", "Copied", radius, move |s, tx, key| crate::code_picture::copy(s, tx, key, &lang, &code))
}

/// A copy action whose glyph becomes a check, or a cross, once `act` has said how it went.
fn copy_button(s: &State, key: String, rest: icons::Glyph, label: &str, done: &str, radius: f32, act: impl Fn(&mut State, &mut rune::Tx, String) + 'static) -> El {
    let th = &s.theme;
    let feedback = s.copy_state(&key);
    let name = s.copy_button_label(&key, label, done);
    let control_key = match feedback { Some(true) => format!("{key}-check"), Some(false) => format!("{key}-fail"), None => key.clone() };
    let glyph = if feedback == Some(false) { icons::X } else if feedback == Some(true) { icons::CHECK } else { rest };
    let control = code_icon(control_key, glyph, &name, th.muted, th, 13.0, radius, false)
        .help(label)
        .on_press(move |s: &mut State, tx: &mut rune::Tx| act(s, tx, key.clone()));
    match feedback {
        Some(_) => control.transition(Transition::scale(0.85).combined(Transition::opacity())).transition_motion(theme::ENTER, theme::LEAVE),
        None => control,
    }
}

/// The floating pill over the top-right corner of a bare code block (`.code-block.is-bare .code-actions`).
pub fn bare_actions(s: &State, key: &str, code: &str) -> El {
    let th = &s.theme;
    row()
        .key("code-head")
        .pin(None, Some(5.0), Some(5.0), None)
        .padding(2.0)
        .gap(1.0)
        .radius(999.0)
        .fill(th.code_bg())
        .border(1.0, th.hairline())
        .center_y()
        .child(wrap_action(s, key, 14.0))
        .child(picture(s, key, "", code, 14.0))
        .child(copy_named_r(s, format!("code-copy-{key}"), "Copy code", "Copied", code, 14.0, true))
}

/// A Mermaid fence: the Mermaid header with its Source toggle, bounded zoom on wide diagrams and
/// Copy action, a safe native diagram when the fence is a supported bounded diagram, the plain
/// source otherwise, and the quiet failure note once the answer settles. `scope` names the chat
/// and turn so another answer's toggle or zoom is never shared.
pub fn mermaid_panel(s: &State, key: String, lines: &[String], scope: &str, streaming: bool) -> El {
    mermaid::panel(s, key, lines, scope, streaming)
}

pub fn panel_header(s: &State, key: &str, lang: &str, lines: usize, code: &str) -> El {
    let th = &s.theme;
    let label = awui_view::code_blocks::language_label(Some(lang).filter(|lang| !lang.is_empty())).unwrap_or_else(|| "code".into());
    let Some(runnable) = awui_view::code_blocks::runnable(Some(lang).filter(|lang| !lang.is_empty()), code) else {
        let facts = awui_view::file_facts::file_facts(lines as u64, code.len() as u64);
        return row().key("code-head").w_full().h(34.0).pl(14.0).pr(6.0).gap(8.0).center_y()
            .child(text(label).font(theme::mono_small()).color(th.muted))
            .child(el().grow(1.0)).child(text(facts.compact.clone()).key("code-facts").role("text").label(facts.spoken.clone()).help(facts.spoken).font(theme::mono_small()).color(th.faint()))
            .child(row().gap(2.0).center_y()
                .child(wrap_action(s, key, 8.0))
                .child(picture(s, key, lang, code, 8.0))
                .child(copy(s, format!("code-copy-{key}"), code)));
    };
    let busy = s.code_runs.get(key).is_some_and(|run| run.running);
    let shell = match runnable.shell { awui_view::code_blocks::RunShell::Bash => "bash", awui_view::code_blocks::RunShell::Sh => "sh", awui_view::code_blocks::RunShell::Zsh => "zsh", awui_view::code_blocks::RunShell::Fish => "fish" };
    let run_key = key.to_string();
    row().key("code-head").w_full().h(34.0).pl(14.0).pr(6.0).gap(8.0).center_y()
        .child(text(label).font(theme::mono_small()).color(th.muted))
        .child(el().grow(1.0))
        .child(row().gap(2.0).center_y()
            .child(code_icon(format!("run-{key}"), icons::PLAY, &run_label(busy, shell), th.accent, th, 13.0, 8.0, true).help(format!("Run in the project folder ({shell})")).on_press(move |s: &mut State| {
                let shell = shell.to_string();
                let command = runnable.command.clone();
                s.run_code_block(run_key.clone(), shell, command);
            }))
            .child(wrap_action(s, key, 8.0))
            .child(picture(s, key, lang, code, 8.0))
            .child(copy(s, format!("code-copy-{key}"), code)))
}

impl State {
    pub fn run_code_block(&mut self, key: String, shell: String, command: String) {
        if self.code_runs.get(&key).is_some_and(|run| run.running) { return; }
        let Some(session) = self.session.as_ref() else { return; };
        let (client, chat_id) = session.action_client();
        let (tx, rx) = std::sync::mpsc::channel();
        self.code_runs.insert(key.clone(), CodeRun { command: command.clone(), running: true, rx: Some(rx), ..Default::default() });
        std::thread::spawn(move || {
            let result = client.run_command(&chat_id, &shell, &command).map_err(|error| error.to_string());
            let _ = tx.send((key, result));
        });
    }

    pub fn receive_code_runs(&mut self) -> bool {
        let mut changed = false;
        for run in self.code_runs.values_mut() {
            let result = run.rx.as_ref().and_then(|rx| rx.try_recv().ok());
            if let Some((_, result)) = result {
                run.rx = None;
                run.running = false;
                match result {
                    Ok(result) => run.result = Some(result),
                    Err(error) => run.error = Some(error),
                }
                changed = true;
            }
        }
        changed
    }
}

/// The server's returned command state (`.run-output`): a separate rounded card below the code
/// block with a 2 px ok/danger left edge, one header row (`$ cmd`, meta, Copy, Add, Close), and a
/// bounded scrollable output body.
pub fn run_result(s: &State, key: &str) -> Option<El> {
    let run = s.code_runs.get(key)?;
    let th = &s.theme;
    if run.result.is_none() && run.error.is_none() { return None; }
    let result = run.result.as_ref();
    let exit = result.and_then(|result| result.get("exitCode").and_then(|exit| exit.as_i64()));
    let timed_out = result.and_then(|result| result.get("timedOut").and_then(|flag| flag.as_bool())).unwrap_or(false);
    let failed = run.error.is_some() || timed_out || exit.is_some_and(|code| code != 0);
    let status = if timed_out { "timed out".to_string() } else if let Some(exit) = exit { format!("exit {exit}") } else { "stopped".into() };
    let duration = result.and_then(|result| result.get("durationMs").and_then(|ms| ms.as_f64())).map(awui_view::turn_time::format_span);
    let truncated = result.and_then(|result| result.get("truncated").and_then(|flag| flag.as_bool())).unwrap_or(false);
    let meta = [Some(status.clone()), duration, truncated.then(|| "cut short".into())].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let output = run.error.clone().or_else(|| result.and_then(|result| result.get("output").and_then(|output| output.as_str()).map(str::to_string))).unwrap_or_default();
    let command = run.command.clone();
    let result_key = key.to_string();
    let key = key.to_string();
    let head = row()
        .key("run-head")
        .w_full()
        .min_h(36.0)
        .pl(12.0)
        .pr(6.0)
        .py(4.0)
        .gap(4.0)
        .center_y()
        .child(text(format!("$ {command}")).key("run-cmd").font(TextStyle::new(12.0, 400.0).lh(18.0).mono()).color(th.text).truncate().grow(1.0).min_w(0.0).selectable(true).selection_color(th.selection))
        .children((!meta.is_empty()).then(|| text(meta).key("run-meta").font(theme::mono_small()).color(th.muted).mr(4.0)))
        .child(copy_named_r(s, format!("run-output-copy-{key}"), "Copy output", "Copied", &output, 8.0, false))
        .child(code_icon(format!("run-add-{key}"), icons::MESSAGE_PLUS, "Add to message", th.muted, th, 13.0, 8.0, false).help("Add the command and its output to your message").on_press({
            let addition = output.clone();
            move |s: &mut State| {
                let addition = format!("```\n$ {command}\n{}\n```\n({status})\n\n", addition.strip_suffix('\n').unwrap_or(&addition));
                s.add_to_draft(&addition);
            }
        }))
        .child(code_icon(format!("run-close-{key}"), icons::X, "Close output", th.muted, th, 12.0, 8.0, false).help("Close output").on_press(move |s: &mut State| { s.code_runs.remove(&key); }));
    let body = col()
        .key("run-text-scroll")
        .w_full()
        .max_h(320.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(
            text(if output.is_empty() && run.error.is_none() { "(no output)".into() } else { output })
                .key("run-text")
                .font(TextStyle::new(12.0, 400.0).lh(18.0).mono())
                .color(th.text_2)
                .wrap()
                .selectable(true)
                .selection_color(th.selection)
                .pl(12.0)
                .pr(10.0)
                .py(8.0),
        );
    Some(
        row()
            .key(format!("run-result-{result_key}"))
            .w_full()
            .radius(8.0)
            .clip_rounded(8.0)
            .fill(th.code_bg())
            .border(1.0, th.hairline())
            .child(el().key("run-edge").w(2.0).fill(if failed { th.danger } else { th.ok }))
            .child(col().w_full().grow(1.0).min_w(0.0).child(head).child(crate::ui::hairline(th)).child(body))
            .transition(Transition::opacity())
            .transition_motion(theme::ENTER, theme::LEAVE),
    )
}

