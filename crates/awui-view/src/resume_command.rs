//! User-facing wording for a session's harness CLI resume line, ported from
//! `src/web/resume-command.ts`. `copied` is the clipboard write's result, supplied explicitly
//! by the host after its click-time permission check. Fetching commands, reclaim requests,
//! navigator access, and React's cancellation effect are not part of this pure module.

use awui_client::ResumeCommand;

/// Say where to run the line, and warn when awui still holds the session's one live writer.
pub fn resume_copy_text(resume: &ResumeCommand, copied: bool) -> String {
    let said = if copied { format!("Copied: {}", resume.command) }
        else { format!("To resume it in a terminal, run: {}", resume.command) };
    if resume.live { format!("{said} — close the chat here first, so only one process writes the session.") }
    else { said }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_copied_or_prints_the_line_and_warns_about_a_live_chat() {
        let resume = ResumeCommand { command: "cd /srv/a && claude --resume 1234".into(), live: true, held: None, extra: Default::default() };
        assert_eq!(resume_copy_text(&resume, true), "Copied: cd /srv/a && claude --resume 1234 — close the chat here first, so only one process writes the session.");
        assert_eq!(resume_copy_text(&resume, false), "To resume it in a terminal, run: cd /srv/a && claude --resume 1234 — close the chat here first, so only one process writes the session.");
        assert_eq!(resume_copy_text(&ResumeCommand { live: false, ..resume }, true), "Copied: cd /srv/a && claude --resume 1234");
    }
}
