//! The next prompt a harness suggests after a run, shown as grey text in the empty composer (`suggestion.ts`
//! in the reference). Claude Code sends its own; the others are asked once per run
//! (`LiveChat::suggest_prompt`). Either way it is an extra model call on the person's plan, so it is off
//! until config.yml's `prompt_suggestions` turns it on.

/// What a harness with no suggestions of its own is asked, over the chat's own context.
pub const SUGGEST_INSTRUCTION: &str = "Predict the human user's next message in their own words, under 20 words. Never mimic automatic notifications. If there's no clear follow-up, reply with nothing. Output only the message. Do not use tools.";

/// Longer than this is the model talking, not a next prompt.
const MAX_SUGGESTION_CHARS: usize = 240;

/// The suggestion as one line, or None when it is not worth offering: no words in it (models told to answer
/// with nothing often send a dash), too long, or an imitation of what awui itself puts into a chat (a task
/// report's `[Task …]`, a hidden block).
pub fn offerable(raw: &str) -> Option<String> {
    let line = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let quoted = line.strip_prefix(['"', '\'', '`', '“']).and_then(|rest| rest.strip_suffix(['"', '\'', '`', '”'])).filter(|inner| !inner.is_empty());
    let text = quoted.unwrap_or(&line).trim();
    if !text.chars().any(char::is_alphanumeric) || text.encode_utf16().count() > MAX_SUGGESTION_CHARS { return None; }
    if text.starts_with(['[', '<']) || text.contains(awui_core::envelope::ENVELOPE_BEGIN) { return None; }
    Some(text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_offered_prompt_is_one_line_of_words() {
        assert_eq!(offerable("  run the\n tests ").as_deref(), Some("run the tests"));
        assert_eq!(offerable("\"run the tests\"").as_deref(), Some("run the tests"));
        assert_eq!(offerable("はい、お願いします").as_deref(), Some("はい、お願いします"));
        for empty in ["", "  ", "—", "…", "\"\"", "\""] { assert_eq!(offerable(empty), None, "{empty:?}"); }
        assert_eq!(offerable(&"a".repeat(MAX_SUGGESTION_CHARS + 1)), None);
        // What awui itself writes into a chat is never a person's next message.
        assert_eq!(offerable("[Task 12 finished] ok"), None);
        assert_eq!(offerable("<memory>x</memory>"), None);
    }

    use crate::chats::{Chat, Chats, Status};
    use crate::types::Adapter;
    use std::sync::Arc;

    fn workspace(path: &std::path::Path) -> awui_core::workspaces::WorkspaceInfo {
        awui_core::workspaces::WorkspaceInfo { id: "w".into(), path: path.to_string_lossy().into(), name: "proj".into(), direnv: None }
    }
    fn chats(on: bool) -> Chats {
        let chats = Chats::new();
        chats.set_suggestions_hook(Arc::new(move || on));
        chats
    }
    fn offered(chat: &Chat) -> Option<String> { chat.snapshot().get("suggestion").and_then(serde_json::Value::as_str).map(str::to_string) }
    async fn until(what: impl Fn() -> bool) {
        for _ in 0..1500 { if what() { return; } tokio::time::sleep(std::time::Duration::from_millis(10)).await; }
        panic!("condition was not reached");
    }
    async fn rest(chat: &Chat) {
        until(|| chat.status() == Status::Idle).await;
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_suggestion_follows_a_run_and_goes_when_the_next_one_starts() {
        let chats = chats(true);
        let chat = chats.create(&crate::fake::FakeAdapter::default(), workspace(std::path::Path::new("/tmp")));
        let _viewer = chat.subscribe(None);
        chat.send("nextup");
        until(|| offered(&chat).is_some()).await;
        assert_eq!(offered(&chat).as_deref(), Some("Yes, run the tests and commit it"));
        chat.send("something else");
        assert_eq!(offered(&chat), None);
        rest(&chat).await;
        assert_eq!(offered(&chat), None);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn nothing_is_asked_with_the_setting_off_or_with_nobody_watching() {
        for (on, watched) in [(false, true), (true, false)] {
            let chats = chats(on);
            let chat = chats.create(&crate::fake::FakeAdapter::default(), workspace(std::path::Path::new("/tmp")));
            let _viewer = watched.then(|| chat.subscribe(None));
            chat.send("nextup");
            until(|| chat.status() == Status::Running || !chat.items().is_empty()).await;
            rest(&chat).await;
            assert_eq!(offered(&chat), None, "on={on} watched={watched}");
        }
    }

    /// What the scripted Claude Code and Codex send, through the whole chat.
    async fn suggested_by(adapter: &dyn Adapter, project: &std::path::Path, unattended: bool) -> Option<String> {
        let chats = chats(true);
        let options = unattended.then(|| chats.unattended_options(adapter, &workspace(project)));
        let chat = chats.create_with_options(adapter, workspace(project), None, Vec::new(), options);
        let _viewer = chat.subscribe(None);
        chat.send("hello");
        until(|| chat.items().iter().any(|item| item["kind"] == "assistant")).await;
        rest(&chat).await;
        if !unattended { until(|| offered(&chat).is_some()).await; }
        offered(&chat)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn claude_code_sends_its_own_and_an_unattended_run_never_asks_for_it() {
        for (unattended, expected) in [(false, Some("run the tests")), (true, None)] {
            let scratch = crate::testing::Scratch::new("claude-suggestion");
            let project = scratch.path.join("proj");
            std::fs::create_dir_all(&project).unwrap();
            let adapter = crate::claude::ClaudeAdapter::fixture(awui_core::user_config::EnvMap(vec![
                ("CLAUDE_CONFIG_DIR".into(), scratch.path.join(".claude").to_string_lossy().into()),
                ("FAKE_CLAUDE_STATE".into(), scratch.path.join("state.json").to_string_lossy().into()),
            ]));
            assert_eq!(suggested_by(&adapter, &project, unattended).await.as_deref(), expected);
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn codex_is_sampled_after_its_settled_turn() {
        let scratch = crate::testing::Scratch::new("codex-suggestion");
        let project = scratch.path.join("proj");
        std::fs::create_dir_all(&project).unwrap();
        let adapter = crate::codex::CodexAdapter::fixture(&scratch.path, &scratch.path.join("state.json"));
        assert_eq!(suggested_by(&adapter, &project, false).await.as_deref(), Some("run the tests"));
    }
}
