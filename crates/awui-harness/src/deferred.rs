//! The native side of a deferred resume. Its native transcript was read before the child started,
//! so the page does not wait behind an empty view. Operations preserve wire order: those that need
//! the live harness wait for the initial commands; simple reads answer from its settled state.
use std::sync::{Arc, Condvar, Mutex};
use serde_json::Value;
use crate::types::LiveChat;
use crate::pi::PiChat;

pub(crate) type Ready = Arc<(Mutex<bool>,Condvar)>;

pub(crate) struct DeferredChat {
    chat: Arc<PiChat>,
    ready: Ready,
}

impl DeferredChat {
    pub(crate) fn new(chat: Arc<PiChat>, ready: Ready) -> Self { Self { chat,ready } }
    fn wait(&self) { wait_ready(&self.ready); }
}

/// Hold an operation until the harness behind a deferred chat is up, or has failed to come up.
pub(crate) fn wait_ready(ready: &Ready) {
    let (lock,publish) = &**ready;
    if let Ok(mut ready) = lock.lock() {
        while !*ready {
            let Ok((next,_)) = publish.wait_timeout(ready,std::time::Duration::from_secs(30)) else { return };
            ready = next;
        }
    }
}

pub(crate) fn mark_ready(ready: &Ready) {
    if let Ok(mut flag) = ready.0.lock() { *flag = true; }
    ready.1.notify_all();
}

impl LiveChat for DeferredChat {
    fn native_id(&self) -> String { self.chat.native_id() }
    fn start_session(&self) { self.chat.start_session(); }
    fn prompt_images(&self, _images: &[crate::types::InlineImage]) -> Result<(), String> { Ok(()) }
    fn prompt(&self, text: String, source: Option<&'static str>) {
        self.prompt_with_images(text, source, Vec::new());
    }
    fn prompt_with_images(&self, text: String, source: Option<&'static str>, images: Vec<serde_json::Value>) {
        self.wait();
        let restarting = self.chat.state_is_running();
        if restarting && self.chat.follow_up_with_images(text.clone(), images.clone()) { return }
        self.chat.prompt_with_images(text, source, images);
    }
    fn suggest_prompt(&self) { self.chat.suggest_prompt(); }
    fn stop(&self) { self.chat.stop(); }
    fn steer(&self, text: String) -> bool { self.wait(); self.chat.steer(text) }
    fn compact(&self, instructions: Option<&str>) -> bool { self.wait(); self.chat.compact(instructions) }
    fn steer_with_images(&self, text: String, images: Vec<serde_json::Value>) -> bool { self.wait(); self.chat.steer_with_images(text, images) }
    fn follow_up_with_images(&self, text: String, images: Vec<serde_json::Value>) -> bool { self.wait(); self.chat.follow_up_with_images(text, images) }
    fn replace_queue(&self, steering: &[String], follow_up: &[String]) -> bool { self.wait(); self.chat.replace_queue(steering,follow_up) }
    fn config(&self) -> Option<Value> { self.chat.config() }
    fn models(&self) -> Option<Value> { self.chat.models() }
    fn refresh_models(&self) -> bool { self.wait(); self.chat.refresh_models() }
    fn set_config(&self, patch: &Value) -> bool { self.wait(); self.chat.set_config(patch) }
    fn usage(&self) -> Option<Value> { self.ready.0.lock().ok().is_some_and(|ready| *ready).then(|| self.chat.usage()).flatten() }
    fn context(&self) -> Option<Value> { self.ready.0.lock().ok().is_some_and(|ready| *ready).then(|| self.chat.context()).flatten() }
    fn context_quick(&self) -> Option<Value> { self.ready.0.lock().ok().is_some_and(|ready| *ready).then(|| self.chat.context_quick()).flatten() }
    fn todos(&self) -> Vec<crate::types::TodoItem> { if self.ready.0.lock().map(|ready| *ready).unwrap_or(false) { self.chat.todos() } else { Vec::new() } }
    fn commands(&self) -> Vec<Value> { self.wait(); self.chat.commands() }
    fn respond(&self, request_id: &str, answer: Value) { self.wait(); self.chat.respond(request_id,answer); }
    fn form_html(&self, request_id: &str) -> Option<String> { self.chat.form_html(request_id) }
    fn rename(&self, name: &str) -> bool { self.wait(); self.chat.rename(name) }
    fn pin_account(&self, index: u32) -> Result<(), String> { self.wait(); self.chat.pin_account(index) }
    fn rewind(&self, turn: u64, text: String, images: Vec<serde_json::Value>) -> bool { self.wait(); self.chat.rewind(turn,text,images) }
    fn history(&self) -> Vec<Value> { self.wait(); self.chat.history() }
    fn follow_up(&self, text: String) -> bool { self.wait(); self.chat.follow_up(text) }
    fn set_permission_mode(&self, mode: &str) -> bool { self.wait(); self.chat.set_permission_mode(mode) }
    fn subagent_transcript(&self, parent: &str, child: &str) -> Option<Vec<Value>> { self.chat.subagent_transcript(parent, child) }
    fn subagent_file(&self, run: &Value) -> Option<std::path::PathBuf> { self.chat.subagent_file(run) }
    fn tool_kind(&self, tool_call_id: &str) -> Option<&'static str> { self.chat.tool_kind(tool_call_id) }
    fn raw_tool_names(&self) -> bool { self.chat.raw_tool_names() }
    fn dispose(&self) { self.chat.dispose(); }
    fn can_park(&self, cwd: &std::path::Path) -> bool { self.ready.0.lock().ok().is_some_and(|ready| *ready) && self.chat.can_park(cwd) }
}

#[cfg(test)]
mod tests {
    /// A method the trait answers by default and this wrapper forgets is silently off for every
    /// harness opened through it, so each one the trait gains must be forwarded here.
    #[test]
    fn every_chat_method_reaches_the_chat_behind_it() {
        fn names(source: &str) -> Vec<&str> {
            source.lines().filter_map(|line| line.strip_prefix("    fn ")).map(|line| &line[..line.find(['(', '<']).unwrap_or(line.len())]).collect()
        }
        fn body<'a>(source: &'a str, from: &str) -> &'a str {
            let source = &source[source.find(from).unwrap()..];
            &source[..source.find("\n}").unwrap()]
        }
        let forwarded = names(body(include_str!("deferred.rs"), "impl LiveChat for DeferredChat"));
        let missing: Vec<_> = names(body(include_str!("types.rs"), "pub trait LiveChat")).into_iter().filter(|name| !forwarded.contains(name)).collect();
        assert!(missing.is_empty(), "DeferredChat does not forward {missing:?}");
    }
}
