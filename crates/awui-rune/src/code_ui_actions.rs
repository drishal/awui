//! An answer's code-fence actions (`CodeBlock.tsx`): Wrap, Copy, and a one-line shell command's
//! real `/run` result. The shared view model decides which blocks run; the server, not the transcript,
//! owns the shell and the output. Device Wrapping follows the web's one `codeWrap` preference.

use rune::{Color, El, Transition, col, el, row, text};
use crate::{CodeRun, State};
use crate::theme::{self, Theme};

fn run_label(busy: bool, shell: &str) -> String {
    if busy { "Running…".into() } else { format!("Run ({shell})") }
}

fn action_label(t: &Theme, key: &str, label: &str, pressed: bool, action: impl Fn(&mut State) + 'static) -> El {
    row().key(key.to_string()).role("button").label(label.to_string()).focusable(true).h(24.0).px(7.0).radius(8.0).center_y().fill(if pressed { t.active() } else { Color::TRANSPARENT }).hover(t.hover())
        .checked(pressed)
        .on_press(action)
        .child(text(label.to_string()).font(theme::mono_small_plain()).color(t.text_2))
}

/// The head's Wrap toggle is one per device, so all blocks change together.
pub fn wrap(s: &State) -> bool { s.prefs.flag("codeWrap") }

fn copy(s: &State, key: String, code: &str) -> El {
    crate::chat_ui::copy_text_button(s, key, "Copy code", "Copied", code.strip_suffix('\n').unwrap_or(code).to_string())
}

pub fn panel_header(s: &State, key: &str, lang: &str, lines: usize, code: &str) -> El {
    let th = &s.theme;
    let label = awui_view::code_blocks::language_label(Some(lang).filter(|lang| !lang.is_empty())).unwrap_or_else(|| "code".into());
    let wrapped = wrap(s);
    let Some(runnable) = awui_view::code_blocks::runnable(Some(lang).filter(|lang| !lang.is_empty()), code) else {
        return row().key("code-head").w_full().h(30.0).px(12.0).gap(7.0).center_y()
            .child(text(label).font(theme::mono_small()).color(th.muted))
            .child(el().grow(1.0)).child(text(format!("{lines} lines")).font(theme::mono_small()).color(th.faint()))
            .child(action_label(th, &format!("wrap-{key}"), "Wrap", wrapped, |s: &mut State| {
                let wrapped = wrap(s);
                s.prefs.set_flag("codeWrap", !wrapped);
            }))
            .child(copy(s, format!("code-copy-{key}"), code));
    };
    let busy = s.code_runs.get(key).is_some_and(|run| run.running);
    let shell = match runnable.shell { awui_view::code_blocks::RunShell::Bash => "bash", awui_view::code_blocks::RunShell::Sh => "sh", awui_view::code_blocks::RunShell::Zsh => "zsh", awui_view::code_blocks::RunShell::Fish => "fish" };
    let run_key = key.to_string();
    row().key("code-head").w_full().h(30.0).px(12.0).gap(7.0).center_y()
        .child(text(label).font(theme::mono_small()).color(th.muted))
        .child(el().grow(1.0))
        .child(action_label(th, &format!("run-{key}"), &run_label(busy, shell), busy, move |s: &mut State| {
            let shell = shell.to_string();
            let command = runnable.command.clone();
            s.run_code_block(run_key.clone(), shell, command);
        }))
        .child(action_label(th, &format!("wrap-{key}"), "Wrap", wrapped, |s: &mut State| {
            let wrapped = wrap(s);
            s.prefs.set_flag("codeWrap", !wrapped);
        }))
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
            .child(crate::chat_ui::copy_text_button(s, format!("run-output-copy-{key}"), "Copy output", "Copied", output.clone()))
            .child(action_label(th, &format!("run-add-{key}"), "Add to message", false, {
            let addition = output.clone();
            move |s: &mut State| {
                let addition = format!("```\n$ {command}\n{}\n```\n({status})\n\n", addition.strip_suffix('\n').unwrap_or(&addition));
                s.add_to_draft(&addition);
            }
        }))
            .child(action_label(th, &format!("run-close-{key}"), "Close output", false, move |s: &mut State| { s.code_runs.remove(&key); })))
        .child(text(if output.is_empty() && run.error.is_none() { "(no output)".into() } else { output }).key("run-text").font(theme::mono_small_plain()).color(th.text_2).wrap())
        .transition(Transition::opacity()).transition_motion(theme::ENTER, theme::LEAVE))
}

