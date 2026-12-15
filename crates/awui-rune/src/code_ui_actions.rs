//! An answer's code-fence actions (`CodeBlock.tsx`): Wrap, Copy, and a one-line shell command's
//! real `/run` result. The shared view model decides which blocks run; the server, not the transcript,
//! owns the shell and the output. Device Wrapping follows the web's one `codeWrap` preference.

use rune::{El, Transition, col, el, row, text};
use crate::{CodeRun, State};
use crate::icons;
use crate::theme::{self, Theme};
use crate::ui::icon_button;

fn run_label(busy: bool, shell: &str) -> String {
    if busy { "Running…".into() } else { format!("Run ({shell})") }
}

/// The head's Wrap ghost: a wrap glyph, its checked face while wrapping, and the words it toggles
/// between as its name and tooltip, as in the file viewer's Wrap.
fn wrap_action(s: &State, key: &str) -> El {
    let th = &s.theme;
    let on = wrap(s);
    let label = if on { "Scroll long lines sideways" } else { "Wrap long lines" };
    // The key carries the toggle state: a transcript row is memoized by turn, so without it neither
    // the name nor the checked face would change until the row next rebuilds.
    icon_button(format!("wrap-{key}-{}", on as u8), icons::WRAP, label, th.muted, th).checked(on).help(label).on_press(|s: &mut State| {
        let wrapped = wrap(s);
        s.prefs.set_flag("codeWrap", !wrapped);
    })
}

/// The head's Wrap toggle is one per device, so all blocks change together.
pub fn wrap(s: &State) -> bool { s.prefs.flag("codeWrap") }

fn copy(s: &State, key: String, code: &str) -> El {
    copy_named(s, key, "Copy code", "Copied", code)
}

fn copy_named(s: &State, key: String, label: &str, done: &str, code: &str) -> El {
    crate::chat_ui::copy_icon_h(s, key, icons::COPY, label, done, code.strip_suffix('\n').unwrap_or(code).to_string(), 28.0)
}

/// A Mermaid fence drawn as the web's non-rendered state: the Mermaid header with its Source
/// label and Copy action over the plain source, scrolled sideways when a line is long. Rune has
/// no diagram renderer yet, so the source is always what shows; no dead Source toggle is drawn.
pub fn mermaid_panel(s: &State, key: String, lines: &[String]) -> El {
    let th = &s.theme;
    let code = lines.join("\n");
    let font = crate::appearance_ui::scale_text(theme::mono(), s.appearance.text_scale);
    let line_h = font.line_height;
    let mut source = col().key(format!("mermaid-source-{key}")).px(14.0).py(12.0);
    for (n, line) in lines.iter().enumerate() {
        source = source.child(text(line.as_str()).key(format!("code-line-{n}")).font(font).color(th.text).nowrap().min_h(line_h));
    }
    col()
        .key(key.clone())
        .w_full()
        .radius(10.0)
        .clip_rounded(10.0)
        .fill(th.code_bg())
        .border(1.0, th.hairline())
        .child(
            row().key("code-head").w_full().h(30.0).pl(14.0).pr(12.0).gap(7.0).center_y()
                .child(text("Mermaid").font(theme::mono_small()).color(th.muted))
                .child(el().grow(1.0))
                .child(text("Source").key("mermaid-source-label").font(theme::mono_small()).color(th.muted))
                .child(copy_named(s, format!("code-copy-{key}"), "Copy mermaid source", "Copied", &code)),
        )
        .child(crate::ui::hairline(th))
        .child(el().key(format!("code-scroll-{key}")).w_full().min_w(0.0).scroll_x().child(source))
}

pub fn panel_header(s: &State, key: &str, lang: &str, lines: usize, code: &str) -> El {
    let th = &s.theme;
    let label = awui_view::code_blocks::language_label(Some(lang).filter(|lang| !lang.is_empty())).unwrap_or_else(|| "code".into());
    let Some(runnable) = awui_view::code_blocks::runnable(Some(lang).filter(|lang| !lang.is_empty()), code) else {
        let facts = awui_view::file_facts::file_facts(lines as u64, code.len() as u64);
        return row().key("code-head").w_full().h(30.0).pl(14.0).pr(12.0).gap(7.0).center_y()
            .child(text(label).font(theme::mono_small()).color(th.muted))
            .child(el().grow(1.0)).child(text(facts.compact.clone()).key("code-facts").role("text").label(facts.spoken.clone()).help(facts.spoken).font(theme::mono_small()).color(th.faint()))
            .child(wrap_action(s, key))
            .child(copy(s, format!("code-copy-{key}"), code));
    };
    let busy = s.code_runs.get(key).is_some_and(|run| run.running);
    let shell = match runnable.shell { awui_view::code_blocks::RunShell::Bash => "bash", awui_view::code_blocks::RunShell::Sh => "sh", awui_view::code_blocks::RunShell::Zsh => "zsh", awui_view::code_blocks::RunShell::Fish => "fish" };
    let run_key = key.to_string();
    row().key("code-head").w_full().h(30.0).pl(14.0).pr(12.0).gap(7.0).center_y()
        .child(text(label).font(theme::mono_small()).color(th.muted))
        .child(el().grow(1.0))
        .child(icon_button(format!("run-{key}"), icons::PLAY, &run_label(busy, shell), th.accent, th).help(format!("Run in the project folder ({shell})")).on_press(move |s: &mut State| {
            let shell = shell.to_string();
            let command = runnable.command.clone();
            s.run_code_block(run_key.clone(), shell, command);
        }))
        .child(wrap_action(s, key))
        .child(copy(s, format!("code-copy-{key}"), code))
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

/// The server's returned command state. One output card; its Add to message is the inverse of closing it.
pub fn run_result(s: &State, key: &str) -> Option<El> {
    let run = s.code_runs.get(key)?;
    let th = &s.theme;
    if run.result.is_none() && run.error.is_none() { return None; }
    let result = run.result.as_ref();
    let exit = result.and_then(|result| result.get("exitCode").and_then(|exit| exit.as_i64()));
    let timed_out = result.and_then(|result| result.get("timedOut").and_then(|flag| flag.as_bool())).unwrap_or(false);
    let status = if timed_out { "timed out".to_string() } else if let Some(exit) = exit { format!("exit {exit}") } else { "stopped".into() };
    let duration = result.and_then(|result| result.get("durationMs").and_then(|ms| ms.as_f64())).map(awui_view::turn_time::format_span);
    let truncated = result.and_then(|result| result.get("truncated").and_then(|flag| flag.as_bool())).unwrap_or(false);
    let meta = [Some(status.clone()), duration, truncated.then(|| "cut short".into())].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let output = run.error.clone().or_else(|| result.and_then(|result| result.get("output").and_then(|output| output.as_str()).map(str::to_string))).unwrap_or_default();
    let command = run.command.clone();
    let key = key.to_string();
    Some(col().key(format!("run-result-{key}")).w_full().radius(8.0).fill(if exit.is_some_and(|code| code != 0) || timed_out { th.danger.alpha(0.08) } else { th.code_bg() }).px(10.0).py(8.0).gap(8.0)
        .child(row().w_full().gap(7.0).items_start()
            .child(text(format!("$ {command}")).font(theme::mono()).color(th.text_2).wrap().grow(1.0).min_w(0.0))
            .child(text(meta).font(theme::small()).color(th.muted)))
        .child(row().w_full().gap(7.0).flex_wrap().center_y()
            .child(crate::chat_ui::copy_icon(s, format!("run-output-copy-{key}"), icons::COPY, "Copy output", "Copied", output.clone()))
            .child(icon_button(format!("run-add-{key}"), icons::MESSAGE_PLUS, "Add to message", th.muted, th).help("Add the command and its output to your message").on_press({
            let addition = output.clone();
            move |s: &mut State| {
                let addition = format!("```\n$ {command}\n{}\n```\n({status})\n\n", addition.strip_suffix('\n').unwrap_or(&addition));
                s.add_to_draft(&addition);
            }
        }))
            .child(icon_button(format!("run-close-{key}"), icons::X, "Close output", th.muted, th).help("Close output").on_press(move |s: &mut State| { s.code_runs.remove(&key); })))
        .child(text(if output.is_empty() && run.error.is_none() { "(no output)".into() } else { output }).key("run-text").font(theme::mono_small_plain()).color(th.text_2).wrap())
        .transition(Transition::opacity()).transition_motion(theme::ENTER, theme::LEAVE))
}

